<script lang="ts">
  import "$lib/components/settings/settings.css";
  import { onMount } from "svelte";
  import {
    DEFAULT_SETTINGS,
    formatCheckedAt,
    updates,
    type Upd,
    type UpdatesSettings,
    type UpgradeTarget,
  } from "$lib/stores/mod_updates.svelte";

  let settings = $state<UpdatesSettings>({ ...DEFAULT_SETTINGS });
  let settingsLoaded = $state(false);
  let saving = $state(false);
  let saveError = $state<string | null>(null);
  let saved = $state(false);

  onMount(() => {
    updates.load();
    updates.getSettings().then((s) => {
      settings = s;
      settingsLoaded = true;
    });
    return updates.subscribe();
  });

  const report = $derived(updates.report);
  const total = $derived(updates.total);

  const sections = $derived.by(() => {
    const r = report;
    return [
      { key: "pacman" as const, title: "Pacman", items: r?.pacman ?? [] },
      { key: "aur" as const, title: "AUR", items: r?.aur ?? [], hidden: !settings.include_aur },
      { key: "flatpak" as const, title: "Flatpak", items: r?.flatpak ?? [], hidden: !settings.include_flatpak },
    ];
  });

  async function save() {
    saving = true;
    saveError = null;
    saved = false;
    const s: UpdatesSettings = {
      ...settings,
      check_interval_mins: Math.max(1, Math.floor(Number(settings.check_interval_mins) || 60)),
      terminal: settings.terminal.trim(),
    };
    try {
      await updates.saveSettings(s);
      settings = s;
      saved = true;
      setTimeout(() => (saved = false), 2000);
    } catch (err) {
      saveError = err instanceof Error ? err.message : String(err);
    } finally {
      saving = false;
    }
  }

  function upgrade(what: UpgradeTarget) {
    updates.upgrade(what);
  }

  function versionCell(u: Upd) {
    return u.old ? `${u.old} → ${u.new}` : u.new;
  }
</script>

