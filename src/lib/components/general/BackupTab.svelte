<script lang="ts">
  import Icon from "$lib/components/popover/Icon.svelte";
  import "$lib/components/settings/settings.css";
  import { globalThemeExport } from "$lib/stores/globalThemeExport.svelte";

  let themeName = $state("My Theme");
</script>

<div class="st-page">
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
  </div>
  {#if globalThemeExport.error}
    <p class="st-danger">{globalThemeExport.error}</p>
  {:else if globalThemeExport.lastExportedPath}
    <p class="st-note">Exported to <code>{globalThemeExport.lastExportedPath}</code> (with install instructions).</p>
  {/if}
</div>

