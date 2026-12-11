use crate::error::{DockError, DockResult};
use crate::models::{
    DatabaseBinding, DatabaseEngine, DatabaseProvider, EcoProfile, HealthCheck, HealthCheckKind,
    LaunchMode, Project, ProjectCategory, ScanCandidate, ServiceConfig, ServiceKind,
    ServiceRuntime,
};
use chrono::Utc;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use uuid::Uuid;

const SKIP_SCAN_DIRS: &[&str] = &[
    "node_modules",
    ".git",
    "target",
    "dist",
    "build",
    ".next",
    ".angular",
    ".nuxt",
    ".svelte-kit",
    ".astro",
    ".venv",
    "venv",
    "__pycache__",
    "vendor",
    "obj",
    "bin",
    ".gradle",
    ".idea",
    ".vs",
    ".vscode",
    ".cache",
    "project-history",
    "worktrees",
    "backup",
    "backups",
];

/// Inspect a single directory and synthesize a complete, editable `Project` draft
/// with auto-detected services (frontend, backend, static, workers, scripts) and
/// databases (Docker Compose, JDBC drivers, npm DB clients, `.env` hints).
pub fn inspect_project_folder(root: &Path) -> DockResult<Project> {
    if !root.exists() || !root.is_dir() {
        return Err(DockError::NotFound(format!(
            "Folder does not exist: {}",
            root.display()
        )));
    }

    let project_id = Uuid::new_v4().to_string();
    let name = root
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled Project")
        .to_string();
    let subdomain = Some(slugify(&name));

    let mut services: Vec<ServiceConfig> = Vec::new();
    let mut databases: Vec<DatabaseBinding> = Vec::new();
    let mut tags: HashSet<String> = HashSet::new();

    // 1. Detect Docker Compose files at root or under infra/docker
    detect_docker_compose(root, &project_id, &mut databases, &mut tags);

    // 2. Detect root-level stack
    detect_single_dir_stack(
        root,
        root,
        &project_id,
        &name,
        &mut services,
        &mut databases,
        &mut tags,
    );

    // 3. Detect multi-folder full-stack layouts (frontend/backend, apps/*, *_Frontend/*_Backend, web)
    let sub_candidates = find_subapp_dirs(root);
    for (sub_label, sub_dir) in sub_candidates {
        detect_single_dir_stack(
            root,
            &sub_dir,
            &project_id,
            &sub_label,
            &mut services,
            &mut databases,
            &mut tags,
        );
    }

    // 4. Detect standalone `.bat` / `.cmd` launchers if no runnable service was discovered yet
    if services.is_empty() {
        detect_batch_launchers(root, &project_id, &mut services, &mut tags);
    }

    // 5. Fallback: if folder has `index.html` anywhere at root and no services yet, attach zero-Node Rust static server!
    if services.is_empty() && root.join("index.html").is_file() {
        tags.insert("html".to_string());
        tags.insert("static".to_string());
        services.push(make_static_service(
            &project_id,
            "Static Web (Rust HTTP)",
            ".",
            4100,
        ));
    }

    // 6. Wire automatic dependency ordering: Databases -> Backends -> Frontends
    let db_ids: Vec<String> = databases.iter().map(|d| d.id.clone()).collect();
    let backend_ids: Vec<String> = services
        .iter()
        .filter(|s| s.kind == ServiceKind::Backend)
        .map(|s| s.id.clone())
        .collect();

    for svc in &mut services {
        if svc.kind == ServiceKind::Backend && !db_ids.is_empty() {
            for db_id in &db_ids {
                if !svc.depends_on.contains(db_id) {
                    svc.depends_on.push(db_id.clone());
                }
            }
        } else if matches!(svc.kind, ServiceKind::Frontend | ServiceKind::StaticSite) {
            if !backend_ids.is_empty() {
                for be_id in &backend_ids {
                    if !svc.depends_on.contains(be_id) {
                        svc.depends_on.push(be_id.clone());
                    }
                }
            } else if !db_ids.is_empty() && svc.runtime != ServiceRuntime::RustStatic {
                for db_id in &db_ids {
                    if !svc.depends_on.contains(db_id) {
                        svc.depends_on.push(db_id.clone());
                    }
                }
            }
        }
    }

    // Deduplicate database bindings by (engine, port)
    dedup_databases(&mut databases);

    let category = infer_category(root, &services, &databases, &tags);
    let mut sorted_tags: Vec<String> = tags.into_iter().collect();
    sorted_tags.sort();

    let description = build_summary_description(&category, &services, &databases);
    let now = Utc::now().to_rfc3339();

    Ok(Project {
        id: project_id,
        name,
        root_path: root.to_string_lossy().to_string(),
        category,
        tags: sorted_tags,
        description,
        favorite: false,
        auto_open_browser: true,
        subdomain,
        eco_profile: EcoProfile::default(),
        services,
        databases,
        created_at: now.clone(),
        updated_at: now,
        last_launched_at: None,
    })
}

/// Scan a parent directory (e.g. `D:\Projects` or `E:\`) up to `max_depth` and return
/// clean candidate projects for opt-in linking without touching the catalog.
pub fn scan_root_candidates(
    root: &Path,
    max_depth: usize,
    linked_paths: &HashSet<String>,
) -> DockResult<Vec<ScanCandidate>> {
    if !root.exists() || !root.is_dir() {
        return Err(DockError::NotFound(format!(
            "Scan root does not exist: {}",
            root.display()
        )));
    }
    let mut out = Vec::new();
    scan_recursive(root, 0, max_depth.min(3), linked_paths, &mut out);
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(out)
}

