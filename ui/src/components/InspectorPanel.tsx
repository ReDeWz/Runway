import { createEffect, createSignal, For, Show } from "solid-js";
import { api } from "../api";
import type {
  DatabaseBinding,
  DatabaseEngine,
  DatabaseProvider,
  DatabaseRuntimeState,
  EnvEntry,
  ExtensionManifest,
  LaunchMode,
  Project,
  ServiceKind,
  ServiceRuntime,
  ServiceRuntimeState,
} from "../types";
import {
  IconActivity,
  IconCode,
  IconCube,
  IconDatabase,
  IconFolder,
  IconGlobe,
  IconLayers,
  IconPlay,
  IconPlus,
  IconPuzzle,
  IconRefresh,
  IconSliders,
  IconStop,
  IconTerminal,
  IconTrash,
} from "./Icons";
import { Badge, CheckRow, FieldInput, FieldSelect, type SelectOption } from "./ui";

type InspectorTab = "services" | "database" | "env" | "runtime";

interface InspectorPanelProps {
  project: Project | null;
  serviceStates: Map<string, ServiceRuntimeState>;
  dbStates: Map<string, DatabaseRuntimeState>;
  defaultIde: string;
  inspectorEnabled: boolean;
  customExtensions: ExtensionManifest[];
  onDeepInspect: (projectId: string) => void;
  onRunExtensionAction: (projectId: string, extensionId: string, actionId: string) => void;
  onSaveProject: (updated: Project) => Promise<void>;
  onStartService: (projectId: string, serviceId: string) => void;
  onStopService: (serviceId: string) => void;
  onRescanProject: (projectId: string) => void;
  onUnlinkProject: (projectId: string) => void;
  onOpenDbManager: () => void;
  onOpenUrl: (url: string) => void;
  onOpenPathTarget: (path: string, target: string) => void;
  onNotify: (msg: string, kind?: "ok" | "error") => void;
}

const RUNTIME_OPTIONS: SelectOption<ServiceRuntime>[] = [
  { value: "rust_static", label: "Rust Static (Zero-Node)" },
  { value: "npm", label: "npm" },
  { value: "pnpm", label: "pnpm" },
  { value: "bun", label: "Bun (Fast)" },
  { value: "node", label: "Node.js" },
  { value: "cargo", label: "Rust Cargo" },
  { value: "maven", label: "Java Maven" },
  { value: "gradle", label: "Java Gradle" },
  { value: "python", label: "Python" },
  { value: "go", label: "Go" },
  { value: "shell", label: "Shell / .bat" },
];

const KIND_OPTIONS: SelectOption<ServiceKind>[] = [
  { value: "static_site", label: "Static Site" },
  { value: "frontend", label: "Frontend" },
  { value: "backend", label: "Backend" },
  { value: "worker", label: "Worker" },
  { value: "desktop", label: "Desktop" },
  { value: "script", label: "Script" },
];

const LAUNCH_OPTIONS: SelectOption<LaunchMode>[] = [
  { value: "dev", label: "Dev (HMR)" },
  { value: "preview", label: "Preview / Low-RAM" },
];

const DB_ENGINE_OPTIONS: SelectOption<DatabaseEngine>[] = [
  { value: "postgresql", label: "PostgreSQL" },
  { value: "mysql", label: "MySQL" },
  { value: "mariadb", label: "MariaDB" },
  { value: "mongodb", label: "MongoDB" },
  { value: "redis", label: "Redis / Valkey" },
  { value: "sqlite", label: "SQLite" },
  { value: "custom_compose", label: "Docker Compose" },
];

const DB_PROVIDER_OPTIONS: SelectOption<DatabaseProvider>[] = [
  { value: "portable", label: "Portable Native (No Docker)" },
  { value: "docker_shared", label: "Docker Shared Pool" },
  { value: "docker_compose", label: "Project docker-compose" },
  { value: "external", label: "External / Cloud" },
];

const DB_DEFAULTS: Record<DatabaseEngine, { port: number; user: string; pass: string }> = {
  postgresql: { port: 5432, user: "postgres", pass: "postgres" },
  mysql: { port: 3306, user: "root", pass: "root" },
  mariadb: { port: 3307, user: "root", pass: "root" },
  mongodb: { port: 27017, user: "", pass: "" },
  redis: { port: 6379, user: "", pass: "" },
  sqlite: { port: 0, user: "", pass: "" },
  custom_compose: { port: 0, user: "", pass: "" },
};

