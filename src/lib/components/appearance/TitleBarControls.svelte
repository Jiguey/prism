<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import SliderInput from "./SliderInput.svelte";

  type Info = { breeze: boolean; button_size: number; shadow_size: number; shadow_strength: number; shadow_color: string };
  const SIZES = ["Tiny", "Small", "Medium", "Large", "Very large"];
  const SHADOWS = ["None", "Small", "Medium", "Large", "Very large"];

  let info = $state<Info | null>(null);
  let buttonSize = $state(2);
  let shadowSize = $state(3);
  let strength = $state(100);
  let color = $state("#000000");
  let error = $state<string | null>(null);

  onMount(async () => {
    try {
      info = await invoke<Info>("get_titlebar");
      buttonSize = info.button_size;
      shadowSize = info.shadow_size;
      strength = info.shadow_strength;
      color = info.shadow_color;
    } catch (e) {
      error = String(e);
    }
  });

  /** Applies shortly after the last change. */
  let timer: ReturnType<typeof setTimeout> | undefined;
  async function flush() {
    try {
      await invoke("set_titlebar", { buttonSize, shadowSize, shadowStrength: strength, shadowColor: color });
    } catch (e) {
      error = String(e);
    }
  }
  function apply() {
    error = null;
    clearTimeout(timer);
    timer = setTimeout(flush, 250);
  }
</script>

<div class="st-card">
  <div class="st-card-title">Title bar and shadows</div>
  {#if !info}
    <div class="st-row"><div class="st-main"><div class="st-sub">Checking…</div></div></div>
  {:else}
    {#if !info.breeze}
      <div class="st-row">
        <div class="st-main">
          <div class="st-sub">The window decoration isn't Breeze, so these settings won't change anything.</div>
        </div>
      </div>
    {/if}
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Title bar height</div>
        <div class="st-sub">Breeze sizes the title bar from its button size, in five steps. Applies right away.</div>
      </div>
      <div class="st-seg">
        {#each SIZES as label, i (label)}
          <button class:active={buttonSize === i} onclick={() => { buttonSize = i; apply(); }}>{label}</button>
        {/each}
      </div>
    </div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Window shadow</div>
        <div class="st-sub">How far the shadow around every window reaches.</div>
      </div>
      <div class="st-seg">
        {#each SHADOWS as label, i (label)}
          <button class:active={shadowSize === i} onclick={() => { shadowSize = i; apply(); }}>{label}</button>
        {/each}
      </div>
    </div>
    <div class="st-row" class:dim={shadowSize === 0}>
      <div class="st-main">
        <label class="st-title" for="shadow-strength">Shadow strength</label>
      </div>
      <SliderInput id="shadow-strength" min={10} max={100} value={strength} disabled={shadowSize === 0} onchange={(v) => { strength = v; apply(); }} />
    </div>
    <div class="st-row" class:dim={shadowSize === 0}>
      <div class="st-main">
        <label class="st-title" for="shadow-color">Shadow colour</label>
      </div>
      <code class="st-mono st-dim">{color}</code>
      <input id="shadow-color" type="color" disabled={shadowSize === 0} value={color} oninput={(e) => { color = e.currentTarget.value; apply(); }} />
    </div>
  {/if}
  {#if error}<p class="st-danger">{error}</p>{/if}
</div>

<style>
  .dim {
    opacity: 0.5;
  }
</style>
