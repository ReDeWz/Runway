import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { api } from "../api";
import type { DatabaseEngine, DbInstallProgress, PortableEngineStatus } from "../types";
import { IconDownload, IconPlay, IconRefresh, IconStop, IconTrash } from "./Icons";
import { Badge, ModalShell, ResourceBar } from "./ui";

export function DatabaseManagerModal(props: {
  onClose: () => void;
  onNotify: (msg: string, kind?: "ok" | "error") => void;
}) {
  const [engines, setEngines] = createSignal<PortableEngineStatus[]>([]);
  const [dockerUp, setDockerUp] = createSignal(false);
  const [busyEngine, setBusyEngine] = createSignal<string | null>(null);
  const [progressMap, setProgressMap] = createSignal<Record<string, DbInstallProgress>>({});

  const refresh = async () => {
    const [list, docker] = await Promise.all([api.listPortableDatabases(), api.checkDockerAvailable()]);
    setEngines(list);
    setDockerUp(docker);
  };

  onMount(() => {
    void refresh();
    let unlisten: (() => void) | undefined;
    void api.onDbProgress((p) => setProgressMap((prev) => ({ ...prev, [p.engine]: p }))).then((fn) => { unlisten = fn; });
    onCleanup(() => unlisten?.());
  });

  const runForEngine = async (eng: DatabaseEngine, fn: () => Promise<unknown>, okMsg: string, errPrefix: string) => {
    setBusyEngine(eng);
    try {
      await fn();
      props.onNotify(okMsg, "ok");
      await refresh();
    } catch (e) {
      props.onNotify(`${errPrefix}: ${String(e)}`, "error");
    } finally {
      setBusyEngine(null);
    }
  };

  const install = (eng: DatabaseEngine) => {
    props.onNotify(`Downloading portable ${eng} binary...`, "ok");
    return runForEngine(eng, () => api.installPortableDatabase(eng), `Installed portable ${eng} cleanly`, `Install error (${eng})`);
  };

  const uninstall = (item: PortableEngineStatus) =>
    runForEngine(
      item.engine,
      () => api.uninstallPortableDatabase(item.engine, false),
      `Removed ${item.display_name} binaries (data folder preserved)`,
      "Uninstall error"
    );

  const toggleRun = (item: PortableEngineStatus) =>
    runForEngine(
      item.engine,
      () => item.running ? api.stopPortableDatabase(item.engine) : api.startPortableDatabase(item.engine, item.default_port),
      item.running ? `Stopped ${item.display_name}` : `Started ${item.display_name} on port ${item.default_port} (Zero-Docker)`,
      `${item.display_name} error`
    );

  return (
    <ModalShell
      title="Database Engines — Portable Native & Docker"
      onClose={props.onClose}
      headerActions={
        <button type="button" class="tb sm" onClick={() => void refresh()}>
          <IconRefresh class="ui-icon sm" />
          Refresh
        </button>
      }
      footer={<button type="button" class="tb pri" onClick={props.onClose}>Done</button>}
    >
      <div class="entity-item" style="margin-bottom:14px">
        <div class="entity-item-head">
          <span class={`status-dot ${dockerUp() ? "running" : ""}`} />
          <span class="entity-item-name">Docker Desktop Daemon</span>
          <Badge tone={dockerUp() ? "running" : "default"}>{dockerUp() ? "Online" : "Stopped"}</Badge>
        </div>
        <p class="section-help" style="margin:0">
          {dockerUp()
            ? "Docker is online. Projects with docker-compose.yml or Docker Shared databases can start containers on demand."
            : "Docker Desktop is currently stopped (saving 2–4 GB of WSL2 RAM). Use Portable Native engines below to run PostgreSQL, MariaDB, MySQL, or MongoDB directly on Windows."}
        </p>
      </div>

      <div class="section-title" style="margin-bottom:8px">
        PORTABLE NATIVE WINDOWS ENGINES (ZERO WINDOWS SERVICES)
      </div>

      <For each={engines()}>
        {(item) => {
          const busy = () => busyEngine() === item.engine;
          return (
            <div class={`entity-item ${item.running ? "running" : ""}`}>
              <div class="entity-item-head">
                <span class={`status-dot ${item.running ? "running" : ""}`} />
                <span class="entity-item-name">
                  {item.display_name} <small style="color:var(--mu)">v{item.version}</small>
                </span>
                <Badge>:{item.default_port}</Badge>
                <Show when={item.installed}><Badge tone="accent">{item.size_mb} MB</Badge></Show>
                <Show
                  when={item.installed}
                  fallback={
                    <button type="button" class="tb sm pri" disabled={busy()} onClick={() => void install(item.engine)}>
                      <IconDownload class="ui-icon sm" />
                      {busy() ? "Installing..." : "Install Portable"}
                    </button>
                  }
                >
                  <button
                    type="button"
                    class={`tb sm ${item.running ? "danger-solid" : "pri"}`}
                    disabled={busy()}
                    onClick={() => void toggleRun(item)}
                  >
                    <Show when={item.running} fallback={<IconPlay class="ui-icon sm" />}>
                      <IconStop class="ui-icon sm" />
                    </Show>
                    {item.running ? "Stop" : "Start"}
                  </button>
                  <button
                    type="button"
                    class="tb sm icon-only g danger"
                    title="Remove portable binaries (keeps data folder)"
                    disabled={busy()}
                    onClick={() => void uninstall(item)}
                  >
                    <IconTrash class="ui-icon sm" />
                  </button>
                </Show>
              </div>
              <div class="card-path">Install dir: {item.install_dir}</div>
              <Show when={busy() ? progressMap()[item.engine] : undefined}>
                {(pr) => (
                  <div class="progress-wrap">
                    <ResourceBar size="full" tone="accent" percent={pr().percent} />
                    <div class="progress-meta">
                      <span>{pr().message}</span>
                      <span>{Math.round(pr().percent)}%</span>
                    </div>
                  </div>
                )}
              </Show>
            </div>
          );
        }}
      </For>
    </ModalShell>
  );
}
