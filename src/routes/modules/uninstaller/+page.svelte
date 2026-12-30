<script lang="ts">
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import Icon from "$lib/components/popover/Icon.svelte";
  import {
    uninstaller,
    formatBytes,
    REMOVABLE_SOURCE_LABEL,
    type Leftover,
    type Removable,
    type RemovableSource,
    type RepoHit,
  } from "$lib/stores/mod_uninstaller.svelte";
  import "$lib/components/settings/settings.css";

  function errorText(err: unknown) {
    return err instanceof Error ? err.message : String(err);
  }

  // ── Installed list ──────────────────────────────────────────────────

  let query = $state("");
  let sourceFilter = $state<RemovableSource | "all">("all");
  let explicitOnly = $state(true);
  let appsOnly = $state(false);

  const all = $derived(uninstaller.value ?? []);

  const filtered = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return all.filter((r) => {
      if (sourceFilter !== "all" && r.source !== sourceFilter) return false;
      if (explicitOnly && !r.explicit) return false;
      if (appsOnly && r.desktop_ids.length === 0) return false;
      return (
        !q ||
        r.id.toLowerCase().includes(q) ||
        r.name.toLowerCase().includes(q) ||
        r.app_names.some((n) => n.toLowerCase().includes(q)) ||
        r.desktop_ids.some((d) => d.toLowerCase().includes(q))
      );
    });
  });

  const counts = $derived.by(() => {
    const c: Record<string, number> = {};
    for (const r of all) c[r.source] = (c[r.source] ?? 0) + 1;
    return c;
  });

  // ── Selected row / detail panel ─────────────────────────────────────

  let selectedId = $state<string | null>(null);

  let leftovers = $state<Leftover[]>([]);
  let leftoversLoading = $state(false);
  let leftoversError = $state<string | null>(null);
  let ticked = $state<Record<string, boolean>>({});

  let removing = $state(false);
  let removeLog = $state<string | null>(null);
  let removeError = $state<string | null>(null);

  /** Cache and launcher leftovers are safe defaults; config/data are kept. */
  function defaultTicks(found: Leftover[]) {
    const t: Record<string, boolean> = {};
    for (const l of found) t[l.path] = l.kind === "cache" || l.kind === "launcher";
    return t;
  }

  async function select(r: Removable) {
    if (selectedId === r.id) {
      selectedId = null;
      return;
    }
    selectedId = r.id;
    leftovers = [];
    ticked = {};
    removeLog = null;
    removeError = null;
    leftoversError = null;
    leftoversLoading = true;
    try {
      const found = await uninstaller.leftovers(r.id);
      if (selectedId !== r.id) return; // user moved on
      leftovers = found;
      ticked = defaultTicks(found);
    } catch (err) {
      leftoversError = errorText(err);
    } finally {
      leftoversLoading = false;
    }
  }

  const tickedPaths = $derived(leftovers.filter((l) => ticked[l.path]).map((l) => l.path));
  const tickedSize = $derived(leftovers.filter((l) => ticked[l.path]).reduce((s, l) => s + l.size, 0));

  function removeCommand(r: Removable) {
    return r.source === "flatpak"
      ? `flatpak uninstall -y ${r.id}`
      : `pkexec pacman -Rns --noconfirm ${r.id}`;
  }

  async function remove(r: Removable) {
    const lines = [
      `Remove ${r.name} (${r.id}, ${REMOVABLE_SOURCE_LABEL[r.source]})?`,
      "",
      `This will run: ${removeCommand(r)}`,
    ];
    if (r.source !== "flatpak") {
      lines.push(
        "pkexec will ask for your password. -Rns also removes dependencies nothing else needs and the package's saved config files.",
      );
    }
    if (tickedPaths.length) {
      lines.push(
        "",
        `Then ${tickedPaths.length} leftover ${tickedPaths.length === 1 ? "path" : "paths"} (${formatBytes(tickedSize)}) will be moved to the trash:`,
        ...tickedPaths.map((p) => `  ${p}`),
      );
    } else {
      lines.push("", "No leftovers will be touched.");
    }
    if (!confirm(lines.join("\n"))) return;

    removing = true;
    removeLog = null;
    removeError = null;
    try {
      removeLog = await uninstaller.remove(r.id, r.source, tickedPaths);
      // The package is gone from the reloaded list; keep the log visible.
      leftovers = [];
      ticked = {};
    } catch (err) {
      removeError = errorText(err);
    } finally {
      removing = false;
    }
  }

  // ── Find on pacman ──────────────────────────────────────────────────

  let findTerm = $state("");
  let hits = $state<RepoHit[] | null>(null);
  let finding = $state(false);
  let findError = $state<string | null>(null);
  let installing = $state<string | null>(null);
  let installLog = $state<string | null>(null);
  let installError = $state<string | null>(null);

  async function find() {
    const term = findTerm.trim();
    if (!term) return;
    finding = true;
    findError = null;
    hits = null;
    try {
      hits = await uninstaller.findInRepos(term);
    } catch (err) {
      findError = errorText(err);
    } finally {
      finding = false;
    }
  }

  async function install(h: RepoHit) {
    const ok = confirm(
      [
        `Install ${h.name} ${h.version} from the pacman repos?`,
        "",
        `This will run: pkexec pacman -S --noconfirm ${h.name}`,
        "pkexec will ask for your password.",
        "",
        "If you still have a Flatpak/AppImage copy of this app, remove it above first so the launcher shows only the pacman version.",
      ].join("\n"),
    );
    if (!ok) return;
    installing = h.name;
    installLog = null;
    installError = null;
    try {
      installLog = await uninstaller.reinstall(h.name);
      await find();
    } catch (err) {
      installError = errorText(err);
    } finally {
      installing = null;
    }
  }

  function findFor(term: string) {
    findTerm = term;
    find();
    findSection?.scrollIntoView({ block: "start", behavior: "smooth" });
  }

  // ── URL hooks: ?pkg= pre-filters/selects, ?find= prefills the search ──

  let findSection = $state<HTMLElement | null>(null);

  onMount(async () => {
    const pkg = page.url.searchParams.get("pkg");
    const f = page.url.searchParams.get("find");
    if (pkg) {
      query = pkg;
      explicitOnly = false;
    }
    if (f) findTerm = f;

    if (!uninstaller.value) await uninstaller.load();

    if (pkg) {
      const exact = (uninstaller.value ?? []).find((r) => r.id === pkg);
      if (exact) select(exact);
    }
    if (f) {
      find();
      findSection?.scrollIntoView({ block: "start" });
    }
  });
