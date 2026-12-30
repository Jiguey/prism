<script lang="ts">
  import { decorationIcons } from "$lib/stores/decorationIcons.svelte";
  import AppIconTile from "$lib/components/AppIconTile.svelte";
</script>

<p class="st-lead">Title-bar button icons of your Aurorae window themes.</p>

{#if decorationIcons.error}
  <p class="error">{decorationIcons.error}</p>
{/if}
{#if decorationIcons.value}
  {#each decorationIcons.value as theme (theme.name)}
    <section class="theme">
      <div class="theme-header">
        <h2>
          {theme.display_name}
          {#if theme.is_active}<span class="badge">Active</span>{/if}
        </h2>
        {#if !theme.is_active}
          <button
            class="activate"
            disabled={decorationIcons.busyId === theme.name}
            onclick={() => decorationIcons.activate(theme)}
          >
            {decorationIcons.busyId === theme.name ? "Activating…" : "Activate"}
          </button>
        {/if}
      </div>
      <div class="grid">
        {#each theme.buttons as button (button.id)}
          <AppIconTile
            name={button.name}
            path={button.resolved_path}
            overridden={button.overridden}
            onReplace={() => decorationIcons.replace(theme, button)}
            onReset={() => decorationIcons.reset(theme, button)}
          />
        {/each}
      </div>
    </section>
  {/each}
{/if}

<style>
  .error {
    color: var(--danger);
    margin: 0;
  }
  .theme {
    padding-top: 0.5rem;
  }
  .theme-header {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin-bottom: 0.75rem;
  }
  .theme-header h2 {
    font-size: 1rem;
    margin: 0;
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }
  .badge {
    font-size: 0.7rem;
    font-weight: 500;
    color: var(--accent);
    border: 1px solid var(--accent);
    border-radius: 999px;
    padding: 0.1rem 0.5rem;
  }
  .activate {
    margin-left: auto;
    font-size: 0.8rem;
    padding: 0.3rem 0.75rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    cursor: pointer;
  }
  .activate:hover:not(:disabled) {
    background: var(--accent);
    color: white;
    border-color: var(--accent);
  }
  .activate:disabled {
    opacity: 0.6;
    cursor: default;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(80px, 1fr));
    gap: 0.25rem;
  }
</style>
