<script lang="ts">
  import { onMount } from "svelte";
  import SetupChecks from "$lib/components/setup/SetupChecks.svelte";
  import { setup } from "$lib/stores/setup.svelte";
  import "$lib/components/settings/settings.css";

  onMount(() => {
    setup.load();
  });
</script>

<div class="st-page">
  <div class="top">
    <h1 class="st-h1">Setup</h1>
    <span class="grow"></span>
    {#if setup.report?.guide_dismissed && setup.attention > 0}
      <button class="st-btn quiet" onclick={() => setup.dismissGuide(false)}>Show the reminder again</button>
    {/if}
    <button class="st-btn" disabled={setup.loading} onclick={() => setup.load()}>{setup.loading ? "Checking…" : "Check again"}</button>
  </div>
  <p class="st-lead">What each feature needs from your system. Checking only reads; nothing changes until you press a fix, and a missing item only limits the feature that needs it.</p>

  {#each setup.report?.features ?? [] as f (f.id)}
    <SetupChecks feature={f.id} title={f.name} ready={f.ready} />
  {/each}

  {#if !setup.report}
    <p class="st-note">{setup.error ?? "Checking…"}</p>
  {/if}
</div>

<style>
  .top {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }
  .top .grow {
    flex: 1;
  }
</style>
