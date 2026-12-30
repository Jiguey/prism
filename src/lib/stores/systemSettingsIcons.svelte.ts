import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { AppIcon } from "$lib/types/icons";

/**
 * System Settings module icons (Mouse, Keyboard, Sound, and every other
 * `kcm_*` page) — a distinct category from `applicationIcons`, but
 * otherwise an exact mirror of it: same `AppIcon` shape, same
 * `override_application_icon`/`reset_application_icon` commands (see
 * `discovery::discover_system_settings_icons`'s doc comment on the Rust
 * side for why these are real `.desktop` files that work identically).
 */
class SystemSettingsIconsStore {
  value = $state<AppIcon[] | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);
  busyId = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<AppIcon[]>("list_system_settings_icons");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  async replace(icon: AppIcon) {
    const sourcePath = await open({
      title: `Choose a new icon for ${icon.name}`,
      filters: [{ name: "Icons", extensions: ["svg", "png"] }],
      multiple: false,
      directory: false,
    });
    if (!sourcePath) return;

    this.busyId = icon.id;
    this.error = null;
    try {
      await invoke("override_application_icon", {
        appId: icon.id,
        iconRef: icon.icon_ref,
        sourcePath,
      });
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }

  async reset(icon: AppIcon) {
    this.busyId = icon.id;
    this.error = null;
    try {
      await invoke("reset_application_icon", { appId: icon.id, iconRef: icon.icon_ref });
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }
}

export const systemSettingsIcons = new SystemSettingsIconsStore();