</script>

{#snippet leftoverList(items: Leftover[], ticks: Record<string, boolean>)}
  <ul class="leftovers">
    {#each items as l (l.path)}
      <li>
        <label>
          <input
            type="checkbox"
            checked={ticks[l.path] ?? false}
            onchange={(e) => (ticks[l.path] = e.currentTarget.checked)}
          />
          <span class="kind {l.kind}">{l.kind}</span>
          <span class="st-mono path">{l.path}</span>
          <span class="num st-dim">{formatBytes(l.size)}</span>
        </label>
      </li>
    {/each}
  </ul>
{/snippet}

<div class="st-page">
  <div class="head">
    <span class="st-icon"><Icon name="uninstaller" size={22} /></span>
    <div class="st-main">
      <h1 class="st-h1">Uninstaller</h1>
      <div class="st-sub">
        Remove a pacman package (with the dependencies nothing else needs), a Flatpak app or an
        AppImage, then sweep the config, data and cache it left behind in your home folder.
        Leftovers go to the trash. Package removal runs through pkexec and asks for your password.
      </div>
    </div>
    <button
      class="st-btn st-right"
      onclick={() => uninstaller.load()}
      disabled={uninstaller.loading}
    >
      {uninstaller.loading ? "Scanning…" : "Rescan"}
    </button>
  </div>

  {#if uninstaller.error}
    <p class="st-note st-danger">{uninstaller.error}</p>
  {/if}

  <!-- ── Installed list ─────────────────────────────────────────────── -->
  <div class="st-section">Installed</div>
  <div class="toolbar">
    <input
      class="st-input search"
      type="text"
      placeholder="Search package, app name or desktop id…"
      bind:value={query}
    />
    <select class="st-select" bind:value={sourceFilter}>
      <option value="all">All sources ({all.length})</option>
      {#each Object.keys(REMOVABLE_SOURCE_LABEL) as s (s)}
        {#if counts[s]}
          <option value={s}>{REMOVABLE_SOURCE_LABEL[s as RemovableSource]} ({counts[s]})</option>
        {/if}
      {/each}
    </select>
  </div>
  <div class="toolbar">
    <label class="toggle">
      <span class="st-switch small">
        <input type="checkbox" bind:checked={explicitOnly} />
        <span></span>
      </span>
      Explicitly installed only
    </label>
    <label class="toggle">
      <span class="st-switch small">
        <input type="checkbox" bind:checked={appsOnly} />
        <span></span>
      </span>
      With launcher entry only
    </label>
    <span class="st-right st-dim count">{filtered.length} shown</span>
  </div>

  <div class="st-card">
    {#if uninstaller.loading && !uninstaller.value}
      <div class="st-block st-dim">Querying pacman and flatpak…</div>
    {:else if !uninstaller.value}
      <div class="st-block st-dim">Nothing loaded yet.</div>
    {:else if filtered.length === 0}
      <div class="st-block st-dim">
        Nothing matches. {#if explicitOnly}Try turning off “Explicitly installed only”.{/if}
      </div>
    {:else}
      {#each filtered as r (r.source + ":" + r.id)}
        {@const expanded = selectedId === r.id}
        <div
          class="st-row clickable"
          class:selected={expanded}
          data-removable={r.source + ":" + r.id}
          role="button"
          tabindex="0"
          aria-expanded={expanded}
          onclick={() => select(r)}
          onkeydown={(e) => {
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              select(r);
            }
          }}
        >
          <div class="st-main">
            <div class="st-title name-line">
              <span class="name">{r.name}</span>
              <span class="badge">{REMOVABLE_SOURCE_LABEL[r.source]}</span>
              {#if !r.explicit}<span class="badge">dep</span>{/if}
            </div>
            {#if r.app_names.length}
              <div class="st-sub ellipsis" title={r.desktop_ids.join(", ")}>{r.app_names.join(", ")}</div>
            {:else if r.id !== r.name}
              <div class="st-sub st-mono ellipsis">{r.id}</div>
            {/if}
          </div>
          <span class="st-mono st-dim version">{r.version}</span>
          <span class="st-dim num size">{formatBytes(r.size)}</span>
          <span class="chev" class:open={expanded}><Icon name="chevron" size={16} /></span>
        </div>
        {#if expanded}
          <div class="st-block panel">
            <div class="panel-head">
              <div class="st-main">
                <div><strong>{r.name}</strong> <span class="st-mono st-dim">{r.id}</span></div>
                {#if r.desktop_ids.length}
                  <div class="st-sub">Launcher entries: {r.desktop_ids.join(", ")}</div>
                {/if}
                <div class="st-sub st-mono">{removeCommand(r)}</div>
              </div>
              <button
                class="st-btn danger"
                disabled={removing || leftoversLoading}
                onclick={(e) => {
                  e.stopPropagation();
                  remove(r);
                }}
              >
                {removing ? "Removing…" : "Remove"}
              </button>
            </div>

            <div class="sub-title">Leftovers in your home folder</div>
            {#if leftoversLoading}
              <p class="st-sub">Scanning ~/.config, ~/.local, ~/.cache, ~/.var/app…</p>
            {:else if leftoversError}
              <p class="st-sub st-danger">{leftoversError}</p>
            {:else if leftovers.length === 0}
              <p class="st-sub">Nothing found that matches this package's name.</p>
            {:else}
              <p class="st-sub">
                Matched by name, so check each one. Cache is ticked by default; config and data
                are not, in case you reinstall later. Ticked paths are moved to the trash after
                the package is removed.
              </p>
              {@render leftoverList(leftovers, ticked)}
              <p class="st-sub">
                {tickedPaths.length} of {leftovers.length} selected · {formatBytes(tickedSize)}
              </p>
            {/if}
          </div>
        {/if}
      {/each}
    {/if}
  </div>

  {#if removeError}
    <div class="st-card log error-box">
      <div class="st-card-title st-danger">Removal failed</div>
      <pre>{removeError}</pre>
    </div>
  {/if}
  {#if removeLog}
    <div class="st-card log">
      <div class="st-card-title">Removed</div>
      <pre>{removeLog}</pre>
    </div>
  {/if}

  <!-- ── Find on pacman ─────────────────────────────────────────────── -->
  <section class="find" bind:this={findSection}>
    <div class="st-section">Find on pacman</div>
    <p class="st-lead find-lead">
      Apps installed as Flatpak, AppImage or by hand have poor icon support. Search the sync
      repos for a native package, remove the other copy above, and install this one so custom
      icons and dock matching stick.
    </p>
    <form
      class="toolbar"
      onsubmit={(e) => {
        e.preventDefault();
        find();
      }}
    >
      <input class="st-input search" type="text" placeholder="Package or app name…" bind:value={findTerm} />
      <button class="st-btn primary" type="submit" disabled={finding || !findTerm.trim()}>
        {finding ? "Searching…" : "Search repos"}
      </button>
    </form>

    {#if findError}
      <p class="st-note st-danger">{findError}</p>
    {/if}

    {#if hits}
      <div class="st-card">
        {#if hits.length === 0}
          <div class="st-block st-dim">No package in the sync repos matches “{findTerm}”.</div>
        {:else}
          {#each hits as h (h.name)}
            <div class="st-row">
              <div class="st-main">
                <div class="st-title name-line">
                  <span class="st-mono name">{h.name}</span>
                  <span class="st-mono st-dim">{h.version}</span>
                </div>
                <div class="st-sub">{h.description}</div>
              </div>
              {#if h.installed}
                <span class="badge ok">installed</span>
              {:else}
                <button class="st-btn primary" disabled={installing !== null} onclick={() => install(h)}>
                  {installing === h.name ? "Installing…" : "Install with pacman"}
                </button>
              {/if}
            </div>
          {/each}
        {/if}
      </div>
    {/if}

    {#if installError}
      <div class="st-card log error-box">
        <div class="st-card-title st-danger">Install failed</div>
        <pre>{installError}</pre>
      </div>
    {/if}
    {#if installLog}
      <div class="st-card log">
        <div class="st-card-title">Installed</div>
        <pre>{installLog}</pre>
      </div>
    {/if}
  </section>
</div>

<style>
  .head {
    display: flex;
    align-items: center;
    gap: 1rem;
  }
  .head .st-main {
    flex: 1;
    min-width: 0;
  }
  .head .st-sub {
    margin-top: 0.2rem;
  }

  /* Toolbars */
  .toolbar {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
  }
  .toolbar .st-input.search {
    flex: 1;
    width: auto;
    min-width: 12rem;
  }
  .toggle {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.85rem;
    cursor: pointer;
  }
  .st-switch.small {
    width: 38px;
    height: 22px;
  }
  .st-switch.small span::before {
    width: 18px;
    height: 18px;
  }
  .st-switch.small input:checked + span::before {
    transform: translateX(16px);
  }
  .count {
    font-size: 0.85rem;
    white-space: nowrap;
  }

  /* Rows */
  .clickable {
    cursor: pointer;
    margin: 0 -1.25rem;
    padding-left: 1.25rem;
    padding-right: 1.25rem;
  }
  .clickable:hover {
    background: var(--surface-hover);
  }
  .clickable.selected {
    background: var(--surface-active);
  }
  .clickable:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .name-line {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }
  .name {
    font-weight: 500;
  }
  .ellipsis {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .version {
    max-width: 10rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .num {
    text-align: right;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
    font-size: 0.85rem;
  }
  .size {
    min-width: 5.5rem;
  }
  .chev {
    display: inline-flex;
    color: var(--text-dim);
    transition: transform 0.15s;
  }
  .chev.open {
    transform: rotate(90deg);
  }

  .badge {
    font-size: 0.72rem;
    font-weight: 600;
    line-height: 1;
    padding: 0.25rem 0.5rem;
    border-radius: 999px;
    background: var(--surface-active);
    color: var(--text-dim);
    white-space: nowrap;
  }
  .badge.ok {
    background: color-mix(in srgb, var(--ok) 18%, transparent);
    color: var(--ok);
  }

  /* Detail panel */
  .panel {
    border-left: 3px solid var(--accent);
    padding-left: 0.9rem;
  }
  .panel-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 1rem;
  }
  .panel-head .st-main {
    flex: 1;
    min-width: 0;
  }
  .sub-title {
    font-size: 0.9rem;
    font-weight: 600;
    margin: 0.9rem 0 0.2rem;
  }
  .st-block > .sub-title:first-child {
    margin-top: 0;
  }
  .panel p,
  .st-block p {
    margin: 0.3rem 0;
  }

  .leftovers {
    list-style: none;
    padding: 0;
    margin: 0.3rem 0;
  }
  .leftovers li {
    padding: 0.25rem 0;
  }
  .leftovers label {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    cursor: pointer;
  }
  .leftovers .path {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .path {
    word-break: break-all;
  }

  .kind {
    font-size: 0.72rem;
    font-weight: 600;
    text-transform: uppercase;
    padding: 0.1rem 0.45rem;
    border-radius: 999px;
    background: var(--surface-active);
    min-width: 3.6rem;
    text-align: center;
  }
  .kind.cache,
  .kind.launcher {
    color: var(--ok);
  }
  .kind.config,
  .kind.data {
    color: var(--warn);
  }

  /* Logs */
  .log pre {
    margin: 0 0 0.8rem;
    white-space: pre-wrap;
    word-break: break-all;
    font-size: 0.78rem;
    max-height: 320px;
    overflow: auto;
  }
  .error-box {
    border-color: var(--danger);
  }

  .find {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    margin-top: 0.5rem;
  }
  .find-lead {
    margin-top: 0;
  }
</style>
