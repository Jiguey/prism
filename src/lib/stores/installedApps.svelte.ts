import { invoke } from "@tauri-apps/api/core";
import type { InstalledApp } from "$lib/types/applications";

class InstalledAppsStore {
  value = $state<InstalledApp[] | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<InstalledApp[]>("list_installed_apps");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }
}

export const installedApps = new InstalledAppsStore();
