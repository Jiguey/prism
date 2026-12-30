<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { open } from "@tauri-apps/plugin-dialog";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import Icon from "$lib/components/popover/Icon.svelte";
  import type { GeneralSettings } from "$lib/types/modules";
  import { globalThemeExport } from "$lib/stores/globalThemeExport.svelte";
  import { pendingChanges } from "$lib/stores/pendingChanges.svelte";
  import "$lib/components/settings/settings.css";

  let settings = $state<GeneralSettings>({ launch_at_login: false, theme: "system", start_hidden: true });
  let version = $state("");
  let error = $state<string | null>(null);
  let saving = $state(false);

  let desktopIcons = $state(true);
  /** What the desktop shows right now; differs from `desktopIcons` while the change waits for Apply. */
  let desktopIconsApplied = true;
  let desktopIconsError = $state<string | null>(null);

  let themeName = $state("My Theme");
  let importing = $state(false);
  let importMessage = $state<string | null>(null);
  let importError = $state<string | null>(null);

  onMount(async () => {
    try {
      settings = await invoke<GeneralSettings>("general_get");
      version = await invoke<string>("app_version");
    } catch (e) {
      error = String(e);
    }
    try {
      desktopIcons = desktopIconsApplied = await invoke<boolean>("general_desktop_icons_get");
    } catch {
      // non-fatal; leave default
    }
  });

  async function save(patch: Partial<GeneralSettings>) {
    saving = true;
    error = null;
    try {
      settings = await invoke<GeneralSettings>("general_set", { settings: { ...settings, ...patch } });
    } catch (e) {
      error = String(e);
    } finally {
      saving = false;
    }
  }

  /** Waits for the top bar's Apply, which lights up while the choice differs from the desktop. */
  function setDesktopIcons(show: boolean) {
    desktopIcons = show;
    desktopIconsError = null;
    if (show === desktopIconsApplied) {
      pendingChanges.clear("desktop-icons");
      return;
    }
    pendingChanges.register("desktop-icons", applyDesktopIcons);
  }

  async function applyDesktopIcons() {
    const show = desktopIcons;
    pendingChanges.clear("desktop-icons");
    try {
      await invoke("general_desktop_icons_set", { show });
      desktopIconsApplied = show;
    } catch (e) {
      desktopIconsError = String(e);
      desktopIcons = desktopIconsApplied;
    }
  }

  onDestroy(() => pendingChanges.clear("desktop-icons"));

  async function importTheme() {
    const picked = await open({
      title: "Import Global Theme",
      multiple: false,
      directory: false,
      filters: [{ name: "Zip Archive", extensions: ["zip"] }],
    });
    if (typeof picked !== "string") return;
    importing = true;
    importMessage = null;
    importError = null;
    try {
      const msg = await invoke<string>("import_global_theme", { srcPath: picked });
      importMessage = msg;
    } catch (e) {
      importError = String(e);
    } finally {
      importing = false;
    }
  }

  const THEMES = [
    { id: "system", label: "System" },
    { id: "light", label: "Light" },
    { id: "dark", label: "Dark" },
  ] as const;
</script>

<div class="st-page">
  {#if error}<p class="st-danger">{error}</p>{/if}

  <div class="st-card">
    <div class="st-row">
      <div class="st-main"><div class="st-title">Appearance</div></div>
      <div class="st-seg">
        {#each THEMES as t (t.id)}
          <button class:active={settings.theme === t.id} disabled={saving} onclick={() => save({ theme: t.id })}>{t.label}</button>
        {/each}
      </div>
    </div>
    <div class="st-row">
      <div class="st-main"><div class="st-title">Launch at login</div></div>
      <label class="st-switch">
        <input type="checkbox" checked={settings.launch_at_login} disabled={saving} onchange={(e) => save({ launch_at_login: e.currentTarget.checked })} />
        <span></span>
      </label>
    </div>
    {#if settings.launch_at_login}
      <div class="st-row">
        <div class="st-main"><div class="st-title">Start in the tray</div></div>
        <label class="st-switch">
          <input type="checkbox" checked={settings.start_hidden} disabled={saving} onchange={(e) => save({ start_hidden: e.currentTarget.checked })} />
          <span></span>
        </label>
      </div>
    {/if}
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Desktop files and folders</div>
        {#if desktopIconsError}<div class="st-sub st-danger">{desktopIconsError}</div>{/if}
      </div>
      <label class="st-switch">
        <input type="checkbox" checked={desktopIcons} onchange={(e) => setDesktopIcons(e.currentTarget.checked)} />
        <span></span>
      </label>
    </div>
  </div>

  <!-- Import -->
  <div class="st-section">Import</div>
  <div class="st-card">
    <div class="st-row">
      <span class="st-icon"><Icon name="download" /></span>
      <div class="st-main">
        <div class="st-title">Import Global Theme</div>
        <div class="st-sub">Install a previously exported Prism theme package (.zip).</div>
      </div>
      <button class="st-btn" disabled={importing} onclick={importTheme}>
        {importing ? "Installing…" : "Browse…"}
      </button>
    </div>
    {#if importMessage}<p class="st-note st-ok">{importMessage}</p>{/if}
    {#if importError}<p class="st-note st-danger">{importError}</p>{/if}
  </div>

  <!-- Export -->
  <div class="st-section">Export</div>
  <div class="st-card">
    <div class="st-row">
      <span class="st-icon"><Icon name="palette" /></span>
      <div class="st-main">
        <div class="st-title">Export current look</div>
        <div class="st-sub">Packs your colors, icons, cursor, Plasma theme and window decoration into an installable KDE Global Theme.</div>
      </div>
    </div>
    <div class="st-row">
      <input class="st-input" type="text" bind:value={themeName} placeholder="Theme name" style="flex:1" />
      <button class="st-btn primary" disabled={globalThemeExport.exporting} onclick={() => globalThemeExport.export(themeName)}>
        {globalThemeExport.exporting ? "Exporting…" : "Export"}
      </button>
    </div>
    {#if globalThemeExport.error}
      <p class="st-danger">{globalThemeExport.error}</p>
    {:else if globalThemeExport.lastExportedPath}
      <p class="st-note">Exported to <code>{globalThemeExport.lastExportedPath}</code> (with install instructions).</p>
    {/if}
  </div>

  <div class="st-card">
    <div class="st-row">
      <span class="st-icon"><Icon name="feedback" /></span>
      <div class="st-main">
        <div class="st-title">Feedback</div>
        <div class="st-sub">Report a bug or suggest an idea.</div>
      </div>
      <button class="st-btn" onclick={() => openUrl("https://github.com/Jiguey/prism/issues")}>Send feedback</button>
    </div>
    <div class="st-row">
      <span class="st-icon"><Icon name="info" /></span>
      <div class="st-main">
        <div class="st-title">Prism {version}</div>
        <div class="st-sub">Local-first. No telemetry.</div>
      </div>
    </div>
  </div>
</div>
