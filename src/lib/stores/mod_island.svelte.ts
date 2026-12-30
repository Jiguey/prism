import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export const ISLAND_ID = "island";
export const ISLAND_STATE_EVENT = "module:island:state";
export const ISLAND_NOTIFICATION_EVENT = "module:island:notification";

export interface IslandSettings {
  show_media: boolean;
  show_notifications: boolean;
  show_timer: boolean;
  show_keep_awake: boolean;
  /** How long a new notification takes over the resting row. */
  notification_secs: number;
  /** Delay between the pointer leaving the open card and it collapsing. */
  collapse_after_secs: number;
  /** 1px light outline around the shape. */
  outline: boolean;
  /** Close the window after 10 s without activity; re-create on activity. */
  hide_when_idle: boolean;
  /** Hovering swaps the resting row for the item's inline controls. */
  hover_peek: boolean;
}

export const DEFAULT_SETTINGS: IslandSettings = {
  show_media: true,
  show_notifications: true,
  show_timer: true,
  show_keep_awake: true,
  notification_secs: 6,
  collapse_after_secs: 4,
  outline: false,
  hide_when_idle: false,
  hover_peek: true,
};

function num(v: unknown, fallback: number, min = 0) {
  return typeof v === "number" && Number.isFinite(v) && v >= min ? Math.floor(v) : fallback;
}

/** Tolerates old saved shapes (`size`, `offset_y` are ignored). */
export function withDefaults(raw: Partial<IslandSettings> | null | undefined): IslandSettings {
  const r = raw ?? {};
  return {
    show_media: r.show_media ?? DEFAULT_SETTINGS.show_media,
    show_notifications: r.show_notifications ?? DEFAULT_SETTINGS.show_notifications,
    show_timer: r.show_timer ?? DEFAULT_SETTINGS.show_timer,
    show_keep_awake: r.show_keep_awake ?? DEFAULT_SETTINGS.show_keep_awake,
    notification_secs: num(r.notification_secs, DEFAULT_SETTINGS.notification_secs, 1),
    collapse_after_secs: num(r.collapse_after_secs, DEFAULT_SETTINGS.collapse_after_secs, 0),
    outline: r.outline ?? DEFAULT_SETTINGS.outline,
    hide_when_idle: r.hide_when_idle ?? DEFAULT_SETTINGS.hide_when_idle,
    hover_peek: r.hover_peek ?? DEFAULT_SETTINGS.hover_peek,
  };
}

export function sameSettings(a: IslandSettings, b: IslandSettings) {
  return (Object.keys(DEFAULT_SETTINGS) as (keyof IslandSettings)[]).every((k) => a[k] === b[k]);
}

/** What the island is primarily showing (priority order). */
export type IslandItem = "notification" | "media" | "pomodoro" | "keep_awake" | "idle";

export interface IslandMedia {
  title: string;
  artist: string;
  art_url: string | null;
  playing: boolean;
  /** Bus name, e.g. `org.mpris.MediaPlayer2.spotify`. */
  player: string;
  length_secs: number | null;
  position_secs: number | null;
}

export interface IslandNotification {
  id: number;
  app_name: string;
  summary: string;
  body: string;
  icon: string | null;
  shown_at: number;
  expire: number;
}

export interface IslandPomodoro {
  phase: string;
  remaining_secs: number;
  ends_at: number | null;
  paused: boolean;
}

export interface IslandKeepAwake {
  active: boolean;
  remaining_secs: number | null;
}

/** Shape of `island_status` and the `module:island:state` payload. */
export interface IslandStatus {
  /** The open card is requested. */
  expanded: boolean;
  window: boolean;
  /** Panel height detected by the placement script (default 32). */
  bar_height: number;
  screen_width: number;
  script_loaded: boolean;
  script_error: string | null;
  /** `popover.square_corners`: opaque window, square shape. */
  square: boolean;
  primary: IslandItem;
  others: IslandItem[];
  media: IslandMedia | null;
  notification: IslandNotification | null;
  notice_until: number | null;
  pomodoro: IslandPomodoro | null;
  keep_awake: IslandKeepAwake | null;
  updates: number;
  monitor_error: string | null;
  settings: IslandSettings;
}

export type MediaAction = "playpause" | "next" | "previous";
export type QuickAction = "pomodoro_toggle" | "pomodoro_skip" | "keep_awake_toggle" | "keep_awake_stop";

export function nowSecs() {
  return Math.floor(Date.now() / 1000);
}

/** "24:37" (or "1:02:03" past an hour). */
export function fmtTimer(secs: number) {
  const s = Math.max(0, Math.floor(secs));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  const mm = h > 0 ? String(m).padStart(2, "0") : String(m);
  return `${h > 0 ? `${h}:` : ""}${mm}:${String(sec).padStart(2, "0")}`;
}

