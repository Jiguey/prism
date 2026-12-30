<script lang="ts">
  import { onMount } from "svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import Desktops from "$lib/components/popover/Desktops.svelte";
  import Icon from "$lib/components/popover/Icon.svelte";
  import { DESKTOPS_ID, api, type DesktopsSnapshot } from "$lib/stores/mod_desktops.svelte";
  import "$lib/components/settings/settings.css";
  import "$lib/components/popover/popover.css";

  let snap = $state<DesktopsSnapshot | null>(null);
  let timer: ReturnType<typeof setInterval> | null = null;

  const status = $derived(modules.byId(DESKTOPS_ID));

  async function refresh() {
    try {
      snap = await api.snapshot();
    } catch (err) {
      snap = { desktops: [], max: 20, error: err instanceof Error ? err.message : String(err) };
    }
  }

  onMount(() => {
    if (!modules.value) modules.load();
    refresh();
    timer = setInterval(refresh, 2000);
    return () => {
      if (timer) clearInterval(timer);
    };
  });
</script>

<div class="st-page">
  <h1 class="st-h1">Desktops</h1>
  <p class="st-lead">Switch between, add, rename and remove virtual desktops from one button in the tray popover, so the panel never grows as you add more. It only talks to KWin; nothing is written to disk.</p>

  {#if status && !status.installed}
    <div class="st-card">
      <div class="st-row">
        <div class="st-main"><div class="st-title">The Desktops feature isn't installed</div><div class="st-sub">It asks KWin for the desktop list while the popover is open.</div></div>
        <button class="st-btn primary" onclick={() => modules.install(DESKTOPS_ID)}>Install</button>
      </div>
    </div>
  {:else if status && !status.enabled}
    <p class="st-note">The module is disabled. Enable it on the Modules page.</p>
  {/if}
  {#if modules.error}
    <p class="st-danger">{modules.error}</p>
  {/if}

  <div class="st-section"><Icon name="desktops" size={18} /> Your desktops</div>
  <Desktops state={snap} onchange={refresh} />
</div>
