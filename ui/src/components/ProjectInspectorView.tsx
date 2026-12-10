import { createEffect, createMemo, createSignal, For, onMount, Show } from "solid-js";
import { api } from "../api";
import type { ApiEndpoint, Project, ProjectInspection, ServiceRuntimeState } from "../types";
import { formatBytes, formatCount, formatExactBytes, languageColor } from "../utils/format";
import { Architecture3DCanvas } from "./Architecture3DCanvas";
import { CodeExplorerView } from "./CodeExplorerView";
import { IconApi, IconCode, IconCube, IconFileCode, IconRefresh, IconSearch } from "./Icons";
import { SwaggerApiExplorer } from "./SwaggerApiExplorer";
import { Badge, ChipTabs, EmptyState, ResourceBar, SearchInput, SurfaceCard } from "./ui";

export type InspectorSubTab = "files" | "editor" | "model3d" | "project_api" | "platform_api";
type SortCol = "bytes" | "disk_bytes" | "code_lines" | "lines" | "rel_path";

interface ProjectInspectorViewProps {
  projects: Project[];
  selectedProject: Project | null;
  serviceStates: Map<string, ServiceRuntimeState>;
  defaultIde: string;
  initialSubTab?: InspectorSubTab;
  platformApiEnabled: boolean;
  onSelectProject: (id: string) => void;
  onNotify: (msg: string, kind?: "ok" | "error") => void;
}

const SORT_COLS: { col: SortCol; label: string; num?: boolean }[] = [
  { col: "rel_path", label: "File Path" },
  { col: "lines", label: "Lines", num: true },
  { col: "code_lines", label: "Code (LOC)", num: true },
  { col: "bytes", label: "Size / Bytes", num: true },
  { col: "disk_bytes", label: "Disk Space", num: true },
];

// Lightweight LRU cache so switching between Projects and Inspect is 0ms instant (bypassed on explicit Re-scan)
const INSPECTION_CACHE = new Map<string, ProjectInspection>();
const MAX_CACHED_INSPECTIONS = 6;

