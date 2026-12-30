import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { DecorationButton, DecorationTheme } from "$lib/types/icons";

/**
 * Window decoration button icons (Aurorae SVG themes) — every installed
 * theme is listed and browsable, not just the active one (mirrors
 * `iconThemes`' browse-all-then-switch shape). Overrides are keyed by
 * `theme_name`/`button_id`, not `app_id`/`icon_ref` — Aurorae themes are
 * fixed self-contained folders, not resolved by icon-theme name lookup.
 */
class DecorationIconsStore {
  value = $state<DecorationTheme[] | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);
  /** `${themeName}:${buttonId}` for a button action, or `themeName` for activate. */
  busyId = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<DecorationTheme[]>("list_decoration_themes");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  async activate(theme: DecorationTheme) {
    this.busyId = theme.name;
    this.error = null;
    try {
      await invoke("set_decoration_theme", { themeName: theme.name });
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }

  async replace(theme: DecorationTheme, button: DecorationButton) {
    const sourcePath = await open({
      title: `Choose a new icon for ${button.name}`,
      filters: [{ name: "Icons", extensions: ["svg"] }],
      multiple: false,
      directory: false,
    });
    if (!sourcePath) return;

    this.busyId = `${theme.name}:${button.id}`;
    this.error = null;
    try {
      await invoke("override_decoration_button", {
        themeName: theme.name,
        buttonId: button.id,
        sourcePath,
      });
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }

  async reset(theme: DecorationTheme, button: DecorationButton) {
    this.busyId = `${theme.name}:${button.id}`;
    this.error = null;
    try {
      await invoke("reset_decoration_button", { themeName: theme.name, buttonId: button.id });
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }
}

export const decorationIcons = new DecorationIconsStore();
