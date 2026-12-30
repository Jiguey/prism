import { invoke } from "@tauri-apps/api/core";

export interface CleanerDirEntry {
  path: string;
  name: string;
  bytes: number;
  kind: "cache" | "config" | "data";
  hint: string | null;
}

export interface CleanerScan {
  pacman_cache_bytes: number;
  pacman_cache_keep_hint: string;
  paccache_available: boolean;
  orphans: string[];
  journal_bytes: number;
  user_cache: CleanerDirEntry[];
  user_cache_total: number;
  leftovers: CleanerDirEntry[];
  scanned_at: number;
}

/** Payload of the cleaner's `popover_state()`; all null before the first scan. */
export interface CleanerPopoverState {
  reclaimable_bytes: number | null;
  orphans: number | null;
  last_scan: number | null;
}

const UNITS = ["B", "KiB", "MiB", "GiB", "TiB"];

export function formatBytes(n: number | null | undefined): string {
  if (n == null || !Number.isFinite(n)) return "—";
  let v = n;
  let i = 0;
  while (v >= 1024 && i < UNITS.length - 1) {
    v /= 1024;
    i++;
  }
  const digits = i === 0 ? 0 : v < 10 ? 2 : v < 100 ? 1 : 0;
  return `${v.toFixed(digits)} ${UNITS[i]}`;
}

function errText(err: unknown) {
  return err instanceof Error ? err.message : String(err);
}

class CleanerStore {
  scan = $state<CleanerScan | null>(null);
  scanning = $state(false);
  /** Name of the action currently running, or null. */
  busy = $state<string | null>(null);
  error = $state<string | null>(null);
  log = $state("");

  get reclaimable() {
    const s = this.scan;
    if (!s) return 0;
    const journalExcess = Math.max(0, s.journal_bytes - 200 * 1024 * 1024);
    return s.pacman_cache_bytes + journalExcess + s.user_cache_total;
  }

  async runScan() {
    this.scanning = true;
    this.error = null;
    try {
      this.scan = await invoke<CleanerScan>("cleaner_scan");
    } catch (err) {
      this.error = errText(err);
    } finally {
      this.scanning = false;
    }
  }

  private append(title: string, text: string) {
    const stamp = new Date().toLocaleTimeString();
    this.log = `${this.log}${this.log ? "\n\n" : ""}[${stamp}] ${title}\n${text}`.trimEnd();
  }

  private async act(name: string, fn: () => Promise<string>, rescan = true) {
    this.busy = name;
    this.error = null;
    try {
      const out = await fn();
      this.append(name, out || "(no output)");
      if (rescan) await this.runScan();
      return true;
    } catch (err) {
      const msg = errText(err);
      this.error = msg;
      this.append(`${name} failed`, msg);
      return false;
    } finally {
      this.busy = null;
    }
  }

  cleanPacmanCache(keep: number) {
    return this.act("Clean package cache", () => invoke<string>("cleaner_clean_pacman_cache", { keep }));
  }

  removeOrphans() {
    return this.act("Remove orphans", () => invoke<string>("cleaner_remove_orphans"));
  }

  vacuumJournal(maxSizeMb: number) {
    return this.act("Vacuum journal", () => invoke<string>("cleaner_vacuum_journal", { maxSizeMb }));
  }

  trashPaths(paths: string[]) {
    return this.act("Trash selected", () => invoke<string>("cleaner_trash_paths", { paths }));
  }

  clearLog() {
    this.log = "";
  }
}

export const cleaner = new CleanerStore();
