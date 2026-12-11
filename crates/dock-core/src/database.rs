use crate::error::{DockError, DockResult};
use crate::models::{
    DatabaseBinding, DatabaseEngine, DatabaseProvider, DatabaseRuntimeState, DbInstallProgress,
    HealthCheck, HealthCheckKind, LogStream, PortableEngineStatus, RuntimeStatus,
};
use crate::process::{wait_for_health_check, LogStore, ProcessManager};
use futures_util::StreamExt;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::broadcast;

#[derive(Debug, Clone)]
struct PortableSpec {
    engine: DatabaseEngine,
    slug: &'static str,
    version: &'static str,
    download_url: &'static str,
    server_exe_candidates: &'static [&'static str],
}

const PORTABLE_SPECS: &[PortableSpec] = &[
    PortableSpec {
        engine: DatabaseEngine::Postgresql,
        slug: "postgresql",
        version: "16.6-1",
        download_url: "https://get.enterprisedb.com/postgresql/postgresql-16.6-1-windows-x64-binaries.zip",
        server_exe_candidates: &["pgsql\\bin\\postgres.exe", "bin\\postgres.exe"],
    },
    PortableSpec {
        engine: DatabaseEngine::Mariadb,
        slug: "mariadb",
        version: "11.4.4",
        download_url: "https://archive.mariadb.org/mariadb-11.4.4/winx64-packages/mariadb-11.4.4-winx64.zip",
        server_exe_candidates: &["bin\\mariadbd.exe", "bin\\mysqld.exe"],
    },
    PortableSpec {
        engine: DatabaseEngine::Mysql,
        slug: "mysql",
        version: "8.4.3",
        download_url: "https://cdn.mysql.com/archives/mysql-8.4/mysql-8.4.3-winx64.zip",
        server_exe_candidates: &["bin\\mysqld.exe"],
    },
    PortableSpec {
        engine: DatabaseEngine::Mongodb,
        slug: "mongodb",
        version: "8.0.4",
        download_url: "https://fastdl.mongodb.org/windows/mongodb-windows-x86_64-8.0.4.zip",
        server_exe_candidates: &["bin\\mongod.exe"],
    },
];

fn download_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Ranway/0.1")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

fn spec_for(engine: &DatabaseEngine) -> Option<&'static PortableSpec> {
    PORTABLE_SPECS.iter().find(|s| &s.engine == engine)
}

fn tcp_hc(host: &str, port: u16, timeout_secs: u64) -> HealthCheck {
    HealthCheck {
        kind: HealthCheckKind::Tcp,
        host: host.to_string(),
        port,
        path: None,
        timeout_secs,
    }
}

struct ActiveDbEntry {
    binding_id: String,
    project_id: String,
    engine: DatabaseEngine,
    provider: DatabaseProvider,
    port: u16,
    status: RuntimeStatus,
    pid: Option<u32>,
    service_proc_key: Option<String>,
    compose_root: Option<PathBuf>,
    compose_file: Option<String>,
    container_name: Option<String>,
    consumers: HashSet<String>,
    last_error: Option<String>,
}

pub struct DatabaseOrchestrator {
    portable_root: Mutex<PathBuf>,
    proc_mgr: Arc<ProcessManager>,
    logs: Arc<LogStore>,
    active: Mutex<HashMap<String, ActiveDbEntry>>,
    docker_cache: Mutex<Option<(std::time::Instant, bool)>>,
    size_cache: Mutex<HashMap<&'static str, f64>>,
    progress_tx: broadcast::Sender<DbInstallProgress>,
}

impl DatabaseOrchestrator {
    pub fn new(portable_root: PathBuf, proc_mgr: Arc<ProcessManager>, logs: Arc<LogStore>) -> Self {
        let (progress_tx, _) = broadcast::channel(64);
        Self {
            portable_root: Mutex::new(portable_root),
            proc_mgr,
            logs,
            active: Mutex::new(HashMap::new()),
            docker_cache: Mutex::new(None),
            size_cache: Mutex::new(HashMap::new()),
            progress_tx,
        }
    }

    pub fn subscribe_progress(&self) -> broadcast::Receiver<DbInstallProgress> {
        self.progress_tx.subscribe()
    }

