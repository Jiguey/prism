<script lang="ts">
  import { onMount } from "svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import Audio from "$lib/components/popover/Audio.svelte";
  import { AUDIO_ID, getAudioState, type AudioState } from "$lib/stores/mod_audio.svelte";
  import "$lib/components/settings/settings.css";
  import "$lib/components/popover/popover.css";

  let snap = $state<AudioState | null>(null);
  const status = $derived(modules.byId(AUDIO_ID));

  async function refresh() {
    try {
      snap = await getAudioState();
    } catch {
      snap = null;
    }
  }

  onMount(() => {
    if (!modules.value) modules.load();
    refresh();
    const t = setInterval(refresh, 2000);
    return () => clearInterval(t);
  });
</script>

<div class="st-page">
  <h1 class="st-h1">Volume</h1>
  <p class="st-lead">Per-app volume sliders, output switching and a one-click microphone mute.</p>

  {#if status && !status.installed}
    <div class="st-card">
      <div class="st-row">
        <div class="st-main"><div class="st-title">The Volume feature isn't installed</div><div class="st-sub">It talks to PipeWire through <code>pactl</code> only when you open the panel.</div></div>
        <button class="st-btn primary" onclick={() => modules.install(AUDIO_ID)}>Install</button>
      </div>
    </div>
  {:else if status && !status.enabled}
    <p class="st-note">The module is disabled. Enable it on the Modules page.</p>
  {/if}
  {#if modules.error}<p class="st-danger">{modules.error}</p>{/if}

  <div class="panel">
    <Audio state={snap} onchange={refresh} />
  </div>

  <p class="st-note">
    Sliders go up to 150%; the small mark is 100%. For muting the microphone from the keyboard, KDE already ships the
    <code>XF86AudioMicMute</code> shortcut (System Settings, Shortcuts), so Prism doesn't register its own.
  </p>
</div>

<style>
  .panel {
    --pv-card: var(--surface);
    --pv-border: var(--border);
    --pv-chip: var(--surface-active);
    --pv-chip-hover: var(--surface-hover);
    font-size: 1.05rem;
  }
  code {
    font-size: 0.85em;
  }
</style>
