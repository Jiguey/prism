import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { MimeIcon } from "$lib/types/icons";

/**
 * File type icons — the icon theme's "mimetypes" category (ZIP, PDF,
 * HTML, source files, media, etc.). Same theme-wide category-browser
 * shape as `folderIcons` (see `icons::mimetypes`'s doc comment on the
 * Rust side for how the curated list was grounded).
 */
class MimeIconsStore {
  value = $state<MimeIcon[] | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);
  busyId = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<MimeIcon[]>("list_mime_icons");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  async replace(icon: MimeIcon) {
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
      await invoke("override_mime_icon", { name: icon.name, sourcePath });
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }

  async reset(icon: MimeIcon) {
    this.busyId = icon.name;
    this.error = null;
    try {
      await invoke("reset_mime_icon", { name: icon.name });
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }
}

export const mimeIcons = new MimeIconsStore();
