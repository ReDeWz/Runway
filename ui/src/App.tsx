import { createEffect, createMemo, createSignal, onCleanup, onMount, Show } from "solid-js";
import { api } from "./api";
import { CommandBar, type WorkspaceSection } from "./components/CommandBar";
import { DatabaseManagerModal } from "./components/DatabaseManagerModal";
import { ExtensionsView } from "./components/ExtensionsView";
import { IconFolder } from "./components/Icons";
import { InspectorPanel } from "./components/InspectorPanel";
import { LinkProjectModal } from "./components/LinkProjectModal";
import { LogConsole } from "./components/LogConsole";
import { PortsModal } from "./components/PortsModal";
import { ProjectCatalog, type StatusFilter } from "./components/ProjectCatalog";
import { ProjectInspectorView, type InspectorSubTab } from "./components/ProjectInspectorView";
import { PresetsModal, SettingsModal } from "./components/SettingsAndPresetsModals";
import type {
  AppSettings,
  DatabaseRuntimeState,
  ExtensionManifest,
  LaunchPreset,
  LogEntry,
  Project,
  ProjectCategory,
  ServiceRuntimeState,
  SystemTelemetry,
} from "./types";

const MAX_CLIENT_LOGS = 2000;
const VALID_VIEWS = new Set<WorkspaceSection>(["projects", "extensions", "inspector", "platform_api"]);
const VALID_TABS = new Set<InspectorSubTab>(["files", "editor", "model3d", "project_api", "platform_api"]);

const DEFAULT_SETTINGS: AppSettings = {
  data_dir: "data",
  portable_db_dir: "runtimes/db",
  proxy_enabled: true,
  proxy_port: 7777,
  minimize_to_tray: true,
  hibernate_webview_in_tray: true,
  theme: "dark",
  layout_mode: "lines",
  default_ide: "code",
  telemetry_interval_ms: 2000,
  default_eco_profile: {
    node_max_old_space_mb: 1024,
    java_xms_mb: 128,
    java_xmx_mb: 512,
    disable_telemetry: true,
    prefer_bun: false,
    prefer_static_preview: false,
    log_buffer_lines: 2000,
  },
};

