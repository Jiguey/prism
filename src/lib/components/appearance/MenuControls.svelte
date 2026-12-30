<script lang="ts">
  import { themeCopies } from "$lib/stores/themeCopies.svelte";
  import { onDestroy, onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { pendingChanges } from "$lib/stores/pendingChanges.svelte";
  import SliderInput from "./SliderInput.svelte";

  interface Border {
    width: number;
    color: string;
    opacity: number;
  }
  interface MenuStyle {
    opacity: number | null;
    original_opacity: number | null;
    color: string | null;
    original_color: string | null;
    border: Border;
    border_supported: boolean;
    max_border: number;
  }

  const KEY = "menu-style";

  let info = $state<MenuStyle | null>(null);
  // What the controls show. `applied*` is what the menu has now.
  let opacity = $state(100);
  let color = $state("#000000");
  let border = $state<Border>({ width: 0, color: "#ffffff", opacity: 60 });
  let applied = $state({ opacity: 100, color: "#000000", border: { width: 0, color: "#ffffff", opacity: 60 } as Border });
  let busy = $state(false);
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);

  async function load() {
    const s = await invoke<MenuStyle>("get_menu_style");
    info = s;
    opacity = s.opacity ?? 100;
    color = s.color ?? "#000000";
    border = { ...s.border };
    applied = { opacity, color, border: { ...border } };
    sync();
  }
  onMount(() => {
    load().catch((e) => (error = String(e)));
  });
  onDestroy(() => pendingChanges.clear(KEY));

  const colorOk = $derived(info?.color != null);
  const dirty = $derived(
    info?.opacity != null &&
      (opacity !== applied.opacity ||
        (colorOk && color.toLowerCase() !== applied.color.toLowerCase()) ||
        border.width !== applied.border.width ||
        (border.width > 0 &&
          (border.color.toLowerCase() !== applied.border.color.toLowerCase() || border.opacity !== applied.border.opacity))),
  );

  /** The top bar's Apply lights up while anything differs from the menu. */
  function sync() {
    if (dirty) pendingChanges.register(KEY, apply);
    else pendingChanges.clear(KEY);
  }
  $effect(() => {
    void dirty;
    sync();
  });

  async function apply() {
    busy = true;
    error = null;
    note = null;
    try {
      await invoke("set_menu_style", {
        percent: opacity,
        color: colorOk ? color : null,
        border: border.width > 0 ? border : { ...border, width: 0 },
      });
      await load();
      await themeCopies.save();
      note = "Saved. Close and reopen the menu to see it; if it looks unchanged, restart the desktop shell.";
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function reset() {
    busy = true;
    error = null;
    note = null;
    try {
      await invoke("reset_menu_opacity");
      await load();
      await themeCopies.save();
      note = "Back to the theme's own look. Restart the desktop shell if the menu looks unchanged.";
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="st-card">
  <div class="st-row">
    <div class="st-main">
      <label class="st-title" for="menu-opacity">Menu opacity</label>
      <div class="st-sub">
        The Windows-key launcher and other Plasma popups. Independent of the taskbar and dock. 100% is solid.{#if info?.original_opacity != null}
          Theme default: {info.original_opacity}%.{/if}
      </div>
    </div>
    <SliderInput id="menu-opacity" min={0} max={100} value={opacity} disabled={info?.opacity == null || busy} onchange={(v) => (opacity = v)} />
  </div>

  <div class="st-row">
    <div class="st-main">
      <label class="st-title" for="menu-color">Background colour</label>
      {#if info && !colorOk}<div class="st-sub">This theme paints its menu in a way Prism can't recolour.</div>{/if}
    </div>
    <div class="color">
      <code class="st-mono st-dim">{color}</code>
      <input id="menu-color" type="color" disabled={!colorOk || busy} bind:value={color} />
    </div>
  </div>

  {#if info?.border_supported}
    <div class="st-row">
      <div class="st-main">
        <label class="st-title" for="menu-border-width">Border</label>
        <div class="st-sub">An outline hugging the menu's outer edge.</div>
      </div>
      <SliderInput id="menu-border-width" min={0} max={info.max_border} value={border.width} unit="px" disabled={busy} onchange={(v) => (border.width = v)} />
    </div>
    {#if border.width > 0}
      <div class="st-row">
        <div class="st-main"><label class="st-title" for="menu-border-color">Border colour</label></div>
        <div class="color">
          <code class="st-mono st-dim">{border.color}</code>
          <input id="menu-border-color" type="color" disabled={busy} bind:value={border.color} />
        </div>
      </div>
      <div class="st-row">
        <div class="st-main">
          <label class="st-title" for="menu-border-opacity">Border opacity</label>
          <div class="st-sub">Lower values let the wallpaper show through the border.</div>
        </div>
        <SliderInput id="menu-border-opacity" min={0} max={100} value={border.opacity} disabled={busy} onchange={(v) => (border.opacity = v)} />
      </div>
    {/if}
  {/if}

  <div class="st-row">
    <div class="st-main"></div>
    <button class="st-btn" disabled={busy || info?.opacity == null} onclick={reset}>Reset</button>
  </div>
</div>
{#if info && info.opacity == null}<p class="st-note">The active Plasma theme has no popup background Prism can edit.</p>{/if}
{#if info && info.opacity != null && !info.border_supported}
  <p class="st-note">This theme's menu frame can't take a border.</p>
{/if}
{#if error}<p class="st-danger">{error}</p>{/if}
{#if note}<p class="st-note">{note}</p>{/if}

<style>
  .color {
    display: flex;
    align-items: center;
    gap: 0.6rem;
  }
  .color input[type="color"] {
    width: 42px;
    height: 28px;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    cursor: pointer;
  }
</style>
