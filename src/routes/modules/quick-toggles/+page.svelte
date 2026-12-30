<script lang="ts">
  import { onMount } from "svelte";
  import "$lib/components/settings/settings.css";
  import Icon from "$lib/components/popover/Icon.svelte";
  import { quickToggles, TILE_SUBLINES } from "$lib/stores/mod_quick_toggles.svelte";

  onMount(() => {
    quickToggles.load();
    quickToggles.loadSettings();
    const t = setInterval(() => {
      if (!document.hidden && !quickToggles.busy) quickToggles.load();
    }, 3000);
    return () => clearInterval(t);
  });

  function pick(which: "light_scheme" | "dark_scheme", value: string) {
    quickToggles.saveSettings({ ...$state.snapshot(quickToggles.settings), [which]: value });
  }
  // Keep a configured scheme selectable even if it is not installed.
  const options = (cur: string) => (quickToggles.schemes.includes(cur) ? quickToggles.schemes : [cur, ...quickToggles.schemes]);
</script>

<div class="st-page">
  <h1 class="st-h1">Quick toggles</h1>
  <p class="st-lead">
    One-click switches for dark mode, night light, do not disturb, the microphone and focus behaviour. They are also
    available as tiles in the tray popover.
  </p>
  {#if quickToggles.error}<p class="st-danger">{quickToggles.error}</p>{/if}

  <div class="st-card">
    {#each quickToggles.tiles as t (t.id)}
      <div class="st-row">
        <span class="st-icon"><Icon name={t.icon} size={20} /></span>
        <div class="st-main">
          <div class="st-title">{t.label}</div>
          <div class="st-sub">
            {#if t.unavailable}<span class="st-warn">{t.unavailable}</span>{:else}{TILE_SUBLINES[t.id] ?? ""}{/if}
          </div>
        </div>
        <label class="st-switch">
          <input
            type="checkbox"
            checked={t.on === true}
            disabled={t.on === null || quickToggles.busy}
            onchange={(e) => quickToggles.set(t.id, e.currentTarget.checked)}
          />
          <span></span>
        </label>
      </div>
    {/each}
  </div>

  <div class="st-section">Dark mode colour schemes</div>
  <div class="st-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Light scheme</div>
        <div class="st-sub">Applied when dark mode is switched off.</div>
      </div>
      <select class="st-select" value={quickToggles.settings.light_scheme} onchange={(e) => pick("light_scheme", e.currentTarget.value)}>
        {#each options(quickToggles.settings.light_scheme) as s (s)}<option value={s}>{s}</option>{/each}
      </select>
    </div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Dark scheme</div>
        <div class="st-sub">Applied when dark mode is switched on.</div>
      </div>
      <select class="st-select" value={quickToggles.settings.dark_scheme} onchange={(e) => pick("dark_scheme", e.currentTarget.value)}>
        {#each options(quickToggles.settings.dark_scheme) as s (s)}<option value={s}>{s}</option>{/each}
      </select>
    </div>
  </div>
  <p class="st-note">
    A scheme counts as dark when its name contains "dark" or its window background is dark. Mute microphone also works
    with the keyboard's mic key (KDE ships XF86AudioMicMute).
  </p>
</div>
