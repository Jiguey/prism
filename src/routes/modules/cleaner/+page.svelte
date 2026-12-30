<script lang="ts">
  import "$lib/components/settings/settings.css";
  import { cleaner, formatBytes, type CleanerDirEntry } from "$lib/stores/mod_cleaner.svelte";
  import { SvelteSet } from "svelte/reactivity";

  let keep = $state(2);
  let journalMaxMb = $state(200);
  let selectedCache = new SvelteSet<string>();
  let selectedLeftovers = new SvelteSet<string>();

  const scan = $derived(cleaner.scan);
  const busy = $derived(cleaner.busy !== null || cleaner.scanning);

  function scannedAt() {
    if (!scan) return "";
    return new Date(scan.scanned_at * 1000).toLocaleString();
  }

  // Drop selections that no longer exist after a rescan.
  $effect(() => {
    const cachePaths = new Set((scan?.user_cache ?? []).map((e) => e.path));
    for (const p of selectedCache) if (!cachePaths.has(p)) selectedCache.delete(p);
    const leftoverPaths = new Set((scan?.leftovers ?? []).map((e) => e.path));
    for (const p of selectedLeftovers) if (!leftoverPaths.has(p)) selectedLeftovers.delete(p);
  });

  function toggle(set: SvelteSet<string>, path: string, on: boolean) {
    if (on) set.add(path);
    else set.delete(path);
  }

  function toggleAll(set: SvelteSet<string>, entries: CleanerDirEntry[], on: boolean) {
    if (on) for (const e of entries) set.add(e.path);
    else set.clear();
  }

  function selectedBytes(set: SvelteSet<string>, entries: CleanerDirEntry[]) {
    return entries.filter((e) => set.has(e.path)).reduce((n, e) => n + e.bytes, 0);
  }

  const cacheSelectedBytes = $derived(selectedBytes(selectedCache, scan?.user_cache ?? []));
  const leftoverSelectedBytes = $derived(selectedBytes(selectedLeftovers, scan?.leftovers ?? []));

  async function cleanCache() {
    if (!scan) return;
    const k = Math.max(0, Math.floor(keep));
    const what = scan.paccache_available
      ? `Run \`paccache -rk${k}\` as root: delete every cached package version except the ${k} newest of each package.`
      : `\`paccache\` is not installed (package pacman-contrib), so this runs \`pacman -Sc --noconfirm\` as root: delete every cached package that is NOT currently installed, and all unused sync databases.`;
    if (
      !confirm(
        `${what}\n\nCurrent cache size: ${formatBytes(scan.pacman_cache_bytes)}.\nA pkexec (polkit) password prompt will appear.`,
      )
    )
      return;
    await cleaner.cleanPacmanCache(k);
  }

  async function removeOrphans() {
    if (!scan || scan.orphans.length === 0) return;
    const list = scan.orphans.join(", ");
    if (
      !confirm(
        `Run \`pacman -Rns --noconfirm\` as root on the ${scan.orphans.length} orphaned package(s) below. ` +
          `This removes them together with their now-unneeded dependencies and config files, without further prompts. ` +
          `The orphan list is re-queried right before removal.\n\n${list}\n\nA pkexec (polkit) password prompt will appear.`,
      )
    )
      return;
    await cleaner.removeOrphans();
  }

  async function vacuumJournal() {
    if (!scan) return;
    const mb = Math.max(1, Math.floor(journalMaxMb));
    if (
      !confirm(
        `Run \`journalctl --vacuum-size=${mb}M\` as root: delete the oldest archived journal files until the journal is at most ${mb} MB. ` +
          `Active journal files are never touched.\n\nCurrent size: ${formatBytes(scan.journal_bytes)}.\nA pkexec (polkit) password prompt will appear.`,
      )
    )
      return;
    await cleaner.vacuumJournal(mb);
  }

  async function trash(set: SvelteSet<string>, entries: CleanerDirEntry[], label: string) {
    const paths = entries.filter((e) => set.has(e.path)).map((e) => e.path);
    if (paths.length === 0) return;
    const total = selectedBytes(set, entries);
    const names = paths.slice(0, 12).join("\n") + (paths.length > 12 ? `\n… and ${paths.length - 12} more` : "");
    if (
      !confirm(
        `Move ${paths.length} ${label} entr${paths.length === 1 ? "y" : "ies"} (${formatBytes(total)}) to the trash. ` +
          `Uses \`gio trash\`, so they can be restored from the Trash until it is emptied (if \`gio\` is missing they are deleted outright). ` +
          `No password is needed; only paths inside ~/.cache, ~/.config and ~/.local/share are accepted.\n\n${names}`,
      )
    )
      return;
    const ok = await cleaner.trashPaths(paths);
    if (ok) set.clear();
  }
