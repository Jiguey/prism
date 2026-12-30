<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import CommandsView from "$lib/components/notes/CommandsView.svelte";
  import { notes } from "$lib/stores/mod_notes.svelte";

  let raw = $state(false);

  onMount(() => {
    notes.load();
  });

  onDestroy(() => {
    void notes.flush();
  });

  const meta = $derived(notes.selectedMeta);
  const showCommands = $derived(!!meta?.protected && !raw);

  async function newNote() {
    const title = prompt("Note title");
    if (!title?.trim()) return;
    await notes.create(title);
  }

  async function rename() {
    if (!meta) return;
    const title = prompt("New title", meta.title);
    if (!title?.trim() || title.trim() === meta.title) return;
    await notes.rename(meta.slug, title);
  }

  async function del() {
    if (!meta) return;
    if (!confirm(`Delete "${meta.title}"? This removes ${meta.slug}.md.`)) return;
    await notes.remove(meta.slug);
  }

  function when(secs: number) {
    const d = new Date(secs * 1000);
    const today = new Date();
    return d.toDateString() === today.toDateString()
      ? d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
      : d.toLocaleDateString();
  }

  const saveLabel = $derived(
    {
      saved: "Saved",
      dirty: "Unsaved…",
      saving: "Saving…",
      error: "Save failed",
    }[notes.saveState],
  );
</script>

<div class="page">
  <h1>Notes</h1>
  <p class="dim">
    Plain Markdown files in <code>~/.local/share/prism/modules/notes</code>. Edits save
    automatically. The <strong>Commands</strong> notebook keeps CLI snippets you copy often; Prism
    only ever copies them to the clipboard and never runs them.
  </p>

  {#if notes.error}
    <p class="error">{notes.error}</p>
  {/if}

  <div class="layout">
    <aside>
      <button class="new" onclick={newNote}>+ New note</button>
      {#if notes.loading && !notes.notes.length}
        <p class="dim">Loading…</p>
      {/if}
      <ul>
        {#each notes.notes as n (n.slug)}
          <li>
            <button class="note" class:active={n.slug === notes.selected} onclick={() => notes.select(n.slug)}>
              <span class="ntitle">{n.title}</span>
              <span class="nmeta">
                {#if n.protected}protected · {/if}{when(n.modified)}
              </span>
            </button>
          </li>
        {/each}
      </ul>
    </aside>

    <section>
      {#if !meta}
        <p class="dim">Select a note or create one.</p>
      {:else}
        <div class="toolbar">
          <h2>{meta.title}</h2>
          <span class="save" class:err={notes.saveState === "error"} class:ok={notes.saveState === "saved"}>
            {saveLabel}
          </span>
          <span class="spacer"></span>
          {#if meta.protected}
            <label class="check">
              <input type="checkbox" bind:checked={raw} />
              Raw
            </label>
          {:else}
            <button onclick={rename}>Rename</button>
            <button class="danger" onclick={del}>Delete</button>
          {/if}
        </div>

        {#if showCommands}
          <CommandsView />
        {:else}
          <textarea
            class="editor"
            spellcheck="false"
            value={notes.content}
            oninput={(e) => notes.edit(e.currentTarget.value)}
          ></textarea>
        {/if}
      {/if}
    </section>
  </div>
</div>

<style>
  .page {
    max-width: 1100px;
    display: flex;
    flex-direction: column;
    height: 100%;
  }

  .dim {
    color: var(--text-dim);
    font-size: 0.9rem;
  }

  .dim code {
    font-family: monospace;
    font-size: 0.85em;
  }

  .error {
    color: var(--danger);
  }

  .layout {
    display: grid;
    grid-template-columns: 220px 1fr;
    gap: 1.25rem;
    margin-top: 1rem;
    flex: 1;
    min-height: 0;
  }

  aside {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    min-width: 0;
  }

  aside ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    overflow-y: auto;
  }

  .new {
    width: 100%;
    padding: 0.45rem 0.7rem;
    border-radius: 8px;
    border: 1px solid var(--accent);
    background: var(--accent);
    color: #fff;
    font-size: 0.85rem;
    cursor: pointer;
  }

  .note {
    width: 100%;
    text-align: left;
    padding: 0.45rem 0.6rem;
    border-radius: 8px;
    border: 1px solid transparent;
    background: transparent;
    color: inherit;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
    min-width: 0;
  }

  .note:hover {
    background: var(--surface-hover);
  }

  .note.active {
    background: var(--surface-active);
    border-color: var(--border);
  }

  .ntitle {
    font-weight: 500;
    font-size: 0.9rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .nmeta {
    font-size: 0.72rem;
    color: var(--text-dim);
  }

  section {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    min-width: 0;
    min-height: 0;
  }

  .toolbar {
    display: flex;
    align-items: center;
    gap: 0.6rem;
  }

  .toolbar h2 {
    margin: 0;
    font-size: 1.1rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .save {
    font-size: 0.75rem;
    color: var(--text-dim);
    white-space: nowrap;
  }

  .save.ok {
    color: var(--ok);
  }

  .save.err {
    color: var(--danger);
  }

  .spacer {
    flex: 1;
  }

  .toolbar button {
    font-size: 0.8rem;
    padding: 0.3rem 0.7rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    cursor: pointer;
  }

  .toolbar button:hover {
    background: var(--surface-hover);
  }

  .toolbar button.danger:hover {
    color: var(--danger);
    border-color: var(--danger);
  }

  .check {
    display: flex;
    align-items: center;
    gap: 0.35rem;
    font-size: 0.8rem;
  }

  .editor {
    flex: 1;
    min-height: 420px;
    width: 100%;
    resize: vertical;
    padding: 0.75rem;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    font-family: monospace;
    font-size: 0.88rem;
    line-height: 1.5;
    tab-size: 4;
  }

  .editor:focus {
    outline: 2px solid var(--accent);
    outline-offset: -1px;
  }
</style>
