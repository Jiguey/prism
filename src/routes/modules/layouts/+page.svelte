<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import "$lib/components/settings/settings.css";
  import { ago, keyParts, layouts, type LayoutsSettings, type Zone } from "$lib/stores/mod_layouts.svelte";

  let gap = $state(0);
  let excludeInput = $state("");
  let script = $state<string | null>(null);
  let draft = $state({ name: "", x: 0, y: 0, w: 50, h: 100, key: "" });

  onMount(async () => {
    await layouts.load();
    gap = layouts.settings?.gap ?? 0;
  });
  onDestroy(() => layouts.dispose());

  function snap(): LayoutsSettings {
    return structuredClone($state.snapshot(layouts.settings)) as LayoutsSettings;
  }
  async function commit(mut: (s: LayoutsSettings) => void) {
    if (!layouts.settings) return;
    const s = snap();
    mut(s);
    await layouts.save(s);
    gap = layouts.settings?.gap ?? gap;
    if (script !== null) script = await layouts.previewJs();
  }
  const toggle = (id: string, on: boolean) =>
    commit((s) => {
      const z = s.zones.find((z) => z.id === id);
      if (z) z.enabled = on;
    });
  const remove = (id: string) => commit((s) => (s.zones = s.zones.filter((z) => z.id !== id)));
  const saveGap = () => commit((s) => (s.gap = Math.max(0, Math.min(200, Math.round(gap || 0)))));
  const addExclude = () => {
    const v = excludeInput.trim();
    excludeInput = "";
    if (v) commit((s) => { if (!s.exclude_classes.includes(v)) s.exclude_classes.push(v); });
  };
  const removeExclude = (c: string) =>
    commit((s) => (s.exclude_classes = s.exclude_classes.filter((x) => x !== c)));

  const pct = (v: number) => Math.max(0, Math.min(100, Number(v) || 0));
  const draftValid = $derived(
    draft.name.trim().length > 0 &&
      pct(draft.w) > 0 &&
      pct(draft.h) > 0 &&
      pct(draft.x) + pct(draft.w) <= 100 &&
      pct(draft.y) + pct(draft.h) <= 100,
  );
  async function addZone() {
    if (!draftValid) return;
    const d = $state.snapshot(draft);
    await commit((s) =>
      s.zones.push({
        id: "",
        name: d.name.trim(),
        x: pct(d.x) / 100,
        y: pct(d.y) / 100,
        w: pct(d.w) / 100,
        h: pct(d.h) / 100,
        key: d.key.trim(),
        enabled: true,
        builtin: false,
      } satisfies Zone),
    );
    draft = { name: "", x: 0, y: 0, w: 50, h: 100, key: "" };
  }

  async function toggleScript(open: boolean) {
    script = open ? await layouts.previewJs() : null;
  }
  const isRect = (z: Zone) => z.id !== "next-screen";
</script>

