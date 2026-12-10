use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProjectCategory {
    Static,
    Web,
    Fullstack,
    Monorepo,
    Rust,
    Java,
    Python,
    Mobile,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    StaticSite,
    Frontend,
    Backend,
    Worker,
    Desktop,
    Script,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceRuntime {
    RustStatic,
    Node,
    Npm,
    Pnpm,
    Bun,
    Yarn,
    Cargo,
    Maven,
    Gradle,
    Python,
    Go,
    Shell,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LaunchMode {
    Dev,
    Preview,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HealthCheckKind {
    Tcp,
    Http,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HealthCheck {
    pub kind: HealthCheckKind,
    pub host: String,
    pub port: u16,
    pub path: Option<String>,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceConfig {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub kind: ServiceKind,
    pub working_dir: String,
    pub runtime: ServiceRuntime,
    pub dev_command: String,
    pub preview_command: Option<String>,
    pub launch_mode: LaunchMode,
    pub port: Option<u16>,
    pub auto_port: bool,
    pub port_env_var: Option<String>,
    pub port_arg_template: Option<String>,
    pub depends_on: Vec<String>,
    pub health_check: Option<HealthCheck>,
    pub env_file: Option<String>,
    pub extra_env: BTreeMap<String, String>,
    pub enabled: bool,
    pub open_url_path: Option<String>,
    pub spa_fallback: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum DatabaseEngine {
    Postgresql,
    Mysql,
    Mariadb,
    Mongodb,
    Redis,
    Sqlite,
    CustomCompose,
}

impl DatabaseEngine {
    pub fn default_port(&self) -> u16 {
        match self {
            Self::Postgresql => 5432,
            Self::Mysql => 3306,
            Self::Mariadb => 3307,
            Self::Mongodb => 27017,
            Self::Redis => 6379,
            Self::Sqlite => 0,
            Self::CustomCompose => 0,
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Postgresql => "PostgreSQL",
            Self::Mysql => "MySQL",
            Self::Mariadb => "MariaDB",
            Self::Mongodb => "MongoDB",
            Self::Redis => "Redis / Valkey",
            Self::Sqlite => "SQLite",
            Self::CustomCompose => "Docker Compose",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DatabaseProvider {
    Portable,
    DockerShared,
    DockerCompose,
    External,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DatabaseBinding {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub engine: DatabaseEngine,
    pub provider: DatabaseProvider,
    pub host: String,
    pub port: u16,
    pub database_name: String,
    pub username: String,
    pub password: String,
    pub compose_file: Option<String>,
    pub compose_services: Vec<String>,
    pub compose_profiles: Vec<String>,
    pub container_name: Option<String>,
    pub connection_uri: Option<String>,
    pub auto_start: bool,
    pub auto_stop_when_unused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EcoProfile {
    pub node_max_old_space_mb: Option<u32>,
    pub java_xms_mb: Option<u32>,
    pub java_xmx_mb: Option<u32>,
    pub disable_telemetry: bool,
    pub prefer_bun: bool,
    pub prefer_static_preview: bool,
    pub log_buffer_lines: usize,
}

impl Default for EcoProfile {
    fn default() -> Self {
        Self {
            node_max_old_space_mb: Some(1024),
            java_xms_mb: Some(128),
            java_xmx_mb: Some(512),
            disable_telemetry: true,
            prefer_bun: false,
            prefer_static_preview: false,
            log_buffer_lines: 2000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub root_path: String,
    pub category: ProjectCategory,
    pub tags: Vec<String>,
    pub description: String,
    pub favorite: bool,
    pub auto_open_browser: bool,
    pub subdomain: Option<String>,
    pub eco_profile: EcoProfile,
    pub services: Vec<ServiceConfig>,
    pub databases: Vec<DatabaseBinding>,
    pub created_at: String,
    pub updated_at: String,
    pub last_launched_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LaunchPreset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub project_ids: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeStatus {
    Stopped,
    Starting,
    Running,
    Stopping,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceRuntimeState {
    pub service_id: String,
    pub project_id: String,
    pub status: RuntimeStatus,
    pub external: bool,
    pub pid: Option<u32>,
    pub resolved_port: Option<u16>,
    pub url: Option<String>,
    pub proxy_url: Option<String>,
    pub started_at: Option<String>,
    pub cpu_percent: f32,
    pub memory_mb: f64,
    pub gpu_memory_mb: f64,
    pub exit_code: Option<i32>,
    pub last_error: Option<String>,
    pub process_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseRuntimeState {
    pub binding_id: String,
    pub project_id: String,
    pub engine: DatabaseEngine,
    pub provider: DatabaseProvider,
    pub status: RuntimeStatus,
    pub pid: Option<u32>,
    pub resolved_port: u16,
    pub cpu_percent: f32,
    pub memory_mb: f64,
    pub active_consumers: usize,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogStream {
    Stdout,
    Stderr,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: u64,
    pub timestamp_ms: i64,
    pub service_id: String,
    pub project_id: String,
    pub stream: LogStream,
    pub line: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemTelemetry {
    pub total_ram_mb: f64,
    pub used_ram_mb: f64,
    pub global_cpu_percent: f32,
    pub gpu_available: bool,
    pub gpu_name: Option<String>,
    pub gpu_util_percent: f32,
    pub vram_used_mb: f64,
    pub vram_total_mb: f64,
    pub gpu_temp_c: Option<u32>,
    pub devdock_ram_mb: f64,
    pub devdock_cpu_percent: f32,
    pub managed_ram_mb: f64,
    pub managed_cpu_percent: f32,
    pub running_projects: usize,
    pub running_services: usize,
    pub external_running_services: usize,
    pub running_databases: usize,
    pub docker_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortableEngineStatus {
    pub engine: DatabaseEngine,
    pub display_name: String,
    pub version: String,
    pub installed: bool,
    pub install_dir: String,
    pub data_dir: String,
    pub binary_path: Option<String>,
    pub download_url: String,
    pub default_port: u16,
    pub running: bool,
    pub pid: Option<u32>,
    pub memory_mb: f64,
    pub size_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub data_dir: String,
    pub portable_db_dir: String,
    pub proxy_enabled: bool,
    pub proxy_port: u16,
    pub minimize_to_tray: bool,
    pub hibernate_webview_in_tray: bool,
    pub theme: String,
    pub layout_mode: String,
    pub default_ide: String,
    pub telemetry_interval_ms: u64,
    pub default_eco_profile: EcoProfile,
}

/// Resolve the portable app root: reuses an existing `data/` folder next to the executable
/// (or in its parent workspace during `cargo` builds), otherwise `%LOCALAPPDATA%\Ranway`.
pub fn default_app_root() -> std::path::PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent();
        for _ in 0..4 {
            if let Some(dir) = cur {
                if dir.join("data").is_dir() {
                    return dir.to_path_buf();
                }
                cur = dir.parent();
            }
        }
    }
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        if !local_app_data.trim().is_empty() {
            return std::path::PathBuf::from(local_app_data).join("Ranway");
        }
    }
    std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
}

impl Default for AppSettings {
    fn default() -> Self {
        let root = default_app_root();
        Self {
            data_dir: root.join("data").to_string_lossy().to_string(),
            portable_db_dir: root.join("runtimes").join("db").to_string_lossy().to_string(),
            proxy_enabled: true,
            proxy_port: 7777,
            minimize_to_tray: true,
            hibernate_webview_in_tray: true,
            theme: "dark".to_string(),
            layout_mode: "lines".to_string(),
            default_ide: "code".to_string(),
            telemetry_interval_ms: 2000,
            default_eco_profile: EcoProfile::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanCandidate {
    pub root_path: String,
    pub name: String,
    pub category: ProjectCategory,
    pub tags: Vec<String>,
    pub services_count: usize,
    pub databases_count: usize,
    pub already_linked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvEntry {
    pub key: String,
    pub value: String,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortConflictInfo {
    pub requested_port: u16,
    pub resolved_port: u16,
    pub reassigned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeSnapshot {
    pub services: Vec<ServiceRuntimeState>,
    pub databases: Vec<DatabaseRuntimeState>,
    pub telemetry: SystemTelemetry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbInstallProgress {
    pub engine: DatabaseEngine,
    pub stage: String,
    pub downloaded_mb: f64,
    pub total_mb: f64,
    pub percent: f32,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListeningPortInfo {
    pub port: u16,
    pub address: String,
    pub pid: u32,
    pub process_name: String,
    pub managed_by_devdock: bool,
    pub service_name: Option<String>,
}

// === EXTENSIONS & DEEP PROJECT INSPECTOR DOMAIN MODELS ===

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionKind {
    Builtin,
    CustomCommand,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionAction {
    pub id: String,
    pub label: String,
    pub command: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub category: String,
    pub description: String,
    pub kind: ExtensionKind,
    pub enabled: bool,
    pub capabilities: Vec<String>,
    pub actions: Vec<ExtensionAction>,
    pub manifest_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileMetric {
    pub rel_path: String,
    pub name: String,
    pub directory: String,
    pub extension: String,
    pub language: String,
    pub bytes: u64,
    pub disk_bytes: u64,
    pub lines: usize,
    pub code_lines: usize,
    pub is_binary: bool,
    pub is_artifact: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanguageStat {
    pub language: String,
    pub files: usize,
    pub bytes: u64,
    pub lines: usize,
    pub code_lines: usize,
    pub percent_code: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleCluster {
    pub name: String,
    pub rel_path: String,
    pub kind: String,
    pub files: usize,
    pub bytes: u64,
    pub code_lines: usize,
    pub primary_language: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopologyNode3D {
    pub id: String,
    pub label: String,
    pub subtitle: String,
    pub kind: String, // "frontend" | "backend" | "database" | "module" | "static" | "worker"
    pub layer: u8,    // 0 = DB, 1 = Backend/Core, 2 = Frontend/UI, 3 = Modules
    pub rel_path: Option<String>,
    pub files: usize,
    pub bytes: u64,
    pub disk_bytes: u64,
    pub code_lines: usize,
    pub port: Option<u16>,
    pub active: bool,
    pub memory_mb: f64,
    pub cpu_percent: f32,
    pub runtime: Option<String>,
    pub command: Option<String>,
    pub languages: Vec<String>,
    pub endpoints_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopologyEdge3D {
    pub from: String,
    pub to: String,
    pub label: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiEndpoint {
    pub id: String,
    pub group: String,
    pub method: String, // GET | POST | PUT | PATCH | DELETE
    pub path: String,
    pub summary: String,
    pub source_file: String,
    pub source_line: usize,
    pub framework: String,
    pub path_params: Vec<String>,
    pub query_params: Vec<String>,
    pub request_dto: Option<String>,
    pub sample_body: Option<String>,
    pub empty_body: Option<String>,
    pub sample_response: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFileContent {
    pub rel_path: String,
    pub name: String,
    pub language: String,
    pub bytes: u64,
    pub disk_bytes: u64,
    pub lines: usize,
    pub code_lines: usize,
    pub is_binary: bool,
    pub is_image: bool,
    pub truncated: bool,
    pub content: String,
    pub data_uri: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeSearchMatch {
    pub rel_path: String,
    pub line_number: usize,
    pub column: usize,
    pub line_text: String,
    pub language: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectInspection {
    pub project_id: String,
    pub project_name: String,
    pub root_path: String,
    pub scanned_at: String,
    pub scan_duration_ms: u64,
    pub total_files: usize,
    pub source_files: usize,
    pub total_dirs: usize,
    pub total_bytes: u64,
    pub total_disk_bytes: u64,
    pub source_bytes: u64,
    pub artifact_bytes: u64,
    pub total_lines: usize,
    pub code_lines: usize,
    pub languages: Vec<LanguageStat>,
    pub modules: Vec<ModuleCluster>,
    pub files: Vec<FileMetric>,
    pub truncated_files: bool,
    pub nodes_3d: Vec<TopologyNode3D>,
    pub edges_3d: Vec<TopologyEdge3D>,
    pub api_endpoints: Vec<ApiEndpoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiProbeRequest {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiProbeResponse {
    pub status: u16,
    pub status_text: String,
    pub duration_ms: u64,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    pub content_type: String,
}
