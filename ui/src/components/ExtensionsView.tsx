import { createMemo, createSignal, For, Show } from "solid-js";
import type { ExtensionManifest } from "../types";
import { IconApi, IconCube, IconFolder, IconPlus, IconPuzzle } from "./Icons";
import { Badge, ChipTabs, FieldInput, ModalShell, SearchInput, SurfaceCard } from "./ui";

type ExtFilter = "all" | "enabled" | "custom";

interface ExtensionsViewProps {
  extensions: ExtensionManifest[];
  extensionsDir: string;
  hasSelectedProject: boolean;
  onToggleExtension: (id: string, enabled: boolean) => Promise<void>;
  onCreateCustomExtension: (name: string, description: string, command: string) => Promise<void>;
  onOpenProjectInspector: () => void;
  onOpenPlatformApi: () => void;
  onOpenFolder: (path: string) => void;
}

export function ExtensionsView(props: ExtensionsViewProps) {
  const [filter, setFilter] = createSignal<ExtFilter>("all");
  const [query, setQuery] = createSignal("");
  const [busyId, setBusyId] = createSignal<string | null>(null);
  const [createOpen, setCreateOpen] = createSignal(false);
  const [newName, setNewName] = createSignal("");
  const [newDesc, setNewDesc] = createSignal("");
  const [newCmd, setNewCmd] = createSignal("");
  const [creating, setCreating] = createSignal(false);

  const enabledCount = createMemo(() => props.extensions.filter((e) => e.enabled).length);
  const customCount = createMemo(() => props.extensions.filter((e) => e.kind === "custom").length);

  const filtered = createMemo(() => {
    const q = query().trim().toLowerCase();
    const f = filter();
    return props.extensions.filter((ext) => {
      if (f === "enabled" && !ext.enabled) return false;
      if (f === "custom" && ext.kind !== "custom") return false;
      return !q || `${ext.name} ${ext.description} ${ext.category} ${ext.capabilities.join(" ")}`.toLowerCase().includes(q);
    });
  });

  const handleToggle = async (ext: ExtensionManifest) => {
    setBusyId(ext.id);
    try { await props.onToggleExtension(ext.id, !ext.enabled); }
    finally { setBusyId(null); }
  };

  const handleCreate = async () => {
    if (!newName().trim() || !newCmd().trim()) return;
    setCreating(true);
    try {
      await props.onCreateCustomExtension(
        newName().trim(),
        newDesc().trim() || "Custom project command extension",
        newCmd().trim()
      );
      setNewName("");
      setNewDesc("");
      setNewCmd("");
      setCreateOpen(false);
    } finally {
      setCreating(false);
    }
  };

  return (
    <div class="workspace-view">
      <div class="viewport-bar">
        <div class="filter-group">
          <ChipTabs
            ariaLabel="Filter extensions"
            value={filter()}
            onChange={setFilter}
            items={[
              { id: "all", label: "All", count: props.extensions.length },
              { id: "enabled", label: "Enabled", count: enabledCount() },
              { id: "custom", label: "Custom", count: customCount() },
            ]}
          />
          <SearchInput placeholder="Filter extensions..." value={query()} onInput={setQuery} />
        </div>

        <div class="filter-group">
          <button
            type="button"
            class="tb sm"
            onClick={() => props.onOpenFolder(props.extensionsDir)}
            title="Open custom extensions folder"
          >
            <IconFolder class="ui-icon sm" />
            Extensions Folder
          </button>
          <button type="button" class="tb sm pri" onClick={() => setCreateOpen(true)}>
            <IconPlus class="ui-icon sm" />
            New Custom Extension
          </button>
        </div>
      </div>

      <div class="catalog-scroll flush-grid">
        <div class="section-banner">
          <div>
            <div class="studio-kicker">MODULAR EXTENSION REGISTRY</div>
            <p class="section-help" style="margin:4px 0 0">
              Enable or disable built-in Ranway capabilities or register custom extensions in{" "}
              <code>{props.extensionsDir}\*\extension.json</code>. Enabled extensions integrate
              directly into project cards, the right inspector, and workspace tabs.
            </p>
          </div>
        </div>

        <div class="projects-grid">
          <For each={filtered()}>
            {(ext) => (
              <SurfaceCard
                interactive={false}
                active={ext.enabled}
                status={ext.enabled ? "running" : "idle"}
                title={ext.name}
                subtitle={`v${ext.version} · ${ext.author} · ${ext.category}`}
                headerRight={
                  <label class="ext-switch" title={ext.enabled ? "Disable extension" : "Enable extension"}>
                    <input
                      type="checkbox"
                      checked={ext.enabled}
                      disabled={busyId() === ext.id}
                      onChange={() => void handleToggle(ext)}
                    />
                    <span class="ext-switch-track" />
                  </label>
                }
                badges={
                  <>
                    <Badge tone={ext.kind === "builtin" ? "accent" : "ext"}>{ext.kind}</Badge>
                    <Badge tone={ext.enabled ? "running" : "default"}>{ext.enabled ? "Enabled" : "Disabled"}</Badge>
                    <For each={ext.capabilities.slice(0, 4)}>{(cap) => <Badge>{cap}</Badge>}</For>
                  </>
                }
                footerLeft={
                  <span title={ext.manifest_path ?? "Built-in Ranway module"}>
                    {ext.manifest_path ?? (ext.actions.length > 0 ? `${ext.actions.length} action(s)` : "Core module")}
                  </span>
                }
                footerRight={
                  <>
                    <Show when={ext.id === "project-inspector" && ext.enabled}>
                      <button
                        type="button"
                        class="tb sm pri"
                        disabled={!props.hasSelectedProject}
                        onClick={props.onOpenProjectInspector}
                      >
                        <IconCube class="ui-icon sm" />
                        Open Inspector
                      </button>
                    </Show>
                    <Show when={ext.id === "platform-rest-api" && ext.enabled}>
                      <button type="button" class="tb sm pri" onClick={props.onOpenPlatformApi}>
                        <IconApi class="ui-icon sm" />
                        Open Swagger API
                      </button>
                    </Show>
                    <Show when={ext.kind === "custom" && ext.manifest_path}>
                      {(mp) => (
                        <button
                          type="button"
                          class="tb sm"
                          onClick={() => props.onOpenFolder(mp().replace(/\\[^\\]+$/, ""))}
                        >
                          <IconFolder class="ui-icon sm" />
                          Manifest
                        </button>
                      )}
                    </Show>
                  </>
                }
              >
                <p class="ext-desc">{ext.description}</p>
                <Show when={ext.actions.length > 0}>
                  <div class="ext-actions-preview">
                    <For each={ext.actions}>
                      {(a) => (
                        <div class="card-path ext-action-line">
                          <IconPuzzle class="ui-icon sm" />
                          <span><strong>{a.label}:</strong> <code>{a.command}</code></span>
                        </div>
                      )}
                    </For>
                  </div>
                </Show>
              </SurfaceCard>
            )}
          </For>
        </div>
      </div>

      <Show when={createOpen()}>
        <ModalShell
          title="Create Custom Ranway Extension"
          onClose={() => setCreateOpen(false)}
          footer={
            <>
              <button type="button" class="tb" onClick={() => setCreateOpen(false)}>Cancel</button>
              <button
                type="button"
                class="tb pri"
                disabled={creating() || !newName().trim() || !newCmd().trim()}
                onClick={() => void handleCreate()}
              >
                <IconPlus class="ui-icon sm" />
                {creating() ? "Creating..." : "Create Extension"}
              </button>
            </>
          }
        >
          <p class="section-help">
            Custom extensions are stored as clean JSON manifests under{" "}
            <code>{props.extensionsDir}\&lt;slug&gt;\extension.json</code>. Once enabled, their
            actions appear in every project's Inspector and stream output straight into the Live
            Console.
          </p>
          <div class="field-grid">
            <FieldInput
              full
              label="Extension Name"
              placeholder="e.g. Git Status Audit, Bundle Analyzer, Dependency Check"
              value={newName()}
              onInput={setNewName}
            />
            <FieldInput
              full
              label="Description"
              placeholder="What this extension adds to any project in Ranway"
              value={newDesc()}
              onInput={setNewDesc}
            />
            <FieldInput
              full
              label="Command (runs inside the selected project root)"
              placeholder="e.g. git status -sb  |  npm outdated  |  cargo tree --depth 1"
              value={newCmd()}
              onInput={setNewCmd}
            />
          </div>
        </ModalShell>
      </Show>
    </div>
  );
}