    fn emit_progress(&self, engine: &DatabaseEngine, stage: &str, dl: f64, total: f64, pct: f32, msg: String) {
        let _ = self.progress_tx.send(DbInstallProgress {
            engine: engine.clone(),
            stage: stage.to_string(),
            downloaded_mb: (dl * 10.0).round() / 10.0,
            total_mb: (total * 10.0).round() / 10.0,
            percent: (pct * 10.0).round() / 10.0,
            message: msg,
        });
    }

    pub fn set_portable_root(&self, root: PathBuf) {
        *self.portable_root.lock().unwrap() = root;
        self.size_cache.lock().unwrap().clear();
    }

    pub fn portable_root(&self) -> PathBuf {
        self.portable_root.lock().unwrap().clone()
    }

    /// Check whether Docker Desktop daemon is currently responsive (cached for 8s to stay zero-overhead).
    pub async fn is_docker_available(&self) -> bool {
        if let Some((ts, val)) = *self.docker_cache.lock().unwrap() {
            if ts.elapsed().as_secs() < 8 {
                return val;
            }
        }
        let mut cmd = hidden_command("docker");
        cmd.args(["info", "--format", "{{.ServerVersion}}"]);
        let ok = tokio::time::timeout(std::time::Duration::from_secs(3), cmd.output())
            .await
            .ok()
            .and_then(|r| r.ok())
            .is_some_and(|out| out.status.success());
        *self.docker_cache.lock().unwrap() = Some((std::time::Instant::now(), ok));
        ok
    }

    pub fn cached_docker_available(&self) -> bool {
        self.docker_cache.lock().unwrap().map(|(_, v)| v).unwrap_or(false)
    }

    /// List status of all 4 portable Windows database engines (PostgreSQL, MariaDB, MySQL, MongoDB).
    pub fn list_portable_engines(&self) -> Vec<PortableEngineStatus> {
        let base = self.portable_root();
        let active_guard = self.active.lock().unwrap();
        let mut sizes = self.size_cache.lock().unwrap();

        PORTABLE_SPECS
            .iter()
            .map(|spec| {
                let install_dir = base.join(spec.slug);
                let data_dir = base.join("data").join(spec.slug);
                let binary = find_binary_in_tree(&install_dir, spec.server_exe_candidates);
                let installed = binary.is_some();
                let active_entry = active_guard.get(&portable_shared_key(&spec.engine));
                let running = active_entry
                    .is_some_and(|e| matches!(e.status, RuntimeStatus::Running | RuntimeStatus::Starting));
                let size_mb = if installed {
                    *sizes.entry(spec.slug).or_insert_with(|| dir_size_mb(&install_dir))
                } else {
                    sizes.remove(spec.slug);
                    0.0
                };
                PortableEngineStatus {
                    engine: spec.engine.clone(),
                    display_name: spec.engine.display_name().to_string(),
                    version: spec.version.to_string(),
                    installed,
                    install_dir: install_dir.to_string_lossy().to_string(),
                    data_dir: data_dir.to_string_lossy().to_string(),
                    binary_path: binary.map(|p| p.to_string_lossy().to_string()),
                    download_url: spec.download_url.to_string(),
                    default_port: spec.engine.default_port(),
                    running,
                    pid: active_entry.and_then(|e| e.pid),
                    memory_mb: 0.0,
                    size_mb,
                }
            })
            .collect()
    }

