import { createMemo, For, Show } from "solid-js";
import type { DatabaseRuntimeState, Project, ProjectCategory, ServiceRuntimeState } from "../types";
import {
  IconCube,
  IconDividers,
  IconFolder,
  IconGlobe,
  IconGrid,
  IconList,
  IconPlay,
  IconPlus,
  IconRefresh,
  IconStar,
  IconStop,
  IconTerminal,
} from "./Icons";
import { Badge, ChipTabs, EmptyState, SearchInput, SurfaceCard } from "./ui";

export type StatusFilter = "all" | "running" | "favorites";

interface ProjectCatalogProps {
  projects: Project[];
  search: string;
  onSearchChange: (v: string) => void;
  searchInputRef?: (el: HTMLInputElement) => void;
  selectedProjectId: string | null;
  serviceStates: Map<string, ServiceRuntimeState>;
  dbStates: Map<string, DatabaseRuntimeState>;
  statusFilter: StatusFilter;
  categoryFilter: ProjectCategory | "all";
  viewMode: "grid" | "list";
  layoutMode: "lines" | "cards";
  consoleOpen: boolean;
  inspectorEnabled: boolean;
  busyProjectIds: Set<string>;
  onSelectProject: (id: string) => void;
  onInspectProject: (id: string) => void;
  onStatusFilter: (f: StatusFilter) => void;
  onCategoryFilter: (c: ProjectCategory | "all") => void;
  onViewMode: (v: "grid" | "list") => void;
  onToggleLayout: () => void;
  onToggleConsole: () => void;
  onStartProject: (id: string) => void;
  onStopProject: (id: string) => void;
  onRestartProject: (id: string) => void;
  onToggleFavorite: (project: Project) => void;
  onOpenUrl: (url: string) => void;
  onOpenFolder: (path: string) => void;
  onOpenLinkModal: (tab: "single" | "scan") => void;
}

const CATEGORIES: Array<{ id: ProjectCategory | "all"; label: string }> = [
  { id: "all", label: "All Types" },
  { id: "static", label: "Static" },
  { id: "web", label: "Web" },
  { id: "fullstack", label: "Full-Stack" },
  { id: "monorepo", label: "Monorepo" },
  { id: "rust", label: "Rust" },
  { id: "java", label: "Java" },
  { id: "python", label: "Python" },
];

const EMPTY_SUMMARY = {
  isRunning: false,
  hasExternal: false,
  runningCount: 0,
  hasError: false,
  ramMb: 0,
  cpuPct: "0.0",
  vramMb: 0,
  urls: [] as Array<{ label: string; url: string }>,
};

