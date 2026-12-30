<script lang="ts">
  import { copyCommand, type CommandEntry } from "$lib/stores/mod_notes.svelte";

  let { entry, ondelete }: { entry: CommandEntry; ondelete?: (id: string) => void } = $props();

  let copied = $state(false);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  async function copy() {
    if (await copyCommand(entry)) {
      copied = true;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => (copied = false), 1500);
    }
  }
</script>

<div class="card">
  <div class="head">
    <div class="title-row">
      <span class="title">{entry.title}</span>
      {#each entry.tags as tag (tag)}
        <span class="tag">#{tag}</span>
      {/each}
    </div>
    <div class="actions">
      <button class="copy" class:done={copied} onclick={copy} title="Copy to clipboard (never run)">
        {copied ? "Copied" : "Copy"}
      </button>
      {#if ondelete}
        <button class="danger" onclick={() => ondelete?.(entry.id)} title="Remove from Commands.md">
          Delete
        </button>
      {/if}
    </div>
  </div>
  {#if entry.description}
    <p class="desc">{entry.description}</p>
  {/if}
  <pre><code>{entry.command}</code></pre>
  {#if entry.placeholders.length}
    <div class="ph">
      Asks for: {#each entry.placeholders as p, i (p)}{i ? ", " : ""}<code>{"{{"}{p}{"}}"}</code>{/each}
    </div>
  {/if}
</div>

<style>
  .card {
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
    padding: 0.7rem 0.85rem;
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 0.75rem;
  }

  .title-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.4rem;
    min-width: 0;
  }

  .title {
    font-weight: 600;
  }

  .tag {
    font-size: 0.75rem;
    color: var(--text-dim);
    background: var(--surface-active);
    padding: 0.05rem 0.45rem;
    border-radius: 999px;
  }

  .actions {
    display: flex;
    gap: 0.35rem;
    flex-shrink: 0;
  }

  button {
    font-size: 0.8rem;
    padding: 0.25rem 0.65rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    cursor: pointer;
  }

  button:hover {
    background: var(--surface-hover);
  }

  .copy.done {
    color: var(--ok);
    border-color: var(--ok);
  }

  .danger:hover {
    color: var(--danger);
    border-color: var(--danger);
  }

  .desc {
    margin: 0;
    font-size: 0.85rem;
    color: var(--text-dim);
  }

  pre {
    margin: 0;
    padding: 0.5rem 0.65rem;
    border-radius: 6px;
    background: var(--surface-active);
    font-family: monospace;
    font-size: 0.82rem;
    white-space: pre-wrap;
    word-break: break-all;
    overflow-x: auto;
  }

  .ph {
    font-size: 0.75rem;
    color: var(--text-dim);
  }

  .ph code {
    font-family: monospace;
  }
</style>