    /// Download and extract an official portable Windows DB archive into `<portable_root>/<engine>`.
    pub async fn install_portable_engine(&self, engine: DatabaseEngine) -> DockResult<PortableEngineStatus> {
        let spec = spec_for(&engine).ok_or_else(|| {
            DockError::DatabaseEngine(format!("Portable Windows binary is not defined for {:?}", engine))
        })?;

        let base = self.portable_root();
        let install_dir = base.join(spec.slug);
        let downloads_dir = base.join("_downloads");
        tokio::fs::create_dir_all(&install_dir).await?;
        tokio::fs::create_dir_all(&downloads_dir).await?;

        let zip_path = downloads_dir.join(format!("{}-{}.zip", spec.slug, spec.version));
        let log_key = portable_shared_key(&engine);
        self.logs.push(
            "system",
            &log_key,
            LogStream::System,
            format!("[Ranway DB] Downloading {} {} from {}...", spec.engine.display_name(), spec.version, spec.download_url),
        );
        self.emit_progress(
            &engine,
            "downloading",
            0.0,
            0.0,
            0.0,
            format!("Connecting to download {} {}...", spec.engine.display_name(), spec.version),
        );

        let resp = download_client().get(spec.download_url).send().await?;
        if !resp.status().is_success() {
            let msg = format!("HTTP {} while downloading archive", resp.status());
            self.emit_progress(&engine, "error", 0.0, 0.0, 0.0, msg);
            return Err(DockError::DatabaseEngine(format!(
                "Download failed with HTTP {} for {}",
                resp.status(),
                spec.download_url
            )));
        }

        let total_bytes = resp.content_length().unwrap_or(0);
        let total_mb = (total_bytes as f64) / (1024.0 * 1024.0);
        let mut downloaded_bytes: u64 = 0;
        let mut last_emit = std::time::Instant::now();
        let mut file = tokio::fs::File::create(&zip_path).await?;
        let mut stream = resp.bytes_stream();

        while let Some(chunk) = stream.next().await {
            let bytes = chunk?;
            downloaded_bytes += bytes.len() as u64;
            file.write_all(&bytes).await?;
            if last_emit.elapsed().as_millis() >= 250 {
                let dl_mb = (downloaded_bytes as f64) / (1024.0 * 1024.0);
                let pct = if total_bytes > 0 { ((downloaded_bytes as f64 / total_bytes as f64) * 85.0) as f32 } else { 0.0 };
                self.emit_progress(&engine, "downloading", dl_mb, total_mb, pct, format!("Downloading {:.1} / {:.1} MB...", dl_mb, total_mb));
                last_emit = std::time::Instant::now();
            }
        }
        file.flush().await?;
        drop(file);

        self.emit_progress(
            &engine,
            "extracting",
            total_mb,
            total_mb,
            88.0,
            format!("Extracting {} into {}...", spec.engine.display_name(), install_dir.display()),
        );
        self.logs.push("system", &log_key, LogStream::System, format!("[Ranway DB] Extracting archive into {}...", install_dir.display()));

        let (zip_clone, dest_clone) = (zip_path.clone(), install_dir.clone());
        tokio::task::spawn_blocking(move || extract_zip(&zip_clone, &dest_clone))
            .await
            .map_err(|e| DockError::DatabaseEngine(format!("Extract join error: {}", e)))??;
        let _ = tokio::fs::remove_file(&zip_path).await;
        self.size_cache.lock().unwrap().remove(spec.slug);

        self.emit_progress(&engine, "done", total_mb, total_mb, 100.0, format!("{} {} installed cleanly", spec.engine.display_name(), spec.version));
        self.logs.push("system", &log_key, LogStream::System, format!("[Ranway DB] {} {} installed cleanly (zero Windows services).", spec.engine.display_name(), spec.version));

        self.list_portable_engines()
            .into_iter()
            .find(|s| s.engine == engine)
            .ok_or_else(|| DockError::DatabaseEngine("Installed engine status missing".into()))
    }

    pub async fn uninstall_portable_engine(&self, engine: DatabaseEngine, purge_data: bool) -> DockResult<()> {
        let spec = spec_for(&engine).ok_or_else(|| DockError::DatabaseEngine("Unsupported portable engine".into()))?;
        let _ = self.stop_portable_standalone(engine).await;
        let base = self.portable_root();
        let install_dir = base.join(spec.slug);
        if install_dir.exists() {
            tokio::fs::remove_dir_all(&install_dir).await?;
        }
        if purge_data {
            let data_dir = base.join("data").join(spec.slug);
            if data_dir.exists() {
                tokio::fs::remove_dir_all(&data_dir).await?;
            }
        }
        self.size_cache.lock().unwrap().remove(spec.slug);
        Ok(())
    }

