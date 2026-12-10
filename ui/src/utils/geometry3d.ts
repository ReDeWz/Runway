import type { ProjectInspection, TopologyNode3D } from "../types";
import { languageColor } from "./format";

export type Model3DMode = "obsidian" | "topology" | "code_city";

export interface Box3D {
  id: string;
  label: string;
  subtitle: string;
  kind: string;
  layer: number;
  relPath: string | null;
  x: number;
  y: number;
  z: number;
  w: number;
  h: number;
  d: number;
  radius: number; // used in Obsidian 3D circle graph
  degree: number; // connection count
  color: string;
  active: boolean;
  files: number;
  bytes: number;
  diskBytes: number;
  codeLines: number;
  port?: number | null;
  memoryMb: number;
  cpuPercent: number;
  runtime: string | null;
  command: string | null;
  languages: string[];
  endpointsCount: number;
  isFileLeaf?: boolean;
}

export interface GraphEdge3D {
  from: string;
  to: string;
  label: string;
  active: boolean;
}

export interface LayerPlatform {
  layer: number;
  title: string;
  minX: number;
  maxX: number;
  minZ: number;
  maxZ: number;
  accent: string;
}

export interface Projected {
  x: number;
  y: number;
  depth: number; // distance from camera (smaller = closer)
  persp: number;
}

const LAYER_META: Record<number, { title: string; accent: string }> = {
  0: { title: "DATA LAYER", accent: "#3cc497" },
  1: { title: "BACKEND & WORKERS", accent: "#4b9ec2" },
  2: { title: "FRONTEND & APPS", accent: "#56a8dc" },
  3: { title: "CODE MODULES", accent: "#8d99ae" },
};

const KIND_COLORS: Record<string, string> = {
  database: "#36b88e",
  backend: "#4b9ec2",
  frontend: "#5ba9de",
  static: "#52a882",
  worker: "#d99238",
  controller: "#c985d8",
  file: "#9aa2b2",
};

export const kindColor = (kind: string) => KIND_COLORS[kind] ?? "#8d99ae";

export function shadeHex(hex: string, factor: number): string {
  const c = hex.replace("#", "");
  if (c.length !== 6) return hex;
  const ch = (i: number) => Math.min(255, Math.max(0, Math.round(parseInt(c.slice(i, i + 2), 16) * factor)));
  return `rgb(${ch(0)},${ch(2)},${ch(4)})`;
}

/**
 * Right-handed full 360° x 360° 3D projection around a movable 3D camera target (tx, ty, tz).
 * Camera sits at +camDist along rotated Z axis looking toward target:
 * - Positive pitch rotates camera UP above the scene (looking straight down at +90°, full flip past 90°).
 * - Larger zCam = CLOSER to camera => smaller depth = larger perspective & drawn ON TOP!
 */
export function projectPoint(
  x: number,
  y: number,
  z: number,
  tx: number,
  ty: number,
  tz: number,
  cx: number,
  cy: number,
  scale: number,
  cosY: number,
  sinY: number,
  cosP: number,
  sinP: number,
  camDist = 980
): Projected {
  const rx = x - tx;
  const ry = y - ty;
  const rz = z - tz;
  const x1 = rx * cosY - rz * sinY;
  const z1 = rx * sinY + rz * cosY;
  const yCam = ry * cosP - z1 * sinP;
  const zCam = ry * sinP + z1 * cosP;
  const depth = camDist - zCam;
  const persp = camDist / Math.max(120, depth);
  return { x: cx + x1 * persp * scale, y: cy - yCam * persp * scale, depth, persp };
}

export function fillStrokeQuad(
  ctx: CanvasRenderingContext2D,
  pts: ReadonlyArray<{ x: number; y: number }>,
  fill: string,
  stroke?: string,
  lineWidth = 1
) {
  ctx.beginPath();
  ctx.moveTo(pts[0].x, pts[0].y);
  for (let i = 1; i < pts.length; i++) ctx.lineTo(pts[i].x, pts[i].y);
  ctx.closePath();
  ctx.fillStyle = fill;
  ctx.fill();
  if (stroke) {
    ctx.strokeStyle = stroke;
    ctx.lineWidth = lineWidth;
    ctx.stroke();
  }
}

/** Deterministic hash in [0, 1) so 3D graph layouts stay stable across renders. */
function hash01(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return ((h >>> 0) % 10000) / 10000;
}

