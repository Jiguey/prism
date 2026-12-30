import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface ClipboardSettings {
  clean_urls: boolean;
  /** Seconds after a copy before the clipboard is cleared; 0 = off. */
  auto_clear_secs: number;
  /** Display-only hint for the paste-as-plain shortcut. */
  plain_paste_shortcut_hint: string;
}

export const DEFAULT_SETTINGS: ClipboardSettings = {
  clean_urls: true,
  auto_clear_secs: 0,
  plain_paste_shortcut_hint: "",
};

export type HistoryKind = "cleaned" | "cleared" | "plain";

export interface HistoryItem {
  /** Unix seconds. */
  ts: number;
  kind: HistoryKind;
  before: string | null;
  after: string | null;
}

export interface ClipboardPopoverState {
  current: string | null;
  clean_urls: boolean;
  auto_clear_secs: number;
  last: HistoryItem | null;
}

export const CHANGE_EVENT = "module:clipboard:change";

/** Thin wrappers over the `clipboard_*` Tauri commands. */
export const clipboardApi = {
  current: () => invoke<string>("clipboard_current"),
  history: () => invoke<HistoryItem[]>("clipboard_history"),
  cleanNow: () => invoke<string | null>("clipboard_clean_now"),
  makePlain: () => invoke<void>("clipboard_make_plain"),
  clearNow: () => invoke<void>("clipboard_clear_now"),
  clearHistory: () => invoke<void>("clipboard_clear_history"),
  /** Subscribe to recorded items; returns the unlisten function. */
  onChange: (cb: (item: HistoryItem) => void): Promise<UnlistenFn> =>
    listen<HistoryItem>(CHANGE_EVENT, (e) => cb(e.payload)),
};

/** Page-level state for /modules/clipboard. */
class ClipboardStore {
  current = $state<string | null>(null);
  history = $state<HistoryItem[]>([]);
  error = $state<string | null>(null);
  busy = $state<string | null>(null);

  async refresh() {
    try {
      this.current = await clipboardApi.current();
    } catch {
      this.current = null;
    }
    try {
      this.history = await clipboardApi.history();
    } catch (err) {
      this.error = errText(err);
    }
  }

  push(item: HistoryItem) {
    this.history = [item, ...this.history].slice(0, 30);
  }

  /** Run an action, then refresh the preview. Returns a status message. */
  async act(name: string, fn: () => Promise<string | void>): Promise<string | null> {
    this.busy = name;
    this.error = null;
    try {
      const msg = await fn();
      await this.refresh();
      return typeof msg === "string" ? msg : null;
    } catch (err) {
      this.error = errText(err);
      return null;
    } finally {
      this.busy = null;
    }
  }
}

export const clipboardStore = new ClipboardStore();

export function errText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export function formatTime(ts: number): string {
  return new Date(ts * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}
