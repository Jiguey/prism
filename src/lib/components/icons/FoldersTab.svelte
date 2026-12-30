<script lang="ts">
  import { onMount } from "svelte";
  import { folderIcons } from "$lib/stores/folderIcons.svelte";
  import { mimeIcons } from "$lib/stores/mimeIcons.svelte";
  import AppIconTile from "$lib/components/AppIconTile.svelte";

  onMount(() => {
    if (!folderIcons.value) folderIcons.load();
    if (!mimeIcons.value) mimeIcons.load();
  });

  let query = $state("");
  const filtered = $derived(
    (mimeIcons.value ?? []).filter((m) => {
      const q = query.toLowerCase();
      if (!q) return true;
      return (
        m.label.toLowerCase().includes(q) || m.extensions.some((ext) => ext.includes(q))
      );
    }),
  );

  function tileLabel(icon: { label: string; extensions: string[] }) {
    return icon.extensions.length > 0 ? `${icon.label} (.${icon.extensions[0]})` : icon.label;
  }
</script>

<p class="st-lead">Theme-wide icons for each kind of folder and file type.</p>

<h2 class="st-section">Folders</h2>
{#if folderIcons.loading}
  <p class="dim">Resolving…</p>
{:else if !folderIcons.value}
  {#if folderIcons.error}<p class="error">{folderIcons.error}</p>{/if}
{:else}
  {#if folderIcons.error}
    <p class="error">{folderIcons.error}</p>
  {/if}
  <div class="grid">
    {#each folderIcons.value as icon (icon.name)}
      <AppIconTile
        name={icon.label}
        path={icon.resolved_path}
        overridden={icon.overridden}
        onReplace={() => folderIcons.replace(icon)}
        onReset={() => folderIcons.reset(icon)}
      />
    {/each}
  </div>
{/if}

<h2 class="st-section">File types</h2>
{#if mimeIcons.loading}
  <p class="dim">Resolving…</p>
{:else if !mimeIcons.value}
  {#if mimeIcons.error}<p class="error">{mimeIcons.error}</p>{/if}
{:else}
  <div class="toolbar">
    <input type="text" placeholder="Search by name or extension" bind:value={query} />
    <span class="count">{filtered.length} of {mimeIcons.value.length}</span>
  </div>

  {#if mimeIcons.error}
    <p class="error">{mimeIcons.error}</p>
  {/if}

  <div class="grid">
    {#each filtered as icon (icon.name)}
      <AppIconTile
        name={tileLabel(icon)}
        path={icon.resolved_path}
        overridden={icon.overridden}
        onReplace={() => mimeIcons.replace(icon)}
        onReset={() => mimeIcons.reset(icon)}
      />
    {/each}
  </div>
{/if}

<style>
  .dim {
    color: var(--text-dim);
    font-size: 0.9rem;
    margin: 0;
  }
  .error {
    color: var(--danger);
    margin: 0;
  }
  .toolbar {
    display: flex;
    align-items: center;
    gap: 1rem;
  }
  .toolbar input {
    flex: 1;
    max-width: 320px;
    padding: 0.45rem 0.7rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    font-size: 0.9rem;
  }
  .count {
    font-size: 0.8rem;
    color: var(--text-dim);
    white-space: nowrap;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(80px, 1fr));
    gap: 0.25rem;
  }
</style>
