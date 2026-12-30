<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import SliderInput from "./SliderInput.svelte";

  type Info = { installed: boolean; enabled: boolean; radius: number; max: number };
  const INSTALL = "yay -S kwin-effect-rounded-corners-git";

  let info = $state<Info | null>(null);
  let radius = $state(20);
  let error = $state<string | null>(null);
  let copied = $state(false);

  async function load() {
    try {
      info = await invoke<Info>("get_window_radius");
      radius = info.radius;
    } catch (e) {
      error = String(e);
    }
  }
  onMount(load);

  async function flush() {
    try {
      await invoke("set_window_radius", { radius });
    } catch (e) {
      error = String(e);
    }
  }
  /** Applies shortly after the slider stops. */
  let timer: ReturnType<typeof setTimeout> | undefined;
  function change(v: number) {
    radius = v;
    error = null;
    clearTimeout(timer);
    timer = setTimeout(flush, 250);
  }

  async function enable() {
    error = null;
    try {
      await invoke("set_window_radius_effect", { enabled: true });
      await load();
    } catch (e) {
      error = String(e);
    }
  }

  async function copy() {
    await navigator.clipboard.writeText(INSTALL);
    copied = true;
    setTimeout(() => (copied = false), 1500);
  }
</script>

<div class="st-card">
  <div class="st-card-title">Window corners</div>
  {#if !info}
    <div class="st-row"><div class="st-main"><div class="st-sub">Checking…</div></div></div>
  {:else if !info.installed}
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Needs the Rounded Corners effect</div>
        <div class="st-sub">
          Breeze can't set a corner radius itself. Install the free Rounded Corners KWin effect, then come back here:
          <code class="st-mono">{INSTALL}</code>
        </div>
      </div>
      <button class="st-btn" onclick={copy}>{copied ? "Copied" : "Copy command"}</button>
      <button class="st-btn quiet" onclick={load}>Check again</button>
    </div>
  {:else}
    {#if !info.enabled}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">Effect is installed but off</div>
          <div class="st-sub">Turn it on so the radius below has an effect.</div>
        </div>
        <button class="st-btn primary" onclick={enable}>Turn on</button>
      </div>
    {/if}
    <div class="st-row" class:dim={!info.enabled}>
      <div class="st-main">
        <label class="st-title" for="window-radius">Corner radius</label>
        <div class="st-sub">Rounds every window. Applies as you drag. 0 gives square corners.</div>
      </div>
      <SliderInput id="window-radius" min={0} max={info.max} value={radius} unit="px" disabled={!info.enabled} onchange={change} />
    </div>
  {/if}
  {#if error}<p class="st-danger">{error}</p>{/if}
</div>

<style>
  .dim {
    opacity: 0.5;
  }
</style>
