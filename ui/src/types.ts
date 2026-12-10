export type ProjectCategory =
  | "static"
  | "web"
  | "fullstack"
  | "monorepo"
  | "rust"
  | "java"
  | "python"
  | "mobile"
  | "custom";

export type ServiceKind =
  | "static_site"
  | "frontend"
  | "backend"
  | "worker"
  | "desktop"
  | "script";

export type ServiceRuntime =
  | "rust_static"
  | "node"
  | "npm"
  | "pnpm"
  | "bun"
  | "yarn"
  | "cargo"
  | "maven"
  | "gradle"
  | "python"
  | "go"
  | "shell"
  | "custom";

export type LaunchMode = "dev" | "preview";

export type HealthCheckKind = "tcp" | "http";

export interface HealthCheck {
  kind: HealthCheckKind;
  host: string;
  port: number;
  path?: string | null;
  timeout_secs: number;
}

export interface ServiceConfig {
  id: string;
  project_id: string;
  name: string;
  kind: ServiceKind;
  working_dir: string;
  runtime: ServiceRuntime;
  dev_command: string;
  preview_command?: string | null;
  launch_mode: LaunchMode;
  port?: number | null;
  auto_port: boolean;
  port_env_var?: string | null;
  port_arg_template?: string | null;
  depends_on: string[];
  health_check?: HealthCheck | null;
  env_file?: string | null;
  extra_env: Record<string, string>;
  enabled: boolean;
  open_url_path?: string | null;
  spa_fallback: boolean;
}

export type DatabaseEngine =
  | "postgresql"
  | "mysql"
  | "mariadb"
  | "mongodb"
  | "redis"
  | "sqlite"
  | "custom_compose";

export type DatabaseProvider =
  | "portable"
  | "docker_shared"
  | "docker_compose"
  | "external";

export interface DatabaseBinding {
  id: string;
  project_id: string;
  name: string;
  engine: DatabaseEngine;
  provider: DatabaseProvider;
  host: string;
  port: number;
  database_name: string;
  username: string;
  password: string;
  compose_file?: string | null;
  compose_services: string[];
  compose_profiles: string[];
  container_name?: string | null;
  connection_uri?: string | null;
  auto_start: boolean;
  auto_stop_when_unused: boolean;
}

export interface EcoProfile {
  node_max_old_space_mb?: number | null;
  java_xms_mb?: number | null;
  java_xmx_mb?: number | null;
  disable_telemetry: boolean;
  prefer_bun: boolean;
  prefer_static_preview: boolean;
  log_buffer_lines: number;
}

export interface Project {
  id: string;
  name: string;
  root_path: string;
  category: ProjectCategory;
  tags: string[];
  description: string;
  favorite: boolean;
  auto_open_browser: boolean;
  subdomain?: string | null;
  eco_profile: EcoProfile;
  services: ServiceConfig[];
  databases: DatabaseBinding[];
  created_at: string;
  updated_at: string;
  last_launched_at?: string | null;
}

export interface LaunchPreset {
  id: string;
  name: string;
  description: string;
  project_ids: string[];
  created_at: string;
}

export type RuntimeStatus =
  | "stopped"
  | "starting"
  | "running"
  | "stopping"
  | "error";

export interface ServiceRuntimeState {
  service_id: string;
  project_id: string;
  status: RuntimeStatus;
  external: boolean;
  pid?: number | null;
  resolved_port?: number | null;
  url?: string | null;
  proxy_url?: string | null;
  started_at?: string | null;
  cpu_percent: number;
  memory_mb: number;
  gpu_memory_mb: number;
  exit_code?: number | null;
  last_error?: string | null;
  process_count: number;
}

export interface DatabaseRuntimeState {
  binding_id: string;
  project_id: string;
  engine: DatabaseEngine;
  provider: DatabaseProvider;
  status: RuntimeStatus;
  pid?: number | null;
  resolved_port: number;
  cpu_percent: number;
  memory_mb: number;
  active_consumers: number;
  last_error?: string | null;
}

export interface SystemTelemetry {
  total_ram_mb: number;
  used_ram_mb: number;
  global_cpu_percent: number;
  gpu_available: boolean;
  gpu_name?: string | null;
  gpu_util_percent: number;
  vram_used_mb: number;
  vram_total_mb: number;
  gpu_temp_c?: number | null;
  devdock_ram_mb: number;
  devdock_cpu_percent: number;
  managed_ram_mb: number;
  managed_cpu_percent: number;
  running_projects: number;
  running_services: number;
  external_running_services: number;
  running_databases: number;
  docker_available: boolean;
}

export interface RuntimeSnapshot {
  services: ServiceRuntimeState[];
  databases: DatabaseRuntimeState[];
  telemetry: SystemTelemetry;
}

export interface LogEntry {
  id: number;
  timestamp_ms: number;
  service_id: string;
  project_id: string;
  stream: "stdout" | "stderr" | "system";
  line: string;
}

