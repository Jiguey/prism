import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { modules } from "$lib/stores/modules.svelte";

export const UPDATES_EVENT = "module:updates:report";
export const UPDATES_ID = "updates";

export type UpdateSource = "pacman" | "aur" | "flatpak";
export type UpgradeTarget = "all" | UpdateSource;

export interface Upd {
  name: string;
  old: string;
  new: string;
  source: UpdateSource;
}

export interface UpdatesReport {
  checked_at: number;
  pacman: Upd[];
  aur: Upd[];
  flatpak: Upd[];
  errors: string[];
}

export interface UpdatesSettings {
  check_interval_mins: number;
  include_aur: boolean;
  include_flatpak: boolean;
  terminal: string;
}

export const DEFAULT_SETTINGS: UpdatesSettings = {
  check_interval_mins: 60,
  include_aur: true,
  include_flatpak: true,
  terminal: "",
};

/** Popover state as produced by the module's `popover_state()`. */
export interface UpdatesPopoverState {
  total: number;
  pacman: number;
  aur: number;
  flatpak: number;
  checked_at: number | null;
  top: string[];
  errors: string[];
}

export function formatCheckedAt(ts: number | null | undefined): string {
  if (!ts) return "never";
  const d = new Date(ts * 1000);
  const diff = Math.round((Date.now() - d.getTime()) / 1000);
  if (diff < 60) return "just now";
  if (diff < 3600) return `${Math.floor(diff / 60)} min ago`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} h ago`;
  return d.toLocaleString();
}

class UpdatesStore {
  report = $state<UpdatesReport | null>(null);
  checking = $state(false);
  error = $state<string | null>(null);
  /** Upgrade target currently being launched, if any. */
  upgrading = $state<UpgradeTarget | null>(null);

  get total() {
    const r = this.report;
    return r ? r.pacman.length + r.aur.length + r.flatpak.length : 0;
  }

  async load() {
    try {
      this.report = await invoke<UpdatesReport | null>("updates_report");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  async checkNow() {
    if (this.checking) return;
    this.checking = true;
    this.error = null;
    try {
      this.report = await invoke<UpdatesReport>("updates_check_now");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.checking = false;
    }
  }

  async upgrade(what: UpgradeTarget) {
    this.upgrading = what;
    this.error = null;
    try {
      await invoke("updates_run_upgrade", { what });
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.upgrading = null;
    }
  }

  async getSettings(): Promise<UpdatesSettings> {
    const s = await modules.getSettings<Partial<UpdatesSettings>>(UPDATES_ID);
    return { ...DEFAULT_SETTINGS, ...(s ?? {}) };
  }

  saveSettings(s: UpdatesSettings) {
    return modules.setSettings(UPDATES_ID, s);
  }

  /** Follow background reports; returns the unsubscribe function. */
  subscribe(): () => void {
    let unlisten: UnlistenFn | null = null;
    let cancelled = false;
    listen<UpdatesReport>(UPDATES_EVENT, (e) => {
      this.report = e.payload;
    }).then((fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }
}

export const updates = new UpdatesStore();
