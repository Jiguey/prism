<script lang="ts">
  import { onMount } from "svelte";
  import { invoke, convertFileSrc } from "@tauri-apps/api/core";
  import { modules } from "$lib/stores/modules.svelte";
  import type { ModuleStatus, PopoverPrefs } from "$lib/types/modules";
  import Icon from "$lib/components/popover/Icon.svelte";
  import { buildTabs, hasDefaultTab, ICONS_PER_ROW, maxIcons, orderAfterTabMove } from "$lib/components/popover/layout";
  import TabBar from "$lib/components/popover/TabBar.svelte";
  import RestartShellButton from "$lib/components/RestartShellButton.svelte";
  import "$lib/components/settings/settings.css";

  let prefs = $state<PopoverPrefs>({ order: [], hidden: [], tray_icon: null, square_corners: false, pinned: [], unpinned: [], two_rows: false });
  let iconName = $state("");
  let resolved = $state<Record<string, string>>({});
  let message = $state<string | null>(null);
  let error = $state<string | null>(null);

  /** Freedesktop icon names that most Plasma themes ship. */
  const ICONS = [
    "preferences-desktop-theme", "preferences-desktop", "preferences-system", "applications-system",
    "applications-utilities", "applications-graphics", "applications-development", "utilities-terminal",
    "system-run", "computer", "cpu", "memory", "drive-harddisk", "network-wireless", "audio-volume-high",
    "battery", "weather-clear", "weather-clear-night", "flag", "starred", "emblem-favorite", "bookmarks",
    "games-highscores", "input-keyboard", "input-mouse", "preferences-desktop-color", "view-grid",
    "dialog-information", "security-high", "tools-wizard", "media-playback-start", "folder", "edit-paste",
    "kde", "plasma", "start-here-kde",
  ];

  const installedIds = $derived(modules.installed.map((m) => m.manifest.id));
  const names = $derived(Object.fromEntries(modules.installed.map((m) => [m.manifest.id, m.manifest.name])));
  const byId = $derived(new Map(modules.installed.map((m) => [m.manifest.id, m])));

  const tabPrefs = (hidden: string[]) => ({ order: prefs.order, hidden, pinned: prefs.pinned, unpinned: prefs.unpinned });
  /** Tabs the popover will actually show (hidden ones removed) — drawn by the shared bar. */
  const previewTabs = $derived(buildTabs(installedIds, names, tabPrefs(prefs.hidden)));
  const cap = $derived(maxIcons(prefs.two_rows));

  /** Every installed feature, alphabetical — the order here never changes; rearranging happens in the preview. */
  const allModules = $derived(
    [...modules.installed].sort((a, b) => a.manifest.name.localeCompare(b.manifest.name, undefined, { sensitivity: "base" })),
  );
  /** Does this feature get its own icon in the bar, or is it listed inside Utilities? */
  const hasOwnIcon = (id: string) => (hasDefaultTab(id) && !prefs.unpinned.includes(id)) || prefs.pinned.includes(id);
  /** Icons the bar would have if `id` were switched on / off. */
  const iconsWith = (id: string, on: boolean) =>
    buildTabs(installedIds, names, tabPrefs(on ? prefs.hidden.filter((h) => h !== id) : [...prefs.hidden, id])).length;
  const canEnable = (id: string) => iconsWith(id, true) <= cap;

  async function load() {
    if (!modules.value) await modules.load();
    try {
      prefs = await invoke<PopoverPrefs>("get_popover_prefs");
      // A bar that already runs past one row keeps working: switch the second row on.
      if (!prefs.two_rows && buildTabs(installedIds, names, tabPrefs(prefs.hidden)).length > ICONS_PER_ROW) {
        await savePrefs({ ...prefs, two_rows: true });
      }
      iconName = await invoke<string>("tray_icon_name");
      resolved = await invoke<Record<string, string>>("resolve_icon_names", { names: ICONS });
    } catch (e) {
      error = String(e);
    }
  }
  onMount(load);

  async function savePrefs(next: PopoverPrefs) {
    prefs = next;
    try {
      await invoke("set_popover_prefs", { prefs: next });
    } catch (e) {
      error = String(e);
    }
  }

  function toggle(id: string, on: boolean) {
    if (on && !canEnable(id)) return;
    const hidden = on ? prefs.hidden.filter((h) => h !== id) : [...new Set([...prefs.hidden, id])];
    savePrefs({ ...prefs, hidden });
  }

  function setTwoRows(on: boolean) {
    if (!on && previewTabs.length > ICONS_PER_ROW) return;
    savePrefs({ ...prefs, two_rows: on });
  }

  function reorderBar(from: string, to: string) {
    savePrefs({ ...prefs, order: orderAfterTabMove(previewTabs, from, to, prefs.order) });
  }

  async function pickIcon(name: string) {
    try {
      await invoke("tray_set_icon", { name });
      iconName = name;
    } catch (e) {
      error = String(e);
    }
  }

  async function forceVisible() {
    try {
      message = await invoke<string>("tray_force_visible");
    } catch (e) {
      error = String(e);
    }
  }
</script>