<div class="st-page">
  <h1 class="st-h1">Window layout</h1>
  <p class="st-lead">
    Snap the active window to halves, thirds, quarters or your own zones. Shortcuts are registered
    with KWin; rebind them in System Settings → Shortcuts → KWin.
  </p>

  {#if layouts.error}<p class="st-danger">{layouts.error}</p>{/if}

  <div class="st-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">
          {#if layouts.status?.loaded}<span class="st-ok">Script loaded</span>{:else}<span class="st-warn">Script not loaded</span>{/if}
        </div>
        <div class="st-sub">
          {#if layouts.status?.error}<span class="st-danger">{layouts.status.error}</span>
          {:else if layouts.status?.last_applied}
            Last applied: {layouts.status.last_applied.zone}{layouts.status.last_applied.class
              ? ` on ${layouts.status.last_applied.class}`
              : ""} · {ago(layouts.status.last_applied.at)}
          {:else}Nothing applied yet.{/if}
        </div>
      </div>
      <div class="st-controls">
        <button class="st-btn" disabled={layouts.busy} onclick={() => layouts.reload()}>Reload</button>
      </div>
    </div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Gap</div>
        <div class="st-sub">Pixels kept free around every snapped window.</div>
      </div>
      <input class="st-input num" type="number" min="0" max="200" bind:value={gap} onchange={saveGap} />
    </div>
  </div>

  <div class="st-section">Zones</div>
  <div class="st-card">
    {#each layouts.settings?.zones ?? [] as z (z.id)}
      <div class="st-row" class:off={!z.enabled}>
        <svg class="diagram" viewBox="0 0 64 40" aria-hidden="true">
          <rect x="0.5" y="0.5" width="63" height="39" rx="4" class="screen" />
          {#if isRect(z)}
            <rect x={z.x * 64} y={z.y * 40} width={z.w * 64} height={z.h * 40} rx="2" class="zone" />
          {:else}
            <rect x="6" y="8" width="22" height="24" rx="2" class="zone" />
            <rect x="36" y="8" width="22" height="24" rx="2" class="ghost" />
          {/if}
        </svg>
        <div class="st-main">
          <div class="st-title">{z.name}</div>
          <div class="st-sub">
            {#if z.key}
              {#each keyParts(z.key) as k, i (i)}<kbd class="st-kbd">{k}</kbd>{" "}{/each}
            {:else}<span class="st-dim">No default key</span>{/if}
            {#if isRect(z)}<span class="st-dim"> · {Math.round(z.x * 100)}%, {Math.round(z.y * 100)}% · {Math.round(z.w * 100)}×{Math.round(z.h * 100)}%</span>{/if}
          </div>
        </div>
        <div class="st-controls">
          <label class="st-switch">
            <input type="checkbox" checked={z.enabled} onchange={(e) => toggle(z.id, e.currentTarget.checked)} />
            <span></span>
          </label>
          {#if !z.builtin}<button class="st-btn danger" onclick={() => remove(z.id)}>Delete</button>{/if}
        </div>
      </div>
    {/each}
  </div>
  <p class="st-note">Rebind in System Settings → Shortcuts → KWin (entries are named “Prism: …”). Applying the same zone twice restores the previous size.</p>

  <div class="st-section">Add custom zone</div>
  <div class="st-card">
    <div class="st-row">
      <div class="st-main"><div class="st-title">Name</div></div>
      <input class="st-input wide" bind:value={draft.name} placeholder="Editor column" />
    </div>
    <div class="st-row">
      <div class="st-main"><div class="st-title">Rectangle</div><div class="st-sub">x, y, width, height in % of the usable screen area.</div></div>
      <div class="st-controls">
        <input class="st-input num" type="number" min="0" max="100" bind:value={draft.x} aria-label="x" />
        <input class="st-input num" type="number" min="0" max="100" bind:value={draft.y} aria-label="y" />
        <input class="st-input num" type="number" min="1" max="100" bind:value={draft.w} aria-label="width" />
        <input class="st-input num" type="number" min="1" max="100" bind:value={draft.h} aria-label="height" />
      </div>
    </div>
    <div class="st-row">
      <div class="st-main"><div class="st-title">Default key</div><div class="st-sub">Qt syntax, e.g. Meta+Ctrl+9. Optional.</div></div>
      <input class="st-input wide" bind:value={draft.key} placeholder="Meta+Ctrl+9" />
    </div>
    <div class="st-row">
      <div class="st-main"></div>
      <button class="st-btn primary" disabled={!draftValid || layouts.busy} onclick={addZone}>Add zone</button>
    </div>
  </div>

  <div class="st-section">Excluded apps</div>
  <div class="st-card">
    <div class="st-row">
      <div class="st-main"><div class="st-title">Never move these windows</div><div class="st-sub">Window class, e.g. mpv.</div></div>
      <input class="st-input" bind:value={excludeInput} placeholder="org.kde.konsole" onkeydown={(e) => e.key === "Enter" && addExclude()} />
      <button class="st-btn" onclick={addExclude}>Add</button>
    </div>
    {#each layouts.settings?.exclude_classes ?? [] as c (c)}
      <div class="st-row">
        <div class="st-main st-mono">{c}</div>
        <button class="st-btn quiet" onclick={() => removeExclude(c)}>Remove</button>
      </div>
    {/each}
  </div>

  <details class="script" ontoggle={(e) => toggleScript(e.currentTarget.open)}>
    <summary>View generated script</summary>
    {#if script !== null}<pre class="st-mono">{script}</pre>{/if}
    {#if layouts.status?.script_path}<p class="st-note st-mono">{layouts.status.script_path}</p>{/if}
  </details>
</div>

<style>
  .off { opacity: 0.55; }
  .diagram { width: 64px; height: 40px; flex: none; margin-right: 0.75rem; }
  .screen { fill: var(--surface-active); stroke: var(--border); }
  .zone { fill: var(--accent, #7aa2f7); opacity: 0.85; }
  .ghost { fill: none; stroke: var(--accent, #7aa2f7); stroke-dasharray: 3 2; }
  .script summary { cursor: pointer; margin: 1rem 0 0.5rem; }
  .script pre { max-height: 22rem; overflow: auto; padding: 0.75rem; border-radius: 8px; border: 1px solid var(--border); white-space: pre; }
</style>
