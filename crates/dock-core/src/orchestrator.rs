use crate::api_scanner::{devdock_platform_endpoints, execute_api_probe};
use crate::catalog::{normalize_path_key, CatalogStore};
use crate::database::DatabaseOrchestrator;
use crate::detector::{inspect_project_folder, scan_root_candidates};
use crate::env::{build_service_env, read_env_file, write_env_file};
use crate::error::{DockError, DockResult};
use crate::extensions::ExtensionRegistry;
use crate::inspector::FsProjectInspector;
use crate::models::{
    ApiEndpoint, ApiProbeRequest, ApiProbeResponse, AppSettings, CodeSearchMatch, DatabaseEngine,
    DatabaseRuntimeState, EnvEntry, ExtensionManifest, LaunchMode, LaunchPreset, LogEntry,
    LogStream, PortableEngineStatus, Project, ProjectFileContent, ProjectInspection,
    RuntimeSnapshot, RuntimeStatus, ScanCandidate, ServiceConfig, ServiceKind, ServiceRuntime,
    ServiceRuntimeState,
};
use crate::network::{LocalProxyServer, PortAllocator, StaticServerManager};
use crate::ports::{ExtensionRegistryPort, ProjectInspectorPort};
use crate::process::{wait_for_health_check, LogStore, ProcessManager};
use crate::telemetry::TelemetryMonitor;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct StaticServiceRuntime {
    port: u16,
    started_at: String,
}

/// Top-level facade combining Catalog, Detector, ProcessManager, StaticServer,
/// LocalProxy, PortAllocator, DatabaseOrchestrator, and TelemetryMonitor.
pub struct DevDockEngine {
    pub catalog: Arc<CatalogStore>,
    pub logs: Arc<LogStore>,
    pub processes: Arc<ProcessManager>,
    pub static_servers: Arc<StaticServerManager>,
    pub proxy: Arc<LocalProxyServer>,
    pub ports: Arc<PortAllocator>,
    pub databases: Arc<DatabaseOrchestrator>,
    pub telemetry: Arc<TelemetryMonitor>,
    pub inspector: Arc<FsProjectInspector>,
    pub extensions: Arc<ExtensionRegistry>,
    static_states: Mutex<HashMap<String, StaticServiceRuntime>>,
    service_routes: Mutex<HashMap<String, String>>,
    external_pids: Mutex<HashMap<String, u32>>,
}

impl DevDockEngine {
    pub fn initialize(db_path: &Path) -> DockResult<Self> {
        let catalog = Arc::new(CatalogStore::open(db_path)?);
        let settings = catalog.get_settings()?;
        let logs = Arc::new(LogStore::new(settings.default_eco_profile.log_buffer_lines));
        let processes = Arc::new(ProcessManager::new(Arc::clone(&logs)));
        let static_servers = Arc::new(StaticServerManager::new());
        let proxy = Arc::new(LocalProxyServer::new());
        let ports = Arc::new(PortAllocator::new());
        let databases = Arc::new(DatabaseOrchestrator::new(
            PathBuf::from(&settings.portable_db_dir),
            Arc::clone(&processes),
            Arc::clone(&logs),
        ));
        let telemetry = Arc::new(TelemetryMonitor::new());
        let inspector = Arc::new(FsProjectInspector::new());
        let ext_dir = db_path
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("extensions"))
            .unwrap_or_else(|| crate::models::default_app_root().join("extensions"));
        let extensions = Arc::new(ExtensionRegistry::new(Arc::clone(&catalog), ext_dir));

