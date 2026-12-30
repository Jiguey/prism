<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { modules } from "$lib/stores/modules.svelte";
  import SysInfo from "$lib/components/popover/SysInfo.svelte";
  import Icon from "$lib/components/popover/Icon.svelte";
  import "$lib/components/settings/settings.css";
  import "$lib/components/popover/popover.css";

  interface Blocks {
    temperatures: boolean;
    cpu: boolean;
    gpu: boolean;
    memory: boolean;
    storage: boolean;
    uptime: boolean;
    graphs: boolean;
  }
  interface Settings {
    interval_secs: number;
    fahrenheit: boolean;
    tray_metrics: string[];
    blocks: Blocks;
  }
  const DEFAULTS: Settings = {
    interval_secs: 2,
    fahrenheit: false,
    tray_metrics: [],
    blocks: { temperatures: true, cpu: true, gpu: true, memory: true, storage: true, uptime: true, graphs: true },
  };

  let settings = $state<Settings>(structuredClone(DEFAULTS));
  let snap = $state<unknown>(null);
  let timer: ReturnType<typeof setInterval> | null = null;
  let dirty = $state(false);
  let saved = $state(false);

  const status = $derived(modules.byId("sysinfo"));

  async function refresh() {
    try {
      snap = await invoke("sysinfo_snapshot");
    } catch {
      snap = null;
    }
  }

  async function loadSettings() {
    if (!modules.value) await modules.load();
    try {
      const s = await modules.getSettings<Partial<Settings>>("sysinfo");
      settings = { ...DEFAULTS, ...s, blocks: { ...DEFAULTS.blocks, ...(s.blocks ?? {}) } };
    } catch {
      /* defaults */
    }
  }

  onMount(() => {
    loadSettings();
    refresh();
    timer = setInterval(refresh, 2000);
    return () => {
      if (timer) clearInterval(timer);
    };
  });

  function touch() {
    dirty = true;
    saved = false;
  }
  function toggleTray(m: string) {
    const has = settings.tray_metrics.includes(m);
    if (has) settings.tray_metrics = settings.tray_metrics.filter((x) => x !== m);
    else if (settings.tray_metrics.length < 3) settings.tray_metrics = [...settings.tray_metrics, m];
    touch();
  }
  async function save() {
    await modules.setSettings("sysinfo", settings);
    dirty = false;
    saved = true;
  }

  const TRAY = [
    { id: "cpu", label: "CPU", icon: "cpu" },
    { id: "gpu", label: "GPU", icon: "gpu" },
    { id: "mem", label: "Memory", icon: "sysinfo" },
    { id: "disk", label: "Disk usage", icon: "folder" },
  ];
  const BLOCKS: { id: keyof Blocks; label: string; icon: string }[] = [
    { id: "temperatures", label: "Temperatures", icon: "alerts" },
    { id: "cpu", label: "CPU", icon: "cpu" },
    { id: "gpu", label: "GPU", icon: "gpu" },
    { id: "memory", label: "Memory", icon: "sysinfo" },
    { id: "storage", label: "Storage", icon: "folder" },
    { id: "uptime", label: "Uptime", icon: "clock" },
  ];
  const live = $derived(snap as { cpu_percent?: number; gpu_percent?: number | null; mem_used?: number; mem_total?: number } | null);
  function pct(id: string) {
    if (!live) return 0;
    if (id === "cpu") return live.cpu_percent ?? 0;
    if (id === "gpu") return live.gpu_percent ?? 0;
    if (id === "mem") return live.mem_total ? ((live.mem_used ?? 0) / live.mem_total) * 100 : 0;
    return 40;
  }
</script>

