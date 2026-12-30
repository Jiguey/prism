import { invoke } from "@tauri-apps/api/core";
import type { Capabilities } from "$lib/types/capabilities";

class CapabilitiesStore {
  value = $state<Capabilities | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<Capabilities>("get_capabilities");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }
}

export const capabilities = new CapabilitiesStore();
