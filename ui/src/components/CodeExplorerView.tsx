import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import { api } from "../api";
import type { CodeSearchMatch, FileMetric, ProjectFileContent, ProjectInspection } from "../types";
import { formatBytes, formatCount, formatExactBytes, languageColor } from "../utils/format";
import { Badge, ChipTabs, EmptyState, SearchInput, SurfaceCard } from "./ui";
import { IconCheck, IconChevronDown, IconCode, IconCopy, IconFileCode, IconFolder, IconSearch } from "./Icons";

interface CodeExplorerViewProps {
  projectId: string;
  projectRoot: string;
  defaultIde: string;
  inspection: ProjectInspection;
  requestedFile: { path: string; line?: number; nonce: number } | null;
  initialSearchQuery?: string;
  onNotify: (msg: string, kind?: "ok" | "error") => void;
}

interface TreeNode {
  name: string;
  path: string;
  isDir: boolean;
  file?: FileMetric;
  children: TreeNode[];
}

const LINE_HEIGHT_PX = 19;
const VIRTUAL_OVERSCAN = 25;

const TOKEN_REGEX =
  /(\/\/.*$|#.*$|\/\*.*?\*\/|&quot;(?:\\.|[^&]|&(?!quot;))*&quot;|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|@[A-Za-z_][A-Za-z0-9_]*|\b(?:import|export|from|return|const|let|var|function|async|await|class|interface|type|public|private|protected|final|static|record|void|new|if|else|for|while|switch|case|try|catch|finally|throw|pub|fn|struct|enum|impl|match|use|def|extends|implements|package|true|false|null|undefined|SELECT|FROM|WHERE|CREATE|TABLE|INSERT|UPDATE|DELETE)\b|\b\d+(?:\.\d+)?\b)/g;

function buildFileTree(files: FileMetric[], query: string): TreeNode[] {
  const q = query.trim().toLowerCase();
  const root: TreeNode[] = [];
  const dirs = new Map<string, TreeNode>();

  const ensureDir = (dp: string): TreeNode => {
    const ex = dirs.get(dp);
    if (ex) return ex;
    const parts = dp.split("/");
    const node: TreeNode = { name: parts[parts.length - 1], path: dp, isDir: true, children: [] };
    dirs.set(dp, node);
    (parts.length === 1 ? root : ensureDir(parts.slice(0, -1).join("/")).children).push(node);
    return node;
  };

  for (const f of (q ? files.filter((x) => x.rel_path.toLowerCase().includes(q)) : files).slice(0, 1200)) {
    const parts = f.rel_path.split("/");
    const leaf: TreeNode = { name: parts[parts.length - 1], path: f.rel_path, isDir: false, file: f, children: [] };
    (parts.length === 1 ? root : ensureDir(parts.slice(0, -1).join("/")).children).push(leaf);
  }

  const sort = (nodes: TreeNode[]) => {
    nodes.sort((a, b) => (a.isDir !== b.isDir ? (a.isDir ? -1 : 1) : a.name.localeCompare(b.name)));
    for (const n of nodes) if (n.isDir) sort(n.children);
  };
  sort(root);
  return root;
}

const escapeHtml = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

function highlightLineHtml(line: string, lang: string, search: string): string {
  const escaped = escapeHtml(line);
  let html = escaped;
  if (!["markdown", "other", "text", "binary", "image", "media"].includes(lang.toLowerCase())) {
    const t = escaped.trimStart();
    if (t.startsWith("//") || t.startsWith("/*") || t.startsWith("*")) {
      html = `<span class="tok-cmt">${escaped}</span>`;
    } else {
      html = escaped.replace(TOKEN_REGEX, (tok) => {
        const cls = tok.startsWith("//") || tok.startsWith("#") || tok.startsWith("/*") ? "tok-cmt"
          : tok.startsWith('"') || tok.startsWith("'") || tok.startsWith("&quot;") ? "tok-str"
          : tok.startsWith("@") ? "tok-ann"
          : /^\d/.test(tok) ? "tok-num" : "tok-kw";
        return `<span class="${cls}">${tok}</span>`;
      });
    }
  }
  const q = search.trim();
  if (q.length >= 2) {
    try {
      const re = new RegExp(`(${escapeHtml(q).replace(/[.*+?^${}()|[\]\\]/g, "\\$&")})`, "gi");
      html = html.replace(/(<[^>]+>)|([^<]+)/g, (_m, tag, txt) => (tag ? tag : txt.replace(re, '<mark class="tok-mark">$1</mark>')));
    } catch {}
  }
  return html || "&nbsp;";
}

export function CodeExplorerView(props: CodeExplorerViewProps) {
  const [sidebarMode, setSidebarMode] = createSignal<"tree" | "search">("tree");
  const [treeQuery, setTreeQuery] = createSignal("");
  const [expandedDirs, setExpandedDirs] = createSignal<Set<string>>(new Set());
  const [contentQuery, setContentQuery] = createSignal(props.initialSearchQuery ?? "");
  const [searching, setSearching] = createSignal(false);
  const [searchMatches, setSearchMatches] = createSignal<CodeSearchMatch[]>([]);

  const [activePath, setActivePath] = createSignal<string | null>(null);
  const [targetLine, setTargetLine] = createSignal<number | null>(null);
  const [fileData, setFileData] = createSignal<ProjectFileContent | null>(null);
  const [loadingFile, setLoadingFile] = createSignal(false);
  const [editMode, setEditMode] = createSignal(false);
  const [draftText, setDraftText] = createSignal("");
  const [saving, setSaving] = createSignal(false);
  const [inFileQuery, setInFileQuery] = createSignal("");
  const [scrollTop, setScrollTop] = createSignal(0);
  const [viewHeight, setViewHeight] = createSignal(600);

  let codeScrollEl: HTMLDivElement | undefined;
  const isDirty = createMemo(() => editMode() && fileData() !== null && draftText() !== fileData()!.content);

  const scrollToLine = (line: number) => {
    if (!codeScrollEl) return;
    const targetTop = Math.max(0, (line - 1) * LINE_HEIGHT_PX - viewHeight() * 0.35);
    codeScrollEl.scrollTop = targetTop;
    setScrollTop(targetTop);
  };

  const openFile = async (relPath: string, line?: number) => {
    setActivePath(relPath);
    setTargetLine(line ?? null);
    setEditMode(false);
    setLoadingFile(true);
    try {
      const loaded = await api.readProjectFile(props.projectId, relPath);
      setFileData(loaded);
      setDraftText(loaded.content);
      const parts = relPath.split("/");
      if (parts.length > 1) {
        setExpandedDirs((prev) => {
          const next = new Set(prev);
          let acc = "";
          for (let i = 0; i < parts.length - 1; i++) { acc = acc ? `${acc}/${parts[i]}` : parts[i]; next.add(acc); }
          return next;
        });
      }
      requestAnimationFrame(() => {
        if (codeScrollEl) setViewHeight(codeScrollEl.clientHeight || 600);
        scrollToLine(line && line > 1 ? line : 1);
      });
    } catch (e) {
      props.onNotify(`Could not open ${relPath}: ${String(e)}`, "error");
    } finally {
      setLoadingFile(false);
    }
  };

  createEffect(() => { const req = props.requestedFile; if (req?.path) void openFile(req.path, req.line); });

  createEffect(() => {
    const files = props.inspection.files;
    if (!activePath() && !props.requestedFile && files.length > 0) {
      const pref = files.find((f) => !f.is_binary && !f.is_artifact && (f.name.toLowerCase() === "readme.md" || f.name === "package.json" || ["Java", "TypeScript", "TSX", "Rust"].includes(f.language)))
        ?? files.find((f) => !f.is_binary);
      if (pref) void openFile(pref.rel_path, 1);
    }
  });

  createEffect(() => {
    if (props.initialSearchQuery && props.initialSearchQuery.trim().length >= 2) {
      setSidebarMode("search");
      setContentQuery(props.initialSearchQuery);
      void runContentSearch(props.initialSearchQuery);
    }
  });

  const runContentSearch = async (q: string) => {
    if (q.trim().length < 2) { setSearchMatches([]); return; }
    setSearching(true);
    try { setSearchMatches(await api.searchProjectContent(props.projectId, q.trim(), 160)); }
    catch (e) { props.onNotify(`Search failed: ${String(e)}`, "error"); }
    finally { setSearching(false); }
  };

  const saveCurrentFile = async () => {
    const fd = fileData();
    if (!fd || fd.is_binary || fd.truncated) return;
    setSaving(true);
    try {
      const saved = await api.writeProjectFile(props.projectId, fd.rel_path, draftText());
      setFileData(saved); setDraftText(saved.content);
      props.onNotify(`Saved ${saved.rel_path}`, "ok");
    } catch (e) {
      props.onNotify(`Save failed: ${String(e)}`, "error");
    } finally {
      setSaving(false);
    }
  };

  const treeNodes = createMemo(() => buildFileTree(props.inspection.files, treeQuery()));
  const fileLines = createMemo(() => { const fd = fileData(); return fd && !fd.is_binary ? fd.content.split(/\r?\n/) : []; });

  // Virtualized visible window: keeps DOM <= ~85 nodes even for 20,000-line files!
  const virtualWindow = createMemo(() => {
    const lines = fileLines();
    const start = Math.max(0, Math.floor(scrollTop() / LINE_HEIGHT_PX) - VIRTUAL_OVERSCAN);
    const visibleCount = Math.ceil(viewHeight() / LINE_HEIGHT_PX) + VIRTUAL_OVERSCAN * 2;
    const end = Math.min(lines.length, start + visibleCount);
    return {
      totalHeight: lines.length * LINE_HEIGHT_PX + 16,
      offsetY: start * LINE_HEIGHT_PX,
      items: lines.slice(start, end).map((text, i) => ({ ln: start + i + 1, text })),
    };
  });

  const inFileMatchLines = createMemo(() => {
    const q = inFileQuery().trim().toLowerCase();
    if (q.length < 2) return [];
    const hits: number[] = [];
    fileLines().forEach((ln, idx) => { if (ln.toLowerCase().includes(q)) hits.push(idx + 1); });
    return hits;
  });

  const toggleDir = (dp: string) => setExpandedDirs((prev) => { const n = new Set(prev); n.has(dp) ? n.delete(dp) : n.add(dp); return n; });

  const renderTree = (nodes: TreeNode[], depth: number) => (
    <For each={nodes}>
      {(node) => {
        const open = () => treeQuery().trim().length > 0 || expandedDirs().has(node.path) || depth === 0;
        return (
          <Show
            when={node.isDir}
            fallback={
              <button type="button" class={`tree-row file ${activePath() === node.path ? "active" : ""}`} style={{ "padding-left": `${10 + depth * 13}px` }} title={node.path} onClick={() => void openFile(node.path, 1)}>
                <i class="lang-swatch" style={{ background: languageColor(node.file?.language ?? "Other") }} />
                <span class="tree-name">{node.name}</span>
                <span class="dim-bytes">{formatBytes(node.file?.bytes ?? 0)}</span>
              </button>
            }
          >
            <button type="button" class="tree-row dir" style={{ "padding-left": `${8 + depth * 13}px` }} onClick={() => toggleDir(node.path)}>
              <IconChevronDown class={`ui-icon sm tree-chev ${open() ? "open" : ""}`} />
              <IconFolder class="ui-icon sm" />
              <span class="tree-name">{node.name}</span>
              <span class="dim-bytes">{node.children.length}</span>
            </button>
            <Show when={open()}>{renderTree(node.children, depth + 1)}</Show>
          </Show>
        );
      }}
    </For>
  );

  return (
    <div class="code-explorer-layout">
      <aside class="code-sidebar">
        <div class="code-sidebar-head">
          <ChipTabs
            ariaLabel="Explorer mode"
            value={sidebarMode()}
            onChange={setSidebarMode}
            items={[
              { id: "tree", label: "Files", count: formatCount(props.inspection.files.length), icon: <IconFileCode class="ui-icon sm" /> },
              { id: "search", label: "Search Code", count: searchMatches().length || undefined, icon: <IconSearch class="ui-icon sm" /> },
            ]}
          />
        </div>

        <Show when={sidebarMode() === "tree"}>
          <div class="code-sidebar-search">
            <SearchInput style="width:100%" placeholder="Filter file tree..." value={treeQuery()} onInput={setTreeQuery} />
          </div>
          <div class="code-tree-scroll">{renderTree(treeNodes(), 0)}</div>
        </Show>

        <Show when={sidebarMode() === "search"}>
          <div class="code-sidebar-search">
            <SearchInput style="width:100%" placeholder="Grep inside all files (Enter)..." value={contentQuery()} onInput={setContentQuery} onEnter={() => void runContentSearch(contentQuery())} />
            <button type="button" class="tb sm pri" disabled={searching() || contentQuery().trim().length < 2} onClick={() => void runContentSearch(contentQuery())}>
              {searching() ? "..." : "Find"}
            </button>
          </div>
          <div class="code-tree-scroll">
            <Show
              when={searchMatches().length > 0}
              fallback={<p class="section-help" style="padding:12px">{searching() ? "Searching project source files in Rust..." : "Type any symbol, route, class, or string and press Enter to grep across all source files."}</p>}
            >
              <For each={searchMatches()}>
                {(m) => (
                  <button
                    type="button"
                    class={`search-hit-item ${activePath() === m.rel_path && targetLine() === m.line_number ? "active" : ""}`}
                    onClick={() => { setInFileQuery(contentQuery()); void openFile(m.rel_path, m.line_number); }}
                  >
                    <div class="search-hit-head"><span class="tree-name">{m.rel_path}</span><Badge>L{m.line_number}</Badge></div>
                    <div class="search-hit-snippet">{m.line_text}</div>
                  </button>
                )}
              </For>
            </Show>
          </div>
        </Show>
      </aside>

      <section class="code-editor-pane">
        <Show
          when={fileData()}
          fallback={<EmptyState style="margin:auto" kicker="CODE VIEWER & EDITOR" description={loadingFile() ? "Loading file..." : "Select any file from the tree, content search, 3D model, or Swagger API source links."} />}
        >
          {(fd) => (
            <>
              <div class="code-editor-head">
                <div class="code-breadcrumb" title={fd().rel_path}>
                  <i class="lang-swatch" style={{ background: languageColor(fd().language) }} />
                  <span class="mono-cell" style="max-width:none">
                    {fd().rel_path}<Show when={isDirty()}><span class="dirty-dot"> ●</span></Show>
                  </span>
                  <Badge tone="accent">{fd().language}</Badge>
                  <Badge>{fd().is_binary ? formatBytes(fd().bytes) : `${formatCount(fd().lines)} lines · ${formatCount(fd().code_lines)} LOC · ${formatBytes(fd().bytes)}`}</Badge>
                </div>

                <div class="card-actions">
                  <Show when={!fd().is_binary}>
                    <SearchInput
                      style="width:135px"
                      placeholder="Find in file..."
                      value={inFileQuery()}
                      hint={inFileMatchLines().length > 0 ? String(inFileMatchLines().length) : undefined}
                      onInput={setInFileQuery}
                      onEnter={() => { if (inFileMatchLines().length > 0) { setTargetLine(inFileMatchLines()[0]); scrollToLine(inFileMatchLines()[0]); } }}
                    />
                    <button type="button" class={`chip ${editMode() ? "on" : ""}`} disabled={fd().truncated} title={fd().truncated ? "Files >1 MB are read-only preview" : "Toggle Edit Mode"} onClick={() => setEditMode((v) => !v)}>
                      {editMode() ? "Editing" : "Edit"}
                    </button>
                    <Show when={editMode()}>
                      <button type="button" class="tb sm pri" disabled={!isDirty() || saving()} onClick={() => void saveCurrentFile()}>
                        <IconCheck class="ui-icon sm" />{saving() ? "Saving..." : "Save"}
                      </button>
                    </Show>
                    <button type="button" class="tb sm g" title="Copy file contents" onClick={() => { navigator.clipboard.writeText(editMode() ? draftText() : fd().content); props.onNotify("Copied file contents", "ok"); }}>
                      <IconCopy class="ui-icon sm" />
                    </button>
                  </Show>
                  <button type="button" class="tb sm" title="Open in external IDE" onClick={() => void api.openPathTarget(`${props.projectRoot}\\${fd().rel_path.replace(/\//g, "\\")}`, props.defaultIde)}>
                    <IconCode class="ui-icon sm" />IDE
                  </button>
                </div>
              </div>

              <div
                class="code-editor-body"
                ref={codeScrollEl}
                onScroll={(e) => {
                  setScrollTop(e.currentTarget.scrollTop);
                  if (e.currentTarget.clientHeight) setViewHeight(e.currentTarget.clientHeight);
                }}
              >
                <Show when={fd().is_image && fd().data_uri}>
                  <div class="image-preview-stage">
                    <img src={fd().data_uri!} alt={fd().name} />
                    <div class="card-path">{fd().rel_path} · {formatBytes(fd().bytes)} ({formatExactBytes(fd().bytes)}) · Disk {formatBytes(fd().disk_bytes)}</div>
                  </div>
                </Show>

                <Show when={fd().is_binary && !fd().is_image}>
                  <div style="padding:20px;max-width:460px;margin:24px auto">
                    <SurfaceCard interactive={false} title={fd().name} subtitle={fd().rel_path} badges={<Badge>{fd().language}</Badge>}>
                      <dl class="kv-table">
                        <dt>Exact Size</dt><dd>{formatBytes(fd().bytes)} ({formatExactBytes(fd().bytes)})</dd>
                        <dt>Disk Space</dt><dd>{formatBytes(fd().disk_bytes)}</dd>
                      </dl>
                    </SurfaceCard>
                  </div>
                </Show>

                <Show when={!fd().is_binary && !editMode()}>
                  <div style={{ height: `${virtualWindow().totalHeight}px`, position: "relative" }}>
                    <div class="code-lines" style={{ transform: `translateY(${virtualWindow().offsetY}px)` }}>
                      <For each={virtualWindow().items}>
                        {(row) => (
                          <div data-line={row.ln} class={`code-line ${targetLine() === row.ln ? "target-line" : ""}`} onClick={() => setTargetLine(row.ln)}>
                            <span class="code-gutter">{row.ln}</span>
                            <span class="code-text" innerHTML={highlightLineHtml(row.text, fd().language, inFileQuery())} />
                          </div>
                        )}
                      </For>
                    </div>
                  </div>
                  <Show when={fd().truncated}>
                    <div class="table-footer-note">File exceeds 1 MB — showing first 1 MB preview (read-only). Open in IDE for full editing.</div>
                  </Show>
                </Show>

                <Show when={!fd().is_binary && editMode()}>
                  <textarea
                    class="code-edit-textarea"
                    spellcheck={false}
                    value={draftText()}
                    onInput={(e) => setDraftText(e.currentTarget.value)}
                    onKeyDown={(e) => { if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") { e.preventDefault(); void saveCurrentFile(); } }}
                  />
                </Show>
              </div>
            </>
          )}
        </Show>
      </section>
    </div>
  );
}
