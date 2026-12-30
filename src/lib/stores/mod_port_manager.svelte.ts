import { invoke } from "@tauri-apps/api/core";

export interface PortEntry {
  proto: "tcp" | "udp";
  local_addr: string;
  port: number;
  /** Reachability derived from `local_addr` by the backend. */
  scope: "all" | "local" | "other";
  pid: number | null;
  process: string | null;
  cmdline: string | null;
  user_owned: boolean;
}

/** Shape of `PortManager::popover_state()`. */
export interface PortManagerPopoverState {
  count: number;
  ports: PortEntry[];
}

export function killPort(pid: number, force = false) {
  return invoke("port_manager_kill", { pid, force });
}

class PortManagerStore {
  value = $state<PortEntry[] | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);
  /** pid a kill is in flight for. */
  busyPid = $state<number | null>(null);

  async load() {
    this.loading = true;
    try {
      this.value = await invoke<PortEntry[]>("port_manager_list");
      this.error = null;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  async kill(pid: number, force = false) {
    this.busyPid = pid;
    this.error = null;
    try {
      await killPort(pid, force);
      // Give the process a moment to go away before re-listing.
      await new Promise((r) => setTimeout(r, 300));
      await this.load();
      return true;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
      return false;
    } finally {
      this.busyPid = null;
    }
  }
}

export const portManager = new PortManagerStore();
