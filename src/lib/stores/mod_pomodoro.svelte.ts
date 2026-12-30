import { invoke } from "@tauri-apps/api/core";

export type Phase = "idle" | "work" | "short_break" | "long_break";

export interface PomodoroSettings {
  work_mins: number;
  short_break_mins: number;
  long_break_mins: number;
  cycles_before_long: number;
  auto_start_breaks: boolean;
  auto_start_work: boolean;
  notify: boolean;
}

export const DEFAULT_SETTINGS: PomodoroSettings = {
  work_mins: 25,
  short_break_mins: 5,
  long_break_mins: 15,
  cycles_before_long: 4,
  auto_start_breaks: true,
  auto_start_work: false,
  notify: true,
};

/** Merge a partial settings object from the backend over the defaults. */
export function withDefaults(raw: Partial<PomodoroSettings> | null | undefined): PomodoroSettings {
  const r = raw ?? {};
  const num = (v: unknown, d: number) => (typeof v === "number" && Number.isFinite(v) ? v : d);
  const bool = (v: unknown, d: boolean) => (typeof v === "boolean" ? v : d);
  return {
    work_mins: num(r.work_mins, DEFAULT_SETTINGS.work_mins),
    short_break_mins: num(r.short_break_mins, DEFAULT_SETTINGS.short_break_mins),
    long_break_mins: num(r.long_break_mins, DEFAULT_SETTINGS.long_break_mins),
    cycles_before_long: num(r.cycles_before_long, DEFAULT_SETTINGS.cycles_before_long),
    auto_start_breaks: bool(r.auto_start_breaks, DEFAULT_SETTINGS.auto_start_breaks),
    auto_start_work: bool(r.auto_start_work, DEFAULT_SETTINGS.auto_start_work),
    notify: bool(r.notify, DEFAULT_SETTINGS.notify),
  };
}

/** Shape of `pomodoro_status()` / `popover_state()` / every action command. */
export interface PomodoroSnapshot {
  phase: Phase;
  next_phase: Phase;
  /** Unix seconds the running phase ends at; null when paused or idle. */
  ends_at: number | null;
  /** Seconds left while paused. */
  paused_remaining: number | null;
  started_at: number | null;
  duration_secs: number;
  completed_work_sessions_today: number;
  cycle_position: number;
  date: string;
  /** Computed at snapshot time; when idle, the length of `next_phase`. */
  remaining_secs: number;
  /** Length of the current phase (or of `next_phase` when idle). */
  total_secs: number;
  paused: boolean;
  /** Whether the module's ticking thread is running. */
  running: boolean;
  work_mins: number;
  cycles_before_long: number;
  settings: PomodoroSettings;
}

export interface DayStat {
  date: string;
  sessions: number;
}

export const PHASE_LABEL: Record<Phase, string> = {
  idle: "Idle",
  work: "Focus",
  short_break: "Break",
  long_break: "Long break",
};

/** Lower-case phrase for hints ("short break", "work"). */
export const PHASE_PHRASE: Record<Phase, string> = {
  idle: "idle",
  work: "work",
  short_break: "short break",
  long_break: "long break",
};

export function phaseMinutes(s: PomodoroSettings, phase: Phase): number {
  switch (phase) {
    case "work":
      return s.work_mins;
    case "short_break":
      return s.short_break_mins;
    case "long_break":
      return s.long_break_mins;
    default:
      return 0;
  }
}

/** `24:37`; hours appear only when needed (`1:05:00`). */
export function fmtClock(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  const mm = String(m).padStart(2, "0");
  const ss = String(r).padStart(2, "0");
  return h ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
}

/**
 * Seconds left as of `nowMs`, counting down client-side from `ends_at`
 * while running; otherwise the server-computed figure.
 */
export function remainingAt(s: PomodoroSnapshot, nowMs: number): number {
  if (s.ends_at !== null) return Math.max(0, s.ends_at - Math.floor(nowMs / 1000));
  return s.remaining_secs;
}

/** Progress through the current phase, 0–100. */
export function progressAt(s: PomodoroSnapshot, nowMs: number): number {
  if (s.phase === "idle" || s.total_secs <= 0) return 0;
  const left = remainingAt(s, nowMs);
  return Math.max(0, Math.min(100, ((s.total_secs - left) / s.total_secs) * 100));
}

/** Local `YYYY-MM-DD`, matching the backend's `chrono::Local` date. */
export function localDate(d: Date): string {
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

class PomodoroStore {
  snapshot = $state<PomodoroSnapshot | null>(null);
  history = $state<DayStat[]>([]);
  error = $state<string | null>(null);

  async load() {
    try {
      this.snapshot = await invoke<PomodoroSnapshot>("pomodoro_status");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  async loadHistory() {
    try {
      this.history = await invoke<DayStat[]>("pomodoro_history");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  private async act(cmd: string, args?: Record<string, unknown>) {
    this.error = null;
    try {
      this.snapshot = await invoke<PomodoroSnapshot>(cmd, args);
      return this.snapshot;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
      return null;
    }
  }

  start(phase?: Phase, minutes?: number) {
    return this.act("pomodoro_start", { phase: phase ?? null, minutes: minutes ?? null });
  }

  pause() {
    return this.act("pomodoro_pause");
  }

  resume() {
    return this.act("pomodoro_resume");
  }

  skip() {
    return this.act("pomodoro_skip");
  }

  reset() {
    return this.act("pomodoro_reset");
  }
}

export const pomodoro = new PomodoroStore();
