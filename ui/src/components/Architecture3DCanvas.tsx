import { createEffect, createMemo, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import type { ApiEndpoint, FileMetric, ProjectInspection } from "../types";
import { formatBytes, formatCount, formatExactBytes } from "../utils/format";
import {
  type Box3D,
  buildSceneGeometry,
  fillStrokeQuad,
  type Model3DMode,
  type Projected,
  projectPoint,
  shadeHex,
} from "../utils/geometry3d";
import { IconApi, IconCube, IconFileCode, IconRefresh } from "./Icons";
import { Badge, ChipTabs, httpMethodTone, ResourceBar, SearchInput, SurfaceCard } from "./ui";

type LabelMode = "smart" | "all" | "hover";

interface Architecture3DCanvasProps {
  inspection: ProjectInspection;
  onOpenFile: (relPath: string, line?: number) => void;
  onFilterFilesByPrefix: (prefix: string) => void;
  onOpenApiForPrefix: (prefix: string) => void;
}

// All 6 faces of a 3D prism ordered consistently (outward-facing CCW in screen space)
// so full 360° yaw AND full 360° pitch (including straight overhead & underneath) render accurately!
const PRISM_FACES: ReadonlyArray<{ idx: [number, number, number, number]; shade: number }> = [
  { idx: [0, 1, 5, 4], shade: 0.72 }, // front (-Z)
  { idx: [1, 2, 6, 5], shade: 0.86 }, // right (+X)
  { idx: [2, 3, 7, 6], shade: 0.94 }, // back (+Z)
  { idx: [3, 0, 4, 7], shade: 0.78 }, // left (-X)
  { idx: [4, 5, 6, 7], shade: 1.18 }, // top (+Y)
  { idx: [3, 2, 1, 0], shade: 0.56 }, // bottom (-Y)
];

function isTypingTarget(t: EventTarget | null): boolean {
  const el = t as HTMLElement | null;
  if (!el) return false;
  const tag = el.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || el.isContentEditable;
}

export function Architecture3DCanvas(props: Architecture3DCanvasProps) {
  const [mode, setMode] = createSignal<Model3DMode>("obsidian");
  const [labelMode, setLabelMode] = createSignal<LabelMode>("smart");
  const [nodeQuery, setNodeQuery] = createSignal("");
  // Full unrestricted 360° yaw & 360° pitch + true 3D camera target (camX, camY, camZ)
  const [yaw, setYaw] = createSignal(0.55);
  const [pitch, setPitch] = createSignal(0.45);
  const [zoom, setZoom] = createSignal(0.95);
  const [camTarget, setCamTarget] = createSignal<[number, number, number]>([0, 0, 0]);
  const [autoSpin, setAutoSpin] = createSignal(false);
  const [selectedId, setSelectedId] = createSignal<string | null>(null);
  const [hoveredId, setHoveredId] = createSignal<string | null>(null);

  let canvasEl: HTMLCanvasElement | undefined;
  let wrapEl: HTMLDivElement | undefined;
  let dragMode: "none" | "orbit" | "pan" = "none";
  let lastX = 0;
  let lastY = 0;
  let pointerMoved = false;
  let rafId = 0;
  let phase = 0;
  let cachedThemeKey = "";
  let palette = { isDark: true, tx: "#eceef2", mu: "#8a909e", ac: "#e692bc" };
  let hitCircles: Array<{ id: string; x: number; y: number; r: number }> = [];
  let hitRects: Array<{ id: string; minX: number; maxX: number; minY: number; maxY: number }> = [];
  const heldKeys = new Set<string>();

  const sceneData = createMemo(() => buildSceneGeometry(props.inspection, mode()));
  const boxMap = createMemo(() => new Map(sceneData().boxes.map((b) => [b.id, b])));

  // Precomputed adjacency map for instant Obsidian hover/selection neighbor illumination!
  const neighborMap = createMemo(() => {
    const map = new Map<string, Set<string>>();
    for (const e of sceneData().edges) {
      let s1 = map.get(e.from);
      if (!s1) { s1 = new Set(); map.set(e.from, s1); }
      s1.add(e.to);
      let s2 = map.get(e.to);
      if (!s2) { s2 = new Set(); map.set(e.to, s2); }
      s2.add(e.from);
    }
    return map;
  });

  const matchingIds = createMemo(() => {
    const q = nodeQuery().trim().toLowerCase();
    if (!q) return null;
    return new Set(
      sceneData().boxes
        .filter((b) => `${b.label} ${b.subtitle} ${b.kind} ${b.relPath ?? ""} ${b.port ?? ""}`.toLowerCase().includes(q))
        .map((b) => b.id)
    );
  });

  const selectedBox = createMemo(() => {
    const list = sceneData().boxes;
    const id = selectedId();
    if (id) {
      const exact = boxMap().get(id);
      if (exact) return exact;
    }
    return list.find((b) => b.active && b.files > 0)
      ?? list.find((b) => b.endpointsCount > 0 && b.files > 0)
      ?? list.find((b) => !b.isFileLeaf && b.files > 0)
      ?? list[0]
      ?? null;
  });

  const selectedConnections = createMemo(() => {
    const sel = selectedBox();
    if (!sel) return [];
    const byId = boxMap();
    const out: Array<{ direction: "out" | "in"; label: string; target: Box3D; active: boolean }> = [];
    for (const e of sceneData().edges) {
      if (e.from === sel.id && byId.has(e.to)) out.push({ direction: "out", label: e.label, target: byId.get(e.to)!, active: e.active });
      else if (e.to === sel.id && byId.has(e.from)) out.push({ direction: "in", label: e.label, target: byId.get(e.from)!, active: e.active });
    }
    return out;
  });

  const selectedZoneFiles = createMemo<FileMetric[]>(() => {
    const sel = selectedBox();
    const rp = sel?.relPath?.toLowerCase();
    if (!rp) return [];
    return props.inspection.files
      .filter((f) => { const fp = f.rel_path.toLowerCase(); return rp === "(root)" ? !fp.includes("/") : fp === rp || fp.startsWith(`${rp}/`); })
      .slice(0, 8);
  });

  const selectedZoneEndpoints = createMemo<ApiEndpoint[]>(() => {
    const sel = selectedBox();
    if (!sel) return [];
    const rp = sel.relPath?.toLowerCase();
    if (!rp) return sel.kind === "backend" ? props.inspection.api_endpoints.slice(0, 6) : [];
    return props.inspection.api_endpoints
      .filter((ep) => { const sf = ep.source_file.toLowerCase(); return sf === rp || sf.startsWith(`${rp}/`) || ep.group === sel.label; })
      .slice(0, 6);
  });

  const refreshPalette = () => {
    const key = document.documentElement.dataset.studioTheme || "dark";
    if (key === cachedThemeKey) return;
    cachedThemeKey = key;
    const isDark = key !== "white";
    const st = getComputedStyle(document.documentElement);
    palette = {
      isDark,
      tx: st.getPropertyValue("--tx").trim() || (isDark ? "#eceef2" : "#14222d"),
      mu: st.getPropertyValue("--mu").trim() || (isDark ? "#8a909e" : "#4b6172"),
      ac: st.getPropertyValue("--ac").trim() || (isDark ? "#e692bc" : "#1e4f68"),
    };
  };

  const focusBox = (box: Box3D) => {
    setSelectedId(box.id);
    setCamTarget([box.x, mode() === "obsidian" ? box.y : box.y + box.h * 0.45, box.z]);
  };

  const setCameraPreset = (preset: "iso" | "top" | "front" | "fit") => {
    setAutoSpin(false);
    setCamTarget([0, mode() === "obsidian" ? 0 : 25, 0]);
    const map = {
      iso: [0.58, 0.48, 0.96],
      top: [0, Math.PI / 2, 0.95], // Exact 90° straight overhead bird's-eye view!
      front: [0, 0.08, 1.05],
      fit: [0.55, 0.45, 0.95],
    } as const;
    const [y, p, z] = map[preset];
    setYaw(y); setPitch(p); setZoom(z);
  };

  const drawObsidian = (
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    proj: (x: number, y: number, z: number) => Projected,
    scale: number
  ) => {
    const { boxes, edges } = sceneData();
    const { isDark, tx, mu, ac } = palette;
    const selId = selectedBox()?.id ?? null;
    const hovId = hoveredId();
    const focusId = hovId ?? (nodeQuery().trim() ? null : selId);
    const focusNeighbors = focusId ? neighborMap().get(focusId) : null;
    const matches = matchingIds();

    // Project every circle once
    const projMap = new Map<string, Projected>();
    for (const b of boxes) projMap.set(b.id, proj(b.x, b.y, b.z));

    // Subtle 3D reference equatorial ring (helps spatial orientation when orbiting 360°!)
    const ringR = sceneData().extent * 0.62;
    ctx.beginPath();
    for (let i = 0; i <= 48; i++) {
      const a = (i / 48) * Math.PI * 2;
      const p = proj(Math.cos(a) * ringR, 0, Math.sin(a) * ringR);
      if (i === 0) ctx.moveTo(p.x, p.y);
      else ctx.lineTo(p.x, p.y);
    }
    ctx.strokeStyle = isDark ? "rgba(255,255,255,0.04)" : "rgba(24,52,72,0.06)";
    ctx.lineWidth = 1;
    ctx.stroke();

    // Pass 1: Obsidian spiderweb edges (keep full neural web luminous; only dim others on hover or search!)
    for (const e of edges) {
      const p1 = projMap.get(e.from);
      const p2 = projMap.get(e.to);
      if (!p1 || !p2) continue;
      const touchesHover = hovId !== null && (e.from === hovId || e.to === hovId);
      const touchesSel = selId !== null && (e.from === selId || e.to === selId);
      const dimmed = (hovId !== null && !touchesHover) || (matches !== null && !matches.has(e.from) && !matches.has(e.to));

      ctx.beginPath();
      ctx.moveTo(p1.x, p1.y);
      ctx.lineTo(p2.x, p2.y);
      ctx.strokeStyle = e.active
        ? "rgba(72,216,158,0.72)"
        : touchesHover
          ? ac
          : touchesSel && hovId === null
            ? (isDark ? "rgba(230,146,188,0.42)" : "rgba(30,79,104,0.44)")
            : dimmed
              ? (isDark ? "rgba(255,255,255,0.04)" : "rgba(24,52,72,0.05)")
              : (isDark ? "rgba(255,255,255,0.16)" : "rgba(24,52,72,0.19)");
      ctx.lineWidth = e.active ? 1.7 : touchesHover ? 1.5 : touchesSel && hovId === null ? 1.15 : 0.8;
      ctx.stroke();

      if (e.active) {
        const t = (phase * 0.45) % 1;
        ctx.beginPath();
        ctx.arc(p1.x + (p2.x - p1.x) * t, p1.y + (p2.y - p1.y) * t, 3.0, 0, Math.PI * 2);
        ctx.fillStyle = "#48d89e";
        ctx.fill();
      }
    }

    // Pass 2: Painter's depth-sorted 3D circles (furthest -> closest)
    const sorted = boxes
      .map((box) => ({ box, p: projMap.get(box.id)! }))
      .sort((a, b) => b.p.depth - a.p.depth);

    const newCircles: typeof hitCircles = [];
    const labels: Array<{ box: Box3D; x: number; y: number; r: number; isSel: boolean; isHov: boolean; isNeighbor: boolean; dimmed: boolean }> = [];

    for (const { box, p } of sorted) {
      if (p.depth < 60) continue;
      const isSel = box.id === selId;
      const isHov = box.id === hovId;
      const isNeighbor = focusId !== null && (box.id === focusId || (focusNeighbors?.has(box.id) ?? false));
      const dimmed = (matches !== null && !matches.has(box.id)) || (hovId !== null && !isNeighbor);
      const r = Math.max(3.0, box.radius * p.persp * Math.min(1.45, Math.max(0.65, scale * 1.12)));
      const depthFade = Math.max(0.38, Math.min(1, 1.18 - p.depth / 2300));

      ctx.save();
      ctx.globalAlpha = dimmed ? 0.16 : depthFade;

      // Subtle ambient halo for active / hovered / selected circles
      if (box.active || isSel || isHov) {
        const pulse = box.active ? 4.2 + Math.sin(phase * 3.5) * 1.8 : 4.5;
        ctx.beginPath();
        ctx.arc(p.x, p.y, r + pulse, 0, Math.PI * 2);
        ctx.fillStyle = box.active ? "rgba(72,216,158,0.2)" : isDark ? "rgba(230,146,188,0.22)" : "rgba(30,79,104,0.18)";
        ctx.fill();
      }

      // Sleek Obsidian-style circle with gentle 3D depth shading
      const grad = ctx.createRadialGradient(p.x - r * 0.25, p.y - r * 0.25, r * 0.08, p.x, p.y, r);
      const baseHex = isSel || isHov ? ac : box.active ? "#48d89e" : box.isFileLeaf ? (isDark ? "#a9aebc" : "#64798c") : box.color;
      grad.addColorStop(0, shadeHex(baseHex, 1.18));
      grad.addColorStop(0.75, baseHex);
      grad.addColorStop(1, shadeHex(baseHex, 0.84));

      ctx.beginPath();
      ctx.arc(p.x, p.y, r, 0, Math.PI * 2);
      ctx.fillStyle = grad;
      ctx.fill();

      if (isSel || isHov) {
        ctx.strokeStyle = isDark ? "rgba(255,255,255,0.88)" : "#0e1f2d";
        ctx.lineWidth = 1.6;
        ctx.stroke();
      }
      ctx.restore();

      newCircles.push({ id: box.id, x: p.x, y: p.y, r: Math.max(10, r + 5) });
      labels.push({ box, x: p.x, y: p.y, r, isSel, isHov, isNeighbor, dimmed });
    }

    // Pass 3: Clean Obsidian-style text labels centered directly beneath each circle (zero collisions!)
    const lMode = labelMode();
    const placed: Array<[number, number, number, number]> = [];
    const prio = (i: (typeof labels)[0]) =>
      (i.isHov ? 1200 : 0) + (i.isSel ? 1000 : 0) + (i.box.active ? 600 : 0) + (i.isNeighbor ? 320 : 0) + (!i.box.isFileLeaf ? 220 : 0) + i.box.degree * 12;

    for (const item of labels.sort((a, b) => prio(b) - prio(a))) {
      if (item.dimmed) continue;
      const forceShow = item.isSel || item.isHov;
      const showOnHover = forceShow || item.box.active || (hovId !== null && item.isNeighbor);
      if (lMode === "hover" && !showOnHover) continue;
      if (lMode === "smart" && !showOnHover && item.box.isFileLeaf && zoom() < 1.1 && item.box.degree < 2) continue;
      if (item.x < -40 || item.x > width + 40 || item.y < -30 || item.y > height + 30) continue;

      const text = item.box.label.length > 26 ? `${item.box.label.slice(0, 24)}…` : item.box.label;
      ctx.font = `${forceShow ? "600" : "500"} ${item.box.isFileLeaf ? 10.5 : 11.2}px "Segoe UI",system-ui,sans-serif`;
      const tw = ctx.measureText(text).width;
      const ly = item.y + item.r + 11;
      const lx1 = item.x - tw / 2 - 9;
      const lx2 = item.x + tw / 2 + 9;
      const ly1 = ly - 8;
      const ly2 = ly + (item.box.port ? 21 : 9);

      if (lMode === "smart" && !forceShow && placed.some(([px1, py1, px2, py2]) => !(lx2 < px1 || lx1 > px2 || ly2 < py1 || ly1 > py2))) {
        continue;
      }
      placed.push([lx1, ly1, lx2, ly2]);

      ctx.save();
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.shadowColor = isDark ? "rgba(0,0,0,0.9)" : "rgba(255,255,255,0.95)";
      ctx.shadowBlur = 4;
      ctx.fillStyle = forceShow ? tx : item.box.isFileLeaf ? mu : isDark ? "rgba(236,238,242,0.86)" : "rgba(20,34,46,0.88)";
      ctx.fillText(text, item.x, ly);
      if (item.box.port) {
        ctx.font = '600 9.5px Consolas,"JetBrains Mono",monospace';
        ctx.fillStyle = item.box.active ? "#48d89e" : mu;
        ctx.fillText(`:${item.box.port}`, item.x, ly + 12);
      }
      ctx.restore();
    }

    hitCircles = newCircles;
    hitRects = [];
  };

  const drawScene = () => {
    const canvas = canvasEl;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const rect = canvas.getBoundingClientRect();
    if (rect.width < 10 || rect.height < 10) return;

    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const [tw, th] = [Math.round(rect.width * dpr), Math.round(rect.height * dpr)];
    if (canvas.width !== tw || canvas.height !== th) { canvas.width = tw; canvas.height = th; }

    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    refreshPalette();
    const { isDark, tx, ac } = palette;
    const { width, height } = rect;

    ctx.clearRect(0, 0, width, height);
    const bg = ctx.createLinearGradient(0, 0, 0, height);
    bg.addColorStop(0, isDark ? "rgba(10, 10, 15, 0.14)" : "rgba(245, 250, 253, 0.24)");
    bg.addColorStop(1, isDark ? "rgba(6, 6, 10, 0.28)" : "rgba(231, 240, 246, 0.36)");
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, width, height);

    const { boxes: sceneBoxes, edges: sceneEdges, platforms, extent } = sceneData();
    const [cx, cy] = [width * 0.5, height * 0.52];
    const [ctX, ctY, ctZ] = camTarget();
    const scale = Math.min(width / (extent * 1.85), height / (extent * 1.4)) * zoom();
    const [cosY, sinY, cosP, sinP] = [Math.cos(yaw()), Math.sin(yaw()), Math.cos(pitch()), Math.sin(pitch())];
    const proj = (x: number, y: number, z: number) => projectPoint(x, y, z, ctX, ctY, ctZ, cx, cy, scale, cosY, sinY, cosP, sinP);

    if (mode() === "obsidian") {
      drawObsidian(ctx, width, height, proj, scale);
      return;
    }

    // Floor grid (Blocks & Code City modes)
    ctx.strokeStyle = isDark ? "rgba(255,255,255,0.06)" : "rgba(36,90,117,0.09)";
    ctx.lineWidth = 1;
    const gMax = Math.ceil(extent / 64) * 64 + 64;
    ctx.beginPath();
    for (let g = -gMax; g <= gMax; g += 64) {
      const a1 = proj(g, 0, -gMax), a2 = proj(g, 0, gMax);
      const b1 = proj(-gMax, 0, g), b2 = proj(gMax, 0, g);
      ctx.moveTo(a1.x, a1.y); ctx.lineTo(a2.x, a2.y);
      ctx.moveTo(b1.x, b1.y); ctx.lineTo(b2.x, b2.y);
    }
    ctx.stroke();

    for (const pl of platforms) {
      fillStrokeQuad(
        ctx,
        [proj(pl.minX, 0, pl.minZ), proj(pl.maxX, 0, pl.minZ), proj(pl.maxX, 0, pl.maxZ), proj(pl.minX, 0, pl.maxZ)],
        isDark ? "rgba(255,255,255,0.03)" : "rgba(36,90,117,0.06)",
        isDark ? "rgba(255,255,255,0.12)" : "rgba(36,90,117,0.22)",
        1
      );
      const tp = proj(pl.minX + 10, 2, pl.maxZ - 8);
      ctx.font = '700 9.5px Consolas,"JetBrains Mono",monospace';
      ctx.fillStyle = pl.accent; ctx.textAlign = "left"; ctx.textBaseline = "middle";
      ctx.fillText(pl.title, tp.x, tp.y);
    }

    const byId = boxMap();
    const selId = selectedBox()?.id ?? null;
    const hovId = hoveredId();
    const matches = matchingIds();

    if (mode() === "topology") {
      for (const edge of sceneEdges) {
        const from = byId.get(edge.from), to = byId.get(edge.to);
        if (!from || !to) continue;
        const touchesSel = edge.from === selId || edge.to === selId;
        const p1 = proj(from.x, from.h * 0.55, from.z);
        const p2 = proj(to.x, to.h * 0.55, to.z);
        const mid = proj((from.x + to.x) * 0.5, Math.max(from.h, to.h) * 0.72 + 24, (from.z + to.z) * 0.5);

        ctx.beginPath();
        ctx.moveTo(p1.x, p1.y);
        ctx.quadraticCurveTo(mid.x, mid.y, p2.x, p2.y);
        ctx.strokeStyle = edge.active ? "#48d89e" : touchesSel ? ac : isDark ? "rgba(255,255,255,0.16)" : "rgba(36,90,117,0.22)";
        ctx.lineWidth = edge.active ? 2.2 : touchesSel ? 1.8 : 1;
        ctx.setLineDash(edge.active || touchesSel ? [] : [4, 4]);
        ctx.stroke();
        ctx.setLineDash([]);
      }
    }

    // Painter's sort: largest depth (furthest from camera) draws FIRST!
    const sorted = sceneBoxes
      .map((box) => ({ box, depth: proj(box.x, box.y + box.h * 0.5, box.z).depth }))
      .sort((a, b) => b.depth - a.depth);
    const newRects: typeof hitRects = [];
    const labels: Array<{ box: Box3D; topCenter: Projected; isSelected: boolean; isHovered: boolean; dimmed: boolean }> = [];

    for (const { box } of sorted) {
      const [hw, hd, y0, y1] = [box.w / 2, box.d / 2, box.y, box.y + box.h];
      const dimmed = matches !== null && !matches.has(box.id);
      const isSelected = box.id === selId;
      const isHovered = box.id === hovId;
      const c = [
        proj(box.x - hw, y0, box.z - hd), proj(box.x + hw, y0, box.z - hd),
        proj(box.x + hw, y0, box.z + hd), proj(box.x - hw, y0, box.z + hd),
        proj(box.x - hw, y1, box.z - hd), proj(box.x + hw, y1, box.z - hd),
        proj(box.x + hw, y1, box.z + hd), proj(box.x - hw, y1, box.z + hd),
      ];
      if (c.some((pt) => pt.depth < 60)) continue;

      ctx.save();
      if (dimmed) ctx.globalAlpha = 0.24;
      const outline = isSelected ? ac : isHovered ? "#ffffff" : isDark ? "rgba(255,255,255,0.22)" : "rgba(24,44,57,0.25)";
      const lw = isSelected ? 1.8 : 1;

      // Proper backface culling for ALL 6 faces (works cleanly at every 360° x 360° angle, incl. overhead & underneath!)
      for (const f of PRISM_FACES) {
        const pts = f.idx.map((i) => c[i]);
        const cross = (pts[1].x - pts[0].x) * (pts[2].y - pts[0].y) - (pts[1].y - pts[0].y) * (pts[2].x - pts[0].x);
        if (cross <= 0) continue;
        fillStrokeQuad(ctx, pts, shadeHex(box.color, isHovered ? f.shade * 1.1 : f.shade), outline, lw);
      }
      ctx.restore();

      newRects.push({
        id: box.id,
        minX: Math.min(...c.map((p) => p.x)), maxX: Math.max(...c.map((p) => p.x)),
        minY: Math.min(...c.map((p) => p.y)), maxY: Math.max(...c.map((p) => p.y)),
      });
      labels.push({ box, topCenter: proj(box.x, y1 + 12, box.z), isSelected, isHovered, dimmed });
    }

    const lMode = labelMode();
    const placed: Array<[number, number, number, number]> = [];
    const score = (i: (typeof labels)[0]) => (i.isSelected ? 1000 : 0) + (i.isHovered ? 800 : 0) + (i.box.active ? 500 : 0) + (i.box.layer < 3 ? 200 : 0);
    for (const { box, topCenter, isSelected, isHovered, dimmed } of labels.sort((a, b) => score(b) - score(a))) {
      if (dimmed) continue;
      const mustShow = isSelected || isHovered || box.active;
      if (lMode === "hover" && !mustShow) continue;
      const text = box.label.length > 22 ? `${box.label.slice(0, 20)}…` : box.label;
      ctx.font = `${isSelected ? "700" : "600"} 11px "Segoe UI",system-ui,sans-serif`;
      const bw = ctx.measureText(text).width + 10, bh = 17;
      const x1 = topCenter.x - bw / 2, y1 = topCenter.y - 18;
      if (lMode === "smart" && !mustShow && placed.some(([px1, py1, px2, py2]) => !(x1 + bw + 4 < px1 || x1 - 4 > px2 || y1 + bh + 3 < py1 || y1 - 3 > py2))) continue;
      placed.push([x1, y1, x1 + bw, y1 + bh]);

      ctx.fillStyle = isDark ? "rgba(14,14,20,0.88)" : "rgba(250,253,255,0.92)";
      ctx.fillRect(x1, y1, bw, bh);
      ctx.strokeStyle = isSelected ? ac : isDark ? "rgba(255,255,255,0.18)" : "rgba(36,90,117,0.28)";
      ctx.lineWidth = isSelected ? 1.5 : 1;
      ctx.strokeRect(x1, y1, bw, bh);
      ctx.fillStyle = tx; ctx.textAlign = "center"; ctx.textBaseline = "middle";
      ctx.fillText(text, topCenter.x, y1 + bh / 2 + 0.5);
    }
    hitRects = newRects;
    hitCircles = [];
  };

  createEffect(() => {
    void [mode(), labelMode(), nodeQuery(), yaw(), pitch(), zoom(), camTarget(), selectedId(), hoveredId(), props.inspection];
    drawScene();
  });

  // Smooth 60fps loop ONLY when keys are held, auto-spin is on, or active live pulses exist!
  const needsLoop = () =>
    autoSpin() || heldKeys.size > 0 || props.inspection.nodes_3d.some((n) => n.active) || props.inspection.edges_3d.some((e) => e.active);

  const ensureLoop = () => {
    if (rafId) return;
    let last = performance.now();
    const tick = (now: number) => {
      const dt = Math.min(0.05, (now - last) / 1000);
      last = now;
      if (!document.hidden) {
        phase += dt;
        if (autoSpin() && dragMode === "none") setYaw((y) => y + dt * 0.28);

        // True 3D camera-relative WASD + Space/E (up) + Q/C (down) movement!
        if (heldKeys.size > 0) {
          const speed = (280 / Math.max(0.4, zoom())) * dt;
          const y = yaw(), p = pitch();
          const [cy, sy, cp, sp] = [Math.cos(y), Math.sin(y), Math.cos(p), Math.sin(p)];
          // Forward vector in world space pointing into screen (away from camera at +zCam)
          const fwdX = -sy * cp, fwdY = -sp, fwdZ = -cy * cp;
          const rightX = cy, rightZ = -sy;
          let [dx, dy, dz] = [0, 0, 0];
          if (heldKeys.has("w") || heldKeys.has("arrowup")) { dx += fwdX * speed; dy += fwdY * speed; dz += fwdZ * speed; }
          if (heldKeys.has("s") || heldKeys.has("arrowdown")) { dx -= fwdX * speed; dy -= fwdY * speed; dz -= fwdZ * speed; }
          if (heldKeys.has("d") || heldKeys.has("arrowright")) { dx += rightX * speed; dz += rightZ * speed; }
          if (heldKeys.has("a") || heldKeys.has("arrowleft")) { dx -= rightX * speed; dz -= rightZ * speed; }
          if (heldKeys.has("e") || heldKeys.has(" ")) dy += speed;
          if (heldKeys.has("q") || heldKeys.has("c")) dy -= speed;
          if (dx || dy || dz) setCamTarget(([tx, ty, tz]) => [tx + dx, ty + dy, tz + dz]);
        }
        drawScene();
      }
      if (needsLoop()) rafId = requestAnimationFrame(tick);
      else rafId = 0;
    };
    rafId = requestAnimationFrame(tick);
  };

  createEffect(() => {
    if (needsLoop()) ensureLoop();
  });

  onMount(() => {
    const ro = new ResizeObserver(() => drawScene());
    if (wrapEl) ro.observe(wrapEl);

    const onKeyDown = (e: KeyboardEvent) => {
      if (isTypingTarget(e.target) || e.ctrlKey || e.altKey || e.metaKey) return;
      const k = e.key.toLowerCase();
      if (["w", "a", "s", "d", "q", "e", "c", " ", "arrowup", "arrowdown", "arrowleft", "arrowright"].includes(k)) {
        e.preventDefault();
        heldKeys.add(k);
        ensureLoop();
      } else if (k === "+" || k === "=") setZoom((z) => Math.min(6, z * 1.15));
      else if (k === "-") setZoom((z) => Math.max(0.25, z * 0.87));
      else if (k === "r") setCameraPreset("fit");
    };
    const onKeyUp = (e: KeyboardEvent) => { heldKeys.delete(e.key.toLowerCase()); };
    const onBlur = () => { heldKeys.clear(); };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", onBlur);
    drawScene();

    onCleanup(() => {
      ro.disconnect();
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", onBlur);
      if (rafId) cancelAnimationFrame(rafId);
      rafId = 0;
    });
  });

  const pickAt = (clientX: number, clientY: number): string | null => {
    if (!canvasEl) return null;
    const r = canvasEl.getBoundingClientRect();
    const [x, y] = [clientX - r.left, clientY - r.top];
    if (hitCircles.length > 0) {
      for (let i = hitCircles.length - 1; i >= 0; i--) {
        const c = hitCircles[i];
        if ((x - c.x) * (x - c.x) + (y - c.y) * (y - c.y) <= c.r * c.r) return c.id;
      }
      return null;
    }
    for (let i = hitRects.length - 1; i >= 0; i--) {
      const h = hitRects[i];
      if (x >= h.minX && x <= h.maxX && y >= h.minY && y <= h.maxY) return h.id;
    }
    return null;
  };

  const locShare = (b: Box3D) => (props.inspection.code_lines > 0 ? (b.codeLines / props.inspection.code_lines) * 100 : 0);
  const byteShare = (b: Box3D) => (props.inspection.source_bytes > 0 ? (b.bytes / props.inspection.source_bytes) * 100 : 0);

  return (
    <div class="model3d-layout">
      <div class="model3d-stage-wrap" ref={wrapEl}>
        <div class="model3d-toolbar">
          <div class="filter-group">
            <ChipTabs
              ariaLabel="3D Model View Mode"
              value={mode()}
              onChange={(m) => { setMode(m); setCamTarget([0, m === "obsidian" ? 0 : 25, 0]); }}
              items={[
                { id: "obsidian", label: "Graph 3D (Obsidian)" },
                { id: "topology", label: "System Blocks 3D", icon: <IconCube class="ui-icon sm" /> },
                { id: "code_city", label: "Code City 3D" },
              ]}
            />
            <SearchInput
              style="width:165px"
              placeholder="Find 3D node..."
              value={nodeQuery()}
              onInput={setNodeQuery}
              onEnter={() => {
                const first = matchingIds() ? Array.from(matchingIds()!)[0] : null;
                const b = first ? boxMap().get(first) : null;
                if (b) focusBox(b);
              }}
            />
          </div>

          <div class="filter-group">
            <ChipTabs
              ariaLabel="Label visibility"
              value={labelMode()}
              onChange={setLabelMode}
              items={[{ id: "smart", label: "Smart" }, { id: "all", label: "All" }, { id: "hover", label: "Hover" }]}
            />
            <div class="cam-presets">
              <For each={(["iso", "top", "front"] as const)}>
                {(p) => <button type="button" class="tb sm g" onClick={() => setCameraPreset(p)}>{p[0].toUpperCase() + p.slice(1)}</button>}
              </For>
              <button type="button" class="tb sm g" title="Zoom Out" onClick={() => setZoom((z) => Math.max(0.25, z * 0.85))}>−</button>
              <span class="cam-zoom-readout">{Math.round(zoom() * 100)}%</span>
              <button type="button" class="tb sm g" title="Zoom In" onClick={() => setZoom((z) => Math.min(6, z * 1.18))}>+</button>
              <button type="button" class={`chip ${autoSpin() ? "on" : ""}`} onClick={() => setAutoSpin((v) => !v)}>Orbit</button>
              <button type="button" class="tb sm" title="Fit & Reset Camera (R)" onClick={() => setCameraPreset("fit")}>
                <IconRefresh class="ui-icon sm" />Fit
              </button>
            </div>
          </div>
        </div>

        <canvas
          ref={canvasEl}
          tabIndex={0}
          class="model3d-canvas"
          onContextMenu={(e) => e.preventDefault()}
          onPointerDown={(e) => {
            e.currentTarget.focus();
            pointerMoved = false;
            lastX = e.clientX; lastY = e.clientY;
            // Right-click OR Left-click = full 360°x360° free look/orbit; Middle-click OR Shift+Drag = Pan!
            dragMode = e.button === 1 || e.shiftKey ? "pan" : "orbit";
            e.currentTarget.setPointerCapture(e.pointerId);
          }}
          onPointerMove={(e) => {
            if (dragMode !== "none") {
              const dx = e.clientX - lastX, dy = e.clientY - lastY;
              if (Math.abs(dx) > 2 || Math.abs(dy) > 2) pointerMoved = true;
              lastX = e.clientX; lastY = e.clientY;
              if (dragMode === "pan") {
                const panStep = 1.25 / Math.max(0.35, zoom());
                const [cy, sy, cp, sp] = [Math.cos(yaw()), Math.sin(yaw()), Math.cos(pitch()), Math.sin(pitch())];
                setCamTarget(([tx, ty, tz]) => [
                  tx - (dx * cy + dy * sy * sp) * panStep,
                  ty + dy * cp * panStep,
                  tz + (dx * sy - dy * cy * sp) * panStep,
                ]);
              } else {
                // Full unrestricted 360° X & 360° Y rotation (can go straight overhead, flip underneath, anywhere!)
                setYaw((y) => y + dx * 0.0085);
                setPitch((p) => p + dy * 0.0085);
              }
            } else {
              const hit = pickAt(e.clientX, e.clientY);
              if (hit !== hoveredId()) setHoveredId(hit);
            }
          }}
          onPointerUp={(e) => {
            const wasLeftClick = e.button === 0 && !pointerMoved;
            dragMode = "none";
            if (e.currentTarget.hasPointerCapture(e.pointerId)) e.currentTarget.releasePointerCapture(e.pointerId);
            if (wasLeftClick) {
              const hit = pickAt(e.clientX, e.clientY);
              if (hit) setSelectedId(hit);
            }
          }}
          onWheel={(e) => { e.preventDefault(); setZoom((z) => Math.max(0.25, Math.min(6, z * (e.deltaY > 0 ? 0.9 : 1.11)))); }}
          onDblClick={(e) => {
            const hit = pickAt(e.clientX, e.clientY);
            const b = hit ? boxMap().get(hit) : null;
            if (b?.isFileLeaf && b.relPath) props.onOpenFile(b.relPath, 1);
            else if (b) focusBox(b);
            else setCameraPreset("fit");
          }}
        />

        <div class="model3d-legend">
          <span>Right/Left-drag: Free 360°×360° Look · WASD + Space/E/Q: Fly 3D · Middle/Shift-drag: Pan · Scroll: Zoom · R: Reset</span>
          <div class="badge-row">
            <For each={[["#48d89e", "Active"], ["#5ba9de", "Frontend"], ["#4b9ec2", "Backend"], ["#36b88e", "Database"], ["#d99ad8", "API"], ["#9aa2b2", "Module/File"]] as const}>
              {([c, label]) => <span class="legend-dot"><i style={{ background: c }} />{label}</span>}
            </For>
          </div>
        </div>
      </div>

      <Show when={selectedBox()}>
        {(sel) => (
          <div class="model3d-sidebar">
            <SurfaceCard
              class="model3d-detail"
              interactive={false}
              active={sel().active}
              status={sel().active ? "running" : "idle"}
              title={sel().label}
              subtitle={sel().relPath ? `${sel().relPath} · ${sel().subtitle}` : sel().subtitle}
              badges={
                <>
                  <Badge tone="accent">{sel().kind}</Badge>
                  <Badge tone={sel().active ? "running" : "default"}>{sel().active ? "RUNNING" : "IDLE"}</Badge>
                  <Show when={sel().port}>{(p) => <Badge>:{p()}</Badge>}</Show>
                  <Show when={sel().runtime}>{(rt) => <Badge>{rt()}</Badge>}</Show>
                </>
              }
              footerLeft={<button type="button" class="tb sm g" onClick={() => focusBox(sel())}>Focus 3D</button>}
              footerRight={
                <>
                  <Show when={sel().relPath}>
                    {(rp) => (
                      <button
                        type="button"
                        class="tb sm"
                        onClick={() => sel().isFileLeaf ? props.onOpenFile(rp(), 1) : props.onFilterFilesByPrefix(rp())}
                      >
                        <IconFileCode class="ui-icon sm" />
                        {sel().isFileLeaf ? "Open File" : "Files"}
                      </button>
                    )}
                  </Show>
                  <Show when={sel().endpointsCount > 0}>
                    <button type="button" class="tb sm pri" onClick={() => props.onOpenApiForPrefix(sel().relPath ?? "")}>
                      <IconApi class="ui-icon sm" />API ({sel().endpointsCount})
                    </button>
                  </Show>
                </>
              }
            >
              <Show when={sel().command}>{(cmd) => <div class="zone-cmd-box" title={cmd()}><code>{cmd()}</code></div>}</Show>
              <Show when={sel().active && (sel().memoryMb > 0 || sel().cpuPercent > 0)}>
                <div class="zone-live-strip">
                  <span>Live RAM: <strong>{Math.round(sel().memoryMb)} MB</strong></span>
                  <span>CPU: <strong>{sel().cpuPercent.toFixed(1)}%</strong></span>
                </div>
              </Show>

              <dl class="kv-table">
                <dt>Files</dt><dd>{formatCount(sel().files)}</dd>
                <dt>Code Lines</dt>
                <dd>{formatCount(sel().codeLines)} LOC <Show when={sel().files > 0}><span class="dim-bytes">(~{Math.round(sel().codeLines / sel().files)}/file)</span></Show></dd>
                <dt>Exact Size</dt><dd>{formatBytes(sel().bytes)} <span class="dim-bytes">({formatExactBytes(sel().bytes)})</span></dd>
                <dt>Disk Space</dt><dd>{formatBytes(sel().diskBytes)}</dd>
                <dt>REST APIs</dt><dd>{formatCount(sel().endpointsCount)} endpoint(s)</dd>
              </dl>

              <Show when={sel().codeLines > 0 || sel().bytes > 0}>
                <div class="zone-shares">
                  <div class="lang-row">
                    <div class="lang-row-head"><span class="card-path">Share of Project LOC</span><span class="card-path">{locShare(sel()).toFixed(1)}%</span></div>
                    <ResourceBar size="full" tone="accent" percent={locShare(sel())} />
                  </div>
                  <div class="lang-row">
                    <div class="lang-row-head"><span class="card-path">Share of Source Bytes</span><span class="card-path">{byteShare(sel()).toFixed(1)}%</span></div>
                    <ResourceBar size="full" color={sel().color} percent={byteShare(sel())} />
                  </div>
                </div>
              </Show>

              <Show when={sel().languages.length > 0}>
                <div class="zone-subsec">
                  <div class="section-title">LANGUAGES</div>
                  <div class="badge-row"><For each={sel().languages}>{(l) => <Badge>{l}</Badge>}</For></div>
                </div>
              </Show>

              <Show when={selectedConnections().length > 0}>
                <div class="zone-subsec">
                  <div class="section-title">CONNECTIONS ({selectedConnections().length})</div>
                  <div class="zone-link-list">
                    <For each={selectedConnections().slice(0, 12)}>
                      {(c) => (
                        <button type="button" class="zone-link-btn" onClick={() => focusBox(c.target)}>
                          <span class="zone-dir">{c.direction === "out" ? "→" : "←"}</span>
                          <span class="zone-link-name">{c.target.label}</span>
                          <Badge tone={c.active ? "running" : "default"}>{c.label}</Badge>
                        </button>
                      )}
                    </For>
                  </div>
                </div>
              </Show>

              <Show when={selectedZoneEndpoints().length > 0}>
                <div class="zone-subsec">
                  <div class="section-title">ENDPOINTS IN ZONE ({sel().endpointsCount})</div>
                  <div class="zone-link-list">
                    <For each={selectedZoneEndpoints()}>
                      {(ep) => (
                        <button type="button" class="zone-link-btn" onClick={() => props.onOpenFile(ep.source_file, ep.source_line)} title={`Open ${ep.source_file}:${ep.source_line}`}>
                          <Badge tone={httpMethodTone(ep.method)}>{ep.method}</Badge>
                          <span class="zone-link-name mono-cell">{ep.path}</span>
                        </button>
                      )}
                    </For>
                  </div>
                </div>
              </Show>

              <Show when={selectedZoneFiles().length > 0}>
                <div class="zone-subsec">
                  <div class="section-title">TOP FILES (CLICK TO OPEN IN EDITOR)</div>
                  <div class="zone-link-list">
                    <For each={selectedZoneFiles()}>
                      {(f) => (
                        <button type="button" class="zone-link-btn" onClick={() => props.onOpenFile(f.rel_path, 1)} title={`Open ${f.rel_path}`}>
                          <span class="zone-link-name mono-cell">{f.name}</span>
                          <span class="dim-bytes">{f.is_binary ? formatBytes(f.bytes) : `${formatCount(f.code_lines)}L · ${formatBytes(f.bytes)}`}</span>
                        </button>
                      )}
                    </For>
                  </div>
                </div>
              </Show>
            </SurfaceCard>
          </div>
        )}
      </Show>
    </div>
  );
}
