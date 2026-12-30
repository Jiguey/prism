import { invoke } from "@tauri-apps/api/core";

export interface ThemeCopy {
  dir_name: string;
  label: string;
  number: number;
  /** Seconds since the epoch. */
  saved_at: number;
  active: boolean;
}

/**
 * Numbered copies of the active Plasma theme, saved after each Appearance
 * Apply. They are restore points: Prism does not switch to them by itself.
 */
class ThemeCopiesStore {
  value = $state<ThemeCopy[] | null>(null);
  busy = $state<string | null>(null);
  error = $state<string | null>(null);

  async load() {
    try {
      this.value = await invoke<ThemeCopy[]>("list_theme_copies");
    } catch (e) {
      this.error = String(e);
    }
  }

  /** Call after any Appearance Apply. Never throws: a failed copy must not undo the Apply. */
  async save() {
    try {
      await invoke("save_theme_copy");
      this.error = null;
    } catch (e) {
      this.error = `Saved your change, but could not save a theme copy: ${e}`;
    }
    await this.load();
  }

  async use(c: ThemeCopy) {
    this.busy = c.dir_name;
    this.error = null;
    try {
      await invoke("use_theme_copy", { dirName: c.dir_name });
    } catch (e) {
      this.error = String(e);
    } finally {
      this.busy = null;
    }
    await this.load();
  }

  async remove(c: ThemeCopy) {
    this.busy = c.dir_name;
    this.error = null;
    try {
      await invoke("delete_theme_copy", { dirName: c.dir_name });
    } catch (e) {
      this.error = String(e);
    } finally {
      this.busy = null;
    }
    await this.load();
  }
}

export const themeCopies = new ThemeCopiesStore();