{#snippet row(m: ModuleStatus)}
  {@const isOn = !prefs.hidden.includes(m.manifest.id)}
  <div class="st-row">
    <Icon name={m.manifest.id} size={18} />
    <div class="st-main">
      <div class="st-title">{m.manifest.name}</div>
      <div class="st-sub">{hasOwnIcon(m.manifest.id) ? "Has its own icon in the bar" : "Inside Utilities"}</div>
    </div>
    <label class="st-switch" title={!isOn && !canEnable(m.manifest.id) ? `The bar holds at most ${cap} icons` : ""}>
      <input
        type="checkbox"
        checked={isOn}
        disabled={!isOn && !canEnable(m.manifest.id)}
        onchange={(e) => toggle(m.manifest.id, e.currentTarget.checked)}
      />
      <span></span>
    </label>
  </div>
{/snippet}

<div class="st-page">
  {#if error}<p class="st-danger">{error}</p>{/if}

  <!-- Preview: just the icon bar, drawn by the same component and from the same list as the popover. -->
  <div class="st-card preview-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Two rows</div>
        <div class="st-sub">
          {prefs.two_rows ? `Up to ${maxIcons(true)} icons, ${ICONS_PER_ROW} per row.` : `One row, up to ${ICONS_PER_ROW} icons.`}
          {previewTabs.length}/{cap} in use.{#if prefs.two_rows && previewTabs.length > ICONS_PER_ROW} Turn some off to go back to one row.{/if}
        </div>
      </div>
      <label class="st-switch" title={prefs.two_rows && previewTabs.length > ICONS_PER_ROW ? `Needs ${ICONS_PER_ROW} icons or fewer` : ""}>
        <input
          type="checkbox"
          checked={prefs.two_rows}
          disabled={prefs.two_rows && previewTabs.length > ICONS_PER_ROW}
          onchange={(e) => setTwoRows(e.currentTarget.checked)}
        />
        <span></span>
      </label>
    </div>
    <div class="preview">
      {#if previewTabs.length}
        <TabBar tabs={previewTabs} activeId={previewTabs[0].id} maxPerRow={ICONS_PER_ROW} compact iconSize={15} onreorder={reorderBar} />
      {:else}
        <div class="st-dim" style="font-size:.75rem; text-align:center">no icons</div>
      {/if}
    </div>
    <p class="st-note" style="margin: 0 0 0.7rem">Drag the icons above to reorder them. The tray popover uses this same order.</p>
  </div>

  <!-- Alphabetical on/off list: which features the tray icon gives access to. -->
  <p class="st-note" style="margin: 0.2rem 0.2rem 0">Switch a feature on to reach it from the tray icon. Features marked “Inside Utilities” share one icon.</p>
  <div class="st-card">
    {#each allModules as m (m.manifest.id)}
      {@render row(m)}
    {:else}
      <div class="st-row">
        <div class="st-main st-dim">No features installed. Install some from <a href="/modules">Features</a>.</div>
      </div>
    {/each}
  </div>

  <div class="st-card">
    <div class="st-row">
      <span class="st-icon"><Icon name="window" /></span>
      <div class="st-main">
        <div class="st-title">Rounded corners</div>
        <div class="st-sub">Turn off if a panel shows a black rectangle behind it. Applies next time it opens.</div>
      </div>
      <label class="st-switch">
        <input type="checkbox" checked={!prefs.square_corners} onchange={(e) => savePrefs({ ...prefs, square_corners: !e.currentTarget.checked })} />
        <span></span>
      </label>
    </div>
  </div>

  <!-- Icon -->
  <div class="st-card">
    <div class="st-row">
      <span class="st-icon icon-current">
        {#if resolved[iconName]}<img src={convertFileSrc(resolved[iconName])} alt="" />{:else}<Icon name="settings" />{/if}
      </span>
      <div class="st-main">
        <div class="st-title">Tray icon</div>
        <div class="st-sub">From your current icon theme.</div>
      </div>
    </div>
    <div class="icons">
      {#each ICONS as name (name)}
        {#if resolved[name]}
          <button class="icon-pick" class:active={iconName === name} title={name} onclick={() => pickIcon(name)}>
            <img src={convertFileSrc(resolved[name])} alt={name} />
          </button>
        {/if}
      {/each}
    </div>
    <div class="st-row">
      <span class="st-icon"><Icon name="info" /></span>
      <div class="st-main">
        <div class="st-title">Can't find the icon?</div>
        <div class="st-sub">Pin Prism so Plasma doesn't hide it in the overflow.</div>
        {#if message}<div class="st-sub st-ok">{message}</div>{/if}
      </div>
      <div class="st-controls">
        <button class="st-btn" onclick={forceVisible}>Show tray icon</button>
        {#if message}<RestartShellButton />{/if}
      </div>
    </div>
  </div>
</div>

<style>
  .preview {
    --pv-card: color-mix(in srgb, var(--text) 5%, transparent);
    --pv-border: var(--border);
    --pv-chip: var(--surface-active);
    width: min(100%, 420px);
    padding-bottom: 0.7rem;
  }

  .icons {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(52px, 1fr));
    gap: 0.5rem;
    padding: 0.4rem 0 0.9rem;
  }
  .icon-pick {
    aspect-ratio: 1;
    border-radius: 12px;
    border: 2px solid transparent;
    background: var(--surface-active);
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }
  .icon-pick img {
    width: 26px;
    height: 26px;
  }
  .icon-pick.active {
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 14%, var(--surface-active));
  }
  .icon-current img {
    width: 24px;
    height: 24px;
  }
</style>
