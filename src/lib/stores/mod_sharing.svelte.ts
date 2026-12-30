import { invoke } from "@tauri-apps/api/core";

export interface DaemonStatus {
  running: boolean;
  host: string | null;
  shares: string[];
  error: string | null;
}

export interface DiskShare {
  mount: string;
  label: string;
  fs_type: string;
  total: number;
  internal: boolean;
  /** Can be shared at all (not a temporary or system-internal location). */
  eligible: boolean;
  /** A system or home disk: shareable only after an explicit confirmation. */
  sensitive: boolean;
  /** Why not, when it isn't. */
  reason: string | null;
  shared: boolean;
  writable: boolean;
  /** The share's name now, or the one it would get. */
  share_name: string;
  /** `smb://host/name` once the service is publishing it. */
  address: string | null;
  live: boolean;
}

export interface TailUser {
  /** A string: Tailscale ids can exceed what a JS number holds exactly. */
  id: string;
  login: string;
  devices: string[];
  /** The owner of this computer: always allowed. */
  is_you: boolean;
  /** May connect at all: has a password of their own and a server. */
  allowed: boolean;
  /** Disk (mount point) → level. A disk with no entry is not offered to them. */
  access: Record<string, AccessLevel>;
}

export type AccessLevel = "ro" | "rw";
export type AccessChoice = "none" | AccessLevel;

export interface SharingState {
  service_enabled: boolean;
  service_active: boolean;
  host_installed: boolean;
  /** The login name every share uses; the password is the person's own. */
  login: string;
  /** Setup items that stop sharing from working. */
  blocked_by: string[];
  /** Setup items Prism can't verify; worth a look, not a stop. */
  warnings: string[];
  status: DaemonStatus | null;
  disks: DiskShare[];
  /** Everyone on the tailnet, with what each may do. */
  users: TailUser[];
}

/** Shown before a system or home disk is shared. */
export const SYSTEM_WARNING =
  "This is a system or home disk.\n\nSharing it lets everyone you allow read passwords, SSH keys, browser data and settings stored on it.\n\nShare it anyway?";

/** Shown before writing is allowed on a system or home disk. */
export const SYSTEM_WRITE_WARNING =
  "Let others change files on a system or home disk?\n\nThey could delete or alter system files, settings and keys, and break this computer.\n\nAllow writing anyway?";

/**
 * Disk sharing over Tailscale. Reading never changes anything; every write
 * goes through one command and returns the fresh state. Switching a disk off
 * restarts the sharing service's server, so it really stops being shared.
 */
class SharingStore {
  state = $state<SharingState | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);
  /** What is being changed right now: a mount point, "service", "users", "password". */
  busy = $state<string | null>(null);

  rowFor(mount: string) {
    return this.state?.disks.find((d) => d.mount === mount) ?? null;
  }

  async load() {
    if (this.busy) return;
    this.loading = true;
    try {
      this.state = await invoke<SharingState>("sharing_state");
      this.error = null;
    } catch (err) {
      this.error = message(err);
    } finally {
      this.loading = false;
    }
  }

  private async act(key: string, fn: () => Promise<SharingState>) {
    this.busy = key;
    this.error = null;
    try {
      this.state = await fn();
    } catch (err) {
      this.error = message(err);
      // The choice may still have been saved ("Saved, but sharing couldn't start"); show the truth.
      try {
        this.state = await invoke<SharingState>("sharing_state");
      } catch {
        /* keep the old state */
      }
    } finally {
      this.busy = null;
    }
  }

  /**
   * `confirmSystem` says the user has just agreed to the system-disk warning.
   * The backend refuses to add a sensitive disk, or allow writing on one,
   * without it, so a stray call can't do either.
   */
  setShare(mount: string, enabled: boolean, opts: { writable?: boolean; name?: string; confirmSystem?: boolean } = {}) {
    return this.act(mount, () =>
      invoke<SharingState>("sharing_set_share", {
        mount,
        enabled,
        writable: opts.writable ?? null,
        name: opts.name ?? null,
        confirmSystem: opts.confirmSystem ?? null,
      }),
    );
  }

  setService(enabled: boolean) {
    return this.act("service", () => invoke<SharingState>("sharing_set_service", { enabled }));
  }

  /** Allow a person (read-only on everything, with a password of their own) or take them off. */
  setUser(id: string, allowed: boolean) {
    return this.act("user:" + id, () => invoke<SharingState>("sharing_set_user", { id, allowed }));
  }

  /**
   * Set one person's level on one disk. Read-and-change on a system or home
   * disk needs `confirmSystem`, which the backend checks.
   */
  setAccess(id: string, mount: string, level: AccessChoice, confirmSystem?: boolean) {
    return this.act("access:" + id + ":" + mount, () =>
      invoke<SharingState>("sharing_set_access", { id, mount, level, confirmSystem: confirmSystem ?? null }),
    );
  }

  /** A fresh password for one person; only their devices sign in again. */
  newPassword(id: string) {
    return this.act("password:" + id, () => invoke<SharingState>("sharing_new_password", { id }));
  }

  /** Only fetched when the user asks to see it. */
  password(id: string) {
    return invoke<string>("sharing_password", { id });
  }
}

function message(err: unknown) {
  return err instanceof Error ? err.message : String(err);
}

export const sharing = new SharingStore();
