<script lang="ts">
  import { onMount } from "svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import Icon from "$lib/components/popover/Icon.svelte";
  import { iconSrc } from "$lib/utilities/iconSrc";
  import {
    fmtCpu,
    fmtMem,
    INTERVALS,
    processes,
    PROCESSES_ID,
    type Proc,
  } from "$lib/stores/mod_processes.svelte";
  import "$lib/components/settings/settings.css";

  type SortKey = "name" | "cpu" | "mem" | "pid";

  let query = $state("");
  let sortKey = $state<SortKey>("cpu");
  let sortDesc = $state(true);
  /** pid whose "⋯" menu is open. */
  let menuPid = $state<number | null>(null);

  const status = $derived(modules.byId(PROCESSES_ID));
  const running = $derived(status?.running ?? false);
  const saving = $derived(modules.busyId === PROCESSES_ID);
  const all = $derived(processes.value ?? []);
  const grouped = $derived(processes.settings.group_related);

  const filtered = $derived.by(() => {
    const q = query.trim().toLowerCase();
    const list = q
      ? all.filter(
          (p) =>
            p.name.toLowerCase().includes(q) ||
            (p.exe ?? "").toLowerCase().includes(q) ||
            String(p.pid) === q,
        )
      : all.slice();
    const dir = sortDesc ? -1 : 1;
    list.sort((a, b) => {
      let c = 0;
      switch (sortKey) {
        case "name":
          c = a.name.localeCompare(b.name, undefined, { sensitivity: "base" });
          break;
        case "cpu":
          c = a.cpu_percent - b.cpu_percent;
          break;
        case "mem":
          c = a.mem_bytes - b.mem_bytes;
          break;
        case "pid":
          c = a.pid - b.pid;
          break;
      }
      return c !== 0 ? c * dir : a.pid - b.pid;
    });
    return list;
  });

  function sortBy(key: SortKey) {
    if (sortKey === key) sortDesc = !sortDesc;
    else {
      sortKey = key;
      sortDesc = key === "cpu" || key === "mem";
    }
  }

  function arrow(key: SortKey) {
    return sortKey === key ? (sortDesc ? " ▾" : " ▴") : "";
  }

  async function setGroup(v: boolean) {
    processes.settings = { ...processes.settings, group_related: v };
    await modules.setSettings(PROCESSES_ID, $state.snapshot(processes.settings));
    await processes.refresh();
  }

  async function setInterval_(secs: number) {
    processes.settings = { ...processes.settings, interval_secs: secs };
    await modules.setSettings(PROCESSES_ID, $state.snapshot(processes.settings));
  }

  function killTooltip(p: Proc) {
    return p.user_owned ? "Stop (SIGTERM)" : "Owned by another user; Prism only stops your own processes";
  }

  async function kill(p: Proc, force: boolean, group: boolean) {
    menuPid = null;
    if (!p.user_owned) return;
    const what = force ? "Force kill (SIGKILL)" : "Stop (SIGTERM)";
    const scope = group && p.children > 0 ? ` and its ${p.children} grouped ${p.children === 1 ? "process" : "processes"}` : "";
    const ok = confirm(
      `${what} ${p.name} (pid ${p.pid})${scope}?` + (force ? "\n\nThe process gets no chance to clean up." : ""),
    );
    if (!ok) return;
    await processes.kill(p.pid, force, group);
  }

  async function copyPid(p: Proc) {
    menuPid = null;
    try {
      await navigator.clipboard.writeText(String(p.pid));
    } catch {
      /* clipboard unavailable in this webview; nothing to do */
    }
  }

  function toggleMenu(e: MouseEvent, pid: number) {
    e.stopPropagation();
    menuPid = menuPid === pid ? null : pid;
  }

  onMount(() => {
    if (!modules.value) modules.load();
    processes.loadSettings().then(() => processes.load());
  });

  // Auto-refresh at the configured interval while the page is open; the
  // effect re-runs (and clears the old timer) when the interval changes.
  $effect(() => {
    const ms = Math.max(1, processes.settings.interval_secs) * 1000;
    const timer = setInterval(() => {
      // Skip a tick while a kill or a menu is open so rows don't jump.
      if (processes.busyPid === null && menuPid === null && !document.hidden) processes.load();
    }, ms);
    return () => clearInterval(timer);
  });
