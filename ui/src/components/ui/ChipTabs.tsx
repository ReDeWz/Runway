import { For, type JSX, Show } from "solid-js";

export interface ChipTabItem<T extends string = string> {
  id: T;
  label: string;
  count?: number | string;
  icon?: JSX.Element;
  title?: string;
  disabled?: boolean;
}

export interface ChipTabsProps<T extends string = string> {
  items: ReadonlyArray<ChipTabItem<T>>;
  value: T;
  onChange: (id: T) => void;
  class?: string;
  ariaLabel?: string;
}

/**
 * Unified chip selector bar (reused across workspace sections, project filters,
 * extension filters, inspector tabs, 3D modes, console tabs, and modals).
 */
export function ChipTabs<T extends string = string>(props: ChipTabsProps<T>) {
  return (
    <div
      class={props.class ?? "filter-group"}
      role="tablist"
      aria-label={props.ariaLabel}
    >
      <For each={props.items}>
        {(item) => (
          <button
            type="button"
            role="tab"
            aria-selected={props.value === item.id}
            disabled={item.disabled}
            title={item.title}
            class={`chip ${props.value === item.id ? "on" : ""}`}
            onClick={() => props.onChange(item.id)}
          >
            {item.icon}
            <span>{item.label}</span>
            <Show when={item.count !== undefined}>
              <span class="chip-count">{item.count}</span>
            </Show>
          </button>
        )}
      </For>
    </div>
  );
}
