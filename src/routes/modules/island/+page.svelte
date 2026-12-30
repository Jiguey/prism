<script lang="ts">
  import { onMount } from "svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import {
    island,
    ISLAND_ID,
    playerName,
    sameSettings,
    type IslandSettings,
  } from "$lib/stores/mod_island.svelte";
  import Icon from "$lib/components/popover/Icon.svelte";
  import Glyph from "$lib/components/island/IslandGlyph.svelte";
  import "$lib/components/settings/settings.css";

  type Tab = "layout" | "content" | "behavior";
  const TABS: { id: Tab; label: string }[] = [
    { id: "layout", label: "Layout" },
    { id: "content", label: "Content" },
    { id: "behavior", label: "Behavior" },
  ];

  let tab = $state<Tab>("layout");
  let draft = $state<IslandSettings>({ ...island.settings });
  let loaded = $state(false);
  let saved = $state(false);

  const status = $derived(modules.byId(ISLAND_ID));
  const enabled = $derived(status?.enabled ?? false);
  const running = $derived(status?.running ?? false);
  const saving = $derived(modules.busyId === ISLAND_ID);
  const dirty = $derived(loaded && !sameSettings(draft, island.settings));
  const st = $derived(island.status);
  const windowShown = $derived(st?.window ?? false);
  const monitorOk = $derived(running && !st?.monitor_error);

  async function save() {
    saved = false;
    await modules.setSettings(ISLAND_ID, $state.snapshot(draft));
    if (!modules.error) {
      island.settings = { ...draft };
      saved = true;
      setTimeout(() => (saved = false), 2000);
      // The module restarted with the new settings; refresh the status.
      setTimeout(() => island.load(), 800);
    }
  }

  function reset() {
    draft = { ...island.settings };
  }

  onMount(() => {
    if (!modules.value) modules.load();
    let unsub: (() => void) | null = null;
    (async () => {
      await island.loadSettings();
      draft = { ...island.settings };
      loaded = true;
      await island.load();
      unsub = await island.subscribe();
    })();
    const poll = setInterval(() => {
      if (!document.hidden) island.load();
    }, 3000);
    return () => {
      clearInterval(poll);
      unsub?.();
      island.unsubscribe();
    };
  });
</script>

