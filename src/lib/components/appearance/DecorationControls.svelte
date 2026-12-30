<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { pendingChanges } from "$lib/stores/pendingChanges.svelte";
  import SliderInput from "./SliderInput.svelte";

  type Settings = {
    title_bar_height: number;
    button_size: number;
    button_spacing: number;
    side_margin: number;
    corner_radius: number;
    follow_window_radius: boolean;
    alignment: number;
    title_bar_opacity: number;
    active_color: string;
    inactive_color: string;
    active_text: string;
    inactive_text: string;
    icon_set: string;
    hover_background: boolean;
    shadow_size: number;
    shadow_strength: number;
    shadow_color: string;
    hide_title_bar: number;
    border_size: number;
    separator: boolean;
    match_window_color: boolean;
    title_font: string;
    gradient: boolean;
    gradient_intensity: number;
    animations: boolean;
    separate_inactive_shadow: boolean;
    inactive_shadow_size: number;
    inactive_shadow_strength: number;
    inactive_shadow_color: string;
  };
  type Status = {
    installed: boolean;
    active: boolean;
    install_command: string;
    icon_sets: string[];
    icon_root: string;
    settings: Settings;
  };

  const ALIGN = ["Left", "Centre", "Right"];
  const HIDE = ["Never", "When maximised", "Always"];
  const BORDERS = [
    { v: -1, label: "Follow KWin" },
    { v: 0, label: "None" },
    { v: 1, label: "No sides" },
    { v: 2, label: "Tiny" },
    { v: 3, label: "Normal" },
    { v: 4, label: "Large" },
    { v: 5, label: "Very large" },
    { v: 6, label: "Huge" },
  ];
  const SHADOWS = ["None", "Small", "Medium", "Large", "Very large"];

  let status = $state<Status | null>(null);
  let s = $state<Settings | null>(null);
  let error = $state<string | null>(null);
  let windowRadius = $state<{ installed: boolean; enabled: boolean; radius: number } | null>(null);
  let copied = $state(false);
  let busy = $state(false);

  async function load() {
    try {
      status = await invoke<Status>("get_decoration");
      s = status.settings;
      windowRadius = await invoke("get_window_radius");
    } catch (e) {
      error = String(e);
    }
  }
  onMount(load);
  onDestroy(() => pendingChanges.clear("decoration-refresh"));

  /** Saves shortly after the last change; Apply then redraws every title bar. */
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** Writes the settings file. Returns false if it failed. */
  async function flush(): Promise<boolean> {
    if (!s) return false;
    try {
      await invoke("set_decoration", { settings: $state.snapshot(s) });
      return true;
    } catch (e) {
      error = String(e);
      return false;
    }
  }
  /** Apply: save anything still waiting, then rebuild every title bar. */
  async function applyToWindows() {
    clearTimeout(timer);
    pendingChanges.clear("decoration-refresh");
    if (!(await flush())) return;
    try {
      await invoke("refresh_decorations");
    } catch (e) {
      error = String(e);
    }
  }
  function save() {
    error = null;
    // Lights Apply straight away; the file is written shortly after.
    pendingChanges.register("decoration-refresh", applyToWindows);
    clearTimeout(timer);
    timer = setTimeout(flush, 250);
  }

  function set<K extends keyof Settings>(key: K, value: Settings[K]) {
    if (!s) return;
    s[key] = value;
    save();
  }

  async function toggle(on: boolean) {
    busy = true;
    error = null;
    try {
      await invoke("set_decoration_active", { on });
      await load();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function starter() {
    error = null;
    try {
      await invoke("create_decoration_icon_set", { name: "Starter" });
      await load();
      if (s) set("icon_set", "Starter");
    } catch (e) {
      error = String(e);
    }
  }

  async function copy() {
    if (!status) return;
    await navigator.clipboard.writeText(status.install_command);
    copied = true;
    setTimeout(() => (copied = false), 1500);
  }
</script>

<div class="st-card">
  <div class="st-card-title">Window decoration</div>
  {#if !status || !s}
    <div class="st-row"><div class="st-main"><div class="st-sub">Checking…</div></div></div>
  {:else if !status.installed}
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Prism decoration isn't installed</div>
        <div class="st-sub">
          It's a small KWin plugin that gives exact title bar height, your own button icons, and its own colours. Build and
          install it once (asks for your password), then come back:
          <code class="st-mono">{status.install_command}</code>
        </div>
      </div>
      <button class="st-btn" onclick={copy}>{copied ? "Copied" : "Copy command"}</button>
      <button class="st-btn quiet" onclick={load}>Check again</button>
    </div>
  {:else}
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Use the Prism decoration</div>
        <div class="st-sub">Replaces Breeze on every window. Turn it off to go back to what you had.</div>
      </div>
      <label class="sw">
        <input type="checkbox" checked={status.active} disabled={busy} onchange={(e) => toggle(e.currentTarget.checked)} />
        <span></span>
      </label>
    </div>
  {/if}
</div>

{#if status?.installed && s}
  <div class="st-card" class:dim={!status.active}>
    <div class="st-card-title">Title bar</div>

    <div class="st-row">
      <div class="st-main">
        <label class="st-title" for="d-height">Height</label>
        <div class="st-sub">The exact title bar height.</div>
      </div>
      <SliderInput id="d-height" min={16} max={96} value={s.title_bar_height} unit="px" onchange={(v) => set("title_bar_height", v)} />
    </div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Follow Window corners</div>
        <div class="st-sub">
          {#if windowRadius?.installed && windowRadius.enabled}
            Use the radius from Windows → Window corners ({windowRadius.radius} px) so there's one setting for both.
          {:else}
            Needs the Rounded Corners effect turned on (Windows → Window corners). Until then the radius below is used.
          {/if}
        </div>
      </div>
      <label class="sw">
        <input type="checkbox" checked={s.follow_window_radius} onchange={(e) => set("follow_window_radius", e.currentTarget.checked)} />
        <span></span>
      </label>
    </div>
    <div class="st-row" class:dim={s.follow_window_radius && !!windowRadius?.enabled}>
      <div class="st-main">
        <label class="st-title" for="d-radius">Corner radius</label>
        <div class="st-sub">Rounds the whole window, title bar and client together.</div>
      </div>
      <SliderInput id="d-radius" min={0} max={40} value={s.corner_radius} unit="px" disabled={s.follow_window_radius && !!windowRadius?.enabled} onchange={(v) => set("corner_radius", v)} />
    </div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Hide title bar</div>
        <div class="st-sub">With no title bar, move windows with Alt + drag.</div>
      </div>
      <div class="st-seg">
        {#each HIDE as label, i (label)}
          <button class:active={s.hide_title_bar === i} onclick={() => set("hide_title_bar", i)}>{label}</button>
        {/each}
      </div>
    </div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Window border</div>
        <div class="st-sub">The frame around the window sides and bottom.</div>
      </div>
      <select value={s.border_size} onchange={(e) => set("border_size", Number(e.currentTarget.value))}>
        {#each BORDERS as b (b.v)}<option value={b.v}>{b.label}</option>{/each}
      </select>
    </div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Separator line</div>
        <div class="st-sub">A thin line under the title bar.</div>
      </div>
      <label class="sw"><input type="checkbox" checked={s.separator} onchange={(e) => set("separator", e.currentTarget.checked)} /><span></span></label>
    </div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Gradient</div>
        <div class="st-sub">Lighter at the top of the active title bar.</div>
      </div>
      <label class="sw"><input type="checkbox" checked={s.gradient} onchange={(e) => set("gradient", e.currentTarget.checked)} /><span></span></label>
    </div>
    <div class="st-row" class:dim={!s.gradient}>
      <div class="st-main"><label class="st-title" for="d-grad">Gradient strength</label></div>
      <SliderInput id="d-grad" min={0} max={100} value={s.gradient_intensity} disabled={!s.gradient} onchange={(v) => set("gradient_intensity", v)} />
    </div>
    <div class="st-row">
      <div class="st-main">
        <label class="st-title" for="d-font">Title font</label>
        <div class="st-sub">A Qt font string such as <code class="st-mono">Inter,10,-1,5,50,0,0,0,0,0</code>. Empty uses the system title bar font.</div>
      </div>
      <input id="d-font" class="text" type="text" value={s.title_font} placeholder="System font" onchange={(e) => set("title_font", e.currentTarget.value.trim())} />
    </div>
    <div class="st-row">
      <div class="st-main"><div class="st-title">Title alignment</div></div>
      <div class="st-seg">
        {#each ALIGN as label, i (label)}
          <button class:active={s.alignment === i} onclick={() => set("alignment", i)}>{label}</button>
        {/each}
      </div>
    </div>
    <div class="st-row">
      <div class="st-main">
        <label class="st-title" for="d-opacity">Opacity</label>
        <div class="st-sub">Title bar only. The window below shows through when this is under 100.</div>
      </div>
      <SliderInput id="d-opacity" min={0} max={100} value={s.title_bar_opacity} onchange={(v) => set("title_bar_opacity", v)} />
    </div>
  </div>

  <div class="st-card" class:dim={!status.active}>
    <div class="st-card-title">Colours</div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Match the window colour</div>
        <div class="st-sub">The title bar takes the window's own background. Colours picked below still win.</div>
      </div>
      <label class="sw"><input type="checkbox" checked={s.match_window_color} onchange={(e) => set("match_window_color", e.currentTarget.checked)} /><span></span></label>
    </div>
    {#each [["Active title bar", "active_color"], ["Inactive title bar", "inactive_color"], ["Active title text", "active_text"], ["Inactive title text", "inactive_text"]] as [label, key] (key)}
      {@const k = key as "active_color" | "inactive_color" | "active_text" | "inactive_text"}
      <div class="st-row">
        <div class="st-main"><div class="st-title">{label}</div></div>
        <div class="color">
          {#if s[k]}
            <button class="st-btn quiet" onclick={() => set(k, "")}>Use scheme</button>
          {/if}
          <code class="st-mono st-dim">{s[k] || "from the colour scheme"}</code>
          <input type="color" value={s[k] || "#222d32"} oninput={(e) => set(k, e.currentTarget.value)} />
        </div>
      </div>
    {/each}
  </div>

  <div class="st-card" class:dim={!status.active}>
    <div class="st-card-title">Buttons</div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Icon set</div>
        <div class="st-sub">
          One SVG per button (close, maximize, restore, minimize, …) in a folder under
          <code class="st-mono">{status.icon_root}</code>. Draw with <code class="st-mono">currentColor</code> and the title
          text colour is used. Add <code class="st-mono">close-hover.svg</code> for a hover version.
        </div>
      </div>
      <select value={s.icon_set} onchange={(e) => set("icon_set", e.currentTarget.value)}>
        <option value="">Built-in symbols</option>
        {#each status.icon_sets as name (name)}
          <option value={name}>{name}</option>
        {/each}
      </select>
      {#if !status.icon_sets.includes("Starter")}
        <button class="st-btn" onclick={starter}>Create starter set</button>
      {/if}
    </div>
    <div class="st-row">
      <div class="st-main"><label class="st-title" for="d-bsize">Icon size</label></div>
      <SliderInput id="d-bsize" min={8} max={40} value={s.button_size} unit="px" onchange={(v) => set("button_size", v)} />
    </div>
    <div class="st-row">
      <div class="st-main"><label class="st-title" for="d-bspace">Spacing between buttons</label></div>
      <SliderInput id="d-bspace" min={0} max={30} value={s.button_spacing} unit="px" onchange={(v) => set("button_spacing", v)} />
    </div>
    <div class="st-row">
      <div class="st-main"><label class="st-title" for="d-side">Distance from the window edge</label></div>
      <SliderInput id="d-side" min={0} max={40} value={s.side_margin} unit="px" onchange={(v) => set("side_margin", v)} />
    </div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Fade on hover</div>
        <div class="st-sub">The hover highlight fades in and out instead of switching.</div>
      </div>
      <label class="sw"><input type="checkbox" checked={s.animations} onchange={(e) => set("animations", e.currentTarget.checked)} /><span></span></label>
    </div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Hover background</div>
        <div class="st-sub">A round highlight behind the button under the pointer (red for close).</div>
      </div>
      <label class="sw">
        <input type="checkbox" checked={s.hover_background} onchange={(e) => set("hover_background", e.currentTarget.checked)} />
        <span></span>
      </label>
    </div>
  </div>

  <div class="st-card" class:dim={!status.active}>
    <div class="st-card-title">Window shadow</div>
    <div class="st-row">
      <div class="st-main"><div class="st-title">Size</div></div>
      <div class="st-seg">
        {#each SHADOWS as label, i (label)}
          <button class:active={s.shadow_size === i} onclick={() => set("shadow_size", i)}>{label}</button>
        {/each}
      </div>
    </div>
    <div class="st-row" class:dim={s.shadow_size === 0}>
      <div class="st-main"><label class="st-title" for="d-sstr">Strength</label></div>
      <SliderInput id="d-sstr" min={10} max={100} value={s.shadow_strength} disabled={s.shadow_size === 0} onchange={(v) => set("shadow_strength", v)} />
    </div>
    <div class="st-row" class:dim={s.shadow_size === 0}>
      <div class="st-main"><div class="st-title">Colour</div></div>
      <code class="st-mono st-dim">{s.shadow_color}</code>
      <input type="color" disabled={s.shadow_size === 0} value={s.shadow_color} oninput={(e) => set("shadow_color", e.currentTarget.value)} />
    </div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Separate shadow for inactive windows</div>
        <div class="st-sub">Off: inactive windows get the same shadow at half strength.</div>
      </div>
      <label class="sw"><input type="checkbox" checked={s.separate_inactive_shadow} onchange={(e) => set("separate_inactive_shadow", e.currentTarget.checked)} /><span></span></label>
    </div>
    {#if s.separate_inactive_shadow}
      <div class="st-row">
        <div class="st-main"><div class="st-title">Inactive size</div></div>
        <div class="st-seg">
          {#each SHADOWS as label, i (label)}
            <button class:active={s.inactive_shadow_size === i} onclick={() => set("inactive_shadow_size", i)}>{label}</button>
          {/each}
        </div>
      </div>
      <div class="st-row" class:dim={s.inactive_shadow_size === 0}>
        <div class="st-main"><label class="st-title" for="d-istr">Inactive strength</label></div>
        <SliderInput id="d-istr" min={10} max={100} value={s.inactive_shadow_strength} disabled={s.inactive_shadow_size === 0} onchange={(v) => set("inactive_shadow_strength", v)} />
      </div>
      <div class="st-row" class:dim={s.inactive_shadow_size === 0}>
        <div class="st-main"><div class="st-title">Inactive colour</div></div>
        <code class="st-mono st-dim">{s.inactive_shadow_color}</code>
        <input type="color" disabled={s.inactive_shadow_size === 0} value={s.inactive_shadow_color} oninput={(e) => set("inactive_shadow_color", e.currentTarget.value)} />
      </div>
    {/if}
  </div>
{/if}
{#if error}<p class="st-danger">{error}</p>{/if}

<style>
  .dim {
    opacity: 0.55;
  }
  .color {
    display: flex;
    align-items: center;
    gap: 0.6rem;
  }
  .text {
    font: inherit;
    width: 15rem;
    padding: 0.3rem 0.5rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text);
  }
  select {
    font: inherit;
    padding: 0.3rem 0.5rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text);
  }
  .sw {
    position: relative;
    width: 44px;
    height: 24px;
    flex-shrink: 0;
  }
  .sw input {
    opacity: 0;
    width: 0;
    height: 0;
    position: absolute;
  }
  .sw span {
    position: absolute;
    inset: 0;
    border-radius: 999px;
    background: var(--surface-active);
    cursor: pointer;
    transition: background 0.15s;
  }
  .sw span::before {
    content: "";
    position: absolute;
    width: 20px;
    height: 20px;
    left: 2px;
    top: 2px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.3);
    transition: transform 0.15s;
  }
  .sw input:checked + span {
    background: var(--accent);
  }
  .sw input:checked + span::before {
    transform: translateX(20px);
  }
  .sw input:disabled + span {
    opacity: 0.5;
    cursor: default;
  }
</style>
