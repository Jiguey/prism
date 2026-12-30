import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";

function slugify(name: string): string {
  const slug = name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return slug || "theme";
}

/**
 * Exports the current desktop's theming as a real, installable KDE
 * Global Theme package — see `export::global_theme`'s doc comment on the
 * Rust side for what that actually contains and why.
 */
class GlobalThemeExportStore {
  exporting = $state(false);
  error = $state<string | null>(null);
  lastExportedPath = $state<string | null>(null);

  async export(displayName: string) {
    const name = displayName.trim() || "My Theme";
    const destPath = await save({
      title: "Export Global Theme",
      defaultPath: `${slugify(name)}.zip`,
      filters: [{ name: "Zip Archive", extensions: ["zip"] }],
    });
    if (!destPath) return; // user cancelled

    this.exporting = true;
    this.error = null;
    this.lastExportedPath = null;
    try {
      await invoke("export_global_theme", { destPath, displayName: name });
      this.lastExportedPath = destPath;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.exporting = false;
    }
  }
}

export const globalThemeExport = new GlobalThemeExportStore();