export interface PortableEngineStatus {
  engine: DatabaseEngine;
  display_name: string;
  version: string;
  installed: boolean;
  install_dir: string;
  data_dir: string;
  binary_path?: string | null;
  download_url: string;
  default_port: number;
  running: boolean;
  pid?: number | null;
  memory_mb: number;
  size_mb: number;
}

export interface AppSettings {
  data_dir: string;
  portable_db_dir: string;
  proxy_enabled: boolean;
  proxy_port: number;
  minimize_to_tray: boolean;
  hibernate_webview_in_tray: boolean;
  theme: "dark" | "white";
  layout_mode: "lines" | "cards";
  default_ide: string;
  telemetry_interval_ms: number;
  default_eco_profile: EcoProfile;
}

export interface ScanCandidate {
  root_path: string;
  name: string;
  category: ProjectCategory;
  tags: string[];
  services_count: number;
  databases_count: number;
  already_linked: boolean;
}

export interface EnvEntry {
  key: string;
  value: string;
  comment?: string | null;
}

export interface DbInstallProgress {
  engine: DatabaseEngine;
  stage: string;
  downloaded_mb: number;
  total_mb: number;
  percent: number;
  message: string;
}

export interface ListeningPortInfo {
  port: number;
  address: string;
  pid: number;
  process_name: string;
  managed_by_devdock: boolean;
  service_name?: string | null;
}

// --- Extensions & Deep Project Inspector ---

export type ExtensionKind = "builtin" | "custom";

export interface ExtensionAction {
  id: string;
  label: string;
  command: string;
  description: string;
}

export interface ExtensionManifest {
  id: string;
  name: string;
  version: string;
  author: string;
  category: string;
  description: string;
  kind: ExtensionKind;
  enabled: boolean;
  capabilities: string[];
  actions: ExtensionAction[];
  manifest_path?: string | null;
}

export interface FileMetric {
  rel_path: string;
  name: string;
  directory: string;
  extension: string;
  language: string;
  bytes: number;
  disk_bytes: number;
  lines: number;
  code_lines: number;
  is_binary: boolean;
  is_artifact: boolean;
}

export interface LanguageStat {
  language: string;
  files: number;
  bytes: number;
  lines: number;
  code_lines: number;
  percent_code: number;
}

export interface ModuleCluster {
  name: string;
  rel_path: string;
  kind: string;
  files: number;
  bytes: number;
  code_lines: number;
  primary_language: string;
}

export interface TopologyNode3D {
  id: string;
  label: string;
  subtitle: string;
  kind: string; // "frontend" | "backend" | "database" | "module" | "static" | "worker"
  layer: number; // 0 = DB, 1 = Backend/Core, 2 = Frontend/UI, 3 = Modules
  rel_path?: string | null;
  files: number;
  bytes: number;
  disk_bytes: number;
  code_lines: number;
  port?: number | null;
  active: boolean;
  memory_mb: number;
  cpu_percent: number;
  runtime?: string | null;
  command?: string | null;
  languages: string[];
  endpoints_count: number;
}

export interface TopologyEdge3D {
  from: string;
  to: string;
  label: string;
  active: boolean;
}

export interface ApiEndpoint {
  id: string;
  group: string;
  method: string; // GET | POST | PUT | PATCH | DELETE
  path: string;
  summary: string;
  source_file: string;
  source_line: number;
  framework: string;
  path_params: string[];
  query_params: string[];
  request_dto?: string | null;
  sample_body?: string | null;
  empty_body?: string | null;
  sample_response?: string | null;
}

export interface ProjectFileContent {
  rel_path: string;
  name: string;
  language: string;
  bytes: number;
  disk_bytes: number;
  lines: number;
  code_lines: number;
  is_binary: boolean;
  is_image: boolean;
  truncated: boolean;
  content: string;
  data_uri?: string | null;
}

export interface CodeSearchMatch {
  rel_path: string;
  line_number: number;
  column: number;
  line_text: string;
  language: string;
}

export interface ProjectInspection {
  project_id: string;
  project_name: string;
  root_path: string;
  scanned_at: string;
  scan_duration_ms: number;
  total_files: number;
  source_files: number;
  total_dirs: number;
  total_bytes: number;
  total_disk_bytes: number;
  source_bytes: number;
  artifact_bytes: number;
  total_lines: number;
  code_lines: number;
  languages: LanguageStat[];
  modules: ModuleCluster[];
  files: FileMetric[];
  truncated_files: boolean;
  nodes_3d: TopologyNode3D[];
  edges_3d: TopologyEdge3D[];
  api_endpoints: ApiEndpoint[];
}

export interface ApiProbeRequest {
  method: string;
  url: string;
  headers: Record<string, string>;
  body?: string | null;
}

export interface ApiProbeResponse {
  status: number;
  status_text: string;
  duration_ms: number;
  headers: Record<string, string>;
  body: string;
  content_type: string;
}