function buildConnectionUri(db: DatabaseBinding): string {
  if (db.connection_uri) return db.connection_uri;
  const auth = db.username ? `${db.username}${db.password ? `:${db.password}` : ""}@` : "";
  if (db.engine === "postgresql") return `postgresql://${auth}${db.host}:${db.port}/${db.database_name}`;
  if (db.engine === "mysql" || db.engine === "mariadb") return `mysql://${auth}${db.host}:${db.port}/${db.database_name}`;
  if (db.engine === "mongodb") return `mongodb://${auth}${db.host}:${db.port}/${db.database_name}`;
  if (db.engine === "redis") return `redis://${db.host}:${db.port}`;
  return `${db.host}:${db.port}`;
}

function HeapSlider(props: {
  label: string;
  min: number;
  max: number;
  step: number;
  value: number;
  onChange: (v: number) => void;
}) {
  return (
    <>
      <div class="slider-meta">
        <label style="font:600 10.5px var(--mono);color:var(--mu)">{props.label}</label>
        <span>{props.value} MB</span>
      </div>
      <input
        class="studio-range"
        type="range"
        min={props.min}
        max={props.max}
        step={props.step}
        value={props.value}
        onChange={(e) => props.onChange(parseInt(e.currentTarget.value, 10))}
      />
    </>
  );
}

function ExtensionActionsSection(props: {
  projectId: string;
  extensions: ExtensionManifest[];
  onRun: (projectId: string, extensionId: string, actionId: string) => void;
}) {
  const active = () => props.extensions.filter((e) => e.enabled && e.actions.length > 0);
  return (
    <Show when={active().length > 0}>
      <div class="inspector-section">
        <div class="section-head">
          <span class="section-title">EXTENSION ACTIONS</span>
        </div>
        <For each={active()}>
          {(ext) => (
            <div class="entity-item">
              <div class="entity-item-head">
                <IconPuzzle class="ui-icon sm" />
                <span class="entity-item-name">{ext.name}</span>
              </div>
              <div class="card-actions" style="flex-wrap:wrap">
                <For each={ext.actions}>
                  {(act) => (
                    <button
                      type="button"
                      class="tb sm"
                      title={act.command}
                      onClick={() => props.onRun(props.projectId, ext.id, act.id)}
                    >
                      <IconPlay class="ui-icon sm" />
                      {act.label}
                    </button>
                  )}
                </For>
              </div>
            </div>
          )}
        </For>
      </div>
    </Show>
  );
}