/** "1 h 12 m", "25 m", "40 s"; "∞" when there is no end. */
export function fmtRemaining(secs: number | null | undefined) {
  if (secs === null || secs === undefined) return "∞";
  const s = Math.max(0, Math.floor(secs));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (h > 0) return `${h} h ${m} m`;
  if (m > 0) return `${m} m`;
  return `${s} s`;
}

/** Whether the resting row should currently show the notification. */
export function noticeActive(st: IslandStatus | null | undefined, now = nowSecs()) {
  return !!st?.notification && st.notice_until !== null && st.notice_until > now;
}

/** Human player name from an MPRIS bus name. */
export function playerName(bus: string) {
  const n = bus.replace(/^org\.mpris\.MediaPlayer2\./, "").replace(/\.instance\d+$/, "");
  return n ? n.charAt(0).toUpperCase() + n.slice(1) : bus;
}

/** "Title — Artist", or whatever is known. */
export function mediaLine(m: IslandMedia | null | undefined) {
  if (!m) return "";
  if (m.title && m.artist) return `${m.title} — ${m.artist}`;
  return m.title || m.artist || playerName(m.player);
}

/**
 * An `<img src>` for MPRIS art: http(s)/data URLs as-is, `file://` through
 * the asset protocol (only works for paths inside the asset scope; the page
 * falls back to a glyph when the image fails to load).
 */
export function artSrc(url: string | null | undefined): string | null {
  if (!url) return null;
  if (/^(https?:|data:)/i.test(url)) return url;
  if (url.startsWith("file://")) {
    try {
      return convertFileSrc(decodeURIComponent(url.slice("file://".length)));
    } catch {
      return null;
    }
  }
  return null;
}

export const PHASE_LABEL: Record<string, string> = {
  work: "Focus",
  short_break: "Break",
  long_break: "Long break",
  idle: "Idle",
};

/** Thin wrappers over the module's Tauri commands. */
export const api = {
  status: () => invoke<IslandStatus>("island_status"),
  expand: (expanded: boolean) => invoke<IslandStatus>("island_expand", { expanded }),
  media: (action: MediaAction) => invoke<void>("island_media", { action }),
  dismiss: () => invoke<IslandStatus>("island_dismiss"),
  quick: (action: QuickAction) => invoke<IslandStatus>("island_quick", { action }),
  openPrism: (route?: string) => invoke<void>("island_open_prism", { route: route ?? null }),
  visible: (visible: boolean) => invoke<IslandStatus>("island_visible", { visible }),
  setSize: (width: number, height: number) => invoke<[number, number]>("island_set_size", { width, height }),
  history: () => invoke<IslandNotification[]>("island_history"),
  getSettings: async () =>
    withDefaults(await invoke<Partial<IslandSettings>>("get_module_settings", { id: ISLAND_ID })),
};

class IslandStore {
  status = $state<IslandStatus | null>(null);
  settings = $state<IslandSettings>(withDefaults(null));
  error = $state<string | null>(null);
  busy = $state(false);

  private unlisten: UnlistenFn[] = [];

  async load() {
    try {
      this.status = await api.status();
      this.error = null;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  /** Window size request; failures are reported through `error`. */
  async setSize(width: number, height: number) {
    try {
      await api.setSize(width, height);
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  async loadSettings() {
    try {
      this.settings = await api.getSettings();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  private async act(fn: () => Promise<IslandStatus | void>) {
    this.busy = true;
    this.error = null;
    try {
      const st = await fn();
      if (st) this.status = st;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busy = false;
    }
  }

  expand(expanded: boolean) {
    return this.act(() => api.expand(expanded));
  }
  media(action: MediaAction) {
    return this.act(async () => {
      await api.media(action);
    });
  }
  dismiss() {
    return this.act(api.dismiss);
  }
  quick(action: QuickAction) {
    return this.act(() => api.quick(action));
  }
  openPrism(route?: string) {
    return this.act(async () => {
      await api.openPrism(route);
    });
  }
  setVisible(visible: boolean) {
    return this.act(() => api.visible(visible));
  }

  /** Follow backend state and notification events. Returns an unsubscribe function. */
  async subscribe() {
    this.unsubscribe();
    const a = await listen<IslandStatus>(ISLAND_STATE_EVENT, (e) => {
      this.status = e.payload;
    });
    // The state event that follows carries the notification; this one just
    // makes sure we refresh promptly if it was missed.
    const b = await listen<IslandNotification>(ISLAND_NOTIFICATION_EVENT, () => {
      this.load();
    });
    this.unlisten = [a, b];
    return () => this.unsubscribe();
  }

  unsubscribe() {
    for (const f of this.unlisten) f();
    this.unlisten = [];
  }
}

export const island = new IslandStore();
