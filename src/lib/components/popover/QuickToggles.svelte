<script lang="ts">
  import Icon from "./Icon.svelte";
  import { quickToggles, type Tile } from "$lib/stores/mod_quick_toggles.svelte";

  // The prop is called `state` (host contract); alias it locally.
  let { state: snap, onchange }: { state: Tile[] | null; onchange?: () => void } = $props();

  let busy = $state(false);
  let error = $state<string | null>(null);
  const tiles = $derived(Array.isArray(snap) ? snap : []);

  async function click(t: Tile) {
    if (busy || t.on === null) return;
    busy = true;
    error = null;
    await quickToggles.set(t.id, !t.on);
    error = quickToggles.error;
    busy = false;
    onchange?.();
  }
</script>

<div class="pv-card">
  <div class="grid">
    {#each tiles as t (t.id)}
      <button
        class="tile"
        class:active={t.on === true}
        disabled={busy || t.on === null}
        title={t.unavailable ?? (t.on ? `${t.label}: on` : `${t.label}: off`)}
        aria-pressed={t.on === true}
        onclick={() => click(t)}
      >
        <Icon name={t.icon} size={22} />
        <span class="label">{t.label}</span>
      </button>
    {/each}
  </div>
  {#if error}
    <div class="pv-hint err">{error}</div>
  {/if}
</div>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(2, 1fr);
    gap: 0.5rem;
  }
  .tile {
    font: inherit;
    color: inherit;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.4rem;
    padding: 0.8rem 0.4rem;
    border-radius: 12px;
    border: 1px solid var(--pv-border);
    background: var(--pv-chip);
    cursor: pointer;
  }
  .tile:hover:not(:disabled) {
    background: var(--pv-chip-hover);
  }
  .tile.active {
    background: color-mix(in srgb, var(--accent) 22%, transparent);
    border-color: var(--accent);
    color: var(--accent);
  }
  .tile:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .label {
    font-size: 0.82rem;
    text-align: center;
    line-height: 1.2;
  }
  .err {
    color: var(--danger);
  }
</style>