/** Build Obsidian-style 3D spherical force-directed node constellation (circles + web edges). */
function buildObsidianGraph3D(rep: ProjectInspection): {
  boxes: Box3D[];
  edges: GraphEdge3D[];
  platforms: LayerPlatform[];
  extent: number;
} {
  const nodes: Box3D[] = [];
  const edges: GraphEdge3D[] = [];
  const edgeKeys = new Set<string>();
  const addEdge = (from: string, to: string, label: string, active = false) => {
    if (from === to) return;
    const key = from < to ? `${from}|${to}` : `${to}|${from}`;
    if (edgeKeys.has(key)) return;
    edgeKeys.add(key);
    edges.push({ from, to, label, active });
  };

  // 1. Core architecture nodes (services, DBs, modules) from Rust topology
  const byId = new Map<string, Box3D>();
  for (const n of rep.nodes_3d) {
    const b: Box3D = {
      id: n.id, label: n.label, subtitle: n.subtitle, kind: n.kind, layer: n.layer,
      relPath: n.rel_path ?? null, x: 0, y: 0, z: 0, w: 40, h: 40, d: 40,
      radius: 10, degree: 0,
      color: n.active ? "#48d89e" : kindColor(n.kind), active: n.active,
      files: n.files, bytes: n.bytes, diskBytes: n.disk_bytes, codeLines: n.code_lines,
      port: n.port, memoryMb: n.memory_mb, cpuPercent: n.cpu_percent,
      runtime: n.runtime ?? null, command: n.command ?? null,
      languages: n.languages ?? [], endpointsCount: n.endpoints_count ?? 0,
    };
    nodes.push(b);
    byId.set(b.id, b);
  }
  for (const e of rep.edges_3d) {
    if (byId.has(e.from) && byId.has(e.to)) addEdge(e.from, e.to, e.label, e.active);
  }

  // 2. Add top REST API controller groups & key source files around their parent modules (rich Obsidian web!)
  const moduleNodes = nodes.filter((n) => n.relPath && n.relPath !== "(root)");
  const findOwner = (relPath: string): Box3D | undefined => {
    const low = relPath.toLowerCase();
    let best: Box3D | undefined;
    for (const m of moduleNodes) {
      const mp = m.relPath!.toLowerCase();
      if ((low === mp || low.startsWith(`${mp}/`)) && (!best || mp.length > best.relPath!.length)) best = m;
    }
    return best ?? nodes[0];
  };

  // Top REST controller groups (up to 16)
  const ctrlMap = new Map<string, { file: string; count: number; framework: string }>();
  for (const ep of rep.api_endpoints) {
    const cur = ctrlMap.get(ep.group) ?? { file: ep.source_file, count: 0, framework: ep.framework };
    cur.count += 1;
    ctrlMap.set(ep.group, cur);
  }
  const topCtrls = Array.from(ctrlMap.entries()).sort((a, b) => b[1].count - a[1].count).slice(0, 16);
  for (const [group, info] of topCtrls) {
    const id = `api:${group}`;
    if (byId.has(id)) continue;
    const owner = findOwner(info.file);
    const b: Box3D = {
      id, label: group, subtitle: `${info.framework} · ${info.count} endpoints`, kind: "controller", layer: 2,
      relPath: info.file, x: 0, y: 0, z: 0, w: 28, h: 28, d: 28, radius: 7, degree: 0,
      color: "#d99ad8", active: false, files: 1, bytes: 0, diskBytes: 0, codeLines: 0,
      port: null, memoryMb: 0, cpuPercent: 0, runtime: info.framework, command: null,
      languages: [info.framework], endpointsCount: info.count, isFileLeaf: true,
    };
    nodes.push(b);
    byId.set(id, b);
    if (owner) addEdge(owner.id, id, "API", owner.active);
  }

  // Top largest source files (fill up to ~68 nodes total so the constellation feels rich yet airy)
  const budget = Math.max(0, 68 - nodes.length);
  const topFiles = rep.files
    .filter((f) => !f.is_binary && !f.is_artifact && f.code_lines > 15)
    .slice()
    .sort((a, b) => b.code_lines - a.code_lines)
    .slice(0, budget);

  for (const f of topFiles) {
    const id = `file:${f.rel_path}`;
    if (byId.has(id)) continue;
    const owner = findOwner(f.rel_path);
    const b: Box3D = {
      id, label: f.name, subtitle: `${f.language} · ${f.code_lines} LOC`, kind: f.language, layer: 3,
      relPath: f.rel_path, x: 0, y: 0, z: 0, w: 22, h: 22, d: 22, radius: 5, degree: 0,
      color: languageColor(f.language), active: false, files: 1, bytes: f.bytes, diskBytes: f.disk_bytes,
      codeLines: f.code_lines, port: null, memoryMb: 0, cpuPercent: 0, runtime: f.language, command: null,
      languages: [f.language], endpointsCount: 0, isFileLeaf: true,
    };
    nodes.push(b);
    byId.set(id, b);
    if (owner) addEdge(owner.id, id, f.language, false);
  }

  // Ensure every cluster is connected into one cohesive Obsidian neural web (no detached islands!)
  const degreeMap = new Map<string, number>();
  const adj = new Map<string, string[]>();
  const linkAdj = (a: string, b: string) => {
    (adj.get(a) ?? (adj.set(a, []), adj.get(a)!)).push(b);
    (adj.get(b) ?? (adj.set(b, []), adj.get(b)!)).push(a);
  };
  for (const e of edges) {
    degreeMap.set(e.from, (degreeMap.get(e.from) ?? 0) + 1);
    degreeMap.set(e.to, (degreeMap.get(e.to) ?? 0) + 1);
    linkAdj(e.from, e.to);
  }
  const primaryHub = nodes
    .filter((n) => !n.isFileLeaf)
    .sort((a, b) => (degreeMap.get(b.id) ?? 0) - (degreeMap.get(a.id) ?? 0))[0] ?? nodes[0];
  if (primaryHub) {
    const visited = new Set<string>();
    const bfs = (start: string) => {
      const q = [start];
      visited.add(start);
      while (q.length) {
        const cur = q.shift()!;
        for (const nxt of adj.get(cur) ?? []) {
          if (!visited.has(nxt)) { visited.add(nxt); q.push(nxt); }
        }
      }
    };
    bfs(primaryHub.id);
    // Bridge each disconnected component's highest-degree non-leaf node into primaryHub
    const nonLeaves = nodes.filter((n) => !n.isFileLeaf).sort((a, b) => (degreeMap.get(b.id) ?? 0) - (degreeMap.get(a.id) ?? 0));
    for (const n of [...nonLeaves, ...nodes]) {
      if (visited.has(n.id)) continue;
      addEdge(primaryHub.id, n.id, "workspace", false);
      linkAdj(primaryHub.id, n.id);
      degreeMap.set(n.id, (degreeMap.get(n.id) ?? 0) + 1);
      degreeMap.set(primaryHub.id, (degreeMap.get(primaryHub.id) ?? 0) + 1);
      bfs(n.id);
    }
  }

  // 3. Initial Fibonacci sphere placement + 80 iterations of 3D force-directed spring relaxation (< 3ms!)
  const count = Math.max(1, nodes.length);
  const golden = Math.PI * (3 - Math.sqrt(5));
  const initR = 215 + Math.sqrt(count) * 32;
  const maxLoc = Math.max(100, ...nodes.map((n) => n.codeLines));

  nodes.forEach((n, i) => {
    n.degree = degreeMap.get(n.id) ?? 0;
    const locBoost = Math.log10(Math.max(10, n.codeLines) + 1) / Math.log10(maxLoc + 10);
    n.radius = n.isFileLeaf
      ? 3.8 + Math.min(3.8, locBoost * 3.5)
      : Math.max(6.2, Math.min(15.5, 6.2 + Math.sqrt(n.degree) * 1.9 + locBoost * 3.6));
    const yNorm = 1 - (i / Math.max(1, count - 1)) * 2;
    const rRing = Math.sqrt(Math.max(0, 1 - yNorm * yNorm));
    const theta = golden * i + hash01(n.id) * 0.5;
    const radial = n.isFileLeaf ? initR * 1.12 : initR * (0.42 + (n.layer / 4) * 0.45);
    n.x = Math.cos(theta) * rRing * radial;
    n.y = yNorm * radial * 0.78;
    n.z = Math.sin(theta) * rRing * radial;
  });

  const idxOf = new Map(nodes.map((n, i) => [n.id, i]));
  const vx = new Float32Array(count);
  const vy = new Float32Array(count);
  const vz = new Float32Array(count);
  const repulse = 7600;
  const springK = 0.028;
  const restLen = 132;

  for (let iter = 0; iter < 80; iter++) {
    const damp = 0.82;
    for (let i = 0; i < count; i++) {
      const a = nodes[i];
      // Gentle center gravity so nodes spread smoothly across the whole viewport
      vx[i] -= a.x * 0.0028;
      vy[i] -= a.y * 0.0028;
      vz[i] -= a.z * 0.0028;
      for (let j = i + 1; j < count; j++) {
        const b = nodes[j];
        const dx = a.x - b.x;
        const dy = a.y - b.y;
        const dz = a.z - b.z;
        const d2 = dx * dx + dy * dy + dz * dz + 160;
        const f = repulse / d2;
        const inv = 1 / Math.sqrt(d2);
        vx[i] += dx * inv * f; vy[i] += dy * inv * f; vz[i] += dz * inv * f;
        vx[j] -= dx * inv * f; vy[j] -= dy * inv * f; vz[j] -= dz * inv * f;
      }
    }
    for (const e of edges) {
      const ia = idxOf.get(e.from);
      const ib = idxOf.get(e.to);
      if (ia === undefined || ib === undefined) continue;
      const a = nodes[ia];
      const b = nodes[ib];
      const dx = b.x - a.x;
      const dy = b.y - a.y;
      const dz = b.z - a.z;
      const dist = Math.sqrt(dx * dx + dy * dy + dz * dz) + 0.01;
      const target = (a.isFileLeaf || b.isFileLeaf) ? restLen * 0.85 : restLen * 1.35;
      const pull = (dist - target) * springK;
      const fx = (dx / dist) * pull, fy = (dy / dist) * pull, fz = (dz / dist) * pull;
      vx[ia] += fx; vy[ia] += fy; vz[ia] += fz;
      vx[ib] -= fx; vy[ib] -= fy; vz[ib] -= fz;
    }
    for (let i = 0; i < count; i++) {
      vx[i] *= damp; vy[i] *= damp; vz[i] *= damp;
      nodes[i].x += Math.max(-18, Math.min(18, vx[i]));
      nodes[i].y += Math.max(-18, Math.min(18, vy[i]));
      nodes[i].z += Math.max(-18, Math.min(18, vz[i]));
    }
  }

  // Re-center constellation around (0, 0, 0)
  let mx = 0, my = 0, mz = 0;
  for (const n of nodes) { mx += n.x; my += n.y; mz += n.z; }
  mx /= count; my /= count; mz /= count;
  let extent = 260;
  for (const n of nodes) {
    n.x -= mx; n.y -= my; n.z -= mz;
    extent = Math.max(extent, Math.hypot(n.x, n.y, n.z) + 60);
  }
  return { boxes: nodes, edges, platforms: [], extent };
}

