import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import type {
  ApiEndpoint,
  ApiProbeRequest,
  ApiProbeResponse,
  AppSettings,
  CodeSearchMatch,
  DatabaseEngine,
  DbInstallProgress,
  EnvEntry,
  ExtensionManifest,
  LaunchPreset,
  ListeningPortInfo,
  LogEntry,
  PortableEngineStatus,
  Project,
  ProjectFileContent,
  ProjectInspection,
  RuntimeSnapshot,
  ScanCandidate,
  ServiceRuntimeState,
} from "./types";

export const api = {
  listProjects: () => invoke<Project[]>("list_projects"),
  inspectFolder: (path: string) => invoke<Project>("inspect_folder", { path }),
  scanRoot: (rootPath: string, maxDepth = 2) =>
    invoke<ScanCandidate[]>("scan_root", { rootPath, maxDepth }),
  linkProject: (project: Project) => invoke<Project>("link_project", { project }),
  unlinkProject: (projectId: string) =>
    invoke<void>("unlink_project", { projectId }),
  rescanProject: (projectId: string) =>
    invoke<Project>("rescan_project", { projectId }),

  startProject: (projectId: string) =>
    invoke<ServiceRuntimeState[]>("start_project", { projectId }),
  stopProject: (projectId: string) =>
    invoke<void>("stop_project", { projectId }),
  restartProject: (projectId: string) =>
    invoke<ServiceRuntimeState[]>("restart_project", { projectId }),
  startService: (projectId: string, serviceId: string) =>
    invoke<ServiceRuntimeState>("start_service", { projectId, serviceId }),
  stopService: (serviceId: string) =>
    invoke<void>("stop_service", { serviceId }),
  stopAll: () => invoke<void>("stop_all"),

  getRuntimeSnapshot: (includeMetrics = true) =>
    invoke<RuntimeSnapshot>("get_runtime_snapshot", { includeMetrics }),

  getServiceLogs: (serviceId: string, afterId?: number, limit = 600) =>
    invoke<LogEntry[]>("get_service_logs", { serviceId, afterId, limit }),
  getProjectLogs: (projectId: string, limit = 800) =>
    invoke<LogEntry[]>("get_project_logs", { projectId, limit }),
  clearServiceLogs: (serviceId: string) =>
    invoke<void>("clear_service_logs", { serviceId }),

  readProjectEnv: (projectId: string, relFile: string) =>
    invoke<EnvEntry[]>("read_project_env", { projectId, relFile }),
  writeProjectEnv: (projectId: string, relFile: string, entries: EnvEntry[]) =>
    invoke<void>("write_project_env", { projectId, relFile, entries }),

  listPortableDatabases: () =>
    invoke<PortableEngineStatus[]>("list_portable_databases"),
  installPortableDatabase: (engine: DatabaseEngine) =>
    invoke<PortableEngineStatus>("install_portable_database", { engine }),
  startPortableDatabase: (engine: DatabaseEngine, port?: number) =>
    invoke<void>("start_portable_database", { engine, port }),
  stopPortableDatabase: (engine: DatabaseEngine) =>
    invoke<void>("stop_portable_database", { engine }),
  uninstallPortableDatabase: (engine: DatabaseEngine, purgeData = false) =>
    invoke<void>("uninstall_portable_database", { engine, purgeData }),
  checkDockerAvailable: () => invoke<boolean>("check_docker_available"),
  listActivePorts: () => invoke<ListeningPortInfo[]>("list_active_ports"),
  killExternalPid: (pid: number) => invoke<void>("kill_external_pid", { pid }),

  listPresets: () => invoke<LaunchPreset[]>("list_presets"),
  savePreset: (preset: LaunchPreset) =>
    invoke<LaunchPreset>("save_preset", { preset }),
  deletePreset: (id: string) => invoke<void>("delete_preset", { id }),
  launchPreset: (id: string) => invoke<number>("launch_preset", { id }),

  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) =>
    invoke<void>("save_settings", { settings }),

  openUrl: (url: string) => invoke<void>("open_url", { url }),
  openPathTarget: (path: string, target: string) =>
    invoke<void>("open_path_target", { path, target }),
  setTelemetryActive: (active: boolean) =>
    invoke<void>("set_telemetry_active", { active }),

  // Extensions & Deep Project Inspector
  listExtensions: () => invoke<ExtensionManifest[]>("list_extensions"),
  setExtensionEnabled: (id: string, enabled: boolean) =>
    invoke<ExtensionManifest>("set_extension_enabled", { id, enabled }),
  createCustomExtension: (name: string, description: string, command: string) =>
    invoke<ExtensionManifest>("create_custom_extension", { name, description, command }),
  runExtensionAction: (projectId: string, extensionId: string, actionId: string) =>
    invoke<number>("run_extension_action", { projectId, extensionId, actionId }),
  inspectProjectDeep: (projectId: string, includeArtifacts = false) =>
    invoke<ProjectInspection>("inspect_project_deep", { projectId, includeArtifacts }),
  listPlatformApiEndpoints: () =>
    invoke<ApiEndpoint[]>("list_platform_api_endpoints"),
  probeApi: (request: ApiProbeRequest) =>
    invoke<ApiProbeResponse>("probe_api", { request }),
  getProxyBaseUrl: () => invoke<string>("get_proxy_base_url"),
  readProjectFile: (projectId: string, relPath: string) =>
    invoke<ProjectFileContent>("read_project_file", { projectId, relPath }),
  writeProjectFile: (projectId: string, relPath: string, content: string) =>
    invoke<ProjectFileContent>("write_project_file", { projectId, relPath, content }),
  searchProjectContent: (projectId: string, query: string, maxResults = 150) =>
    invoke<CodeSearchMatch[]>("search_project_content", { projectId, query, maxResults }),
  getStartupRoute: () =>
    invoke<{ view?: string | null; tab?: string | null; project?: string | null; theme?: string | null }>(
      "get_startup_route"
    ),

  pickFolder: async (title = "Select Project Folder"): Promise<string | null> => {
    const picked = await openDialog({ directory: true, multiple: false, title });
    return typeof picked === "string" ? picked : null;
  },

  onLogs: (cb: (entries: LogEntry[]) => void): Promise<UnlistenFn> =>
    listen<LogEntry[]>("devdock://logs", (event) => cb(event.payload)),

  onDbProgress: (cb: (p: DbInstallProgress) => void): Promise<UnlistenFn> =>
    listen<DbInstallProgress>("devdock://db-progress", (event) => cb(event.payload)),

  onDragDrop: async (
    onHover: (hovering: boolean) => void,
    onDropPaths: (paths: string[]) => void
  ): Promise<UnlistenFn> => {
    try {
      return await getCurrentWebview().onDragDropEvent((event) => {
        if (event.payload.type === "over" || event.payload.type === "enter") {
          onHover(true);
        } else if (event.payload.type === "drop") {
          onHover(false);
          if (event.payload.paths.length > 0) {
            onDropPaths(event.payload.paths);
          }
        } else {
          onHover(false);
        }
      });
    } catch {
      return () => {};
    }
  },
};
