<script lang="ts">
  import { onMount } from "svelte";
  import { shelf, type ShelfSnapshot } from "$lib/stores/mod_shelf.svelte";

  let { state: snap, onchange }: { state: ShelfSnapshot | null; onchange?: () => void } = $props();

  const count = $derived(shelf.items.length || (snap?.count ?? 0));
  const names = $derived(shelf.items.length ? shelf.items.slice(0, 4).map((i) => i.name) : (snap?.names ?? []));

  onMount(() => {
    shelf.load();
    let off: (() => void) | null = null;
    let gone = false;
    shelf.subscribe().then((u) => (gone ? u() : (off = u)));
    return () => {
      gone = true;
      off?.();
    };
  });

  async function openShelf() {
    await shelf.showWindow(true);
    onchange?.();
  }
  async function clear() {
    await shelf.clear();
    onchange?.();
  }
</script>

<div class="pv-card" class:drag={shelf.dragging}>
  <div class="pv-row">
    <span class="pv-grow">{count} item{count === 1 ? "" : "s"}</span>
    {#if shelf.dragging}<span class="pv-hint">Drop to add</span>{/if}
  </div>
  {#if names.length}
    {#each names as n, i (i + n)}
      <div class="pv-sub name">{n}</div>
    {/each}
    {#if count > names.length}<div class="pv-hint">and {count - names.length} more</div>{/if}
  {:else}
    <div class="pv-hint">Drop files or folders here to collect them.</div>
  {/if}
  <div class="pv-divider"></div>
  <div class="pv-row">
    <button class="pv-btn" onclick={openShelf}>Open Shelf</button>
    <button class="pv-btn" disabled={!count} onclick={clear}>Clear</button>
    {#if shelf.error}<span class="pv-hint err">{shelf.error}</span>{/if}
  </div>
</div>

<style>
  .drag {
    outline: 2px dashed rgba(120, 170, 255, 0.8);
    outline-offset: -2px;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
