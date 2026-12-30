<script lang="ts">
  import { onMount } from "svelte";
  import { windowOpacity } from "$lib/stores/windowOpacity.svelte";
  import { capabilities } from "$lib/stores/capabilities.svelte";
  import { appearance } from "$lib/stores/appearance.svelte";
  import SliderInput from "./SliderInput.svelte";

  onMount(() => {
    windowOpacity.load();
    if (!capabilities.value) capabilities.load();
    appearance.load();
  });

  const blurSupported = $derived(!!capabilities.value?.properties.WindowBlur);

  const setActive = (active: number) => windowOpacity.setOpacity(active, windowOpacity.value?.inactive ?? 100);
  const setInactive = (inactive: number) => windowOpacity.setOpacity(windowOpacity.value?.active ?? 100, inactive);
</script>

<!-- Window opacity + the compositor blur switch (formerly the separate Effects page). -->
{#if windowOpacity.loading || capabilities.loading}
  <p class="st-note">Loading…</p>
{:else}
  {#if windowOpacity.value}
    {@const state = windowOpacity.value}
    <div class="st-card">
      <div class="st-card-title">Window opacity</div>
      <div class="st-row">
        <div class="st-main">
          <label class="st-title" for="active-opacity">Active windows</label>
        </div>
        <SliderInput id="active-opacity" min={10} max={100} value={state.active} onchange={setActive} />
      </div>
      <div class="st-row">
        <div class="st-main">
          <label class="st-title" for="inactive-opacity">Inactive windows</label>
        </div>
        <SliderInput id="inactive-opacity" min={10} max={100} value={state.inactive} onchange={setInactive} />
      </div>
    </div>
    <div class="foot">
      <span class="st-sub">
        {#if windowOpacity.applying}
          Applying…
        {:else if state.enabled}
          Rule active (written as a KWin window rule)
        {:else}
          No rule (100% / 100%)
        {/if}
      </span>
      <button class="st-btn" onclick={() => windowOpacity.reset()}>Reset</button>
    </div>
    {#if windowOpacity.error}
      <p class="st-note st-danger">{windowOpacity.error}</p>
    {/if}
  {/if}

  {#if blurSupported && appearance.value}
    <div class="st-card">
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">Blur</div>
          <div class="st-sub">Blurs the desktop behind translucent windows, the taskbar and the dock. One switch for all of them.</div>
        </div>
        <label class="st-switch" aria-label="Blur">
          <input
            type="checkbox"
            checked={appearance.value.blur_enabled}
            onchange={(e) => appearance.setBlurEnabled(e.currentTarget.checked)}
          />
          <span></span>
        </label>
      </div>
    </div>
    {#if appearance.error}
      <p class="st-note st-danger">{appearance.error}</p>
    {/if}
  {/if}

  {#if !windowOpacity.value && !(blurSupported && appearance.value)}
    <p class="st-note">Nothing to configure here on this Plasma version.</p>
  {/if}
{/if}

<style>
  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 0 0.25rem;
  }
  .foot .st-sub {
    margin: 0;
  }
</style>
