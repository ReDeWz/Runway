use dock_core::models::{
    ApiEndpoint, ApiProbeRequest, ApiProbeResponse, AppSettings, CodeSearchMatch, DatabaseEngine,
    EnvEntry, ExtensionManifest, LaunchPreset, ListeningPortInfo, LogEntry, PortableEngineStatus,
    Project, ProjectFileContent, ProjectInspection, RuntimeSnapshot, ScanCandidate,
    ServiceRuntimeState,
};
use dock_core::DevDockEngine;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;

pub struct AppState {
    pub engine: Arc<DevDockEngine>,
    pub ui_active: Arc<AtomicBool>,
}

fn map_err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// --- Catalog & Discovery ---

#[tauri::command]
pub fn list_projects(state: State<'_, AppState>) -> Result<Vec<Project>, String> {
    state.engine.list_projects().map_err(map_err)
}

#[tauri::command]
pub fn inspect_folder(state: State<'_, AppState>, path: String) -> Result<Project, String> {
    state.engine.inspect_folder(&PathBuf::from(path)).map_err(map_err)
}

#[tauri::command]
pub fn scan_root(state: State<'_, AppState>, root_path: String, max_depth: Option<usize>) -> Result<Vec<ScanCandidate>, String> {
    state.engine.scan_root(&PathBuf::from(root_path), max_depth.unwrap_or(2)).map_err(map_err)
}

#[tauri::command]
pub fn link_project(state: State<'_, AppState>, project: Project) -> Result<Project, String> {
    state.engine.link_or_update_project(project).map_err(map_err)
}

#[tauri::command]
pub async fn unlink_project(state: State<'_, AppState>, project_id: String) -> Result<(), String> {
    state.engine.unlink_project(&project_id).await.map_err(map_err)
}

#[tauri::command]
pub fn rescan_project(state: State<'_, AppState>, project_id: String) -> Result<Project, String> {
    state.engine.rescan_project(&project_id).map_err(map_err)
}

// --- Orchestration & Runtime ---

#[tauri::command]
pub async fn start_project(app: tauri::AppHandle, state: State<'_, AppState>, project_id: String) -> Result<Vec<ServiceRuntimeState>, String> {
    let proj = state.engine.catalog.get_project(&project_id).map_err(map_err)?;
    let launched = state.engine.start_project(&project_id).await.map_err(map_err)?;
    if proj.auto_open_browser {
        if let Some(url) = launched.iter().find_map(|s| s.url.as_ref()) {
            let _ = app.opener().open_url(url, None::<&str>);
        }
    }
    Ok(launched)
}

#[tauri::command]
pub async fn stop_project(state: State<'_, AppState>, project_id: String) -> Result<(), String> {
    state.engine.stop_project(&project_id).await.map_err(map_err)
}

#[tauri::command]
pub async fn restart_project(state: State<'_, AppState>, project_id: String) -> Result<Vec<ServiceRuntimeState>, String> {
    state.engine.stop_project(&project_id).await.map_err(map_err)?;
    state.engine.start_project(&project_id).await.map_err(map_err)
}

#[tauri::command]
pub async fn start_service(state: State<'_, AppState>, project_id: String, service_id: String) -> Result<ServiceRuntimeState, String> {
    state.engine.start_service(&project_id, &service_id).await.map_err(map_err)
}

#[tauri::command]
pub async fn stop_service(state: State<'_, AppState>, service_id: String) -> Result<(), String> {
    state.engine.stop_service(&service_id).await.map_err(map_err)
}

#[tauri::command]
pub async fn stop_all(state: State<'_, AppState>) -> Result<(), String> {
    state.engine.stop_all().await;
    Ok(())
}

#[tauri::command]
pub fn get_runtime_snapshot(state: State<'_, AppState>, include_metrics: Option<bool>) -> Result<RuntimeSnapshot, String> {
    let active = include_metrics.unwrap_or_else(|| state.ui_active.load(Ordering::Relaxed));
    state.engine.runtime_snapshot(active).map_err(map_err)
}

#[tauri::command]
pub fn get_service_logs(state: State<'_, AppState>, service_id: String, after_id: Option<u64>, limit: Option<usize>) -> Vec<LogEntry> {
    state.engine.get_logs(&service_id, after_id, limit.unwrap_or(500))
}

