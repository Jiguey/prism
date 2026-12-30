import { invoke } from "@tauri-apps/api/core";

export interface LauncherStatus {
  plugin_installed: boolean;
  plugin_path: string;
  service_running: boolean;
  krunner_running: boolean;
}

export interface MatchPreview {
  id: string;
  text: string;
  subtext: string;
  icon: string;
}

class LauncherStore {
  status = $state<LauncherStatus | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);
  restarting = $state(false);
  /** Set after a successful restart so the page can say so. */
  restartedAt = $state<number | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.status = await invoke<LauncherStatus>("launcher_status");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  async restartKrunner() {
    this.restarting = true;
    this.error = null;
    try {
      await invoke("launcher_restart_krunner");
      this.restartedAt = Date.now();
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.restarting = false;
    }
  }

  testMatch(query: string) {
    return invoke<MatchPreview[]>("launcher_test_match", { query });
  }
}

export const launcher = new LauncherStore();
