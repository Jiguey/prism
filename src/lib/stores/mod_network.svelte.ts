import { invoke } from "@tauri-apps/api/core";

export const NETWORK_ID = "network";

export interface NetworkSettings {
  /** Interface to watch; "" = the default route's interface. */
  interface: string;
  /** Show bit/s instead of B/s. */
  bits: boolean;
  /** Page opened by the Speed test button. */
  speed_test_url: string;
}

export const DEFAULT_SETTINGS: NetworkSettings = {
  interface: "",
  bits: false,
  speed_test_url: "https://fast.com",
};

/** Merge a partial settings object from the backend over the defaults. */
export function withDefaults(raw: Partial<NetworkSettings> | null | undefined): NetworkSettings {
  const r = raw ?? {};
  return {
    interface: typeof r.interface === "string" ? r.interface : DEFAULT_SETTINGS.interface,
    bits: typeof r.bits === "boolean" ? r.bits : DEFAULT_SETTINGS.bits,
    speed_test_url:
      typeof r.speed_test_url === "string" && r.speed_test_url.trim() !== ""
        ? r.speed_test_url
        : DEFAULT_SETTINGS.speed_test_url,
  };
}

export interface AppConns {
  name: string;
  connections: number;
}

/** Shape of `Network::popover_state()` / `network_snapshot()`. */
export interface NetworkSnapshot {
  iface: string;
  kind: "Wi-Fi" | "Ethernet" | "VPN" | string;
  ssid: string | null;
  ipv4: string | null;
  down_bps: number;
  up_bps: number;
  /** Bytes per second, oldest → newest, ≤ 60 entries each. */
  history: { down: number[]; up: number[] };
  session_rx: number;
  session_tx: number;
  /** null until the first `ss` run finished. */
  apps: AppConns[] | null;
  interfaces: string[];
  down_text: string;
  up_text: string;
  scale_max: number;
  scale_text: string;
  settings: NetworkSettings;
}

export function getSnapshot() {
  return invoke<NetworkSnapshot | null>("network_snapshot");
}

export function listInterfaces() {
  return invoke<string[]>("network_interfaces");
}

export function runSpeedTest() {
  return invoke("network_speed_test");
}

/**
 * Human rate, decimal multiples: `835 B/s`, `12 KB/s`, `1.3 MB/s`; with
 * `bits` the value is ×8 and the unit is `b/s`, `Kb/s`, `Mb/s`, `Gb/s`.
 * Mirrors `format_rate` in network.rs.
 */
export function formatRate(bytesPerSec: number, bits: boolean): string {
  const unit = bits ? "b/s" : "B/s";
  const v = Math.max(0, bits ? bytesPerSec * 8 : bytesPerSec);
  if (!Number.isFinite(v)) return `0 ${unit}`;
  if (v < 1000) return `${Math.round(v)} ${unit}`;
  if (v < 1e6) return `${Math.round(v / 1000)} K${unit}`;
  if (v < 1e9) return `${(v / 1e6).toFixed(1)} M${unit}`;
  return `${(v / 1e9).toFixed(1)} G${unit}`;
}

/** Session totals: `260 KB`, `13 MB`, `1.2 GB`. */
export function formatBytes(b: number): string {
  if (!Number.isFinite(b) || b < 0) b = 0;
  if (b < 1000) return `${Math.round(b)} B`;
  if (b < 1e6) return `${Math.round(b / 1000)} KB`;
  if (b < 1e9) return `${Math.round(b / 1e6)} MB`;
  return `${(b / 1e9).toFixed(1)} GB`;
}

/** Round up to the next 1 / 2 / 5 × 10ⁿ step, floor 1 000 B/s. */
export function niceMax(v: number): number {
  if (!Number.isFinite(v) || v <= 1000) return 1000;
  const exp = Math.floor(Math.log10(v));
  const base = 10 ** exp;
  const m = v / base;
  const step = m <= 1 ? 1 : m <= 2 ? 2 : m <= 5 ? 5 : 10;
  return step * base;
}

/** Polyline points for a series scaled to `max` in a W×H box. */
export function sparkScaled(series: number[], max: number, w = 300, h = 36): string {
  const n = series.length;
  if (n < 2) return "";
  const step = w / (n - 1);
  const m = max > 0 ? max : 1;
  return series
    .map((v, i) => `${(i * step).toFixed(1)},${(h - (Math.min(m, Math.max(0, v)) / m) * h).toFixed(1)}`)
    .join(" ");
}

export function sparkScaledFill(series: number[], max: number, w = 300, h = 36): string {
  const line = sparkScaled(series, max, w, h);
  return line ? `0,${h} ${line} ${w},${h}` : "";
}
