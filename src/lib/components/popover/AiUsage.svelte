<script lang="ts">
  import { formatTokens, type AiUsagePopoverState } from "$lib/stores/mod_ai_usage.svelte";

  let { state: snap, onchange }: { state: AiUsagePopoverState | null; onchange?: () => void } = $props();

  const s = $derived(
    snap ?? { today_total: 0, week_total: 0, sources: [], daily: [], scanning: false, last_scan: null },
  );
  const daily = $derived(s.daily ?? []);
  const max = $derived(Math.max(1, ...daily));
</script>

<div class="pv-card ai">
  <div class="head">
    <span class="big">{formatTokens(s.today_total)}</span>
    <span class="unit">tokens today</span>
    {#if s.scanning}<span class="scan">scanning…</span>{/if}
  </div>
  <div class="pv-sub">{formatTokens(s.week_total)} this week</div>

  {#if daily.length}
    <svg class="chart" viewBox="0 0 140 28" preserveAspectRatio="none" aria-label="Tokens per day, last 14 days">
      {#each daily as v, i (i)}
        {@const h = v > 0 ? Math.max(1.5, (v / max) * 26) : 0.8}
        <rect
          x={i * 10 + 1}
          y={28 - h}
          width="8"
          height={h}
          rx="1.5"
          class:today={i === daily.length - 1}
          class:zero={v === 0}
        />
      {/each}
    </svg>
  {/if}

  <div class="pv-divider"></div>
  {#each s.sources as src (src.id)}
    <div class="pv-row src">
      <span class="pv-grow">{src.name}</span>
      {#if src.found}
        <span class="pv-value">{formatTokens(src.today_total)}</span>
        <span class="wk">{formatTokens(src.week_total)} wk</span>
      {:else}
        <span class="dim">not found</span>
      {/if}
    </div>
  {/each}
  {#if !s.sources.length}
    <div class="pv-hint">{s.scanning ? "Reading local logs…" : "No usage found yet."}</div>
  {/if}
</div>

<style>
  .ai {
    padding-bottom: 0.4rem;
  }
  .head {
    display: flex;
    align-items: baseline;
    gap: 0.4rem;
    padding-top: 0.5rem;
  }
  .big {
    font-size: 1.6rem;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }
  .unit {
    color: var(--text-dim);
    font-size: 0.85rem;
  }
  .scan {
    margin-left: auto;
    color: var(--text-dim);
    font-size: 0.75rem;
  }
  .chart {
    width: 100%;
    height: 36px;
    margin: 0.5rem 0 0.2rem;
    display: block;
  }
  .chart rect {
    fill: var(--accent);
    opacity: 0.55;
  }
  .chart rect.today {
    opacity: 1;
  }
  .chart rect.zero {
    fill: var(--text-dim);
    opacity: 0.3;
  }
  .src {
    padding: 0.4rem 0;
    font-size: 0.85rem;
  }
  .wk,
  .dim {
    color: var(--text-dim);
    font-size: 0.78rem;
    white-space: nowrap;
  }
</style>
