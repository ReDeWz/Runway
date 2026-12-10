import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import type { LogEntry, Project } from "../types";
import { IconClose, IconTrash } from "./Icons";
import { ChipTabs, type ChipTabItem, SearchInput } from "./ui";

const MAX_RENDERED_LINES = 350;

export function LogConsole(props: {
  project: Project | null;
  logs: LogEntry[];
  activeServiceId: string;
  onSelectService: (id: string) => void;
  onClear: (serviceId: string) => void;
  onClose: () => void;
}) {
  const [filterText, setFilterText] = createSignal("");
  const [onlyErrors, setOnlyErrors] = createSignal(false);
  const [autoScroll, setAutoScroll] = createSignal(true);
  let scrollRef: HTMLDivElement | undefined;

  const serviceTabs = createMemo<ChipTabItem[]>(() => [
    { id: "all", label: "All" },
    ...(props.project?.services.map((s) => ({ id: s.id, label: s.name })) ?? []),
  ]);

  const filteredLogs = createMemo(() => {
    const q = filterText().trim().toLowerCase();
    const errs = onlyErrors();
    const sid = props.activeServiceId;
    const matched = props.logs.filter(
      (l) => (sid === "all" || l.service_id === sid) && (!errs || l.stream === "stderr") && (!q || l.line.toLowerCase().includes(q))
    );
    return matched.length > MAX_RENDERED_LINES ? matched.slice(matched.length - MAX_RENDERED_LINES) : matched;
  });

  createEffect(() => {
    if (autoScroll() && scrollRef && filteredLogs().length > 0) {
      scrollRef.scrollTop = scrollRef.scrollHeight;
    }
  });

  return (
    <section class="console-drawer" aria-label="Live Console">
      <div class="console-head">
        <span class="studio-kicker" style="font-size:10.5px">LOGS</span>
        <ChipTabs
          class="console-tabs"
          ariaLabel="Console service tabs"
          value={props.activeServiceId}
          onChange={props.onSelectService}
          items={serviceTabs()}
        />
        <SearchInput
          style="width:150px;height:24px;flex:none"
          placeholder="Filter logs..."
          value={filterText()}
          onInput={setFilterText}
        />
        <button type="button" class={`chip ${onlyErrors() ? "on" : ""}`} onClick={() => setOnlyErrors((v) => !v)}>
          Errors
        </button>
        <button type="button" class={`chip ${autoScroll() ? "on" : ""}`} onClick={() => setAutoScroll((v) => !v)}>
          Follow
        </button>
        <button type="button" class="tb sm icon-only g" title="Clear logs" onClick={() => props.onClear(props.activeServiceId)}>
          <IconTrash class="ui-icon sm" />
        </button>
        <button type="button" class="tb sm icon-only g" title="Hide console" onClick={props.onClose}>
          <IconClose class="ui-icon sm" />
        </button>
      </div>

      <div class="console-body" ref={scrollRef}>
        <Show
          when={filteredLogs().length > 0}
          fallback={
            <div style="color:var(--mu);padding:14px 4px">
              No log output yet. Start a project or service to stream live logs here.
            </div>
          }
        >
          <For each={filteredLogs()}>
            {(entry) => (
              <div class={`log-line ${entry.stream}`}>
                <span class="log-ts">{new Date(entry.timestamp_ms).toTimeString().slice(0, 8)}</span>
                <span class="log-msg">{entry.line}</span>
              </div>
            )}
          </For>
        </Show>
      </div>
    </section>
  );
}