export function ProjectCatalog(props: ProjectCatalogProps) {
  // Single memoized pass over all projects per runtime snapshot (replaces 180+ redundant loops/tick)
  const summaryMap = createMemo(() => {
    const map = new Map<string, typeof EMPTY_SUMMARY>();
    const sStates = props.serviceStates;
    const dStates = props.dbStates;
    for (const project of props.projects) {
      let runningCount = 0;
      let externalCount = 0;
      let errorCount = 0;
      let ramMb = 0;
      let cpuPct = 0;
      let vramMb = 0;
      const urls: Array<{ label: string; url: string }> = [];

      for (const svc of project.services) {
        const st = sStates.get(svc.id);
        if (!st) continue;
        if (st.status === "running" || st.status === "starting") {
          runningCount++;
          if (st.external) externalCount++;
          ramMb += st.memory_mb;
          cpuPct += st.cpu_percent;
          vramMb += st.gpu_memory_mb ?? 0;
          if (st.url) urls.push({ label: st.resolved_port ? `:${st.resolved_port}` : svc.name, url: st.url });
        } else if (st.status === "error") {
          errorCount++;
        }
      }
      for (const db of project.databases) {
        const dst = dStates.get(db.id);
        if (dst?.status === "running") {
          ramMb += dst.memory_mb;
          cpuPct += dst.cpu_percent;
        }
      }
      map.set(project.id, {
        isRunning: runningCount > 0,
        hasExternal: externalCount > 0,
        runningCount,
        hasError: errorCount > 0,
        ramMb: Math.round(ramMb),
        cpuPct: cpuPct.toFixed(1),
        vramMb: Math.round(vramMb),
        urls,
      });
    }
    return map;
  });

  const summarize = (project: Project) => summaryMap().get(project.id) ?? EMPTY_SUMMARY;

  const runningTotal = createMemo(() => {
    let n = 0;
    for (const s of summaryMap().values()) if (s.isRunning) n++;
    return n;
  });

  return (
    <div class="workspace-view">
      <div class="viewport-bar">
        <div class="filter-group">
          <ChipTabs
            ariaLabel="Project status filter"
            value={props.statusFilter}
            onChange={props.onStatusFilter}
            items={[
              { id: "all", label: "All", count: props.projects.length },
              { id: "running", label: "Running", count: runningTotal() },
              { id: "favorites", label: "Pinned" },
            ]}
          />

          <select
            class="tb sm"
            aria-label="Filter by stack"
            value={props.categoryFilter}
            onChange={(e) => props.onCategoryFilter(e.currentTarget.value as ProjectCategory | "all")}
          >
            <For each={CATEGORIES}>{(c) => <option value={c.id}>{c.label}</option>}</For>
          </select>

          <SearchInput
            placeholder="Filter projects..."
            value={props.search}
            onInput={props.onSearchChange}
            inputRef={props.searchInputRef}
            hint="Ctrl+K"
            title="Filter projects (Ctrl+K)"
          />
        </div>

        <div class="filter-group">
          <button
            type="button"
            class={`tb sm icon-only ${props.viewMode === "grid" ? "pri" : "g"}`}
            title="Grid view"
            onClick={() => props.onViewMode("grid")}
          >
            <IconGrid class="ui-icon sm" />
          </button>
          <button
            type="button"
            class={`tb sm icon-only ${props.viewMode === "list" ? "pri" : "g"}`}
            title="List view"
            onClick={() => props.onViewMode("list")}
          >
            <IconList class="ui-icon sm" />
          </button>
          <button
            type="button"
            class="tb sm g"
            title="Toggle Compact / Airy container margins"
            onClick={props.onToggleLayout}
          >
            <IconDividers class="ui-icon sm" />
            {props.layoutMode === "lines" ? "Compact" : "Airy"}
          </button>
          <button
            type="button"
            class={`tb sm ${props.consoleOpen ? "pri" : "g"}`}
            onClick={props.onToggleConsole}
          >
            <IconTerminal class="ui-icon sm" />
            Console
          </button>
        </div>
      </div>

      <div class="catalog-scroll flush-grid">
        <Show
          when={props.projects.length > 0}
          fallback={
            <EmptyState
              kicker="READY TO LINK"
              title="No projects linked yet"
              description="Link individual project folders or scan a directory (Desktop, D:\Projects, E:\) to auto-detect Static HTML, Next.js, Vite, Angular, Rust, Java, Python, and Databases."
            >
              <div class="empty-actions">
                <button type="button" class="tb pri" onClick={() => props.onOpenLinkModal("single")}>
                  <IconPlus class="ui-icon sm" />
                  Link Project Folder
                </button>
                <button type="button" class="tb" onClick={() => props.onOpenLinkModal("scan")}>
                  <IconFolder class="ui-icon sm" />
                  Scan PC Directory
                </button>
              </div>
              <p style="font:11.5px var(--mono);color:var(--mu);margin-top:4px;opacity:0.8">
                Tip: You can also drag &amp; drop any project folder directly onto this window.
              </p>
            </EmptyState>
          }
        >
          <Show
            when={props.viewMode === "grid"}
            fallback={
              <div class="projects-list">
                <For each={props.projects}>
                  {(proj) => {
                    const sum = () => summarize(proj);
                    const busy = () => props.busyProjectIds.has(proj.id);
                    return (
                      <div
                        class={`project-row ${props.selectedProjectId === proj.id ? "selected" : ""}`}
                        onClick={() => props.onSelectProject(proj.id)}
                      >
                        <span class={`status-dot ${sum().isRunning ? "running" : sum().hasError ? "error" : ""}`} />
                        <div style="min-width:0">
                          <div class="card-name">{proj.name}</div>
                          <div class="card-path">{proj.root_path}</div>
                        </div>
                        <div class="badge-row">
                          <Badge tone="accent">{proj.category}</Badge>
                          <Badge>{proj.services.length} svc</Badge>
                          <Show when={proj.databases.length > 0}>
                            <Badge>{proj.databases.length} db</Badge>
                          </Show>
                        </div>
                        <div class="card-metrics">
                          {sum().isRunning ? `${sum().ramMb} MB · ${sum().cpuPct}%` : "Idle"}
                        </div>
                        <div class="card-actions" onClick={(e) => e.stopPropagation()}>
                          <Show when={props.inspectorEnabled}>
                            <button
                              type="button"
                              class="tb sm icon-only g"
                              title="Deep Inspect: Files, Bytes, LOC, 3D Model & REST API"
                              onClick={() => props.onInspectProject(proj.id)}
                            >
                              <IconCube class="ui-icon sm" />
                            </button>
                          </Show>
                          <Show
                            when={sum().isRunning}
                            fallback={
                              <button type="button" class="tb sm pri" disabled={busy()} onClick={() => props.onStartProject(proj.id)}>
                                <IconPlay class="ui-icon sm" />
                                Start
                              </button>
                            }
                          >
                            <Show when={sum().urls[0]}>
                              {(u) => (
                                <button type="button" class="tb sm" onClick={() => props.onOpenUrl(u().url)}>
                                  <IconGlobe class="ui-icon sm" />
                                  {u().label}
                                </button>
                              )}
                            </Show>
                            <button type="button" class="tb sm danger-solid" disabled={busy()} onClick={() => props.onStopProject(proj.id)}>
                              <IconStop class="ui-icon sm" />
                              Stop
                            </button>
                          </Show>
                        </div>
                      </div>
                    );
                  }}
                </For>
              </div>
            }
          >
            <div class="projects-grid">
              <For each={props.projects}>
                {(proj) => {
                  const sum = () => summarize(proj);
                  const busy = () => props.busyProjectIds.has(proj.id);
                  return (
                    <SurfaceCard
                      selected={props.selectedProjectId === proj.id}
                      active={sum().isRunning}
                      status={sum().isRunning ? "running" : sum().hasError ? "error" : "idle"}
                      title={proj.name}
                      subtitle={proj.root_path}
                      onClick={() => props.onSelectProject(proj.id)}
                      headerRight={
                        <button
                          type="button"
                          class="tb sm icon-only g"
                          title={proj.favorite ? "Unpin project" : "Pin project"}
                          onClick={(e) => {
                            e.stopPropagation();
                            props.onToggleFavorite(proj);
                          }}
                        >
                          <IconStar class="ui-icon sm" filled={proj.favorite} />
                        </button>
                      }
                      badges={
                        <>
                          <Badge tone="accent">{proj.category}</Badge>
                          <Show when={sum().hasExternal}>
                            <Badge tone="ext" title="Detected running externally (launched outside Ranway)">EXT</Badge>
                          </Show>
                          <For
                            each={proj.tags
                              .filter(
                                (t) =>
                                  t.toLowerCase() !== proj.category.toLowerCase() &&
                                  !proj.databases.some((d) => d.engine.toLowerCase() === t.toLowerCase())
                              )
                              .slice(0, 4)}
                          >
                            {(tag) => <Badge>{tag}</Badge>}
                          </For>
                          <Show when={proj.databases.length > 0}>
                            <Badge>DB: {Array.from(new Set(proj.databases.map((d) => d.engine))).join(", ")}</Badge>
                          </Show>
                        </>
                      }
                      footerLeft={
                        sum().isRunning
                          ? `${sum().runningCount}/${proj.services.length} up · ${sum().ramMb} MB · ${sum().cpuPct}%${sum().vramMb > 0 ? ` · ${sum().vramMb}M GPU` : ""}`
                          : `${proj.services.length} service(s) · Idle`
                      }
                      footerRight={
                        <>
                          <Show when={props.inspectorEnabled}>
                            <button
                              type="button"
                              class="tb sm icon-only g"
                              title="Deep Inspect: Files, Bytes, LOC, 3D Model & REST API"
                              onClick={() => props.onInspectProject(proj.id)}
                            >
                              <IconCube class="ui-icon sm" />
                            </button>
                          </Show>
                          <button
                            type="button"
                            class="tb sm icon-only g"
                            title="Open folder in Explorer"
                            onClick={() => props.onOpenFolder(proj.root_path)}
                          >
                            <IconFolder class="ui-icon sm" />
                          </button>
                          <Show
                            when={sum().isRunning}
                            fallback={
                              <button type="button" class="tb sm pri" disabled={busy()} onClick={() => props.onStartProject(proj.id)}>
                                <IconPlay class="ui-icon sm" />
                                {busy() ? "Starting..." : "Start"}
                              </button>
                            }
                          >
                            <button
                              type="button"
                              class="tb sm icon-only"
                              title="Restart stack"
                              disabled={busy()}
                              onClick={() => props.onRestartProject(proj.id)}
                            >
                              <IconRefresh class="ui-icon sm" />
                            </button>
                            <button type="button" class="tb sm danger-solid" disabled={busy()} onClick={() => props.onStopProject(proj.id)}>
                              <IconStop class="ui-icon sm" />
                              Stop
                            </button>
                          </Show>
                        </>
                      }
                    >
                      <Show when={sum().urls.length > 0}>
                        <div class="card-urls" onClick={(e) => e.stopPropagation()}>
                          <For each={sum().urls}>
                            {(item) => (
                              <button type="button" class="url-pill" onClick={() => props.onOpenUrl(item.url)}>
                                <IconGlobe class="ui-icon sm" />
                                localhost{item.label}
                              </button>
                            )}
                          </For>
                        </div>
                      </Show>
                    </SurfaceCard>
                  );
                }}
              </For>
            </div>
          </Show>
        </Show>
      </div>
    </div>
  );
}