#[tauri::command]
pub fn get_project_logs(state: State<'_, AppState>, project_id: String, limit: Option<usize>) -> Vec<LogEntry> {
    state.engine.get_project_logs(&project_id, limit.unwrap_or(600))
}

#[tauri::command]
pub fn clear_service_logs(state: State<'_, AppState>, service_id: String) {
    state.engine.clear_logs(&service_id);
}

#[tauri::command]
pub fn read_project_env(state: State<'_, AppState>, project_id: String, rel_file: String) -> Result<Vec<EnvEntry>, String> {
    state.engine.read_project_env(&project_id, &rel_file).map_err(map_err)
}

#[tauri::command]
pub fn write_project_env(state: State<'_, AppState>, project_id: String, rel_file: String, entries: Vec<EnvEntry>) -> Result<(), String> {
    state.engine.write_project_env(&project_id, &rel_file, &entries).map_err(map_err)
}

// --- Databases, Ports, Presets & Settings ---

#[tauri::command]
pub fn list_portable_databases(state: State<'_, AppState>) -> Vec<PortableEngineStatus> {
    state.engine.list_portable_databases()
}

#[tauri::command]
pub async fn install_portable_database(state: State<'_, AppState>, engine: DatabaseEngine) -> Result<PortableEngineStatus, String> {
    state.engine.install_portable_database(engine).await.map_err(map_err)
}

#[tauri::command]
pub async fn start_portable_database(state: State<'_, AppState>, engine: DatabaseEngine, port: Option<u16>) -> Result<(), String> {
    state.engine.start_portable_database(engine, port).await.map_err(map_err)
}

#[tauri::command]
pub async fn stop_portable_database(state: State<'_, AppState>, engine: DatabaseEngine) -> Result<(), String> {
    state.engine.stop_portable_database(engine).await.map_err(map_err)
}

#[tauri::command]
pub async fn uninstall_portable_database(state: State<'_, AppState>, engine: DatabaseEngine, purge_data: Option<bool>) -> Result<(), String> {
    state.engine.uninstall_portable_database(engine, purge_data.unwrap_or(false)).await.map_err(map_err)
}

#[tauri::command]
pub fn list_active_ports(state: State<'_, AppState>) -> Result<Vec<ListeningPortInfo>, String> {
    state.engine.list_active_ports().map_err(map_err)
}

#[tauri::command]
pub fn kill_external_pid(state: State<'_, AppState>, pid: u32) -> Result<(), String> {
    state.engine.kill_external_pid(pid).map_err(map_err)
}

#[tauri::command]
pub async fn check_docker_available(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(state.engine.databases.is_docker_available().await)
}

#[tauri::command]
pub fn list_presets(state: State<'_, AppState>) -> Result<Vec<LaunchPreset>, String> {
    state.engine.list_presets().map_err(map_err)
}

#[tauri::command]
pub fn save_preset(state: State<'_, AppState>, preset: LaunchPreset) -> Result<LaunchPreset, String> {
    state.engine.save_preset(preset).map_err(map_err)
}

#[tauri::command]
pub fn delete_preset(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.engine.delete_preset(&id).map_err(map_err)
}

#[tauri::command]
pub async fn launch_preset(state: State<'_, AppState>, id: String) -> Result<usize, String> {
    let preset = state.engine.list_presets().map_err(map_err)?.into_iter().find(|p| p.id == id)
        .ok_or_else(|| format!("Preset {} not found", id))?;
    let mut started = 0usize;
    for pid in preset.project_ids {
        if state.engine.start_project(&pid).await.is_ok() { started += 1; }
    }
    Ok(started)
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state.engine.get_settings().map_err(map_err)
}

#[tauri::command]
pub fn save_settings(app: tauri::AppHandle, state: State<'_, AppState>, settings: AppSettings) -> Result<(), String> {
    state.engine.save_settings(&settings).map_err(map_err)?;
    if let Some(win) = app.get_webview_window("main") {
        crate::tray::apply_window_glass(&win, &settings.theme);
    }
    Ok(())
}

#[tauri::command]
pub fn open_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    app.opener().open_url(url, None::<&str>).map_err(map_err)
}

