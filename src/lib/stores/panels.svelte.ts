import { invoke } from "@tauri-apps/api/core";
import type { Panel, DockApp } from "$lib/types/icons";

class PanelsStore {
  value = $state<Panel[] | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<Panel[]>("list_panels");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }
}

class DockAppsStore {
  value = $state<DockApp[] | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);
  /** raw launcher string of the app currently being replaced/reset, for a per-tile busy state. */
  busyId = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<DockApp[]>("list_dock_apps");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  /** Shown after a change: whether the running dock picked it up. */
  note = $state<string | null>(null);

  /**
   * Dock-only icon: pins a private copy of the launcher with its own icon,
   * so the application's icon elsewhere (menu, switcher) is untouched.
   * See `icons::dock_override` on the Rust side.
   */
  async replace(app: DockApp) {
    if (!app.app_id) return;
    this.error = null;
    try {
      await invoke("open_icon_wizard", {
        mode: "dock",
        appId: app.app_id,
        name: app.name ?? app.app_id,
        iconRef: app.icon_ref ?? "",
        path: app.resolved_path ?? "",
      });
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  async reset(app: DockApp) {
    if (!app.app_id) return;
    await this.run(app, "reset_dock_icon", { appId: app.app_id });
  }

  private async run(app: DockApp, cmd: string, args: Record<string, unknown>) {
    this.busyId = app.raw;
    this.error = null;
    this.note = null;
    try {
      const live = await invoke<boolean>(cmd, args);
      this.note = live ? null : "Saved. Restart the desktop shell to see it in the dock.";
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }
}

export const panels = new PanelsStore();
export const dockApps = new DockAppsStore();
