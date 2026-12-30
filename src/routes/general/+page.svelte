<script lang="ts">
  import { page } from "$app/state";
  import GeneralTab from "$lib/components/general/GeneralTab.svelte";
  import TrayTab from "$lib/components/general/TrayTab.svelte";
  import "$lib/components/settings/settings.css";

  type Tab = "general" | "menubar";
  const TABS: { id: Tab; label: string }[] = [
    { id: "general", label: "General" },
    { id: "menubar", label: "Menu Bar" },
  ];
  const fromUrl = (): Tab => {
    const t = page.url.searchParams.get("tab");
    return TABS.some((x) => x.id === t) ? (t as Tab) : "general";
  };
  let tab = $state<Tab>(fromUrl());
</script>

<div class="st-page">
  <h1 class="st-h1">General</h1>
  <div class="st-tabs">
    {#each TABS as t (t.id)}
      <button class:active={tab === t.id} onclick={() => (tab = t.id)}>{t.label}</button>
    {/each}
  </div>

  {#if tab === "general"}
    <GeneralTab />
  {:else}
    <TrayTab />
  {/if}
</div>