#[tauri::command]
pub fn open_path_target(path: String, target: String) -> Result<(), String> {
    match target.to_lowercase().as_str() {
        "explorer" | "folder" => { std::process::Command::new("explorer.exe").arg(&path).spawn().map_err(map_err)?; }
        "terminal" | "wt" => {
            if std::process::Command::new("wt.exe").args(["-d", &path]).spawn().is_err() {
                std::process::Command::new("cmd.exe")
                    .args(["/C", "start", "powershell.exe", "-NoExit", "-Command", &format!("Set-Location '{}'", path)])
                    .stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(map_err)?;
            }
        }
        other => {
            let cmd = if matches!(other, "code" | "vscode") { "code" } else { other };
            std::process::Command::new("cmd.exe").args(["/C", cmd, &path])
                .stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(map_err)?;
        }
    }
    Ok(())
}

#[tauri::command]
pub fn set_telemetry_active(state: State<'_, AppState>, active: bool) {
    state.ui_active.store(active, Ordering::Relaxed);
}

// --- Extensions, Deep Project Inspector, Code Editor & REST API ---

#[tauri::command]
pub fn list_extensions(state: State<'_, AppState>) -> Result<Vec<ExtensionManifest>, String> {
    state.engine.list_extensions().map_err(map_err)
}

#[tauri::command]
pub fn set_extension_enabled(state: State<'_, AppState>, id: String, enabled: bool) -> Result<ExtensionManifest, String> {
    state.engine.set_extension_enabled(&id, enabled).map_err(map_err)
}

#[tauri::command]
pub fn create_custom_extension(state: State<'_, AppState>, name: String, description: String, command: String) -> Result<ExtensionManifest, String> {
    state.engine.create_custom_extension(&name, &description, command).map_err(map_err)
}

#[tauri::command]
pub async fn run_extension_action(state: State<'_, AppState>, project_id: String, extension_id: String, action_id: String) -> Result<u32, String> {
    state.engine.run_extension_action(&project_id, &extension_id, &action_id).await.map_err(map_err)
}

#[tauri::command]
pub async fn inspect_project_deep(state: State<'_, AppState>, project_id: String, include_artifacts: Option<bool>) -> Result<ProjectInspection, String> {
    let (engine, inc) = (Arc::clone(&state.engine), include_artifacts.unwrap_or(false));
    tokio::task::spawn_blocking(move || engine.inspect_project_deep(&project_id, inc))
        .await.map_err(|e| format!("Inspector worker failed: {}", e))?.map_err(map_err)
}

#[tauri::command]
pub fn list_platform_api_endpoints(state: State<'_, AppState>) -> Vec<ApiEndpoint> {
    state.engine.list_platform_api_endpoints()
}

#[tauri::command]
pub async fn probe_api(state: State<'_, AppState>, request: ApiProbeRequest) -> Result<ApiProbeResponse, String> {
    state.engine.probe_api(request).await.map_err(map_err)
}

#[tauri::command]
pub fn get_proxy_base_url(state: State<'_, AppState>) -> String {
    state.engine.proxy_base_url()
}

#[tauri::command]
pub fn read_project_file(state: State<'_, AppState>, project_id: String, rel_path: String) -> Result<ProjectFileContent, String> {
    state.engine.read_project_file(&project_id, &rel_path).map_err(map_err)
}

#[tauri::command]
pub fn write_project_file(state: State<'_, AppState>, project_id: String, rel_path: String, content: String) -> Result<ProjectFileContent, String> {
    state.engine.write_project_file(&project_id, &rel_path, &content).map_err(map_err)
}

#[tauri::command]
pub async fn search_project_content(state: State<'_, AppState>, project_id: String, query: String, max_results: Option<usize>) -> Result<Vec<CodeSearchMatch>, String> {
    let (engine, limit) = (Arc::clone(&state.engine), max_results.unwrap_or(150));
    tokio::task::spawn_blocking(move || engine.search_project_content(&project_id, &query, limit))
        .await.map_err(|e| format!("Search worker failed: {}", e))?.map_err(map_err)
}

#[derive(serde::Serialize)]
pub struct StartupRoute {
    pub view: Option<String>,
    pub tab: Option<String>,
    pub project: Option<String>,
    pub theme: Option<String>,
}

#[tauri::command]
pub fn get_startup_route() -> StartupRoute {
    let args: Vec<String> = std::env::args().collect();
    let flag = |f: &str| args.windows(2).find(|w| w[0] == f).map(|w| w[1].clone());
    StartupRoute { view: flag("--view"), tab: flag("--tab"), project: flag("--project"), theme: flag("--theme") }
}
