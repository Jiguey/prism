<script lang="ts">
  import { iconSrc } from "$lib/utilities/iconSrc";

  let {
    name,
    path,
    overridden = false,
    onReplace,
    onReset,
  }: {
    name: string;
    path: string | null;
    overridden?: boolean;
    onReplace?: () => void;
    onReset?: () => void;
  } = $props();

  const src = $derived(iconSrc(path));
  const interactive = $derived(!!onReplace);
</script>

<div class="tile" class:interactive class:overridden>
  <div class="icon">
    {#if src}
      <img {src} alt="" />
    {:else}
      <span class="placeholder">?</span>
    {/if}

    {#if interactive}
      <div class="actions">
        <button class="action" title="Replace icon" onclick={onReplace}>✎</button>
        {#if overridden && onReset}
          <button class="action" title="Reset to original" onclick={onReset}>↺</button>
        {/if}
      </div>
    {/if}
  </div>
  <span class="name">{name}</span>
</div>

<style>
  .tile {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.4rem;
    padding: 0.75rem 0.5rem;
    border-radius: 10px;
  }

  .tile:hover {
    background: var(--surface-hover);
  }

  .icon {
    position: relative;
    width: 40px;
    height: 40px;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .icon img {
    max-width: 100%;
    max-height: 100%;
  }

  .tile.overridden .icon {
    outline: 2px solid var(--accent);
    outline-offset: 3px;
    border-radius: 8px;
  }

  .placeholder {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 1px dashed var(--border);
    border-radius: 8px;
    color: var(--text-dim);
    font-size: 0.85rem;
  }

  .name {
    font-size: 0.78rem;
    text-align: center;
    line-height: 1.25;
    color: var(--text);
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    width: 100%;
  }

  .actions {
    position: absolute;
    inset: -6px;
    display: none;
    align-items: center;
    justify-content: center;
    gap: 0.25rem;
    background: color-mix(in srgb, var(--bg) 75%, transparent);
    border-radius: 8px;
  }

  .tile.interactive:hover .actions {
    display: flex;
  }

  .action {
    width: 20px;
    height: 20px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--border);
    border-radius: 5px;
    background: var(--surface);
    color: var(--text);
    font-size: 0.7rem;
    line-height: 1;
    cursor: pointer;
    padding: 0;
  }

  .action:hover {
    background: var(--accent);
    color: white;
    border-color: var(--accent);
  }
</style>
