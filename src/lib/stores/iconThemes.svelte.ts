import { invoke } from "@tauri-apps/api/core";
import type { IconTheme } from "$lib/types/icons";
import { applicationIcons } from "$lib/stores/applicationIcons.svelte";
import { dockApps } from "$lib/stores/panels.svelte";
import { trayItems } from "$lib/stores/trayItems.svelte";

/**
 * Every icon a base-theme switch can change resolution for lives in a
 * separate store, each only loaded once per page visit (`if (!x.value)
 * x.load()`) — switching the base theme here wouldn't otherwise touch any
 * of them, so an already-visited Apps/Dock/Tray page would keep showing
 * pre-switch resolved paths until the app restarted. Force a reload of
 * whichever ones have already been loaded (skip ones never visited yet —
 * they'll resolve fresh on first visit regardless).
 */
function refreshOtherIconStores() {
  if (applicationIcons.value) applicationIcons.load();
  if (dockApps.value) dockApps.load();
  if (trayItems.value) trayItems.load();
}

class IconThemesStore {
  value = $state<IconTheme[] | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);
  /** name of the theme currently being switched to/from, for a per-row busy state. */
  busyId = $state<string | null>(null);
  restartingShell = $state(false);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<IconTheme[]>("list_icon_themes");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  async activate(theme: IconTheme) {
    this.busyId = theme.name;
    this.error = null;
    try {
      await invoke("set_icon_theme", { themeName: theme.name });
      await this.load();
      refreshOtherIconStores();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }

  async reset() {
    const current = this.value?.find((t) => t.is_original);
    this.busyId = current?.name ?? "reset";
    this.error = null;
    try {
      await invoke("reset_icon_theme");
      await this.load();
      refreshOtherIconStores();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }

  /**
   * Spec §24.2 rule 1: `plasmashell --replace` is apply-only, never
   * triggered automatically — only from this explicit, user-warned action.
   * Fixes the gap `activate()`/`reset()` can't: already-running processes
   * (the real KDE taskbar/panels) cache their loaded icon theme and don't
   * pick up a switch until something forces them to reload.
   */
  async restartShell() {
    this.restartingShell = true;
    this.error = null;
    try {
      await invoke("restart_plasma_shell");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.restartingShell = false;
    }
  }
}

export const iconThemes = new IconThemesStore();
