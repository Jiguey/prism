import { invoke } from "@tauri-apps/api/core";

export const DISKS_ID = "disks";

export interface DiskSmart {
  /** "Verified" | "Failing" | "Not supported" | "No data" */
  status: string;
  temperature_c: number | null;
  power_on_hours: number | null;
  power_cycles: number | null;
  /** NVMe only: 100 − percentage used. */
  health_percent: number | null;
  bad_sectors: number | null;
  total_written: number | null;
  total_read: number | null;
  warnings: string[];
  selftest: string | null;
}

export interface DiskEntry {
  /** UDisks block object path. */
  id: string;
  name: string;
  mount: string;
  fs_type: string;
  device: string;
  parent_device: string;
  total: number;
  available: number;
  used: number;
  percent: number;
  internal: boolean;
  removable: boolean;
  ejectable: boolean;
  model: string;
  serial: string;
  drive_path: string | null;
  read_bps: number;
  write_bps: number;
  history: { read: number[]; write: number[] };
  session_read: number;
  session_write: number;
  smart: DiskSmart | null;
}

export interface EjectableDrive {
  drive_path: string;
  name: string;
}

/** Shape of `Disks::popover_state()` / `disks_snapshot()`. */
export interface DisksSnapshot {
  disks: DiskEntry[];
  ejectable: EjectableDrive[];
  inventory_at: number;
  error: string | null;
}

export function disksSnapshot() {
  return invoke<DisksSnapshot | null>("disks_snapshot");
}
export function disksRefresh() {
  return invoke("disks_refresh");
}
export function disksEject(drivePath: string) {
  return invoke<string>("disks_eject", { drivePath });
}
export function disksEjectAll() {
  return invoke<string[]>("disks_eject_all");
}
export function disksOpen(mount: string) {
  return invoke("disks_open", { mount });
}

/** Can the user eject the drive behind this filesystem? */
export function canEject(d: DiskEntry) {
  return !!d.drive_path && (d.removable || d.ejectable || !d.internal);
}

/** Decimal sizes, one decimal for GB/TB, ".0" dropped ("494 GB", "1.8 TB"). */
export function fmtSize(bytes: number | null | undefined) {
  if (bytes == null || !Number.isFinite(bytes)) return "—";
  const one = (v: number, u: string) => `${v.toFixed(1).replace(/\.0$/, "")} ${u}`;
  if (bytes >= 1e12) return one(bytes / 1e12, "TB");
  if (bytes >= 1e9) return one(bytes / 1e9, "GB");
  if (bytes >= 1e6) return `${Math.round(bytes / 1e6)} MB`;
  if (bytes >= 1e3) return `${Math.round(bytes / 1e3)} KB`;
  return `${Math.round(bytes)} B`;
}

/** Bytes per second → "114 KB/s", "2.3 MB/s". */
export function fmtRate(bps: number | null | undefined) {
  if (bps == null || !Number.isFinite(bps)) return "—";
  if (bps >= 1e9) return `${(bps / 1e9).toFixed(1)} GB/s`;
  if (bps >= 1e6) return `${(bps / 1e6).toFixed(bps >= 1e7 ? 0 : 1)} MB/s`;
  if (bps >= 1e3) return `${Math.round(bps / 1e3)} KB/s`;
  return `${Math.round(bps)} B/s`;
}

const CAPS = [1e6, 2e6, 5e6, 1e7, 2e7, 5e7, 1e8, 2e8, 5e8, 1e9, 2e9, 5e9, 1e10];

/** "Nice" ceiling for a throughput sparkline, at least 1 MB/s. */
export function niceCap(max: number) {
  for (const c of CAPS) if (max <= c) return c;
  return CAPS[CAPS.length - 1];
}

export function fmtHours(h: number | null | undefined) {
  if (h == null) return "—";
  if (h < 48) return `${h} h`;
  const d = Math.floor(h / 24);
  if (d < 365) return `${d} d (${h.toLocaleString()} h)`;
  return `${(d / 365).toFixed(1)} y (${h.toLocaleString()} h)`;
}

export function smartTone(s: DiskSmart | null | undefined): "ok" | "warn" | "danger" | "neutral" {
  if (!s) return "neutral";
  if (s.status === "Failing") return "danger";
  if (s.status === "Verified") return s.health_percent != null && s.health_percent < 20 ? "warn" : "ok";
  return "neutral";
}

export function usageBand(percent: number) {
  return percent >= 90 ? "danger" : percent >= 75 ? "warn" : "";
}

class DisksStore {
  value = $state<DisksSnapshot | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);
  /** Last eject / action message. */
  message = $state<string | null>(null);
  /** drive_path an eject is in flight for ("*" for eject all). */
  busy = $state<string | null>(null);

  async load() {
    try {
      this.value = await disksSnapshot();
      this.error = null;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  /** Re-read the UDisks inventory now, then re-load. */
  async refresh() {
    this.loading = true;
    try {
      await disksRefresh();
      this.error = null;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
    await this.load();
  }

  async eject(drivePath: string) {
    this.busy = drivePath;
    this.message = null;
    this.error = null;
    try {
      this.message = await disksEject(drivePath);
      return true;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
      return false;
    } finally {
      this.busy = null;
      await this.load();
    }
  }

  async ejectAll() {
    this.busy = "*";
    this.message = null;
    this.error = null;
    try {
      const msgs = await disksEjectAll();
      this.message = msgs.join("\n");
      return true;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
      return false;
    } finally {
      this.busy = null;
      await this.load();
    }
  }

  async open(mount: string) {
    try {
      await disksOpen(mount);
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }
}

export const disks = new DisksStore();
