import { invoke } from "@tauri-apps/api/core";

export const QUICK_TOGGLES_ID = "quick-toggles";

export interface Tile {
  id: string;
  label: string;
  icon: string;
  /** null = unavailable. For "mic-mute", on means muted. */
  on: boolean | null;
  unavailable: string | null;
}

export interface QuickTogglesSettings {
  light_scheme: string;
  dark_scheme: string;
}

export const TILE_SUBLINES: Record<string, string> = {
  "dark-mode": "Switches the colour scheme between your light and dark pair",
  "night-light": "Warmer screen colours (KWin night light)",
  dnd: "Silences notification popups while Prism holds the inhibition",
  "mic-mute": "Mutes the default input device",
  "focus-follows-mouse": "Windows take focus when the pointer enters them",
};

class QuickTogglesStore {
  tiles = $state<Tile[]>([]);
  settings = $state<QuickTogglesSettings>({ light_scheme: "BreezeLight", dark_scheme: "BreezeDark" });
  schemes = $state<string[]>([]);
  error = $state<string | null>(null);
  busy = $state(false);

  async load() {
    try {
      this.tiles = await invoke<Tile[]>("quick_toggles_state");
    } catch (e) {
      this.error = String(e);
    }
  }

  async loadSettings() {
    try {
      this.settings = await invoke<QuickTogglesSettings>("quick_toggles_get_settings");
      this.schemes = await invoke<string[]>("quick_toggles_schemes");
    } catch (e) {
      this.error = String(e);
    }
  }

  async set(id: string, on: boolean) {
    this.busy = true;
    this.error = null;
    try {
      this.tiles = await invoke<Tile[]>("quick_toggles_set", { id, on });
    } catch (e) {
      this.error = String(e);
      await this.load();
    }
    this.busy = false;
  }

  async saveSettings(next: QuickTogglesSettings) {
    this.error = null;
    try {
      this.settings = await invoke<QuickTogglesSettings>("quick_toggles_set_settings", { settings: next });
    } catch (e) {
      this.error = String(e);
    }
  }
}

export const quickToggles = new QuickTogglesStore();