</script>

<div class="st-page">
  <h1>Cleaner</h1>
  <p class="st-lead">
    Reclaim disk space from the pacman package cache, orphaned packages, old journal logs, your
    user cache and config or data directories that no installed app seems to own. Scanning is
    read-only; every action asks for confirmation and system-level steps go through a pkexec
    prompt.
  </p>

  <div class="toolbar">
    <button class="st-btn primary" disabled={busy} onclick={() => cleaner.runScan()}>
      {cleaner.scanning ? "Scanning…" : scan ? "Rescan" : "Scan"}
    </button>
    {#if cleaner.scanning}
      <span class="dim">Reading package cache, orphans, journal size and your home directories…</span>
    {:else if scan}
      <span class="dim">
        Last scan {scannedAt()} · about <strong>{formatBytes(cleaner.reclaimable)}</strong> reclaimable
      </span>
    {/if}
  </div>

  {#if cleaner.error}
    <p class="error">{cleaner.error}</p>
  {/if}

  {#if scan}
    <!-- Package cache -->
    <section>
      <div class="head">
        <div>
          <h2>Package cache</h2>
          <div class="sub">
            /var/cache/pacman/pkg · <strong>{formatBytes(scan.pacman_cache_bytes)}</strong>
          </div>
        </div>
        <div class="controls">
          {#if scan.paccache_available}
            <label>
              Keep
              <input type="number" min="0" max="20" bind:value={keep} disabled={busy} />
              versions
            </label>
          {/if}
          <button class="st-btn danger" disabled={busy || scan.pacman_cache_bytes === 0} onclick={cleanCache}>
            {cleaner.busy === "Clean package cache" ? "Cleaning…" : "Clean"}
          </button>
        </div>
      </div>
      <p class="hint">
        {#if scan.paccache_available}
          {scan.pacman_cache_keep_hint}.
        {:else}
          <code>paccache</code> (from <code>pacman-contrib</code>) is not installed, so Clean runs
          <code>pacman -Sc</code>, which removes every cached package that is not currently installed.
          Install <code>pacman-contrib</code> to keep a few old versions for downgrades instead.
        {/if}
      </p>
    </section>

    <!-- Orphans -->
    <section>
      <div class="head">
        <div>
          <h2>Orphaned packages</h2>
          <div class="sub">
            Installed as dependencies, no longer required by anything · <strong>{scan.orphans.length}</strong>
          </div>
        </div>
        <div class="controls">
          <button class="st-btn danger" disabled={busy || scan.orphans.length === 0} onclick={removeOrphans}>
            {cleaner.busy === "Remove orphans" ? "Removing…" : "Remove all"}
          </button>
        </div>
      </div>
      {#if scan.orphans.length}
        <ul class="chips">
          {#each scan.orphans as o (o)}
            <li>{o}</li>
          {/each}
        </ul>
      {:else}
        <p class="hint">No orphans.</p>
      {/if}
    </section>

    <!-- Journal -->
    <section>
      <div class="head">
        <div>
          <h2>System journal</h2>
          <div class="sub">
            journald logs · <strong>{formatBytes(scan.journal_bytes)}</strong>
            {#if scan.journal_bytes === 0}
              <span class="dim">(unreadable or empty; reading the system journal may need the
                <code>systemd-journal</code> group)</span>
            {/if}
          </div>
        </div>
        <div class="controls">
          <label>
            Keep at most
            <input type="number" min="1" step="50" bind:value={journalMaxMb} disabled={busy} />
            MB
          </label>
          <button class="st-btn danger" disabled={busy} onclick={vacuumJournal}>
            {cleaner.busy === "Vacuum journal" ? "Vacuuming…" : "Vacuum"}
          </button>
        </div>
      </div>
      <p class="hint">Deletes the oldest archived journal files until the total is under the limit.</p>
    </section>

    <!-- User cache -->
    <section>
      <div class="head">
        <div>
          <h2>User cache</h2>
          <div class="sub">
            ~/.cache · <strong>{formatBytes(scan.user_cache_total)}</strong> total, largest
            {scan.user_cache.length} shown
          </div>
        </div>
        <div class="controls">
          <label class="check">
            <input
              type="checkbox"
              disabled={busy || scan.user_cache.length === 0}
              checked={scan.user_cache.length > 0 && selectedCache.size === scan.user_cache.length}
              indeterminate={selectedCache.size > 0 && selectedCache.size < scan.user_cache.length}
              onchange={(e) => toggleAll(selectedCache, scan.user_cache, e.currentTarget.checked)}
            />
            Select all
          </label>
          <button
            class="st-btn danger"
            disabled={busy || selectedCache.size === 0}
            onclick={() => trash(selectedCache, scan.user_cache, "cache")}
          >
            {cleaner.busy === "Trash selected" ? "Trashing…" : `Trash selected (${formatBytes(cacheSelectedBytes)})`}
          </button>
        </div>
      </div>
      <p class="hint">
        Apps rebuild their cache on next launch; trashing may make the first start slower and sign
        you out of some web apps.
      </p>
      {#if scan.user_cache.length}
        <ul class="list">
          {#each scan.user_cache as e (e.path)}
            <li>
              <label>
                <input
                  type="checkbox"
                  disabled={busy}
                  checked={selectedCache.has(e.path)}
                  onchange={(ev) => toggle(selectedCache, e.path, ev.currentTarget.checked)}
                />
                <span class="name" title={e.path}>{e.name}</span>
                <span class="size">{formatBytes(e.bytes)}</span>
              </label>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="hint">Cache directory is empty.</p>
      {/if}
    </section>

    <!-- Leftovers -->
    <section>
      <div class="head">
        <div>
          <h2>Possibly unused config and data</h2>
          <div class="sub">
            ~/.config and ~/.local/share directories no installed package or launcher matches ·
            <strong>{scan.leftovers.length}</strong>
          </div>
        </div>
        <div class="controls">
          <label class="check">
            <input
              type="checkbox"
              disabled={busy || scan.leftovers.length === 0}
              checked={scan.leftovers.length > 0 && selectedLeftovers.size === scan.leftovers.length}
              indeterminate={selectedLeftovers.size > 0 && selectedLeftovers.size < scan.leftovers.length}
              onchange={(e) => toggleAll(selectedLeftovers, scan.leftovers, e.currentTarget.checked)}
            />
            Select all
          </label>
          <button
            class="st-btn danger"
            disabled={busy || selectedLeftovers.size === 0}
            onclick={() => trash(selectedLeftovers, scan.leftovers, "config/data")}
          >
            {cleaner.busy === "Trash selected"
              ? "Trashing…"
              : `Trash selected (${formatBytes(leftoverSelectedBytes)})`}
          </button>
        </div>
      </div>
      <p class="hint warn">
        This is a name-matching heuristic, not proof: tools installed by hand, scripts, Flatpak
        data and apps with unusual package names show up here too. Check each entry before
        trashing; entries go to the Trash so they can be restored.
      </p>
      {#if scan.leftovers.length}
        <ul class="list">
          {#each scan.leftovers as e (e.path)}
            <li>
              <label>
                <input
                  type="checkbox"
                  disabled={busy}
                  checked={selectedLeftovers.has(e.path)}
                  onchange={(ev) => toggle(selectedLeftovers, e.path, ev.currentTarget.checked)}
                />
                <span class="name" title={e.hint ?? e.path}>{e.name}</span>
                <span class="kind">{e.kind}</span>
                <span class="path">{e.path}</span>
                <span class="size">{formatBytes(e.bytes)}</span>
              </label>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="hint">Nothing stood out.</p>
      {/if}
    </section>
  {:else if !cleaner.scanning}
    <p class="dim">Press Scan to see what can be reclaimed. Nothing is changed until you confirm an action.</p>
  {/if}

  {#if cleaner.log}
    <section>
      <div class="head">
        <h2>Log</h2>
        <div class="controls">
          <button class="st-btn" onclick={() => cleaner.clearLog()}>Clear</button>
        </div>
      </div>
      <pre class="log">{cleaner.log}</pre>
    </section>
  {/if}
</div>

<style>
  .dim {
    color: var(--text-dim);
    font-size: 0.9rem;
  }
  .error {
    color: var(--danger);
  }
  .head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 1rem;
    flex-wrap: wrap;
  }
  h2 {
    margin: 0;
    font-size: 1rem;
  }
  .sub {
    font-size: 0.85rem;
    color: var(--text-dim);
    margin-top: 0.15rem;
  }
  .controls {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
  }
  .controls label {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    font-size: 0.85rem;
  }
  input[type="number"] {
    width: 4.5rem;
    padding: 0.35rem 0.5rem;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--surface-active);
    color: inherit;
    font: inherit;
    font-size: 0.85rem;
  }
  .hint {
    font-size: 0.82rem;
    color: var(--text-dim);
    margin: 0.6rem 0 0;
  }
  .hint.warn {
    color: var(--warn);
  }
  code {
    font-size: 0.8em;
    padding: 0.05rem 0.3rem;
    border-radius: 4px;
    background: var(--surface-active);
  }
  .chips {
    list-style: none;
    padding: 0;
    margin: 0.6rem 0 0;
    display: flex;
    flex-wrap: wrap;
    gap: 0.3rem;
  }
  .chips li {
    font-family: monospace;
    font-size: 0.78rem;
    padding: 0.1rem 0.5rem;
    border-radius: 999px;
    background: var(--surface-active);
  }
  .list {
    list-style: none;
    padding: 0;
    margin: 0.6rem 0 0;
    max-height: 360px;
    overflow: auto;
    border-top: 1px solid var(--border);
  }
  .list li label {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.35rem 0.4rem;
    border-bottom: 1px solid var(--border);
    font-size: 0.88rem;
    cursor: pointer;
  }
  .list li label:hover {
    background: var(--surface-hover);
  }
  .list .name {
    font-weight: 500;
  }
  .list .kind {
    font-size: 0.72rem;
    padding: 0.05rem 0.45rem;
    border-radius: 999px;
    background: var(--surface-active);
    color: var(--text-dim);
  }
  .list .path {
    font-family: monospace;
    font-size: 0.75rem;
    color: var(--text-dim);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex: 1;
    min-width: 0;
  }
  .list .size {
    margin-left: auto;
    font-variant-numeric: tabular-nums;
    font-size: 0.82rem;
    color: var(--text-dim);
    white-space: nowrap;
  }
  .log {
    margin: 0.6rem 0 0;
    padding: 0.7rem 0.8rem;
    border-radius: 8px;
    background: var(--surface-active);
    font-family: monospace;
    font-size: 0.78rem;
    white-space: pre-wrap;
    word-break: break-word;
    max-height: 280px;
    overflow: auto;
  }
  section {
    background: var(--surface);
    border-radius: 10px;
    padding: 0.7rem 0.9rem;
  }
  .toolbar {
    display: flex;
    align-items: center;
    gap: 0.8rem;
    flex-wrap: wrap;
  }
</style>
