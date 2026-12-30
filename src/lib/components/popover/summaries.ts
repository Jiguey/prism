/**
 * One-glance summaries and glyphs for the popover's overview and tab strip.
 * Keyed by module id. `summary` turns a module's `popover_state()` JSON into
 * a short line; unknown ids fall back to the module description.
 */

/* eslint-disable @typescript-eslint/no-explicit-any */

export const MODULE_GLYPH: Record<string, string> = {
  sysinfo: "◉",
  "port-manager": "⇄",
  notes: "✎",
  alerts: "⚠",
  "clipboard-tools": "⎘",
  cleaner: "♻",
  updates: "⬆",
  uninstaller: "⌫",
  launcher: "⌕",
  keybindings: "⌨",
};

function gb(b: number) {
  return (b / 1024 ** 3).toFixed(1);
}

export function formatBytes(b: number) {
  if (b >= 1024 ** 3) return `${gb(b)} GB`;
  if (b >= 1024 ** 2) return `${(b / 1024 ** 2).toFixed(0)} MB`;
  if (b >= 1024) return `${(b / 1024).toFixed(0)} KB`;
  return `${b} B`;
}

function ago(ts: number | null | undefined) {
  if (!ts) return null;
  const s = Math.max(0, Math.floor(Date.now() / 1000 - ts));
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  return `${Math.floor(s / 86400)} d ago`;
}

export type Tone = "ok" | "warn" | "danger" | "neutral";

export interface Glance {
  /** Big number or short headline. */
  value: string;
  /** Secondary line. */
  detail: string;
  tone: Tone;
}

const SUMMARIES: Record<string, (s: any) => Glance> = {
  sysinfo: (s) => {
    if (!s) return { value: "—", detail: "no data", tone: "neutral" };
    const cpu = Math.round(s.cpu_percent ?? 0);
    const mem = s.mem_total ? Math.round((s.mem_used / s.mem_total) * 100) : 0;
    const hottest = (s.temps ?? []).reduce((a: number, t: any) => Math.max(a, t.celsius ?? 0), 0);
    const worst = Math.max(cpu, mem);
    return {
      value: `CPU ${cpu}%`,
      detail: `Mem ${mem}%${hottest ? ` · ${Math.round(hottest)}°C` : ""}`,
      tone: worst >= 90 ? "danger" : worst >= 75 ? "warn" : "ok",
    };
  },
  "port-manager": (s) => ({
    value: `${s?.count ?? 0}`,
    detail: `listening port${s?.count === 1 ? "" : "s"}`,
    tone: "neutral",
  }),
  notes: (s) => ({
    value: `${s?.commands?.length ?? 0}`,
    detail: `saved command${s?.commands?.length === 1 ? "" : "s"} · ${s?.notes?.length ?? 0} notes`,
    tone: "neutral",
  }),
  alerts: (s) => {
    if (!s?.running) return { value: "Off", detail: "not running", tone: "neutral" };
    const last = s.last_event;
    return {
      value: last ? last.kind.toUpperCase() : "OK",
      detail: last ? `${last.message} · ${ago(last.ts)}` : "no alerts fired",
      tone: last && Date.now() / 1000 - last.ts < 3600 ? "warn" : "ok",
    };
  },
  "clipboard-tools": (s) => ({
    value: s?.current ? (s.current.length > 28 ? s.current.slice(0, 28) + "…" : s.current) : "empty",
    detail: `${s?.clean_urls ? "Clean URL on" : "Clean URL off"}${s?.auto_clear_secs ? ` · auto-clear ${s.auto_clear_secs}s` : ""}`,
    tone: "neutral",
  }),
  cleaner: (s) =>
    s?.reclaimable_bytes == null
      ? { value: "Scan", detail: "not scanned yet", tone: "neutral" }
      : {
          value: formatBytes(s.reclaimable_bytes),
          detail: `reclaimable · ${s.orphans ?? 0} orphans`,
          tone: s.reclaimable_bytes > 5 * 1024 ** 3 ? "warn" : "ok",
        },
  updates: (s) => ({
    value: `${s?.total ?? 0}`,
    detail: s?.checked_at
      ? `update${s?.total === 1 ? "" : "s"} · checked ${ago(s.checked_at)}`
      : "not checked yet",
    tone: (s?.total ?? 0) > 0 ? "warn" : "ok",
  }),
};

export function glance(id: string, state: unknown, fallback: string): Glance {
  const f = SUMMARIES[id];
  if (f) {
    try {
      return f(state);
    } catch {
      /* fall through */
    }
  }
  return { value: "", detail: fallback, tone: "neutral" };
}
