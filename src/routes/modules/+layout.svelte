<script lang="ts">
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { modules } from "$lib/stores/modules.svelte";

  let { children } = $props();

  onMount(() => {
    if (!modules.value) modules.load();
  });

  /** The feature whose settings page is open (longest route match), if any. */
  const mod = $derived.by(() => {
    const path = page.url.pathname;
    const hits = (modules.value ?? []).filter(
      (m) => path === `/modules/${m.manifest.route}` || path.startsWith(`/modules/${m.manifest.route}/`),
    );
    hits.sort((a, b) => b.manifest.route.length - a.manifest.route.length);
    return hits[0] ?? null;
  });

  const busy = $derived(!!mod && modules.busyId === mod.manifest.id);
  /** Editable only while installed AND enabled. */
  const editable = $derived(!!mod && mod.installed && mod.enabled);

  const status = $derived.by(() => {
    if (!mod) return { text: "", tone: "off" as const };
    if (mod.unavailable) return { text: "Unavailable", tone: "off" as const };
    if (!mod.installed) return { text: "Not installed", tone: "off" as const };
    if (!mod.enabled) return { text: "Off", tone: "off" as const };
    if (mod.manifest.background && !mod.running) return { text: "Starting…", tone: "warn" as const };
    return { text: "Active", tone: "on" as const };
  });
</script>

{#if mod}
  <!-- Its own row, so the switch never sits over page content. Outside the
       inert/dimmed body so it stays usable while the feature is off. -->
  <div class="head">
    <a class="back" href="/modules">‹ Features</a>
    <span class="grow"></span>
    <div class="feature-bar">
      <span class="state {status.tone}">
        <i></i>
        {status.text}
      </span>
      {#if mod.installed}
        <label class="sw" title={mod.enabled ? `Turn ${mod.manifest.name} off` : `Turn ${mod.manifest.name} on`}>
          <input
            type="checkbox"
            checked={mod.enabled}
            disabled={busy}
            onchange={(e) => modules.setEnabled(mod.manifest.id, e.currentTarget.checked)}
          />
          <span></span>
        </label>
      {:else}
        <button class="install" disabled={busy || !!mod.unavailable} onclick={() => modules.install(mod.manifest.id)}>
          {busy ? "Installing…" : "Install"}
        </button>
      {/if}
    </div>
  </div>
  {#if modules.error}<p class="err">{modules.error}</p>{/if}
  {#if mod.unavailable}<p class="note">Unavailable here: {mod.unavailable}</p>{/if}

  <div class="titled">
    <!-- inert: dims AND blocks mouse + keyboard while the feature is off -->
    <div class="body" class:dim={!editable} inert={!editable}>
      {@render children()}
    </div>
  </div>
  {#if mod.installed && !mod.enabled}
    <p class="note off-note">{mod.manifest.name} is off. Turn it on (top right) to change its settings.</p>
  {/if}
{:else}
  {@render children()}
{/if}

<style>
  .head {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    min-height: 2rem;
    margin-bottom: 0.7rem;
    padding-bottom: 0.6rem;
    border-bottom: 1px solid var(--border);
  }
  .grow {
    flex: 1;
  }
  .feature-bar {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }
  .back {
    display: inline-block;
    font-size: 0.85rem;
    color: var(--text-dim);
    text-decoration: none;
  }
  .back:hover {
    color: var(--text);
  }
  .state {
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    font-size: 0.85rem;
    color: var(--text-dim);
  }
  .state i {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--text-dim);
    opacity: 0.5;
  }
  .state.on {
    color: var(--text);
  }
  .state.on i {
    background: var(--ok);
    opacity: 1;
  }
  .state.warn i {
    background: var(--warn);
    opacity: 1;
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

  .install {
    font: inherit;
    font-size: 0.85rem;
    padding: 0.3rem 0.9rem;
    border-radius: 8px;
    border: 1px solid var(--accent);
    background: var(--accent);
    color: #fff;
    cursor: pointer;
  }
  .install:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .body {
    transition: opacity 0.15s;
  }
  /* Older pages use a bare <h1>; keep its top edge on the title line. */
  .body :global(h1) {
    margin-top: 0;
  }
  .body.dim {
    opacity: 0.4;
    filter: saturate(0.6);
    user-select: none;
  }
  .note {
    font-size: 0.82rem;
    color: var(--text-dim);
    margin: 0.4rem 0 0;
  }
  .off-note {
    margin-top: 0.8rem;
  }
  .err {
    color: var(--danger);
    font-size: 0.85rem;
    margin: 0 0 0.4rem;
  }
</style>
