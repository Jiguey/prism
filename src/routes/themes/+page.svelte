<script lang="ts">
  import { page } from "$app/state";
  import ThemesTab from "$lib/components/look/ThemesTab.svelte";
  import SoundsTab from "$lib/components/look/SoundsTab.svelte";
  import "$lib/components/settings/settings.css";

  type Tab = "themes" | "sounds";
  const TABS: { id: Tab; label: string }[] = [
    { id: "themes", label: "Themes" },
    { id: "sounds", label: "Sounds" },
  ];
  let tab = $state<Tab>(page.url.searchParams.get("tab") === "sounds" ? "sounds" : "themes");
</script>

<div class="st-page">
  <h1 class="st-h1">Themes</h1>
  <div class="st-tabs">
    {#each TABS as t (t.id)}
      <button class:active={tab === t.id} onclick={() => (tab = t.id)}>{t.label}</button>
    {/each}
  </div>

  {#if tab === "themes"}
    <ThemesTab />
  {:else}
    <SoundsTab />
  {/if}
</div>
