import { invoke } from "@tauri-apps/api/core";

export type RemovableSource = "pacman" | "aur" | "flatpak";

export interface Removable {
  /** pacman package name or Flatpak application id. */
  id: string;
  name: string;
  version: string;
  source: RemovableSource;
  explicit: boolean;
  /** Installed size in bytes, when known. */
  size: number | null;
  desktop_ids: string[];
  app_names: string[];
}

export type LeftoverKind = "config" | "data" | "state" | "cache" | "launcher";

export interface Leftover {
  path: string;
  size: number;
  kind: LeftoverKind;
}

export type IdentifiedKind = "package" | "flatpak" | "appimage" | "unknown";

/** Result of `uninstaller_identify` for a dropped or chosen path. */
export interface Identified {
  kind: IdentifiedKind;
  /** Package name / Flatpak app id / AppImage path; null when unknown. */
  id: string | null;
  name: string;
  path: string;
  /** File size in bytes (AppImages). */
  size: number | null;
  /** Tokens to scan leftovers with. */
  leftovers_hint: string[];
}

export interface RepoHit {
  name: string;
  version: string;
  description: string;
  installed: boolean;
}

export const REMOVABLE_SOURCE_LABEL: Record<RemovableSource, string> = {
  pacman: "pacman",
  aur: "AUR",
  flatpak: "Flatpak",
};

export function formatBytes(n: number | null | undefined): string {
  if (n == null) return "—";
  if (n < 1024) return `${n} B`;
  const units = ["KiB", "MiB", "GiB", "TiB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v < 10 ? v.toFixed(2) : v < 100 ? v.toFixed(1) : Math.round(v)} ${units[i]}`;
}

function message(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

class UninstallerStore {
  value = $state<Removable[] | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<Removable[]>("uninstaller_list");
    } catch (err) {
      this.error = message(err);
    } finally {
      this.loading = false;
    }
  }

  leftovers(id: string) {
    return invoke<Leftover[]>("uninstaller_leftovers", { id });
  }

  /** Runs the removal; on success the list is reloaded. Rejects with a string. */
  async remove(id: string, source: RemovableSource, removeLeftovers: string[]) {
    try {
      const log = await invoke<string>("uninstaller_remove", { id, source, removeLeftovers });
      await this.load();
      return log;
    } catch (err) {
      throw new Error(message(err));
    }
  }

  /** Work out what a dropped/chosen path is. Rejects with a string. */
  async identify(path: string) {
    try {
      return await invoke<Identified>("uninstaller_identify", { path });
    } catch (err) {
      throw new Error(message(err));
    }
  }

  /** Leftover scan by name tokens (for AppImages and other unlisted apps). */
  leftoversForTokens(tokens: string[], appimage?: string) {
    return invoke<Leftover[]>("uninstaller_leftovers_for_tokens", { tokens, appimage: appimage ?? null });
  }

  /** Trash an AppImage and the ticked leftovers. Rejects with a string. */
  async deleteAppImage(path: string, tokens: string[], removeLeftovers: string[]) {
    try {
      return await invoke<string>("uninstaller_delete_appimage", { path, tokens, removeLeftovers });
    } catch (err) {
      throw new Error(message(err));
    }
  }

  findInRepos(term: string) {
    return invoke<RepoHit[]>("uninstaller_find_in_repos", { term });
  }

  async reinstall(pkg: string) {
    try {
      const log = await invoke<string>("uninstaller_reinstall", { package: pkg });
      await this.load();
      return log;
    } catch (err) {
      throw new Error(message(err));
    }
  }
}

export const uninstaller = new UninstallerStore();
