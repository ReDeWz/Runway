import { getCurrentWindow } from "@tauri-apps/api/window";
import { createMemo, createSignal, For, type JSX, onCleanup, onMount, Show } from "solid-js";
import type { LaunchPreset, SystemTelemetry } from "../types";
import {
  BrandLogo,
  IconActivity,
  IconApi,
  IconCheck,
  IconCube,
  IconDatabase,
  IconDividers,
  IconFolder,
  IconGrid,
  IconPlus,
  IconPuzzle,
  IconRefresh,
  IconSliders,
  IconStop,
  IconSunMoon,
  IconTerminal,
  IconWinClose,
  IconWinMax,
  IconWinMin,
  IconWinRestore,
} from "./Icons";
import { ChipTabs, type ChipTabItem, ResourceBar } from "./ui";

export type WorkspaceSection = "projects" | "extensions" | "inspector" | "platform_api";

interface CommandBarProps {
  activeWorkspace: WorkspaceSection;
  inspectorEnabled: boolean;
  platformApiEnabled: boolean;
  enabledExtensionsCount: number;
  telemetry: SystemTelemetry | null;
  theme: "dark" | "white";
  layoutMode: "lines" | "cards";
  consoleOpen: boolean;
  presets: LaunchPreset[];
  onSelectWorkspace: (ws: WorkspaceSection) => void;
  onOpenLinkModal: (tab: "single" | "scan") => void;
  onOpenDbModal: () => void;
  onOpenPortsModal: () => void;
  onOpenSettingsModal: () => void;
  onOpenPresetsModal: () => void;
  onLaunchPreset: (id: string) => void;
  onStopAll: () => void;
  onRefreshAll: () => void;
  onToggleTheme: (next: "dark" | "white") => void;
  onToggleLayout: (next: "lines" | "cards") => void;
  onToggleConsole: () => void;
}

type MenuId = "file" | "services" | "databases" | "view" | "presets" | null;

const valTone = (pct: number) => (pct >= 88 ? "high" : pct >= 75 ? "warn" : "");

function HwMetric(props: { label: string; percent: number; text: string; narrow?: boolean }) {
  return (
    <div class="hw-metric">
      <span class="hw-label">{props.label}</span>
      <ResourceBar size={props.narrow ? "narrow" : "default"} percent={props.percent} />
      <span class={`hw-val ${valTone(props.percent)}`}>{props.text}</span>
    </div>
  );
}

function MenuItem(props: {
  icon: JSX.Element;
  label: string;
  shortcut?: string;
  checked?: boolean;
  disabled?: boolean;
  onClick: () => void;
}) {
  return (
    <button type="button" disabled={props.disabled} onClick={props.onClick}>
      {props.icon}
      <span class="command-label">{props.label}</span>
      <Show when={props.checked}>
        <IconCheck class="ui-icon sm" />
      </Show>
      <Show when={!props.checked && props.shortcut}>
        <small>{props.shortcut}</small>
      </Show>
    </button>
  );
}

