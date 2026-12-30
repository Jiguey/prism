export type InstallSource = "pacman" | "aur" | "flatpak" | "snap" | "appimage" | "manual";

export type IconSupport = "good" | "poor";

export interface InstalledApp {
  id: string;
  name: string;
  desktop_path: string;
  source: InstallSource;
  /** Owning pacman package, when there is one. */
  package: string | null;
  icon_support: IconSupport;
  /** Why the icon-support rating is what it is. */
  note: string;
}

export const SOURCE_LABEL: Record<InstallSource, string> = {
  pacman: "pacman",
  aur: "AUR",
  flatpak: "Flatpak",
  snap: "Snap",
  appimage: "AppImage",
  manual: "Manual",
};
