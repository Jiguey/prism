export type Category =
  | "system"
  | "tools"
  | "clipboard"
  | "maintenance"
  | "launcher"
  | "input"
  | "windows"
  | "sound";

export const CATEGORY_LABEL: Record<Category, string> = {
  system: "System",
  tools: "Tools",
  clipboard: "Clipboard",
  maintenance: "Maintenance",
  launcher: "Launcher",
  input: "Input",
  windows: "Windows",
  sound: "Sound",
};

export type Requirement =
  | { kind: "binary"; value: string }
  | { kind: "dbus"; value: string }
  | { kind: "wayland"; value: boolean };

export type Permission =
  | { kind: "session_d_bus"; value: string }
  | { kind: "global_shortcut" }
  | { kind: "k_win_script" }
  | { kind: "input_device" }
  | { kind: "privileged"; value: string }
  | { kind: "files_read"; value: string }
  | { kind: "files_write"; value: string }
  | { kind: "network"; value: string }
  | { kind: "notifications" }
  | { kind: "process_kill" }
  | { kind: "custom"; value: string };

export type Touch =
  | { kind: "file"; value: string }
  | { kind: "k_config"; value: string }
  | { kind: "d_bus_name"; value: string };

export interface PopoverWidget {
  tab: Category;
  component: string;
}

export interface ModuleManifest {
  id: string;
  name: string;
  description: string;
  category: Category;
  version: string;
  background: boolean;
  requires: Requirement[];
  permissions: Permission[];
  touches: Touch[];
  popover: PopoverWidget | null;
  route: string;
}

export interface ModuleStatus {
  manifest: ModuleManifest;
  installed: boolean;
  enabled: boolean;
  running: boolean;
  unavailable: string | null;
  error: string | null;
  source: "builtin" | "extension";
  author: string | null;
  extension_dir: string | null;
}

export interface ExtensionCommand {
  kind: "state" | "action";
  id: string | null;
  argv: string[];
}

export interface ExtensionInfo {
  id: string;
  name: string;
  description: string;
  version: string;
  author: string | null;
  category: Category | null;
  dir: string;
  valid: boolean;
  error: string | null;
  permissions: Permission[];
  commands: ExtensionCommand[];
  installed: boolean;
}

/** Popover state of an extension module (`popover_state()` in external.rs). */
export type ExtTone = "ok" | "warn" | "danger" | "neutral";
export type ExtRow =
  | { type: "text"; label: string; value: string | null; tone: ExtTone | null }
  | { type: "toggle"; label: string; value: boolean; action: string }
  | { type: "button"; label: string; action: string }
  | { type: "progress"; label: string; value: number; tone: ExtTone | null }
  | { type: "chips"; label: string; options: string[]; value: string | null; action: string }
  | { type: "input"; label: string; value: string | null; action: string };
export interface ExtState {
  summary: string | null;
  rows: ExtRow[];
  error: string | null;
  updated_at: number | null;
}

export interface PermissionUse {
  permission: Permission;
  explanation: string;
  used_by: string[];
  declared_by_uninstalled: string[];
}

export interface PopoverPrefs {
  order: string[];
  hidden: string[];
  tray_icon: string | null;
  square_corners: boolean;
  pinned: string[];
  unpinned: string[];
  two_rows: boolean;
}

export interface GeneralSettings {
  launch_at_login: boolean;
  theme: "system" | "light" | "dark";
  start_hidden: boolean;
}

export interface PopoverEntry {
  id: string;
  name: string;
  tab: Category;
  component: string;
  state: unknown;
}

export type JournalEntry =
  | { kind: "file_created"; path: string }
  | { kind: "file_replaced"; path: string; backup: string }
  | { kind: "dir_created"; path: string }
  | { kind: "k_config_key"; file: string; group: string; key: string; previous: string | null }
  | { kind: "managed_block"; path: string; start_marker: string; end_marker: string };

export function permissionLabel(p: Permission): string {
  switch (p.kind) {
    case "session_d_bus":
      return `D-Bus: ${p.value}`;
    case "global_shortcut":
      return "Global shortcut";
    case "k_win_script":
      return "KWin script";
    case "input_device":
      return "Input devices";
    case "privileged":
      return `Root: ${p.value}`;
    case "files_read":
      return `Read: ${p.value}`;
    case "files_write":
      return `Write: ${p.value}`;
    case "network":
      return `Network: ${p.value}`;
    case "notifications":
      return "Notifications";
    case "process_kill":
      return "Kill processes";
    case "custom":
      return p.value;
  }
}
