import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export const KEEP_AWAKE_ID = "keep-awake";
export const KEEP_AWAKE_EVENT = "module:keep-awake:changed";

export interface KeepAwakeSettings {
  /** Duration used by the on/off switch; 0 = indefinite. */
  default_minutes: number;
  lid: boolean;
  notify_on_end: boolean;
}

export const DEFAULT_SETTINGS: KeepAwakeSettings = {
  default_minutes: 60,
  lid: false,
  notify_on_end: true,
};

export function withDefaults(raw: Partial<KeepAwakeSettings> | null | undefined): KeepAwakeSettings {
  const r = raw ?? {};
  return {
    default_minutes:
      typeof r.default_minutes === "number" && r.default_minutes >= 0
        ? Math.floor(r.default_minutes)
        : DEFAULT_SETTINGS.default_minutes,
    lid: r.lid ?? DEFAULT_SETTINGS.lid,
    notify_on_end: r.notify_on_end ?? DEFAULT_SETTINGS.notify_on_end,
  };
}

/** Shape of `popover_state()` / `keep_awake_status` for the module. */
export interface KeepAwakeStatus {
  active: boolean;
  /** Unix seconds; null while active = indefinite. */
  ends_at: number | null;
  remaining_secs: number | null;
  lid: boolean;
  lid_error: string | null;
  since: number | null;
}

export type KeepAwakePopoverState = KeepAwakeStatus;

export interface DurationChip {
  label: string;
  /** 0 = indefinite. */
  minutes: number;
}

export const DURATIONS: DurationChip[] = [
  { label: "15m", minutes: 15 },
  { label: "30m", minutes: 30 },
  { label: "1h", minutes: 60 },
  { label: "2h", minutes: 120 },
  { label: "4h", minutes: 240 },
  { label: "8h", minutes: 480 },
  { label: "∞", minutes: 0 },
];

/** Which chip a status corresponds to: a chip's minutes, "until" for a custom end, null if inactive. */
export function activeChip(s: KeepAwakeStatus | null | undefined): number | "until" | null {
  if (!s?.active) return null;
  if (s.ends_at === null) return 0;
  if (s.since === null) return "until";
  const span = s.ends_at - s.since;
  const hit = DURATIONS.find((d) => d.minutes > 0 && Math.abs(span - d.minutes * 60) <= 2);
  return hit ? hit.minutes : "until";
}

export function nowSecs() {
  return Math.floor(Date.now() / 1000);
}

export function remainingSecs(s: KeepAwakeStatus | null | undefined, now = nowSecs()): number | null {
  if (!s?.active || s.ends_at === null) return null;
  return Math.max(0, s.ends_at - now);
}

export function fmtClock(unix: number) {
  return new Date(unix * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
}

export function fmtRemaining(secs: number) {
  if (secs < 60) return `${secs} s left`;
  const mins = Math.ceil(secs / 60);
  if (mins < 60) return `${mins} min left`;
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  return m === 0 ? `${h} h left` : `${h} h ${String(m).padStart(2, "0")} min left`;
}

export function statusText(s: KeepAwakeStatus | null | undefined, now = nowSecs()) {
  if (!s?.active) return "Your system follows its normal power rules";
  if (s.ends_at === null) return "Awake until you turn it off";
  return `Awake until ${fmtClock(s.ends_at)} · ${fmtRemaining(remainingSecs(s, now) ?? 0)}`;
}

/** Duration label for a chip value ("1h", "∞"). */
export function durationLabel(minutes: number) {
  return DURATIONS.find((d) => d.minutes === minutes)?.label ?? `${minutes} min`;
}

/**
 * "HH:MM" (or "H:MM", "HHMM") → unix seconds for that time today, or
 * tomorrow if it has already passed. Null if unparsable.
 */
export function parseUntil(input: string, now = new Date()): number | null {
  const m = input.trim().match(/^(\d{1,2})[:.h]?(\d{2})$/);
  if (!m) return null;
  const h = Number(m[1]);
  const min = Number(m[2]);
  if (h > 23 || min > 59) return null;
  const t = new Date(now);
  t.setHours(h, min, 0, 0);
  if (t.getTime() <= now.getTime()) t.setDate(t.getDate() + 1);
  return Math.floor(t.getTime() / 1000);
}

/** Thin wrappers over the module's Tauri commands. */
export const api = {
  status: () => invoke<KeepAwakeStatus>("keep_awake_status"),
  /** 0 / undefined = indefinite. */
  start: (minutes?: number) => invoke<KeepAwakeStatus>("keep_awake_start", { minutes: minutes ?? null }),
  startUntil: (unixSecs: number) => invoke<KeepAwakeStatus>("keep_awake_start_until", { unixSecs }),
  stop: () => invoke<KeepAwakeStatus>("keep_awake_stop"),
  setLid: (enabled: boolean) => invoke<KeepAwakeStatus>("keep_awake_set_lid", { enabled }),
  /** Persists without restarting the module (a restart would end an active session). */
  saveSettings: (settings: KeepAwakeSettings) => invoke<KeepAwakeStatus>("keep_awake_set_settings", { settings }),
  getSettings: async () =>
    withDefaults(await invoke<Partial<KeepAwakeSettings>>("get_module_settings", { id: KEEP_AWAKE_ID })),
};

class KeepAwakeStore {
  status = $state<KeepAwakeStatus | null>(null);
  settings = $state<KeepAwakeSettings>(withDefaults(null));
  error = $state<string | null>(null);
  busy = $state(false);

  private unlisten: UnlistenFn | null = null;

  async load() {
    try {
      this.status = await api.status();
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

  private async act(fn: () => Promise<KeepAwakeStatus>) {
    this.busy = true;
    this.error = null;
    try {
      this.status = await fn();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busy = false;
    }
  }

  start(minutes?: number) {
    return this.act(() => api.start(minutes));
  }
  startUntil(unixSecs: number) {
    return this.act(() => api.startUntil(unixSecs));
  }
  stop() {
    return this.act(api.stop);
  }
  setLid(enabled: boolean) {
    this.settings.lid = enabled;
    return this.act(() => api.setLid(enabled));
  }
  saveSettings(settings: KeepAwakeSettings) {
    this.settings = settings;
    return this.act(() => api.saveSettings(settings));
  }

  /** Follow backend changes (expiry, lid failures). Returns an unsubscribe function. */
  async subscribe() {
    this.unsubscribe();
    this.unlisten = await listen<KeepAwakeStatus>(KEEP_AWAKE_EVENT, (e) => {
      this.status = e.payload;
    });
    return () => this.unsubscribe();
  }

  unsubscribe() {
    this.unlisten?.();
    this.unlisten = null;
  }
}

export const keepAwake = new KeepAwakeStore();
