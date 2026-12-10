import { createSignal, For, Show } from "solid-js";
import type { AppSettings, LaunchPreset, Project } from "../types";
import { IconPlay, IconPlus, IconTrash } from "./Icons";
import { Badge, CheckRow, FieldInput, FieldSelect, ModalShell, type SelectOption } from "./ui";

const IDE_OPTIONS: SelectOption[] = [
  { value: "code", label: "VS Code (code)" },
  { value: "antigravity", label: "Antigravity" },
  { value: "explorer", label: "Windows Explorer" },
  { value: "terminal", label: "Windows Terminal" },
];

export function SettingsModal(props: {
  settings: AppSettings;
  onSave: (s: AppSettings) => Promise<void>;
  onClose: () => void;
}) {
  const [draft, setDraft] = createSignal<AppSettings>(structuredClone(props.settings));
  const patch = <K extends keyof AppSettings>(k: K, v: AppSettings[K]) =>
    setDraft((prev) => ({ ...prev, [k]: v }));

  return (
    <ModalShell
      title="Ranway Preferences & Resource Policy"
      onClose={props.onClose}
      footer={
        <>
          <button type="button" class="tb" onClick={props.onClose}>Cancel</button>
          <button
            type="button"
            class="tb pri"
            onClick={async () => { await props.onSave(draft()); props.onClose(); }}
          >
            Save Preferences
          </button>
        </>
      }
    >
      <div class="field-grid" style="margin-bottom:14px">
        <FieldInput
          full
          label="Portable Database Storage Directory"
          value={draft().portable_db_dir}
          onInput={(v) => patch("portable_db_dir", v)}
        />
        <FieldInput
          label="Local Reverse Proxy Port (*.localhost)"
          type="number"
          value={draft().proxy_port}
          onInput={(v) => patch("proxy_port", parseInt(v, 10) || 7777)}
        />
        <FieldSelect
          label="Default IDE Command"
          value={draft().default_ide}
          options={IDE_OPTIONS}
          onChange={(v) => patch("default_ide", v)}
        />
      </div>

      <CheckRow
        label="Minimize to System Tray on close"
        checked={draft().minimize_to_tray}
        onChange={(v) => patch("minimize_to_tray", v)}
      />
      <CheckRow
        label="Hibernate WebView2 in Tray (drops idle RAM to ~10 MB while services keep running)"
        checked={draft().hibernate_webview_in_tray}
        onChange={(v) => patch("hibernate_webview_in_tray", v)}
      />
      <CheckRow
        label="Enable local *.localhost reverse proxy"
        checked={draft().proxy_enabled}
        onChange={(v) => patch("proxy_enabled", v)}
      />
    </ModalShell>
  );
}

export function PresetsModal(props: {
  projects: Project[];
  presets: LaunchPreset[];
  onSavePreset: (preset: LaunchPreset) => Promise<void>;
  onDeletePreset: (id: string) => Promise<void>;
  onLaunchPreset: (id: string) => void;
  onClose: () => void;
}) {
  const [name, setName] = createSignal("");
  const [selectedIds, setSelectedIds] = createSignal<Set<string>>(new Set());

  const toggleId = (id: string) => {
    const next = new Set(selectedIds());
    next.has(id) ? next.delete(id) : next.add(id);
    setSelectedIds(next);
  };

  const createPreset = async () => {
    if (!name().trim() || selectedIds().size === 0) return;
    await props.onSavePreset({
      id: crypto.randomUUID(),
      name: name().trim(),
      description: `${selectedIds().size} project(s)`,
      project_ids: Array.from(selectedIds()),
      created_at: new Date().toISOString(),
    });
    setName("");
    setSelectedIds(new Set<string>());
  };

  return (
    <ModalShell
      title="Multi-Project Launch Presets"
      onClose={props.onClose}
      footer={<button type="button" class="tb pri" onClick={props.onClose}>Done</button>}
    >
      <div class="entity-item" style="margin-bottom:12px">
        <div class="section-title" style="margin-bottom:6px">CREATE NEW PRESET</div>
        <div style="display:flex;gap:6px;margin-bottom:8px">
          <div style="flex:1">
            <FieldInput
              placeholder="Preset name (e.g. Full-Stack Dev Suite)"
              value={name()}
              onInput={setName}
            />
          </div>
          <button
            type="button"
            class="tb pri"
            disabled={!name().trim() || selectedIds().size === 0}
            onClick={() => void createPreset()}
          >
            <IconPlus class="ui-icon sm" />
            Save Preset
          </button>
        </div>
        <div class="candidate-list">
          <For each={props.projects}>
            {(p) => (
              <label class="candidate-item">
                <input type="checkbox" checked={selectedIds().has(p.id)} onChange={() => toggleId(p.id)} />
                <span class="card-name">{p.name}</span>
                <Badge>{p.category}</Badge>
              </label>
            )}
          </For>
        </div>
      </div>

      <div class="section-title" style="margin-bottom:6px">SAVED PRESETS ({props.presets.length})</div>
      <Show when={props.presets.length > 0} fallback={<p class="section-help">No presets saved yet.</p>}>
        <For each={props.presets}>
          {(preset) => (
            <div class="entity-item">
              <div class="entity-item-head">
                <span class="entity-item-name">{preset.name}</span>
                <Badge>{preset.project_ids.length} project(s)</Badge>
                <button
                  type="button"
                  class="tb sm pri"
                  onClick={() => { props.onLaunchPreset(preset.id); props.onClose(); }}
                >
                  <IconPlay class="ui-icon sm" />
                  Launch All
                </button>
                <button
                  type="button"
                  class="tb sm icon-only g danger"
                  onClick={() => void props.onDeletePreset(preset.id)}
                >
                  <IconTrash class="ui-icon sm" />
                </button>
              </div>
            </div>
          )}
        </For>
      </Show>
    </ModalShell>
  );
}
