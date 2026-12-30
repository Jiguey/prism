import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { TrayItem } from "$lib/types/icons";

class TrayItemsStore {
  value = $state<TrayItem[] | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<TrayItem[]>("list_tray_items");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  /** id of the item being changed, for a per-row busy state. */
  busyId = $state<string | null>(null);

  /** Tray-only override: separate from the app icon and from the dock icon. */
  async replace(item: TrayItem) {
    if (item.kind.kind !== "NameBased") return;
    const sourcePath = await open({
      title: `Choose a tray icon for ${item.title || item.id}`,
      filters: [{ name: "Icons", extensions: ["svg", "png"] }],
      multiple: false,
      directory: false,
    });
    if (!sourcePath) return;
    await this.run(item, "override_tray_icon", { iconName: item.kind.icon_name, sourcePath });
  }

  /** Replace one specific icon of an item (a state's own icon), by its theme name. */
  async replaceNamed(item: TrayItem, iconName: string, label: string) {
    const sourcePath = await open({
      title: `Choose a tray icon for ${item.title || item.id} (${label})`,
      filters: [{ name: "Icons", extensions: ["svg", "png"] }],
      multiple: false,
      directory: false,
    });
    if (!sourcePath) return;
    await this.run(item, "override_tray_icon", { iconName, sourcePath });
  }

  async resetNamed(item: TrayItem, iconName: string) {
    await this.run(item, "reset_tray_icon", { iconName });
  }

  async reset(item: TrayItem) {
    if (item.kind.kind !== "NameBased") return;
    await this.run(item, "reset_tray_icon", { iconName: item.kind.icon_name });
  }

  private async run(item: TrayItem, cmd: string, args: Record<string, unknown>) {
    this.busyId = item.id;
    this.error = null;
    try {
      await invoke(cmd, args);
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }
}

export const trayItems = new TrayItemsStore();
