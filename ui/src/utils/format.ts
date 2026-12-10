export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return unit === 0 ? `${Math.round(value)} B` : `${value.toFixed(value >= 100 ? 0 : value >= 10 ? 1 : 2)} ${units[unit]}`;
}

export function formatExactBytes(bytes: number): string {
  return `${Math.max(0, Math.round(bytes)).toLocaleString()} B`;
}

export function formatCount(n: number): string {
  return Math.max(0, Math.round(n)).toLocaleString();
}

export function languageColor(lang: string): string {
  const key = lang.toLowerCase();
  if (key.includes("typescript") || key === "tsx") return "#2b7489";
  if (key.includes("javascript") || key === "jsx") return "#d69e18";
  if (key.includes("java") || key.includes("kotlin")) return "#c75d2c";
  if (key.includes("rust")) return "#b6482b";
  if (key.includes("python")) return "#3572a5";
  if (key.includes("html") || key.includes("astro")) return "#d45331";
  if (key.includes("css") || key.includes("scss")) return "#563d7c";
  if (key.includes("sql")) return "#1b8a6b";
  if (key.includes("json") || key.includes("yaml") || key.includes("toml")) return "#5d7484";
  if (key.includes("go")) return "#00add8";
  if (key.includes("shell") || key.includes("batch")) return "#3d8b40";
  if (key.includes("markdown")) return "#305f79";
  return "#4d7891";
}
