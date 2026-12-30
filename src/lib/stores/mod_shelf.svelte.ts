import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";

export const SHELF_ID = "shelf";
const CHANGED_EVENT = "module:shelf:changed";

export interface ShelfItem {
  id: string;
  path: string;
  name: string;
  kind: "file" | "dir";
  size: number | null;
  added_at: number;
  exists: boolean;
}
export interface ShelfReport {
  done: { name: string; to: string }[];
  failed: { name: string; error: string }[];
}
/** Shape of `Shelf::popover_state()`. */
export interface ShelfSnapshot {
  count: number;
  missing: number;
  names: string[];
  window: boolean;
}

export function fmtSize(b: number | null): string {
  if (b === null) return "";
  if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(1)} GB`;
  if (b >= 1024 ** 2) return `${(b / 1024 ** 2).toFixed(1)} MB`;
  if (b >= 1024) return `${Math.round(b / 1024)} KB`;
  return `${b} B`;
}

const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));

class ShelfStore {
  items = $state<ShelfItem[]>([]);
  report = $state<ShelfReport | null>(null);
  error = $state<string | null>(null);
  busy = $state(false);
  dragging = $state(false);
  windowOpen = $state(false);

  async load() {
    try {
      this.items = await invoke<ShelfItem[]>("shelf_list");
      this.windowOpen = await invoke<boolean>("shelf_window_open");
    } catch (e) {
      this.error = msg(e);
    }
  }

  async add(paths: string[]) {
    if (!paths.length) return;
    try {
      this.items = await invoke<ShelfItem[]>("shelf_add", { paths });
      this.report = null;
    } catch (e) {
      this.error = msg(e);
    }
  }

  private async act(fn: () => Promise<unknown>) {
    this.error = null;
    try {
      await fn();
    } catch (e) {
      this.error = msg(e);
    }
    await this.load();
  }

  remove(id: string) {
    return this.act(() => invoke("shelf_remove", { id }));
  }
  clear() {
    this.report = null;
    return this.act(() => invoke("shelf_clear"));
  }
  openItem(id: string) {
    return this.act(() => invoke("shelf_open", { id }));
  }
  reveal(id: string) {
    return this.act(() => invoke("shelf_reveal", { id }));
  }
  async showWindow(visible: boolean) {
    await this.act(() => invoke("shelf_show_window", { visible }));
  }

  /** Pick a folder, confirm, then move or copy everything on the shelf. */
  async transferAll(mode: "move" | "copy") {
    if (this.busy || !this.items.length) return;
    this.error = null;
    try {
      const dest = await open({ directory: true, multiple: false, title: mode === "move" ? "Move all to…" : "Copy all to…" });
      if (typeof dest !== "string") return;
      const n = this.items.length;
      const verb = mode === "move" ? "Move" : "Copy";
      if (!confirm(`${verb} ${n} item${n === 1 ? "" : "s"} to\n${dest}?\n\nExisting files are never overwritten.`)) return;
      this.busy = true;
      this.report = await invoke<ShelfReport>(mode === "move" ? "shelf_move_all" : "shelf_copy_all", { dest });
    } catch (e) {
      this.error = msg(e);
    } finally {
      this.busy = false;
      await this.load();
    }
  }

  /** Listen for file drops on this webview and for list changes elsewhere. */
  async subscribe(): Promise<() => void> {
    const offs: UnlistenFn[] = [];
    let dead = false;
    const track = (u: UnlistenFn) => (dead ? u() : offs.push(u));
    try {
      track(
        await getCurrentWebview().onDragDropEvent((ev) => {
          const p = ev.payload;
          if (p.type === "enter" || p.type === "over") this.dragging = true;
          else if (p.type === "leave") this.dragging = false;
          else if (p.type === "drop") {
            this.dragging = false;
            this.add(p.paths);
          }
        }),
      );
    } catch (e) {
      this.error = msg(e);
    }
    track(await listen(CHANGED_EVENT, () => this.load()));
    return () => {
      dead = true;
      offs.forEach((u) => u());
      this.dragging = false;
    };
  }
}

export const shelf = new ShelfStore();
