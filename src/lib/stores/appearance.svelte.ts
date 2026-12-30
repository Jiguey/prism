import { invoke } from "@tauri-apps/api/core";
import type { AppearanceState } from "$lib/types/appearance";

class AppearanceStore {
  value = $state<AppearanceState | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<AppearanceState>("get_appearance_state");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  async setBlurEnabled(enabled: boolean) {
    const previous = this.value?.blur_enabled ?? false;
    if (this.value) this.value = { ...this.value, blur_enabled: enabled };

    try {
      await invoke("set_blur_enabled", { enabled });
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
      if (this.value) this.value = { ...this.value, blur_enabled: previous };
    }
  }
}

export const appearance = new AppearanceStore();
