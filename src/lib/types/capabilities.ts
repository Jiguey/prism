export interface Capabilities {
  plasma: boolean;
  plasma_version: string | null;
  kwin: boolean;
  wayland: boolean;
  desktop_environment: string | null;
  properties: Record<string, boolean>;
  gaps: Record<string, string>;
}
