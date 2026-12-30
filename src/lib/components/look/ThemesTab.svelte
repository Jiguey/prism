<script lang="ts">
  import { onMount } from "svelte";
  import { iconThemes } from "$lib/stores/iconThemes.svelte";
  import "$lib/components/settings/settings.css";

  onMount(() => {
    if (!iconThemes.value) iconThemes.load();
  });

  const hasChanged = $derived((iconThemes.value ?? []).some((t) => t.is_active && !t.is_original));
</script>

<p class="st-lead">Base icon theme for Prism. Running apps may need a shell restart to refresh.</p>

{#if iconThemes.loading}
  <p class="st-note">Loading…</p>
{:else if !iconThemes.value}
  <p class="st-danger">{iconThemes.error}</p>
{:else}
  {#if iconThemes.error}<p class="st-danger">{iconThemes.error}</p>{/if}

  <div class="st-card">
    <div class="group-head">
      <span class="group-name">Icon themes</span>
      <span class="st-dim group-count">{iconThemes.value.length}</span>
      <button class="st-btn quiet" disabled={!hasChanged || iconThemes.busyId !== null} onclick={() => iconThemes.reset()}>
        {iconThemes.busyId ? "Working…" : "Reset to original"}
      </button>
    </div>
    {#each iconThemes.value as theme (theme.name)}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">
            {theme.display_name}
            {#if theme.is_original}<span class="tag">Original</span>{/if}
          </div>
        </div>
        {#if theme.is_active}
          <span class="st-sub active">Active</span>
        {:else}
          <button class="st-btn primary" disabled={iconThemes.busyId !== null} onclick={() => iconThemes.activate(theme)}>
            {iconThemes.busyId === theme.name ? "Working…" : "Activate"}
          </button>
        {/if}
      </div>
    {/each}
  </div>
{/if}

<style>
  .group-head {
    display: flex;
    align-items: center;
    gap: 0.7rem;
    padding: 0.8rem 0 0.3rem;
  }
  .group-name {
    font-weight: 700;
    flex: 1;
  }
  .group-count {
    font-size: 0.85rem;
  }
  .tag {
    margin-left: 0.4rem;
    font-size: 0.68rem;
    color: var(--warn);
  }
  .active {
    margin: 0;
    color: var(--ok);
    font-weight: 600;
  }
</style>
