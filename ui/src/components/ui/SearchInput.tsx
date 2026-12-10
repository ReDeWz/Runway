import { Show } from "solid-js";
import { IconSearch } from "../Icons";

export interface SearchInputProps {
  value: string;
  placeholder: string;
  onInput: (val: string) => void;
  onEnter?: () => void;
  hint?: string;
  title?: string;
  class?: string;
  style?: string;
  inputRef?: (el: HTMLInputElement) => void;
}

/** Unified search input reused across Projects, Extensions, Inspector, 3D Model, Swagger, Code Editor, Console, and Ports. */
export function SearchInput(props: SearchInputProps) {
  return (
    <label class={`filter-search ${props.class ?? ""}`} style={props.style} title={props.title}>
      <IconSearch class="ui-icon sm" />
      <input
        ref={props.inputRef}
        type="text"
        placeholder={props.placeholder}
        value={props.value}
        onInput={(e) => props.onInput(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") props.onEnter?.();
        }}
      />
      <Show when={props.hint}>
        {(h) => <span class="kbd-hint">{h()}</span>}
      </Show>
    </label>
  );
}
