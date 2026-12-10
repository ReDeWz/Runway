import type { JSX } from "solid-js";

type IconProps = { class?: string };

const base = (p: IconProps, children: JSX.Element) => (
  <svg
    class={p.class ?? "ui-icon"}
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="1.75"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    {children}
  </svg>
);

export const BrandLogo = () => (
  <svg class="brand-mark" viewBox="0 0 32 32" fill="none" aria-hidden="true">
    {/* Converging 3D perspective runway rails */}
    <polygon points="12.6,17.2 13.8,17.2 6.8,29.6 4.1,29.6" fill="var(--tx)" opacity="0.86" />
    <polygon points="18.2,17.2 19.4,17.2 27.9,29.6 25.2,29.6" fill="var(--tx)" opacity="0.86" />
    {/* Perspective runway centerline dashes */}
    <polygon points="15.4,19.8 16.6,19.8 16.85,22.8 15.15,22.8" fill="var(--tx)" opacity="0.62" />
    <polygon points="15.05,24.4 16.95,24.4 17.35,29.6 14.65,29.6" fill="var(--tx)" opacity="0.92" />
    {/* Faceted 3D ascending launch delta chevron */}
    <polygon points="16,2.2 16,12.2 5.4,18.6" fill="var(--tx)" opacity="0.96" />
    <polygon points="16,2.2 26.6,18.6 16,12.2" fill="var(--ac)" />
    {/* Launch focal diamond */}
    <polygon points="16,13.0 17.8,16.8 16,18.5 14.2,16.8" fill="var(--ac)" opacity="0.9" />
  </svg>
);

export const IconPlus = (p: IconProps) =>
  base(p, <>
    <path d="M12 5v14" />
    <path d="M5 12h14" />
  </>);

export const IconPlay = (p: IconProps) =>
  base(p, <polygon points="6 4 20 12 6 20 6 4" fill="currentColor" stroke="none" />);

export const IconStop = (p: IconProps) =>
  base(p, <rect x="6" y="6" width="12" height="12" rx="1" fill="currentColor" stroke="none" />);

export const IconRefresh = (p: IconProps) =>
  base(p, <>
    <path d="M21 12a9 9 0 1 1-2.64-6.36" />
    <polyline points="21 3 21 9 15 9" />
  </>);

export const IconFolder = (p: IconProps) =>
  base(p, <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />);

export const IconTerminal = (p: IconProps) =>
  base(p, <>
    <polyline points="4 17 10 11 4 5" />
    <line x1="12" y1="19" x2="20" y2="19" />
  </>);

export const IconGlobe = (p: IconProps) =>
  base(p, <>
    <circle cx="12" cy="12" r="9" />
    <path d="M3.6 9h16.8M3.6 15h16.8M12 3a13 13 0 0 1 0 18M12 3a13 13 0 0 0 0 18" />
  </>);

export const IconDatabase = (p: IconProps) =>
  base(p, <>
    <ellipse cx="12" cy="5" rx="8" ry="3" />
    <path d="M4 5v14c0 1.66 3.58 3 8 3s8-1.34 8-3V5" />
    <path d="M4 12c0 1.66 3.58 3 8 3s8-1.34 8-3" />
  </>);

export const IconLayers = (p: IconProps) =>
  base(p, <>
    <polygon points="12 2 2 7 12 12 22 7 12 2" />
    <polyline points="2 12 12 17 22 12" />
    <polyline points="2 17 12 22 22 17" />
  </>);

export const IconSliders = (p: IconProps) =>
  base(p, <>
    <line x1="4" y1="21" x2="4" y2="14" />
    <line x1="4" y1="10" x2="4" y2="3" />
    <line x1="12" y1="21" x2="12" y2="12" />
    <line x1="12" y1="8" x2="12" y2="3" />
    <line x1="20" y1="21" x2="20" y2="16" />
    <line x1="20" y1="12" x2="20" y2="3" />
    <line x1="2" y1="14" x2="6" y2="14" />
    <line x1="10" y1="8" x2="14" y2="8" />
    <line x1="18" y1="16" x2="22" y2="16" />
  </>);

export const IconActivity = (p: IconProps) =>
  base(p, <polyline points="22 12 18 12 15 21 9 3 6 12 2 12" />);

export const IconSearch = (p: IconProps) =>
  base(p, <>
    <circle cx="11" cy="11" r="7" />
    <line x1="21" y1="21" x2="16.65" y2="16.65" />
  </>);

export const IconTrash = (p: IconProps) =>
  base(p, <>
    <polyline points="3 6 5 6 21 6" />
    <path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6" />
    <path d="M10 11v6M14 11v6" />
  </>);

export const IconStar = (p: IconProps & { filled?: boolean }) =>
  base(
    p,
    <polygon
      points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"
      fill={p.filled ? "currentColor" : "none"}
    />
  );

export const IconGrid = (p: IconProps) =>
  base(p, <>
    <rect x="3" y="3" width="7" height="7" />
    <rect x="14" y="3" width="7" height="7" />
    <rect x="3" y="14" width="7" height="7" />
    <rect x="14" y="14" width="7" height="7" />
  </>);