<div class="st-page">
  <h1 class="st-h1">Monitor</h1>
  <p class="st-lead">What the tray icon and the panel show about your system, and how often it's read.</p>

  {#if status && !status.installed}
    <div class="st-card">
      <div class="st-row">
        <div class="st-main"><div class="st-title">The System feature isn't installed</div><div class="st-sub">It samples CPU, GPU, memory, disks and temperatures in the background.</div></div>
        <button class="st-btn primary" onclick={() => modules.install("sysinfo")}>Install</button>
      </div>
    </div>
  {/if}

  <div class="st-section"><Icon name="window" size={18} /> In the tray icon</div>
  <div class="st-card">
    <p class="st-sub" style="padding-top:0.8rem">Plasma's tray can't show text next to an icon, so Prism draws small usage bars <em>into</em> the icon itself. Pick up to three.</p>
    <div class="st-chip-grid">
      {#each TRAY as t (t.id)}
        {@const on = settings.tray_metrics.includes(t.id)}
        <button class="st-chip" class:checked={on} onclick={() => toggleTray(t.id)}>
          <span class="st-check">{on ? "✓" : ""}</span>
          <Icon name={t.icon} size={16} />
          {t.label}
          {#if on}<span class="st-chip-extra">#{settings.tray_metrics.indexOf(t.id) + 1}</span>{/if}
        </button>
      {/each}
    </div>
    <div class="st-row">
      <div class="st-main"><div class="st-title">Preview</div><div class="st-sub">How the icon looks right now.</div></div>
      <div class="tray-preview">
        {#if settings.tray_metrics.length}
          {#each settings.tray_metrics as m (m)}
            {@const p = Math.round(pct(m))}
            <span class="bar"><i class:warn={p >= 75} class:danger={p >= 90} style:height="{p}%"></i></span>
          {/each}
        {:else}
          <Icon name="settings" size={18} />
        {/if}
      </div>
    </div>
  </div>

  <div class="st-section"><Icon name="grid" size={18} /> In the panel</div>
  <div class="st-card">
    <div class="st-chip-grid">
      {#each BLOCKS as b (b.id)}
        <button class="st-chip" class:checked={settings.blocks[b.id]} onclick={() => { settings.blocks[b.id] = !settings.blocks[b.id]; touch(); }}>
          <span class="st-check">{settings.blocks[b.id] ? "✓" : ""}</span>
          <Icon name={b.icon} size={16} />
          {b.label}
        </button>
      {/each}
    </div>
    <div class="st-row">
      <span class="st-icon"><Icon name="sysinfo" /></span>
      <div class="st-main"><div class="st-title">Show graphs</div><div class="st-sub">Three-minute sparklines under CPU, GPU and memory.</div></div>
      <label class="st-switch"><input type="checkbox" bind:checked={settings.blocks.graphs} onchange={touch} /><span></span></label>
    </div>
  </div>

  <div class="st-section"><Icon name="sliders" size={18} /> Readings</div>
  <div class="st-card">
    <div class="st-row">
      <span class="st-icon"><Icon name="clock" /></span>
      <div class="st-main"><div class="st-title">Update every</div></div>
      <div class="st-seg">
        {#each [1, 2, 5] as s (s)}
          <button class:active={settings.interval_secs === s} onclick={() => { settings.interval_secs = s; touch(); }}>{s} second{s > 1 ? "s" : ""}</button>
        {/each}
      </div>
    </div>
    <div class="st-row">
      <span class="st-icon"><Icon name="alerts" /></span>
      <div class="st-main"><div class="st-title">Temperatures</div></div>
      <div class="st-seg">
        <button class:active={!settings.fahrenheit} onclick={() => { settings.fahrenheit = false; touch(); }}>°C</button>
        <button class:active={settings.fahrenheit} onclick={() => { settings.fahrenheit = true; touch(); }}>°F</button>
      </div>
    </div>
    <div class="st-row">
      <span class="st-icon"><Icon name="alerts" /></span>
      <div class="st-main"><div class="st-title">Alerts</div><div class="st-sub">Thresholds and notifications live in the Alerts feature.</div></div>
      {#if modules.byId("alerts")?.installed}
        <a class="st-btn" href="/modules/alerts">Open Alerts</a>
      {:else}
        <button class="st-btn" onclick={() => modules.install("alerts")}>Install Alerts</button>
      {/if}
    </div>
  </div>

  <div class="save-row">
    {#if saved}<span class="st-ok">Saved</span>{/if}
    <button class="st-btn primary" disabled={!dirty} onclick={save}>Save</button>
  </div>

  <div class="st-section"><Icon name="sysinfo" size={18} /> Live</div>
  <div class="panel">
    <SysInfo state={snap as never} />
  </div>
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
  .tray-preview {
    width: 34px;
    height: 34px;
    border-radius: 8px;
    background: #0e0f12;
    display: inline-flex;
    align-items: flex-end;
    justify-content: center;
    gap: 2px;
    padding: 4px 3px;
    color: #fff;
  }
  .tray-preview .bar {
    width: 6px;
    height: 100%;
    background: rgba(255, 255, 255, 0.25);
    display: flex;
    align-items: flex-end;
  }
  .tray-preview .bar i {
    display: block;
    width: 100%;
    background: #5b8def;
  }
  .tray-preview .bar i.warn {
    background: #d99a1b;
  }
  .tray-preview .bar i.danger {
    background: #d64545;
  }
</style>
