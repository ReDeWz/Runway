import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import { api } from "../api";
import type { ApiEndpoint, ApiProbeResponse } from "../types";
import { IconChevronDown, IconCopy, IconFileCode, IconSend } from "./Icons";
import { Badge, type BadgeTone, ChipTabs, EmptyState, FieldInput, httpMethodTone, SearchInput } from "./ui";

interface SwaggerApiExplorerProps {
  title: string;
  subtitle?: string;
  endpoints: ApiEndpoint[];
  defaultBaseUrl: string;
  projectIdHint?: string;
  initialQuery?: string;
  onOpenSourceFile?: (relPath: string, line: number) => void;
  onNotify: (msg: string, kind?: "ok" | "error") => void;
}

type MethodFilter = "ALL" | "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
type BodyPresetMode = "literal" | "empty" | "blank";

const METHODS: MethodFilter[] = ["ALL", "GET", "POST", "PUT", "PATCH", "DELETE"];
const BODY_MODES: { id: BodyPresetMode; label: string }[] = [
  { id: "literal", label: "Literal Example" },
  { id: "empty", label: "Empty Fields" },
  { id: "blank", label: "Blank {}" },
];

function formatResponseBody(res: ApiProbeResponse): string {
  const trimmed = res.body.trim();
  if (res.content_type.includes("json") || trimmed.startsWith("{") || trimmed.startsWith("[")) {
    try { return JSON.stringify(JSON.parse(res.body), null, 2); } catch {}
  }
  return res.body;
}

function ResponsePanel(props: {
  tone: BadgeTone;
  badgeText: string;
  metaText: string;
  copyLabel: string;
  body: string;
  onCopy: () => void;
}) {
  return (
    <div class="swagger-response">
      <div class="swagger-response-head">
        <Badge tone={props.tone}>{props.badgeText}</Badge>
        <span class="card-path">{props.metaText}</span>
        <button type="button" class="tb sm g" onClick={props.onCopy}>
          <IconCopy class="ui-icon sm" />
          {props.copyLabel}
        </button>
      </div>
      <pre class="swagger-pre">{props.body}</pre>
    </div>
  );
}

