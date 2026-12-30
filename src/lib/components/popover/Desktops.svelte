<script lang="ts">
  import { api, neighbour, type DesktopsSnapshot } from "$lib/stores/mod_desktops.svelte";
  import Icon from "./Icon.svelte";

  // The prop is called `state` (host contract); alias it locally so it does
  // not shadow the `$state` rune.
  let { state: snap, onchange }: { state: DesktopsSnapshot | null; onchange?: () => void } = $props();

  let busy = $state(false);
  let error = $state<string | null>(null);
  /** Id of the desktop being renamed, with the text typed so far. */
  let editing = $state<string | null>(null);
  let draft = $state("");

  const list = $derived(snap?.desktops ?? []);
  const atMax = $derived(list.length >= (snap?.max ?? 20));
  const shownError = $derived(error ?? snap?.error ?? null);

  async function run(fn: () => Promise<unknown>) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await fn();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
      onchange?.();
    }
  }

  function go(id: string) {
    run(() => api.switchTo(id));
  }
  function step(dir: 1 | -1) {
    const n = neighbour(snap, dir);
    if (n) go(n.id);
  }
  function add() {
    run(() => api.create(""));
  }
  function startRename(id: string, name: string) {
    editing = id;
    draft = name;
  }
  function commitRename() {
    const id = editing;
    editing = null;
    if (id && draft.trim()) run(() => api.rename(id, draft));
  }
  function remove(id: string, name: string) {
    if (confirm(`Remove "${name}"? Its windows move to a neighbouring desktop.`)) run(() => api.remove(id));
  }
</script>

<div class="pv-card">
  <div class="pv-row">
    <button class="pv-btn" disabled={busy || list.length < 2} onclick={() => step(-1)} title="Previous desktop">‹ Previous</button>
    <div class="pv-grow count">{list.length} desktop{list.length === 1 ? "" : "s"}</div>
    <button class="pv-btn" disabled={busy || list.length < 2} onclick={() => step(1)} title="Next desktop">Next ›</button>
  </div>

  <div class="pv-divider"></div>

  <div class="list">
    {#each list as d (d.id)}
      <div class="item" class:current={d.current}>
        {#if editing === d.id}
          <!-- svelte-ignore a11y_autofocus -->
          <input
            class="name-input"
            bind:value={draft}
            maxlength="40"
            autofocus
            onkeydown={(e) => {
              if (e.key === "Enter") commitRename();
              else if (e.key === "Escape") editing = null;
            }}
            onblur={commitRename}
          />
        {:else}
          <button class="pick" disabled={busy} onclick={() => go(d.id)} title={d.current ? "Current desktop" : `Switch to ${d.name}`}>
            <span class="dot" class:on={d.current}></span>
            <span class="label">{d.name}</span>
          </button>
          <button class="mini" disabled={busy} onclick={() => startRename(d.id, d.name)} title="Rename">✎</button>
          <button class="mini" disabled={busy || list.length < 2} onclick={() => remove(d.id, d.name)} title="Remove">✕</button>
        {/if}
      </div>
    {/each}
  </div>

  <button class="pv-btn primary add" disabled={busy || atMax} onclick={add}>
    <Icon name="desktops" size={16} /> New desktop
  </button>
  {#if atMax}
    <div class="pv-hint">KWin allows at most {snap?.max} desktops.</div>
  {/if}
  {#if shownError}
    <div class="pv-hint err">{shownError}</div>
  {/if}
</div>

<style>
  .count {
    text-align: center;
    font-variant-numeric: tabular-nums;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-bottom: 10px;
    max-height: 360px;
    overflow-y: auto;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 4px;
    border-radius: 8px;
  }
  .item.current {
    background: color-mix(in srgb, currentColor 10%, transparent);
  }
  .pick {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
    border-radius: 8px;
  }
  .pick:hover:not(:disabled) {
    background: color-mix(in srgb, currentColor 8%, transparent);
  }
  .label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .item.current .label {
    font-weight: 600;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    border: 1.5px solid currentColor;
    opacity: 0.5;
    flex: none;
  }
  .dot.on {
    background: currentColor;
    opacity: 1;
  }
  .mini {
    border: 0;
    background: transparent;
    color: inherit;
    opacity: 0.45;
    cursor: pointer;
    padding: 6px 8px;
    border-radius: 6px;
    font: inherit;
  }
  .mini:hover:not(:disabled) {
    opacity: 1;
    background: color-mix(in srgb, currentColor 10%, transparent);
  }
  .mini:disabled {
    opacity: 0.2;
    cursor: default;
  }
  .name-input {
    flex: 1;
    padding: 7px 10px;
    border-radius: 8px;
    border: 1px solid color-mix(in srgb, currentColor 30%, transparent);
    background: transparent;
    color: inherit;
    font: inherit;
  }
  .add {
    width: 100%;
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 6px;
  }
  .err {
    color: var(--danger);
  }
</style>