export function InspectorPanel(props: InspectorPanelProps) {
  const [tab, setTab] = createSignal<InspectorTab>("services");
  const [expandedServiceId, setExpandedServiceId] = createSignal<string | null>(null);
  const [envFile, setEnvFile] = createSignal(".env");
  const [envEntries, setEnvEntries] = createSignal<EnvEntry[]>([]);
  const [loadingEnv, setLoadingEnv] = createSignal(false);

  const loadEnv = async (projectId: string, relFile: string) => {
    setLoadingEnv(true);
    try {
      setEnvEntries(await api.readProjectEnv(projectId, relFile));
    } catch {
      setEnvEntries([]);
    } finally {
      setLoadingEnv(false);
    }
  };

  createEffect(() => {
    const p = props.project;
    if (!p) {
      setEnvEntries([]);
      setExpandedServiceId(null);
      return;
    }
    setExpandedServiceId(p.services.length <= 2 ? (p.services[0]?.id ?? null) : null);
    const firstEnv = p.services.find((s) => s.env_file)?.env_file ?? ".env";
    setEnvFile(firstEnv);
    void loadEnv(p.id, firstEnv);
  });

  const saveEnv = async () => {
    const p = props.project;
    if (!p) return;
    try {
      await api.writeProjectEnv(p.id, envFile(), envEntries());
      props.onNotify(`Saved ${envFile()} cleanly`, "ok");
    } catch (e) {
      props.onNotify(`Failed to save ${envFile()}: ${String(e)}`, "error");
    }
  };

  const mutateProject = (fn: (draft: Project) => void) => {
    const p = props.project;
    if (!p) return;
    const clone = structuredClone(p);
    fn(clone);
    void props.onSaveProject(clone);
  };

  const addCustomService = () =>
    mutateProject((p) => {
      p.services.push({
        id: crypto.randomUUID(),
        project_id: p.id,
        name: `Custom Service ${p.services.length + 1}`,
        kind: "script",
        working_dir: ".",
        runtime: "shell",
        dev_command: "npm run dev",
        preview_command: null,
        launch_mode: "dev",
        port: 3000,
        auto_port: true,
        port_env_var: "PORT",
        port_arg_template: null,
        depends_on: [],
        health_check: null,
        env_file: null,
        extra_env: {},
        enabled: true,
        open_url_path: "/",
        spa_fallback: false,
      });
    });

  const addDatabaseBinding = (engine: DatabaseEngine = "postgresql") => {
    const d = DB_DEFAULTS[engine];
    mutateProject((p) => {
      p.databases.push({
        id: crypto.randomUUID(),
        project_id: p.id,
        name: `${engine.toUpperCase()} (${p.databases.length + 1})`,
        engine,
        provider: "portable",
        host: "127.0.0.1",
        port: d.port,
        database_name: "app",
        username: d.user,
        password: d.pass,
        compose_file: null,
        compose_services: [],
        compose_profiles: [],
        container_name: null,
        connection_uri: null,
        auto_start: true,
        auto_stop_when_unused: true,
      });
    });
  };

  const updateEnv = (idx: number, field: "key" | "value", val: string) =>
    setEnvEntries((prev) => prev.map((entry, i) => (i === idx ? { ...entry, [field]: val } : entry)));

  const tabs: { id: InspectorTab; label: string; icon: () => any }[] = [
    { id: "services", label: "Services", icon: () => <IconLayers class="ui-icon sm" /> },
    { id: "database", label: "Database", icon: () => <IconDatabase class="ui-icon sm" /> },
    { id: "env", label: "Env & Eco", icon: () => <IconSliders class="ui-icon sm" /> },
    { id: "runtime", label: "Runtime", icon: () => <IconActivity class="ui-icon sm" /> },
  ];

  return (
    <aside class="panel" aria-label="Project Inspector">
      <div class="panel-top">
        <div class="panel-id">
          <IconSliders class="ui-icon sm" />
          <h2 class="studio-kicker">INSPECTOR</h2>
        </div>

        <Show when={props.project}>
          {(p) => (
            <div class="card-actions">
              <Show when={props.inspectorEnabled}>
                <button
                  type="button"
                  class="tb sm icon-only g"
                  title="Deep Inspect: Files, Bytes, LOC, 3D Model & REST API"
                  onClick={() => props.onDeepInspect(p().id)}
                >
                  <IconCube class="ui-icon sm" />
                </button>
              </Show>
              <button
                type="button"
                class="tb sm icon-only g"
                title="Open in IDE"
                onClick={() => props.onOpenPathTarget(p().root_path, props.defaultIde)}
              >
                <IconCode class="ui-icon sm" />
              </button>
              <button
                type="button"
                class="tb sm icon-only g"
                title="Open Terminal here"
                onClick={() => props.onOpenPathTarget(p().root_path, "terminal")}
              >
                <IconTerminal class="ui-icon sm" />
              </button>
              <button
                type="button"
                class="tb sm icon-only g"
                title="Open in Explorer"
                onClick={() => props.onOpenPathTarget(p().root_path, "explorer")}
              >
                <IconFolder class="ui-icon sm" />
              </button>
              <button
                type="button"
                class="tb sm icon-only g"
                title="Re-scan folder for changes"
                onClick={() => props.onRescanProject(p().id)}
              >
                <IconRefresh class="ui-icon sm" />
              </button>
            </div>
          )}
        </Show>
      </div>

      <div class="panel-tabs" role="tablist">
        <For each={tabs}>
          {(t) => (
            <button type="button" role="tab" class={tab() === t.id ? "on" : ""} onClick={() => setTab(t.id)}>
              {t.icon()}
              {t.label}
            </button>
          )}
        </For>
      </div>

      <div class="inspector-scroll">
        <Show
          when={props.project}
          fallback={
            <div class="inspector-section">
              <div class="section-title">NO PROJECT SELECTED</div>
              <p class="section-help" style="margin-top:8px">
                Select a linked project on the left to inspect its services, database bindings,
                environment variables, Eco RAM limits, and live process metrics.
              </p>
            </div>
          }
        >
          {(proj) => (
            <>
              <Show when={tab() === "services"}>
                <div class="inspector-section">
                  <div class="section-head">
                    <span class="section-title">SERVICES ({proj().services.length})</span>
                    <button type="button" class="tb sm" onClick={addCustomService}>
                      <IconPlus class="ui-icon sm" />
                      Add Service
                    </button>
                  </div>

                  <Show
                    when={proj().services.length > 0}
                    fallback={
                      <p class="section-help">
                        No runnable services configured yet. Add any custom command or static site.
                      </p>
                    }
                  >
                    <For each={proj().services}>
                      {(svc, idx) => {
                        const st = () => props.serviceStates.get(svc.id);
                        const isUp = () => st()?.status === "running" || st()?.status === "starting";
                        const isExpanded = () => proj().services.length === 1 || expandedServiceId() === svc.id;
                        return (
                          <div class={`entity-item ${isUp() ? "running" : ""}`}>
                            <div
                              class="entity-item-head"
                              style="cursor:pointer"
                              onClick={() => setExpandedServiceId((prev) => (prev === svc.id ? null : svc.id))}
                            >
                              <input
                                type="checkbox"
                                checked={svc.enabled}
                                title="Include in project Start All"
                                onClick={(e) => e.stopPropagation()}
                                onChange={(e) => mutateProject((p) => { p.services[idx()].enabled = e.currentTarget.checked; })}
                              />
                              <span class={`status-dot ${isUp() ? "running" : st()?.status === "error" ? "error" : ""}`} />
                              <span class="entity-item-name" title={svc.name}>{svc.name}</span>
                              <Show when={st()?.external}>
                                <Badge tone="ext" title="Running outside Ranway (click Stop to terminate)">EXT</Badge>
                              </Show>
                              <Show when={isUp() && st()}>
                                {(live) => (
                                  <span class="svc-live-stat">
                                    {Math.round(live().memory_mb)}MB · {live().cpu_percent.toFixed(0)}%
                                  </span>
                                )}
                              </Show>
                              <Show when={st()?.resolved_port ?? svc.port}>
                                {(port) => (
                                  <Show when={isUp() && st()?.url} fallback={<Badge>:{port()}</Badge>}>
                                    <button
                                      type="button"
                                      class="badge running"
                                      style="cursor:pointer"
                                      title={`Open ${st()!.url}`}
                                      onClick={(e) => {
                                        e.stopPropagation();
                                        props.onOpenUrl(st()!.url!);
                                      }}
                                    >
                                      :{port()}
                                    </button>
                                  </Show>
                                )}
                              </Show>
                              <Show
                                when={isUp()}
                                fallback={
                                  <button
                                    type="button"
                                    class="tb sm pri"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      props.onStartService(proj().id, svc.id);
                                    }}
                                  >
                                    <IconPlay class="ui-icon sm" />
                                  </button>
                                }
                              >
                                <button
                                  type="button"
                                  class="tb sm danger-solid"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    props.onStopService(svc.id);
                                  }}
                                >
                                  <IconStop class="ui-icon sm" />
                                </button>
                              </Show>
                              <button
                                type="button"
                                class="tb sm icon-only g danger"
                                title="Remove service"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  mutateProject((p) => { p.services.splice(idx(), 1); });
                                }}
                              >
                                <IconTrash class="ui-icon sm" />
                              </button>
                            </div>

                            <Show when={isExpanded()}>
                              <div class="field-grid">
                                <FieldInput
                                  label="Name"
                                  value={svc.name}
                                  onChange={(v) => mutateProject((p) => { p.services[idx()].name = v; })}
                                />
                                <FieldSelect
                                  label="Role / Runtime"
                                  value={svc.runtime}
                                  options={RUNTIME_OPTIONS}
                                  onChange={(v) => mutateProject((p) => { p.services[idx()].runtime = v; })}
                                />
                                <FieldInput
                                  full
                                  label={`Command (${svc.launch_mode.toUpperCase()})`}
                                  disabled={svc.runtime === "rust_static"}
                                  value={svc.launch_mode === "preview" && svc.preview_command ? svc.preview_command : svc.dev_command}
                                  onChange={(v) =>
                                    mutateProject((p) => {
                                      if (svc.launch_mode === "preview") p.services[idx()].preview_command = v;
                                      else p.services[idx()].dev_command = v;
                                    })
                                  }
                                />
                                <FieldInput
                                  label="Working Dir"
                                  value={svc.working_dir}
                                  onChange={(v) => mutateProject((p) => { p.services[idx()].working_dir = v; })}
                                />
                                <FieldInput
                                  label={`Port (Auto: ${svc.auto_port ? "ON" : "OFF"})`}
                                  type="number"
                                  value={svc.port ?? ""}
                                  placeholder="none"
                                  onChange={(v) => {
                                    const n = parseInt(v, 10);
                                    mutateProject((p) => { p.services[idx()].port = Number.isFinite(n) ? n : null; });
                                  }}
                                />
                                <FieldSelect
                                  label="Kind"
                                  value={svc.kind}
                                  options={KIND_OPTIONS}
                                  onChange={(v) => mutateProject((p) => { p.services[idx()].kind = v; })}
                                />
                                <FieldSelect
                                  label="Launch Mode"
                                  value={svc.launch_mode}
                                  options={LAUNCH_OPTIONS}
                                  onChange={(v) => mutateProject((p) => { p.services[idx()].launch_mode = v; })}
                                />
                              </div>
                            </Show>
                          </div>
                        );
                      }}
                    </For>
                  </Show>
                </div>

                <ExtensionActionsSection
                  projectId={proj().id}
                  extensions={props.customExtensions}
                  onRun={props.onRunExtensionAction}
                />
              </Show>

              <Show when={tab() === "database"}>
                <div class="inspector-section">
                  <div class="section-head">
                    <span class="section-title">DATABASES ({proj().databases.length})</span>
                    <div class="card-actions">
                      <button type="button" class="tb sm" onClick={() => addDatabaseBinding("postgresql")}>
                        <IconPlus class="ui-icon sm" />
                        Add DB
                      </button>
                      <button type="button" class="tb sm pri" onClick={props.onOpenDbManager}>
                        Engines
                      </button>
                    </div>
                  </div>
                  <p class="section-help">
                    Supports Portable Native Windows binaries (zero Docker/WSL2), shared Docker
                    containers, project docker-compose.yml, or external/cloud DBs.
                  </p>

                  <Show
                    when={proj().databases.length > 0}
                    fallback={
                      <p class="section-help">
                        No database attached to this project. Click <strong>Add DB</strong> to link
                        PostgreSQL, MySQL, MariaDB, MongoDB, or Redis.
                      </p>
                    }
                  >
                    <For each={proj().databases}>
                      {(db, idx) => {
                        const dst = () => props.dbStates.get(db.id);
                        return (
                          <div class={`entity-item ${dst()?.status === "running" ? "running" : ""}`}>
                            <div class="entity-item-head">
                              <span class={`status-dot ${dst()?.status === "running" ? "running" : ""}`} />
                              <span class="entity-item-name">{db.name}</span>
                              <button
                                type="button"
                                class="tb sm g"
                                title="Copy connection URI"
                                onClick={() => {
                                  void navigator.clipboard.writeText(buildConnectionUri(db));
                                  props.onNotify("Connection URI copied to clipboard", "ok");
                                }}
                              >
                                Copy URI
                              </button>
                              <button
                                type="button"
                                class="tb sm icon-only g danger"
                                onClick={() => mutateProject((p) => { p.databases.splice(idx(), 1); })}
                              >
                                <IconTrash class="ui-icon sm" />
                              </button>
                            </div>

                            <div class="field-grid">
                              <FieldSelect
                                label="Engine"
                                value={db.engine}
                                options={DB_ENGINE_OPTIONS}
                                onChange={(v) => mutateProject((p) => { p.databases[idx()].engine = v; })}
                              />
                              <FieldSelect
                                label="Provider"
                                value={db.provider}
                                options={DB_PROVIDER_OPTIONS}
                                onChange={(v) => mutateProject((p) => { p.databases[idx()].provider = v; })}
                              />
                              <FieldInput
                                label="Port"
                                type="number"
                                value={db.port}
                                onChange={(v) => mutateProject((p) => { p.databases[idx()].port = parseInt(v, 10) || 0; })}
                              />
                              <FieldInput
                                label="Database"
                                value={db.database_name}
                                onChange={(v) => mutateProject((p) => { p.databases[idx()].database_name = v; })}
                              />
                              <Show when={db.provider === "docker_compose"}>
                                <FieldInput
                                  full
                                  label="Compose File"
                                  value={db.compose_file ?? "docker-compose.yml"}
                                  onChange={(v) => mutateProject((p) => { p.databases[idx()].compose_file = v; })}
                                />
                              </Show>
                            </div>

                            <CheckRow
                              label="Auto-start with project"
                              checked={db.auto_start}
                              onChange={(v) => mutateProject((p) => { p.databases[idx()].auto_start = v; })}
                            />
                            <CheckRow
                              label="Auto-stop when no active project uses it"
                              checked={db.auto_stop_when_unused}
                              onChange={(v) => mutateProject((p) => { p.databases[idx()].auto_stop_when_unused = v; })}
                            />
                          </div>
                        );
                      }}
                    </For>
                  </Show>
                </div>

                <ExtensionActionsSection
                  projectId={proj().id}
                  extensions={props.customExtensions}
                  onRun={props.onRunExtensionAction}
                />
              </Show>

              <Show when={tab() === "env"}>
                <div class="inspector-section">
                  <div class="section-head">
                    <span class="section-title">ECO MODE &amp; LIMITS</span>
                  </div>
                  <p class="section-help">
                    Caps Node.js / JVM heap memory and strips telemetry so multiple projects run
                    side by side smoothly.
                  </p>

                  <HeapSlider
                    label="NODE MAX HEAP (MB)"
                    min={256}
                    max={4096}
                    step={128}
                    value={proj().eco_profile.node_max_old_space_mb ?? 1024}
                    onChange={(v) => mutateProject((p) => { p.eco_profile.node_max_old_space_mb = v; })}
                  />
                  <HeapSlider
                    label="JAVA MAX HEAP (-Xmx)"
                    min={128}
                    max={2048}
                    step={64}
                    value={proj().eco_profile.java_xmx_mb ?? 512}
                    onChange={(v) => mutateProject((p) => { p.eco_profile.java_xmx_mb = v; })}
                  />

                  <CheckRow
                    label="Disable framework telemetry (Next / Angular / Astro)"
                    checked={proj().eco_profile.disable_telemetry}
                    onChange={(v) => mutateProject((p) => { p.eco_profile.disable_telemetry = v; })}
                  />
                  <CheckRow
                    label="Prefer Bun runtime for npm scripts (faster / less RAM)"
                    checked={proj().eco_profile.prefer_bun}
                    onChange={(v) => mutateProject((p) => { p.eco_profile.prefer_bun = v; })}
                  />
                  <CheckRow
                    label="Auto-open browser when started"
                    checked={proj().auto_open_browser}
                    onChange={(v) => mutateProject((p) => { p.auto_open_browser = v; })}
                  />

                  <div style="margin-top:8px">
                    <FieldInput
                      label="Local Proxy Subdomain (*.localhost)"
                      value={proj().subdomain ?? ""}
                      placeholder="my-project"
                      onChange={(v) => mutateProject((p) => { p.subdomain = v.trim() || null; })}
                    />
                  </div>
                </div>

                <div class="inspector-section">
                  <div class="section-head">
                    <span class="section-title">ENVIRONMENT FILE</span>
                    <div class="card-actions">
                      <select
                        class="tb sm"
                        value={envFile()}
                        onChange={(e) => {
                          const f = e.currentTarget.value;
                          setEnvFile(f);
                          void loadEnv(proj().id, f);
                        }}
                      >
                        <option value=".env">.env</option>
                        <option value=".env.local">.env.local</option>
                        <option value=".env.development">.env.development</option>
                      </select>
                      <button type="button" class="tb sm pri" onClick={saveEnv}>Save</button>
                    </div>
                  </div>

                  <Show when={!loadingEnv()} fallback={<p class="section-help">Loading...</p>}>
                    <For each={envEntries()}>
                      {(entry, i) => (
                        <div class="env-row">
                          <input
                            type="text"
                            placeholder="KEY"
                            value={entry.key}
                            onInput={(e) => updateEnv(i(), "key", e.currentTarget.value)}
                          />
                          <input
                            type="text"
                            placeholder="VALUE"
                            value={entry.value}
                            onInput={(e) => updateEnv(i(), "value", e.currentTarget.value)}
                          />
                          <button
                            type="button"
                            class="tb sm icon-only g danger"
                            onClick={() => setEnvEntries(envEntries().filter((_, idx) => idx !== i()))}
                          >
                            <IconTrash class="ui-icon sm" />
                          </button>
                        </div>
                      )}
                    </For>
                    <button
                      type="button"
                      class="tb sm"
                      style="margin-top:6px"
                      onClick={() => setEnvEntries([...envEntries(), { key: "", value: "" }])}
                    >
                      <IconPlus class="ui-icon sm" />
                      Add Variable
                    </button>
                  </Show>
                </div>
              </Show>

              <Show when={tab() === "runtime"}>
                <div class="inspector-section">
                  <div class="section-head">
                    <span class="section-title">LIVE PROCESS TREE</span>
                  </div>

                  <For each={proj().services}>
                    {(svc) => {
                      const st = () => props.serviceStates.get(svc.id);
                      return (
                        <div class="entity-item">
                          <div class="entity-item-head">
                            <span class={`status-dot ${st()?.status === "running" ? "running" : st()?.status === "error" ? "error" : ""}`} />
                            <span class="entity-item-name">{svc.name}</span>
                            <Badge>{st()?.status ?? "stopped"}</Badge>
                          </div>
                          <dl class="kv-table">
                            <dt>PID / Tree</dt>
                            <dd>
                              {st()?.pid
                                ? `${st()!.pid} (${st()!.process_count} proc)`
                                : svc.runtime === "rust_static"
                                  ? "Embedded Rust"
                                  : "—"}
                            </dd>
                            <dt>Memory / CPU</dt>
                            <dd>
                              {st()
                                ? `${st()!.memory_mb.toFixed(1)} MB · ${st()!.cpu_percent.toFixed(1)}%${st()!.gpu_memory_mb > 0 ? ` · ${st()!.gpu_memory_mb.toFixed(0)} MB VRAM` : ""}`
                                : "0.0 MB · 0.0%"}
                            </dd>
                            <dt>Managed By</dt>
                            <dd>
                              {st()
                                ? st()!.external
                                  ? "External Process (adopted)"
                                  : "Ranway (Win32 Job Object)"
                                : "—"}
                            </dd>
                            <dt>Direct URL</dt>
                            <dd>
                              <Show when={st()?.url} fallback="—">
                                {(u) => (
                                  <button type="button" class="url-pill" onClick={() => props.onOpenUrl(u())}>
                                    <IconGlobe class="ui-icon sm" />
                                    {u()}
                                  </button>
                                )}
                              </Show>
                            </dd>
                            <Show when={st()?.proxy_url}>
                              {(pu) => (
                                <>
                                  <dt>Proxy URL</dt>
                                  <dd>
                                    <button type="button" class="url-pill" onClick={() => props.onOpenUrl(pu())}>
                                      {pu()}
                                    </button>
                                  </dd>
                                </>
                              )}
                            </Show>
                            <Show when={st()?.last_error}>
                              {(err) => (
                                <>
                                  <dt>Last Error</dt>
                                  <dd style="color:var(--danger)">{err()}</dd>
                                </>
                              )}
                            </Show>
                          </dl>
                        </div>
                      );
                    }}
                  </For>
                </div>

                <div class="inspector-section">
                  <div class="section-head">
                    <span class="section-title">PROJECT METADATA</span>
                  </div>
                  <div style="margin-bottom:8px">
                    <FieldInput
                      full
                      label="Display Name"
                      value={proj().name}
                      onChange={(v) => mutateProject((p) => { p.name = v.trim() || p.name; })}
                    />
                  </div>
                  <dl class="kv-table" style="margin-bottom:12px">
                    <dt>Root Path</dt>
                    <dd>{proj().root_path}</dd>
                    <dt>Category</dt>
                    <dd>{proj().category}</dd>
                  </dl>
                  <button
                    type="button"
                    class="tb danger"
                    style="width:100%"
                    onClick={() => props.onUnlinkProject(proj().id)}
                  >
                    <IconTrash class="ui-icon sm" />
                    Unlink Project from Ranway
                  </button>
                </div>
              </Show>
            </>
          )}
        </Show>
      </div>
    </aside>
  );
}
