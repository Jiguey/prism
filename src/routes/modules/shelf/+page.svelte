<script lang="ts">
  import { onMount } from "svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import { shelf, fmtSize, SHELF_ID } from "$lib/stores/mod_shelf.svelte";
  import "$lib/components/settings/settings.css";

  const status = $derived(modules.byId(SHELF_ID));
  const running = $derived(status?.running ?? false);

  onMount(() => {
    if (!modules.value) modules.load();
    shelf.load();
    let off: (() => void) | null = null;
    let gone = false;
    shelf.subscribe().then((u) => (gone ? u() : (off = u)));
    return () => {
      gone = true;
      off?.();
    };
  });
</script>

<div class="st-page">
  <h1 class="st-h1">Shelf</h1>
  <p class="st-lead">
    A temporary drop bin. Drag files or folders onto the Shelf (or this page) to collect them from anywhere, then move
    or copy them all into one folder. Dropping only remembers the paths; nothing is copied, moved or changed until you
    press Move or Copy and confirm, and existing files are never overwritten.
  </p>

  {#if status && !status.enabled}
    <p class="st-note st-warn">The module is disabled. Enable it on the Modules page.</p>
  {:else if status && status.enabled && !status.running}
    <p class="st-note st-warn">The module is enabled but not running{status.error ? `: ${status.error}` : "."}</p>
  {/if}
  {#if shelf.error}<p class="st-note st-danger">{shelf.error}</p>{/if}

  <div class="st-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Shelf window</div>
        <div class="st-sub">{shelf.windowOpen ? "Open at the bottom-right of the screen." : "Closed."}</div>
      </div>
      <span class="st-controls">
        <button class="st-btn" disabled={!running || shelf.windowOpen} onclick={() => shelf.showWindow(true)}>Open Shelf</button>
        <button class="st-btn" disabled={!running || !shelf.windowOpen} onclick={() => shelf.showWindow(false)}>Close Shelf</button>
      </span>
    </div>
  </div>

  <div class="st-card" class:drag={shelf.dragging}>
    <div class="st-card-title">On the shelf ({shelf.items.length})</div>
    {#each shelf.items as it (it.id)}
      <div class="st-row" class:gone={!it.exists}>
        <span class="st-icon">{it.kind === "dir" ? "📁" : "📄"}</span>
        <div class="st-main">
          <div class="st-title name">{it.name}</div>
          <div class="st-sub">{it.exists ? [fmtSize(it.size), it.path].filter(Boolean).join(" · ") : "missing · " + it.path}</div>
        </div>
        <span class="st-controls">
          {#if it.exists}
            <button class="st-btn quiet" onclick={() => shelf.openItem(it.id)}>Open</button>
            <button class="st-btn quiet" onclick={() => shelf.reveal(it.id)}>Show in folder</button>
          {/if}
          <button class="st-btn quiet" onclick={() => shelf.remove(it.id)}>Remove</button>
        </span>
      </div>
    {:else}
      <p class="st-note">Nothing yet. Drop files or folders onto this page or the Shelf window.</p>
    {/each}
  </div>

  {#if shelf.report}
    <div class="st-card">
      <div class="st-card-title">Last result</div>
      {#each shelf.report.done as d (d.to)}
        <div class="st-row"><div class="st-main"><div class="st-title">{d.name}</div><div class="st-sub st-ok">to {d.to}</div></div></div>
      {/each}
      {#each shelf.report.failed as f (f.name)}
        <div class="st-row"><div class="st-main"><div class="st-title">{f.name}</div><div class="st-sub st-danger">{f.error}</div></div></div>
      {/each}
    </div>
  {/if}

  <div class="actions">
    <button class="st-btn primary" disabled={!shelf.items.length || shelf.busy} onclick={() => shelf.transferAll("move")}>Move all to…</button>
    <button class="st-btn" disabled={!shelf.items.length || shelf.busy} onclick={() => shelf.transferAll("copy")}>Copy all to…</button>
    <button class="st-btn quiet" disabled={!shelf.items.length} onclick={() => shelf.clear()}>Clear</button>
  </div>

  <p class="st-note">
    Drag-out of the shelf to other apps isn't possible on Wayland from a web view; use Move/Copy or Show in folder.
  </p>
</div>

<style>
  .actions {
    display: flex;
    gap: 0.6rem;
  }
  .drag {
    outline: 2px dashed rgba(120, 170, 255, 0.8);
  }
  .gone .name {
    text-decoration: line-through;
    opacity: 0.6;
  }
</style>
