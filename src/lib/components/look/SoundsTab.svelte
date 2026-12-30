<script lang="ts">
  import { onMount } from "svelte";
  import { soundEvents } from "$lib/stores/soundEvents.svelte";
  import "$lib/components/settings/settings.css";

  onMount(() => {
    if (!soundEvents.value) soundEvents.load();
    // Leaving the tab drops the "playing" highlight (the old page did the same on navigation).
    return () => {
      soundEvents.playingId = null;
    };
  });
</script>

<p class="st-lead">Press play to hear a sound. Replace swaps in your own file.</p>

{#if soundEvents.loading}
  <p class="st-note">Resolving…</p>
{:else if !soundEvents.value}
  <p class="st-danger">{soundEvents.error}</p>
{:else}
  {#if soundEvents.error}<p class="st-danger">{soundEvents.error}</p>{/if}

  <div class="st-card">
    <div class="group-head">
      <span class="group-name">System sounds</span>
      <span class="st-dim group-count">{soundEvents.value.length}</span>
    </div>
    {#each soundEvents.value as event (event.id)}
      {@const playing = soundEvents.playingId === event.id}
      {@const busy = soundEvents.busyId === event.id}
      <div class="st-row" class:unavailable={!event.available}>
        <button class="play" class:on={playing} disabled={!event.available} title="Play" aria-label="Play {event.label}" onclick={() => soundEvents.play(event)}>
          {playing ? "■" : "▶"}
        </button>
        <div class="st-main">
          <div class="st-title">{event.label}</div>
          {#if event.overridden}<div class="st-sub">Custom sound</div>{/if}
        </div>
        {#if event.overridden}
          <button class="st-btn quiet" disabled={busy} title="Back to the theme's original sound" onclick={() => soundEvents.reset(event)}>Reset</button>
        {/if}
        <button class="st-btn" disabled={busy} title="Replace with a different sound" onclick={() => soundEvents.replace(event)}>Replace</button>
      </div>
    {/each}
  </div>
{/if}

<style>
  .group-head {
    display: flex;
    align-items: center;
    gap: 0.7rem;
    padding: 0.8rem 0 0.3rem;
  }
  .group-name {
    font-weight: 700;
    flex: 1;
  }
  .group-count {
    font-size: 0.85rem;
  }
  .unavailable {
    opacity: 0.5;
  }
  .play {
    flex: none;
    width: 30px;
    height: 30px;
    border: 0;
    border-radius: 50%;
    background: var(--surface-active);
    color: var(--accent);
    font-size: 0.75rem;
    cursor: pointer;
  }
  .play:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 22%, var(--surface-active));
  }
  .play.on {
    background: var(--accent);
    color: white;
  }
  .play:disabled {
    cursor: default;
  }
</style>
