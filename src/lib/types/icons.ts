export interface AppIcon {
  id: string;
  name: string;
  icon_ref: string;
  resolved_path: string | null;
  overridden: boolean;
}

export type PanelLocation =
  | "floating"
  | "desktop"
  | "fullscreen"
  | "top"
  | "bottom"
  | "left"
  | "right"
  | "unknown";

export interface PanelApplet {
  id: string;
  plugin: string;
}

export interface Panel {
  id: string;
  location: PanelLocation;
  screen: number | null;
  applets: PanelApplet[];
  icontasks_applet_id: string | null;
}

export interface DockApp {
  raw: string;
  app_id: string | null;
  name: string | null;
  resolved_path: string | null;
  icon_ref: string | null;
  overridden: boolean;
  /** The dock icon is overridden on its own, separate from the app icon. */
  dock_overridden: boolean;
}

export interface IconTheme {
  name: string;
  display_name: string;
  is_original: boolean;
  is_active: boolean;
}

export type TrayIconKind =
  | { kind: "NameBased"; icon_name: string }
  | { kind: "PixmapBased" }
  | { kind: "Unknown" };

export interface TrayItem {
  id: string;
  title: string;
  kind: TrayIconKind;
  resolved_path: string | null;
  pixmap_data_uri: string | null;
  overridden: boolean;
  /** Other icons the app likely swaps between (connected, error…); empty when it has just one. */
  variants: TrayVariant[];
  attention_icon: string | null;
  overlay_icon: string | null;
}

export interface TrayVariant {
  label: string;
  path: string;
  /** Theme name it can be replaced under; null for files an app ships by path. */
  icon_name: string | null;
  overridden: boolean;
  current: boolean;
}

export interface DecorationButton {
  id: string;
  name: string;
  resolved_path: string | null;
  overridden: boolean;
}

export interface DecorationTheme {
  name: string;
  display_name: string;
  is_active: boolean;
  buttons: DecorationButton[];
}

export interface FolderIcon {
  name: string;
  label: string;
  resolved_path: string | null;
  overridden: boolean;
}

export interface MimeIcon {
  name: string;
  label: string;
  extensions: string[];
  resolved_path: string | null;
  overridden: boolean;
}
