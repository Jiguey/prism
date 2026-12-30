import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { FolderIcon } from "$lib/types/icons";

/**
 * Folder icons — the icon theme's "places" category (Folder, Documents,
 * Downloads, Git Repository, etc.). A theme-wide category browser, same
 * interaction shape as `systemSettingsIcons`, just keyed by a raw
 * icon-theme name instead of an `app_id`/`icon_ref` pair (see
 * `icons::folders`' doc comment on the Rust side).
 */
class FolderIconsStore {
  value = $state<FolderIcon[] | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);
  busyId = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<FolderIcon[]>("list_folder_icons");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  async replace(icon: FolderIcon) {
    const sourcePath = await open({
      title: `Choose a new icon for ${icon.label}`,
      filters: [{ name: "Icons", extensions: ["svg", "png"] }],
      multiple: false,
      directory: false,
    });
    if (!sourcePath) return;

    this.busyId = icon.name;
    this.error = null;
    try {
      await invoke("override_folder_icon", { name: icon.name, sourcePath });
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }

  async reset(icon: FolderIcon) {
    this.busyId = icon.name;
    this.error = null;
    try {
      await invoke("reset_folder_icon", { name: icon.name });
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }
}

export const folderIcons = new FolderIconsStore();