    pub async fn start_portable_standalone(&self, engine: DatabaseEngine, port: Option<u16>) -> DockResult<()> {
        let binding = DatabaseBinding {
            id: portable_shared_key(&engine),
            project_id: "system".into(),
            name: format!("{} (Portable)", engine.display_name()),
            port: port.unwrap_or_else(|| engine.default_port()),
            provider: DatabaseProvider::Portable,
            engine,
            host: "127.0.0.1".into(),
            database_name: "app".into(),
            username: "root".into(),
            password: "root".into(),
            compose_file: None,
            compose_services: Vec::new(),
            compose_profiles: Vec::new(),
            container_name: None,
            connection_uri: None,
            auto_start: true,
            auto_stop_when_unused: false,
        };
        self.start_binding(&binding, Path::new(".")).await
    }

    pub async fn stop_portable_standalone(&self, engine: DatabaseEngine) -> DockResult<()> {
        self.force_stop_key(&portable_shared_key(&engine)).await
    }

    pub async fn start_binding(&self, binding: &DatabaseBinding, project_root: &Path) -> DockResult<()> {
        let key = binding_runtime_key(binding);
        {
            let mut guard = self.active.lock().unwrap();
            if let Some(existing) = guard.get_mut(&key) {
                if existing.status == RuntimeStatus::Running {
                    existing.consumers.insert(binding.project_id.clone());
                    self.logs.push(
                        &binding.project_id,
                        &binding.id,
                        LogStream::System,
                        format!(
                            "[Ranway DB] Reusing already-running {} on port {} ({} active project(s)).",
                            binding.engine.display_name(),
                            existing.port,
                            existing.consumers.len()
                        ),
                    );
                    return Ok(());
                }
            }
        }

        if binding.engine == DatabaseEngine::Sqlite {
            self.record_running(&key, binding, None, None, None, None, None);
            return Ok(());
        }

        match binding.provider {
            DatabaseProvider::External => self.start_external(binding, &key).await,
            DatabaseProvider::Portable => self.start_portable(binding, &key).await,
            DatabaseProvider::DockerCompose => self.start_docker_compose(binding, project_root, &key).await,
            DatabaseProvider::DockerShared => self.start_docker_shared(binding, &key).await,
        }
    }

    async fn start_external(&self, binding: &DatabaseBinding, key: &str) -> DockResult<()> {
        if let Some(ref cname) = binding.container_name {
            if !cname.is_empty() && self.is_docker_available().await {
                let _ = hidden_command("docker").args(["start", cname]).output().await;
            }
        }
        if binding.port == 0 || wait_for_health_check(&tcp_hc(&binding.host, binding.port, 8)).await {
            self.record_running(key, binding, None, None, None, None, None);
            Ok(())
        } else {
            Err(DockError::DatabaseEngine(format!(
                "External database {} unreachable at {}:{}",
                binding.name, binding.host, binding.port
            )))
        }
    }

    async fn start_portable(&self, binding: &DatabaseBinding, key: &str) -> DockResult<()> {
        let spec = spec_for(&binding.engine).ok_or_else(|| {
            DockError::DatabaseEngine(format!(
                "{} is not supported in Portable Windows mode; switch provider to Docker Shared or Docker Compose.",
                binding.engine.display_name()
            ))
        })?;

        let base = self.portable_root();
        let install_dir = base.join(spec.slug);
        let server_exe = find_binary_in_tree(&install_dir, spec.server_exe_candidates).ok_or_else(|| {
            DockError::DatabaseEngine(format!(
                "Portable {} is not installed yet in {}. Open Databases -> Portable Engines and click Install (1-click).",
                spec.engine.display_name(),
                install_dir.display()
            ))
        })?;

        let data_dir = base.join("data").join(spec.slug);
        tokio::fs::create_dir_all(&data_dir).await?;
        let bin_dir = server_exe.parent().unwrap_or(&install_dir);
        self.ensure_portable_initialized(&binding.engine, bin_dir, &data_dir).await?;

        let port = if binding.port > 0 { binding.port } else { binding.engine.default_port() };
        let cmd_line = match binding.engine {
            DatabaseEngine::Postgresql => format!("\"{}\" -D \"{}\" -p {} -h 127.0.0.1", server_exe.display(), data_dir.display(), port),
            DatabaseEngine::Mariadb | DatabaseEngine::Mysql => format!("\"{}\" --datadir=\"{}\" --port={} --bind-address=127.0.0.1 --console", server_exe.display(), data_dir.display(), port),
            DatabaseEngine::Mongodb => format!("\"{}\" --dbpath \"{}\" --port {} --bind_ip 127.0.0.1", server_exe.display(), data_dir.display(), port),
            _ => unreachable!(),
        };

        let proc_key = format!("db-portable-{}", spec.slug);
        let pid = self.proc_mgr.spawn_command(&binding.project_id, &proc_key, bin_dir, &cmd_line, &BTreeMap::new(), Some(port)).await?;
        if !wait_for_health_check(&tcp_hc("127.0.0.1", port, 25)).await {
            let _ = self.proc_mgr.stop(&proc_key).await;
            return Err(DockError::DatabaseEngine(format!(
                "Portable {} started (PID {}) but port {} did not become ready in time",
                spec.engine.display_name(),
                pid,
                port
            )));
        }
        self.record_running(key, binding, Some(pid), Some(proc_key), None, None, None);
        Ok(())
    }

