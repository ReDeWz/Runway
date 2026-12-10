import { type JSX, Show } from "solid-js";

export type CardStatus = "running" | "starting" | "error" | "idle" | "none";

export interface SurfaceCardProps {
  title?: JSX.Element | string;
  subtitle?: string;
  status?: CardStatus;
  selected?: boolean;
  active?: boolean;
  interactive?: boolean;
  class?: string;
  headerRight?: JSX.Element;
  badges?: JSX.Element;
  footerLeft?: JSX.Element;
  footerRight?: JSX.Element;
  onClick?: () => void;
  children?: JSX.Element;
}

/**
 * Reusable DevDock surface card container (single source of truth for Project cards,
 * Extension cards, KPI metric cards, and Database engine cards).
 */
export function SurfaceCard(props: SurfaceCardProps) {
  const statusClass = () => {
    switch (props.status) {
      case "running":
        return "running";
      case "starting":
        return "starting";
      case "error":
        return "error";
      default:
        return "";
    }
  };

  return (
    <article
      class={`project-card ${props.selected ? "selected" : ""} ${
        props.active ? "running" : ""
      } ${props.interactive === false ? "static-card" : ""} ${props.class ?? ""}`}
      onClick={() => props.onClick?.()}
    >
      <Show when={props.title !== undefined || props.headerRight !== undefined}>
        <div class="card-head">
          <div style="min-width:0;flex:1">
            <Show when={props.title !== undefined}>
              <div class="card-title-row">
                <Show when={props.status !== undefined && props.status !== "none"}>
                  <span class={`status-dot ${statusClass()}`} />
                </Show>
                <span
                  class="card-name"
                  title={typeof props.title === "string" ? props.title : undefined}
                >
                  {props.title}
                </span>
              </div>
            </Show>
            <Show when={props.subtitle}>
              {(sub) => (
                <div class="card-path" title={sub()}>
                  {sub()}
                </div>
              )}
            </Show>
          </div>
          <Show when={props.headerRight}>{props.headerRight}</Show>
        </div>
      </Show>

      <Show when={props.badges}>
        <div class="badge-row">{props.badges}</div>
      </Show>

      {props.children}

      <Show when={props.footerLeft !== undefined || props.footerRight !== undefined}>
        <div class="card-foot" onClick={(e) => e.stopPropagation()}>
          <div class="card-metrics">{props.footerLeft}</div>
          <Show when={props.footerRight}>
            <div class="card-actions">{props.footerRight}</div>
          </Show>
        </div>
      </Show>
    </article>
  );
}
