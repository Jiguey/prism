<script lang="ts">
  /** The floating Shelf window (bare route, no app chrome). */
  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { shelf, fmtSize } from "$lib/stores/mod_shelf.svelte";

  let menuId = $state<string | null>(null);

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

  const close = () => getCurrentWindow().close();
</script>

<svelte:window onclick={() => (menuId = null)} onkeydown={(e) => e.key === "Escape" && close()} />

<div class="panel">
  <header>
    <strong>Shelf</strong>
    <span class="count">{shelf.items.length}</span>
    <span class="grow"></span>
    <button class="x" onclick={close} aria-label="Close">×</button>
  </header>

  <div class="drop" class:over={shelf.dragging}>
    <div class="big">Drop files here</div>
    <div class="small">They are only listed, nothing moves until you say so.</div>
  </div>

  <ul>
    {#each shelf.items as it (it.id)}
      <li class:missing={!it.exists}>
        <span class="ico">{it.kind === "dir" ? "📁" : "📄"}</span>
        <span class="nm" title={it.path}>{it.name}</span>
        <span class="sz">{it.exists ? fmtSize(it.size) : "missing"}</span>
        {#if !it.exists}
          <button class="mini" onclick={() => shelf.remove(it.id)}>Remove</button>
        {:else}
          <button
            class="mini"
            aria-label="Actions"
            onclick={(e) => {
              e.stopPropagation();
              menuId = menuId === it.id ? null : it.id;
            }}>⋯</button>
        {/if}
        {#if menuId === it.id}
          <div class="menu">
            <button onclick={() => shelf.openItem(it.id)}>Open</button>
            <button onclick={() => shelf.reveal(it.id)}>Show in folder</button>
            <button onclick={() => shelf.remove(it.id)}>Remove</button>
          </div>
        {/if}
      </li>
    {/each}
  </ul>

  {#if shelf.report}
    <div class="report">
      {#if shelf.report.done.length}<div>{shelf.report.done.length} done.</div>{/if}
      {#each shelf.report.failed as f (f.name)}<div class="err">{f.name}: {f.error}</div>{/each}
    </div>
  {/if}
  {#if shelf.error}<div class="report err">{shelf.error}</div>{/if}

  <footer>
    <button disabled={!shelf.items.length || shelf.busy} onclick={() => shelf.transferAll("move")}>Move all to…</button>
    <button disabled={!shelf.items.length || shelf.busy} onclick={() => shelf.transferAll("copy")}>Copy all to…</button>
    <button class="quiet" disabled={!shelf.items.length} onclick={() => shelf.clear()}>Clear</button>
  </footer>
</div>

<style>
  :global(html),
  :global(body) {
    margin: 0;
    background: #161920;
    overflow: hidden;
  }
  .panel {
    --pv-card: rgba(255, 255, 255, 0.045);
    --pv-border: rgba(255, 255, 255, 0.09);
    --pv-chip: rgba(255, 255, 255, 0.08);
    --pv-chip-hover: rgba(255, 255, 255, 0.13);
    height: 100vh;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding: 0.7rem;
    background: linear-gradient(180deg, #1b1f27 0%, #161920 100%);
    color: #ececf1;
    --text: #ececf1;
    --text-dim: #9a9fab;
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 16px;
    overflow: hidden;
    user-select: none;
    font-size: 0.88rem;
  }
  @media (prefers-color-scheme: light) {
    .panel {
      --pv-card: rgba(0, 0, 0, 0.035);
      --pv-border: rgba(0, 0, 0, 0.09);
      --pv-chip: rgba(0, 0, 0, 0.07);
      --pv-chip-hover: rgba(0, 0, 0, 0.11);
      background: linear-gradient(180deg, #f3f4f7 0%, #e9ebf0 100%);
      color: #1a1a1a;
      --text: #1a1a1a;
      --text-dim: #6b6f78;
      border-color: rgba(0, 0, 0, 0.1);
    }
  }
  header,
  footer {
    display: flex;
    align-items: center;
    gap: 0.4rem;
  }
  .grow {
    flex: 1;
  }
  .count {
    color: var(--text-dim);
  }
  .x {
    font-size: 1.2rem;
    line-height: 1;
    padding: 0 0.4rem;
  }
  button {
    background: var(--pv-chip);
    color: inherit;
    border: 0;
    border-radius: 8px;
    padding: 0.35rem 0.6rem;
    cursor: pointer;
    font: inherit;
  }
  button:hover:not(:disabled) {
    background: var(--pv-chip-hover);
  }
  button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .quiet {
    background: transparent;
  }
  .drop {
    border: 2px dashed var(--pv-border);
    border-radius: 12px;
    padding: 0.9rem 0.5rem;
    text-align: center;
    transition: background 0.12s, border-color 0.12s;
  }
  .drop.over {
    background: rgba(120, 170, 255, 0.16);
    border-color: rgba(120, 170, 255, 0.85);
  }
  .big {
    font-weight: 600;
  }
  .small {
    color: var(--text-dim);
    font-size: 0.78rem;
    margin-top: 0.15rem;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    flex: 1;
    overflow-y: auto;
  }
  li {
    position: relative;
    display: flex;
    align-items: center;
    gap: 0.4rem;
    padding: 0.3rem 0.2rem;
    border-bottom: 1px solid var(--pv-border);
  }
  .nm {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sz {
    color: var(--text-dim);
    font-size: 0.78rem;
  }
  .missing .nm {
    text-decoration: line-through;
    color: var(--text-dim);
  }
  .mini {
    padding: 0.1rem 0.5rem;
  }
  .menu {
    position: absolute;
    right: 0;
    top: 100%;
    z-index: 5;
    display: flex;
    flex-direction: column;
    background: #252a35;
    border: 1px solid var(--pv-border);
    border-radius: 8px;
    padding: 0.2rem;
  }
  .menu button {
    background: transparent;
    text-align: left;
    white-space: nowrap;
    color: #ececf1;
  }
  .report {
    font-size: 0.8rem;
    color: var(--text-dim);
  }
  .err {
    color: #ff7b72;
  }
  footer button:not(.quiet) {
    flex: 1;
  }
</style>