<div class="st-page">
  <h1 class="st-h1">Notification Island</h1>
  <p class="st-lead">
    A notch in your top panel with what is playing, the latest notification, your focus timer and Keep Awake. Hover
    it for controls, click it to open a card.
  </p>

  {#if status && !status.enabled}
    <p class="st-note st-warn">The module is disabled, so there is no island. Enable it on the Modules page.</p>
  {:else if status && status.enabled && !status.running}
    <p class="st-note st-warn">The module is enabled but not running{status.error ? `: ${status.error}` : "."}</p>
  {/if}
  {#if island.error}
    <p class="st-note st-danger">{island.error}</p>
  {/if}
  {#if modules.error}
    <p class="st-note st-danger">{modules.error}</p>
  {/if}

  <div class="st-tabs">
    {#each TABS as t (t.id)}
      <button class:active={tab === t.id} onclick={() => (tab = t.id)}>{t.label}</button>
    {/each}
  </div>

  {#if tab === "layout"}
    <div class="st-card">
      <div class="st-row">
        <span class="st-icon"><Icon name="sliders" /></span>
        <div class="st-main">
          <div class="st-title">Match the bar</div>
          <div class="st-sub">
            The island is as tall as your top panel and sits flush with the top edge, centred. Height detected = {st?.bar_height ?? 32} px{#if st && st.screen_width}
              on a {st.screen_width} px wide screen{/if}. Its width follows its content.
          </div>
        </div>
      </div>
      <div class="st-row">
        <span class="st-icon"><Icon name="grid" /></span>
        <div class="st-main">
          <div class="st-title">Show outline</div>
          <div class="st-sub">A thin light border around the shape, useful on dark wallpapers.</div>
        </div>
        <label class="st-switch">
          <input type="checkbox" bind:checked={draft.outline} disabled={!loaded} />
          <span></span>
        </label>
      </div>
    </div>
    <p class="st-note">
      A KWin script pins the window to the top of the screen and keeps it centred while it resizes. If it cannot be
      loaded, a window rule places it instead (centred at its first size only).
    </p>
  {:else if tab === "content"}
    <div class="st-card">
      <div class="st-row">
        <span class="st-icon"><Glyph name="music" size={20} /></span>
        <div class="st-main">
          <div class="st-title">Media</div>
          <div class="st-sub">Now playing from any MPRIS player (Spotify, browsers, Elisa…), with play/pause and skip.</div>
        </div>
        <label class="st-switch">
          <input type="checkbox" bind:checked={draft.show_media} disabled={!loaded} />
          <span></span>
        </label>
      </div>
      <div class="st-row">
        <span class="st-icon"><Glyph name="bell" size={20} /></span>
        <div class="st-main">
          <div class="st-title">Notifications</div>
          <div class="st-sub">Mirrors desktop notifications read-only from the session bus; Plasma still shows its own.</div>
        </div>
        <label class="st-switch">
          <input type="checkbox" bind:checked={draft.show_notifications} disabled={!loaded} />
          <span></span>
        </label>
      </div>
      <div class="st-row">
        <span class="st-icon"><Icon name="pomodoro" /></span>
        <div class="st-main">
          <div class="st-title">Timer</div>
          <div class="st-sub">Time left in the running Pomodoro phase, with a start/pause quick button.</div>
        </div>
        <label class="st-switch">
          <input type="checkbox" bind:checked={draft.show_timer} disabled={!loaded} />
          <span></span>
        </label>
      </div>
      <div class="st-row">
        <span class="st-icon"><Icon name="keep-awake" /></span>
        <div class="st-main">
          <div class="st-title">Keep Awake</div>
          <div class="st-sub">A moon while Keep Awake is on, with a quick toggle.</div>
        </div>
        <label class="st-switch">
          <input type="checkbox" bind:checked={draft.show_keep_awake} disabled={!loaded} />
          <span></span>
        </label>
      </div>
    </div>
    <p class="st-note">Pending updates always show as a small badge when the Updates module has found any.</p>
  {:else}
    <div class="st-card">
      <div class="st-row">
        <span class="st-icon"><Glyph name="bell" size={20} /></span>
        <div class="st-main">
          <div class="st-title">Show notifications for</div>
          <div class="st-sub">How long a new notification takes over the island's resting row.</div>
        </div>
        <span class="st-controls">
          <input class="st-input num" type="number" min="1" max="120" step="1" bind:value={draft.notification_secs} disabled={!loaded} />
          <span class="st-dim">s</span>
        </span>
      </div>
      <div class="st-row">
        <span class="st-icon"><Icon name="clock" /></span>
        <div class="st-main">
          <div class="st-title">Collapse after</div>
          <div class="st-sub">Delay before the open card shrinks back once the pointer leaves it. Escape collapses at once.</div>
        </div>
        <span class="st-controls">
          <input class="st-input num" type="number" min="0" max="60" step="1" bind:value={draft.collapse_after_secs} disabled={!loaded} />
          <span class="st-dim">s</span>
        </span>
      </div>
      <div class="st-row">
        <span class="st-icon"><Icon name="dot" /></span>
        <div class="st-main">
          <div class="st-title">Hover to peek</div>
          <div class="st-sub">Hovering the island swaps its row for the controls of what is active. Off: it only reacts to clicks.</div>
        </div>
        <label class="st-switch">
          <input type="checkbox" bind:checked={draft.hover_peek} disabled={!loaded} />
          <span></span>
        </label>
      </div>
      <div class="st-row">
        <span class="st-icon"><Icon name="clock" /></span>
        <div class="st-main">
          <div class="st-title">Hide when idle</div>
          <div class="st-sub">Close the island after 10 seconds without activity and bring it back when something starts.</div>
        </div>
        <label class="st-switch">
          <input type="checkbox" bind:checked={draft.hide_when_idle} disabled={!loaded} />
          <span></span>
        </label>
      </div>
    </div>

    <div class="st-card">
      <div class="st-card-title">Status</div>
      <div class="st-row">
        <span class="st-icon"><Icon name="dot" /></span>
        <div class="st-main">
          <div class="st-title">Island window</div>
          <div class="st-sub">
            {#if !running}
              Module not running.
            {:else if windowShown}
              Shown{st?.expanded ? ", open" : ""} · {st?.bar_height ?? 32} px tall.
            {:else}
              Hidden.
            {/if}
          </div>
        </div>
        <span class="st-controls">
          <button class="st-btn" disabled={!running || island.busy || windowShown} onclick={() => island.setVisible(true)}>Show island</button>
          <button class="st-btn" disabled={!running || island.busy || !windowShown} onclick={() => island.setVisible(false)}>Hide island</button>
          <button class="st-btn quiet" disabled={!running || island.busy || !windowShown} onclick={() => island.expand(!(st?.expanded ?? false))}>
            {st?.expanded ? "Close card" : "Open card"}
          </button>
        </span>
      </div>
      <div class="st-row">
        <span class="st-icon"><Icon name="dot" /></span>
        <div class="st-main">
          <div class="st-title">Placement script</div>
          <div class="st-sub">
            {#if !running}
              Not running.
            {:else if st?.script_loaded}
              <span class="st-ok">Loaded</span> — pins the island to the top and keeps it centred.
            {:else}
              <span class="st-danger">Not loaded:</span> {st?.script_error ?? "unknown error"}. Using a window rule instead.
            {/if}
          </div>
        </div>
      </div>
      <div class="st-row">
        <span class="st-icon"><Glyph name="bell" size={20} /></span>
        <div class="st-main">
          <div class="st-title">Notification monitor</div>
          <div class="st-sub">
            {#if !running}
              Not running.
            {:else if monitorOk}
              <span class="st-ok">Mirroring</span> <code>org.freedesktop.Notifications</code> Notify calls.
            {:else}
              <span class="st-danger">Unavailable:</span> {st?.monitor_error}
            {/if}
          </div>
        </div>
      </div>
      <div class="st-row">
        <span class="st-icon"><Glyph name="music" size={20} /></span>
        <div class="st-main">
          <div class="st-title">Current player</div>
          <div class="st-sub">
            {#if st?.media}
              {playerName(st.media.player)} · {st.media.playing ? "playing" : "paused"}
              {#if st.media.title}
                · {st.media.title}{st.media.artist ? ` — ${st.media.artist}` : ""}
              {/if}
            {:else if !running}
              Not running.
            {:else}
              No MPRIS player on the session bus.
            {/if}
          </div>
        </div>
      </div>
    </div>
  {/if}

  <div class="actions">
    <button class="st-btn primary" onclick={save} disabled={!loaded || !dirty || saving || !enabled}>
      {saving ? "Saving…" : "Save"}
    </button>
    <button class="st-btn quiet" onclick={reset} disabled={!dirty || saving}>Revert</button>
    {#if saved}
      <span class="st-ok saved">Saved — the island was re-created with the new settings.</span>
    {:else if !enabled && loaded}
      <span class="st-dim saved">Enable the module to apply settings.</span>
    {/if}
  </div>
</div>

<style>
  .actions {
    display: flex;
    align-items: center;
    gap: 0.6rem;
  }
  .saved {
    font-size: 0.85rem;
  }
  code {
    font-size: 0.85em;
  }
</style>