fn scan_recursive(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    linked_paths: &HashSet<String>,
    out: &mut Vec<ScanCandidate>,
) {
    if depth > max_depth {
        return;
    }

    if depth > 0 && looks_like_project_root(dir) {
        if let Ok(proj) = inspect_project_folder(dir) {
            if !proj.services.is_empty() || !proj.databases.is_empty() {
                let norm = crate::catalog::normalize_path_key(&proj.root_path);
                out.push(ScanCandidate {
                    root_path: proj.root_path,
                    name: proj.name,
                    category: proj.category,
                    tags: proj.tags,
                    services_count: proj.services.len(),
                    databases_count: proj.databases.len(),
                    already_linked: linked_paths.contains(&norm),
                });
                // Stop descending into a detected full project root to keep scan clean.
                return;
            }
        }
    }

    if depth == max_depth {
        return;
    }

    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().to_lowercase();
        if fname.starts_with('.')
            || fname.contains("backup")
            || fname.contains("copia")
            || SKIP_SCAN_DIRS.contains(&fname.as_str())
        {
            continue;
        }
        scan_recursive(&path, depth + 1, max_depth, linked_paths, out);
    }
}

fn looks_like_project_root(dir: &Path) -> bool {
    const ROOT_MARKERS: &[&str] = &[
        "package.json",
        "Cargo.toml",
        "pom.xml",
        "build.gradle",
        "build.gradle.kts",
        "pyproject.toml",
        "requirements.txt",
        "go.mod",
        "angular.json",
        "docker-compose.yml",
        "docker-compose.yaml",
        "compose.yml",
        "index.html",
        "nx.json",
        "pnpm-workspace.yaml",
    ];
    if ROOT_MARKERS.iter().any(|m| dir.join(m).is_file()) {
        return true;
    }
    // Also treat container roots holding standard frontend/backend/apps subfolders (including `<Name>_Frontend` / `<Name>_Backend`)
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if !e.path().is_dir() {
                continue;
            }
            let low = e.file_name().to_string_lossy().to_lowercase();
            if matches!(low.as_str(), "frontend" | "backend" | "bakkend" | "web" | "api" | "server" | "client" | "apps")
                || low.ends_with("_frontend")
                || low.ends_with("_backend")
                || low.ends_with("-frontend")
                || low.ends_with("-backend")
            {
                return true;
            }
        }
    }
    false
}

fn find_subapp_dirs(root: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    let mut seen_paths = HashSet::new();
    let direct_names = [
        "frontend",
        "backend",
        "web",
        "api",
        "server",
        "client",
        "desktop",
        "website",
        "render-studio",
        "bakkend",
    ];

    if let Ok(rd) = std::fs::read_dir(root) {
        let mut entries: Vec<_> = rd.flatten().filter(|e| e.path().is_dir()).collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let low = name.to_lowercase();
            let matched = direct_names.contains(&low.as_str())
                || low.ends_with("_frontend")
                || low.ends_with("_backend")
                || low.ends_with("-frontend")
                || low.ends_with("-backend");
            if !matched {
                continue;
            }
            // Handle nested Java folder like <root>/bakkend/<module>/pom.xml
            if low == "bakkend" && !p.join("pom.xml").is_file() {
                if let Ok(sub_rd) = std::fs::read_dir(&p) {
                    for sub in sub_rd.flatten() {
                        let child = sub.path();
                        let key = crate::catalog::normalize_path_key(&child.to_string_lossy());
                        if child.is_dir()
                            && child.join("pom.xml").is_file()
                            && seen_paths.insert(key)
                        {
                            found.push((
                                format!("Backend ({})", sub.file_name().to_string_lossy()),
                                child,
                            ));
                        }
                    }
                }
            } else {
                let key = crate::catalog::normalize_path_key(&p.to_string_lossy());
                if seen_paths.insert(key) {
                    found.push((name, p));
                }
            }
        }
    }

    // Monorepo `apps/*` (e.g. apps/{web, desktop, core-api, realtime-gateway})
    let apps_dir = root.join("apps");
    if apps_dir.is_dir() {
        if let Ok(rd) = std::fs::read_dir(&apps_dir) {
            for e in rd.flatten() {
                let p = e.path();
                if !p.is_dir() {
                    continue;
                }
                let app_name = e.file_name().to_string_lossy().to_string();
                let target = if p.join("app").join("build.gradle.kts").is_file() {
                    p.join("app")
                } else {
                    p
                };
                let key = crate::catalog::normalize_path_key(&target.to_string_lossy());
                if seen_paths.insert(key) {
                    found.push((app_name, target));
                }
            }
        }
    }

    found
}

fn tcp_health(port: u16, timeout_secs: u64) -> HealthCheck {
    HealthCheck { kind: HealthCheckKind::Tcp, host: "127.0.0.1".into(), port, path: None, timeout_secs }
}

fn new_service(
    project_id: &str,
    name: String,
    kind: ServiceKind,
    working_dir: String,
    runtime: ServiceRuntime,
    dev_command: String,
    port: Option<u16>,
    env_file: Option<String>,
) -> ServiceConfig {
    ServiceConfig {
        id: Uuid::new_v4().to_string(),
        project_id: project_id.to_string(),
        name,
        kind,
        working_dir,
        runtime,
        dev_command,
        preview_command: None,
        launch_mode: LaunchMode::Dev,
        port,
        auto_port: true,
        port_env_var: port.map(|_| "PORT".into()),
        port_arg_template: None,
        depends_on: Vec::new(),
        health_check: port.map(|p| tcp_health(p, 45)),
        env_file,
        extra_env: BTreeMap::new(),
        enabled: true,
        open_url_path: port.map(|_| "/".into()),
        spa_fallback: false,
    }
}

