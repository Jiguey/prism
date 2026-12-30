<script lang="ts">
  import { onMount } from "svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import {
    alerts,
    withDefaults,
    KIND_LABEL,
    type AlertsSample,
    type AlertsSettings,
  } from "$lib/stores/mod_alerts.svelte";

  type MetricKey = "cpu" | "mem" | "temp" | "disk" | "battery_low";

  interface MetricDef {
    key: MetricKey;
    label: string;
    unit: string;
    hint: string;
    min: number;
    max: number;
    /** Current reading from a sample, or null if unavailable. */
    live: (s: AlertsSample) => number | null;
    /** Extra detail shown under the live value. */
    detail?: (s: AlertsSample) => string | null;
  }

  const METRICS: MetricDef[] = [
    {
      key: "cpu",
      label: "CPU",
      unit: "%",
      hint: "Alert when total CPU usage is above",
      min: 1,
      max: 100,
      live: (s) => s.cpu_percent,
    },
    {
      key: "mem",
      label: "Memory",
      unit: "%",
      hint: "Alert when memory in use is above",
      min: 1,
      max: 100,
      live: (s) => s.mem_percent,
      detail: (s) => `${gib(s.mem_used)} / ${gib(s.mem_total)} GiB`,
    },
    {
      key: "temp",
      label: "Temperature",
      unit: "°C",
      hint: "Alert when the hottest sensor is above",
      min: 30,
      max: 120,
      live: (s) => s.temp_celsius,
    },
    {
      key: "disk",
      label: "Disk",
      unit: "%",
      hint: "Alert when / or /home is fuller than",
      min: 1,
      max: 100,
      live: (s) => s.disk_percent,
      detail: (s) => (s.disks.length ? s.disks.map((d) => `${d.mount} ${d.percent.toFixed(0)}%`).join(" · ") : null),
    },
    {
      key: "battery_low",
      label: "Battery",
      unit: "%",
      hint: "Alert when discharging and the charge is below",
      min: 1,
      max: 99,
      live: (s) => s.battery?.percent ?? null,
      detail: (s) => s.battery?.status ?? "No battery detected",
    },
  ];

  let settings = $state<AlertsSettings>(withDefaults(null));
  let loaded = $state(false);
  let saved = $state(false);
  let loadError = $state<string | null>(null);

  const status = $derived(modules.byId("alerts"));
  const saving = $derived(modules.busyId === "alerts");

  function gib(b: number) {
    return (b / 1024 ** 3).toFixed(1);
  }

  function fmtValue(v: number | null, unit: string) {
    if (v === null) return "—";
    return `${v.toFixed(unit === "°C" ? 0 : 0)}${unit}`;
  }

  /** Fixed bands for the live value colour; battery is inverted. */
  function band(key: MetricKey, v: number | null): "" | "warn" | "danger" {
    if (v === null) return "";
    if (key === "battery_low") {
      if (v <= 15) return "danger";
      if (v <= 30) return "warn";
      return "";
    }
    if (v >= 90) return "danger";
    if (v >= 75) return "warn";
    return "";
  }

  function fmtTime(ts: number) {
    return new Date(ts * 1000).toLocaleString(undefined, {
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    });
  }

  async function save() {
    saved = false;
    await modules.setSettings("alerts", $state.snapshot(settings));
    if (!modules.error) {
      saved = true;
      setTimeout(() => (saved = false), 2000);
    }
  }

  onMount(() => {
    if (!modules.value) modules.load();
    let unsub: (() => Promise<void>) | null = null;
    (async () => {
      try {
        settings = withDefaults(await modules.getSettings<Partial<AlertsSettings>>("alerts"));
      } catch (err) {
        loadError = err instanceof Error ? err.message : String(err);
      } finally {
        loaded = true;
      }
      await alerts.load();
      unsub = await alerts.subscribe();
    })();
    return () => {
      unsub?.();
      alerts.unsubscribe();
    };
  });
</script>

