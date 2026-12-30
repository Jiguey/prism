<script lang="ts">
  import { onMount } from "svelte";
  import { systemSettingsIcons } from "$lib/stores/systemSettingsIcons.svelte";
  import AppIconTile from "$lib/components/AppIconTile.svelte";

  onMount(() => {
    if (!systemSettingsIcons.value) systemSettingsIcons.load();
  });

  let query = $state("");
  const filtered = $derived(
    (systemSettingsIcons.value ?? []).filter((a) =>
      a.name.toLowerCase().includes(query.toLowerCase()),
    ),
  );
  const unresolvedCount = $derived(
    (systemSettingsIcons.value ?? []).filter((a) => !a.resolved_path).length,
  );
</script>

<p class="st-lead">Icons for System Settings' own pages.</p>

{#if systemSettingsIcons.loading}
  <p class="dim">Scanning…</p>
{:else if !systemSettingsIcons.value}
  {#if systemSettingsIcons.error}<p class="error">{systemSettingsIcons.error}</p>{/if}
{:else}
  <div class="toolbar">
    <input type="text" placeholder="Search settings…" bind:value={query} />
    <span class="count">
      {filtered.length} of {systemSettingsIcons.value.length}
      {#if unresolvedCount > 0}· {unresolvedCount} unresolved{/if}
    </span>
  </div>

  {#if systemSettingsIcons.error}
    <p class="error">{systemSettingsIcons.error}</p>
  {/if}

  <div class="grid">
    {#each filtered as icon (icon.id)}
      <AppIconTile
        name={icon.name}
        path={icon.resolved_path}
        overridden={icon.overridden}
        onReplace={() => systemSettingsIcons.replace(icon)}
        onReset={() => systemSettingsIcons.reset(icon)}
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
