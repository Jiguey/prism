<script lang="ts">
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { invoke } from "@tauri-apps/api/core";
  import { modules } from "$lib/stores/modules.svelte";
  import { CATEGORY_LABEL, permissionLabel, type ExtState, type PopoverEntry } from "$lib/types/modules";
  import External from "$lib/components/popover/External.svelte";
  import "$lib/components/settings/settings.css";
  import "$lib/components/popover/popover.css";

  const id = $derived(page.params.id ?? "");
  const status = $derived(modules.byId(id));
  const info = $derived(modules.extensions.find((e) => e.id === id) ?? null);
  let snap = $state<ExtState | null>(null);
  let timer: ReturnType<typeof setInterval> | null = null;

  async function refresh() {
    try {
      const all = await invoke<PopoverEntry[]>("popover_snapshot");
      snap = (all.find((e) => e.id === id)?.state as ExtState | undefined) ?? null;
    } catch {
      snap = null;
    }
  }

  onMount(() => {
    if (!modules.value) modules.load();
    modules.loadExtensions();
    refresh();
    timer = setInterval(refresh, 2000);
    return () => {
      if (timer) clearInterval(timer);
    };
  });
</script>

<div class="st-page">
  <h1 class="st-h1">{status?.manifest.name ?? id}</h1>
  <p class="st-lead">{status?.manifest.description ?? "Third-party module."}</p>

  {#if !status}
    <div class="st-card"><div class="st-row"><div class="st-main st-dim">No extension with id <code>{id}</code> was found. Rescan from the Features page.</div></div></div>
  {:else}
    <div class="st-card">
      <div class="st-row">
        <div class="st-main"><div class="st-title">Third-party module</div>
          <div class="st-sub">Version {status.manifest.version} · {CATEGORY_LABEL[status.manifest.category]}{status.author ? ` · by ${status.author}` : ""}</div>
        </div>
        {#if status.installed}
          <label class="st-switch" title={status.enabled ? "Disable" : "Enable"}>
            <input type="checkbox" checked={status.enabled} disabled={modules.busyId === id} onchange={(e) => modules.setEnabled(id, e.currentTarget.checked)} />
            <span></span>
          </label>
        {:else}
          <a class="st-btn primary" href="/modules">Review and install</a>
        {/if}
      </div>
      <div class="st-row">
        <div class="st-main"><div class="st-title">Folder</div><div class="st-sub st-mono">{status.extension_dir}</div></div>
      </div>
    </div>

    {#if status.installed && status.enabled}
      <div class="st-section">Live</div>
      <div class="panel"><External state={snap} onchange={refresh} moduleId={id} /></div>
      {#if snap?.error}<p class="st-danger">Last error: {snap.error}</p>{/if}
    {/if}

    <div class="st-section">Permissions</div>
    <div class="st-card">
      {#each status.manifest.permissions as p, i (i)}
        <div class="st-row"><div class="st-main"><div class="st-title">{permissionLabel(p)}</div></div></div>
      {:else}
        <div class="st-row"><div class="st-main st-dim">None declared.</div></div>
      {/each}
    </div>

    {#if info?.commands.length}
      <div class="st-section">Commands it can run</div>
      <div class="st-card">
        {#each info.commands as c, i (i)}
          <div class="st-row">
            <div class="st-main">
              <div class="st-title">{c.kind === "state" ? "State (polled)" : `Action: ${c.id}`}</div>
              <div class="st-sub st-mono">{c.argv.join(" ")}</div>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  {/if}
</div>

<style>
  .panel {
    --pv-card: var(--surface);
    --pv-border: var(--border);
    --pv-chip: var(--surface-active);
    --pv-chip-hover: var(--surface-hover);
    font-size: 1.05rem;
  }
  code {
    font-size: 0.85em;
  }
</style>
