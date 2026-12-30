import { invoke } from "@tauri-apps/api/core";
import type { ExtensionInfo, JournalEntry, ModuleStatus, PermissionUse } from "$lib/types/modules";

class ModulesStore {
  value = $state<ModuleStatus[] | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);
  /** id of the module an action is running on. */
  busyId = $state<string | null>(null);

  /** Third-party folders found on disk (valid or not). */
  extensions = $state<ExtensionInfo[]>([]);

  async loadExtensions() {
    try {
      this.extensions = await invoke<ExtensionInfo[]>("extensions_list");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  /** Re-scan the extensions folder, then refresh the module list. */
  async rescanExtensions() {
    try {
      this.extensions = await invoke<ExtensionInfo[]>("extensions_rescan");
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  deleteExtensionFiles(id: string) {
    return this.act(id, async () => {
      await invoke("extensions_delete_files", { id });
      this.extensions = await invoke<ExtensionInfo[]>("extensions_list");
    });
  }

  get installed() {
    return (this.value ?? []).filter((m) => m.installed);
  }

  byId(id: string) {
    return (this.value ?? []).find((m) => m.manifest.id === id) ?? null;
  }

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<ModuleStatus[]>("list_modules");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  private async act(id: string, fn: () => Promise<unknown>) {
    this.busyId = id;
    this.error = null;
    try {
      await fn();
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }

  install(id: string) {
    return this.act(id, () => invoke("install_module", { id }));
  }

  uninstall(id: string, keepSettings = true) {
    return this.act(id, () => invoke("uninstall_module", { id, keepSettings }));
  }

  setEnabled(id: string, enabled: boolean) {
    return this.act(id, () => invoke("set_module_enabled", { id, enabled }));
  }

  getSettings<T>(id: string) {
    return invoke<T>("get_module_settings", { id });
  }

  setSettings(id: string, settings: unknown) {
    return this.act(id, () => invoke("set_module_settings", { id, settings }));
  }

  journal(id: string) {
    return invoke<JournalEntry[]>("module_journal", { id });
  }
}

export const modules = new ModulesStore();

class PermissionsStore {
  value = $state<PermissionUse[] | null>(null);
  error = $state<string | null>(null);

  async load() {
    try {
      this.value = await invoke<PermissionUse[]>("list_permissions");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }
}

export const permissions = new PermissionsStore();
