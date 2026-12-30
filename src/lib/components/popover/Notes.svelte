<script lang="ts">
  import {
    copyCommand,
    filterCommands,
    listCommands,
    type CommandEntry,
    type NotesPopoverState,
  } from "$lib/stores/mod_notes.svelte";

  // The popover passes the widget payload as `state`; alias it locally so the
  // name does not collide with the `$state` rune.
  let { state: popover }: { state: NotesPopoverState } = $props();

  let query = $state("");
  /** Full list, fetched once the user starts searching (the payload holds only the first 8). */
  let all = $state<CommandEntry[] | null>(null);
  let copiedId = $state<string | null>(null);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  const source = $derived(query.trim() && all ? all : (popover?.commands ?? []));
  const shown = $derived(filterCommands(source, query));

  function onInput() {
    if (query.trim() && !all) {
      listCommands()
        .then((c) => (all = c))
        .catch(() => (all = []));
    }
  }

  async function copy(entry: CommandEntry) {
    if (await copyCommand(entry)) {
      copiedId = entry.id;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => (copiedId = null), 1200);
    }
  }
</script>

<div class="notes">
  <input type="text" placeholder="Search commands…" bind:value={query} oninput={onInput} />
  <div class="list">
    {#each shown as entry (entry.id)}
      <div class="row" title={entry.command}>
        <span class="title">{entry.title}</span>
        <button class:done={copiedId === entry.id} onclick={() => copy(entry)}>
          {copiedId === entry.id ? "Copied" : "Copy"}
        </button>
      </div>
    {:else}
      <div class="empty">{query ? "No match" : "No saved commands"}</div>
    {/each}
  </div>
</div>

<style>
  .notes {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    max-height: 240px;
    font-size: 0.8rem;
  }

  input {
    padding: 0.3rem 0.5rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    font-size: 0.8rem;
    width: 100%;
  }

  .list {
    overflow-y: auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    padding: 0.25rem 0.3rem;
    border-radius: 6px;
  }

  .row:hover {
    background: var(--surface-hover);
  }

  .title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  button {
    flex-shrink: 0;
    font-size: 0.72rem;
    padding: 0.15rem 0.5rem;
    border-radius: 5px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    cursor: pointer;
  }

  button:hover {
    background: var(--surface-active);
  }

  button.done {
    color: var(--ok);
    border-color: var(--ok);
  }

  .empty {
    color: var(--text-dim);
    padding: 0.3rem;
  }
</style>
