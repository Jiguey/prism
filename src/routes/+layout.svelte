<script lang="ts">
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { goto } from "$app/navigation";
  import { listen } from "@tauri-apps/api/event";
  import { invoke } from "@tauri-apps/api/core";
  import Sidebar from "$lib/components/Sidebar.svelte";
  import TopBar from "$lib/components/TopBar.svelte";
  import SetupGuide from "$lib/components/setup/SetupGuide.svelte";
  import "../app.css";

  let { children } = $props();

  // The tray popover is its own window and renders without the app chrome.
  const bare = $derived(
    page.url.pathname.startsWith("/popover") ||
      page.url.pathname.startsWith("/island") ||
      page.url.pathname.startsWith("/shelf") ||
      page.url.pathname.startsWith("/icon-studio"),
  );

  let version = $state("");

  // The page's own heading moves into the top bar: read it from the page, hide it in place.
  let content = $state<HTMLElement>();
  let title = $state("");
  $effect(() => {
    if (!content) return;
    const el = content;
    const read = () => {
      const h = el.querySelector("h1");
      const t = h?.textContent?.trim() ?? "";
      if (t) title = t;
    };
    read();
    const obs = new MutationObserver(read);
    obs.observe(el, { childList: true, subtree: true, characterData: true });
    return () => obs.disconnect();
  });

  onMount(() => {
    invoke<string>("app_version")
      .then((v) => (version = v))
      .catch(() => {});
    // The Rust side sends this after showing/focusing the main window
    // (tray ⚙ button, launcher results, module deep links).
    const un = listen<{ route: string }>("prism:navigate", (e) => {
      if (e.payload?.route) goto(e.payload.route);
    });
    return () => {
      un.then((f) => f());
    };
  });
</script>

{#if bare}
  {@render children()}
{:else}
  <div class="shell">
    <div class="body">
      <Sidebar />
      <div class="column">
        <TopBar {title} />
        <main class="content" bind:this={content}>
          <SetupGuide />
          {@render children()}
        </main>
      </div>
    </div>
    <footer class="statusbar">
      <span class="grow"></span>
      <span class="version" title="Prism version">{version ? `v${version}` : ""}</span>
    </footer>
  </div>
{/if}

<style>
  .shell {
    display: flex;
    flex-direction: column;
    height: 100vh;
    width: 100vw;
    overflow: hidden;
  }

  .body {
    display: flex;
    flex: 1;
    min-height: 0; /* lets .content scroll instead of growing past the bar */
  }

  .column {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  /* Headings live in the top bar; the page keeps them for the bar to read. */
  .content :global(h1) {
    display: none;
  }

  .content {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 1.1rem 1.8rem 1.6rem;
    background: var(--bg);
  }

  .statusbar {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    height: 30px;
    padding: 0 28px 0 18px;
    border-top: 1px solid var(--sidebar-edge);
    background: var(--sidebar-bg);
    font-size: 0.85rem;
    color: var(--text-dim);
    user-select: none;
  }
  .grow {
    flex: 1;
  }
  .version {
    font-variant-numeric: tabular-nums;
  }
</style>
