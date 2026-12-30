<script lang="ts">
  import { iconSrc } from "$lib/utilities/iconSrc";
  import type { AppRowData } from "./model";

  let {
    row,
    busy = false,
    onReplace,
    onReset,
  }: {
    row: AppRowData;
    busy?: boolean;
    onReplace?: () => void;
    onReset?: () => void;
  } = $props();

  const src = $derived(iconSrc(row.path));
  const inst = $derived(row.installed);
</script>

<div class="st-row app" class:busy>
  <div class="thumb">
    {#if src}
      <img {src} alt="" />
    {:else}
      <span>{row.name.charAt(0).toUpperCase()}</span>
    {/if}
  </div>

  <div class="st-main">
    <div class="st-title name">
      {row.name}
      {#if row.inDock}<span class="dockmark" title="Pinned in the dock">dock</span>{/if}
      {#if inst?.icon_support === "poor"}
        <span class="warn" title={inst.note} aria-label={inst.note}></span>
      {/if}
    </div>
    <div class="st-sub pkg" title={inst?.desktop_path ?? row.id}>{inst?.package ?? row.id}</div>
  </div>

  {#if onReplace}<button class="st-btn quiet" onclick={onReplace} disabled={busy}>Replace icon</button>{/if}
  {#if row.overridden && onReset}<button class="st-btn quiet" onclick={onReset} disabled={busy}>Reset</button>{/if}
  {#if inst}
    {#if inst.icon_support === "poor"}
      <a class="st-btn quiet" href="/modules/uninstaller?find={encodeURIComponent(inst.name)}" title="Search the pacman repos for a native package">Find on pacman</a>
    {/if}
    <a class="st-btn" href="/modules/uninstaller?pkg={encodeURIComponent(inst.package ?? inst.id)}" title="Open in the Uninstaller module">Uninstall</a>
  {/if}
</div>

<style>
  .busy {
    opacity: 0.55;
  }
  .thumb {
    width: 36px;
    height: 36px;
    flex: none;
    border-radius: 9px;
    background: var(--surface-active);
    display: grid;
    place-items: center;
    overflow: hidden;
    color: var(--text-dim);
    font-weight: 600;
  }
  .thumb img {
    width: 28px;
    height: 28px;
    object-fit: contain;
  }
  .name {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .pkg {
    font-family: monospace;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dockmark {
    font-size: 0.68rem;
    color: var(--accent);
  }
  .warn {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--warn);
    cursor: help;
    flex: none;
  }
  a.st-btn {
    text-decoration: none;
    white-space: nowrap;
  }
</style>