fn detect_single_dir_stack(
    root: &Path,
    dir: &Path,
    project_id: &str,
    label: &str,
    services: &mut Vec<ServiceConfig>,
    databases: &mut Vec<DatabaseBinding>,
    tags: &mut HashSet<String>,
) {
    let rel_dir = relative_dir(root, dir);
    let env_file = find_env_file(dir).or_else(|| find_env_file(root));

    // A) Node / JS / TS / Next / Angular / Vite / Astro / Electron / Tauri
    let pkg_path = dir.join("package.json");
    if pkg_path.is_file() {
        if let Ok(raw) = std::fs::read_to_string(&pkg_path) {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) {
                parse_package_json(
                    root,
                    dir,
                    &rel_dir,
                    project_id,
                    label,
                    &json,
                    env_file.clone(),
                    services,
                    databases,
                    tags,
                );
            }
        }
    }

    // B) Java / Spring Boot (Maven or Gradle)
    let pom_path = dir.join("pom.xml");
    let gradle_path = dir.join("build.gradle");
    let gradle_kts_path = dir.join("build.gradle.kts");
    if pom_path.is_file() || gradle_path.is_file() || gradle_kts_path.is_file() {
        parse_jvm_project(
            root,
            dir,
            &rel_dir,
            project_id,
            label,
            &pom_path,
            &gradle_path,
            &gradle_kts_path,
            env_file.clone(),
            services,
            databases,
            tags,
        );
    }

    // C) Rust (`Cargo.toml` — skip if already represented by Tauri inside package.json)
    let cargo_path = dir.join("Cargo.toml");
    let is_tauri_inner = dir.file_name().and_then(|s| s.to_str()) == Some("src-tauri");
    if cargo_path.is_file() && !is_tauri_inner && !pkg_path.is_file() {
        if let Ok(raw) = std::fs::read_to_string(&cargo_path) {
            tags.insert("rust".to_string());
            let is_web = raw.contains("axum") || raw.contains("actix-web") || raw.contains("rocket");
            let is_workspace_only = raw.contains("[workspace]") && !raw.contains("[package]");
            if !is_workspace_only {
                let kind = if is_web { ServiceKind::Backend } else { ServiceKind::Desktop };
                let port = is_web.then_some(8080);
                let mut svc = new_service(project_id, format!("{} (Rust)", label), kind, rel_dir.clone(), ServiceRuntime::Cargo, "cargo run".into(), port, env_file.clone());
                svc.preview_command = Some("cargo run --release".into());
                services.push(svc);
            }
            detect_db_hints_from_text(&raw, project_id, databases, tags);
        }
    }

    // D) Python (`pyproject.toml` or `requirements.txt`)
    let pyproj = dir.join("pyproject.toml");
    let reqs = dir.join("requirements.txt");
    if pyproj.is_file() || reqs.is_file() {
        let mut combined = String::new();
        if let Ok(s) = std::fs::read_to_string(&pyproj) {
            combined.push_str(&s);
        }
        if let Ok(s) = std::fs::read_to_string(&reqs) {
            combined.push_str(&s);
        }
        let lower = combined.to_lowercase();
        tags.insert("python".to_string());

        let py_bin = if dir.join(".venv").join("Scripts").join("python.exe").is_file() {
            r".venv\Scripts\python.exe"
        } else if dir.join("venv").join("Scripts").join("python.exe").is_file() {
            r"venv\Scripts\python.exe"
        } else {
            "python"
        };

        let (dev_cmd, port, kind) = if lower.contains("uvicorn") || lower.contains("fastapi") {
            tags.insert("fastapi".to_string());
            (
                format!("{} -m uvicorn main:app --reload --port {{port}}", py_bin),
                Some(8000),
                ServiceKind::Backend,
            )
        } else if lower.contains("gradio") {
            tags.insert("gradio".to_string());
            (format!("{} app.py", py_bin), Some(7860), ServiceKind::Frontend)
        } else if lower.contains("django") && dir.join("manage.py").is_file() {
            tags.insert("django".to_string());
            (
                format!("{} manage.py runserver 127.0.0.1:{{port}}", py_bin),
                Some(8000),
                ServiceKind::Backend,
            )
        } else if lower.contains("flask") {
            tags.insert("flask".to_string());
            (
                format!("{} -m flask run --port {{port}}", py_bin),
                Some(5000),
                ServiceKind::Backend,
            )
        } else if dir.join("main.py").is_file() {
            (format!("{} main.py", py_bin), None, ServiceKind::Script)
        } else {
            (String::new(), None, ServiceKind::Script)
        };

        if !dev_cmd.is_empty() {
            let mut svc = new_service(project_id, format!("{} (Python)", label), kind, rel_dir.clone(), ServiceRuntime::Python, dev_cmd, port, env_file.clone());
            svc.port_env_var = Some("PORT".into());
            svc.health_check = port.map(|p| tcp_health(p, 30));
            services.push(svc);
        }
        detect_db_hints_from_text(&lower, project_id, databases, tags);
    }

    // E) Go (`go.mod`)
    if dir.join("go.mod").is_file() {
        tags.insert("go".to_string());
        let mut svc = new_service(project_id, format!("{} (Go)", label), ServiceKind::Backend, rel_dir.clone(), ServiceRuntime::Go, "go run .".into(), Some(8080), env_file.clone());
        svc.health_check = None;
        services.push(svc);
    }

    // F) Prisma schema detection
    let prisma = dir.join("prisma").join("schema.prisma");
    if prisma.is_file() {
        if let Ok(txt) = std::fs::read_to_string(&prisma) {
            tags.insert("prisma".to_string());
            detect_db_hints_from_text(&txt, project_id, databases, tags);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_package_json(
    root: &Path,
    dir: &Path,
    rel_dir: &str,
    project_id: &str,
    label: &str,
    json: &serde_json::Value,
    env_file: Option<String>,
    services: &mut Vec<ServiceConfig>,
    databases: &mut Vec<DatabaseBinding>,
    tags: &mut HashSet<String>,
) {
    let mut all_deps = HashSet::new();
    for section in ["dependencies", "devDependencies"] {
        if let Some(obj) = json.get(section).and_then(|v| v.as_object()) {
            for k in obj.keys() {
                all_deps.insert(k.to_lowercase());
            }
        }
    }

    let scripts = json.get("scripts").and_then(|v| v.as_object());
    let has_script = |k: &str| scripts.is_some_and(|s| s.contains_key(k));
    let script_val = |k: &str| -> String {
        scripts
            .and_then(|s| s.get(k))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };

    // Detect DB clients from package.json
    if all_deps.contains("pg") || all_deps.contains("postgres") {
        add_suggested_db(databases, project_id, DatabaseEngine::Postgresql, tags);
    }
    if all_deps.contains("mysql") || all_deps.contains("mysql2") {
        add_suggested_db(databases, project_id, DatabaseEngine::Mysql, tags);
    }
    if all_deps.contains("mariadb") {
        add_suggested_db(databases, project_id, DatabaseEngine::Mariadb, tags);
    }
    if all_deps.contains("mongodb") || all_deps.contains("mongoose") {
        add_suggested_db(databases, project_id, DatabaseEngine::Mongodb, tags);
    }
    if all_deps.contains("redis") || all_deps.contains("ioredis") {
        add_suggested_db(databases, project_id, DatabaseEngine::Redis, tags);
    }
    if all_deps.contains("@supabase/supabase-js") {
        tags.insert("supabase".to_string());
    }

    // Determine JS package manager
    let (runtime, pm_run) = detect_js_runtime(root, dir);

    // Monorepo root container (pnpm-workspace.yaml / nx.json / turbo.json without dev server itself)
    let is_monorepo_root = dir == root
        && (dir.join("pnpm-workspace.yaml").is_file() || dir.join("nx.json").is_file())
        && !has_script("dev")
        && !has_script("start");
    if is_monorepo_root {
        tags.insert("monorepo".to_string());
        return;
    }

    // Framework identification
    let is_angular = dir.join("angular.json").is_file() || all_deps.contains("@angular/core");
    let is_next = all_deps.contains("next");
    let is_astro = all_deps.contains("astro");
    let is_nuxt = all_deps.contains("nuxt");
    let is_vite = all_deps.contains("vite");
    let is_tauri = all_deps.contains("@tauri-apps/cli") || dir.join("src-tauri").is_dir();
    let is_electron = all_deps.contains("electron");
    let is_nest = all_deps.contains("@nestjs/core");
    let is_express = all_deps.contains("express")
        || all_deps.contains("fastify")
        || all_deps.contains("hono")
        || dir.join("server.js").is_file();

    if all_deps.contains("typescript") {
        tags.insert("typescript".to_string());
    }
    if all_deps.contains("react") {
        tags.insert("react".to_string());
    }
    if all_deps.contains("three") {
        tags.insert("three.js".to_string());
    }
    if all_deps.contains("tailwindcss") {
        tags.insert("tailwind".to_string());
    }

    let (svc_name, kind, dev_cmd, preview_cmd, default_port, port_arg, open_path) = if is_angular {
        tags.insert("angular".to_string());
        let cmd = if has_script("start") {
            format!("{} start -- --port {{port}}", pm_run)
        } else {
            "npx ng serve --port {port}".to_string()
        };
        (
            format!("{} (Angular)", label),
            ServiceKind::Frontend,
            cmd,
            Some("npx ng build".to_string()),
            Some(4200),
            Some("--port {port}".to_string()),
            Some("/".to_string()),
        )
    } else if is_next {
        tags.insert("next.js".to_string());
        let dev = format!("{} dev", pm_run);
        let preview = if has_script("start") {
            Some(format!("{} start", pm_run))
        } else {
            None
        };
        (
            format!("{} (Next.js)", label),
            ServiceKind::Frontend,
            dev,
            preview,
            Some(3000),
            None,
            Some("/".to_string()),
        )
    } else if is_tauri {
        tags.insert("tauri".to_string());
        tags.insert("rust".to_string());
        (
            format!("{} (Tauri)", label),
            ServiceKind::Desktop,
            format!("{} tauri dev", pm_run),
            if has_script("dev") {
                Some(format!("{} dev", pm_run))
            } else {
                None
            },
            Some(1420),
            None,
            None,
        )
    } else if is_electron {
        tags.insert("electron".to_string());
        let cmd = if has_script("dev") {
            format!("{} dev", pm_run)
        } else {
            format!("{} start", pm_run)
        };
        (
            format!("{} (Electron)", label),
            ServiceKind::Desktop,
            cmd,
            None,
            None,
            None,
            None,
        )
    } else if is_astro {
        tags.insert("astro".to_string());
        (
            format!("{} (Astro)", label),
            ServiceKind::Frontend,
            format!("{} dev -- --port {{port}}", pm_run),
            if has_script("preview") {
                Some(format!("{} preview -- --port {{port}}", pm_run))
            } else {
                None
            },
            Some(4321),
            Some("--port {port}".to_string()),
            Some("/".to_string()),
        )
    } else if is_nuxt {
        tags.insert("nuxt".to_string());
        (
            format!("{} (Nuxt)", label),
            ServiceKind::Frontend,
            format!("{} dev", pm_run),
            if has_script("preview") {
                Some(format!("{} preview", pm_run))
            } else {
                None
            },
            Some(3000),
            None,
            Some("/".to_string()),
        )
    } else if is_vite {
        tags.insert("vite".to_string());
        let raw_dev = script_val("dev");
        let port = extract_port_from_str(&raw_dev).unwrap_or(5173);
        (
            format!("{} (Vite)", label),
            ServiceKind::Frontend,
            format!("{} dev -- --port {{port}}", pm_run),
            if has_script("preview") {
                Some(format!("{} preview -- --port {{port}}", pm_run))
            } else {
                None
            },
            Some(port),
            Some("--port {port}".to_string()),
            Some("/".to_string()),
        )
    } else if is_nest {
        tags.insert("nestjs".to_string());
        let cmd = if has_script("start:dev") {
            format!("{} start:dev", pm_run)
        } else {
            format!("{} start", pm_run)
        };
        (
            format!("{} (NestJS)", label),
            ServiceKind::Backend,
            cmd,
            if has_script("start:prod") {
                Some(format!("{} start:prod", pm_run))
            } else {
                None
            },
            Some(3000),
            None,
            Some("/".to_string()),
        )
    } else if is_express {
        tags.insert("node".to_string());
        let cmd = if has_script("dev") {
            format!("{} dev", pm_run)
        } else if has_script("start") {
            format!("{} start", pm_run)
        } else {
            "node server.js".to_string()
        };
        let port = detect_port_in_server_or_bat(dir).unwrap_or(3000);
        let open_p = if dir.join("hub.html").is_file() {
            Some("/hub".to_string())
        } else {
            Some("/".to_string())
        };
        (
            format!("{} (Node)", label),
            ServiceKind::Backend,
            cmd,
            None,
            Some(port),
            None,
            open_p,
        )
    } else if has_script("dev") || has_script("start") {
        tags.insert("node".to_string());
        let primary = if has_script("dev") { "dev" } else { "start" };
        let val = script_val(primary);
        let port = extract_port_from_str(&val);
        (
            format!("{} ({})", label, primary),
            ServiceKind::Script,
            format!("{} {}", pm_run, primary),
            None,
            port,
            None,
            port.map(|_| "/".to_string()),
        )
    } else if dir.join("index.html").is_file() {
        tags.insert("static".to_string());
        services.push(make_static_service(
            project_id,
            &format!("{} (Static)", label),
            rel_dir,
            4100,
        ));
        return;
    } else {
        return;
    };

    let mut extra_env = BTreeMap::new();
    // Pick up STUDIO_PROFILE or similar custom env vars from local .bat if present (e.g. render-studio)
    if let Some(bat_env) = extract_env_from_local_bat(dir) {
        extra_env.extend(bat_env);
    }

    let mut svc = new_service(project_id, svc_name, kind, rel_dir.to_string(), runtime, dev_cmd, default_port, env_file);
    svc.preview_command = preview_cmd;
    svc.port_env_var = Some("PORT".into());
    svc.port_arg_template = port_arg;
    svc.extra_env = extra_env;
    svc.open_url_path = open_path;
    services.push(svc);
}

#[allow(clippy::too_many_arguments)]
fn parse_jvm_project(
    root: &Path,
    dir: &Path,
    rel_dir: &str,
    project_id: &str,
    label: &str,
    pom_path: &Path,
    gradle_path: &Path,
    gradle_kts_path: &Path,
    env_file: Option<String>,
    services: &mut Vec<ServiceConfig>,
    databases: &mut Vec<DatabaseBinding>,
    tags: &mut HashSet<String>,
) {
    let is_maven = pom_path.is_file();
    let content = if is_maven {
        std::fs::read_to_string(pom_path).unwrap_or_default()
    } else if gradle_kts_path.is_file() {
        std::fs::read_to_string(gradle_kts_path).unwrap_or_default()
    } else {
        std::fs::read_to_string(gradle_path).unwrap_or_default()
    };

    let lower = content.to_lowercase();
    tags.insert("java".to_string());
    if lower.contains("spring-boot") {
        tags.insert("spring-boot".to_string());
    }
    if lower.contains("kotlin") {
        tags.insert("kotlin".to_string());
    }

    detect_db_hints_from_text(&lower, project_id, databases, tags);

    // Skip root Gradle umbrella when subapps are handled separately
    if dir == root && root.join("apps").is_dir() && !lower.contains("spring-boot") {
        return;
    }

    let (runtime, cmd) = if is_maven {
        let mvn = if dir.join("mvnw.cmd").is_file() {
            "mvnw.cmd"
        } else {
            "mvn"
        };
        let goal = if lower.contains("spring-boot") {
            format!("{} spring-boot:run", mvn)
        } else {
            format!("{} exec:java", mvn)
        };
        (ServiceRuntime::Maven, goal)
    } else {
        let gradlew = if dir.join("gradlew.bat").is_file() {
            "gradlew.bat".to_string()
        } else if root.join("gradlew.bat").is_file() {
            // Walk back up to the root wrapper from however deep the subproject sits.
            let depth = dir.strip_prefix(root).map(|rel| rel.components().count()).unwrap_or(1);
            format!("{}gradlew.bat", "..\\".repeat(depth))
        } else {
            "gradle".to_string()
        };
        let task = if lower.contains("spring-boot") {
            format!("{} bootRun", gradlew)
        } else {
            format!("{} run", gradlew)
        };
        (ServiceRuntime::Gradle, task)
    };

    let mut svc = new_service(project_id, format!("{} (Java)", label), ServiceKind::Backend, rel_dir.to_string(), runtime, cmd, Some(8080), env_file);
    svc.port_env_var = Some("SERVER_PORT".into());
    svc.health_check = Some(tcp_health(8080, 60));
    services.push(svc);
}

fn detect_docker_compose(
    root: &Path,
    project_id: &str,
    databases: &mut Vec<DatabaseBinding>,
    tags: &mut HashSet<String>,
) {
    let candidates = [
        "docker-compose.yml",
        "docker-compose.yaml",
        "compose.yml",
        "compose.yaml",
        r"infra\docker\compose.dev.yml",
        r"infra\docker\docker-compose.yml",
    ];

    for rel in candidates {
        let p = root.join(rel);
        if !p.is_file() {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&p) else {
            continue;
        };
        let Ok(yaml) = serde_yaml::from_str::<serde_yaml::Value>(&raw) else {
            continue;
        };
        tags.insert("docker".to_string());

        let Some(svcs) = yaml.get("services").and_then(|v| v.as_mapping()) else {
            continue;
        };

        for (svc_key, svc_val) in svcs {
            let svc_name = svc_key.as_str().unwrap_or("service").to_string();
            let image = svc_val
                .get("image")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();

            let engine = if image.contains("postgres") {
                Some(DatabaseEngine::Postgresql)
            } else if image.contains("mariadb") {
                Some(DatabaseEngine::Mariadb)
            } else if image.contains("mysql") {
                Some(DatabaseEngine::Mysql)
            } else if image.contains("mongo") {
                Some(DatabaseEngine::Mongodb)
            } else if image.contains("redis") || image.contains("valkey") {
                Some(DatabaseEngine::Redis)
            } else {
                None
            };

            let Some(eng) = engine else {
                continue;
            };

            let port = extract_compose_host_port(svc_val).unwrap_or_else(|| eng.default_port());
            let profiles: Vec<String> = svc_val
                .get("profiles")
                .and_then(|v| v.as_sequence())
                .map(|seq| {
                    seq.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();

            let container_name = svc_val
                .get("container_name")
                .and_then(|v| v.as_str())
                .map(String::from);

            let (db_name, user, pass) = extract_compose_db_env(svc_val, &eng);
            tags.insert(eng.display_name().to_lowercase());

            databases.push(DatabaseBinding {
                id: Uuid::new_v4().to_string(),
                project_id: project_id.to_string(),
                name: format!("{} ({})", svc_name, eng.display_name()),
                engine: eng,
                provider: DatabaseProvider::DockerCompose,
                host: "127.0.0.1".to_string(),
                port,
                database_name: db_name,
                username: user,
                password: pass,
                compose_file: Some(rel.to_string()),
                compose_services: vec![svc_name],
                compose_profiles: profiles,
                container_name,
                connection_uri: None,
                auto_start: true,
                auto_stop_when_unused: true,
            });
        }
    }
}

fn extract_compose_host_port(svc_val: &serde_yaml::Value) -> Option<u16> {
    let ports = svc_val.get("ports")?.as_sequence()?;
    for item in ports {
        if let Some(s) = item.as_str() {
            // Formats: "5432:5432", "127.0.0.1:5440:5432", "127.0.0.1:${POSTGRES_PORT:-5440}:5432"
            let parts: Vec<&str> = s.split(':').collect();
            if parts.len() >= 2 {
                let host_part = parts[parts.len() - 2];
                if let Some(default_idx) = host_part.find(":-") {
                    let tail = &host_part[default_idx + 2..];
                    let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
                    if let Ok(p) = digits.parse::<u16>() {
                        return Some(p);
                    }
                }
                if let Ok(p) = host_part.parse::<u16>() {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn extract_compose_db_env(
    svc_val: &serde_yaml::Value,
    engine: &DatabaseEngine,
) -> (String, String, String) {
    let mut map = BTreeMap::new();
    if let Some(env_map) = svc_val.get("environment").and_then(|v| v.as_mapping()) {
        for (k, v) in env_map {
            if let (Some(ks), Some(vs)) = (k.as_str(), v.as_str()) {
                map.insert(ks.to_string(), vs.to_string());
            }
        }
    }
    match engine {
        DatabaseEngine::Postgresql => (
            clean_env_default(map.get("POSTGRES_DB"), "app"),
            clean_env_default(map.get("POSTGRES_USER"), "postgres"),
            clean_env_default(map.get("POSTGRES_PASSWORD"), "postgres"),
        ),
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb => (
            clean_env_default(
                map.get("MYSQL_DATABASE").or_else(|| map.get("MARIADB_DATABASE")),
                "app",
            ),
            clean_env_default(
                map.get("MYSQL_USER").or_else(|| map.get("MARIADB_USER")),
                "root",
            ),
            clean_env_default(
                map.get("MYSQL_ROOT_PASSWORD")
                    .or_else(|| map.get("MARIADB_ROOT_PASSWORD")),
                "root",
            ),
        ),
        DatabaseEngine::Mongodb => (
            "app".to_string(),
            clean_env_default(map.get("MONGO_INITDB_ROOT_USERNAME"), "root"),
            clean_env_default(map.get("MONGO_INITDB_ROOT_PASSWORD"), "root"),
        ),
        _ => (String::new(), String::new(), String::new()),
    }
}

fn clean_env_default(val: Option<&String>, fallback: &str) -> String {
    let Some(v) = val else {
        return fallback.to_string();
    };
    if let Some(idx) = v.find(":-") {
        let rest = &v[idx + 2..];
        return rest.trim_end_matches('}').to_string();
    }
    if v.starts_with("${") {
        return fallback.to_string();
    }
    v.clone()
}

fn detect_db_hints_from_text(
    text: &str,
    project_id: &str,
    databases: &mut Vec<DatabaseBinding>,
    tags: &mut HashSet<String>,
) {
    let lower = text.to_lowercase();
    if lower.contains("postgresql") || lower.contains("postgres") {
        add_suggested_db(databases, project_id, DatabaseEngine::Postgresql, tags);
    }
    if lower.contains("mariadb") {
        add_suggested_db(databases, project_id, DatabaseEngine::Mariadb, tags);
    } else if lower.contains("mysql") {
        add_suggested_db(databases, project_id, DatabaseEngine::Mysql, tags);
    }
    if lower.contains("mongodb") || lower.contains("pymongo") {
        add_suggested_db(databases, project_id, DatabaseEngine::Mongodb, tags);
    }
    if lower.contains("valkey") || lower.contains("redis") {
        add_suggested_db(databases, project_id, DatabaseEngine::Redis, tags);
    }
}

fn add_suggested_db(
    databases: &mut Vec<DatabaseBinding>,
    project_id: &str,
    engine: DatabaseEngine,
    tags: &mut HashSet<String>,
) {
    if databases.iter().any(|d| d.engine == engine) {
        return;
    }
    tags.insert(engine.display_name().to_lowercase());
    let (user, pass) = match engine {
        DatabaseEngine::Postgresql => ("postgres", "postgres"),
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb => ("root", "root"),
        DatabaseEngine::Mongodb => ("", ""),
        _ => ("", ""),
    };
    databases.push(DatabaseBinding {
        id: Uuid::new_v4().to_string(),
        project_id: project_id.to_string(),
        name: format!("{} (Local)", engine.display_name()),
        port: engine.default_port(),
        provider: DatabaseProvider::Portable,
        engine,
        host: "127.0.0.1".to_string(),
        database_name: "app".to_string(),
        username: user.to_string(),
        password: pass.to_string(),
        compose_file: None,
        compose_services: Vec::new(),
        compose_profiles: Vec::new(),
        container_name: None,
        connection_uri: None,
        auto_start: true,
        auto_stop_when_unused: true,
    });
}

fn dedup_databases(databases: &mut Vec<DatabaseBinding>) {
    // Prefer DockerCompose over auto-suggested Portable when same engine is detected twice
    databases.sort_by_key(|d| match d.provider {
        DatabaseProvider::DockerCompose => 0,
        DatabaseProvider::DockerShared => 1,
        DatabaseProvider::Portable => 2,
        DatabaseProvider::External => 3,
    });
    let mut seen = HashSet::new();
    databases.retain(|d| seen.insert((d.engine.clone(), d.port)));
}

fn detect_batch_launchers(
    root: &Path,
    project_id: &str,
    services: &mut Vec<ServiceConfig>,
    tags: &mut HashSet<String>,
) {
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if ext != "bat" && ext != "cmd" {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().to_string();
        tags.insert("script".to_string());
        let mut svc = new_service(project_id, fname.clone(), ServiceKind::Script, ".".into(), ServiceRuntime::Shell, format!("\"{}\"", fname), None, find_env_file(root));
        svc.auto_port = false;
        services.push(svc);
    }
}

fn make_static_service(project_id: &str, name: &str, rel_dir: &str, port: u16) -> ServiceConfig {
    let mut svc = new_service(project_id, name.into(), ServiceKind::StaticSite, rel_dir.into(), ServiceRuntime::RustStatic, "devdock:static".into(), Some(port), None);
    svc.launch_mode = LaunchMode::Preview;
    svc.port_env_var = None;
    svc.health_check = None;
    svc
}

fn detect_js_runtime(root: &Path, dir: &Path) -> (ServiceRuntime, &'static str) {
    if dir.join("bun.lock").is_file()
        || dir.join("bun.lockb").is_file()
        || root.join("bun.lock").is_file()
    {
        (ServiceRuntime::Bun, "bun run")
    } else if dir.join("pnpm-lock.yaml").is_file() || root.join("pnpm-lock.yaml").is_file() {
        (ServiceRuntime::Pnpm, "pnpm run")
    } else if dir.join("yarn.lock").is_file() || root.join("yarn.lock").is_file() {
        (ServiceRuntime::Yarn, "yarn")
    } else {
        (ServiceRuntime::Npm, "npm run")
    }
}

fn find_env_file(dir: &Path) -> Option<String> {
    for candidate in [".env.local", ".env", ".env.development"] {
        if dir.join(candidate).is_file() {
            return Some(candidate.to_string());
        }
    }
    None
}

fn extract_port_from_str(s: &str) -> Option<u16> {
    let tokens: Vec<&str> = s.split_whitespace().collect();
    for (i, tok) in tokens.iter().enumerate() {
        if (*tok == "--port" || *tok == "-p") && i + 1 < tokens.len() {
            if let Ok(p) = tokens[i + 1].parse::<u16>() {
                return Some(p);
            }
        }
        if let Some(rest) = tok.strip_prefix("--port=") {
            if let Ok(p) = rest.parse::<u16>() {
                return Some(p);
            }
        }
    }
    None
}

fn detect_port_in_server_or_bat(dir: &Path) -> Option<u16> {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("bat") || ext.eq_ignore_ascii_case("cmd") {
                if let Ok(txt) = std::fs::read_to_string(&p) {
                    if let Some(idx) = txt.find("localhost:") {
                        let digits: String = txt[idx + 10..]
                            .chars()
                            .take_while(|c| c.is_ascii_digit())
                            .collect();
                        if let Ok(port) = digits.parse::<u16>() {
                            return Some(port);
                        }
                    }
                }
            }
        }
    }
    None
}

fn extract_env_from_local_bat(dir: &Path) -> Option<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    let rd = std::fs::read_dir(dir).ok()?;
    for e in rd.flatten() {
        let p = e.path();
        if p.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|x| x.eq_ignore_ascii_case("bat"))
        {
            if let Ok(txt) = std::fs::read_to_string(&p) {
                for line in txt.lines() {
                    let tr = line.trim();
                    if let Some(rest) = tr.strip_prefix("set \"") {
                        if let Some(clean) = rest.strip_suffix('"') {
                            if let Some((k, v)) = clean.split_once('=') {
                                if !k.contains('%') && !v.contains('%') {
                                    map.insert(k.trim().to_string(), v.trim().to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if map.is_empty() {
        None
    } else {
        Some(map)
    }
}

fn relative_dir(root: &Path, sub: &Path) -> String {
    if root == sub {
        ".".to_string()
    } else {
        sub.strip_prefix(root)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| sub.to_string_lossy().to_string())
    }
}

fn infer_category(
    root: &Path,
    services: &[ServiceConfig],
    databases: &[DatabaseBinding],
    tags: &HashSet<String>,
) -> ProjectCategory {
    if tags.contains("monorepo") || root.join("pnpm-workspace.yaml").is_file() || root.join("nx.json").is_file() {
        return ProjectCategory::Monorepo;
    }
    let has_fe = services
        .iter()
        .any(|s| matches!(s.kind, ServiceKind::Frontend | ServiceKind::StaticSite));
    let has_be = services.iter().any(|s| s.kind == ServiceKind::Backend);
    if has_fe && (has_be || !databases.is_empty()) {
        return ProjectCategory::Fullstack;
    }
    if services
        .iter()
        .all(|s| s.runtime == ServiceRuntime::RustStatic)
        && !services.is_empty()
    {
        return ProjectCategory::Static;
    }
    if tags.contains("rust") || tags.contains("tauri") {
        return ProjectCategory::Rust;
    }
    if tags.contains("java") || tags.contains("kotlin") {
        return ProjectCategory::Java;
    }
    if tags.contains("python") {
        return ProjectCategory::Python;
    }
    if has_fe {
        return ProjectCategory::Web;
    }
    ProjectCategory::Custom
}

fn build_summary_description(
    cat: &ProjectCategory,
    services: &[ServiceConfig],
    databases: &[DatabaseBinding],
) -> String {
    let cat_str = match cat {
        ProjectCategory::Static => "Static HTML/CSS/JS",
        ProjectCategory::Web => "Web Application",
        ProjectCategory::Fullstack => "Full-Stack Platform",
        ProjectCategory::Monorepo => "Polyglot Monorepo",
        ProjectCategory::Rust => "Rust Application",
        ProjectCategory::Java => "Java / JVM Project",
        ProjectCategory::Python => "Python Project",
        ProjectCategory::Mobile => "Mobile Project",
        ProjectCategory::Custom => "Custom Project",
    };
    format!(
        "{} · {} service(s), {} database(s)",
        cat_str,
        services.len(),
        databases.len()
    )
}

pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn detects_pure_static_html_project_with_rust_static_runtime() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html></html>").unwrap();

        let proj = inspect_project_folder(dir.path()).unwrap();
        assert_eq!(proj.category, ProjectCategory::Static);
        assert_eq!(proj.services.len(), 1);
        assert_eq!(proj.services[0].runtime, ServiceRuntime::RustStatic);
    }

    #[test]
    fn detects_angular_project_with_port_4200() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("angular.json"), "{}").unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"name":"ng-app","dependencies":{"@angular/core":"^19.0.0"},"scripts":{"start":"ng serve"}}"#,
        )
        .unwrap();

        let proj = inspect_project_folder(dir.path()).unwrap();
        assert_eq!(proj.category, ProjectCategory::Web);
        assert!(proj.tags.contains(&"angular".to_string()));
        assert_eq!(proj.services[0].port, Some(4200));
    }

    #[test]
    fn nested_gradle_subprojects_call_root_wrapper_with_correct_relative_path() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("gradlew.bat"), "@echo off").unwrap();
        std::fs::write(dir.path().join("settings.gradle.kts"), "rootProject.name = \"x\"").unwrap();
        let app = dir.path().join("apps").join("core-api").join("app");
        let gw = dir.path().join("apps").join("realtime-gateway");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&gw).unwrap();
        std::fs::write(app.join("build.gradle.kts"), "plugins { id(\"mf.spring-boot-app\") }").unwrap();
        std::fs::write(gw.join("build.gradle.kts"), "plugins { id(\"mf.spring-boot-app\") }").unwrap();

        let proj = inspect_project_folder(dir.path()).unwrap();
        let cmd = |name: &str| {
            proj.services.iter().find(|s| s.name.starts_with(name)).map(|s| s.dev_command.clone()).unwrap()
        };
        assert_eq!(cmd("core-api"), r"..\..\..\gradlew.bat bootRun");
        assert_eq!(cmd("realtime-gateway"), r"..\..\gradlew.bat bootRun");
    }

    #[test]
    fn detects_fullstack_java_vite_and_postgres_compose_with_dependency_chain() {
        let dir = tempdir().unwrap();
        std::fs::write(
            dir.path().join("docker-compose.yml"),
            "services:\n  db:\n    image: postgres:16-alpine\n    ports:\n      - \"5440:5432\"\n",
        )
        .unwrap();
        let be = dir.path().join("backend");
        let fe = dir.path().join("frontend");
        std::fs::create_dir_all(&be).unwrap();
        std::fs::create_dir_all(&fe).unwrap();
        std::fs::write(
            be.join("pom.xml"),
            "<project><dependencies><dependency>spring-boot-starter-web</dependency><dependency>postgresql</dependency></dependencies></project>",
        )
        .unwrap();
        std::fs::write(
            fe.join("package.json"),
            r#"{"name":"fe","dependencies":{"react":"^19.0.0"},"devDependencies":{"vite":"^6.0.0"},"scripts":{"dev":"vite"}}"#,
        )
        .unwrap();

        let proj = inspect_project_folder(dir.path()).unwrap();
        assert_eq!(proj.category, ProjectCategory::Fullstack);
        assert_eq!(proj.databases.len(), 1);
        assert_eq!(proj.databases[0].engine, DatabaseEngine::Postgresql);
        assert_eq!(proj.databases[0].port, 5440);
        assert_eq!(proj.services.len(), 2);

        let be_svc = proj
            .services
            .iter()
            .find(|s| s.kind == ServiceKind::Backend)
            .unwrap();
        let fe_svc = proj
            .services
            .iter()
            .find(|s| s.kind == ServiceKind::Frontend)
            .unwrap();
        assert!(be_svc.depends_on.contains(&proj.databases[0].id));
        assert!(fe_svc.depends_on.contains(&be_svc.id));
    }
}