</script>

<svelte:window onclick={() => (menuPid = null)} />

<div class="st-page">
  <h1 class="st-h1">Processes</h1>
  <p class="st-lead">
    Everything running on this machine with its CPU and memory. You can stop processes you own;
    root's and other users' are shown but locked.
  </p>

  {#if status && !status.enabled}
    <p class="st-note">The module is off, so the list is not updating. Turn it on from the Modules page.</p>
  {:else if status && status.enabled && !running}
    <p class="st-note">The sampler is not running{status.error ? `: ${status.error}` : "."}</p>
  {/if}

  <div class="st-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Group related processes</div>
        <div class="st-sub">Groups helper processes under the app responsible for them.</div>
      </div>
      <label class="st-switch">
        <input
          type="checkbox"
          checked={grouped}
          disabled={saving}
          onchange={(e) => setGroup(e.currentTarget.checked)}
        />
        <span></span>
      </label>
    </div>
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Update every</div>
      </div>
      <div class="st-seg">
        {#each INTERVALS as s (s)}
          <button
            class:active={processes.settings.interval_secs === s}
            disabled={saving}
            onclick={() => setInterval_(s)}
          >
            {s} s
          </button>
        {/each}
      </div>
    </div>
  </div>

  {#if processes.error}
    <p class="st-note st-danger">{processes.error}</p>
  {/if}

  <div class="toolbar">
    <span class="st-dim st-right">Processes: {all.length}</span>
    <button
      class="st-btn quiet icon"
      title="Refresh now"
      aria-label="Refresh now"
      disabled={processes.loading}
      onclick={() => processes.refresh()}
    >
      <Icon name="refresh" size={18} />
    </button>
  </div>

  <input class="st-input search" type="search" placeholder="Filter by name" bind:value={query} />

  <div class="st-card tablecard">
  <table>
    <thead>
      <tr>
        <th><button class="th" onclick={() => sortBy("name")}>Process{arrow("name")}</button></th>
        <th class="num"><button class="th" onclick={() => sortBy("cpu")}>CPU{arrow("cpu")}</button></th>
        <th class="num"><button class="th" onclick={() => sortBy("mem")}>Memory{arrow("mem")}</button></th>
        <th class="num"><button class="th" onclick={() => sortBy("pid")}>PID{arrow("pid")}</button></th>
        <th></th>
      </tr>
    </thead>
    <tbody>
      {#each filtered as p (p.pid)}
        {@const busy = processes.busyPid === p.pid}
        {@const src = iconSrc(p.icon_path)}
        <tr class:locked={!p.user_owned}>
          <td class="proc">
            <div class="who">
              {#if src}
                <img class="app" src={src} alt="" width="24" height="24" />
              {:else}
                <span class="app letter">{(p.name[0] ?? "?").toUpperCase()}</span>
              {/if}
              <div class="text">
                <div class="line">
                  <span class="name">{p.name}</span>
                  {#if p.children > 0}
                    <span class="st-dim count">Processes: {p.children + 1}</span>
                  {/if}
                </div>
                <div class="st-mono st-dim path" title={p.exe ?? ""}>{p.cmd_short}</div>
              </div>
            </div>
          </td>
          <td class="num">{fmtCpu(p.cpu_percent)}</td>
          <td class="num">{fmtMem(p.mem_bytes)}</td>
          <td class="num st-mono">{p.pid}</td>
          <td class="actions">
            <button
              class="st-btn danger small"
              disabled={!p.user_owned || busy}
              title={killTooltip(p)}
              onclick={() => kill(p, false, false)}
            >
              Kill
            </button>
            <span class="more">
              <button
                class="st-btn quiet icon small"
                title="More"
                aria-label="More actions for {p.name}"
                aria-expanded={menuPid === p.pid}
                disabled={busy}
                onclick={(e) => toggleMenu(e, p.pid)}
              >
                ⋯
              </button>
              {#if menuPid === p.pid}
                <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
                <div class="menu" role="menu" tabindex="-1" onclick={(e) => e.stopPropagation()}>
                  <button role="menuitem" disabled={!p.user_owned} onclick={() => kill(p, true, false)}>
                    Force kill
                  </button>
                  {#if p.children > 0}
                    <button role="menuitem" disabled={!p.user_owned} onclick={() => kill(p, false, true)}>
                      Kill group ({p.children + 1})
                    </button>
                  {/if}
                  <button role="menuitem" onclick={() => copyPid(p)}>Copy PID</button>
                </div>
              {/if}
            </span>
          </td>
        </tr>
      {/each}
      {#if filtered.length === 0}
        <tr>
          <td colspan="5" class="st-dim empty">
            {#if processes.value === null}
              {processes.loading ? "Sampling…" : "No data yet."}
            {:else if all.length === 0}
              No processes reported yet; the sampler needs a moment after start.
            {:else}
              No processes match the filter.
            {/if}
          </td>
        </tr>
      {/if}
    </tbody>
  </table>
  </div>
</div>

<style>
  .toolbar {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin-top: 0.25rem;
    font-size: 0.9rem;
  }

  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.9rem;
  }

  th {
    text-align: left;
    padding: 0.3rem 0.6rem;
    border-bottom: 1px solid var(--border);
  }

  .th {
    font: inherit;
    font-size: 0.8rem;
    font-weight: 600;
    color: var(--text-dim);
    background: none;
    border: none;
    padding: 0;
    cursor: pointer;
    white-space: nowrap;
  }

  .th:hover {
    color: var(--text);
  }

  td {
    padding: 0.4rem 0.6rem;
    border-bottom: 1px solid var(--border);
    vertical-align: middle;
  }

  tr:hover td {
    background: var(--surface-hover);
  }

  tr.locked .name {
    color: var(--text-dim);
  }

  .num {
    text-align: right;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }

  .proc {
    min-width: 0;
  }

  .who {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    min-width: 0;
  }

  .app {
    width: 24px;
    height: 24px;
    flex-shrink: 0;
    border-radius: 6px;
    object-fit: contain;
  }

  .app.letter {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-size: 0.75rem;
    font-weight: 700;
    background: color-mix(in srgb, var(--accent) 18%, transparent);
    color: var(--accent);
  }

  .text {
    min-width: 0;
  }

  .line {
    display: flex;
    align-items: baseline;
    gap: 0.5rem;
    min-width: 0;
  }

  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .count {
    font-size: 0.8rem;
    white-space: nowrap;
  }

  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 420px;
  }

  .actions {
    white-space: nowrap;
    text-align: right;
  }

  .st-btn.small {
    font-size: 0.8rem;
    padding: 0.25rem 0.6rem;
  }

  .st-btn.icon.small {
    padding: 0.25rem 0.45rem;
    line-height: 1;
    font-size: 1rem;
  }

  .more {
    position: relative;
    display: inline-block;
    margin-left: 0.3rem;
  }

  .menu {
    position: absolute;
    right: 0;
    top: calc(100% + 4px);
    z-index: 5;
    min-width: 9rem;
    display: flex;
    flex-direction: column;
    padding: 0.3rem;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--surface);
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.25);
    text-align: left;
  }

  .menu button {
    font: inherit;
    font-size: 0.85rem;
    text-align: left;
    padding: 0.4rem 0.6rem;
    border: none;
    border-radius: 7px;
    background: none;
    color: var(--text);
    cursor: pointer;
  }

  .menu button:hover:not(:disabled) {
    background: var(--surface-hover);
  }

  .menu button:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .empty {
    text-align: center;
    padding: 1.5rem;
  }
</style>