    async fn ensure_portable_initialized(&self, engine: &DatabaseEngine, bin_dir: &Path, data_dir: &Path) -> DockResult<()> {
        let data_str = data_dir.to_string_lossy().to_string();
        match engine {
            DatabaseEngine::Postgresql if !data_dir.join("PG_VERSION").is_file() => {
                run_checked(&bin_dir.join("initdb.exe").to_string_lossy(), &["-D", &data_str, "-U", "postgres", "-A", "trust", "-E", "UTF8"], None, "initdb").await?;
            }
            DatabaseEngine::Mariadb if !data_dir.join("mysql").is_dir() => {
                let exe = if bin_dir.join("mariadb-install-db.exe").is_file() { bin_dir.join("mariadb-install-db.exe") } else { bin_dir.join("mysql_install_db.exe") };
                let arg = format!("--datadir={}", data_dir.display());
                run_checked(&exe.to_string_lossy(), &[&arg], None, "mariadb-install-db").await?;
            }
            DatabaseEngine::Mysql if !data_dir.join("mysql").is_dir() => {
                let arg = format!("--datadir={}", data_dir.display());
                run_checked(&bin_dir.join("mysqld.exe").to_string_lossy(), &["--initialize-insecure", &arg], None, "mysqld --initialize-insecure").await?;
            }
            _ => {}
        }
        Ok(())
    }

    async fn start_docker_compose(&self, binding: &DatabaseBinding, project_root: &Path, key: &str) -> DockResult<()> {
        if !self.is_docker_available().await {
            return Err(DockError::DatabaseEngine(
                "Docker Desktop is not running. Start Docker Desktop or switch this database provider to Portable Native Windows.".into(),
            ));
        }
        let compose_file = binding.compose_file.as_deref().unwrap_or("docker-compose.yml");
        let mut args: Vec<String> = vec!["compose".into(), "-f".into(), compose_file.into()];
        for prof in &binding.compose_profiles {
            args.extend(["--profile".into(), prof.clone()]);
        }
        args.extend(["up".into(), "-d".into()]);
        args.extend(binding.compose_services.iter().cloned());

        self.ensure_compose_port_free(binding, project_root).await?;

        self.logs.push(&binding.project_id, &binding.id, LogStream::System, format!("[Ranway DB] Running: docker {}", args.join(" ")));
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        run_checked("docker", &arg_refs, Some(project_root), "docker compose up").await?;

        if binding.port > 0 {
            let _ = wait_for_health_check(&tcp_hc(&binding.host, binding.port, 35)).await;
        }
        self.record_running(key, binding, None, None, Some(project_root.to_path_buf()), Some(compose_file.to_string()), None);
        Ok(())
    }

    /// Fails fast with an actionable message when the host port of a compose database is
    /// already held by something outside this project (e.g. a leftover container with a
    /// restart policy), instead of surfacing Docker's raw "port is already allocated".
    async fn ensure_compose_port_free(&self, binding: &DatabaseBinding, project_root: &Path) -> DockResult<()> {
        if binding.port == 0 || std::net::TcpListener::bind(("127.0.0.1", binding.port)).is_ok() {
            return Ok(());
        }
        let filter = format!("publish={}", binding.port);
        let ps = hidden_command("docker")
            .args(["ps", "--filter", &filter, "--format", "{{.Names}}\t{{.Label \"com.docker.compose.project.working_dir\"}}"])
            .output()
            .await
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        if ps.trim().is_empty() {
            return Err(DockError::DatabaseEngine(port_conflict_message(binding.port, &binding.name, None)));
        }
        match foreign_port_owner(&ps, project_root) {
            Some(owner) => Err(DockError::DatabaseEngine(port_conflict_message(binding.port, &binding.name, Some(&owner)))),
            None => Ok(()),
        }
    }

