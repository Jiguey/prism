import { invoke } from "@tauri-apps/api/core";

export const CONTROLS_ID = "controls";

export type ControlValue = boolean | string | number;

export interface ControlChoice {
  value: string;
  label: string;
}

export interface ControlSetting {
  id: string;
  group: string;
  label: string;
  description: string;
  kind: "bool" | "choice" | "range" | "number";
  value: ControlValue;
  default: ControlValue;
  choices: ControlChoice[] | null;
  min: number | null;
  max: number | null;
  step: number | null;
  changed: boolean;
  needs: string | null;
}

export interface ControlsPopoverItem {
  id: string;
  label: string;
  kind: ControlSetting["kind"];
  value: ControlValue;
  choices?: ControlChoice[];
  min?: number;
  max?: number;
  step?: number;
}

export interface ControlsPopoverState {
  items: ControlsPopoverItem[];
}

export const GROUP_ORDER = ["Windows", "Keyboard", "Desktop", "Animations"];

export const controlsApi = {
  list: () => invoke<ControlSetting[]>("controls_list"),
  set: (id: string, value: ControlValue) => invoke<void>("controls_set", { id, value }),
  reset: (id: string) => invoke<void>("controls_reset", { id }),
};

class ControlsStore {
  settings = $state<ControlSetting[]>([]);
  error = $state<string | null>(null);

  async load() {
    try {
      this.settings = await controlsApi.list();
    } catch (e) {
      this.error = String(e);
    }
  }

  async set(id: string, value: ControlValue) {
    this.error = null;
    try {
      await controlsApi.set(id, value);
    } catch (e) {
      this.error = String(e);
    }
    await this.load();
  }

  async reset(id: string) {
    this.error = null;
    try {
      await controlsApi.reset(id);
    } catch (e) {
      this.error = String(e);
    }
    await this.load();
  }

  byGroup(group: string) {
    return this.settings.filter((s) => s.group === group);
  }
}

export const controls = new ControlsStore();