export function CommandBar(props: CommandBarProps) {
  const [openMenu, setOpenMenu] = createSignal<MenuId>(null);
  const [maximized, setMaximized] = createSignal(false);
  let barRef: HTMLElement | undefined;

  const close = () => setOpenMenu(null);
  const toggle = (id: Exclude<MenuId, null>) => setOpenMenu((prev) => (prev === id ? null : id));
  const act = (fn: () => void) => () => { close(); fn(); };
  const winAct = (fn: (w: ReturnType<typeof getCurrentWindow>) => Promise<void>) => () => {
    try { void fn(getCurrentWindow()); } catch {}
  };

  onMount(() => {
    const onDocDown = (e: PointerEvent) => {
      if (barRef && !barRef.contains(e.target as Node)) close();
    };
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") close(); };
    document.addEventListener("pointerdown", onDocDown);
    document.addEventListener("keydown", onKey);

    let unlistenResize: (() => void) | undefined;
    try {
      const win = getCurrentWindow();
      void win.isMaximized().then(setMaximized);
      void win.onResized(() => void win.isMaximized().then(setMaximized)).then((fn) => { unlistenResize = fn; });
    } catch {}

    onCleanup(() => {
      document.removeEventListener("pointerdown", onDocDown);
      document.removeEventListener("keydown", onKey);
      unlistenResize?.();
    });
  });

  const workspaceTabs = createMemo<ChipTabItem<WorkspaceSection>[]>(() => {
    const items: ChipTabItem<WorkspaceSection>[] = [
      { id: "projects", label: "Projects", icon: <IconGrid class="ui-icon sm" /> },
      {
        id: "extensions",
        label: "Extensions",
        count: props.enabledExtensionsCount,
        icon: <IconPuzzle class="ui-icon sm" />,
        title: "Manage Ranway extensions (Alt+E)",
      },
    ];
    if (props.inspectorEnabled) {
      items.push({
        id: "inspector",
        label: "Inspect",
        icon: <IconCube class="ui-icon sm" />,
        title: "Deep Project Inspector (Files, Bytes, LOC, 3D Model & REST API)",
      });
    }
    if (props.platformApiEnabled) {
      items.push({
        id: "platform_api",
        label: "API",
        icon: <IconApi class="ui-icon sm" />,
        title: "Ranway Platform REST API (Swagger / OpenAPI)",
      });
    }
    return items;
  });

  const runningCount = () => props.telemetry?.running_projects ?? 0;
  const nothingRunning = () => runningCount() === 0 && (props.telemetry?.running_databases ?? 0) === 0;
  const selfRam = () => Math.round(props.telemetry?.devdock_ram_mb ?? 0);
  const cpuPct = () => Math.min(100, Math.max(0, props.telemetry?.global_cpu_percent ?? 0));
  const ramUsedGb = () => (props.telemetry?.used_ram_mb ?? 0) / 1024;
  const ramTotalGb = () => (props.telemetry?.total_ram_mb ?? 0) / 1024;
  const ramPct = () => (ramTotalGb() > 0 ? Math.min(100, (ramUsedGb() / ramTotalGb()) * 100) : 0);
  const gpuAvailable = () => props.telemetry?.gpu_available ?? false;
  const gpuPct = () => Math.min(100, Math.max(0, props.telemetry?.gpu_util_percent ?? 0));
  const vramUsedGb = () => (props.telemetry?.vram_used_mb ?? 0) / 1024;
  const vramTotalGb = () => (props.telemetry?.vram_total_mb ?? 0) / 1024;
  const vramPct = () => (vramTotalGb() > 0 ? Math.min(100, (vramUsedGb() / vramTotalGb()) * 100) : 0);

  const MenuGroup = (p: { id: Exclude<MenuId, null>; label: string; children: JSX.Element }) => (
    <div class="command-group">
      <button
        type="button"
        class="command-trigger"
        aria-expanded={openMenu() === p.id}
        onClick={() => toggle(p.id)}
      >
        {p.label}
      </button>
      <Show when={openMenu() === p.id}>
        <div class="command-menu" role="menu">{p.children}</div>
      </Show>
    </div>
  );

  return (
    <header class="studio-bar" ref={barRef} data-tauri-drag-region>
      <div class="brand" data-tauri-drag-region>
        <BrandLogo />
        <span class="brand-name" data-tauri-drag-region>Ranway</span>
      </div>

      <nav class="command-bar" aria-label="Main Menu">
        <MenuGroup id="file" label="File">
          <MenuItem icon={<IconPlus class="ui-icon sm" />} label="Link project folder..." shortcut="Ctrl+O" onClick={act(() => props.onOpenLinkModal("single"))} />
          <MenuItem icon={<IconFolder class="ui-icon sm" />} label="Scan PC directory..." shortcut="Ctrl+Shift+O" onClick={act(() => props.onOpenLinkModal("scan"))} />
          <hr />
          <MenuItem icon={<IconRefresh class="ui-icon sm" />} label="Refresh runtime state" shortcut="F5" onClick={act(props.onRefreshAll)} />
          <hr />
          <MenuItem icon={<IconSliders class="ui-icon sm" />} label="Preferences & Eco defaults..." shortcut="Ctrl+," onClick={act(props.onOpenSettingsModal)} />
        </MenuGroup>

        <MenuGroup id="services" label="Services">
          <MenuItem icon={<IconTerminal class="ui-icon sm" />} label={props.consoleOpen ? "Hide log console" : "Show log console"} shortcut="Ctrl+`" onClick={act(props.onToggleConsole)} />
          <MenuItem icon={<IconActivity class="ui-icon sm" />} label="Active TCP ports & blockers..." shortcut="Alt+T" onClick={act(props.onOpenPortsModal)} />
          <hr />
          <MenuItem icon={<IconStop class="ui-icon sm" />} label="Stop all running services" shortcut="Ctrl+Shift+X" disabled={nothingRunning()} onClick={act(props.onStopAll)} />
        </MenuGroup>

        <MenuGroup id="databases" label="Databases">
          <MenuItem icon={<IconDatabase class="ui-icon sm" />} label="Portable & Docker Engines..." shortcut="Alt+D" onClick={act(props.onOpenDbModal)} />
        </MenuGroup>

        <MenuGroup id="view" label="View">
          <MenuItem icon={<IconPuzzle class="ui-icon sm" />} label="Extensions Manager" shortcut="Alt+E" onClick={act(() => props.onSelectWorkspace("extensions"))} />
          <hr />
          <MenuItem icon={<IconSunMoon class="ui-icon sm" />} label="Theme: Dark" checked={props.theme !== "white"} onClick={act(() => props.onToggleTheme("dark"))} />
          <MenuItem icon={<IconSunMoon class="ui-icon sm" />} label="Theme: White" checked={props.theme === "white"} onClick={act(() => props.onToggleTheme("white"))} />
          <hr />
          <MenuItem
            icon={<IconDividers class="ui-icon sm" />}
            label={`Margins: ${props.layoutMode === "lines" ? "Compact" : "Airy"}`}
            shortcut="L"
            onClick={act(() => props.onToggleLayout(props.layoutMode === "lines" ? "cards" : "lines"))}
          />
        </MenuGroup>

        <MenuGroup id="presets" label="Presets">
          <MenuItem icon={<IconActivity class="ui-icon sm" />} label="Manage multi-project presets..." shortcut="Alt+P" onClick={act(props.onOpenPresetsModal)} />
          <Show when={props.presets.length > 0}>
            <hr />
            <For each={props.presets}>
              {(preset) => (
                <MenuItem
                  icon={<IconFolder class="ui-icon sm" />}
                  label={`Launch: ${preset.name}`}
                  shortcut={`${preset.project_ids.length} proj`}
                  onClick={act(() => props.onLaunchPreset(preset.id))}
                />
              )}
            </For>
          </Show>
        </MenuGroup>
      </nav>

      <span class="win-sep" aria-hidden="true" />

      <ChipTabs
        class="workspace-switcher"
        ariaLabel="Workspace sections"
        value={props.activeWorkspace}
        onChange={props.onSelectWorkspace}
        items={workspaceTabs()}
      />

      <div class="sp" data-tauri-drag-region />

      <div
        class="hw-bar"
        title={`CPU: ${cpuPct().toFixed(0)}% | RAM: ${ramUsedGb().toFixed(1)} / ${ramTotalGb().toFixed(1)} GB${
          gpuAvailable()
            ? ` | ${props.telemetry?.gpu_name ?? "GPU"}: ${gpuPct().toFixed(0)}% · VRAM ${vramUsedGb().toFixed(1)} / ${vramTotalGb().toFixed(1)} GB${
                props.telemetry?.gpu_temp_c ? ` · ${props.telemetry.gpu_temp_c}°C` : ""
              }`
            : ""
        } | Projects active: ${runningCount()} (${props.telemetry?.external_running_services ?? 0} external) | Ranway Core: ${selfRam()} MB`}
      >
        <HwMetric label="CPU" percent={cpuPct()} text={`${Math.round(cpuPct())}%`} narrow />
        <HwMetric label="RAM" percent={ramPct()} text={`${ramUsedGb().toFixed(1)}/${ramTotalGb().toFixed(1)}G`} />
        <Show when={gpuAvailable()}>
          <HwMetric label="GPU" percent={gpuPct()} text={`${Math.round(gpuPct())}%`} narrow />
          <HwMetric label="VRAM" percent={vramPct()} text={`${vramUsedGb().toFixed(1)}/${vramTotalGb().toFixed(1)}G`} />
        </Show>
      </div>

      <button
        type="button"
        class="tb sm danger"
        disabled={nothingRunning()}
        onClick={props.onStopAll}
        title="Stop all running services and auto-stop databases"
      >
        <IconStop class="ui-icon sm" />
        <span class="bar-btn-full">Stop All</span>
        <span class="bar-btn-compact">Stop</span>
      </button>

      <button
        type="button"
        class="tb sm pri"
        onClick={() => props.onOpenLinkModal("single")}
        title="Link a project folder (Ctrl+O)"
      >
        <IconPlus class="ui-icon sm" />
        <span class="bar-btn-full">Link Project</span>
        <span class="bar-btn-compact">Link</span>
      </button>

      <span class="win-sep" aria-hidden="true" />

      <div class="win-controls" aria-label="Window Controls">
        <button type="button" class="win-btn" title="Minimize" onClick={winAct((w) => w.minimize())}>
          <IconWinMin />
        </button>
        <button
          type="button"
          class="win-btn"
          title={maximized() ? "Restore" : "Maximize"}
          onClick={winAct((w) => w.toggleMaximize())}
        >
          <Show when={maximized()} fallback={<IconWinMax />}>
            <IconWinRestore />
          </Show>
        </button>
        <button
          type="button"
          class="win-btn close"
          title="Close (minimize to tray)"
          onClick={winAct((w) => w.close())}
        >
          <IconWinClose />
        </button>
      </div>
    </header>
  );
}
