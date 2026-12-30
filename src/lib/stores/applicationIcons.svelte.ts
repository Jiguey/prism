import { invoke } from "@tauri-apps/api/core";
import type { AppIcon } from "$lib/types/icons";

class ApplicationIconsStore {
  value = $state<AppIcon[] | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);
  /** id of the app currently being replaced/reset, for a per-tile busy state. */
  busyId = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<AppIcon[]>("list_application_icons");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  /** Opens the replacement wizard window; the Apps page reloads when it replaces something. */
  async replace(app: AppIcon) {
    this.error = null;
    try {
      await invoke("open_icon_wizard", {
        mode: "app",
        appId: app.id,
        name: app.name,
        iconRef: app.icon_ref,
        path: app.resolved_path ?? "",
      });
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  async reset(app: AppIcon) {
    this.busyId = app.id;
    this.error = null;
    try {
      await invoke("reset_application_icon", { appId: app.id, iconRef: app.icon_ref });
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }
}

export const applicationIcons = new ApplicationIconsStore();
