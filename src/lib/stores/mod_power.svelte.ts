import { invoke } from "@tauri-apps/api/core";

export const POWER_ID = "power";

export interface PowerBattery {
  name: string;
  percent: number;
  /** charging | discharging | empty | full | pending-charge | pending-discharge | unknown */
  state: string;
  status_text: string;
  time_to_empty_s: number | null;
  time_to_full_s: number | null;
  rate_w: number | null;
  health_percent: number | null;
  temperature_c: number | null;
  vendor: string;
  model: string;
}

export interface PowerPeripheral {
  kind: string;
  name: string;
  percent: number;
  state: string;
}

export interface PowerProfiles {
  active: string;
  available: string[];
}

/** Shape of `Power::popover_state()` / `power_snapshot()`. */
export interface PowerSnapshot {
  has_battery: boolean;
  on_battery: boolean;
  lid_closed: boolean | null;
  line_power: boolean | null;
  batteries: PowerBattery[];
  peripherals: PowerPeripheral[];
  ups: PowerBattery[];
  profiles: PowerProfiles | null;
  cpu_power_w: number | null;
  history: { watts: number[]; percent: number[] };
}

export const LOW_BATTERY = 20;

export function getSnapshot() {
  return invoke<PowerSnapshot | null>("power_snapshot");
}

export function setProfile(name: string) {
  return invoke<void>("power_set_profile", { name });
}

export function profileLabel(id: string): string {
  switch (id) {
    case "power-saver":
      return "Power saver";
    case "balanced":
      return "Balanced";
    case "performance":
      return "Performance";
    default:
      return id.replace(/-/g, " ").replace(/^./, (c) => c.toUpperCase());
  }
}

export function formatWatts(w: number | null | undefined): string {
  if (w == null || !Number.isFinite(w)) return "—";
  return w >= 100 ? `${Math.round(w)} W` : `${w.toFixed(1)} W`;
}

export function formatPercent(p: number): string {
  const v = Number.isFinite(p) ? Math.min(100, Math.max(0, p)) : 0;
  return Math.abs(v - Math.round(v)) < 0.05 ? `${Math.round(v)}%` : `${v.toFixed(1)}%`;
}

export function isLow(p: { percent: number; state: string }): boolean {
  return p.percent < LOW_BATTERY && p.state !== "charging" && p.state !== "full";
}

export function stateLabel(state: string): string {
  switch (state) {
    case "charging":
      return "Charging";
    case "discharging":
      return "In use";
    case "full":
      return "Full";
    case "empty":
      return "Empty";
    case "pending-charge":
      return "Not charging";
    default:
      return "";
  }
}

export function sparkPath(series: number[], max: number, w = 300, h = 36): string {
  const n = series.length;
  if (n < 2) return "";
  const step = w / (n - 1);
  const m = max > 0 ? max : 1;
  return series
    .map((v, i) => `${(i * step).toFixed(1)},${(h - (Math.min(m, Math.max(0, v)) / m) * h).toFixed(1)}`)
    .join(" ");
}

export function sparkFill(series: number[], max: number, w = 300, h = 36): string {
  const line = sparkPath(series, max, w, h);
  return line ? `0,${h} ${line} ${w},${h}` : "";
}
