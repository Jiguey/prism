<script lang="ts">
  import Icon from "./Icon.svelte";
  import {
    formatPercent,
    formatWatts,
    isLow,
    profileLabel,
    setProfile,
    sparkFill,
    sparkPath,
    stateLabel,
    type PowerPeripheral,
    type PowerSnapshot,
  } from "$lib/stores/mod_power.svelte";

  // The prop is called `state` (host contract); alias it locally so it does
  // not shadow the `$state` rune.
  let { state: snap, onchange }: { state: PowerSnapshot | null; onchange?: () => void } = $props();

  let busy = $state(false);
  let error = $state<string | null>(null);
  /** Optimistic selection until the next sample confirms it. */
  let picked = $state<string | null>(null);

  const battery = $derived(snap?.batteries[0] ?? null);
  const watts = $derived(snap?.history.watts ?? []);
  const wattMax = $derived(Math.max(1, ...watts) * 1.15);
  const devices = $derived<PowerPeripheral[]>([
    ...(snap?.peripherals ?? []),
    ...(snap?.ups ?? []).map((u) => ({ kind: "UPS", name: u.name, percent: u.percent, state: u.state })),
  ]);
  const active = $derived(picked ?? snap?.profiles?.active ?? null);

  $effect(() => {
    if (picked !== null && snap?.profiles?.active === picked) picked = null;
  });

  async function choose(name: string) {
    if (busy || name === active) return;
    busy = true;
    error = null;
    picked = name;
    try {
      await setProfile(name);
    } catch (err) {
      picked = null;
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
      onchange?.();
    }
  }
</script>

{#if snap}
  <div class="pv-card">
    {#if battery}
      <div class="top">
        <div class="big" class:low={isLow(battery)}>{formatPercent(battery.percent)}</div>
        <div class="status">
          <div class="status-line">{battery.status_text}</div>
          <div class="pv-sub">{battery.name}</div>
        </div>
      </div>
      <div class="pv-row bar-row">
        <div class="pv-bar"><i class:warn={isLow(battery)} style="width:{Math.min(100, Math.max(0, battery.percent))}%"></i></div>
      </div>
      <div class="pv-divider"></div>
      <div class="pv-row kv">
        <span class="pv-grow">Power draw</span>
        <span class="pv-value">{formatWatts(battery.rate_w)}</span>
      </div>
      <div class="pv-row kv">
        <span class="pv-grow">Battery health</span>
        <span class="pv-value">{battery.health_percent != null ? formatPercent(battery.health_percent) : "—"}</span>
      </div>
      {#if watts.length > 1}
        <div class="spark">
          <span class="spark-cap">{formatWatts(wattMax)}</span>
          <svg viewBox="0 0 300 36" preserveAspectRatio="none">
            <polygon class="fill" points={sparkFill(watts, wattMax)} />
            <polyline class="line" points={sparkPath(watts, wattMax)} />
          </svg>
        </div>
      {/if}
    {:else}
      <div class="pv-row kv">
        <span class="icon"><Icon name="power" size={16} /></span>
        <span class="pv-grow">This computer has no battery</span>
      </div>
      <div class="pv-row kv">
        <span class="pv-grow">Power</span>
        <span class="pv-value">{snap.line_power === false ? "On battery" : "Plugged in"}</span>
      </div>
      {#if snap.cpu_power_w != null}
        <div class="pv-row kv">
          <span class="pv-grow">CPU power</span>
          <span class="pv-value">≈ {formatWatts(snap.cpu_power_w)}</span>
        </div>
        {#if watts.length > 1}
          <div class="spark">
            <span class="spark-cap">{formatWatts(wattMax)}</span>
            <svg viewBox="0 0 300 36" preserveAspectRatio="none">
              <polygon class="fill" points={sparkFill(watts, wattMax)} />
              <polyline class="line" points={sparkPath(watts, wattMax)} />
            </svg>
          </div>
        {/if}
      {/if}
    {/if}
  </div>

  <div class="pv-card gap">
    <div class="pv-row kv"><span class="pv-grow">Power profile</span></div>
    {#if snap.profiles}
      <div class="pv-chips profiles">
        {#each snap.profiles.available as p (p)}
          <button class="pv-chip" class:active={active === p} disabled={busy} onclick={() => choose(p)}>{profileLabel(p)}</button>
        {/each}
      </div>
      {#if error}<p class="pv-hint err">{error}</p>{/if}
    {:else}
      <p class="pv-hint">No power-profiles service running</p>
    {/if}
  </div>

  {#if devices.length > 0}
    <div class="pv-card gap">
      <div class="pv-row kv"><span class="pv-grow">Devices</span></div>
      {#each devices as d, i (d.kind + d.name + i)}
        <div class="dev">
          <div class="dev-head">
            <span class="dev-name" title={d.name}>{d.name}</span>
            <span class="pv-sub dev-kind">{d.kind}{stateLabel(d.state) && d.state !== "discharging" ? ` · ${stateLabel(d.state)}` : ""}</span>
            <span class="pv-value" class:low={isLow(d)}>{formatPercent(d.percent)}</span>
          </div>
          <div class="pv-bar"><i class:warn={isLow(d)} style="width:{Math.min(100, Math.max(0, d.percent))}%"></i></div>
        </div>
      {/each}
    </div>
  {/if}
{:else}
  <div class="pv-card"><p class="pv-hint">Reading UPower… enable the Power module if this persists.</p></div>
{/if}

<style>
  .gap {
    margin-top: 0.6rem;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 0.9rem;
    padding: 0.6rem 0 0.3rem;
  }
  .big {
    font-size: 2rem;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
    line-height: 1;
  }
  .big.low,
  .pv-value.low {
    color: var(--warn);
  }
  .status-line {
    font-size: 0.92rem;
    font-weight: 600;
  }
  .bar-row {
    padding: 0.2rem 0 0.5rem;
  }
  .kv {
    padding: 0.4rem 0;
  }
  .icon {
    display: inline-flex;
    margin-right: 0.5rem;
    color: var(--text-dim);
  }
  .profiles {
    padding: 0.2rem 0 0.6rem;
  }
  .spark {
    position: relative;
    height: 40px;
    margin: 0.2rem 0 0.4rem;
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
  .line {
    fill: none;
    stroke: var(--accent);
    stroke-width: 1.6;
    vector-effect: non-scaling-stroke;
  }
  .fill {
    fill: var(--accent);
    opacity: 0.16;
  }
  .dev {
    padding: 0.35rem 0 0.5rem;
  }
  .dev-head {
    display: flex;
    align-items: baseline;
    gap: 0.5rem;
    margin-bottom: 0.3rem;
    font-size: 0.88rem;
  }
  .dev-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dev-kind {
    white-space: nowrap;
  }
  .err {
    color: var(--danger);
  }
</style>
