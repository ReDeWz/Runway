import { createMemo, createSignal, For, onMount, Show } from "solid-js";
import { api } from "../api";
import type { ListeningPortInfo } from "../types";
import { IconRefresh, IconStop } from "./Icons";
import { Badge, ModalShell, SearchInput } from "./ui";

export function PortsModal(props: {
  onClose: () => void;
  onNotify: (msg: string, kind?: "ok" | "error") => void;
}) {
  const [ports, setPorts] = createSignal<ListeningPortInfo[]>([]);
  const [query, setQuery] = createSignal("");
  const [onlyDevPorts, setOnlyDevPorts] = createSignal(true);
  const [busy, setBusy] = createSignal(false);

  const load = async () => {
    setBusy(true);
    try { setPorts(await api.listActivePorts()); }
    catch (e) { props.onNotify(`Failed to scan active ports: ${String(e)}`, "error"); }
    finally { setBusy(false); }
  };

  onMount(() => { void load(); });

  const filtered = createMemo(() => {
    const q = query().trim().toLowerCase();
    const devOnly = onlyDevPorts();
    return ports().filter((p) => {
      if (devOnly && !p.managed_by_devdock && p.port < 1024 && p.port !== 80 && p.port !== 443) return false;
      return !q || `${p.port} ${p.pid} ${p.process_name} ${p.service_name ?? ""}`.toLowerCase().includes(q);
    });
  });

  const killPid = async (item: ListeningPortInfo) => {
    try {
      await api.killExternalPid(item.pid);
      props.onNotify(`Terminated ${item.process_name} (PID ${item.pid}) freeing port :${item.port}`, "ok");
      await load();
    } catch (e) {
      props.onNotify(`Could not kill PID ${item.pid}: ${String(e)}`, "error");
    }
  };

  return (
    <ModalShell
      title="Active Listening TCP Ports"
      onClose={props.onClose}
      headerActions={
        <button type="button" class="tb sm" disabled={busy()} onClick={() => void load()}>
          <IconRefresh class="ui-icon sm" />
          Refresh
        </button>
      }
      footer={<button type="button" class="tb pri" onClick={props.onClose}>Done</button>}
    >
      <div style="display:flex;align-items:center;gap:8px;margin-bottom:10px">
        <SearchInput
          style="flex:1;width:auto"
          placeholder="Filter by port (3000, 5432, 8080) or process name..."
          value={query()}
          onInput={setQuery}
        />
        <button type="button" class={`chip ${onlyDevPorts() ? "on" : ""}`} onClick={() => setOnlyDevPorts((v) => !v)}>
          Hide OS ports (&lt;1024)
        </button>
      </div>

      <div class="ports-table">
        <div class="ports-row ports-head">
          <span>PORT</span>
          <span>PROCESS</span>
          <span>PID</span>
          <span>OWNER</span>
          <span>ACTION</span>
        </div>
        <Show
          when={filtered().length > 0}
          fallback={<p class="section-help" style="padding:12px">No matching listening TCP ports found.</p>}
        >
          <For each={filtered()}>
            {(item) => (
              <div class="ports-row">
                <span class="mono-strong">:{item.port}</span>
                <span class="card-path" style="color:var(--tx)">{item.process_name}</span>
                <span class="card-path">{item.pid}</span>
                <span>
                  <Show when={item.managed_by_devdock} fallback={<Badge>External</Badge>}>
                    <Badge tone="running">{item.service_name ?? "Ranway"}</Badge>
                  </Show>
                </span>
                <span>
                  <Show when={!item.managed_by_devdock && item.pid > 4}>
                    <button type="button" class="tb sm danger" onClick={() => void killPid(item)}>
                      <IconStop class="ui-icon sm" />
                      Kill
                    </button>
                  </Show>
                </span>
              </div>
            )}
          </For>
        </Show>
      </div>
    </ModalShell>
  );
}
