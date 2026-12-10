import { type JSX, Show } from "solid-js";

export interface EmptyStateProps {
  kicker: string;
  title?: string;
  description?: string;
  style?: string;
  children?: JSX.Element;
}

/** Unified empty / loading state stage reused across Catalog, Inspector, Swagger, and Code Editor. */
export function EmptyState(props: EmptyStateProps) {
  return (
    <div class="empty-stage" style={props.style}>
      <div class="studio-kicker">{props.kicker}</div>
      <Show when={props.title}>{(t) => <h2>{t()}</h2>}</Show>
      <Show when={props.description}>{(d) => <p>{d()}</p>}</Show>
      {props.children}
    </div>
  );
}
