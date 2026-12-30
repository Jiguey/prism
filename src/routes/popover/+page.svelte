<script lang="ts">
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { invoke } from "@tauri-apps/api/core";
  import { modules } from "$lib/stores/modules.svelte";
  import type { ModuleStatus, PopoverEntry, PopoverPrefs } from "$lib/types/modules";
  import { POPOVER_WIDGETS } from "$lib/components/popover/registry";
  import { buildTabs, orderAfterTabMove, UTILITIES_TAB } from "$lib/components/popover/layout";
  import Icon from "$lib/components/popover/Icon.svelte";
  import TabBar from "$lib/components/popover/TabBar.svelte";
  import { ICONS_PER_ROW } from "$lib/components/popover/layout";
  import "$lib/components/popover/popover.css";

  const LAST_TAB_KEY = "prism.popover.tab";

  let entries = $state<PopoverEntry[]>([]);
  let prefs = $state<PopoverPrefs>({ order: [], hidden: [], tray_icon: null, square_corners: false, pinned: [], unpinned: [], two_rows: false });
  let error = $state<string | null>(null);
  let tab = $state<string | null>(null);
  /** Module drilled into from the Utilities list. */
  let drill = $state<string | null>(null);
  let menu = $state(page.url.searchParams.get("menu") === "1");
  let timer: ReturnType<typeof setInterval> | null = null;

  const installed = $derived(modules.installed);
  const byId = $derived(new Map(installed.map((m) => [m.manifest.id, m])));
  const stateOf = $derived(new Map(entries.map((e) => [e.id, e])));
  const tabs = $derived(
    buildTabs(
      installed.map((m) => m.manifest.id),
      Object.fromEntries(installed.map((m) => [m.manifest.id, m.manifest.name])),
      prefs,
    ),
  );
  const current = $derived(tabs.find((t) => t.id === tab) ?? tabs[0] ?? null);
  /** The module whose card is showing: the dedicated module, or the drilled utility. */
  const shown = $derived.by<ModuleStatus | null>(() => {
    if (!current) return null;
    if (current.id === UTILITIES_TAB) return drill ? (byId.get(drill) ?? null) : null;
    return byId.get(current.modules[0]) ?? null;
  });

  async function refresh() {
    try {
      entries = await invoke<PopoverEntry[]>("popover_snapshot");
      error = null;
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function loadPrefs() {
    try {
      prefs = await invoke<PopoverPrefs>("get_popover_prefs");
    } catch {
      /* keep defaults */
    }
  }

  /** Drag an icon in the bar: the new order is saved, so Settings shows the same one. */
  async function reorder(from: string, to: string) {
    const order = orderAfterTabMove(tabs, from, to, prefs.order);
    if (order === prefs.order) return;
    const next = { ...prefs, order };
    prefs = next;
    try {
      await invoke("set_popover_prefs", { prefs: next });
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  function select(id: string) {
    tab = id;
    drill = null;
    try {
      localStorage.setItem(LAST_TAB_KEY, id);
    } catch {
      /* ignore */
    }
  }
  function openSettings(route?: string) {
    invoke("open_main_window", { route: route ?? "/modules" });
  }
  function close() {
    invoke("popover_hide");
  }
  function quit() {
    if (confirm("Quit Prism? Background modules stop until you open it again.")) invoke("quit_app");
  }
  function routeOf(m: ModuleStatus) {
    return `/modules/${m.manifest.route}`;
  }
  function statusOf(m: ModuleStatus) {
    if (!m.enabled) return "Off";
    if (m.manifest.background) return m.running ? "Running" : "Enabled, not running";
    return "On";
  }
  function hasWidget(m: ModuleStatus) {
    return !!m.manifest.popover && m.manifest.popover.component in POPOVER_WIDGETS;
  }
  function rowClick(m: ModuleStatus) {
    if (hasWidget(m) && m.enabled) drill = m.manifest.id;
    else openSettings(routeOf(m));
  }
  const sectionTitle = $derived(shown ? shown.manifest.name : (current?.label ?? ""));
  const sectionRoute = $derived(shown ? routeOf(shown) : "/modules");

  onMount(() => {
    // Tell Rust the page is up so it may safely destroy this window later
    // (closing mid-load crashes WebKit's web process). Wait for a paint.
    requestAnimationFrame(() => requestAnimationFrame(() => invoke("popover_ready")));
    try {
      tab = localStorage.getItem(LAST_TAB_KEY);
    } catch {
      /* ignore */
    }
    loadPrefs();
    refresh();
    modules.load();
    timer = setInterval(() => {
      if (!document.hidden) refresh();
    }, 2000);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (drill) drill = null;
        else close();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      if (timer) clearInterval(timer);
      window.removeEventListener("keydown", onKey);
    };
  });
</script>

<div class="popover">
  <header>
    <div class="logo" aria-label="Prism">
      <svg viewBox="0 0 64 64" width="44" height="44" aria-hidden="true">
        <defs>
          <linearGradient id="beam" x1="0" x2="1" y1="0" y2="0">
            <stop offset="0" stop-color="#ff5e5e" />
            <stop offset="0.25" stop-color="#ffc24d" />
            <stop offset="0.5" stop-color="#4de08a" />
            <stop offset="0.75" stop-color="#4fa3ff" />
            <stop offset="1" stop-color="#b56cff" />
          </linearGradient>
        </defs>
        <path d="M6 30h22" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" />
        <path d="M32 10 54 50H10z" fill="none" stroke="currentColor" stroke-width="2.8" stroke-linejoin="round" />
        <path d="M36 34 60 26M36 34l24-2M36 34l24 2M36 34l24 6M36 34l24 10" stroke="url(#beam)" stroke-width="2.2" stroke-linecap="round" />
      </svg>
    </div>
  </header>

  {#if menu}
    <nav class="menu">
      <button onclick={() => openSettings("/")}><Icon name="grid" size={16} /> Open Prism</button>
      <button onclick={() => openSettings("/modules")}><Icon name="sliders" size={16} /> Features…</button>
      <button onclick={() => openSettings("/apps")}><Icon name="grid" size={16} /> Apps…</button>
      <div class="menu-sep"></div>
      <button onclick={() => (menu = false)}><Icon name="chevron" size={16} /> Back to controls</button>
    </nav>
  {:else}
    {#if tabs.length}
      <div class="barwrap">
        <TabBar {tabs} activeId={current?.id ?? null} onselect={select} onreorder={reorder} maxPerRow={ICONS_PER_ROW} />
      </div>
    {/if}

    <div class="body">
      {#if error}<p class="error">{error}</p>{/if}

      {#if !current}
        <div class="pv-card empty">
          <p>No features installed yet.</p>
          <p class="pv-hint">Add Keep Awake, a timer, system stats, network, disks and more; each one gets a tab here.</p>
          <button class="pv-btn primary" onclick={() => openSettings("/modules")}>Browse features</button>
        </div>
      {:else}
        <div class="section-head">
          {#if drill}
            <button class="back" onclick={() => (drill = null)}><Icon name="back" size={16} /></button>
          {/if}
          <span class="pv-section-title">{sectionTitle}</span>
          <span class="spacer"></span>
          <button class="gear small" title="{sectionTitle} settings" onclick={() => openSettings(sectionRoute)}>
            <Icon name="sliders" size={18} />
          </button>
        </div>

        {#if current.id === UTILITIES_TAB && !drill}
          <!-- Utilities: a list of rows -->
          <div class="pv-card util-list">
            {#each current.modules as id (id)}
              {@const m = byId.get(id)}
              {#if m}
                <button class="util-row" onclick={() => rowClick(m)}>
                  <span class="util-ico"><Icon name={m.manifest.id} size={22} /></span>
                  <span class="util-main">
                    <span class="util-name">{m.manifest.name}</span>
                    {#if !m.enabled}<span class="util-sub">Off — tap to open settings</span>{/if}
                    {#if m.unavailable}<span class="util-sub warn">{m.unavailable}</span>{/if}
                  </span>
                  <span class="util-chev"><Icon name="chevron" size={16} /></span>
                </button>
              {/if}
            {/each}
          </div>
        {:else if shown}
          {@const entry = stateOf.get(shown.manifest.id)}
          {@const Widget = entry ? POPOVER_WIDGETS[entry.component] : null}
          {#if !shown.enabled}
            <div class="pv-card">
              <div class="pv-row">
                <div class="pv-grow">
                  <div>{shown.manifest.name} is off</div>
                  <div class="pv-sub">{shown.manifest.description}</div>
                </div>
                <label class="pv-switch">
                  <input type="checkbox" checked={false} disabled={modules.busyId === shown.manifest.id} onchange={() => modules.setEnabled(shown.manifest.id, true).then(refresh)} />
                  <span></span>
                </label>
              </div>
            </div>
          {:else if Widget && entry}
            <Widget state={entry.state} onchange={refresh} moduleId={entry.id} />
          {:else}
            <div class="pv-card">
              <div class="pv-row">
                <div class="pv-grow">
                  <div>{statusOf(shown)}</div>
                  <div class="pv-sub">{shown.manifest.description}</div>
                </div>
                <label class="pv-switch">
                  <input type="checkbox" checked={shown.enabled} disabled={modules.busyId === shown.manifest.id} onchange={(e) => modules.setEnabled(shown.manifest.id, e.currentTarget.checked).then(refresh)} />
                  <span></span>
                </label>
              </div>
              <div class="pv-divider"></div>
              <div class="pv-row">
                <button class="pv-btn" onclick={() => openSettings(routeOf(shown))}>Open {shown.manifest.name} <Icon name="external" size={14} /></button>
              </div>
            </div>
          {/if}
        {/if}
      {/if}
    </div>
  {/if}

  <footer>
    <button class="foot" onclick={() => openSettings("/")}><Icon name="settings" size={17} /> Settings</button>
    <button class="foot" onclick={quit}><Icon name="power" size={17} /> Quit</button>
  </footer>
</div>

<style>
  /* The window is transparent so the rounded panel below shows its corners. */
  :global(html),
  :global(body) {
    background: transparent !important;
  }
  .popover {
    --pv-card: rgba(255, 255, 255, 0.045);
    --pv-border: rgba(255, 255, 255, 0.09);
    --pv-chip: rgba(255, 255, 255, 0.08);
    --pv-chip-hover: rgba(255, 255, 255, 0.13);
    height: 100vh;
    display: flex;
    flex-direction: column;
    background: linear-gradient(180deg, #1b1f27 0%, #161920 100%);
    color: #ececf1;
    --text: #ececf1;
    --text-dim: #9a9fab;
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 16px;
    overflow: hidden;
    user-select: none;
    font-size: 0.9rem;
  }
  @media (prefers-color-scheme: light) {
    .popover {
      --pv-card: rgba(0, 0, 0, 0.035);
      --pv-border: rgba(0, 0, 0, 0.09);
      --pv-chip: rgba(0, 0, 0, 0.07);
      --pv-chip-hover: rgba(0, 0, 0, 0.11);
      background: linear-gradient(180deg, #f3f4f7 0%, #e9ebf0 100%);
      color: #1a1a1a;
      --text: #1a1a1a;
      --text-dim: #6b6f78;
      border-color: rgba(0, 0, 0, 0.1);
    }
  }

  header {
    display: flex;
    justify-content: center;
    align-items: center;
    padding: 0.7rem 0.6rem 0.2rem;
  }
  .logo {
    display: flex;
    justify-content: center;
    color: var(--text);
  }
  .gear,
  .back {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 2.2rem;
    height: 2.2rem;
    border-radius: 10px;
    border: none;
    background: none;
    color: var(--text-dim);
    cursor: pointer;
  }
  .gear:hover,
  .back:hover {
    background: var(--pv-chip);
    color: var(--text);
  }
  .gear.small,
  .back {
    width: 1.9rem;
    height: 1.9rem;
  }

  .barwrap {
    margin: 0.5rem 0.9rem 0;
  }

  .section-head {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    padding: 0.9rem 0.1rem 0.5rem;
  }
  .spacer {
    flex: 1;
  }

  .body {
    flex: 1;
    overflow-y: auto;
    padding: 0 0.9rem 0.6rem;
    scrollbar-width: thin;
  }

  /* Utilities list */
  .util-list {
    padding: 0.2rem 0.9rem;
  }
  .util-row {
    display: flex;
    align-items: center;
    gap: 0.8rem;
    width: 100%;
    padding: 0.8rem 0;
    font: inherit;
    font-size: 1rem;
    color: inherit;
    background: none;
    border: none;
    border-top: 1px solid var(--pv-border);
    cursor: pointer;
    text-align: left;
  }
  .util-row:first-child {
    border-top: none;
  }
  .util-ico {
    display: inline-flex;
    color: var(--accent);
    width: 26px;
    justify-content: center;
  }
  .util-main {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
    min-width: 0;
  }
  .util-name {
    font-weight: 500;
  }
  .util-sub {
    font-size: 0.78rem;
    color: var(--text-dim);
  }
  .util-sub.warn {
    color: var(--warn);
  }
  .util-chev {
    color: var(--text-dim);
    display: inline-flex;
  }

  footer {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.6rem;
    padding: 0.6rem 0.9rem 0.75rem;
  }
  .foot {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 0.5rem;
    font: inherit;
    font-size: 0.95rem;
    font-weight: 500;
    padding: 0.7rem 0.5rem;
    border-radius: 12px;
    border: 1px solid var(--pv-border);
    background: var(--pv-card);
    color: var(--text);
    cursor: pointer;
  }
  .foot:hover {
    background: var(--pv-chip);
  }

  .menu {
    display: flex;
    flex-direction: column;
    padding: 0.5rem 0.7rem;
    gap: 0.1rem;
    flex: 1;
  }
  .menu button {
    font: inherit;
    text-align: left;
    display: flex;
    align-items: center;
    gap: 0.7rem;
    padding: 0.6rem 0.8rem;
    border: none;
    border-radius: 10px;
    background: none;
    color: inherit;
    cursor: pointer;
  }
  .menu button:hover {
    background: var(--pv-chip);
  }
  .menu-sep {
    height: 1px;
    background: var(--pv-border);
    margin: 0.3rem 0.5rem;
  }

  .empty {
    padding: 0.8rem 0.9rem;
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    align-items: flex-start;
  }
  .empty p {
    margin: 0;
  }
  .error {
    color: var(--danger);
    font-size: 0.8rem;
  }
</style>