        Ok(Self {
            catalog,
            logs,
            processes,
            static_servers,
            proxy,
            ports,
            databases,
            telemetry,
            inspector,
            extensions,
            static_states: Mutex::new(HashMap::new()),
            service_routes: Mutex::new(HashMap::new()),
            external_pids: Mutex::new(HashMap::new()),
        })
    }

    /// Register DevDock's local REST API handler (`/_devdock/api/*`) on the embedded HTTP proxy.
    pub fn attach_platform_rest_api(self: &Arc<Self>) {
        let engine_weak = Arc::downgrade(self);
        self.proxy.set_platform_api_handler(Arc::new(move |_method, path| {
            let Some(eng) = engine_weak.upgrade() else {
                return (503, r#"{"error":"DevDock engine shutting down"}"#.to_string());
            };
            let (clean_path, query) = match path.split_once('?') {
                Some((p, q)) => (p, q),
                None => (path, ""),
            };
            match clean_path {
                "/_devdock/api/status" => match eng.runtime_snapshot(true) {
                    Ok(snap) => (200, serde_json::to_string_pretty(&snap).unwrap_or_default()),
                    Err(e) => (500, format!(r#"{{"error":"{}"}}"#, e)),
                },
                "/_devdock/api/projects" => match eng.list_projects() {
                    Ok(list) => (200, serde_json::to_string_pretty(&list).unwrap_or_default()),
                    Err(e) => (500, format!(r#"{{"error":"{}"}}"#, e)),
                },
                "/_devdock/api/extensions" => match eng.list_extensions() {
                    Ok(list) => (200, serde_json::to_string_pretty(&list).unwrap_or_default()),
                    Err(e) => (500, format!(r#"{{"error":"{}"}}"#, e)),
                },
                "/_devdock/api/ports" => match eng.list_active_ports() {
                    Ok(list) => (200, serde_json::to_string_pretty(&list).unwrap_or_default()),
                    Err(e) => (500, format!(r#"{{"error":"{}"}}"#, e)),
                },
                "/_devdock/api/openapi.json" => {
                    let eps = devdock_platform_endpoints();
                    let mut paths_obj = serde_json::Map::new();
                    for ep in eps {
                        let mut m_obj = serde_json::Map::new();
                        m_obj.insert(
                            ep.method.to_lowercase(),
                            serde_json::json!({
                                "tags": [ep.group],
                                "summary": ep.summary,
                                "responses": { "200": { "description": "OK" } }
                            }),
                        );
                        paths_obj.insert(ep.path, serde_json::Value::Object(m_obj));
                    }
                    let spec = serde_json::json!({
                        "openapi": "3.0.3",
                        "info": {
                            "title": "Ranway Local Platform REST API",
                            "version": "0.1.0",
                            "description": "Local REST API exposing linked projects, live CPU/RAM/GPU telemetry, extensions, and deep project inspections."
                        },
                        "paths": paths_obj
                    });
                    (200, serde_json::to_string_pretty(&spec).unwrap_or_default())
                }
                other if other.starts_with("/_devdock/api/projects/") => {
                    let tail = other.trim_start_matches("/_devdock/api/projects/");
                    if let Some(pid) = tail.strip_suffix("/inspect") {
                        let inc = query.contains("include_artifacts=true");
                        match eng.inspect_project_deep(pid, inc) {
                            Ok(rep) => (200, serde_json::to_string_pretty(&rep).unwrap_or_default()),
                            Err(e) => (404, format!(r#"{{"error":"{}"}}"#, e)),
                        }
                    } else {
                        match eng.catalog.get_project(tail) {
                            Ok(p) => (200, serde_json::to_string_pretty(&p).unwrap_or_default()),
                            Err(e) => (404, format!(r#"{{"error":"{}"}}"#, e)),
                        }
                    }
                }
                _ => (
                    404,
                    r#"{"error":"Unknown Ranway REST endpoint. See /_devdock/api/openapi.json"}"#
                        .to_string(),
                ),
            }
        }));
    }

    pub async fn start_background_services(&self) {
        let settings = self.catalog.get_settings().unwrap_or_default();
        if settings.proxy_enabled {
            if self.proxy.start(settings.proxy_port).await.is_err() {
                let _ = self.proxy.start(0).await;
            }
        }
        // Warm docker availability cache asynchronously without blocking UI startup
        let _ = self.databases.is_docker_available().await;
    }

    // --- Catalog & Discovery ---

    pub fn list_projects(&self) -> DockResult<Vec<Project>> {
        self.catalog.list_projects()
    }

    pub fn inspect_folder(&self, path: &Path) -> DockResult<Project> {
        inspect_project_folder(path)
    }

    pub fn scan_root(&self, root: &Path, max_depth: usize) -> DockResult<Vec<ScanCandidate>> {
        let linked: HashSet<String> = self
            .catalog
            .list_projects()?
            .into_iter()
            .map(|p| normalize_path_key(&p.root_path))
            .collect();
        scan_root_candidates(root, max_depth, &linked)
    }

    pub fn link_or_update_project(&self, project: Project) -> DockResult<Project> {
        if let Some(existing) = self.catalog.find_by_root_path(&project.root_path)? {
            if existing.id != project.id {
                let mut merged = project;
                merged.id = existing.id;
                merged.created_at = existing.created_at;
                return self.catalog.upsert_project(merged);
            }
        }
        self.catalog.upsert_project(project)
    }

    pub async fn unlink_project(&self, project_id: &str) -> DockResult<()> {
        let _ = self.stop_project(project_id).await;
        self.catalog.delete_project(project_id)
    }

    pub fn rescan_project(&self, project_id: &str) -> DockResult<Project> {
        let existing = self.catalog.get_project(project_id)?;
        let mut fresh = inspect_project_folder(Path::new(&existing.root_path))?;
        fresh.id = existing.id;
        fresh.name = existing.name;
        fresh.favorite = existing.favorite;
        fresh.auto_open_browser = existing.auto_open_browser;
        fresh.subdomain = existing.subdomain;
        fresh.eco_profile = existing.eco_profile;
        fresh.created_at = existing.created_at;
        fresh.last_launched_at = existing.last_launched_at;
        self.catalog.upsert_project(fresh)
    }

    // --- Full-Stack Dependency-Ordered Launch ---

    pub async fn start_project(&self, project_id: &str) -> DockResult<Vec<ServiceRuntimeState>> {
        let project = self.catalog.get_project(project_id)?;
        let root = PathBuf::from(&project.root_path);

        // Stage 1: Start all auto_start databases first
        for db in &project.databases {
            if db.auto_start {
                self.logs.push(
                    &project.id,
                    &db.id,
                    LogStream::System,
                    format!(
                        "[Ranway] Starting database {} ({:?})...",
                        db.name, db.provider
                    ),
                );
                self.databases.start_binding(db, &root).await?;
            }
        }

        // Stage 2: Order enabled services: Backends/Workers first, then Frontends/Static/Desktop/Scripts
        let mut ordered: Vec<&ServiceConfig> =
            project.services.iter().filter(|s| s.enabled).collect();
        ordered.sort_by_key(|s| match s.kind {
            ServiceKind::Backend => 0,
            ServiceKind::Worker => 1,
            ServiceKind::Frontend => 2,
            ServiceKind::StaticSite => 3,
            ServiceKind::Desktop => 4,
            ServiceKind::Script => 5,
        });

        let mut launched = Vec::new();
        for svc in ordered {
            let st = self.start_single_service(&project, svc).await?;
            // If this is a backend and another service depends on it, wait briefly for readiness
            let has_dependents = project
                .services
                .iter()
                .any(|other| other.enabled && other.depends_on.contains(&svc.id));
            if has_dependents {
                if let (Some(hc), Some(port)) = (&svc.health_check, st.resolved_port) {
                    let mut effective_hc = hc.clone();
                    effective_hc.port = port;
                    effective_hc.timeout_secs = effective_hc.timeout_secs.min(20);
                    self.logs.push(
                        &project.id,
                        &svc.id,
                        LogStream::System,
                        format!(
                            "[Ranway] Waiting for {} readiness on port {}...",
                            svc.name, port
                        ),
                    );
                    let _ = wait_for_health_check(&effective_hc).await;
                }
            }
            launched.push(st);
        }

        let _ = self.catalog.mark_launched(project_id);
        Ok(launched)
    }

    pub async fn start_service(
        &self,
        project_id: &str,
        service_id: &str,
    ) -> DockResult<ServiceRuntimeState> {
        let project = self.catalog.get_project(project_id)?;
        let svc = project
            .services
            .iter()
            .find(|s| s.id == service_id)
            .ok_or_else(|| DockError::NotFound(format!("Service {}", service_id)))?;
        self.start_single_service(&project, svc).await
    }

    async fn start_single_service(
        &self,
        project: &Project,
        svc: &ServiceConfig,
    ) -> DockResult<ServiceRuntimeState> {
        let root = PathBuf::from(&project.root_path);
        let work_dir = if svc.working_dir == "." || svc.working_dir.is_empty() {
            root.clone()
        } else {
            let candidate = PathBuf::from(&svc.working_dir);
            if candidate.is_absolute() {
                candidate
            } else {
                root.join(candidate)
            }
        };

        // Allocate conflict-free port when applicable
        let resolved_port = if svc.port.is_some() || svc.runtime == ServiceRuntime::RustStatic {
            let info = self.ports.allocate(&svc.id, svc.port, svc.auto_port)?;
            if info.reassigned {
                self.logs.push(
                    &project.id,
                    &svc.id,
                    LogStream::System,
                    format!(
                        "[Ranway] Port {} was busy; auto-assigned free port {}.",
                        info.requested_port, info.resolved_port
                    ),
                );
            }
            Some(info.resolved_port)
        } else {
            None
        };

        // Zero-Node Rust Static Server fast path
        if svc.runtime == ServiceRuntime::RustStatic {
            let port = resolved_port.unwrap_or(4100);
            let actual_port = self
                .static_servers
                .start_site(&svc.id, work_dir.clone(), port, svc.spa_fallback)
                .await?;
            let now = chrono::Utc::now().to_rfc3339();
            self.static_states.lock().unwrap().insert(
                svc.id.clone(),
                StaticServiceRuntime {
                    port: actual_port,
                    started_at: now.clone(),
                },
            );
            let proxy_url = self.register_proxy_route(project, svc, actual_port);
            self.logs.push(
                &project.id,
                &svc.id,
                LogStream::System,
                format!(
                    "[Ranway Static] Serving {} at http://127.0.0.1:{} (zero-Node Rust server)",
                    work_dir.display(),
                    actual_port
                ),
            );
            return Ok(ServiceRuntimeState {
                service_id: svc.id.clone(),
                project_id: project.id.clone(),
                status: RuntimeStatus::Running,
                external: false,
                pid: None,
                resolved_port: Some(actual_port),
                url: Some(format!(
                    "http://127.0.0.1:{}{}",
                    actual_port,
                    svc.open_url_path.as_deref().unwrap_or("/")
                )),
                proxy_url,
                started_at: Some(now),
                cpu_percent: 0.0,
                memory_mb: 0.5,
                gpu_memory_mb: 0.0,
                exit_code: None,
                last_error: None,
                process_count: 0,
            });
        }

        // Standard process spawn (with Eco Mode env & runtime selection)
        let raw_cmd = match svc.launch_mode {
            LaunchMode::Preview => svc
                .preview_command
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&svc.dev_command),
            LaunchMode::Dev => &svc.dev_command,
        };

        let effective_cmd = prepare_command(
            raw_cmd,
            &svc.runtime,
            &project.eco_profile,
            resolved_port,
            svc.port_arg_template.as_deref(),
        );

        let env_file_path = svc
            .env_file
            .as_deref()
            .map(|rel| {
                let p = work_dir.join(rel);
                if p.is_file() {
                    p
                } else {
                    root.join(rel)
                }
            });

        let env_map = build_service_env(
            env_file_path.as_deref(),
            &svc.extra_env,
            &project.eco_profile,
            &svc.runtime,
            svc.port_env_var.as_deref(),
            resolved_port,
        );

        let pid = self
            .processes
            .spawn_command(
                &project.id,
                &svc.id,
                &work_dir,
                &effective_cmd,
                &env_map,
                resolved_port,
            )
            .await?;

        let proxy_url = resolved_port.and_then(|p| self.register_proxy_route(project, svc, p));
        let url = resolved_port.map(|p| {
            format!(
                "http://127.0.0.1:{}{}",
                p,
                svc.open_url_path.as_deref().unwrap_or("/")
            )
        });

        Ok(ServiceRuntimeState {
            service_id: svc.id.clone(),
            project_id: project.id.clone(),
            status: RuntimeStatus::Running,
            external: false,
            pid: Some(pid),
            resolved_port,
            url,
            proxy_url,
            started_at: Some(chrono::Utc::now().to_rfc3339()),
            cpu_percent: 0.0,
            memory_mb: 0.0,
            gpu_memory_mb: 0.0,
            exit_code: None,
            last_error: None,
            process_count: 1,
        })
    }

    fn register_proxy_route(
        &self,
        project: &Project,
        svc: &ServiceConfig,
        port: u16,
    ) -> Option<String> {
        let proxy_port = self.proxy.active_port()?;
        let base_slug = project.subdomain.as_deref().filter(|s| !s.is_empty())?;
        let route_slug = if matches!(svc.kind, ServiceKind::Frontend | ServiceKind::StaticSite)
            || project.services.len() == 1
        {
            base_slug.to_string()
        } else {
            format!("{}-{}", base_slug, crate::detector::slugify(&svc.name))
        };
        self.proxy.register_route(&route_slug, port);
        self.service_routes
            .lock()
            .unwrap()
            .insert(svc.id.clone(), route_slug.clone());
        Some(format!("http://{}.localhost:{}", route_slug, proxy_port))
    }

    pub async fn stop_service(&self, service_id: &str) -> DockResult<()> {
        if self.static_servers.stop_site(service_id) {
            self.static_states.lock().unwrap().remove(service_id);
        }
        let _ = self.processes.stop(service_id).await;
        if let Some(ext_pid) = self.external_pids.lock().unwrap().remove(service_id) {
            let _ = crate::network::kill_external_pid(ext_pid);
        }
        self.ports.release(service_id);
        if let Some(slug) = self.service_routes.lock().unwrap().remove(service_id) {
            self.proxy.unregister_route(&slug);
        }
        Ok(())
    }

    pub async fn stop_project(&self, project_id: &str) -> DockResult<()> {
        let project = self.catalog.get_project(project_id)?;
        for svc in &project.services {
            let _ = self.stop_service(&svc.id).await;
        }
        for db in &project.databases {
            let _ = self.databases.release_binding(db).await;
        }
        Ok(())
    }

    pub async fn stop_all(&self) {
        self.static_servers.stop_all();
        self.static_states.lock().unwrap().clear();
        self.processes.stop_all().await;
        self.databases.stop_all().await;
        let routes: Vec<String> = self
            .service_routes
            .lock()
            .unwrap()
            .drain()
            .map(|(_, v)| v)
            .collect();
        for slug in routes {
            self.proxy.unregister_route(&slug);
        }
    }

    pub async fn shutdown(&self) {
        self.stop_all().await;
        self.proxy.stop();
    }

    // --- Runtime Snapshots & Telemetry ---

    pub fn runtime_snapshot(&self, include_process_metrics: bool) -> DockResult<RuntimeSnapshot> {
        let projects = self.catalog.list_projects()?;
        let static_guard = self.static_states.lock().unwrap().clone();
        let route_guard = self.service_routes.lock().unwrap().clone();
        let proxy_port = self.proxy.active_port();

        let proc_pids = self.processes.running_pids();
        let db_pids = self.databases.running_pids();
        let static_ids: HashSet<String> = static_guard.keys().cloned().collect();

        let mut services_out = Vec::new();
        let mut active_projects = HashSet::new();
        let mut running_services_count = 0usize;

        for proj in &projects {
            for svc in &proj.services {
                if let Some(st) = static_guard.get(&svc.id) {
                    active_projects.insert(proj.id.clone());
                    running_services_count += 1;
                    let proxy_url = proxy_port.and_then(|pp| {
                        route_guard
                            .get(&svc.id)
                            .map(|slug| format!("http://{}.localhost:{}", slug, pp))
                    });
                    services_out.push(ServiceRuntimeState {
                        service_id: svc.id.clone(),
                        project_id: proj.id.clone(),
                        status: RuntimeStatus::Running,
                        external: false,
                        pid: None,
                        resolved_port: Some(st.port),
                        url: Some(format!(
                            "http://127.0.0.1:{}{}",
                            st.port,
                            svc.open_url_path.as_deref().unwrap_or("/")
                        )),
                        proxy_url,
                        started_at: Some(st.started_at.clone()),
                        cpu_percent: 0.0,
                        memory_mb: 0.4,
                        gpu_memory_mb: 0.0,
                        exit_code: None,
                        last_error: None,
                        process_count: 0,
                    });
                } else if let Some((status, pid, rport, started_at, exit_code, last_error)) =
                    self.processes.snapshot(&svc.id)
                {
                    let is_alive = matches!(status, RuntimeStatus::Running | RuntimeStatus::Starting);
                    if is_alive {
                        active_projects.insert(proj.id.clone());
                        running_services_count += 1;
                    }
                    let proxy_url = if is_alive {
                        proxy_port.and_then(|pp| {
                            route_guard
                                .get(&svc.id)
                                .map(|slug| format!("http://{}.localhost:{}", slug, pp))
                        })
                    } else {
                        None
                    };
                    let url = if is_alive {
                        rport.map(|p| {
                            format!(
                                "http://127.0.0.1:{}{}",
                                p,
                                svc.open_url_path.as_deref().unwrap_or("/")
                            )
                        })
                    } else {
                        None
                    };
                    services_out.push(ServiceRuntimeState {
                        service_id: svc.id.clone(),
                        project_id: proj.id.clone(),
                        status,
                        external: false,
                        pid: if is_alive { Some(pid) } else { None },
                        resolved_port: rport,
                        url,
                        proxy_url,
                        started_at: Some(started_at),
                        cpu_percent: 0.0,
                        memory_mb: 0.0,
                        gpu_memory_mb: 0.0,
                        exit_code,
                        last_error,
                        process_count: if is_alive { 1 } else { 0 },
                    });
                }
            }
        }

        let mut dbs_out: Vec<DatabaseRuntimeState> = self.databases.runtime_states();
        let running_dbs = dbs_out
            .iter()
            .filter(|d| d.status == RuntimeStatus::Running)
            .count();

        let (svc_usage, db_usage, external_matches, telemetry) = if include_process_metrics {
            let listening_by_pid = crate::network::listening_ports_by_pid();
            let all_listening_ports: HashSet<u16> = listening_by_pid
                .values()
                .flat_map(|ps| ps.iter().copied())
                .collect();
            for proj in &projects {
                for db in &proj.databases {
                    if db.port > 0
                        && all_listening_ports.contains(&db.port)
                        && !dbs_out.iter().any(|d| d.binding_id == db.id)
                    {
                        dbs_out.push(DatabaseRuntimeState {
                            binding_id: db.id.clone(),
                            project_id: proj.id.clone(),
                            engine: db.engine.clone(),
                            provider: db.provider.clone(),
                            status: RuntimeStatus::Running,
                            pid: None,
                            resolved_port: db.port,
                            cpu_percent: 0.0,
                            memory_mb: 0.0,
                            active_consumers: 1,
                            last_error: None,
                        });
                    }
                }
            }
            let updated_running_dbs = dbs_out
                .iter()
                .filter(|d| d.status == RuntimeStatus::Running)
                .count();
            self.telemetry.sample_with_external(
                &projects,
                &proc_pids,
                &static_ids,
                &db_pids,
                &listening_by_pid,
                updated_running_dbs,
                self.databases.cached_docker_available(),
            )
        } else {
            (
                HashMap::new(),
                HashMap::new(),
                Vec::new(),
                crate::models::SystemTelemetry {
                    total_ram_mb: 0.0,
                    used_ram_mb: 0.0,
                    global_cpu_percent: 0.0,
                    gpu_available: false,
                    gpu_name: None,
                    gpu_util_percent: 0.0,
                    vram_used_mb: 0.0,
                    vram_total_mb: 0.0,
                    gpu_temp_c: None,
                    devdock_ram_mb: 0.0,
                    devdock_cpu_percent: 0.0,
                    managed_ram_mb: 0.0,
                    managed_cpu_percent: 0.0,
                    running_projects: active_projects.len(),
                    running_services: running_services_count,
                    external_running_services: 0,
                    running_databases: running_dbs,
                    docker_available: self.databases.cached_docker_available(),
                },
            )
        };

        for svc in &mut services_out {
            if let Some(u) = svc_usage.get(&svc.service_id) {
                svc.cpu_percent = u.cpu_percent;
                svc.memory_mb = u.memory_mb;
                svc.gpu_memory_mb = u.gpu_memory_mb;
                svc.process_count = u.process_count;
            }
        }
        for db in &mut dbs_out {
            if let Some(u) = db_usage.get(&db.binding_id) {
                db.cpu_percent = u.cpu_percent;
                db.memory_mb = u.memory_mb;
            }
        }

        // Merge externally launched instances of linked services & update external PID map
        let mut ext_pid_cache = HashMap::new();
        for ext in external_matches {
            ext_pid_cache.insert(ext.service_id.clone(), ext.pid);
            let open_path = projects
                .iter()
                .find(|p| p.id == ext.project_id)
                .and_then(|p| p.services.iter().find(|s| s.id == ext.service_id))
                .and_then(|s| s.open_url_path.as_deref())
                .unwrap_or("/");
            let url = ext
                .resolved_port
                .map(|port| format!("http://127.0.0.1:{}{}", port, open_path));

            // Replace any stopped/stale entry for this service_id
            services_out.retain(|s| s.service_id != ext.service_id);
            services_out.push(ServiceRuntimeState {
                service_id: ext.service_id,
                project_id: ext.project_id,
                status: RuntimeStatus::Running,
                external: true,
                pid: Some(ext.pid),
                resolved_port: ext.resolved_port,
                url,
                proxy_url: None,
                started_at: None,
                cpu_percent: ext.usage.cpu_percent,
                memory_mb: ext.usage.memory_mb,
                gpu_memory_mb: ext.usage.gpu_memory_mb,
                exit_code: None,
                last_error: None,
                process_count: ext.usage.process_count,
            });
        }
        *self.external_pids.lock().unwrap() = ext_pid_cache;

        Ok(RuntimeSnapshot {
            services: services_out,
            databases: dbs_out,
            telemetry,
        })
    }

    // --- Logs, Env, Presets, Settings, Portable DBs ---

    pub fn get_logs(&self, service_id: &str, after_id: Option<u64>, limit: usize) -> Vec<LogEntry> {
        self.logs.get_logs(service_id, after_id, limit)
    }

    pub fn get_project_logs(&self, project_id: &str, limit: usize) -> Vec<LogEntry> {
        self.logs.get_project_logs(project_id, limit)
    }

    pub fn clear_logs(&self, service_id: &str) {
        self.logs.clear(service_id);
    }

    pub fn read_project_env(&self, project_id: &str, rel_file: &str) -> DockResult<Vec<EnvEntry>> {
        let project = self.catalog.get_project(project_id)?;
        let path = PathBuf::from(&project.root_path).join(rel_file);
        read_env_file(&path)
    }

    pub fn write_project_env(
        &self,
        project_id: &str,
        rel_file: &str,
        entries: &[EnvEntry],
    ) -> DockResult<()> {
        let project = self.catalog.get_project(project_id)?;
        let path = PathBuf::from(&project.root_path).join(rel_file);
        write_env_file(&path, entries)
    }

    pub fn list_portable_databases(&self) -> Vec<PortableEngineStatus> {
        self.databases.list_portable_engines()
    }

    pub async fn install_portable_database(
        &self,
        engine: DatabaseEngine,
    ) -> DockResult<PortableEngineStatus> {
        self.databases.install_portable_engine(engine).await
    }

    pub async fn start_portable_database(
        &self,
        engine: DatabaseEngine,
        port: Option<u16>,
    ) -> DockResult<()> {
        self.databases.start_portable_standalone(engine, port).await
    }

    pub async fn stop_portable_database(&self, engine: DatabaseEngine) -> DockResult<()> {
        self.databases.stop_portable_standalone(engine).await
    }

    pub async fn uninstall_portable_database(
        &self,
        engine: DatabaseEngine,
        purge_data: bool,
    ) -> DockResult<()> {
        self.databases
            .uninstall_portable_engine(engine, purge_data)
            .await
    }

    pub fn list_active_ports(&self) -> DockResult<Vec<crate::models::ListeningPortInfo>> {
        let mut managed: HashMap<u16, String> = HashMap::new();
        if let Some(pp) = self.proxy.active_port() {
            managed.insert(pp, "Ranway Local Proxy (*.localhost)".to_string());
        }
        if let Ok(projects) = self.catalog.list_projects() {
            let static_guard = self.static_states.lock().unwrap();
            for p in &projects {
                for s in &p.services {
                    if let Some(st) = static_guard.get(&s.id) {
                        managed.insert(st.port, format!("{} · {}", p.name, s.name));
                    } else if let Some((_, _, Some(port), _, _, _)) = self.processes.snapshot(&s.id) {
                        managed.insert(port, format!("{} · {}", p.name, s.name));
                    }
                }
            }
        }
        for db in self.databases.runtime_states() {
            if db.resolved_port > 0 {
                managed.insert(
                    db.resolved_port,
                    format!("DB · {}", db.engine.display_name()),
                );
            }
        }
        crate::network::list_listening_ports(&managed)
    }

    pub fn kill_external_pid(&self, pid: u32) -> DockResult<()> {
        crate::network::kill_external_pid(pid)
    }

    // --- Extensions & Deep Project Inspector ---

    pub fn list_extensions(&self) -> DockResult<Vec<ExtensionManifest>> {
        self.extensions.list_extensions()
    }

    pub fn set_extension_enabled(&self, id: &str, enabled: bool) -> DockResult<ExtensionManifest> {
        self.extensions.set_enabled(id, enabled)
    }

    pub fn create_custom_extension(
        &self,
        name: &str,
        description: &str,
        command: String,
    ) -> DockResult<ExtensionManifest> {
        self.extensions
            .create_custom_extension(name, description, command)
    }

    pub async fn run_extension_action(
        &self,
        project_id: &str,
        extension_id: &str,
        action_id: &str,
    ) -> DockResult<u32> {
        let project = self.catalog.get_project(project_id)?;
        let ext = self
            .extensions
            .list_extensions()?
            .into_iter()
            .find(|e| e.id == extension_id)
            .ok_or_else(|| DockError::NotFound(format!("Extension {}", extension_id)))?;
        let action = ext
            .actions
            .iter()
            .find(|a| a.id == action_id)
            .ok_or_else(|| DockError::NotFound(format!("Action {}", action_id)))?;
        let svc_key = format!("ext:{}:{}", extension_id, project_id);
        self.processes
            .spawn_command(
                project_id,
                &svc_key,
                Path::new(&project.root_path),
                &action.command,
                &std::collections::BTreeMap::new(),
                None,
            )
            .await
    }

    pub fn inspect_project_deep(
        &self,
        project_id: &str,
        include_artifacts: bool,
    ) -> DockResult<ProjectInspection> {
        let project = self.catalog.get_project(project_id)?;
        let mut report = self.inspector.inspect_project(&project, include_artifacts)?;

        // Hydrate 3D topology nodes & edges with real live runtime status and RAM!
        if let Ok(snap) = self.runtime_snapshot(true) {
            let mut active_ids = HashSet::new();
            for node in &mut report.nodes_3d {
                if let Some(st) = snap.services.iter().find(|s| s.service_id == node.id) {
                    if matches!(st.status, RuntimeStatus::Running | RuntimeStatus::Starting) {
                        node.active = true;
                        node.memory_mb = st.memory_mb;
                        node.cpu_percent = st.cpu_percent;
                        if let Some(rp) = st.resolved_port {
                            node.port = Some(rp);
                        }
                        active_ids.insert(node.id.clone());
                    }
                } else if let Some(db) = snap.databases.iter().find(|d| d.binding_id == node.id) {
                    if db.status == RuntimeStatus::Running {
                        node.active = true;
                        node.memory_mb = db.memory_mb;
                        node.cpu_percent = db.cpu_percent;
                        active_ids.insert(node.id.clone());
                    }
                }
            }
            for edge in &mut report.edges_3d {
                if active_ids.contains(&edge.from) || active_ids.contains(&edge.to) {
                    edge.active = true;
                }
            }
        }
        Ok(report)
    }

    pub fn list_platform_api_endpoints(&self) -> Vec<ApiEndpoint> {
        devdock_platform_endpoints()
    }

    pub async fn probe_api(&self, req: ApiProbeRequest) -> DockResult<ApiProbeResponse> {
        execute_api_probe(&req).await
    }

    pub fn proxy_base_url(&self) -> String {
        let port = self.proxy.active_port().unwrap_or(7777);
        format!("http://127.0.0.1:{}", port)
    }

    pub fn read_project_file(
        &self,
        project_id: &str,
        rel_path: &str,
    ) -> DockResult<ProjectFileContent> {
        let project = self.catalog.get_project(project_id)?;
        self.inspector.read_project_file(&project, rel_path)
    }

    pub fn write_project_file(
        &self,
        project_id: &str,
        rel_path: &str,
        content: &str,
    ) -> DockResult<ProjectFileContent> {
        let project = self.catalog.get_project(project_id)?;
        self.inspector.write_project_file(&project, rel_path, content)
    }

    pub fn search_project_content(
        &self,
        project_id: &str,
        query: &str,
        max_results: usize,
    ) -> DockResult<Vec<CodeSearchMatch>> {
        let project = self.catalog.get_project(project_id)?;
        self.inspector
            .search_project_content(&project, query, max_results)
    }

    pub fn list_presets(&self) -> DockResult<Vec<LaunchPreset>> {
        self.catalog.list_presets()
    }

    pub fn save_preset(&self, preset: LaunchPreset) -> DockResult<LaunchPreset> {
        self.catalog.upsert_preset(preset)
    }

    pub fn delete_preset(&self, id: &str) -> DockResult<()> {
        self.catalog.delete_preset(id)
    }

    pub fn get_settings(&self) -> DockResult<AppSettings> {
        self.catalog.get_settings()
    }

    pub fn save_settings(&self, settings: &AppSettings) -> DockResult<()> {
        self.catalog.save_settings(settings)?;
        self.databases
            .set_portable_root(PathBuf::from(&settings.portable_db_dir));
        Ok(())
    }
}

fn prepare_command(
    raw_cmd: &str,
    runtime: &ServiceRuntime,
    eco: &crate::models::EcoProfile,
    resolved_port: Option<u16>,
    port_arg_template: Option<&str>,
) -> String {
    let mut cmd = raw_cmd.to_string();

    // Optionally swap `npm run` -> `bun run` when Eco Mode prefers Bun
    if eco.prefer_bun
        && matches!(runtime, ServiceRuntime::Npm)
        && cmd.starts_with("npm run ")
    {
        cmd = cmd.replacen("npm run ", "bun run ", 1);
    }

    if let Some(port) = resolved_port {
        let port_str = port.to_string();
        if cmd.contains("{port}") {
            cmd = cmd.replace("{port}", &port_str);
        } else if let Some(tpl) = port_arg_template {
            if !tpl.trim().is_empty() {
                cmd = format!("{} {}", cmd, tpl.replace("{port}", &port_str));
            }
        }
    } else {
        cmd = cmd.replace(" -- --port {port}", "").replace(" --port {port}", "");
    }

    cmd
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn links_and_launches_two_static_projects_simultaneously_without_port_collision() {
        let tmp = tempdir().unwrap();
        let db_path = tmp.path().join("catalog.db");
        let engine = DevDockEngine::initialize(&db_path).unwrap();

        let site_a = tmp.path().join("site-alpha");
        let site_b = tmp.path().join("site-beta");
        std::fs::create_dir_all(&site_a).unwrap();
        std::fs::create_dir_all(&site_b).unwrap();
        std::fs::write(site_a.join("index.html"), "ALPHA_OK").unwrap();
        std::fs::write(site_b.join("index.html"), "BETA_OK").unwrap();

        let mut p_a = engine.inspect_folder(&site_a).unwrap();
        p_a.services[0].port = Some(46210);
        let p_a = engine.link_or_update_project(p_a).unwrap();

        let mut p_b = engine.inspect_folder(&site_b).unwrap();
        p_b.services[0].port = Some(46210); // Same preferred port!
        let p_b = engine.link_or_update_project(p_b).unwrap();

        let st_a = engine.start_project(&p_a.id).await.unwrap();
        let st_b = engine.start_project(&p_b.id).await.unwrap();

        let port_a = st_a[0].resolved_port.unwrap();
        let port_b = st_b[0].resolved_port.unwrap();
        assert_ne!(port_a, port_b);

        let body_a = reqwest::get(format!("http://127.0.0.1:{}/", port_a))
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        let body_b = reqwest::get(format!("http://127.0.0.1:{}/", port_b))
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(body_a, "ALPHA_OK");
        assert_eq!(body_b, "BETA_OK");

        engine.shutdown().await;
    }

    #[tokio::test]
    async fn platform_rest_api_serves_status_projects_and_openapi_over_http() {
        let tmp = tempdir().unwrap();
        let db_path = tmp.path().join("catalog.db");
        let engine = Arc::new(DevDockEngine::initialize(&db_path).unwrap());
        engine.attach_platform_rest_api();
        let port = engine.proxy.start(0).await.unwrap();

        let openapi_resp = reqwest::get(format!("http://127.0.0.1:{}/_devdock/api/openapi.json", port))
            .await
            .unwrap();
        assert_eq!(openapi_resp.status().as_u16(), 200);
        let openapi_json: serde_json::Value = openapi_resp.json().await.unwrap();
        assert_eq!(openapi_json["openapi"], "3.0.3");
        assert!(openapi_json["paths"]["/_devdock/api/projects"].is_object());

        let ext_resp = reqwest::get(format!("http://127.0.0.1:{}/_devdock/api/extensions", port))
            .await
            .unwrap();
        assert_eq!(ext_resp.status().as_u16(), 200);
        let exts: Vec<ExtensionManifest> = ext_resp.json().await.unwrap();
        assert!(exts.iter().any(|e| e.id == "project-inspector"));

        engine.shutdown().await;
    }
}
