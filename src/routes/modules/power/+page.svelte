<script lang="ts">
  import { onMount } from "svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import Power from "$lib/components/popover/Power.svelte";
  import Icon from "$lib/components/popover/Icon.svelte";
  import { POWER_ID, formatPercent, formatWatts, getSnapshot, profileLabel, type PowerSnapshot } from "$lib/stores/mod_power.svelte";
  import "$lib/components/settings/settings.css";
  import "$lib/components/popover/popover.css";

  let snap = $state<PowerSnapshot | null>(null);
  let timer: ReturnType<typeof setInterval> | null = null;

  const status = $derived(modules.byId(POWER_ID));

  async function refresh() {
    try {
      snap = await getSnapshot();
    } catch {
      snap = null;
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
  <h1 class="st-h1">Power</h1>
  <p class="st-lead">Battery and charging state, power profile, peripheral batteries and an estimate of power use. Everything is read from UPower; nothing is changed except the profile you pick.</p>

  {#if status && !status.installed}
    <div class="st-card">
      <div class="st-row">
        <div class="st-main"><div class="st-title">The Power feature isn't installed</div><div class="st-sub">It asks UPower for device state every five seconds.</div></div>
        <button class="st-btn primary" onclick={() => modules.install(POWER_ID)}>Install</button>
      </div>
    </div>
  {:else if status && !status.enabled}
    <p class="st-note">The module is disabled, so nothing is being sampled. Enable it on the Modules page.</p>
  {:else if status && status.enabled && !status.running}
    <p class="st-note">The module is enabled but not running{status.error ? `: ${status.error}` : "."}</p>
  {/if}
  {#if modules.error}
    <p class="st-danger">{modules.error}</p>
  {/if}

  <div class="st-section"><Icon name="power" size={18} /> This computer</div>
  <div class="st-card">
    <div class="st-row">
      <span class="st-icon"><Icon name="power" /></span>
      <div class="st-main">
        <div class="st-title">Battery</div>
        <div class="st-sub">
          {#if !snap}Waiting for the first sample…
          {:else if snap.batteries.length === 0}No battery: this looks like a desktop.
          {:else}{snap.batteries.map((b) => `${b.name}: ${formatPercent(b.percent)}, ${b.status_text}${b.health_percent != null ? `, health ${formatPercent(b.health_percent)}` : ""}`).join("; ")}{/if}
        </div>
      </div>
    </div>
    <div class="st-row">
      <span class="st-icon"><Icon name="bolt" /></span>
      <div class="st-main">
        <div class="st-title">Mains power</div>
        <div class="st-sub">
          {#if !snap}—
          {:else if snap.line_power === null}UPower lists no adapter{snap.on_battery ? "; running on battery." : "."}
          {:else}{snap.line_power ? "Plugged in" : "Unplugged"}{snap.lid_closed != null ? ` · lid ${snap.lid_closed ? "closed" : "open"}` : ""}{/if}
        </div>
      </div>
    </div>
    <div class="st-row">
      <span class="st-icon"><Icon name="cpu" /></span>
      <div class="st-main">
        <div class="st-title">CPU power</div>
        <div class="st-sub">
          {#if snap?.cpu_power_w != null}≈ {formatWatts(snap.cpu_power_w)} from RAPL, an estimate of the processor package only.
          {:else}Not available: RAPL counters under <code>/sys/class/powercap</code> are usually readable by root only.{/if}
        </div>
      </div>
    </div>
    <div class="st-row">
      <span class="st-icon"><Icon name="sliders" /></span>
      <div class="st-main">
        <div class="st-title">Power profile</div>
        <div class="st-sub">
          {#if snap?.profiles}{profileLabel(snap.profiles.active)} (of {snap.profiles.available.map(profileLabel).join(", ")})
          {:else}No power-profiles service running (power-profiles-daemon).{/if}
        </div>
      </div>
    </div>
    <div class="st-row">
      <span class="st-icon"><Icon name="power" /></span>
      <div class="st-main">
        <div class="st-title">Other devices</div>
        <div class="st-sub">
          {#if !snap || snap.peripherals.length + snap.ups.length === 0}No wireless peripherals or UPS reported by UPower.
          {:else}{[...snap.peripherals, ...snap.ups.map((u) => ({ kind: "UPS", name: u.name, percent: u.percent }))].map((d) => `${d.name} (${d.kind}) ${formatPercent(d.percent)}`).join(", ")}{/if}
        </div>
      </div>
    </div>
  </div>

  <div class="st-section"><Icon name="sysinfo" size={18} /> Live</div>
  <div class="panel">
    <Power state={snap} onchange={refresh} />
  </div>
  <p class="st-note">Low-battery notifications live in the Alerts feature; this module only displays state. Devices under 20% are highlighted.</p>
</div>

<style>
  .panel {
    --pv-card: var(--surface);
    --pv-border: var(--border);
    --pv-chip: var(--surface-active);
    --pv-chip-hover: var(--surface-hover);
  }
  code {
    font-size: 0.85em;
  }
</style>
