export type ResourceBarSize = "narrow" | "default" | "full";
export type ResourceBarTone = "auto" | "ok" | "warn" | "high" | "accent";

export interface ResourceBarProps {
  percent: number;
  size?: ResourceBarSize;
  tone?: ResourceBarTone;
  color?: string;
  minPercent?: number;
}

export function semanticTone(pct: number): "ok" | "warn" | "high" {
  return pct >= 85 ? "high" : pct >= 65 ? "warn" : "ok";
}

/**
 * Reusable progress/usage bar used by topbar hardware telemetry (CPU/RAM/GPU/VRAM),
 * portable database downloads, and code language/disk distribution breakdowns.
 */
export function ResourceBar(props: ResourceBarProps) {
  const clamped = () => {
    const raw = Number.isFinite(props.percent) ? props.percent : 0;
    const min = props.minPercent ?? 3;
    return Math.min(100, Math.max(raw > 0 ? min : 0, raw));
  };

  const toneClass = () => {
    if (props.color) return "";
    const t = props.tone ?? "auto";
    if (t === "auto") return semanticTone(props.percent);
    return t;
  };

  const sizeClass = () => {
    if (props.size === "narrow") return "narrow";
    if (props.size === "full") return "full";
    return "";
  };

  return (
    <span class={`hw-track ${sizeClass()}`}>
      <span
        class={`hw-fill ${toneClass()}`}
        style={{
          width: `${clamped()}%`,
          ...(props.color ? { background: props.color } : {}),
        }}
      />
    </span>
  );
}
