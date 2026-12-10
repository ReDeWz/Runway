#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod tray;

use commands::AppState;
use dock_core::models::LogEntry;
use dock_core::DevDockEngine;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{Emitter, Manager, WindowEvent};

fn resolve_catalog_db_path() -> PathBuf {
    dock_core::models::default_app_root().join("data").join("catalog.db")
}

fn main() {
    let db_path = resolve_catalog_db_path();
    let engine = Arc::new(
        DevDockEngine::initialize(&db_path).expect("Failed to initialize DevDock core engine"),
    );
    engine.attach_platform_rest_api();
    let ui_active = Arc::new(AtomicBool::new(true));

    let engine_setup = Arc::clone(&engine);
    let ui_active_setup = Arc::clone(&ui_active);
    let engine_exit = Arc::clone(&engine);

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState {
            engine: Arc::clone(&engine),
            ui_active: Arc::clone(&ui_active),
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            tray::setup_tray(&handle)?;
            if let Some(win) = app.get_webview_window("main") {
                let cli_theme = std::env::args().collect::<Vec<_>>().windows(2).find(|w| w[0] == "--theme").map(|w| w[1].clone());
                let theme = cli_theme.unwrap_or_else(|| engine_setup.get_settings().unwrap_or_default().theme);
                tray::apply_window_glass(&win, &theme);
            }

            // Start proxy & warm Docker cache asynchronously
            let bg_engine = Arc::clone(&engine_setup);
            tauri::async_runtime::spawn(async move {
                bg_engine.start_background_services().await;
            });

            // Forward portable DB download/extract progress events to UI
            let mut db_rx = engine_setup.databases.subscribe_progress();
            let db_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                while let Ok(progress) = db_rx.recv().await {
                    let _ = db_handle.emit("devdock://db-progress", progress);
                }
            });

            // Periodic low-cost tray tooltip refresh (every 5s) so user sees active count in System Tray
            let tray_engine = Arc::clone(&engine_setup);
            let tray_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_secs(5));
                loop {
                    tick.tick().await;
                    if let Ok(snap) = tray_engine.runtime_snapshot(false) {
                        let tip = if snap.telemetry.running_services > 0 || snap.telemetry.running_databases > 0 {
                            format!(
                                "Ranway — {} project(s), {} svc, {} DB running",
                                snap.telemetry.running_projects,
                                snap.telemetry.running_services,
                                snap.telemetry.running_databases
                            )
                        } else {
                            "Ranway — Idle (Local Project Orchestrator)".to_string()
                        };
                        if let Some(tray) = tray_handle.tray_by_id("devdock-tray") {
                            let _ = tray.set_tooltip(Some(tip));
                        }
                    }
                }
            });

            // Throttled log event batcher: flushes every 80ms ONLY while main WebView is active!
            // Zero IPC and zero UI work while hibernated in System Tray.
            let mut log_rx = engine_setup.logs.subscribe();
            let ui_flag = Arc::clone(&ui_active_setup);
            let log_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let mut batch: Vec<LogEntry> = Vec::with_capacity(64);
                let mut tick = tokio::time::interval(Duration::from_millis(80));
                loop {
                    tokio::select! {
                        recv = log_rx.recv() => {
                            match recv {
                                Ok(entry) => {
                                    if ui_flag.load(Ordering::Relaxed) {
                                        batch.push(entry);
                                        if batch.len() >= 80 {
                                            let payload = std::mem::take(&mut batch);
                                            let _ = log_handle.emit("devdock://logs", payload);
                                        }
                                    }
                                }
                                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                            }
                        }
                        _ = tick.tick() => {
                            if !batch.is_empty() && ui_flag.load(Ordering::Relaxed) {
                                let payload = std::mem::take(&mut batch);
                                let _ = log_handle.emit("devdock://logs", payload);
                            } else if !batch.is_empty() {
                                batch.clear();
                            }
                        }
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                let settings = state.engine.get_settings().unwrap_or_default();
                if settings.minimize_to_tray {
                    state.ui_active.store(false, Ordering::Relaxed);
                    if settings.hibernate_webview_in_tray {
                        // Allow the WebView2 window to close so Chromium/WebView2 RAM drops to ~0 MB!
                        // The Tray + Rust engine remain running (~8-12 MB RAM total) and clicking the
                        // tray icon recreates the window cleanly.
                        return;
                    } else {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_projects,
            commands::inspect_folder,
            commands::scan_root,
            commands::link_project,
            commands::unlink_project,
            commands::rescan_project,
            commands::start_project,
            commands::stop_project,
            commands::restart_project,
            commands::start_service,
            commands::stop_service,
            commands::stop_all,
            commands::get_runtime_snapshot,
            commands::get_service_logs,
            commands::get_project_logs,
            commands::clear_service_logs,
            commands::read_project_env,
            commands::write_project_env,
            commands::list_portable_databases,
            commands::install_portable_database,
            commands::start_portable_database,
            commands::stop_portable_database,
            commands::uninstall_portable_database,
            commands::check_docker_available,
            commands::list_active_ports,
            commands::kill_external_pid,
            commands::list_presets,
            commands::save_preset,
            commands::delete_preset,
            commands::launch_preset,
            commands::get_settings,
            commands::save_settings,
            commands::open_url,
            commands::open_path_target,
            commands::set_telemetry_active,
            commands::list_extensions,
            commands::set_extension_enabled,
            commands::create_custom_extension,
            commands::run_extension_action,
            commands::inspect_project_deep,
            commands::list_platform_api_endpoints,
            commands::probe_api,
            commands::get_proxy_base_url,
            commands::read_project_file,
            commands::write_project_file,
            commands::search_project_content,
            commands::get_startup_route,
        ])
        .build(tauri::generate_context!())
        .expect("Error while building DevDock Tauri application");

    app.run(move |_app_handle, event| {
        if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
            // Keep background Rust daemon alive in Tray when main WebView hibernates (code == None)
            if code.is_none() {
                api.prevent_exit();
                return;
            }
            let eng = Arc::clone(&engine_exit);
            tauri::async_runtime::block_on(async move {
                eng.shutdown().await;
            });
        }
    });
}