export function SwaggerApiExplorer(props: SwaggerApiExplorerProps) {
  const [baseUrl, setBaseUrl] = createSignal(props.defaultBaseUrl);
  const [query, setQuery] = createSignal(props.initialQuery ?? "");
  const [methodFilter, setMethodFilter] = createSignal<MethodFilter>("ALL");
  const [expandedId, setExpandedId] = createSignal<string | null>(null);
  const [paramValues, setParamValues] = createSignal<Record<string, Record<string, string>>>({});
  const [queryParamValues, setQueryParamValues] = createSignal<Record<string, Record<string, string>>>({});
  const [bodyMode, setBodyMode] = createSignal<Record<string, BodyPresetMode>>({});
  const [bodyValues, setBodyValues] = createSignal<Record<string, string>>({});
  const [probingId, setProbingId] = createSignal<string | null>(null);
  const [responses, setResponses] = createSignal<Record<string, ApiProbeResponse>>({});

  createEffect(() => { if (props.defaultBaseUrl) setBaseUrl(props.defaultBaseUrl); });
  createEffect(() => { if (props.initialQuery !== undefined) setQuery(props.initialQuery); });

  const filtered = createMemo(() => {
    const q = query().trim().toLowerCase();
    const mf = methodFilter();
    return props.endpoints.filter((ep) => {
      if (mf !== "ALL" && ep.method.toUpperCase() !== mf) return false;
      return !q || `${ep.method} ${ep.path} ${ep.group} ${ep.summary} ${ep.framework} ${ep.source_file} ${ep.request_dto ?? ""}`
        .toLowerCase()
        .includes(q);
    });
  });

  const grouped = createMemo(() => {
    const map = new Map<string, ApiEndpoint[]>();
    for (const ep of filtered()) {
      const list = map.get(ep.group) ?? [];
      list.push(ep);
      map.set(ep.group, list);
    }
    return Array.from(map.entries());
  });

  const methodCount = (m: MethodFilter) =>
    m === "ALL" ? props.endpoints.length : props.endpoints.filter((e) => e.method.toUpperCase() === m).length;

  const getParamVal = (ep: ApiEndpoint, param: string) =>
    paramValues()[ep.id]?.[param] ?? (param === "id" && props.projectIdHint ? props.projectIdHint : "");

  const setNested = (
    setter: typeof setParamValues,
    epId: string,
    key: string,
    val: string
  ) => setter((prev) => ({ ...prev, [epId]: { ...(prev[epId] ?? {}), [key]: val } }));

  const presetBody = (ep: ApiEndpoint, mode: BodyPresetMode) =>
    mode === "blank" ? "{\n  \n}" : mode === "empty" ? ep.empty_body ?? "{\n  \n}" : ep.sample_body ?? ep.empty_body ?? "{\n  \n}";

  const getBodyMode = (epId: string): BodyPresetMode => bodyMode()[epId] ?? "literal";
  const getActiveBodyText = (ep: ApiEndpoint) => bodyValues()[ep.id] ?? presetBody(ep, getBodyMode(ep.id));

  const switchBodyPreset = (ep: ApiEndpoint, nextMode: BodyPresetMode) => {
    setBodyMode((prev) => ({ ...prev, [ep.id]: nextMode }));
    setBodyValues((prev) => ({ ...prev, [ep.id]: presetBody(ep, nextMode) }));
  };

  const resolveUrl = (ep: ApiEndpoint) => {
    let resolvedPath = ep.path;
    for (const p of ep.path_params) {
      const val = getParamVal(ep, p).trim();
      if (val) {
        const enc = encodeURIComponent(val);
        resolvedPath = resolvedPath.replace(`{${p}}`, enc).replace(`:${p}`, enc);
      }
    }
    const base = baseUrl().trim().replace(/\/+$/, "");
    let full = `${base}${resolvedPath.startsWith("/") ? resolvedPath : `/${resolvedPath}`}`;
    const qParts = (ep.query_params ?? [])
      .map((qp) => [qp, (queryParamValues()[ep.id]?.[qp] ?? "").trim()] as const)
      .filter(([, v]) => v.length > 0)
      .map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`);
    if (qParts.length > 0) full += `?${qParts.join("&")}`;
    return full;
  };

  const execute = async (ep: ApiEndpoint) => {
    const url = resolveUrl(ep);
    setProbingId(ep.id);
    try {
      const isWrite = ["POST", "PUT", "PATCH"].includes(ep.method.toUpperCase());
      const rawBody = isWrite ? getActiveBodyText(ep) : "";
      const res = await api.probeApi({
        method: ep.method.toUpperCase(),
        url,
        headers: { Accept: "application/json" },
        body: rawBody.trim() ? rawBody : null,
      });
      setResponses((prev) => ({ ...prev, [ep.id]: res }));
    } catch (e) {
      setResponses((prev) => ({
        ...prev,
        [ep.id]: {
          status: 0,
          status_text: "Connection Failed",
          duration_ms: 0,
          headers: {},
          body: String(e),
          content_type: "text/plain",
        },
      }));
    } finally {
      setProbingId(null);
    }
  };

  const copyText = (text: string, msg: string) => {
    void navigator.clipboard.writeText(text);
    props.onNotify(msg, "ok");
  };

  return (
    <div class="swagger-wrap">
      <div class="swagger-header">
        <div>
          <div class="swagger-title-row">
            <h3>{props.title}</h3>
            <Badge tone="accent">{props.endpoints.length} endpoints</Badge>
          </div>
          <Show when={props.subtitle}>
            <div class="card-path">{props.subtitle}</div>
          </Show>
        </div>

        <div class="swagger-base-field">
          <label>BASE URL</label>
          <input
            type="text"
            value={baseUrl()}
            onInput={(e) => setBaseUrl(e.currentTarget.value)}
            placeholder="http://127.0.0.1:8080"
          />
        </div>
      </div>

      <div class="swagger-controls">
        <ChipTabs
          ariaLabel="Filter endpoints by HTTP method"
          value={methodFilter()}
          onChange={setMethodFilter}
          items={METHODS.map((m) => ({ id: m, label: m === "ALL" ? "All" : m, count: methodCount(m) }))}
        />
        <SearchInput placeholder="Search path, controller, DTO, or file..." value={query()} onInput={setQuery} />
      </div>

      <Show
        when={grouped().length > 0}
        fallback={
          <EmptyState
            style="margin:24px auto"
            kicker="NO REST ENDPOINTS FOUND"
            description="Ranway scans OpenAPI/Swagger specs, Java/Kotlin Spring Boot controllers, Next.js API routes, NestJS, Express, FastAPI, Flask, and Rust Axum/Actix automatically."
          />
        }
      >
        <div class="swagger-groups">
          <For each={grouped()}>
            {([group, eps]) => (
              <section class="swagger-group">
                <div class="swagger-group-head">
                  <span class="swagger-group-name">{group}</span>
                  <span class="card-path">{eps.length} operation(s)</span>
                </div>

                <div class="swagger-list">
                  <For each={eps}>
                    {(ep) => {
                      const isOpen = () => expandedId() === ep.id;
                      const resp = () => responses()[ep.id];
                      const busy = () => probingId() === ep.id;
                      const isWrite = ["POST", "PUT", "PATCH"].includes(ep.method.toUpperCase());

                      return (
                        <div class={`swagger-op method-${ep.method.toLowerCase()} ${isOpen() ? "open" : ""}`}>
                          <button
                            type="button"
                            class="swagger-op-head"
                            onClick={() => setExpandedId((prev) => (prev === ep.id ? null : ep.id))}
                          >
                            <Badge tone={httpMethodTone(ep.method)} class="swagger-method-pill">{ep.method}</Badge>
                            <span class="swagger-path">{ep.path}</span>
                            <span class="swagger-summary">{ep.summary}</span>
                            <Show when={ep.request_dto}>{(dto) => <Badge tone="accent">{dto()}</Badge>}</Show>
                            <Badge>{ep.framework}</Badge>
                            <IconChevronDown class={`ui-icon sm swagger-chev ${isOpen() ? "open" : ""}`} />
                          </button>

                          <Show when={isOpen()}>
                            <div class="swagger-op-body">
                              <div class="swagger-meta-bar">
                                <div class="card-actions">
                                  <span class="card-path">Source: {ep.source_file}:{ep.source_line}</span>
                                  <Show when={props.onOpenSourceFile}>
                                    <button
                                      type="button"
                                      class="tb sm g"
                                      onClick={() => props.onOpenSourceFile?.(ep.source_file, ep.source_line)}
                                    >
                                      <IconFileCode class="ui-icon sm" />
                                      Open Source
                                    </button>
                                  </Show>
                                </div>
                                <span class="card-path">Target: {resolveUrl(ep)}</span>
                              </div>

                              <Show when={ep.path_params.length > 0 || (ep.query_params?.length ?? 0) > 0}>
                                <div class="field-grid" style="margin-bottom:8px">
                                  <For each={ep.path_params}>
                                    {(param) => (
                                      <FieldInput
                                        label={`Path Param: {${param}}`}
                                        placeholder={`Value for ${param}`}
                                        value={getParamVal(ep, param)}
                                        onInput={(v) => setNested(setParamValues, ep.id, param, v)}
                                      />
                                    )}
                                  </For>
                                  <For each={ep.query_params ?? []}>
                                    {(qp) => (
                                      <FieldInput
                                        label={`Query Param: ?${qp}=`}
                                        placeholder={`Optional ${qp}`}
                                        value={queryParamValues()[ep.id]?.[qp] ?? ""}
                                        onInput={(v) => setNested(setQueryParamValues, ep.id, qp, v)}
                                      />
                                    )}
                                  </For>
                                </div>
                              </Show>

                              <Show when={isWrite}>
                                <div class="field full" style="margin-bottom:8px">
                                  <div class="swagger-body-head">
                                    <label>
                                      Request Body (JSON)
                                      <Show when={ep.request_dto}>{(dto) => ` · ${dto()}`}</Show>
                                    </label>
                                    <ChipTabs
                                      ariaLabel="Request body template mode"
                                      value={getBodyMode(ep.id)}
                                      onChange={(m) => switchBodyPreset(ep, m)}
                                      items={BODY_MODES}
                                    />
                                  </div>
                                  <textarea
                                    class="swagger-textarea"
                                    rows={Math.min(14, Math.max(4, getActiveBodyText(ep).split("\n").length + 1))}
                                    value={getActiveBodyText(ep)}
                                    onInput={(e) => setBodyValues((prev) => ({ ...prev, [ep.id]: e.currentTarget.value }))}
                                  />
                                </div>
                              </Show>

                              <div class="card-actions" style="margin-bottom:8px">
                                <button type="button" class="tb sm pri" disabled={busy()} onClick={() => void execute(ep)}>
                                  <IconSend class="ui-icon sm" />
                                  {busy() ? "Executing..." : "Execute"}
                                </button>
                                <button
                                  type="button"
                                  class="tb sm"
                                  onClick={() => {
                                    const bodyFlag = isWrite && getActiveBodyText(ep).trim()
                                      ? ` -H "Content-Type: application/json" -d '${getActiveBodyText(ep).replace(/\n/g, " ")}'`
                                      : "";
                                    copyText(`curl -X ${ep.method} "${resolveUrl(ep)}"${bodyFlag}`, "Copied cURL command to clipboard");
                                  }}
                                >
                                  <IconCopy class="ui-icon sm" />
                                  Copy cURL
                                </button>
                              </div>

                              <Show
                                when={resp()}
                                fallback={
                                  <Show when={ep.sample_response}>
                                    {(sr) => (
                                      <ResponsePanel
                                        tone="accent"
                                        badgeText="EXAMPLE RESPONSE · 200 OK"
                                        metaText="application/json (schema preview)"
                                        copyLabel="Copy Example"
                                        body={sr()}
                                        onCopy={() => copyText(sr(), "Copied example response JSON")}
                                      />
                                    )}
                                  </Show>
                                }
                              >
                                {(r) => {
                                  const body = () => formatResponseBody(r());
                                  return (
                                    <ResponsePanel
                                      tone={r().status >= 200 && r().status < 300 ? "running" : "error"}
                                      badgeText={`${r().status || "ERR"} ${r().status_text}`}
                                      metaText={`${r().duration_ms} ms · ${r().content_type}`}
                                      copyLabel="Copy JSON"
                                      body={body()}
                                      onCopy={() => copyText(body(), "Copied response body")}
                                    />
                                  );
                                }}
                              </Show>
                            </div>
                          </Show>
                        </div>
                      );
                    }}
                  </For>
                </div>
              </section>
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}
