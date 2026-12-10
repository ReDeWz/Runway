use dock_core::models::LaunchPreset;
use dock_core::DevDockEngine;
use std::path::{Path, PathBuf};

fn default_db_path() -> PathBuf {
    if let Ok(p) = std::env::var("DEVDOCK_DB") {
        return PathBuf::from(p);
    }
    PathBuf::from(r"E:\DevDock\data\catalog.db")
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        return;
    }

    let db_path = default_db_path();
    let engine = DevDockEngine::initialize(&db_path).expect("Failed to open DevDock catalog");

    match args[0].as_str() {
        "list" => {
            let projects = engine.list_projects().expect("Failed to list projects");
            println!("Linked projects ({}):", projects.len());
            for p in projects {
                println!(
                    "  - {} [{:?}] | {} svc, {} db | {}",
                    p.name,
                    p.category,
                    p.services.len(),
                    p.databases.len(),
                    p.root_path
                );
            }
        }
        "link" => {
            if args.len() < 2 {
                eprintln!("Usage: devdock-cli link <folder_path> [--favorite] [--name <custom>]");
                std::process::exit(1);
            }
            let folder = Path::new(&args[1]);
            let mut proj = engine
                .inspect_folder(folder)
                .unwrap_or_else(|e| panic!("Inspect failed for {}: {}", folder.display(), e));
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--favorite" => proj.favorite = true,
                    "--name" if i + 1 < args.len() => {
                        proj.name = args[i + 1].clone();
                        i += 1;
                    }
                    _ => {}
                }
                i += 1;
            }
            let saved = engine
                .link_or_update_project(proj)
                .expect("Failed to save project");
            println!(
                "LINKED: {} ({}) | {:?} | {} svc, {} db | tags=[{}]",
                saved.name,
                saved.id,
                saved.category,
                saved.services.len(),
                saved.databases.len(),
                saved.tags.join(", ")
            );
        }
        "preset" => {
            if args.len() < 3 {
                eprintln!("Usage: devdock-cli preset <name> <project_name_or_id>...");
                std::process::exit(1);
            }
            let preset_name = args[1].clone();
            let all = engine.list_projects().expect("Failed to list projects");
            let mut ids = Vec::new();
            for needle in &args[2..] {
                let nl = needle.to_lowercase();
                if let Some(found) = all
                    .iter()
                    .find(|p| p.id == *needle || p.name.to_lowercase() == nl)
                {
                    ids.push(found.id.clone());
                }
            }
            let existing = engine.list_presets().unwrap_or_default();
            let id = existing
                .into_iter()
                .find(|pr| pr.name.eq_ignore_ascii_case(&preset_name))
                .map(|pr| pr.id)
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

            let preset = LaunchPreset {
                id,
                name: preset_name,
                description: format!("{} project(s)", ids.len()),
                project_ids: ids,
                created_at: chrono::Utc::now().to_rfc3339(),
            };
            let saved = engine.save_preset(preset).expect("Failed to save preset");
            println!("PRESET SAVED: {} ({} projects)", saved.name, saved.project_ids.len());
        }
        "scan" => {
            let root = args.get(1).map(String::as_str).unwrap_or(r"E:\");
            let cands = engine
                .scan_root(Path::new(root), 2)
                .expect("Scan failed");
            println!("Candidates under {} ({}):", root, cands.len());
            for c in cands {
                println!(
                    "  [{}] {} ({:?}) - {} svc, {} db - {}",
                    if c.already_linked { "LINKED" } else { "NEW" },
                    c.name,
                    c.category,
                    c.services_count,
                    c.databases_count,
                    c.root_path
                );
            }
        }
        "status" => {
            let snap = engine.runtime_snapshot(true).expect("Snapshot failed");
            let t = &snap.telemetry;
            println!(
                "SYSTEM: CPU={:.1}% | RAM={:.1}/{:.1} GB | GPU={} ({:.0}% util, {:.1}/{:.1} GB VRAM, {:?}C)",
                t.global_cpu_percent,
                t.used_ram_mb / 1024.0,
                t.total_ram_mb / 1024.0,
                t.gpu_name.as_deref().unwrap_or("None"),
                t.gpu_util_percent,
                t.vram_used_mb / 1024.0,
                t.vram_total_mb / 1024.0,
                t.gpu_temp_c
            );
            println!(
                "ACTIVE: projects={} services={} (external={}) databases={}",
                t.running_projects,
                t.running_services,
                t.external_running_services,
                t.running_databases
            );
            let projs = engine.list_projects().unwrap_or_default();
            for s in &snap.services {
                let pname = projs
                    .iter()
                    .find(|p| p.id == s.project_id)
                    .map(|p| p.name.as_str())
                    .unwrap_or("?");
                let sname = projs
                    .iter()
                    .find(|p| p.id == s.project_id)
                    .and_then(|p| p.services.iter().find(|x| x.id == s.service_id))
                    .map(|x| x.name.as_str())
                    .unwrap_or("?");
                println!(
                    "  - {} / {} | {:?} | ext={} | pid={:?} | port={:?} | RAM={:.1}MB CPU={:.1}% VRAM={:.1}MB | url={:?}",
                    pname,
                    sname,
                    s.status,
                    s.external,
                    s.pid,
                    s.resolved_port,
                    s.memory_mb,
                    s.cpu_percent,
                    s.gpu_memory_mb,
                    s.url
                );
            }
        }
        "smoke-multi" => {
            // Launch 2+ static projects simultaneously, verify HTTP 200 & proxy, then clean shutdown
            let all = engine.list_projects().expect("Failed to list projects");
            let statics: Vec<_> = all
                .into_iter()
                .filter(|p| {
                    p.services
                        .iter()
                        .any(|s| s.runtime == dock_core::models::ServiceRuntime::RustStatic)
                })
                .take(3)
                .collect();
            if statics.is_empty() {
                eprintln!("No static projects linked to test.");
                std::process::exit(1);
            }
            engine.start_background_services().await;
            let mut launched_urls = Vec::new();
            for p in &statics {
                let st = engine.start_project(&p.id).await.expect("Failed to start project");
                for s in st {
                    if let Some(url) = s.url {
                        launched_urls.push((p.name.clone(), url, s.proxy_url));
                    }
                }
            }
            for (name, url, proxy_url) in &launched_urls {
                let resp = reqwest::get(url).await.expect("HTTP check failed");
                println!(
                    "LIVE_OK: {} -> {} (HTTP {}) | proxy={:?}",
                    name,
                    url,
                    resp.status().as_u16(),
                    proxy_url
                );
                assert!(resp.status().is_success());
            }
            let snap = engine.runtime_snapshot(true).expect("Snapshot failed");
            println!(
                "TELEMETRY: running_projects={} running_services={} managed_ram_mb={} devdock_ram_mb={}",
                snap.telemetry.running_projects,
                snap.telemetry.running_services,
                snap.telemetry.managed_ram_mb,
                snap.telemetry.devdock_ram_mb
            );
            engine.shutdown().await;
            println!("MULTI_SMOKE_CLEAN_SHUTDOWN=OK");
        }
        _ => print_usage(),
    }
}

fn print_usage() {
    println!("DevDock CLI (reuses dock-core directly)");
    println!("Commands:");
    println!("  devdock-cli list");
    println!("  devdock-cli link <folder_path> [--favorite] [--name <custom>]");
    println!("  devdock-cli scan <root_path>");
    println!("  devdock-cli preset <name> <project_name_or_id>...");
    println!("  devdock-cli smoke-multi");
}