export const IconList = (p: IconProps) =>
  base(p, <>
    <line x1="8" y1="6" x2="21" y2="6" />
    <line x1="8" y1="12" x2="21" y2="12" />
    <line x1="8" y1="18" x2="21" y2="18" />
    <circle cx="4" cy="6" r="1" fill="currentColor" />
    <circle cx="4" cy="12" r="1" fill="currentColor" />
    <circle cx="4" cy="18" r="1" fill="currentColor" />
  </>);

export const IconCode = (p: IconProps) =>
  base(p, <>
    <polyline points="16 18 22 12 16 6" />
    <polyline points="8 6 2 12 8 18" />
  </>);

export const IconClose = (p: IconProps) =>
  base(p, <>
    <line x1="18" y1="6" x2="6" y2="18" />
    <line x1="6" y1="6" x2="18" y2="18" />
  </>);

export const IconDownload = (p: IconProps) =>
  base(p, <>
    <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
    <polyline points="7 10 12 15 17 10" />
    <line x1="12" y1="15" x2="12" y2="3" />
  </>);

export const IconSunMoon = (p: IconProps) =>
  base(p, <>
    <circle cx="12" cy="12" r="4" />
    <path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41" />
  </>);

export const IconCheck = (p: IconProps) =>
  base(p, <polyline points="20 6 9 17 4 12" />);

export const IconDividers = (p: IconProps) =>
  base(p, <>
    <rect x="3" y="4" width="18" height="16" rx="1" />
    <line x1="13" y1="4" x2="13" y2="20" />
  </>);

export const IconWinMin = () => (
  <svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.35" aria-hidden="true">
    <line x1="2" y1="6" x2="10" y2="6" />
  </svg>
);

export const IconWinMax = () => (
  <svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.25" aria-hidden="true">
    <rect x="2" y="2" width="8" height="8" rx="0.5" />
  </svg>
);

export const IconWinRestore = () => (
  <svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true">
    <rect x="2" y="3.5" width="6.5" height="6.5" rx="0.5" />
    <path d="M3.8 3.5V2.2h6v6h-1.3" />
  </svg>
);

export const IconWinClose = () => (
  <svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" aria-hidden="true">
    <line x1="2.5" y1="2.5" x2="9.5" y2="9.5" />
    <line x1="9.5" y1="2.5" x2="2.5" y2="9.5" />
  </svg>
);

export const IconPuzzle = (p: IconProps) =>
  base(p, <>
    <path d="M19.439 7.85c-.049.322.059.648.289.878l1.568 1.568c.47.47.706 1.087.706 1.704s-.235 1.233-.706 1.704l-1.611 1.611a.98.98 0 0 1-.837.276c-.47-.07-.802-.48-.968-.925a2.501 2.501 0 1 0-3.214 3.214c.446.166.855.497.925.968a.979.979 0 0 1-.276.837l-1.61 1.61a2.404 2.404 0 0 1-1.705.707 2.402 2.402 0 0 1-1.704-.706l-1.568-1.568a1.026 1.026 0 0 0-.877-.29c-.493.074-.84.504-1.02.968a2.5 2.5 0 1 1-3.237-3.237c.464-.18.894-.527.967-1.02a1.026 1.026 0 0 0-.289-.877l-1.568-1.568A2.402 2.402 0 0 1 1.998 12c0-.617.236-1.234.706-1.704L4.23 8.77c.24-.24.581-.353.917-.303.515.077.877.528 1.073 1.01a2.5 2.5 0 1 0 3.259-3.259c-.482-.196-.933-.558-1.01-1.073-.05-.336.062-.676.303-.917l1.525-1.525A2.402 2.402 0 0 1 12 1.998c.617 0 1.234.236 1.704.706l1.568 1.568c.23.23.556.338.877.29.493-.074.84-.504 1.02-.968a2.5 2.5 0 1 1 3.237 3.237c-.464.18-.894.527-.967 1.02Z" />
  </>);

export const IconCube = (p: IconProps) =>
  base(p, <>
    <path d="M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z" />
    <polyline points="3.27 6.96 12 12.01 20.73 6.96" />
    <line x1="12" y1="22.08" x2="12" y2="12" />
  </>);

export const IconFileCode = (p: IconProps) =>
  base(p, <>
    <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
    <polyline points="14 2 14 8 20 8" />
    <polyline points="10 13 8 15 10 17" />
    <polyline points="14 13 16 15 14 17" />
  </>);

export const IconApi = (p: IconProps) =>
  base(p, <>
    <path d="M4 12h4l2-5 4 10 2-5h4" />
    <rect x="2" y="4" width="20" height="16" rx="2" />
  </>);

export const IconChevronDown = (p: IconProps) =>
  base(p, <polyline points="6 9 12 15 18 9" />);

export const IconSend = (p: IconProps) =>
  base(p, <>
    <line x1="22" y1="2" x2="11" y2="13" />
    <polygon points="22 2 15 22 11 13 2 9 22 2" />
  </>);

export const IconCopy = (p: IconProps) =>
  base(p, <>
    <rect x="9" y="9" width="13" height="13" rx="2" />
    <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
  </>);
