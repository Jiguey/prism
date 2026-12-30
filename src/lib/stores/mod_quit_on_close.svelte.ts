import { invoke } from "@tauri-apps/api/core";

export const QUIT_ON_CLOSE_ID = "quit-on-close";

export interface QuitOnCloseSettings {
  mode: "allowlist" | "all_except";
  apps: string[];
  grace_ms: number;
  protected: string[];
}

export interface LogEntry {
  at: number;
  class: string;
  pid: number;
  action: string;
}

export interface QuitOnCloseStatus {
  loaded: boolean;
  tracked_windows: number;
  log: LogEntry[];
  error: string | null;
}

export interface Candidate {
  class: string;
  name: string | null;
}

export function withDefaults(raw: Partial<QuitOnCloseSettings> | null | undefined): QuitOnCloseSettings {
  return {
    mode: raw?.mode === "all_except" ? "all_except" : "allowlist",
    apps: (raw?.apps ?? []).map((a) => a.trim().toLowerCase()).filter(Boolean),
    grace_ms: typeof raw?.grace_ms === "number" ? raw.grace_ms : 1500,
    protected: raw?.protected ?? [],
  };
}

class QuitOnCloseStore {
  settings = $state<QuitOnCloseSettings>(withDefaults(null));
  status = $state<QuitOnCloseStatus | null>(null);
  candidates = $state<Candidate[]>([]);
  error = $state<string | null>(null);

  async load() {
    try {
      this.settings = withDefaults(
        await invoke<Partial<QuitOnCloseSettings>>("get_module_settings", { id: QUIT_ON_CLOSE_ID }),
      );
    } catch (e) {
      this.error = String(e);
    }
    await this.refresh();
  }

  async refresh() {
    try {
      this.status = await invoke<QuitOnCloseStatus>("quit_on_close_status");
      this.candidates = await invoke<Candidate[]>("quit_on_close_candidates");
    } catch (e) {
      this.error = String(e);
    }
  }

  /** Persist, then regenerate and reload the KWin script. */
  async save() {
    this.error = null;
    try {
      await invoke("set_module_settings", { id: QUIT_ON_CLOSE_ID, settings: $state.snapshot(this.settings) });
      await invoke("quit_on_close_reload");
    } catch (e) {
      this.error = String(e);
    }
    await this.refresh();
  }

  async reload() {
    this.error = null;
    try {
      await invoke("quit_on_close_reload");
    } catch (e) {
      this.error = String(e);
    }
    await this.refresh();
  }

  setMode(mode: QuitOnCloseSettings["mode"]) {
    this.settings.mode = mode;
    return this.save();
  }

  addApp(raw: string) {
    const c = raw.trim().toLowerCase();
    if (!c || this.settings.apps.includes(c)) return Promise.resolve();
    this.settings.apps = [...this.settings.apps, c].sort();
    return this.save();
  }

  removeApp(c: string) {
    this.settings.apps = this.settings.apps.filter((a) => a !== c);
    return this.save();
  }

  setGrace(ms: number) {
    this.settings.grace_ms = Math.min(30000, Math.max(0, Math.round(ms) || 0));
    return this.save();
  }
}

export const quitOnClose = new QuitOnCloseStore();
