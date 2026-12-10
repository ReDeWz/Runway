import type { JSX } from "solid-js";

export type BadgeTone =
  | "default"
  | "accent"
  | "running"
  | "error"
  | "ext"
  | "method-get"
  | "method-post"
  | "method-put"
  | "method-patch"
  | "method-delete";

export interface BadgeProps {
  tone?: BadgeTone;
  title?: string;
  class?: string;
  children: JSX.Element;
}

export function httpMethodTone(method: string): BadgeTone {
  switch (method.toUpperCase()) {
    case "GET":
      return "method-get";
    case "POST":
      return "method-post";
    case "PUT":
      return "method-put";
    case "PATCH":
      return "method-patch";
    case "DELETE":
      return "method-delete";
    default:
      return "accent";
  }
}

export function Badge(props: BadgeProps) {
  const toneClass = () =>
    props.tone && props.tone !== "default" ? props.tone : "";
  return (
    <span class={`badge ${toneClass()} ${props.class ?? ""}`} title={props.title}>
      {props.children}
    </span>
  );
}
