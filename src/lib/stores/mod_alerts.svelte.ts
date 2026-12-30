import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface Threshold {
  enabled: boolean;
  value: number;
}

export interface AlertsSettings {
  interval_secs: number;
  cooldown_secs: number;
  sustain_samples: number;
  cpu: Threshold;
  mem: Threshold;
  temp: Threshold;
  disk: Threshold;
  battery_low: Threshold;
}

export const DEFAULT_SETTINGS: AlertsSettings = {
  interval_secs: 10,
  cooldown_secs: 600,
  sustain_samples: 3,
  cpu: { enabled: true, value: 90 },
  mem: { enabled: true, value: 90 },
  temp: { enabled: true, value: 85 },
  disk: { enabled: true, value: 90 },
  battery_low: { enabled: true, value: 15 },
};

export interface DiskSample {
  mount: string;
  used: number;
  total: number;
  percent: number;
}

export interface BatterySample {
  percent: number;
  status: string;
  discharging: boolean;
}

export interface AlertsSample {
  ts: number;
  cpu_percent: number;
  mem_percent: number;
  mem_used: number;
  mem_total: number;
  temp_celsius: number | null;
  disks: DiskSample[];
  disk_percent: number | null;
  battery: BatterySample | null;
}

export type AlertKind = "cpu" | "mem" | "temp" | "disk" | "battery";

export interface AlertEvent {
  ts: number;
  kind: AlertKind;
  message: string;
  value: number;
}

/** Shape of `popover_state()` for the alerts module. */
export interface AlertsPopoverState {
  sample: AlertsSample | null;
  last_event: AlertEvent | null;
  running: boolean;
}

export const KIND_LABEL: Record<AlertKind, string> = {
  cpu: "CPU",
  mem: "Memory",
  temp: "Temperature",
  disk: "Disk",
  battery: "Battery",
};

/** Merge a partial settings object from the backend over the defaults. */
export function withDefaults(raw: Partial<AlertsSettings> | null | undefined): AlertsSettings {
  const r = raw ?? {};
  const th = (k: keyof AlertsSettings & string, d: Threshold): Threshold => {
    const v = r[k] as Partial<Threshold> | undefined;
    return { enabled: v?.enabled ?? d.enabled, value: typeof v?.value === "number" ? v.value : d.value };
  };
  return {
    interval_secs: r.interval_secs ?? DEFAULT_SETTINGS.interval_secs,
    cooldown_secs: r.cooldown_secs ?? DEFAULT_SETTINGS.cooldown_secs,
    sustain_samples: r.sustain_samples ?? DEFAULT_SETTINGS.sustain_samples,
    cpu: th("cpu", DEFAULT_SETTINGS.cpu),
    mem: th("mem", DEFAULT_SETTINGS.mem),
    temp: th("temp", DEFAULT_SETTINGS.temp),
    disk: th("disk", DEFAULT_SETTINGS.disk),
    battery_low: th("battery_low", DEFAULT_SETTINGS.battery_low),
  };
}

class AlertsStore {
  sample = $state<AlertsSample | null>(null);
  history = $state<AlertEvent[]>([]);
  error = $state<string | null>(null);

  private unlisten: UnlistenFn[] = [];

  /** Fetch the last sample and history once (e.g. on mount). */
  async load() {
    try {
      this.sample = await invoke<AlertsSample>("alerts_latest");
    } catch {
      // Not running or no sample yet; the live listener fills it in.
      this.sample = null;
    }
    try {
      this.history = await invoke<AlertEvent[]>("alerts_history");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  /** Subscribe to live samples and events. Returns an unsubscribe function. */
  async subscribe() {
    await this.unsubscribe();
    const a = await listen<AlertsSample>("module:alerts:sample", (e) => {
      this.sample = e.payload;
    });
    const b = await listen<AlertEvent>("module:alerts:event", (e) => {
      this.history = [e.payload, ...this.history].slice(0, 50);
    });
    this.unlisten = [a, b];
    return () => this.unsubscribe();
  }

  async unsubscribe() {
    const fns = this.unlisten;
    this.unlisten = [];
    for (const f of fns) f();
  }

  async clearHistory() {
    try {
      await invoke("alerts_clear_history");
      this.history = [];
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  async testNotification() {
    this.error = null;
    try {
      await invoke("alerts_test_notification");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }
}

export const alerts = new AlertsStore();
