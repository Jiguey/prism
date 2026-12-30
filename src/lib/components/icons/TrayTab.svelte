<script lang="ts">
  import { onMount } from "svelte";
  import { trayItems } from "$lib/stores/trayItems.svelte";
  import { iconSrc } from "$lib/utilities/iconSrc";
  import type { TrayItem } from "$lib/types/icons";
  import "$lib/components/settings/settings.css";

  onMount(() => {
    if (!trayItems.value) trayItems.load();
  });

  /** The item whose icons are open in the popup, kept fresh from the store. */
  let openId = $state<string | null>(null);
  const opened = $derived((trayItems.value ?? []).find((i) => i.id === openId) ?? null);

  /** Whether the app names a theme icon (replaceable) or ships files by path. */
  const byName = (i: TrayItem) => i.kind.kind === "NameBased" && !i.kind.icon_name.startsWith("/");
  const currentName = (i: TrayItem) => (i.kind.kind === "NameBased" ? i.kind.icon_name : "");
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && (openId = null)} />

<p class="st-lead">
  Tray icons are changed separately from app icons and dock icons. Only items that name a theme icon can be
  replaced; if an app uses the same icon name for its tray and for the app itself, both follow the replacement.
</p>

{#if trayItems.loading && !trayItems.value}
  <p class="st-note">Querying the tray…</p>
{:else if trayItems.error}
  <p class="st-danger">{trayItems.error}</p>
{:else if trayItems.value}
  {#if trayItems.value.length === 0}
    <p class="st-note">No tray items found.</p>
  {:else}
    <div class="st-card">
      {#each trayItems.value as item (item.id)}
        {@const src = item.pixmap_data_uri ?? iconSrc(item.resolved_path)}
        <div class="st-row">
          <div class="thumb">
            {#if src}<img {src} alt="" />{:else}<span>?</span>{/if}
          </div>
          <div class="st-main">
            <div class="st-title">{item.title || item.id}</div>
            <div class="st-sub">
              {#if item.kind.kind === "NameBased"}
                {#if byName(item)}<code>{currentName(item)}</code>{:else}Ships its own icon files; they can't be replaced here.{/if}
              {:else if item.kind.kind === "PixmapBased"}
                Raw image data from the app; preview only.
              {:else}
                Reports no icon name or image data.
              {/if}
            </div>
          </div>
          {#if item.kind.kind === "NameBased"}
            {#if item.overridden}
              <button class="st-btn quiet" onclick={() => trayItems.reset(item)} disabled={trayItems.busyId === item.id}>Reset</button>
            {/if}
            <button class="st-btn" onclick={() => (openId = item.id)}>View icons</button>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
{/if}

{#if opened}
  {@const named = byName(opened)}
  {@const tiles = opened.variants.length
    ? opened.variants
    : [{ label: "icon", path: opened.resolved_path ?? "", icon_name: named ? currentName(opened) : null, overridden: opened.overridden, current: true }]}
  <div class="scrim" role="presentation" onclick={() => (openId = null)}>
    <div class="dlg" role="dialog" aria-modal="true" aria-label="Tray icons" tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={() => {}}>
      <header>
        <div class="ttl">
          <h2>{opened.title || opened.id}</h2>
          <div class="st-sub">Every icon this app shows in the tray{named ? ". Click an icon to replace it." : "."}</div>
        </div>
        <button class="st-btn quiet" aria-label="Close" onclick={() => (openId = null)}>✕</button>
      </header>
      {#if trayItems.error}<p class="st-danger">{trayItems.error}</p>{/if}
      <div class="tiles">
        {#each tiles as v (v.path + v.label)}
          {@const vs = iconSrc(v.path)}
          {@const busy = trayItems.busyId === opened.id}
          <div class="tile" class:current={v.current}>
            <button
              class="vimg pick"
              disabled={busy || !v.icon_name}
              title={v.icon_name ? "Click to replace this icon" : "This app ships the file itself"}
              aria-label="Replace {v.label}"
              onclick={() => v.icon_name && trayItems.replaceNamed(opened, v.icon_name, v.label)}
            >{#if vs}<img src={vs} alt="" />{/if}</button>
            <div class="lbl">{v.label}{#if v.current}<span class="now">showing now</span>{/if}</div>
            {#if v.icon_name}
              <div class="btns">
                <button class="st-btn" disabled={busy} onclick={() => trayItems.replaceNamed(opened, v.icon_name!, v.label)}>Replace</button>
                {#if v.overridden}<button class="st-btn quiet" disabled={busy} onclick={() => trayItems.resetNamed(opened, v.icon_name!)}>Reset</button>{/if}
              </div>
            {/if}
          </div>
        {/each}
      </div>
      {#if opened.attention_icon || opened.overlay_icon}
        <p class="st-sub">
          {#if opened.attention_icon}Attention icon: <code>{opened.attention_icon}</code>. {/if}
          {#if opened.overlay_icon}Overlay icon: <code>{opened.overlay_icon}</code>.{/if}
        </p>
      {/if}
      {#if !named}<p class="st-sub">This app ships its icons as files of its own, so Prism can show them but not replace them.</p>{/if}
    </div>
  </div>
{/if}

<style>
  .thumb {
    width: 36px;
    height: 36px;
    flex: none;
    border-radius: 9px;
    background: var(--surface-active);
    display: grid;
    place-items: center;
    color: var(--text-dim);
  }
  .thumb img {
    width: 24px;
    height: 24px;
    object-fit: contain;
  }
  code {
    font-size: 0.78rem;
  }
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: grid;
    place-items: center;
    background: rgb(0 0 0 / 0.6);
    padding: 1rem;
  }
  .dlg {
    width: min(520px, 100%);
    max-height: 85vh;
    overflow: auto;
    padding: 1.1rem 1.2rem;
    border-radius: 16px;
    background: var(--bg);
    border: 1px solid var(--border);
    box-shadow: 0 20px 60px rgb(0 0 0 / 0.45);
    display: flex;
    flex-direction: column;
    gap: 0.8rem;
  }
  header {
    display: flex;
    align-items: flex-start;
    gap: 0.8rem;
  }
  .ttl {
    flex: 1;
  }
  h2 {
    margin: 0;
    font-size: 1.15rem;
  }
  p {
    margin: 0;
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
    gap: 0.6rem;
  }
  .tile {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.45rem;
    padding: 0.8rem 0.5rem;
    border-radius: 12px;
    background: var(--surface-active);
    border: 1px solid transparent;
  }
  .tile.current {
    border-color: var(--accent);
  }
  .vimg {
    width: 44px;
    height: 44px;
    display: grid;
    place-items: center;
  }
  .pick {
    border: 0;
    padding: 0;
    border-radius: 10px;
    background: color-mix(in srgb, var(--bg) 60%, transparent);
    color: inherit;
    cursor: pointer;
  }
  .pick:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 25%, var(--bg));
  }
  .pick:disabled {
    cursor: default;
  }
  .vimg img {
    max-width: 100%;
    max-height: 100%;
  }
  .lbl {
    font-size: 0.85rem;
    text-align: center;
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
    word-break: break-word;
  }
  .now {
    font-size: 0.68rem;
    color: var(--accent);
  }
  .btns {
    display: flex;
    gap: 0.3rem;
  }
</style>