export default function App() {
  const [projects, setProjects] = createSignal<Project[]>([]);
  const [presets, setPresets] = createSignal<LaunchPreset[]>([]);
  const [extensions, setExtensions] = createSignal<ExtensionManifest[]>([]);
  const [activeWorkspace, setActiveWorkspace] = createSignal<WorkspaceSection>("projects");
  const [inspectorTabOverride, setInspectorTabOverride] = createSignal<InspectorSubTab>("files");
  const [settings, setSettings] = createSignal<AppSettings>(DEFAULT_SETTINGS);

  const [selectedProjectId, setSelectedProjectId] = createSignal<string | null>(null);
  const [serviceStates, setServiceStates] = createSignal<Map<string, ServiceRuntimeState>>(new Map());
  const [dbStates, setDbStates] = createSignal<Map<string, DatabaseRuntimeState>>(new Map());
  const [telemetry, setTelemetry] = createSignal<SystemTelemetry | null>(null);

  const [search, setSearch] = createSignal("");
  const [statusFilter, setStatusFilter] = createSignal<StatusFilter>("all");
  const [categoryFilter, setCategoryFilter] = createSignal<ProjectCategory | "all">("all");
  const [viewMode, setViewMode] = createSignal<"grid" | "list">("grid");
  const [consoleOpen, setConsoleOpen] = createSignal(true);
  const [consoleServiceId, setConsoleServiceId] = createSignal("all");
  const [logs, setLogs] = createSignal<LogEntry[]>([]);
  const [busyProjects, setBusyProjects] = createSignal<Set<string>>(new Set());

  const [linkModalTab, setLinkModalTab] = createSignal<"single" | "scan" | null>(null);
  const [droppedPath, setDroppedPath] = createSignal<string | null>(null);
  const [isDraggingFolder, setIsDraggingFolder] = createSignal(false);
  const [dbModalOpen, setDbModalOpen] = createSignal(false);
  const [portsModalOpen, setPortsModalOpen] = createSignal(false);
  const [settingsModalOpen, setSettingsModalOpen] = createSignal(false);
  const [presetsModalOpen, setPresetsModalOpen] = createSignal(false);
  const [toast, setToast] = createSignal<{ msg: string; kind: "ok" | "error" } | null>(null);

  let searchEl: HTMLInputElement | undefined;
  let toastTimer: number | undefined;

  const notify = (msg: string, kind: "ok" | "error" = "ok") => {
    setToast({ msg, kind });
    if (toastTimer) window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => setToast(null), 4000);
  };

  const inspectorEnabled = createMemo(() => extensions().find((e) => e.id === "project-inspector")?.enabled ?? true);
  const platformApiEnabled = createMemo(() => extensions().find((e) => e.id === "platform-rest-api")?.enabled ?? true);
  const enabledExtensionsCount = createMemo(() => extensions().filter((e) => e.enabled).length);
  const customExtensions = createMemo(() => extensions().filter((e) => e.kind === "custom"));

  createEffect(() => {
    const t = settings().theme === "white" ? "white" : "dark";
    document.documentElement.dataset.studioTheme = t;
  });

  createEffect(() => {
    if (activeWorkspace() === "inspector" && !inspectorEnabled()) setActiveWorkspace("projects");
    if (activeWorkspace() === "platform_api" && !platformApiEnabled()) setActiveWorkspace("projects");
  });

  const refreshCatalog = async () => {
    const [projs, pres, sets, exts] = await Promise.all([
      api.listProjects(),
      api.listPresets(),
      api.getSettings(),
      api.listExtensions(),
    ]);
    setProjects(projs);
    setPresets(pres);
    setSettings(sets);
    setExtensions(exts);
    if (!selectedProjectId() && projs.length > 0) setSelectedProjectId(projs[0].id);
  };

  const refreshRuntime = async () => {
    try {
      const snap = await api.getRuntimeSnapshot(!document.hidden);
      setServiceStates(new Map(snap.services.map((s) => [s.service_id, s])));
      setDbStates(new Map(snap.databases.map((d) => [d.binding_id, d])));
      setTelemetry(snap.telemetry);
    } catch {
      // Ignore transient poll errors while backend initializes
    }
  };

  createEffect(() => {
    const pid = selectedProjectId();
    setConsoleServiceId("all");
    if (!pid) {
      setLogs([]);
      return;
    }
    void api.getProjectLogs(pid, 600).then(setLogs);
  });

  onMount(() => {
    void refreshCatalog().then(async () => {
      await refreshRuntime();
      try {
        const route = await api.getStartupRoute();
        if (route.project) {
          const m = projects().find((p) => p.name.toLowerCase() === route.project!.toLowerCase());
          if (m) setSelectedProjectId(m.id);
        }
        if (route.tab && VALID_TABS.has(route.tab as InspectorSubTab)) {
          setInspectorTabOverride(route.tab as InspectorSubTab);
        }
        if (route.view && VALID_VIEWS.has(route.view as WorkspaceSection)) {
          setActiveWorkspace(route.view as WorkspaceSection);
        }
        if (route.theme === "dark" || route.theme === "white") {
          setSettings((prev) => ({ ...prev, theme: route.theme as "dark" | "white" }));
        }
      } catch {}
    });

    let unlistenLogs: (() => void) | undefined;
    let unlistenDrop: (() => void) | undefined;

    void api
      .onLogs((batch) => {
        if (!consoleOpen()) return;
        const selPid = selectedProjectId();
        const relevant = selPid ? batch.filter((b) => b.project_id === selPid || b.project_id === "system") : batch;
        if (relevant.length === 0) return;
        setLogs((prev) => {
          const merged = prev.concat(relevant);
          return merged.length > MAX_CLIENT_LOGS ? merged.slice(merged.length - MAX_CLIENT_LOGS) : merged;
        });
      })
      .then((fn) => { unlistenLogs = fn; });

    void api
      .onDragDrop(setIsDraggingFolder, (paths) => {
        if (paths[0]) {
          setDroppedPath(paths[0]);
          setLinkModalTab("single");
        }
      })
      .then((fn) => { unlistenDrop = fn; });

    // Adaptive telemetry cadence: fast (2s) when on Projects or any service/DB active, relaxed (5s) when idle in Editor/3D/API/Extensions
    let pollTimer: number | undefined;
    let disposed = false;
    const nextPollMs = () => {
      const t = telemetry();
      const active = (t?.running_services ?? 0) > 0 || (t?.running_databases ?? 0) > 0;
      const base = Math.max(1000, settings().telemetry_interval_ms || 2000);
      return activeWorkspace() === "projects" || active ? base : Math.max(base, 5000);
    };
    const schedulePoll = () => {
      if (disposed) return;
      pollTimer = window.setTimeout(async () => {
        if (!document.hidden) await refreshRuntime();
        schedulePoll();
      }, nextPollMs());
    };
    schedulePoll();

    const onVisibility = () => {
      void api.setTelemetryActive(!document.hidden);
      if (!document.hidden) void refreshRuntime();
    };
    document.addEventListener("visibilitychange", onVisibility);

    const onKeyDown = (e: KeyboardEvent) => {
      const k = e.key.toLowerCase();
      if ((e.ctrlKey || e.metaKey) && k === "k") {
        e.preventDefault();
        setActiveWorkspace("projects");
        searchEl?.focus();
        searchEl?.select();
      } else if ((e.ctrlKey || e.metaKey) && k === "o") {
        e.preventDefault();
        setLinkModalTab(e.shiftKey ? "scan" : "single");
      } else if (e.ctrlKey && e.key === "`") {
        e.preventDefault();
        setConsoleOpen((v) => !v);
      } else if (e.ctrlKey && e.key === ",") {
        e.preventDefault();
        setSettingsModalOpen(true);
      } else if (e.altKey && k === "d") {
        e.preventDefault();
        setDbModalOpen(true);
      } else if (e.altKey && k === "t") {
        e.preventDefault();
        setPortsModalOpen(true);
      } else if (e.altKey && k === "e") {
        e.preventDefault();
        setActiveWorkspace("extensions");
      }
    };
    window.addEventListener("keydown", onKeyDown);

    onCleanup(() => {
      disposed = true;
      if (pollTimer) window.clearTimeout(pollTimer);
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("keydown", onKeyDown);
      unlistenLogs?.();
      unlistenDrop?.();
    });
  });

  const filteredProjects = createMemo(() => {
    const q = search().trim().toLowerCase();
    const sf = statusFilter();
    const cf = categoryFilter();
    const sMap = serviceStates();
    return projects().filter((p) => {
      if (cf !== "all" && p.category !== cf) return false;
      if (sf === "favorites" && !p.favorite) return false;
      if (sf === "running") {
        const up = p.services.some((s) => {
          const st = sMap.get(s.id);
          return st && (st.status === "running" || st.status === "starting");
        });
        if (!up) return false;
      }
      return !q || `${p.name} ${p.root_path} ${p.category} ${p.tags.join(" ")}`.toLowerCase().includes(q);
    });
  });

  const selectedProject = createMemo(() => projects().find((p) => p.id === selectedProjectId()) ?? null);

  const setProjectBusy = (id: string, active: boolean) =>
    setBusyProjects((prev) => {
      const next = new Set(prev);
      active ? next.add(id) : next.delete(id);
      return next;
    });

  // Unified async action wrapper eliminating duplicated try/catch/notify/refresh boilerplate
  const runAction = async <T,>(
    fn: () => Promise<T>,
    okMsg: string | ((val: T) => string) | null,
    errPrefix: string,
    refresh = false
  ): Promise<T | undefined> => {
    try {
      const res = await fn();
      if (okMsg) notify(typeof okMsg === "function" ? okMsg(res) : okMsg, "ok");
      return res;
    } catch (e) {
      notify(`${errPrefix}: ${String(e)}`, "error");
      return undefined;
    } finally {
      if (refresh) await refreshRuntime();
    }
  };

  const runProjectAction = async (id: string, fn: () => Promise<unknown>, okMsg: string, errPrefix: string) => {
    setProjectBusy(id, true);
    try {
      await runAction(fn, okMsg, errPrefix, true);
    } finally {
      setProjectBusy(id, false);
    }
  };

  const handleStartProject = (id: string) => {
    setSelectedProjectId(id);
    setConsoleOpen(true);
    return runProjectAction(id, () => api.startProject(id), "Project stack launched cleanly", "Launch failed");
  };

  const handleStopProject = (id: string) =>
    runProjectAction(id, () => api.stopProject(id), "Project stopped (process tree terminated cleanly)", "Stop error");

  const handleRestartProject = (id: string) =>
    runProjectAction(id, () => api.restartProject(id), "Project restarted", "Restart failed");

  const handleStartService = (projectId: string, serviceId: string) => {
    setConsoleOpen(true);
    return runAction(() => api.startService(projectId, serviceId), "Service started", "Service start error", true);
  };

  const handleStopService = (serviceId: string) =>
    runAction(() => api.stopService(serviceId), "Service stopped", "Service stop error", true);

  const handleStopAll = () =>
    runAction(() => api.stopAll(), "All services and managed databases stopped", "Stop All error", true);

  const handleSaveProject = async (updated: Project) => {
    const saved = await runAction(() => api.linkProject(updated), null, "Save failed");
    if (saved) setProjects((prev) => prev.map((p) => (p.id === saved.id ? saved : p)));
  };

  const handleRescanProject = async (id: string) => {
    const fresh = await runAction(() => api.rescanProject(id), (p) => `Re-scanned ${p.name}`, "Rescan failed");
    if (fresh) setProjects((prev) => prev.map((p) => (p.id === fresh.id ? fresh : p)));
  };

  const handleUnlinkProject = (id: string) =>
    runAction(
      async () => {
        await api.unlinkProject(id);
        setProjects((prev) => prev.filter((p) => p.id !== id));
        if (selectedProjectId() === id) {
          setSelectedProjectId(projects().find((p) => p.id !== id)?.id ?? null);
        }
      },
      "Project unlinked from Ranway (files on disk untouched)",
      "Unlink failed",
      true
    );

  const handleToggleExtension = async (id: string, enabled: boolean) => {
    const updated = await runAction(
      () => api.setExtensionEnabled(id, enabled),
      (u) => `${u.name} ${u.enabled ? "enabled" : "disabled"}`,
      "Extension update failed"
    );
    if (updated) setExtensions((prev) => prev.map((e) => (e.id === updated.id ? updated : e)));
  };

  const handleCreateCustomExtension = async (name: string, description: string, command: string) => {
    const created = await runAction(
      () => api.createCustomExtension(name, description, command),
      (c) => `Created extension "${c.name}"`,
      "Could not create extension"
    );
    if (created) setExtensions(await api.listExtensions());
  };

  const handleRunExtensionAction = (projectId: string, extensionId: string, actionId: string) => {
    setConsoleOpen(true);
    setConsoleServiceId("all");
    return runAction(
      () => api.runExtensionAction(projectId, extensionId, actionId),
      "Extension command started (streaming to console)",
      "Extension action failed"
    );
  };

  const handleLaunchPreset = (id: string) =>
    runAction(() => api.launchPreset(id), (c) => `Launched ${c} project(s) from preset`, "Preset error", true);

  const updateSettings = (next: AppSettings) =>
    runAction(async () => { await api.saveSettings(next); setSettings(next); }, "Preferences saved", "Settings error");

  const openDeepInspect = (projectId: string) => {
    setSelectedProjectId(projectId);
    setActiveWorkspace("inspector");
  };

  return (
    <div class="shell" data-layout={settings().layout_mode}>
      <div class="studio-ambience" aria-hidden="true" />

      <CommandBar
        activeWorkspace={activeWorkspace()}
        inspectorEnabled={inspectorEnabled()}
        platformApiEnabled={platformApiEnabled()}
        enabledExtensionsCount={enabledExtensionsCount()}
        telemetry={telemetry()}
        theme={settings().theme}
        layoutMode={settings().layout_mode}
        consoleOpen={consoleOpen()}
        presets={presets()}
        onSelectWorkspace={setActiveWorkspace}
        onOpenLinkModal={(t) => { setDroppedPath(null); setLinkModalTab(t); }}
        onOpenDbModal={() => setDbModalOpen(true)}
        onOpenPortsModal={() => setPortsModalOpen(true)}
        onOpenSettingsModal={() => setSettingsModalOpen(true)}
        onOpenPresetsModal={() => setPresetsModalOpen(true)}
        onLaunchPreset={(id) => void handleLaunchPreset(id)}
        onStopAll={() => void handleStopAll()}
        onRefreshAll={() => void refreshCatalog().then(refreshRuntime)}
        onToggleTheme={(theme) => void updateSettings({ ...settings(), theme })}
        onToggleLayout={(layout_mode) => void updateSettings({ ...settings(), layout_mode })}
        onToggleConsole={() => setConsoleOpen((v) => !v)}
      />

      <div class="stage-column">
        <main class="studio-viewport">
          <Show when={activeWorkspace() === "projects"}>
          <ProjectCatalog
            projects={filteredProjects()}
            search={search()}
            onSearchChange={setSearch}
            searchInputRef={(el) => (searchEl = el)}
            selectedProjectId={selectedProjectId()}
            serviceStates={serviceStates()}
            dbStates={dbStates()}
            statusFilter={statusFilter()}
            categoryFilter={categoryFilter()}
            viewMode={viewMode()}
            layoutMode={settings().layout_mode}
            consoleOpen={consoleOpen()}
            inspectorEnabled={inspectorEnabled()}
            busyProjectIds={busyProjects()}
            onSelectProject={setSelectedProjectId}
            onInspectProject={openDeepInspect}
            onStatusFilter={setStatusFilter}
            onCategoryFilter={setCategoryFilter}
            onViewMode={setViewMode}
            onToggleLayout={() =>
              void updateSettings({
                ...settings(),
                layout_mode: settings().layout_mode === "lines" ? "cards" : "lines",
              })
            }
            onToggleConsole={() => setConsoleOpen((v) => !v)}
            onStartProject={(id) => void handleStartProject(id)}
            onStopProject={(id) => void handleStopProject(id)}
            onRestartProject={(id) => void handleRestartProject(id)}
            onToggleFavorite={(p) => void handleSaveProject({ ...p, favorite: !p.favorite })}
            onOpenUrl={(url) => void api.openUrl(url)}
            onOpenFolder={(path) => void api.openPathTarget(path, "explorer")}
            onOpenLinkModal={setLinkModalTab}
          />
        </Show>

        <Show when={activeWorkspace() === "extensions"}>
          <ExtensionsView
            extensions={extensions()}
            extensionsDir={`${settings().data_dir.replace(/[\\/]data[\\/]?$/i, "") || "."}\\extensions`}
            hasSelectedProject={selectedProject() !== null}
            onToggleExtension={handleToggleExtension}
            onCreateCustomExtension={handleCreateCustomExtension}
            onOpenProjectInspector={() => setActiveWorkspace("inspector")}
            onOpenPlatformApi={() => setActiveWorkspace("platform_api")}
            onOpenFolder={(path) => void api.openPathTarget(path, "explorer")}
          />
        </Show>

        <Show when={activeWorkspace() === "inspector" || activeWorkspace() === "platform_api"}>
          <ProjectInspectorView
            projects={projects()}
            selectedProject={selectedProject()}
            serviceStates={serviceStates()}
            defaultIde={settings().default_ide}
            initialSubTab={activeWorkspace() === "platform_api" ? "platform_api" : inspectorTabOverride()}
            platformApiEnabled={platformApiEnabled()}
            onSelectProject={setSelectedProjectId}
            onNotify={notify}
          />
        </Show>
        </main>

        <Show when={consoleOpen()}>
          <LogConsole
            project={selectedProject()}
            logs={logs()}
            activeServiceId={consoleServiceId()}
            onSelectService={setConsoleServiceId}
            onClear={(sid) => {
              if (sid === "all") {
                for (const s of selectedProject()?.services ?? []) void api.clearServiceLogs(s.id);
                setLogs([]);
              } else {
                void api.clearServiceLogs(sid);
                setLogs((prev) => prev.filter((l) => l.service_id !== sid));
              }
            }}
            onClose={() => setConsoleOpen(false)}
          />
        </Show>
      </div>

      <InspectorPanel
        project={selectedProject()}
        serviceStates={serviceStates()}
        dbStates={dbStates()}
        defaultIde={settings().default_ide}
        inspectorEnabled={inspectorEnabled()}
        customExtensions={customExtensions()}
        onDeepInspect={openDeepInspect}
        onRunExtensionAction={(p, e, a) => void handleRunExtensionAction(p, e, a)}
        onSaveProject={handleSaveProject}
        onStartService={(p, s) => void handleStartService(p, s)}
        onStopService={(s) => void handleStopService(s)}
        onRescanProject={(id) => void handleRescanProject(id)}
        onUnlinkProject={(id) => void handleUnlinkProject(id)}
        onOpenDbManager={() => setDbModalOpen(true)}
        onOpenUrl={(url) => void api.openUrl(url)}
        onOpenPathTarget={(path, target) => void api.openPathTarget(path, target)}
        onNotify={notify}
      />

      <Show when={linkModalTab() !== null}>
        <LinkProjectModal
          initialTab={linkModalTab()!}
          initialPath={droppedPath()}
          onClose={() => { setDroppedPath(null); setLinkModalTab(null); }}
          onLinked={async (linked) => {
            await refreshCatalog();
            if (linked[0]) setSelectedProjectId(linked[0].id);
            notify(`Linked ${linked.length} project(s) cleanly`, "ok");
          }}
          onNotify={notify}
        />
      </Show>

      <Show when={dbModalOpen()}>
        <DatabaseManagerModal onClose={() => setDbModalOpen(false)} onNotify={notify} />
      </Show>

      <Show when={portsModalOpen()}>
        <PortsModal onClose={() => setPortsModalOpen(false)} onNotify={notify} />
      </Show>

      <Show when={isDraggingFolder()}>
        <div class="drop-overlay">
          <div class="drop-overlay-card">
            <IconFolder class="ui-icon" />
            <div class="studio-kicker">DROP PROJECT FOLDER</div>
            <p class="section-help" style="margin:0">
              Release to auto-detect frontend, backend, scripts, and databases
            </p>
          </div>
        </div>
      </Show>

      <Show when={settingsModalOpen()}>
        <SettingsModal
          settings={settings()}
          onSave={async (next) => { await updateSettings(next); }}
          onClose={() => setSettingsModalOpen(false)}
        />
      </Show>

      <Show when={presetsModalOpen()}>
        <PresetsModal
          projects={projects()}
          presets={presets()}
          onSavePreset={async (p) => {
            await api.savePreset(p);
            setPresets(await api.listPresets());
            notify(`Saved preset "${p.name}"`, "ok");
          }}
          onDeletePreset={async (id) => {
            await api.deletePreset(id);
            setPresets(await api.listPresets());
            notify("Preset deleted", "ok");
          }}
          onLaunchPreset={async (id) => { await handleLaunchPreset(id); }}
          onClose={() => setPresetsModalOpen(false)}
        />
      </Show>

      <Show when={toast()}>
        {(t) => <div class={`toast ${t().kind}`}>{t().msg}</div>}
      </Show>
    </div>
  );
}
