import type { AppIcon, DockApp } from "$lib/types/icons";
import type { InstalledApp } from "$lib/types/applications";

/** One merged row: an installed app, its icon info and its dock state. */
export interface AppRowData {
  key: string;
  id: string;
  name: string;
  installed: InstalledApp | null;
  icon: AppIcon | null;
  /** Dock launcher entry (for entries that have no AppIcon of their own). */
  dock: DockApp | null;
  inDock: boolean;
  path: string | null;
  overridden: boolean;
}

const norm = (id: string) => id.replace(/\.desktop$/, "");

export function buildRows(
  installed: InstalledApp[],
  icons: AppIcon[],
  dock: DockApp[],
): AppRowData[] {
  const dockById = new Map<string, DockApp>();
  for (const d of dock) if (d.app_id) dockById.set(norm(d.app_id), d);
  const rows = new Map<string, AppRowData>();

  for (const a of installed) {
    const d = dockById.get(norm(a.id)) ?? null;
    rows.set(norm(a.id), {
      key: a.id,
      id: a.id,
      name: a.name,
      installed: a,
      icon: null,
      dock: d,
      inDock: !!d,
      path: d?.resolved_path ?? null,
      overridden: d?.overridden ?? false,
    });
  }
  for (const i of icons) {
    const k = norm(i.id);
    const d = dockById.get(k) ?? null;
    const r = rows.get(k);
    if (r) {
      r.icon = i;
      r.path = i.resolved_path;
      r.overridden = i.overridden;
    } else {
      rows.set(k, {
        key: i.id,
        id: i.id,
        name: i.name,
        installed: null,
        icon: i,
        dock: d,
        inDock: !!d,
        path: i.resolved_path,
        overridden: i.overridden,
      });
    }
  }
  // Dock launchers that match no desktop app (shown like the old Dock page did).
  for (const d of dock) {
    if (d.app_id && rows.has(norm(d.app_id))) continue;
    rows.set("dock:" + d.raw, {
      key: "dock:" + d.raw,
      id: d.app_id ?? d.raw,
      name: d.name ?? d.raw,
      installed: null,
      icon: null,
      dock: d,
      inDock: true,
      path: d.resolved_path,
      overridden: d.overridden,
    });
  }
  return [...rows.values()].sort((a, b) => a.name.localeCompare(b.name));
}
