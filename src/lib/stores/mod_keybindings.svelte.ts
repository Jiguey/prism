import { invoke } from "@tauri-apps/api/core";

export type KeybindingMode = "smart" | "meta" | "standard";

export interface KeybindingSettings {
  mode: KeybindingMode;
  /** Per-terminal opt-in; a missing key means enabled. */
  terminals: Record<string, boolean>;
}

export interface TerminalInfo {
  id: string;
  name: string;
  installed: boolean;
  config_path: string | null;
  supports_smart: boolean;
  supports_meta: boolean;
  applied: boolean;
  note: string;
}

export interface ApplyResult {
  terminal: string;
  ok: boolean;
  message: string;
}

const MODULE_ID = "keybindings";

function msg(err: unknown) {
  return err instanceof Error ? err.message : String(err);
}

class KeybindingsStore {
  terminals = $state<TerminalInfo[] | null>(null);
  settings = $state<KeybindingSettings>({ mode: "standard", terminals: {} });
  loading = $state(false);
  busy = $state(false);
  error = $state<string | null>(null);
  status = $state<string | null>(null);
  results = $state<ApplyResult[]>([]);
  preview = $state<{ terminal: string; mode: KeybindingMode; text: string } | null>(null);

  isEnabled(id: string) {
    return this.settings.terminals[id] ?? true;
  }

  setEnabled(id: string, on: boolean) {
    this.settings = { ...this.settings, terminals: { ...this.settings.terminals, [id]: on } };
  }

  async load() {
    this.loading = true;
    this.error = null;
    try {
      const raw = await invoke<Partial<KeybindingSettings>>("get_module_settings", { id: MODULE_ID });
      this.settings = { mode: raw.mode ?? "standard", terminals: raw.terminals ?? {} };
      this.terminals = await invoke<TerminalInfo[]>("keybindings_detect");
    } catch (err) {
      this.error = msg(err);
    } finally {
      this.loading = false;
    }
  }

  private saveSettings() {
    return invoke("set_module_settings", { id: MODULE_ID, settings: $state.snapshot(this.settings) });
  }

  async apply() {
    this.busy = true;
    this.error = null;
    this.status = null;
    this.results = [];
    try {
      await this.saveSettings();
      this.results = await invoke<ApplyResult[]>("keybindings_apply");
      const failed = this.results.filter((r) => !r.ok).length;
      this.status =
        this.results.length === 0
          ? "Nothing to do: no enabled, installed terminal."
          : failed
            ? `Applied with ${failed} problem${failed === 1 ? "" : "s"}. Restart or reload your terminals.`
            : "Applied. Restart or reload your terminals for the change to take effect.";
      this.terminals = await invoke<TerminalInfo[]>("keybindings_detect");
    } catch (err) {
      this.error = msg(err);
    } finally {
      this.busy = false;
    }
  }

  async showPreview(terminal: string, mode: KeybindingMode) {
    this.error = null;
    try {
      const text = await invoke<string>("keybindings_preview", { terminal, mode });
      this.preview = { terminal, mode, text };
    } catch (err) {
      this.preview = null;
      this.error = msg(err);
    }
  }

  async revertAll() {
    this.busy = true;
    this.error = null;
    this.status = null;
    this.results = [];
    try {
      await invoke("keybindings_revert_all");
      this.status = "Reverted every change Prism made to terminal configs.";
      this.terminals = await invoke<TerminalInfo[]>("keybindings_detect");
    } catch (err) {
      this.error = msg(err);
    } finally {
      this.busy = false;
    }
  }
}

export const keybindings = new KeybindingsStore();
