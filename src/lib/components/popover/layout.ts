/**
 * How installed modules map onto popover tabs.
 *
 * Tabs are groups, not modules: a handful of modules get a dedicated tab
 * (Keep Awake, Timer, System, Network, Disks); everything else collects
 * under "Utilities", which is a list of rows that drill into a module's
 * widget (or open its settings page when it has none). This mirrors the
 * macOS panel the design follows and keeps the icon bar short.
 */

export interface TabDef {
  id: string; // tab id; for dedicated tabs = module id
  label: string;
  icon: string;
  /** Module ids shown under this tab (dedicated tabs: exactly one). */
  modules: string[];
}

/** Modules with a tab of their own, in display order. */
export const DEDICATED: { id: string; icon: string; label?: string }[] = [
  { id: "keep-awake", icon: "keep-awake" },
  { id: "audio", icon: "audio" },
  { id: "pomodoro", icon: "timer", label: "Timer" },
  { id: "sysinfo", icon: "cpu", label: "System" },
  { id: "network", icon: "network" },
  { id: "disks", icon: "disks" },
  { id: "power", icon: "bolt" },
  { id: "desktops", icon: "desktops" },
];

/** Dedicated tabs that sit AFTER the Utilities tab (as in the reference bar). */
export const TRAILING: { id: string; icon: string; label?: string }[] = [
  { id: "controls", icon: "controls" },
  { id: "quick-toggles", icon: "toggles", label: "Quick toggles" },
];

/** Everything else, in the order the Utilities list shows them. */
export const UTILITY_ORDER = [
  "media",
  "clipboard-tools",
  "shelf",
  "notes",
  "ai-usage",
  "window-rules",
  "uninstaller",
  "port-manager",
  "processes",
  "cleaner",
  "updates",
  "launcher",
  "alerts",
  "keybindings",
  "island",
];

export const UTILITIES_TAB = "utilities";

export interface TabPrefs {
  /** Saved module order from the Tray page (may be partial). */
  order: string[];
  /** Module ids the user switched off. */
  hidden: string[];
  /** Modules promoted to their own tab. */
  pinned?: string[];
  /** Default-tab modules moved under Utilities. */
  unpinned?: string[];
}

interface Def {
  id: string;
  icon: string;
  label?: string;
}

/** Does this module get its own popover tab by default (before any user choice)? */
export function hasDefaultTab(id: string): boolean {
  return !!(DEDICATED.find((d) => d.id === id) ?? TRAILING.find((d) => d.id === id));
}

/** Default tab definition for a module id, if it has one of its own. */
function defaultDef(id: string): Def | undefined {
  return DEDICATED.find((d) => d.id === id) ?? TRAILING.find((d) => d.id === id);
}

/** Default tab list from the installed module ids and the user's pin choices. */
function defaultTabs(installedIds: string[], names: Record<string, string>, prefs?: TabPrefs): TabDef[] {
  const pinned = new Set(prefs?.pinned ?? []);
  const unpinned = new Set(prefs?.unpinned ?? []);
  const own = (id: string) => (!!defaultDef(id) && !unpinned.has(id)) || pinned.has(id);
  const tabOf = (id: string): TabDef => {
    const d = defaultDef(id);
    return { id, label: d?.label ?? names[id] ?? id, icon: d?.icon ?? id, modules: [id] };
  };

  const tabs: TabDef[] = [];
  // Leading dedicated tabs, then user-pinned extras, then Utilities, then trailing ones.
  for (const d of DEDICATED) if (installedIds.includes(d.id) && own(d.id)) tabs.push(tabOf(d.id));
  for (const id of installedIds) if (pinned.has(id) && !defaultDef(id)) tabs.push(tabOf(id));

  const rest = installedIds.filter((id) => !own(id));
  rest.sort((a, b) => {
    const ia = UTILITY_ORDER.indexOf(a);
    const ib = UTILITY_ORDER.indexOf(b);
    return (ia === -1 ? 1e9 : ia) - (ib === -1 ? 1e9 : ib);
  });
  if (rest.length) tabs.push({ id: UTILITIES_TAB, label: "Utilities", icon: "utilities", modules: rest });
  for (const d of TRAILING) if (installedIds.includes(d.id) && own(d.id)) tabs.push(tabOf(d.id));
  return tabs;
}

/** Every installed module id in the order the popover shows them by default. */
export function defaultModuleOrder(installedIds: string[], names: Record<string, string>, prefs?: TabPrefs): string[] {
  return defaultTabs(installedIds, names, prefs).flatMap((t) => t.modules);
}

/**
 * Build the popover tab list, honouring the Tray page: hidden modules
 * disappear (a Utilities tab with nothing left disappears too), pinned /
 * unpinned choices decide which modules get their own tab, and the saved
 * order applies. A tab's position is that of its best-ranked module.
 * Modules missing from the saved order keep their default relative order
 * after the ones the user placed.
 */
export function buildTabs(installedIds: string[], names: Record<string, string>, prefs?: TabPrefs): TabDef[] {
  const hidden = new Set(prefs?.hidden ?? []);
  const visible = installedIds.filter((id) => !hidden.has(id));
  const tabs = defaultTabs(visible, names, prefs);
  const order = prefs?.order ?? [];
  if (order.length === 0) return tabs;
  const base = defaultModuleOrder(visible, names, prefs);
  const rank = (id: string) => {
    const i = order.indexOf(id);
    return i === -1 ? order.length + base.indexOf(id) : i;
  };
  for (const t of tabs) t.modules.sort((a, b) => rank(a) - rank(b));
  tabs.sort((a, b) => Math.min(...a.modules.map(rank)) - Math.min(...b.modules.map(rank)));
  return tabs;
}

/** Icons in one row of the popover's bar, and in the whole bar for each setting. */
export const ICONS_PER_ROW = 8;
export const maxIcons = (twoRows: boolean) => (twoRows ? ICONS_PER_ROW * 2 : ICONS_PER_ROW);

/**
 * The saved module order after dragging tab `from` onto tab `to`: it lands
 * where `to` is (after it when moving right, before it when moving left).
 * Hidden or missing modules keep their place at the end of the order.
 */
export function orderAfterTabMove(tabs: TabDef[], from: string, to: string, prevOrder: string[]): string[] {
  const fromIdx = tabs.findIndex((t) => t.id === from);
  const toIdx = tabs.findIndex((t) => t.id === to);
  if (fromIdx < 0 || toIdx < 0 || fromIdx === toIdx) return prevOrder;
  const rest = tabs.filter((t) => t.id !== from);
  const at = rest.findIndex((t) => t.id === to) + (fromIdx < toIdx ? 1 : 0);
  rest.splice(at, 0, tabs[fromIdx]);
  const visible = rest.flatMap((t) => t.modules);
  return [...visible, ...prevOrder.filter((id) => !visible.includes(id))];
}
