import { For, Show } from "solid-js";

export interface SelectOption<T extends string = string> {
  value: T;
  label: string;
}

export function FieldInput(props: {
  label?: string;
  type?: "text" | "number" | "password";
  value: string | number;
  placeholder?: string;
  disabled?: boolean;
  full?: boolean;
  onInput?: (val: string) => void;
  onChange?: (val: string) => void;
  onEnter?: () => void;
}) {
  return (
    <div class={`field ${props.full ? "full" : ""}`}>
      <Show when={props.label}>{(l) => <label>{l()}</label>}</Show>
      <input
        type={props.type ?? "text"}
        value={props.value}
        placeholder={props.placeholder}
        disabled={props.disabled}
        onInput={(e) => props.onInput?.(e.currentTarget.value)}
        onChange={(e) => props.onChange?.(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") props.onEnter?.();
        }}
      />
    </div>
  );
}

export function FieldSelect<T extends string = string>(props: {
  label?: string;
  value: T;
  options: ReadonlyArray<SelectOption<T>>;
  full?: boolean;
  onChange: (val: T) => void;
}) {
  return (
    <div class={`field ${props.full ? "full" : ""}`}>
      <Show when={props.label}>{(l) => <label>{l()}</label>}</Show>
      <select
        value={props.value}
        onChange={(e) => props.onChange(e.currentTarget.value as T)}
      >
        <For each={props.options}>
          {(opt) => <option value={opt.value}>{opt.label}</option>}
        </For>
      </select>
    </div>
  );
}

export function CheckRow(props: {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label class="check-row">
      <span>{props.label}</span>
      <input
        type="checkbox"
        checked={props.checked}
        onChange={(e) => props.onChange(e.currentTarget.checked)}
      />
    </label>
  );
}
