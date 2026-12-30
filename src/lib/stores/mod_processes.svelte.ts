import { invoke } from "@tauri-apps/api/core";

export const PROCESSES_ID = "processes";

/** One row of `processes_list()`; aggregates when grouping is on. */
export interface Proc {
  pid: number;
  parent: number | null;
  name: string;
  exe: string | null;
  cmd_short: string;
  /** Percent of the whole machine (100 = every core busy). */
  cpu_percent: number;
  mem_bytes: number;
  user_owned: boolean;
  /** Processes grouped under this one; 0 when ungrouped. */
  children: number;
  start_secs: number;
  grouped_pids: number[];
  icon_path: string | null;
}

export interface ProcessesSettings {
  group_related: boolean;
  interval_secs: number;
}

export const DEFAULT_SETTINGS: ProcessesSettings = { group_related: true, interval_secs: 2 };

export const INTERVALS = [1, 2, 5] as const;

/** Merge a partial settings object from the backend over the defaults. */
export function withDefaults(raw: Partial<ProcessesSettings> | null | undefined): ProcessesSettings {
  const r = raw ?? {};
  return {
    group_related: typeof r.group_related === "boolean" ? r.group_related : DEFAULT_SETTINGS.group_related,
    interval_secs:
      typeof r.interval_secs === "number" && Number.isFinite(r.interval_secs) && r.interval_secs >= 1
        ? r.interval_secs
        : DEFAULT_SETTINGS.interval_secs,
  };
}

/** Shape of `Processes::popover_state()`. */
export interface ProcessesPopoverState {
  count: number;
  top: Pick<Proc, "pid" | "name" | "cpu_percent" | "mem_bytes" | "user_owned">[];
}

export function listProcesses() {
  return invoke<Proc[]>("processes_list");
}

export function countProcesses() {
  return invoke<number>("processes_count");
}

export function killProcess(pid: number, force = false, group = false) {
  return invoke("processes_kill", { pid, force, group });
}

export function refreshProcessesNow() {
  return invoke("processes_refresh_now");
}

export function fmtCpu(v: number) {
  return `${v.toFixed(1)}%`;
}

export function fmtMem(bytes: number) {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  if (bytes >= 1024 ** 2) return `${Math.round(bytes / 1024 ** 2)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

class ProcessesStore {
  value = $state<Proc[] | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);
  /** pid a kill is in flight for. */
  busyPid = $state<number | null>(null);
  settings = $state<ProcessesSettings>({ ...DEFAULT_SETTINGS });

  async loadSettings() {
    try {
      const raw = await invoke<Partial<ProcessesSettings>>("get_module_settings", { id: PROCESSES_ID });
      this.settings = withDefaults(raw);
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  async load() {
    this.loading = true;
    try {
      this.value = await listProcesses();
      this.error = null;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  /** Force a backend refresh, then re-list. Falls back to a plain list
   * when the module isn't running (the snapshot is whatever was last seen). */
  async refresh() {
    this.loading = true;
    try {
      await refreshProcessesNow();
      this.error = null;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
    await this.load();
  }

  async kill(pid: number, force = false, group = false) {
    this.busyPid = pid;
    this.error = null;
    try {
      await killProcess(pid, force, group);
      // Give the process a moment to go away before re-listing.
      await new Promise((r) => setTimeout(r, 300));
      await this.refresh();
      return true;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
      return false;
    } finally {
      this.busyPid = null;
    }
  }
}

export const processes = new ProcessesStore();
