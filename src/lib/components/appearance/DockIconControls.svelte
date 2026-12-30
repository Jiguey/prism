<script lang="ts">
  import { themeCopies } from "$lib/stores/themeCopies.svelte";
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import SliderInput from "./SliderInput.svelte";
  import { panelOpacity } from "$lib/stores/panelOpacity.svelte";

  type Shape = "square" | "rounded" | "circle";
  type TaskStyle = {
    supported: boolean;
    shape: Shape;
    open_color: string | null;
    active_color: string | null;
    opacity: number;
    customised: boolean;
  };

  const SPACING = [
    { v: 0, label: "Small" },
    { v: 1, label: "Medium" },
    { v: 3, label: "Large" },
  ];
  const SHAPES: { id: Shape; label: string }[] = [
    { id: "square", label: "Square" },
    { id: "rounded", label: "Rounded" },
    { id: "circle", label: "Circle" },
  ];

  let spacing = $state(1);
  let style = $state<TaskStyle | null>(null);
  let shape = $state<Shape>("rounded");
  const DEFAULT_OPEN = "#3b82f6";
  const DEFAULT_ACTIVE = "#f59e0b";
  let openColor = $state(DEFAULT_OPEN);
  let activeColor = $state(DEFAULT_ACTIVE);
  let strength = $state(60);
  let applied = $state({ shape: "rounded" as Shape, open: DEFAULT_OPEN, active: DEFAULT_ACTIVE, strength: 60 });
  let busy = $state(false);
  let error = $state<string | null>(null);
  let needsRestart = $state(false);

  const dirty = $derived(
    shape !== applied.shape || openColor !== applied.open || activeColor !== applied.active || strength !== applied.strength,
  );

  async function load() {
    try {
      spacing = await invoke<number>("get_dock_spacing");
      style = await invoke<TaskStyle>("get_task_style");
      shape = style.shape;
      openColor = style.open_color ?? DEFAULT_OPEN;
      activeColor = style.active_color ?? DEFAULT_ACTIVE;
      strength = style.customised ? style.opacity : 60;
      applied = { shape, open: openColor, active: activeColor, strength };
    } catch (e) {
      error = String(e);
    }
  }
  let height = $state<number | null>(null);
  let heightTimer: ReturnType<typeof setTimeout> | undefined;
  onMount(async () => {
    load();
    try {
      height = await invoke<number | null>("get_dock_height");
    } catch {
      height = null;
    }
  });

  function changeHeight(v: number) {
    height = v;
    error = null;
    clearTimeout(heightTimer);
    heightTimer = setTimeout(async () => {
      try {
        await invoke("set_dock_height", { height: v });
        // The corner radius can't exceed half the dock's height.
        await panelOpacity.load();
      } catch (e) {
        error = String(e);
      }
    }, 250);
  }

  async function setSpacing(v: number) {
    error = null;
    try {
      await invoke("set_dock_spacing", { value: v });
      spacing = v;
    } catch (e) {
      error = String(e);
    }
  }

  async function apply() {
    busy = true;
    error = null;
    try {
      await invoke("set_task_style", { shape, openColor, activeColor, opacity: strength });
      applied = { shape, open: openColor, active: activeColor, strength };
      needsRestart = true;
      await themeCopies.save();
      style = await invoke<TaskStyle>("get_task_style");
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function reset() {
    busy = true;
    error = null;
    try {
      await invoke("reset_task_style");
      await load();
      needsRestart = true;
      await themeCopies.save();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="st-card">
  {#if height !== null}
    <div class="st-row">
      <div class="st-main">
        <label class="st-title" for="dock-height">Dock height</label>
        <div class="st-sub">How tall the dock is. The corner radius above can be at most half of this.</div>
      </div>
      <SliderInput id="dock-height" min={24} max={120} value={height} unit="px" onchange={changeHeight} />
    </div>
  {/if}
  <div class="st-row">
    <div class="st-main">
      <div class="st-title">Icon spacing</div>
      <div class="st-sub">The gap between dock icons. Medium is Plasma's default. Applies right away.</div>
    </div>
    <div class="st-seg">
      {#each SPACING as s (s.v)}
        <button class:active={spacing === s.v} onclick={() => setSpacing(s.v)}>{s.label}</button>
      {/each}
    </div>
  </div>

  {#if style && !style.supported}
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Open-app highlight</div>
        <div class="st-sub">The current Plasma theme has no task frames Prism can restyle.</div>
      </div>
    </div>
  {:else}
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Highlight shape</div>
        <div class="st-sub">What is drawn behind an app that is open or selected, in the colours below.{#if shape === "circle" && spacing > 1} At this spacing a circle stretches into an oval.{/if}</div>
      </div>
      <div class="st-seg">
        {#each SHAPES as s (s.id)}
          <button class:active={shape === s.id} onclick={() => (shape = s.id)}>{s.label}</button>
        {/each}
      </div>
    </div>

    <div class="st-row">
      <div class="st-main">
        <label class="st-title" for="open-color">Open app colour</label>
        <div class="st-sub">Behind every app that has a window open.</div>
      </div>
      <div class="color">
        <code class="st-mono st-dim">{openColor}</code>
        <input id="open-color" type="color" value={openColor} oninput={(e) => (openColor = e.currentTarget.value)} />
      </div>
    </div>

    <div class="st-row">
      <div class="st-main">
        <label class="st-title" for="active-color">Selected window colour</label>
        <div class="st-sub">Behind the app whose window you are using now.</div>
      </div>
      <div class="color">
        <code class="st-mono st-dim">{activeColor}</code>
        <input id="active-color" type="color" value={activeColor} oninput={(e) => (activeColor = e.currentTarget.value)} />
      </div>
    </div>

    <div class="st-row">
      <div class="st-main">
        <label class="st-title" for="hl-strength">Highlight strength</label>
        <div class="st-sub">How solid the colours are. Lower lets the dock show through.</div>
      </div>
      <SliderInput id="hl-strength" min={5} max={100} value={strength} unit="%" onchange={(v) => (strength = v)} />
    </div>

    <div class="st-row">
      <div class="st-main">
        {#if needsRestart}
          <div class="st-sub">Saved. Use Restart desktop (top right) to see the highlight change.</div>
        {:else}
          <div class="st-sub">Highlight changes need a desktop restart to show.</div>
        {/if}
        {#if error}<div class="st-danger">{error}</div>{/if}
      </div>
      <button class="st-btn quiet" disabled={busy || !style?.customised} onclick={reset}>Reset</button>
      <button class="st-btn primary" disabled={busy || !dirty} onclick={apply}>{busy ? "Applying…" : "Apply"}</button>
    </div>
  {/if}
  {#if style?.supported === false || !style}
    {#if error}<p class="st-danger">{error}</p>{/if}
  {/if}
</div>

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