export function ProjectInspectorView(props: ProjectInspectorViewProps) {
  const [subTab, setSubTab] = createSignal<InspectorSubTab>(props.initialSubTab ?? "files");
  const [includeArtifacts, setIncludeArtifacts] = createSignal(false);
  const [report, setReport] = createSignal<ProjectInspection | null>(null);
  const [loading, setLoading] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  const [fileQuery, setFileQuery] = createSignal("");
  const [globalCodeQuery, setGlobalCodeQuery] = createSignal("");
  const [langFilter, setLangFilter] = createSignal("all");
  const [sortCol, setSortCol] = createSignal<SortCol>("bytes");
  const [sortAsc, setSortAsc] = createSignal(false);

  const [requestedEditorFile, setRequestedEditorFile] = createSignal<{
    path: string;
    line?: number;
    nonce: number;
  } | null>(null);
  const [apiFilterQuery, setApiFilterQuery] = createSignal("");
  const [platformEndpoints, setPlatformEndpoints] = createSignal<ApiEndpoint[]>([]);
  const [proxyBaseUrl, setProxyBaseUrl] = createSignal("http://127.0.0.1:7777");

  createEffect(() => {
    if (props.initialSubTab) setSubTab(props.initialSubTab);
  });

  onMount(() => {
    void Promise.all([api.listPlatformApiEndpoints(), api.getProxyBaseUrl()]).then(([eps, base]) => {
      setPlatformEndpoints(eps);
      setProxyBaseUrl(base);
    });
  });

  let scanSeq = 0;

  const runInspection = async (projectId: string, incArt: boolean, force = false) => {
    const cacheKey = `${projectId}:${incArt ? 1 : 0}`;
    if (!force && INSPECTION_CACHE.has(cacheKey)) {
      setError(null);
      setLoading(false);
      setReport(INSPECTION_CACHE.get(cacheKey)!);
      return;
    }
    const seq = ++scanSeq;
    setLoading(true);
    setError(null);
    try {
      const fresh = await api.inspectProjectDeep(projectId, incArt);
      if (seq !== scanSeq) return; // Discard stale out-of-order response
      INSPECTION_CACHE.delete(cacheKey);
      INSPECTION_CACHE.set(cacheKey, fresh);
      if (INSPECTION_CACHE.size > MAX_CACHED_INSPECTIONS) {
        const oldest = INSPECTION_CACHE.keys().next().value;
        if (oldest) INSPECTION_CACHE.delete(oldest);
      }
      setReport(fresh);
    } catch (e) {
      if (seq !== scanSeq) return;
      setError(String(e));
      props.onNotify(`Project inspection failed: ${String(e)}`, "error");
    } finally {
      if (seq === scanSeq) setLoading(false);
    }
  };

  const selectedProjectId = () => props.selectedProject?.id ?? null;

  createEffect(() => {
    const pid = selectedProjectId();
    const inc = includeArtifacts();
    if (!pid) {
      setReport(null);
      return;
    }
    setRequestedEditorFile(null);
    setApiFilterQuery("");
    void runInspection(pid, inc, false);
  });

  const openFileInEditor = (relPath: string, line?: number) => {
    setRequestedEditorFile({ path: relPath, line, nonce: Date.now() });
    setSubTab("editor");
  };

  const triggerGrep = () => {
    if (fileQuery().trim().length >= 2) {
      setGlobalCodeQuery(fileQuery().trim());
      setSubTab("editor");
    }
  };

  const toggleSort = (col: SortCol) => {
    if (sortCol() === col) setSortAsc((v) => !v);
    else {
      setSortCol(col);
      setSortAsc(col === "rel_path");
    }
  };

  const sortArrow = (col: SortCol) => (sortCol() === col ? (sortAsc() ? " ▲" : " ▼") : "");

  const filteredFiles = createMemo(() => {
    const rep = report();
    if (!rep) return [];
    const q = fileQuery().trim().toLowerCase();
    const lf = langFilter();
    const col = sortCol();
    const dir = sortAsc() ? 1 : -1;
    return rep.files
      .filter((f) => (lf === "all" || f.language === lf) && (!q || `${f.rel_path} ${f.language}`.toLowerCase().includes(q)))
      .slice()
      .sort((a, b) => (col === "rel_path" ? a.rel_path.localeCompare(b.rel_path) : a[col] - b[col]) * dir);
  });

  const detectedProjectApiBaseUrl = createMemo(() => {
    const p = props.selectedProject;
    if (!p) return "http://127.0.0.1:8080";
    const ordered = [...p.services.filter((s) => s.kind === "backend"), ...p.services];
    for (const s of ordered) {
      const port = props.serviceStates.get(s.id)?.resolved_port ?? s.port;
      if (port) return `http://127.0.0.1:${port}`;
    }
    return "http://127.0.0.1:8080";
  });

  const subTabItems = createMemo(() => {
    const rep = report();
    const base = [
      { id: "files" as InspectorSubTab, label: "Files & LOC", count: rep ? formatCount(rep.source_files) : undefined, icon: <IconFileCode class="ui-icon sm" /> },
      { id: "editor" as InspectorSubTab, label: "Code Editor", icon: <IconCode class="ui-icon sm" /> },
      { id: "model3d" as InspectorSubTab, label: "3D Model", count: rep ? rep.nodes_3d.length : undefined, icon: <IconCube class="ui-icon sm" /> },
      { id: "project_api" as InspectorSubTab, label: "REST API", count: rep ? rep.api_endpoints.length : undefined, icon: <IconApi class="ui-icon sm" /> },
    ];
    if (props.platformApiEnabled) {
      base.push({ id: "platform_api", label: "Platform API", count: platformEndpoints().length, icon: <IconApi class="ui-icon sm" /> });
    }
    return base;
  });

  return (
    <div class="workspace-view">
      <div class="viewport-bar">
        <div class="filter-group">
          <select
            class="tb sm"
            style="max-width:150px"
            aria-label="Inspected project"
            value={props.selectedProject?.id ?? ""}
            onChange={(e) => props.onSelectProject(e.currentTarget.value)}
          >
            <For each={props.projects}>{(p) => <option value={p.id}>{p.name}</option>}</For>
          </select>

          <ChipTabs ariaLabel="Inspector sections" value={subTab()} onChange={setSubTab} items={subTabItems()} />
        </div>

        <div class="filter-group">
          <Show when={report()}>
            {(r) => <Badge title="Rust deep scan elapsed time">{r().scan_duration_ms} ms</Badge>}
          </Show>
          <button
            type="button"
            class={`chip ${includeArtifacts() ? "on" : ""}`}
            title="Include individual files inside node_modules / target / .next (slower)"
            onClick={() => setIncludeArtifacts((v) => !v)}
          >
            + Artifacts
          </button>
          <button
            type="button"
            class="tb sm"
            disabled={loading() || !props.selectedProject}
            onClick={() => { if (props.selectedProject) void runInspection(props.selectedProject.id, includeArtifacts(), true); }}
          >
            <IconRefresh class="ui-icon sm" />
            {loading() ? "Scanning..." : "Re-scan"}
          </button>
        </div>
      </div>

      <div class={`catalog-scroll ${subTab() === "model3d" || subTab() === "editor" ? "full-bleed" : ""}`}>
        <Show when={subTab() === "platform_api"}>
          <SwaggerApiExplorer
            title="Ranway Local Platform REST API"
            subtitle={`OpenAPI 3.0 served natively by Ranway Rust proxy · ${proxyBaseUrl()}/_devdock/api/openapi.json`}
            endpoints={platformEndpoints()}
            defaultBaseUrl={proxyBaseUrl()}
            projectIdHint={props.selectedProject?.id}
            onNotify={props.onNotify}
          />
        </Show>

        <Show when={subTab() !== "platform_api"}>
          <Show
            when={!loading() || report()}
            fallback={
              <EmptyState
                kicker="ANALYZING PROJECT FILESYSTEM..."
                description="Counting files, exact bytes, allocated disk space, lines of code, 3D system topology, and REST API endpoints in Rust..."
              />
            }
          >
            <Show
              when={report()}
              fallback={
                <EmptyState
                  kicker="SELECT A PROJECT TO INSPECT"
                  description={error() ?? "Choose any linked project above to run a deep analysis."}
                />
              }
            >
              {(rep) => (
                <>
                  <Show when={subTab() === "files"}>
                    <div class="section-banner" style="padding:8px 12px">
                      <SearchInput
                        style="flex:1;width:auto"
                        placeholder="Quick search files or press Enter to grep inside all source code..."
                        value={fileQuery()}
                        onInput={setFileQuery}
                        onEnter={triggerGrep}
                      />
                      <div class="card-actions">
                        <button type="button" class="tb sm" disabled={fileQuery().trim().length < 2} onClick={triggerGrep}>
                          <IconSearch class="ui-icon sm" />
                          Grep Code
                        </button>
                        <button type="button" class="tb sm pri" onClick={() => setSubTab("editor")}>
                          <IconCode class="ui-icon sm" />
                          Open Code Editor
                        </button>
                      </div>
                    </div>

                    <div class="kpi-grid">
                      <SurfaceCard
                        interactive={false}
                        title="Files & Directories"
                        subtitle={`${formatCount(rep().total_dirs)} folders scanned`}
                        badges={<Badge tone="accent">{formatCount(rep().source_files)} source</Badge>}
                      >
                        <div class="kpi-value">{formatCount(rep().total_files)}</div>
                        <div class="card-path">
                          {formatCount(rep().source_files)} source · {formatCount(Math.max(0, rep().total_files - rep().source_files))} artifacts
                        </div>
                      </SurfaceCard>

                      <SurfaceCard
                        interactive={false}
                        title="Lines of Code"
                        subtitle="Non-empty source lines (LOC)"
                        badges={
                          <Badge tone="running">
                            {rep().total_lines > 0 ? `${Math.round((rep().code_lines / rep().total_lines) * 100)}% dense` : "0%"}
                          </Badge>
                        }
                      >
                        <div class="kpi-value">{formatCount(rep().code_lines)}</div>
                        <div class="card-path">Total lines (incl. blanks): {formatCount(rep().total_lines)}</div>
                      </SurfaceCard>

                      <SurfaceCard
                        interactive={false}
                        title="Exact Size (Bytes)"
                        subtitle="Logical payload bytes"
                        badges={<Badge>Source: {formatBytes(rep().source_bytes)}</Badge>}
                      >
                        <div class="kpi-value">{formatBytes(rep().total_bytes)}</div>
                        <div class="card-path">{formatExactBytes(rep().total_bytes)}</div>
                      </SurfaceCard>

                      <SurfaceCard
                        interactive={false}
                        title="Disk Space Allocated"
                        subtitle="NTFS 4 KB cluster-aligned footprint"
                        badges={
                          <Badge tone={rep().artifact_bytes > rep().source_bytes * 5 ? "ext" : "default"}>
                            Artifacts: {formatBytes(rep().artifact_bytes)}
                          </Badge>
                        }
                      >
                        <div class="kpi-value">{formatBytes(rep().total_disk_bytes)}</div>
                        <div class="card-path">{formatExactBytes(rep().total_disk_bytes)}</div>
                      </SurfaceCard>
                    </div>

                    <div class="inspector-two-col">
                      <SurfaceCard
                        interactive={false}
                        title="Language Breakdown"
                        subtitle="Click any language to filter files below"
                        badges={<Badge tone="accent">{rep().languages.length} languages</Badge>}
                      >
                        <div class="lang-list">
                          <For each={rep().languages.slice(0, 10)}>
                            {(lang) => (
                              <div
                                class="lang-row clickable"
                                onClick={() => setLangFilter((prev) => (prev === lang.language ? "all" : lang.language))}
                              >
                                <div class="lang-row-head">
                                  <span class="lang-name">
                                    <i class="lang-swatch" style={{ background: languageColor(lang.language) }} />
                                    {lang.language}
                                  </span>
                                  <span class="card-path">
                                    {formatCount(lang.code_lines)} LOC · {formatCount(lang.files)} files · {formatBytes(lang.bytes)} ({lang.percent_code.toFixed(1)}%)
                                  </span>
                                </div>
                                <ResourceBar size="full" percent={lang.percent_code} color={languageColor(lang.language)} />
                              </div>
                            )}
                          </For>
                        </div>
                      </SurfaceCard>

                      <SurfaceCard
                        interactive={false}
                        title="Top Modules & Folders"
                        subtitle="Click any module to filter its files"
                        badges={<Badge>{rep().modules.length} clusters</Badge>}
                      >
                        <div class="lang-list">
                          <For each={rep().modules.slice(0, 8)}>
                            {(mod) => (
                              <div
                                class="lang-row clickable"
                                onClick={() => setFileQuery(mod.rel_path === "(root)" ? "" : mod.rel_path)}
                              >
                                <div class="lang-row-head">
                                  <span class="lang-name">{mod.name}</span>
                                  <span class="card-path">
                                    {mod.primary_language} · {formatCount(mod.files)} files · {formatCount(mod.code_lines)} LOC · {formatBytes(mod.bytes)}
                                  </span>
                                </div>
                                <ResourceBar
                                  size="full"
                                  percent={rep().source_bytes > 0 ? (mod.bytes / rep().source_bytes) * 100 : 0}
                                  color={languageColor(mod.primary_language)}
                                />
                              </div>
                            )}
                          </For>
                        </div>
                      </SurfaceCard>
                    </div>

                    <SurfaceCard
                      interactive={false}
                      class="files-table-card"
                      title={`Project Files (${formatCount(filteredFiles().length)}${rep().truncated_files ? "+" : ""})`}
                      subtitle="Click any file row to inspect or edit it in Ranway's Code Editor"
                      headerRight={
                        <div class="filter-group">
                          <select class="tb sm" value={langFilter()} onChange={(e) => setLangFilter(e.currentTarget.value)}>
                            <option value="all">All Languages</option>
                            <For each={rep().languages}>{(l) => <option value={l.language}>{l.language}</option>}</For>
                          </select>
                          <SearchInput placeholder="Search file path..." value={fileQuery()} onInput={setFileQuery} />
                        </div>
                      }
                    >
                      <div class="files-table-wrap">
                        <table class="files-table">
                          <thead>
                            <tr>
                              <th onClick={() => toggleSort("rel_path")}>File Path{sortArrow("rel_path")}</th>
                              <th>Language</th>
                              <For each={SORT_COLS.slice(1)}>
                                {(c) => (
                                  <th class="num" onClick={() => toggleSort(c.col)}>
                                    {c.label}{sortArrow(c.col)}
                                  </th>
                                )}
                              </For>
                            </tr>
                          </thead>
                          <tbody>
                            <For each={filteredFiles().slice(0, 400)}>
                              {(file) => (
                                <tr
                                  class="clickable-row"
                                  onClick={() => openFileInEditor(file.rel_path, 1)}
                                  title={`Click to open ${file.rel_path} in Code Editor`}
                                >
                                  <td class="mono-cell" title={file.rel_path}>{file.rel_path}</td>
                                  <td><Badge>{file.language}</Badge></td>
                                  <td class="num mono-cell">{file.is_binary ? "BIN" : formatCount(file.lines)}</td>
                                  <td class="num mono-cell">{file.is_binary ? "—" : formatCount(file.code_lines)}</td>
                                  <td class="num mono-cell" title={formatExactBytes(file.bytes)}>
                                    <strong>{formatBytes(file.bytes)}</strong>{" "}
                                    <span class="dim-bytes">({formatCount(file.bytes)} B)</span>
                                  </td>
                                  <td class="num mono-cell">{formatBytes(file.disk_bytes)}</td>
                                </tr>
                              )}
                            </For>
                          </tbody>
                        </table>
                        <Show when={filteredFiles().length > 400}>
                          <div class="table-footer-note">
                            Showing first 400 of {formatCount(filteredFiles().length)} matching files. Narrow with search or language filter to inspect specific paths.
                          </div>
                        </Show>
                      </div>
                    </SurfaceCard>
                  </Show>

                  <Show when={subTab() === "editor" && props.selectedProject}>
                    <CodeExplorerView
                      projectId={props.selectedProject!.id}
                      projectRoot={props.selectedProject!.root_path}
                      defaultIde={props.defaultIde}
                      inspection={rep()}
                      requestedFile={requestedEditorFile()}
                      initialSearchQuery={globalCodeQuery()}
                      onNotify={props.onNotify}
                    />
                  </Show>

                  <Show when={subTab() === "model3d"}>
                    <Architecture3DCanvas
                      inspection={rep()}
                      onOpenFile={openFileInEditor}
                      onFilterFilesByPrefix={(prefix) => {
                        setFileQuery(prefix === "(root)" ? "" : prefix);
                        setSubTab("files");
                      }}
                      onOpenApiForPrefix={(prefix) => {
                        setApiFilterQuery(prefix);
                        setSubTab("project_api");
                      }}
                    />
                  </Show>

                  <Show when={subTab() === "project_api"}>
                    <SwaggerApiExplorer
                      title={`${rep().project_name} — REST API`}
                      subtitle={`Auto-discovered endpoints & DTO schemas from controllers, routes, and OpenAPI specs inside ${rep().root_path}`}
                      endpoints={rep().api_endpoints}
                      defaultBaseUrl={detectedProjectApiBaseUrl()}
                      initialQuery={apiFilterQuery()}
                      onOpenSourceFile={openFileInEditor}
                      onNotify={props.onNotify}
                    />
                  </Show>
                </>
              )}
            </Show>
          </Show>
        </Show>
      </div>
    </div>
  );
}