    async fn start_docker_shared(&self, binding: &DatabaseBinding, key: &str) -> DockResult<()> {
        if !self.is_docker_available().await {
            return Err(DockError::DatabaseEngine(
                "Docker Desktop is not running. Start Docker Desktop or use Portable Native mode.".into(),
            ));
        }
        let (cname, image, cport, envs): (&str, &str, u16, Vec<String>) = match binding.engine {
            DatabaseEngine::Postgresql => ("devdock-postgres", "postgres:16-alpine", 5432, vec![
                format!("POSTGRES_USER={}", non_empty(&binding.username, "postgres")),
                format!("POSTGRES_PASSWORD={}", non_empty(&binding.password, "postgres")),
                format!("POSTGRES_DB={}", non_empty(&binding.database_name, "app")),
            ]),
            DatabaseEngine::Mysql => ("devdock-mysql", "mysql:8.4", 3306, vec![
                format!("MYSQL_ROOT_PASSWORD={}", non_empty(&binding.password, "root")),
                format!("MYSQL_DATABASE={}", non_empty(&binding.database_name, "app")),
            ]),
            DatabaseEngine::Mariadb => ("devdock-mariadb", "mariadb:11", 3306, vec![
                format!("MARIADB_ROOT_PASSWORD={}", non_empty(&binding.password, "root")),
                format!("MARIADB_DATABASE={}", non_empty(&binding.database_name, "app")),
            ]),
            DatabaseEngine::Mongodb => ("devdock-mongo", "mongo:8", 27017, vec![]),
            DatabaseEngine::Redis => ("devdock-redis", "valkey/valkey:8-alpine", 6379, vec![]),
            _ => return Err(DockError::DatabaseEngine("Unsupported engine for DockerShared".into())),
        };

        let exists = hidden_command("docker").args(["container", "inspect", cname]).output().await.is_ok_and(|o| o.status.success());
        let host_port = if binding.port > 0 { binding.port } else { binding.engine.default_port() };

        if exists {
            run_checked("docker", &["start", cname], None, &format!("docker start {}", cname)).await?;
        } else {
            let mut run_args = vec![
                "run".into(), "-d".into(), "--name".into(), cname.into(),
                "--memory".into(), "384m".into(), "-p".into(), format!("127.0.0.1:{}:{}", host_port, cport),
            ];
            for e in envs {
                run_args.extend(["-e".into(), e]);
            }
            run_args.push(image.into());
            let refs: Vec<&str> = run_args.iter().map(String::as_str).collect();
            run_checked("docker", &refs, None, &format!("docker run {}", cname)).await?;
        }

        let _ = wait_for_health_check(&tcp_hc("127.0.0.1", host_port, 30)).await;
        self.record_running(key, binding, None, None, None, None, Some(cname.into()));
        Ok(())
    }

    pub async fn release_binding(&self, binding: &DatabaseBinding) -> DockResult<()> {
        let key = binding_runtime_key(binding);
        let should_stop = {
            let mut guard = self.active.lock().unwrap();
            guard.get_mut(&key).is_some_and(|e| {
                e.consumers.remove(&binding.project_id);
                binding.auto_stop_when_unused && e.consumers.is_empty()
            })
        };
        if should_stop {
            self.force_stop_key(&key).await?;
        }
        Ok(())
    }

    pub async fn force_stop_key(&self, key: &str) -> DockResult<()> {
        let Some(entry) = self.active.lock().unwrap().remove(key) else {
            return Ok(());
        };
        if let Some(proc_key) = entry.service_proc_key {
            let _ = self.proc_mgr.stop(&proc_key).await;
        }
        if let (Some(root), Some(cfile)) = (entry.compose_root, entry.compose_file) {
            let _ = hidden_command("docker").args(["compose", "-f", &cfile, "stop"]).current_dir(root).output().await;
        }
        if let Some(cname) = entry.container_name {
            let _ = hidden_command("docker").args(["stop", &cname]).output().await;
        }
        Ok(())
    }

