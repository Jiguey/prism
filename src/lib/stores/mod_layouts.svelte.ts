import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export const LAYOUTS_ID = "layouts";
export const LAYOUTS_EVENT = "module:layouts:applied";

export interface Zone {
  id: string;
  name: string;
  x: number;
  y: number;
  w: number;
  h: number;
  key: string;
  enabled: boolean;
  builtin: boolean;
}

export interface LayoutsSettings {
  gap: number;
  zones: Zone[];
  exclude_classes: string[];
}

export interface LastApplied {
  zone: string;
  class: string;
  at: number;
}

export interface LayoutsStatus {
  loaded: boolean;
  script_path: string;
  last_applied: LastApplied | null;
  error: string | null;
}

class LayoutsStore {
  settings = $state<LayoutsSettings | null>(null);
  status = $state<LayoutsStatus | null>(null);
  error = $state<string | null>(null);
  busy = $state(false);
  private unlisten: UnlistenFn | null = null;

  async load() {
    try {
      this.settings = await invoke<LayoutsSettings>("layouts_get_settings");
      await this.refresh();
    } catch (e) {
      this.error = String(e);
    }
    if (!this.unlisten) {
      this.unlisten = await listen<LastApplied>(LAYOUTS_EVENT, (ev) => {
        if (this.status) this.status.last_applied = ev.payload;
      });
    }
  }

  dispose() {
    this.unlisten?.();
    this.unlisten = null;
  }

  async refresh() {
    try {
      this.status = await invoke<LayoutsStatus>("layouts_status");
    } catch (e) {
      this.error = String(e);
    }
  }

  /** Saves, regenerates and reloads the script. */
  async save(next: LayoutsSettings) {
    this.busy = true;
    this.error = null;
    try {
      this.settings = await invoke<LayoutsSettings>("layouts_set_settings", { settings: next });
    } catch (e) {
      this.error = String(e);
    }
    await this.refresh();
    this.busy = false;
  }

  async reload() {
    this.busy = true;
    this.error = null;
    try {
      await invoke("layouts_reload");
    } catch (e) {
      this.error = String(e);
    }
    await this.refresh();
    this.busy = false;
  }

  previewJs(): Promise<string> {
    return invoke<string>("layouts_preview_js");
  }
}

export const layouts = new LayoutsStore();

export function keyParts(key: string): string[] {
  return key.split("+").map((s) => s.trim()).filter(Boolean);
}

export function ago(at: number, now = Date.now()): string {
  const s = Math.max(0, Math.round(now / 1000 - at));
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  return `${Math.floor(s / 86400)} d ago`;
}
