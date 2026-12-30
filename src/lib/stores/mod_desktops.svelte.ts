import { invoke } from "@tauri-apps/api/core";

export const DESKTOPS_ID = "desktops";

export interface Desktop {
  id: string;
  name: string;
  position: number;
  current: boolean;
}

/** Shape of `Desktops::popover_state()` / `desktops_snapshot()`. */
export interface DesktopsSnapshot {
  desktops: Desktop[];
  max: number;
  /** Set (alone) when KWin could not be asked. */
  error?: string;
}

export const api = {
  snapshot: () => invoke<DesktopsSnapshot>("desktops_snapshot"),
  switchTo: (id: string) => invoke<void>("desktops_switch", { id }),
  create: (name: string) => invoke<DesktopsSnapshot>("desktops_create", { name }),
  rename: (id: string, name: string) => invoke<void>("desktops_rename", { id, name }),
  remove: (id: string) => invoke<DesktopsSnapshot>("desktops_remove", { id }),
};

/** The desktop one step from the current one, wrapping around. */
export function neighbour(s: DesktopsSnapshot | null, step: 1 | -1): Desktop | null {
  const list = s?.desktops ?? [];
  if (list.length < 2) return null;
  const i = list.findIndex((d) => d.current);
  return list[(i + step + list.length) % list.length] ?? null;
}