<div class="st-page">
  <div class="header">
    <div>
      <h1>Updates</h1>
      <p class="st-lead">
        Pending pacman, AUR and Flatpak updates. Checks are read-only; upgrades open in a terminal
        so you can see the output and answer prompts.
      </p>
    </div>
  </div>

  <div class="summary">
    <div class="total" class:none={total === 0}>
      <span class="n">{total}</span>
      <span class="label">{total === 1 ? "update" : "updates"}</span>
    </div>
    <div class="meta">
      {#if report}
        pacman {report.pacman.length} · aur {report.aur.length} · flatpak {report.flatpak.length}
        <br />
        <span class="dim">Last checked {formatCheckedAt(report.checked_at)}</span>
      {:else}
        <span class="dim">No check has completed yet.</span>
      {/if}
    </div>
    <div class="actions">
      <button class="st-btn" disabled={updates.checking} onclick={() => updates.checkNow()}>
        {#if updates.checking}<span class="spinner"></span> Checking…{:else}Check now{/if}
      </button>
      <button
        class="st-btn primary"
        disabled={total === 0 || updates.upgrading !== null}
        onclick={() => upgrade("all")}
      >
        {updates.upgrading === "all" ? "Opening…" : "Upgrade all"}
      </button>
    </div>
  </div>

  {#if updates.error}
    <p class="error">{updates.error}</p>
  {/if}

  {#if report?.errors.length}
    <div class="warnbox">
      <strong>Warnings</strong>
      <ul>
        {#each report.errors as e, i (i)}
          <li>{e}</li>
        {/each}
      </ul>
    </div>
  {/if}

  {#each sections as s (s.key)}
    {#if !s.hidden}
      <section>
        <div class="section-head">
          <h2>{s.title} <span class="count">{s.items.length}</span></h2>
          <button
            class="st-btn quiet"
            disabled={s.items.length === 0 || updates.upgrading !== null}
            onclick={() => upgrade(s.key)}
          >
            {updates.upgrading === s.key ? "Opening…" : "Upgrade"}
          </button>
        </div>
        {#if s.items.length === 0}
          <p class="dim empty">{report ? "Up to date." : "—"}</p>
        {:else}
          <table>
            <thead>
              <tr>
                <th>Package</th>
                <th>Version</th>
              </tr>
            </thead>
            <tbody>
              {#each s.items as u (u.name + u.new)}
                <tr>
                  <td class="name">{u.name}</td>
                  <td class="ver">{versionCell(u)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      </section>
    {/if}
  {/each}

  <section class="settings">
    <h2>Settings</h2>
    <div class="settings-row">
      <label>
        Check every
        <input
          type="number"
          min="1"
          step="1"
          bind:value={settings.check_interval_mins}
          disabled={!settingsLoaded}
        />
        min
      </label>
      <label class="check">
        <input type="checkbox" bind:checked={settings.include_aur} disabled={!settingsLoaded} />
        Include AUR
      </label>
      <label class="check">
        <input type="checkbox" bind:checked={settings.include_flatpak} disabled={!settingsLoaded} />
        Include Flatpak
      </label>
      <label>
        Terminal
        <input
          type="text"
          placeholder="auto-detect"
          bind:value={settings.terminal}
          disabled={!settingsLoaded}
          title="Terminal emulator used for upgrades (konsole, kitty, wezterm, alacritty, foot, xterm). Empty = first one found."
        />
      </label>
      <button class="st-btn primary" disabled={saving || !settingsLoaded} onclick={save}>
        {saving ? "Saving…" : saved ? "Saved" : "Save"}
      </button>
    </div>
    {#if saveError}
      <p class="error">{saveError}</p>
    {/if}
    <p class="dim hint">
      Saving restarts the background check with the new interval. Pacman uses <code>checkupdates</code>
      (pacman-contrib) when available so the list is current without touching the system database.
    </p>
  </section>
</div>

<style>
  .dim {
    color: var(--text-dim);
    font-size: 0.9rem;
  }
  .header p {
    margin-top: 0.25rem;
  }
  .summary {
    display: flex;
    align-items: center;
    gap: 1.25rem;
    padding: 0.8rem 0.9rem;
    border-radius: 10px;
    background: var(--surface);
    flex-wrap: wrap;
  }
  .total {
    display: flex;
    align-items: baseline;
    gap: 0.4rem;
    color: var(--warn);
  }
  .total.none {
    color: var(--ok);
  }
  .total .n {
    font-size: 2rem;
    font-weight: 700;
    line-height: 1;
  }
  .total .label {
    font-size: 0.9rem;
    font-weight: 600;
  }
  .meta {
    font-size: 0.88rem;
    line-height: 1.4;
  }
  .actions {
    margin-left: auto;
    display: flex;
    gap: 0.5rem;
  }
  .spinner {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    border: 2px solid currentColor;
    border-right-color: transparent;
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .warnbox {
    border: 1px solid var(--warn);
    border-left-width: 4px;
    border-radius: 8px;
    padding: 0.6rem 0.9rem;
    margin-bottom: 1rem;
    font-size: 0.85rem;
    background: color-mix(in srgb, var(--warn) 8%, var(--surface));
  }
  .warnbox ul {
    margin: 0.3rem 0 0;
    padding-left: 1.1rem;
  }
  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 0.5rem;
  }
  h2 {
    margin: 0;
    font-size: 1rem;
    color: var(--text-dim);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .count {
    display: inline-block;
    min-width: 1.4em;
    text-align: center;
    font-size: 0.75rem;
    padding: 0.05rem 0.4rem;
    border-radius: 999px;
    background: var(--surface-active);
    text-transform: none;
    letter-spacing: 0;
    margin-left: 0.3rem;
  }
  .empty {
    margin: 0.2rem 0 0;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.9rem;
  }
  th {
    text-align: left;
    font-weight: 600;
    font-size: 0.8rem;
    color: var(--text-dim);
    padding: 0.4rem 0.6rem;
    border-bottom: 1px solid var(--border);
  }
  td {
    padding: 0.45rem 0.6rem;
    border-bottom: 1px solid var(--border);
    vertical-align: middle;
  }
  tr:hover td {
    background: var(--surface-hover);
  }
  .name {
    font-weight: 500;
  }
  .ver {
    font-family: monospace;
    font-size: 0.8rem;
    color: var(--text-dim);
  }
  .settings h2 {
    margin-bottom: 0.6rem;
  }
  .settings-row {
    display: flex;
    align-items: center;
    gap: 1rem;
    flex-wrap: wrap;
  }
  .settings-row label {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    font-size: 0.85rem;
  }
  .settings-row input[type="number"],
  .settings-row input[type="text"] {
    padding: 0.4rem 0.6rem;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--surface-active);
    color: inherit;
    font-size: 0.85rem;
  }
  .settings-row input[type="number"] {
    width: 4.5em;
  }
  .settings-row input[type="text"] {
    width: 10em;
  }
  .hint {
    font-size: 0.8rem;
    margin-top: 0.6rem;
  }
  code {
    font-size: 0.85em;
  }
  .error {
    color: var(--danger);
    font-size: 0.88rem;
  }
  section {
    background: var(--surface);
    border-radius: 10px;
    padding: 0.7rem 0.9rem;
  }
</style>