    pub async fn stop_all(&self) {
        let keys: Vec<String> = self.active.lock().unwrap().keys().cloned().collect();
        for k in keys {
            let _ = self.force_stop_key(&k).await;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_running(
        &self,
        key: &str,
        binding: &DatabaseBinding,
        pid: Option<u32>,
        service_proc_key: Option<String>,
        compose_root: Option<PathBuf>,
        compose_file: Option<String>,
        container_name: Option<String>,
    ) {
        let consumers = HashSet::from([binding.project_id.clone()]);
        self.active.lock().unwrap().insert(
            key.to_string(),
            ActiveDbEntry {
                binding_id: binding.id.clone(),
                project_id: binding.project_id.clone(),
                engine: binding.engine.clone(),
                provider: binding.provider.clone(),
                port: binding.port,
                status: RuntimeStatus::Running,
                pid,
                service_proc_key,
                compose_root,
                compose_file,
                container_name,
                consumers,
                last_error: None,
            },
        );
    }

    pub fn runtime_states(&self) -> Vec<DatabaseRuntimeState> {
        self.active
            .lock()
            .unwrap()
            .values()
            .map(|e| DatabaseRuntimeState {
                binding_id: e.binding_id.clone(),
                project_id: e.project_id.clone(),
                engine: e.engine.clone(),
                provider: e.provider.clone(),
                status: e.status.clone(),
                pid: e.pid,
                resolved_port: e.port,
                cpu_percent: 0.0,
                memory_mb: 0.0,
                active_consumers: e.consumers.len(),
                last_error: e.last_error.clone(),
            })
            .collect()
    }

    pub fn running_pids(&self) -> HashMap<String, u32> {
        self.active
            .lock()
            .unwrap()
            .values()
            .filter_map(|e| e.pid.map(|p| (e.binding_id.clone(), p)))
            .collect()
    }
}

pub fn portable_shared_key(engine: &DatabaseEngine) -> String {
    format!("portable-{:?}", engine).to_lowercase()
}

fn binding_runtime_key(binding: &DatabaseBinding) -> String {
    match binding.provider {
        DatabaseProvider::Portable => portable_shared_key(&binding.engine),
        DatabaseProvider::DockerShared => format!("docker-shared-{:?}", binding.engine).to_lowercase(),
        DatabaseProvider::DockerCompose | DatabaseProvider::External => binding.id.clone(),
    }
}

fn normalize_path_for_compare(p: &str) -> String {
    p.trim().replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// Given `docker ps` lines of `<name>\t<compose working_dir>`, returns the first container
/// that does not belong to the compose project rooted at `project_root`. Docker records the
/// compose file's folder as working_dir, so any folder inside the project root counts as own.
fn foreign_port_owner(ps_output: &str, project_root: &Path) -> Option<String> {
    let root = normalize_path_for_compare(&project_root.to_string_lossy());
    ps_output
        .lines()
        .filter(|l| !l.trim().is_empty())
        .find_map(|line| {
            let (name, wd) = line.split_once('\t').unwrap_or((line, ""));
            let wd = normalize_path_for_compare(wd);
            let own = !wd.is_empty() && (wd == root || wd.starts_with(&format!("{root}/")));
            (!own).then(|| name.trim().to_string())
        })
}

fn port_conflict_message(port: u16, db_name: &str, container: Option<&str>) -> String {
    match container {
        Some(c) => format!(
            "Port {port} needed by {db_name} is already in use by Docker container '{c}', which does not belong to this project. \
             Stop it with `docker stop {c}` (and `docker update --restart=no {c}` if it starts again with Docker), or change this database port."
        ),
        None => format!(
            "Port {port} needed by {db_name} is already in use by another process. Free the port or change this database port."
        ),
    }
}

fn non_empty<'a>(val: &'a str, fallback: &'a str) -> &'a str {
    if val.trim().is_empty() { fallback } else { val }
}

fn hidden_command(bin: &str) -> Command {
    let mut cmd = Command::new(bin);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

async fn run_checked(bin: &str, args: &[&str], cwd: Option<&Path>, label: &str) -> DockResult<()> {
    let mut cmd = hidden_command(bin);
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let out = cmd.output().await?;
    if !out.status.success() {
        return Err(DockError::DatabaseEngine(format!(
            "{} failed: {}",
            label,
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(())
}

fn find_binary_in_tree(root: &Path, candidates: &[&str]) -> Option<PathBuf> {
    if !root.exists() {
        return None;
    }
    for rel in candidates {
        let direct = root.join(rel);
        if direct.is_file() {
            return Some(direct);
        }
    }
    for entry in std::fs::read_dir(root).ok()?.flatten() {
        let sub = entry.path();
        if sub.is_dir() {
            for rel in candidates {
                let p = sub.join(rel);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn extract_zip(zip_path: &Path, dest: &Path) -> DockResult<()> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip_path)?)?;
    for i in 0..archive.len() {
        let mut item = archive.by_index(i)?;
        let Some(rel_path) = item.enclosed_name().map(|p| p.to_path_buf()) else { continue };
        let out_path = dest.join(rel_path);
        if item.name().ends_with('/') {
            std::fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::io::copy(&mut item, &mut std::fs::File::create(&out_path)?)?;
        }
    }
    Ok(())
}

fn dir_size_mb(dir: &Path) -> f64 {
    let (mut total, mut stack) = (0u64, vec![dir.to_path_buf()]);
    while let Some(cur) = stack.pop() {
        if let Ok(rd) = std::fs::read_dir(&cur) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() { stack.push(p); }
                else if let Ok(meta) = e.metadata() { total += meta.len(); }
            }
        }
    }
    ((total as f64) / (1024.0 * 1024.0) * 10.0).round() / 10.0
}

#[cfg(test)]
mod port_preflight_tests {
    use super::*;

    #[test]
    fn reports_standalone_container_holding_the_port_as_foreign() {
        let ps = "icedfox-postgres\t\n";
        let root = Path::new(r"C:\Users\ReDeW\Desktop\ModsFoundry");
        assert_eq!(foreign_port_owner(ps, root), Some("icedfox-postgres".to_string()));
    }

    #[test]
    fn container_from_another_compose_project_is_foreign() {
        let ps = "petconnect-db-1\tE:/PetConnect\n";
        let root = Path::new(r"C:\Users\ReDeW\Desktop\ModsFoundry");
        assert_eq!(foreign_port_owner(ps, root), Some("petconnect-db-1".to_string()));
    }

    #[test]
    fn own_compose_container_is_not_foreign_regardless_of_case_and_separators() {
        let ps = "modsfoundry-postgres-1\tc:/users/redew/desktop/modsfoundry/\n";
        let root = Path::new(r"C:\Users\ReDeW\Desktop\ModsFoundry");
        assert_eq!(foreign_port_owner(ps, root), None);
    }

    #[test]
    fn own_container_with_compose_file_in_subfolder_is_not_foreign() {
        let ps = "modsfoundry-postgres-1\tC:/Users/ReDeW/Desktop/ModsFoundry/infra/docker\n";
        let root = Path::new(r"C:\Users\ReDeW\Desktop\ModsFoundry");
        assert_eq!(foreign_port_owner(ps, root), None);
    }

    #[test]
    fn sibling_folder_sharing_a_name_prefix_is_foreign() {
        let ps = "other-db-1\tC:/Users/ReDeW/Desktop/ModsFoundry2\n";
        let root = Path::new(r"C:\Users\ReDeW\Desktop\ModsFoundry");
        assert_eq!(foreign_port_owner(ps, root), Some("other-db-1".to_string()));
    }

    #[test]
    fn empty_docker_output_has_no_owner() {
        assert_eq!(foreign_port_owner("", Path::new(r"C:\x")), None);
    }

    #[test]
    fn busy_port_message_names_container_and_fix_commands() {
        let msg = port_conflict_message(5432, "ModsFoundry DB", Some("icedfox-postgres"));
        assert!(msg.contains("Port 5432"));
        assert!(msg.contains("icedfox-postgres"));
        assert!(msg.contains("docker stop icedfox-postgres"));
        assert!(msg.contains("docker update --restart=no icedfox-postgres"));
    }
}
