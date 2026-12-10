import { createSignal, For, onMount, Show } from "solid-js";
import { api } from "../api";
import type { Project, ScanCandidate } from "../types";
import { IconFolder, IconPlus, IconSearch } from "./Icons";
import { Badge, ChipTabs, FieldInput, ModalShell } from "./ui";

interface LinkProjectModalProps {
  initialTab: "single" | "scan";
  initialPath?: string | null;
  onClose: () => void;
  onLinked: (projects: Project[]) => void;
  onNotify: (msg: string, kind?: "ok" | "error") => void;
}

const QUICK_ROOTS = [
  { label: "C:\\Projects", path: "C:\\Projects" },
  { label: "D:\\Projects", path: "D:\\Projects" },
  { label: "Workspace", path: "." },
];

export function LinkProjectModal(props: LinkProjectModalProps) {
  const [tab, setTab] = createSignal<"single" | "scan">(props.initialTab);
  const [folderPath, setFolderPath] = createSignal(props.initialPath ?? "");
  const [draft, setDraft] = createSignal<Project | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [scanPath, setScanPath] = createSignal("");
  const [candidates, setCandidates] = createSignal<ScanCandidate[]>([]);
  const [selectedPaths, setSelectedPaths] = createSignal<Set<string>>(new Set());

  const runBusy = async (fn: () => Promise<unknown>, errPrefix: string, onErr?: () => void) => {
    setBusy(true);
    try { await fn(); }
    catch (e) { props.onNotify(`${errPrefix}: ${String(e)}`, "error"); onErr?.(); }
    finally { setBusy(false); }
  };

  const inspectPath = (p: string) => {
    if (!p.trim()) return;
    return runBusy(async () => setDraft(await api.inspectFolder(p.trim())), "Inspect failed", () => setDraft(null));
  };

  onMount(() => { if (props.initialPath) void inspectPath(props.initialPath); });

  const pickSingleFolder = async () => {
    const picked = await api.pickFolder("Choose Project Folder to Link");
    if (!picked) return;
    setFolderPath(picked);
    await inspectPath(picked);
  };

  const confirmSingleLink = () => {
    const d = draft();
    if (!d) return;
    return runBusy(async () => {
      props.onLinked([await api.linkProject(d)]);
      props.onClose();
    }, "Could not link project");
  };

  const runRootScan = (root: string) => {
    if (!root.trim()) return;
    setScanPath(root);
    return runBusy(async () => {
      setCandidates(await api.scanRoot(root.trim(), 2));
      setSelectedPaths(new Set<string>());
    }, "Scan failed");
  };

  const toggleCandidate = (path: string) => {
    const next = new Set(selectedPaths());
    next.has(path) ? next.delete(path) : next.add(path);
    setSelectedPaths(next);
  };

  const linkSelectedBatch = () => {
    const paths = Array.from(selectedPaths());
    if (paths.length === 0) return;
    return runBusy(async () => {
      const linked: Project[] = [];
      for (const p of paths) linked.push(await api.linkProject(await api.inspectFolder(p)));
      props.onLinked(linked);
      props.onClose();
    }, "Batch link error");
  };

  return (
    <ModalShell
      title="Link Projects to Ranway"
      onClose={props.onClose}
      footer={
        <>
          <button type="button" class="tb" onClick={props.onClose}>Cancel</button>
          <Show when={tab() === "single"}>
            <button type="button" class="tb pri" disabled={!draft() || busy()} onClick={() => void confirmSingleLink()}>
              <IconPlus class="ui-icon sm" />
              Link Project
            </button>
          </Show>
          <Show when={tab() === "scan"}>
            <button type="button" class="tb pri" disabled={selectedPaths().size === 0 || busy()} onClick={() => void linkSelectedBatch()}>
              <IconPlus class="ui-icon sm" />
              Link Selected ({selectedPaths().size})
            </button>
          </Show>
        </>
      }
    >
      <div style="margin-bottom:12px">
        <ChipTabs
          ariaLabel="Link mode"
          value={tab()}
          onChange={setTab}
          items={[
            { id: "single", label: "Link Single Folder" },
            { id: "scan", label: "Scan PC Directory (Opt-In Batch)" },
          ]}
        />
      </div>

      <Show when={tab() === "single"}>
        <div style="display:flex;gap:6px;margin-bottom:12px">
          <div style="flex:1">
            <FieldInput
              placeholder="C:\Projects\my-app or /path/to/project"
              value={folderPath()}
              onInput={setFolderPath}
              onEnter={() => void inspectPath(folderPath())}
            />
          </div>
          <button type="button" class="tb" onClick={() => void pickSingleFolder()}>
            <IconFolder class="ui-icon sm" />
            Browse...
          </button>
          <button type="button" class="tb pri" disabled={busy() || !folderPath().trim()} onClick={() => void inspectPath(folderPath())}>
            <IconSearch class="ui-icon sm" />
            Detect
          </button>
        </div>

        <Show when={draft()}>
          {(d) => (
            <div class="entity-item">
              <div class="section-head">
                <span class="section-title">AUTO-DETECTED STACK PREVIEW</span>
                <Badge tone="accent">{d().category}</Badge>
              </div>

              <div class="field-grid" style="margin-bottom:10px">
                <FieldInput label="Project Name" value={d().name} onInput={(v) => setDraft({ ...d(), name: v })} />
                <FieldInput label="Local Subdomain" value={d().subdomain ?? ""} onInput={(v) => setDraft({ ...d(), subdomain: v })} />
              </div>

              <div class="badge-row" style="margin-bottom:10px">
                <For each={d().tags}>{(t) => <Badge>{t}</Badge>}</For>
              </div>

              <div class="section-title" style="margin-bottom:5px">Services ({d().services.length})</div>
              <For each={d().services}>
                {(s) => (
                  <div style="font:11.5px var(--mono);padding:3px 0;color:var(--tx)">
                    • <strong>{s.name}</strong> [{s.runtime}] —{" "}
                    <span style="color:var(--mu)">{s.dev_command}</span>
                    {s.port ? ` (:${s.port})` : ""}
                  </div>
                )}
              </For>

              <Show when={d().databases.length > 0}>
                <div class="section-title" style="margin:8px 0 5px">Databases ({d().databases.length})</div>
                <For each={d().databases}>
                  {(db) => (
                    <div style="font:11.5px var(--mono);padding:3px 0;color:var(--tx)">
                      • <strong>{db.name}</strong> [{db.provider}] — port {db.port}
                    </div>
                  )}
                </For>
              </Show>
            </div>
          )}
        </Show>
      </Show>

      <Show when={tab() === "scan"}>
        <p class="section-help">
          Pick any root folder to preview real projects (backups, worktrees, and node_modules are
          filtered out automatically). Only checked folders will be linked.
        </p>
        <div style="display:flex;gap:6px;margin-bottom:8px;flex-wrap:wrap">
          <For each={QUICK_ROOTS}>
            {(qr) => (
              <button type="button" class="tb sm" disabled={busy()} onClick={() => void runRootScan(qr.path)}>
                Scan {qr.label}
              </button>
            )}
          </For>
        </div>
        <div style="display:flex;gap:6px">
          <div style="flex:1">
            <FieldInput value={scanPath()} onInput={setScanPath} onEnter={() => void runRootScan(scanPath())} />
          </div>
          <button
            type="button"
            class="tb"
            onClick={async () => {
              const picked = await api.pickFolder("Select Root Folder to Scan");
              if (picked) void runRootScan(picked);
            }}
          >
            Browse...
          </button>
          <button type="button" class="tb pri" disabled={busy()} onClick={() => void runRootScan(scanPath())}>
            {busy() ? "Scanning..." : "Scan"}
          </button>
        </div>

        <div class="candidate-list">
          <For each={candidates()}>
            {(c) => (
              <label class={`candidate-item ${c.already_linked ? "linked" : ""}`}>
                <input
                  type="checkbox"
                  disabled={c.already_linked}
                  checked={c.already_linked || selectedPaths().has(c.root_path)}
                  onChange={() => toggleCandidate(c.root_path)}
                />
                <div style="min-width:0">
                  <div class="card-name">{c.name}</div>
                  <div class="card-path">{c.root_path}</div>
                </div>
                <div class="badge-row">
                  <Badge tone="accent">{c.category}</Badge>
                  <Badge>{c.services_count} svc</Badge>
                  <Show when={c.databases_count > 0}><Badge>{c.databases_count} db</Badge></Show>
                  <Show when={c.already_linked}><Badge tone="running">Linked</Badge></Show>
                </div>
              </label>
            )}
          </For>
        </div>
      </Show>
    </ModalShell>
  );
}
