<script lang="ts">
  import { onMount } from "svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import Network from "$lib/components/popover/Network.svelte";
  import Icon from "$lib/components/popover/Icon.svelte";
  import {
    NETWORK_ID,
    getSnapshot,
    listInterfaces,
    runSpeedTest,
    withDefaults,
    type NetworkSettings,
    type NetworkSnapshot,
  } from "$lib/stores/mod_network.svelte";
  import "$lib/components/settings/settings.css";
  import "$lib/components/popover/popover.css";

  let settings = $state<NetworkSettings>(withDefaults(null));
  let interfaces = $state<string[]>([]);
  let snap = $state<NetworkSnapshot | null>(null);
  let loaded = $state(false);
  let dirty = $state(false);
  let saved = $state(false);
  let error = $state<string | null>(null);
  let timer: ReturnType<typeof setInterval> | null = null;

  const status = $derived(modules.byId(NETWORK_ID));
  const saving = $derived(modules.busyId === NETWORK_ID);
  /** Interfaces to offer: what the kernel lists plus the configured one if it is currently absent. */
  const choices = $derived(
    settings.interface && !interfaces.includes(settings.interface) ? [settings.interface, ...interfaces] : interfaces,
  );

  async function refresh() {
    try {
      snap = await getSnapshot();
    } catch {
      snap = null;
    }
  }

  async function loadSettings() {
    if (!modules.value) await modules.load();
    try {
      settings = withDefaults(await modules.getSettings<Partial<NetworkSettings>>(NETWORK_ID));
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      loaded = true;
    }
  }

  async function loadInterfaces() {
    try {
      interfaces = await listInterfaces();
    } catch {
      interfaces = [];
    }
  }

  function touch() {
    dirty = true;
    saved = false;
  }

  async function save() {
    saved = false;
    await modules.setSettings(NETWORK_ID, $state.snapshot(settings));
    if (!modules.error) {
      dirty = false;
      saved = true;
      setTimeout(() => (saved = false), 2000);
    }
  }

  async function speedTest() {
    error = null;
    try {
      await runSpeedTest();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  onMount(() => {
    loadSettings();
    loadInterfaces();
    refresh();
    timer = setInterval(refresh, 1000);
    return () => {
      if (timer) clearInterval(timer);
    };
  });
</script>

<div class="st-page">
  <h1 class="st-h1">Network</h1>
  <p class="st-lead">Download and upload speed of your active connection, which apps hold connections, your local address and what this session has moved.</p>

  {#if status && !status.installed}
    <div class="st-card">
      <div class="st-row">
        <div class="st-main"><div class="st-title">The Network feature isn't installed</div><div class="st-sub">It reads interface counters once a second and lists connections every five.</div></div>
        <button class="st-btn primary" onclick={() => modules.install(NETWORK_ID)}>Install</button>
      </div>
    </div>
  {:else if status && !status.enabled}
    <p class="st-note">The module is disabled, so nothing is being sampled. Enable it on the Modules page.</p>
  {:else if status && status.enabled && !status.running}
    <p class="st-note">The module is enabled but not running{status.error ? `: ${status.error}` : "."}</p>
  {/if}

  {#if error}
    <p class="st-danger">{error}</p>
  {/if}
  {#if modules.error}
    <p class="st-danger">{modules.error}</p>
  {/if}

  <div class="st-section"><Icon name="network" size={18} /> Connection</div>
  <div class="st-card">
    <div class="st-row">
      <span class="st-icon"><Icon name="network" /></span>
      <div class="st-main">
        <div class="st-title">Interface</div>
        <div class="st-sub">Automatic follows the default route{snap ? ` (currently ${snap.iface})` : ""}.</div>
      </div>
      <select class="st-select" bind:value={settings.interface} onchange={touch} disabled={!loaded}>
        <option value="">Automatic</option>
        {#each choices as i (i)}
          <option value={i}>{i}</option>
        {/each}
      </select>
    </div>
    <div class="st-row">
      <span class="st-icon"><Icon name="sliders" /></span>
      <div class="st-main"><div class="st-title">Units</div><div class="st-sub">Bytes per second, or bits per second as ISPs quote it.</div></div>
      <div class="st-seg">
        <button class:active={!settings.bits} onclick={() => { settings.bits = false; touch(); }}>B/s</button>
        <button class:active={settings.bits} onclick={() => { settings.bits = true; touch(); }}>bit/s</button>
      </div>
    </div>
    <div class="st-row">
      <span class="st-icon"><Icon name="external" /></span>
      <div class="st-main"><div class="st-title">Speed test page</div><div class="st-sub">Opened in your browser by the Speed test button. Prism makes no network requests of its own.</div></div>
      <div class="st-controls">
        <input class="st-input url" type="url" bind:value={settings.speed_test_url} oninput={touch} disabled={!loaded} placeholder="https://fast.com" />
        <button class="st-btn" onclick={speedTest} disabled={dirty} title={dirty ? "Save first" : "Open the speed test page"}>Open</button>
      </div>
    </div>
  </div>

  <div class="save-row">
    {#if saved}<span class="st-ok">Saved</span>{/if}
    <button class="st-btn primary" disabled={!loaded || !dirty || saving} onclick={save}>{saving ? "Saving…" : "Save"}</button>
  </div>

  <div class="st-section"><Icon name="sysinfo" size={18} /> Live</div>
  <div class="panel">
    <Network state={snap} onchange={() => { refresh(); loadSettings(); }} />
  </div>
  <p class="st-note">Apps are matched through <code>ss -tunp</code>; only processes you own are attributed. Session totals count from when the module was first started in this Prism session.</p>
</div>

<style>
  .panel {
    --pv-card: var(--surface);
    --pv-border: var(--border);
    --pv-chip: var(--surface-active);
    --pv-chip-hover: var(--surface-hover);
  }
  .save-row {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: 0.8rem;
  }
  .url {
    width: 16rem;
  }
  code {
    font-size: 0.85em;
  }
</style>
