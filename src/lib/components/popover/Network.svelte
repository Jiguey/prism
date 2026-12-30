<script lang="ts">
  import Icon from "./Icon.svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import {
    NETWORK_ID,
    formatBytes,
    formatRate,
    niceMax,
    runSpeedTest,
    sparkScaled,
    sparkScaledFill,
    withDefaults,
    type NetworkSnapshot,
  } from "$lib/stores/mod_network.svelte";

  // The prop is called `state` (host contract); alias it locally so it does
  // not shadow the `$state` rune.
  let { state: snap, onchange }: { state: NetworkSnapshot | null; onchange?: () => void } = $props();

  /** Local override so the unit flips at once; the backend catches up after
   * the settings save restarts the module. */
  let bitsOverride = $state<boolean | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);

  const settings = $derived(withDefaults(snap?.settings));
  const bits = $derived(bitsOverride ?? settings.bits);
  const down = $derived(snap?.history.down ?? []);
  const up = $derived(snap?.history.up ?? []);
  const scaleMax = $derived(niceMax(Math.max(0, ...down, ...up)));
  const apps = $derived(snap?.apps ?? null);
  const location = $derived(
    snap ? (snap.kind === "Wi-Fi" && snap.ssid ? `${snap.ssid} · ${snap.iface}` : `${snap.kind} · ${snap.iface}`) : "",
  );

  $effect(() => {
    // Once the backend reports the unit we asked for, drop the override.
    if (bitsOverride !== null && snap?.settings?.bits === bitsOverride) bitsOverride = null;
  });

  async function toggleUnits() {
    if (busy) return;
    const next = !bits;
    bitsOverride = next;
    busy = true;
    error = null;
    try {
      await modules.setSettings(NETWORK_ID, { ...settings, bits: next });
      if (modules.error) error = modules.error;
    } finally {
      busy = false;
      onchange?.();
    }
  }

  async function speedTest() {
    error = null;
    try {
      await runSpeedTest();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }
</script>

{#if snap}
  <div class="pv-card">
    <div class="rates">
      <div class="rate">
        <div class="rate-value down"><span class="arrow">↓</span> {formatRate(snap.down_bps, bits)}</div>
        <div class="pv-sub">Download</div>
      </div>
      <div class="rate-sep"></div>
      <div class="rate">
        <div class="rate-value up"><span class="arrow">↑</span> {formatRate(snap.up_bps, bits)}</div>
        <div class="pv-sub">Upload</div>
      </div>
      <span class="pv-grow"></span>
      <button class="pv-chip unit" class:active={bits} disabled={busy} onclick={toggleUnits} title="Switch between bytes and bits per second">
        {bits ? "bit/s" : "B/s"}
      </button>
    </div>

    <div class="spark">
      <span class="spark-cap">{formatRate(scaleMax, bits)}</span>
      <svg viewBox="0 0 300 36" preserveAspectRatio="none">
        <polygon class="fill down" points={sparkScaledFill(down, scaleMax)} />
        <polygon class="fill up" points={sparkScaledFill(up, scaleMax)} />
        <polyline class="line down" points={sparkScaled(down, scaleMax)} />
        <polyline class="line up" points={sparkScaled(up, scaleMax)} />
      </svg>
    </div>

    <div class="pv-divider"></div>

    <div class="label">Apps using network</div>
    {#if apps === null}
      <div class="pv-hint">Measuring…</div>
    {:else if apps.length === 0}
      <div class="pv-hint">Nothing active</div>
    {:else}
      {#each apps.slice(0, 5) as a (a.name)}
        <div class="app">
          <span class="app-name" title={a.name}>{a.name}</span>
          <span class="app-count">{a.connections} {a.connections === 1 ? "connection" : "connections"}</span>
        </div>
      {/each}
    {/if}

    <div class="pv-divider"></div>

    <div class="pv-row kv">
      <span class="pv-grow">This session</span>
      <span class="pv-value"><span class="down">↓</span>{formatBytes(snap.session_rx)} <span class="up">↑</span>{formatBytes(snap.session_tx)}</span>
    </div>

    <div class="pv-divider"></div>

    <div class="pv-row kv">
      <span class="pv-grow">Local IPv4</span>
      <span class="pv-value">
        {snap.ipv4 ?? "—"}
        <span class="where">({location})</span>
      </span>
    </div>

    <div class="pv-divider"></div>

    <div class="pv-row">
      <button class="pv-btn" onclick={speedTest} title={settings.speed_test_url}>
        <Icon name="clock" size={14} /> Speed test
      </button>
      {#if error}
        <span class="pv-hint err">{error}</span>
      {/if}
    </div>
  </div>
{:else}
  <div class="pv-card"><p class="pv-hint">Sampling… enable the Network module if this persists.</p></div>
{/if}

<style>
  .rates {
    display: flex;
    align-items: center;
    gap: 0.9rem;
    padding: 0.6rem 0 0.4rem;
  }
  .rate-value {
    font-size: 1.15rem;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .rate-sep {
    width: 1px;
    height: 2rem;
    background: var(--pv-border);
  }
  .arrow {
    font-weight: 600;
  }
  .down {
    color: #4f8df7;
  }
  .up {
    color: #3fd0b8;
  }
  .pv-value .down,
  .pv-value .up {
    margin-right: 0.15rem;
  }
  .pv-value .up {
    margin-left: 0.45rem;
  }
  .unit {
    padding: 0.3rem 0.7rem;
    font-size: 0.78rem;
    flex-shrink: 0;
  }

  .spark {
    position: relative;
    height: 40px;
    margin: 0.2rem 0 0.3rem;
    border-bottom: 1px solid var(--pv-border);
  }
  .spark-cap {
    position: absolute;
    left: 0;
    top: 0;
    font-size: 0.7rem;
    color: var(--text-dim);
    background: var(--pv-card);
    padding-right: 0.3rem;
    z-index: 1;
    font-variant-numeric: tabular-nums;
  }
  .spark svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  .spark::before {
    content: "";
    position: absolute;
    left: 3.6rem;
    right: 0;
    top: 0.45rem;
    border-top: 1px dashed var(--pv-border);
  }
  .line {
    fill: none;
    stroke-width: 1.6;
    vector-effect: non-scaling-stroke;
  }
  .line.down {
    stroke: #4f8df7;
  }
  .line.up {
    stroke: #3fd0b8;
  }
  .fill {
    opacity: 0.16;
  }
  .fill.down {
    fill: #4f8df7;
  }
  .fill.up {
    fill: #3fd0b8;
  }

  .label {
    font-size: 0.82rem;
    color: var(--text-dim);
    padding: 0.5rem 0 0.2rem;
  }
  .app {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.25rem 0;
    font-size: 0.88rem;
  }
  .app-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .app-count {
    color: var(--text-dim);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .kv {
    padding: 0.5rem 0;
  }
  .where {
    color: var(--text-dim);
    font-weight: 400;
    font-size: 0.82rem;
  }
  .pv-btn {
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
  }
  .err {
    color: var(--danger);
    padding: 0;
  }
</style>
