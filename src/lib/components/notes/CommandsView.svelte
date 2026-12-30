<script lang="ts">
  import CommandCard from "./CommandCard.svelte";
  import { filterCommands, notes } from "$lib/stores/mod_notes.svelte";

  let query = $state("");
  let showAdd = $state(false);

  let title = $state("");
  let tags = $state("");
  let description = $state("");
  let command = $state("");
  let adding = $state(false);

  const filtered = $derived(filterCommands(notes.commands, query));

  async function add(e: SubmitEvent) {
    e.preventDefault();
    if (!title.trim() || !command.trim()) return;
    adding = true;
    const ok = await notes.addCommand(
      title,
      tags
        .split(",")
        .map((t) => t.trim())
        .filter(Boolean),
      description.trim() || null,
      command,
    );
    adding = false;
    if (ok) {
      title = tags = description = command = "";
      showAdd = false;
    }
  }

  async function del(id: string) {
    const entry = notes.commands.find((c) => c.id === id);
    if (!confirm(`Delete "${entry?.title ?? id}" from Commands?`)) return;
    await notes.deleteCommand(id);
  }
</script>

<div class="view">
  <div class="bar">
    <input type="text" placeholder="Search title, tags or command…" bind:value={query} />
    <span class="count">{filtered.length} of {notes.commands.length}</span>
    <button class="primary" onclick={() => (showAdd = !showAdd)}>
      {showAdd ? "Cancel" : "Add command"}
    </button>
  </div>

  {#if showAdd}
    <form class="add" onsubmit={add}>
      <input type="text" placeholder="Title" bind:value={title} required />
      <input type="text" placeholder="Tags, comma separated (optional)" bind:value={tags} />
      <input type="text" placeholder="One-line description (optional)" bind:value={description} />
      <textarea
        placeholder={"Command — use {{name}} for values to ask for when copying"}
        rows="3"
        bind:value={command}
        required
      ></textarea>
      <div class="row">
        <span class="dim">Saved to Commands.md. Prism only copies commands; it never runs them.</span>
        <button class="primary" type="submit" disabled={adding || !title.trim() || !command.trim()}>
          Save
        </button>
      </div>
    </form>
  {/if}

  {#if !notes.commands.length}
    <p class="dim">No saved commands yet. Add one above, or edit the raw file.</p>
  {:else if !filtered.length}
    <p class="dim">Nothing matches "{query}".</p>
  {:else}
    <div class="list">
      {#each filtered as entry (entry.id)}
        <CommandCard {entry} ondelete={del} />
      {/each}
    </div>
  {/if}
</div>

<style>
  .view {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .bar {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }

  .bar input {
    flex: 1;
  }

  .count {
    font-size: 0.8rem;
    color: var(--text-dim);
    white-space: nowrap;
  }

  input,
  textarea {
    padding: 0.45rem 0.7rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    font-size: 0.9rem;
    font-family: inherit;
  }

  textarea {
    font-family: monospace;
    resize: vertical;
  }

  button {
    font-size: 0.85rem;
    padding: 0.4rem 0.8rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    cursor: pointer;
    white-space: nowrap;
  }

  button:hover {
    background: var(--surface-hover);
  }

  button.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }

  button:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .add {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding: 0.75rem;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
  }

  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
  }

  .list {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }

  .dim {
    color: var(--text-dim);
    font-size: 0.85rem;
    margin: 0;
  }
</style>
