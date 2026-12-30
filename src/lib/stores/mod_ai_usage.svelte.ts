import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { modules } from "$lib/stores/modules.svelte";

export const AI_USAGE_EVENT = "module:ai-usage:report";
export const AI_USAGE_ID = "ai-usage";

export interface Totals {
  input: number;
  output: number;
  cache_read: number;
  cache_write: number;
  total: number;
  sessions: number;
  messages: number;
  cost_usd: number | null;
}

export interface ModelRow {
  model: string;
  total: number;
  input: number;
  output: number;
  messages: number;
}

export interface Agg {
  today: Totals;
  week: Totals;
  month: Totals;
  all: Totals;
  models: ModelRow[];
  /** Last 14 days, oldest first. */
  daily: number[];
}

export interface SourceReport extends Agg {
  id: "claude" | "codex" | "opencode";
  name: string;
  enabled: boolean;
  found: boolean;
}

export interface AiUsageReport {
  scanning: boolean;
  progress: { done: number; total: number };
  last_scan: number | null;
  sources: SourceReport[];
  overall: Agg;
  daily: { date: string; total: number }[];
  errors: string[];
}

export interface AiUsageSettings {
  refresh_mins: number;
  sources: { claude: boolean; codex: boolean; opencode: boolean };
}

export const DEFAULT_SETTINGS: AiUsageSettings = {
  refresh_mins: 5,
  sources: { claude: true, codex: true, opencode: true },
};

export interface AiUsagePopoverState {
  today_total: number;
  week_total: number;
  sources: {
    id: string;
    name: string;
    found: boolean;
    today_total: number;
    week_total: number;
  }[];
  daily?: number[];
  scanning: boolean;
  last_scan: number | null;
}

/** 1234 -> "1.23K", 1_200_000 -> "1.2M". Mirrors `fmt_tokens` in Rust. */
export function formatTokens(n: number): string {
  const one = (v: number, unit: string) => {
    const s = v >= 100 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2);
    return (s.includes(".") ? s.replace(/0+$/, "").replace(/\.$/, "") : s) + unit;
  };
  if (n < 1000) return String(Math.max(0, Math.round(n)));
  if (n < 999_500) return one(n / 1e3, "K");
  if (n < 999_500_000) return one(n / 1e6, "M");
  return one(n / 1e9, "B");
}

export function formatCost(c: number | null | undefined): string {
  return c == null ? "-" : "$" + c.toFixed(2);
}

class AiUsageStore {
  report = $state<AiUsageReport | null>(null);
  error = $state<string | null>(null);

  async load() {
    try {
      this.report = await invoke<AiUsageReport | null>("ai_usage_report");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  async refresh() {
    try {
      await invoke("ai_usage_refresh_now");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  async getSettings(): Promise<AiUsageSettings> {
    const s = await modules.getSettings<Partial<AiUsageSettings>>(AI_USAGE_ID);
    return {
      ...DEFAULT_SETTINGS,
      ...(s ?? {}),
      sources: { ...DEFAULT_SETTINGS.sources, ...(s?.sources ?? {}) },
    };
  }

  saveSettings(s: AiUsageSettings) {
    return modules.setSettings(AI_USAGE_ID, s);
  }

  /** Subscribe to live reports; returns the unsubscribe function. */
  subscribe(): () => void {
    let un: UnlistenFn | null = null;
    let dead = false;
    listen<AiUsageReport>(AI_USAGE_EVENT, (e) => (this.report = e.payload)).then((u) => {
      if (dead) u();
      else un = u;
    });
    return () => {
      dead = true;
      un?.();
    };
  }
}

export const aiUsage = new AiUsageStore();
