<script lang="ts">
  import { KIND_LABEL, type AlertsPopoverState } from "$lib/stores/mod_alerts.svelte";

  // `onchange` is part of the popover widget contract; this widget is
  // read-only so it never calls it.
  let { state }: { state: AlertsPopoverState | null | undefined; onchange?: () => void } = $props();

  const sample = $derived(state?.sample ?? null);

  interface Meter {
    key: string;
    label: string;
    value: number | null;
    unit: string;
    /** Fill level 0–100 for the bar. */
    fill: number;
    tone: "ok" | "warn" | "danger" | "none";
  }

  /** Fixed bands: ≥90 danger, ≥75 warn; battery is inverted (≤15 / ≤30). */
  function toneFor(key: string, v: number | null): Meter["tone"] {
    if (v === null) return "none";
    if (key === "battery") {
      if (v <= 15) return "danger";
      if (v <= 30) return "warn";
      return "ok";
    }
    if (v >= 90) return "danger";
    if (v >= 75) return "warn";
    return "ok";
  }

  const meters = $derived.by<Meter[]>(() => {
    if (!sample) return [];
    const mk = (key: string, label: string, value: number | null, unit: string, scale = 100): Meter => ({
      key,
      label,
      value,
      unit,
      fill: value === null ? 0 : Math.max(0, Math.min(100, (value / scale) * 100)),
      tone: toneFor(key, value),
    });
    const out: Meter[] = [
      mk("cpu", "CPU", sample.cpu_percent, "%"),
      mk("mem", "Mem", sample.mem_percent, "%"),
      mk("temp", "Temp", sample.temp_celsius, "°C"),
      mk("disk", "Disk", sample.disk_percent, "%"),
    ];
    if (sample.battery) out.push(mk("battery", "Batt", sample.battery.percent, "%"));
    return out;
  });

  function fmtTime(ts: number) {
    return new Date(ts * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  }
</script>

<div class="alerts">
  {#if !state?.running}
    <div class="dim">Not running</div>
  {:else if !sample}
    <div class="dim">Waiting for first sample…</div>
  {:else}
    <div class="meters">
      {#each meters as m (m.key)}
        <div class="meter" title="{m.label}: {m.value === null ? 'n/a' : m.value.toFixed(0) + m.unit}">
          <div class="top">
            <span class="label">{m.label}</span>
            <span class="val {m.tone}">{m.value === null ? "—" : m.value.toFixed(0) + m.unit}</span>
          </div>
          <div class="bar">
            <div class="fill {m.tone}" style="width: {m.fill}%"></div>
          </div>
        </div>
      {/each}
    </div>
  {/if}

  {#if state?.last_event}
    {@const ev = state.last_event}
    <div class="last" class:battery={ev.kind === "battery"}>
      <span class="kind">{KIND_LABEL[ev.kind] ?? ev.kind}</span>
      <span class="msg">{ev.message}</span>
      <span class="time">{fmtTime(ev.ts)}</span>
    </div>
  {:else if state?.running}
    <div class="dim last">No alerts yet</div>
  {/if}
</div>

<style>
  .alerts {
    font-size: 0.8rem;
    max-height: 160px;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .dim {
    color: var(--text-dim);
  }
  .meters {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(56px, 1fr));
    gap: 0.5rem;
  }
  .meter {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }
  .top {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 0.25rem;
  }
  .label {
    color: var(--text-dim);
    font-size: 0.72rem;
  }
  .val {
    font-family: monospace;
    font-weight: 600;
  }
  .val.ok {
    color: var(--ok);
  }
  .val.warn {
    color: var(--warn);
  }
  .val.danger {
    color: var(--danger);
  }
  .val.none {
    color: var(--text-dim);
  }
  .bar {
    height: 5px;
    border-radius: 999px;
    background: var(--surface-active);
    overflow: hidden;
  }
  .fill {
    height: 100%;
    border-radius: 999px;
    background: var(--ok);
    transition: width 0.3s;
  }
  .fill.warn {
    background: var(--warn);
  }
  .fill.danger {
    background: var(--danger);
  }
  .fill.none {
    background: transparent;
  }
  .last {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    min-width: 0;
    padding-top: 0.4rem;
    border-top: 1px solid var(--border);
  }
  .last.battery .kind {
    background: var(--danger);
    color: #fff;
  }
  .kind {
    flex-shrink: 0;
    font-size: 0.68rem;
    font-weight: 600;
    padding: 0.05rem 0.4rem;
    border-radius: 999px;
    background: var(--surface-active);
  }
  .msg {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .time {
    flex-shrink: 0;
    color: var(--text-dim);
    font-size: 0.7rem;
  }
</style>
