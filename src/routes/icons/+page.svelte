<script lang="ts">
  import "$lib/components/settings/settings.css";
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { decorationIcons } from "$lib/stores/decorationIcons.svelte";
  import ButtonsTab from "$lib/components/icons/ButtonsTab.svelte";
  import IconBoard from "$lib/components/icons/IconBoard.svelte";

  type Tab = "tray" | "files" | "settings" | "apps" | "other" | "buttons";
  const ALIAS: Record<string, Tab> = { folders: "files", applications: "apps" };
  const TABS: Tab[] = ["tray", "files", "settings", "apps", "other", "buttons"];

  // Deep links: /icons?tab=folders
  const initial = page.url.searchParams.get("tab") ?? "";
  const first = ALIAS[initial] ?? (TABS.includes(initial as Tab) ? (initial as Tab) : "apps");
  let requested = $state<Tab>(first);

  onMount(() => {
    if (!decorationIcons.value) decorationIcons.load();
  });

  // Window buttons only exist for installed Aurorae SVG themes; hide the tab
  // when there are none (or the scan failed).
  const hasButtons = $derived((decorationIcons.value?.length ?? 0) > 0);
  const tab = $derived<Tab>(requested === "buttons" && !hasButtons && !decorationIcons.loading ? "apps" : requested);
</script>

<div class="st-page">
  <h1 class="st-h1">Icons</h1>

  <div class="st-tabs">
    <button class:active={tab === "apps"} onclick={() => (requested = "apps")}>Apps</button>
    <button class:active={tab === "files"} onclick={() => (requested = "files")}>Folders &amp; files</button>
    <button class:active={tab === "settings"} onclick={() => (requested = "settings")}>Settings</button>
    <button class:active={tab === "tray"} onclick={() => (requested = "tray")}>Tray</button>
    <button class:active={tab === "other"} onclick={() => (requested = "other")}>Other</button>
    {#if hasButtons}
      <button class:active={tab === "buttons"} onclick={() => (requested = "buttons")}>Window buttons</button>
    {/if}
  </div>

  {#if tab === "buttons"}
    <ButtonsTab />
  {:else}
    <IconBoard kind={tab} />
  {/if}
</div>
