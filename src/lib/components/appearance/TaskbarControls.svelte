<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { panelOpacity } from "$lib/stores/panelOpacity.svelte";
  import SliderInput from "./SliderInput.svelte";
  import "$lib/components/settings/settings.css";

  let height = $state<number | null>(null);
  let spacing = $state<number | null>(null);
  let error = $state<string | null>(null);
  let heightTimer: ReturnType<typeof setTimeout> | undefined;
  let spacingTimer: ReturnType<typeof setTimeout> | undefined;

  onMount(async () => {
    try {
      height = await invoke<number | null>("get_taskbar_height");
      spacing = await invoke<number>("get_tray_spacing");
    } catch (e) {
      error = String(e);
    }
  });
  onDestroy(() => {
    clearTimeout(heightTimer);
    clearTimeout(spacingTimer);
  });

  /** Plasma applies both right away, so they follow the slider after a short pause. */
  function changeHeight(v: number) {
    height = v;
    error = null;
    clearTimeout(heightTimer);
    heightTimer = setTimeout(async () => {
      try {
        await invoke("set_taskbar_height", { height: v });
        // The corner radius can't exceed half of the thinnest panel.
        await panelOpacity.load();
      } catch (e) {
        error = String(e);
      }
    }, 250);
  }

  function changeSpacing(v: number) {
    spacing = v;
    error = null;
    clearTimeout(spacingTimer);
    spacingTimer = setTimeout(async () => {
      try {
        await invoke("set_tray_spacing", { value: v });
      } catch (e) {
        error = String(e);
      }
    }, 150);
  }
</script>

{#if height !== null || spacing !== null}
  <div class="st-card">
    {#if height !== null}
      <div class="st-row">
        <div class="st-main">
          <label class="st-title" for="tb-height">Taskbar height</label>
          <div class="st-sub">How tall the top bar is. The corner radius can be at most half of this.</div>
        </div>
        <SliderInput id="tb-height" min={24} max={120} value={height} unit="px" onchange={changeHeight} />
      </div>
    {/if}
    {#if spacing !== null}
      <div class="st-row">
        <div class="st-main">
          <label class="st-title" for="tb-tray">Tray icon spacing</label>
          <div class="st-sub">The gap between the icons in the system tray. 2 is Plasma's default.</div>
        </div>
        <SliderInput id="tb-tray" min={0} max={12} value={spacing} onchange={changeSpacing} />
      </div>
    {/if}
    {#if error}<p class="st-danger">{error}</p>{/if}
  </div>
{/if}