export function buildSceneGeometry(
  rep: ProjectInspection,
  mode: Model3DMode
): { boxes: Box3D[]; edges: GraphEdge3D[]; platforms: LayerPlatform[]; extent: number } {
  if (mode === "obsidian") return buildObsidianGraph3D(rep);

  if (mode === "topology") {
    const grouped = new Map<number, TopologyNode3D[]>();
    for (const n of rep.nodes_3d) {
      const list = grouped.get(n.layer) ?? [];
      list.push(n);
      grouped.set(n.layer, list);
    }
    const layers = Array.from(grouped.keys()).sort((a, b) => a - b);
    const maxLoc = Math.max(100, ...rep.nodes_3d.map((n) => n.code_lines));
    const boxes: Box3D[] = [];
    const platforms: LayerPlatform[] = [];
    const maxPerRow = 5;
    const xStep = 136;
    const rowStep = 112;
    const layerGap = 105;

    const specs = layers.map((layer) => {
      const nodes = grouped.get(layer) ?? [];
      const rows = Math.max(1, Math.ceil(nodes.length / maxPerRow));
      return { layer, nodes, depth: (rows - 1) * rowStep + 92 };
    });
    const totalZ = specs.reduce((a, s) => a + s.depth, 0) + Math.max(0, specs.length - 1) * layerGap;
    let cursorZ = -totalZ / 2;
    let extent = Math.max(280, totalZ / 2 + 80);

    for (const spec of specs) {
      let minX = Infinity, maxX = -Infinity;
      spec.nodes.forEach((n, idx) => {
        const row = Math.floor(idx / maxPerRow);
        const itemsInRow = Math.min(maxPerRow, spec.nodes.length - row * maxPerRow);
        const col = idx - row * maxPerRow;
        const x = (col - (itemsInRow - 1) / 2) * xStep;
        const z = cursorZ + 46 + row * rowStep;
        const locFactor = Math.log10(Math.max(10, n.code_lines) + 1) / Math.log10(maxLoc + 10);
        const h = Math.max(30, Math.min(150, 30 + locFactor * 88 + (n.memory_mb > 0 ? Math.min(34, n.memory_mb / 18) : 0)));
        const w = n.kind === "module" ? 58 : 74;
        const d = n.kind === "module" ? 54 : 66;
        minX = Math.min(minX, x - w / 2 - 36);
        maxX = Math.max(maxX, x + w / 2 + 36);
        extent = Math.max(extent, Math.abs(x) + 110, Math.abs(z) + 110);

        boxes.push({
          id: n.id, label: n.label, subtitle: n.subtitle, kind: n.kind, layer: n.layer,
          relPath: n.rel_path ?? null, x, y: 0, z, w, h, d, radius: 12, degree: 0,
          color: n.active ? "#36b88e" : kindColor(n.kind), active: n.active,
          files: n.files, bytes: n.bytes, diskBytes: n.disk_bytes, codeLines: n.code_lines,
          port: n.port, memoryMb: n.memory_mb, cpuPercent: n.cpu_percent,
          runtime: n.runtime ?? null, command: n.command ?? null,
          languages: n.languages ?? [], endpointsCount: n.endpoints_count ?? 0,
        });
      });
      if (spec.nodes.length > 0) {
        const meta = LAYER_META[spec.layer] ?? { title: `LAYER ${spec.layer}`, accent: "#8d99ae" };
        platforms.push({
          layer: spec.layer, title: meta.title, accent: meta.accent,
          minX: Math.min(minX, -110), maxX: Math.max(maxX, 110),
          minZ: cursorZ - 26, maxZ: cursorZ + spec.depth + 26,
        });
      }
      cursorZ += spec.depth + layerGap;
    }
    return { boxes, edges: rep.edges_3d, platforms, extent };
  }

  // Code City 3D mode
  const items =
    rep.modules.length >= 2
      ? rep.modules.slice(0, 24).map((m) => ({
          id: `mod:${m.rel_path}`, label: m.name, subtitle: `${m.primary_language} · ${m.files} files`,
          kind: m.primary_language, relPath: m.rel_path, files: m.files, bytes: m.bytes,
          codeLines: m.code_lines, color: languageColor(m.primary_language),
        }))
      : rep.files.filter((f) => !f.is_artifact).slice(0, 24).map((f) => ({
          id: `file:${f.rel_path}`, label: f.name, subtitle: f.rel_path, kind: f.language,
          relPath: f.rel_path, files: 1, bytes: f.bytes, codeLines: Math.max(1, f.code_lines),
          color: languageColor(f.language),
        }));

  const cols = Math.max(1, Math.ceil(Math.sqrt(items.length)));
  const rows = Math.max(1, Math.ceil(items.length / cols));
  const maxLoc = Math.max(50, ...items.map((i) => i.codeLines));
  const maxBytes = Math.max(1024, ...items.map((i) => i.bytes));
  let extent = 280;

  const boxes: Box3D[] = items.map((it, idx) => {
    const x = ((idx % cols) - (cols - 1) / 2) * 112;
    const z = (Math.floor(idx / cols) - (rows - 1) / 2) * 112;
    extent = Math.max(extent, Math.abs(x) + 100, Math.abs(z) + 100);
    const fp = 42 + Math.min(34, Math.sqrt(it.bytes / maxBytes) * 34);
    const h = 24 + Math.min(155, (Math.log10(it.codeLines + 10) / Math.log10(maxLoc + 10)) * 150);
    const rpLow = it.relPath.toLowerCase();
    const epCount = rep.api_endpoints.filter((e) =>
      it.relPath === "(root)" ? !e.source_file.includes("/") : e.source_file.toLowerCase().startsWith(rpLow)
    ).length;

    return {
      id: it.id, label: it.label, subtitle: it.subtitle, kind: it.kind, layer: 3, relPath: it.relPath,
      x, y: 0, z, w: fp, h, d: fp, radius: 10, degree: 0, color: it.color, active: false, files: it.files,
      bytes: it.bytes, diskBytes: Math.ceil(it.bytes / 4096) * 4096, codeLines: it.codeLines,
      port: null, memoryMb: 0, cpuPercent: 0, runtime: it.kind, command: null,
      languages: [it.kind], endpointsCount: epCount,
    };
  });
  return { boxes, edges: [], platforms: [], extent };
}