<div class="page">
  <h1>Alerts</h1>
  <p class="dim">
    A desktop notification when CPU, memory, temperature, disk or battery cross a threshold. A
    condition must hold for several consecutive samples before it fires, and each one is rate
    limited by the cooldown.
  </p>

  {#if status && !status.enabled}
    <p class="notice">The module is disabled, so nothing is being sampled. Enable it on the Modules page.</p>
  {:else if status && status.enabled && !status.running}
    <p class="notice">The module is enabled but not running{status.error ? `: ${status.error}` : "."}</p>
  {/if}

  {#if loadError}
    <p class="error">{loadError}</p>
  {/if}
  {#if modules.error}
    <p class="error">{modules.error}</p>
  {/if}
  {#if alerts.error}
    <p class="error">{alerts.error}</p>
  {/if}

  <h2>Thresholds</h2>
  <div class="metrics">
    {#each METRICS as m (m.key)}
      {@const live = alerts.sample ? m.live(alerts.sample) : null}
      {@const detail = alerts.sample && m.detail ? m.detail(alerts.sample) : null}
      <div class="metric" class:off={!settings[m.key].enabled}>
        <label class="check">
          <input type="checkbox" bind:checked={settings[m.key].enabled} disabled={!loaded} />
          <span class="label">{m.label}</span>
        </label>
        <div class="hint">{m.hint}</div>
        <div class="input">
          <input
            type="number"
            min={m.min}
            max={m.max}
            step="1"
            bind:value={settings[m.key].value}
            disabled={!loaded || !settings[m.key].enabled}
          />
          <span class="unit">{m.unit}</span>
        </div>
        <div class="live">
          <span class="value {band(m.key, live)}">{fmtValue(live, m.unit)}</span>
          {#if detail}
            <span class="detail">{detail}</span>
          {/if}
        </div>
      </div>
    {/each}
  </div>

  <h2>Timing</h2>
  <div class="timing">
    <label>
      <span>Sample every</span>
      <span class="input">
        <input type="number" min="1" max="3600" step="1" bind:value={settings.interval_secs} disabled={!loaded} />
        <span class="unit">s</span>
      </span>
    </label>
    <label>
      <span>Sustain for</span>
      <span class="input">
        <input type="number" min="1" max="100" step="1" bind:value={settings.sustain_samples} disabled={!loaded} />
        <span class="unit">samples</span>
      </span>
    </label>
    <label>
      <span>Cooldown</span>
      <span class="input">
        <input type="number" min="0" max="86400" step="1" bind:value={settings.cooldown_secs} disabled={!loaded} />
        <span class="unit">s</span>
      </span>
    </label>
  </div>
  <p class="dim small">
    A condition fires after {settings.sustain_samples} consecutive samples
    (about {settings.sustain_samples * settings.interval_secs} s), then at most once every
    {settings.cooldown_secs} s while it persists.
  </p>

  <div class="actions">
    <button class="btn primary" onclick={save} disabled={!loaded || saving}>
      {saving ? "Saving…" : "Save"}
    </button>
    {#if saved}
      <span class="saved">Saved</span>
    {/if}
    <button class="btn" onclick={() => alerts.testNotification()}>Send test notification</button>
    {#if alerts.sample}
      <span class="stamp">Last sample {fmtTime(alerts.sample.ts)}</span>
    {/if}
  </div>

  <div class="history-head">
    <h2>History</h2>
    {#if alerts.history.length}
      <button class="btn" onclick={() => alerts.clearHistory()}>Clear</button>
    {/if}
  </div>
  {#if alerts.history.length === 0}
    <p class="dim">No alerts yet.</p>
  {:else}
    <table>
      <thead>
        <tr>
          <th>Time</th>
          <th>Kind</th>
          <th>Message</th>
        </tr>
      </thead>
      <tbody>
        {#each alerts.history as ev, i (ev.ts + ":" + ev.kind + ":" + i)}
          <tr>
            <td class="time">{fmtTime(ev.ts)}</td>
            <td><span class="kind {ev.kind}">{KIND_LABEL[ev.kind] ?? ev.kind}</span></td>
            <td>{ev.message}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</div>

<style>
  .page {
    max-width: 900px;
  }
  .dim {
    color: var(--text-dim);
    font-size: 0.9rem;
  }
  .small {
    font-size: 0.8rem;
    margin-top: 0.4rem;
  }
  h2 {
    margin: 1.5rem 0 0.6rem;
    font-size: 1rem;
    color: var(--text-dim);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .notice {
    font-size: 0.86rem;
    padding: 0.5rem 0.75rem;
    border-radius: 8px;
    border: 1px solid color-mix(in srgb, var(--warn) 50%, var(--border));
    background: color-mix(in srgb, var(--warn) 10%, transparent);
  }
  .error {
    color: var(--danger);
  }

  .metrics {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .metric {
    display: grid;
    grid-template-columns: 140px 1fr 140px 180px;
    align-items: center;
    gap: 0.75rem;
    padding: 0.6rem 0.9rem;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
  }
  .metric.off {
    opacity: 0.6;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    cursor: pointer;
  }
  .label {
    font-weight: 600;
  }
  .hint {
    font-size: 0.82rem;
    color: var(--text-dim);
  }
  .input {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
  }
  .input input {
    width: 5.2em;
    padding: 0.35rem 0.5rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    font: inherit;
    font-size: 0.9rem;
    text-align: right;
  }
  .unit {
    font-size: 0.8rem;
    color: var(--text-dim);
  }
  .live {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    line-height: 1.2;
  }
  .value {
    font-family: monospace;
    font-size: 1.05rem;
    font-weight: 600;
    color: var(--ok);
  }
  .value.warn {
    color: var(--warn);
  }
  .value.danger {
    color: var(--danger);
  }
  .detail {
    font-size: 0.72rem;
    color: var(--text-dim);
    font-family: monospace;
  }

  .timing {
    display: flex;
    flex-wrap: wrap;
    gap: 1.25rem;
  }
  .timing label {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    font-size: 0.9rem;
  }

  .actions {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin-top: 1.25rem;
  }
  .saved {
    font-size: 0.82rem;
    color: var(--ok);
  }
  .stamp {
    margin-left: auto;
    font-size: 0.78rem;
    color: var(--text-dim);
  }
  .btn {
    font: inherit;
    font-size: 0.82rem;
    padding: 0.35rem 0.8rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    cursor: pointer;
  }
  .btn:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }

  .history-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .history-head h2 {
    margin-bottom: 0.6rem;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.88rem;
  }
  th {
    text-align: left;
    font-weight: 600;
    font-size: 0.8rem;
    color: var(--text-dim);
    padding: 0.4rem 0.6rem;
    border-bottom: 1px solid var(--border);
  }
  td {
    padding: 0.45rem 0.6rem;
    border-bottom: 1px solid var(--border);
    vertical-align: middle;
  }
  tr:hover td {
    background: var(--surface-hover);
  }
  .time {
    white-space: nowrap;
    color: var(--text-dim);
    font-size: 0.8rem;
  }
  .kind {
    font-size: 0.74rem;
    font-weight: 600;
    padding: 0.12rem 0.5rem;
    border-radius: 999px;
    background: var(--surface-active);
  }
  .kind.battery {
    color: #fff;
    background: var(--danger);
  }
</style>
