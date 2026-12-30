<script lang="ts">
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { invoke } from "@tauri-apps/api/core";
  import { modules } from "$lib/stores/modules.svelte";
  import { CATEGORY_LABEL, permissionLabel, type Category, type ExtensionInfo, type ModuleStatus } from "$lib/types/modules";
  import Icon from "$lib/components/popover/Icon.svelte";
  import PermissionsList from "$lib/components/PermissionsList.svelte";
  import "$lib/components/settings/settings.css";

  onMount(() => {
    if (!modules.value) modules.load();
    modules.loadExtensions();
  });

  let tab = $state<"features" | "permissions">(page.url.searchParams.get("tab") === "permissions" ? "permissions" : "features");
  let sel = $state<{ id: string; ext: boolean } | null>(null);
  let bulkBusy = $state(false);
  let bulkLog = $state<string | null>(null);

  // Built-ins only: third-party modules have their own section below.
  const all = $derived((modules.value ?? []).filter((m) => m.source !== "extension"));
  const thirdParty = $derived(modules.extensions);
  const statusOf = (id: string) => (modules.value ?? []).find((m) => m.manifest.id === id) ?? null;
  let extBusy = $state(false);
  let extNote = $state<string | null>(null);
  const installedCount = $derived(all.filter((m) => m.installed).length);

  const CATEGORY_ICON: Record<Category, string> = {
    system: "sysinfo",
    tools: "notes",
    clipboard: "clipboard-tools",
    maintenance: "cleaner",
    launcher: "launcher",
    input: "keybindings",
    windows: "window",
    sound: "sound",
  };

  const groups = $derived.by(() => {
    const g = new Map<Category, ModuleStatus[]>();
    for (const m of all) {
      const list = g.get(m.manifest.category) ?? [];
      list.push(m);
      g.set(m.manifest.category, list);
    }
    const order: Category[] = ["system", "tools", "maintenance", "clipboard", "launcher", "input", "windows", "sound"];
    return order.filter((c) => g.has(c)).map((c) => ({ category: c, list: g.get(c)! }));
  });

  function atRest(m: ModuleStatus) {
    if (!m.manifest.background) return "Nothing runs when idle.";
    if (["updates", "alerts", "sysinfo", "processes"].includes(m.manifest.id)) return "Checks on an interval.";
    return "Runs in the background.";
  }

  const selMod = $derived(sel && !sel.ext ? statusOf(sel.id) : null);
  const selExt = $derived(sel?.ext ? (thirdParty.find((x) => x.id === sel!.id) ?? null) : null);
  const selStatus = $derived(selExt ? statusOf(selExt.id) : selMod);
  const selBusy = $derived(!!sel && modules.busyId === sel.id);
  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") sel = null;
  }

  async function removeModule(m: ModuleStatus) {
    if (!confirm(`Uninstall ${m.manifest.name}?\n\nEverything it changed on the system is reverted. Its settings are kept for a later reinstall.`)) return;
    await modules.uninstall(m.manifest.id, true);
  }
  function installSummary(x: ExtensionInfo) {
    const perms = x.permissions.length ? x.permissions.map((p) => "  • " + permissionLabel(p)).join("\n") : "  • none declared";
    const cmds = x.commands.map((c) => "  • " + (c.kind === "state" ? "state: " : `action ${c.id}: `) + c.argv.join(" ")).join("\n") || "  • none";
    return (
      `Install third-party module "${x.name}" ${x.version}?\n\n` +
      `Author: ${x.author ?? "unknown"}\nFolder: ${x.dir}\n\n` +
      `Permissions it declares:\n${perms}\n\nCommands it will run:\n${cmds}\n\n` +
      `These commands run with YOUR user's privileges. Only install modules whose scripts you have read or trust.`
    );
  }
  async function installExt(x: ExtensionInfo) {
    if (!confirm(installSummary(x))) return;
    await modules.install(x.id);
    await modules.loadExtensions();
  }
  async function deleteExt(x: ExtensionInfo) {
    if (!confirm(`Move the folder of "${x.name}" to the trash?\n\n${x.dir}`)) return;
    await modules.deleteExtensionFiles(x.id);
  }
  async function openExtDir() {
    extNote = null;
    try {
      await invoke("extensions_open_dir");
    } catch (e) {
      extNote = String(e);
    }
  }
  async function rescan() {
    extBusy = true;
    await modules.rescanExtensions();
    extBusy = false;
  }
  async function bulk(kind: "install" | "uninstall") {
    const msg =
      kind === "install"
        ? "Install every available feature? Background ones start immediately."
        : "Uninstall every feature? Each one's system changes are reverted; settings are kept.";
    if (!confirm(msg)) return;
    bulkBusy = true;
    bulkLog = null;
    try {
      const res = await invoke<[string, string | null][]>(kind === "install" ? "install_all_modules" : "uninstall_all_modules");
      const failed = res.filter(([, err]) => err);
      bulkLog = failed.length ? failed.map(([id, err]) => `${id}: ${err}`).join("\n") : null;
      await modules.load();
    } catch (e) {
      bulkLog = String(e);
    } finally {
      bulkBusy = false;
    }
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="st-page">
  <h1 class="st-h1">Features</h1>
  <p class="st-lead">{installedCount} of {all.length} installed. Click a feature's icon to see its info, permissions, and to install or uninstall it.</p>

  <div class="st-tabs">
    <button class:active={tab === "features"} onclick={() => (tab = "features")}>Features</button>
    <button class:active={tab === "permissions"} onclick={() => (tab = "permissions")}>Permissions</button>
  </div>

  {#if modules.error}<p class="st-danger">{modules.error}</p>{/if}

  {#if tab === "permissions"}
    <PermissionsList />
  {:else}
    <div class="bulk">
      <button class="st-btn quiet" disabled={bulkBusy || installedCount === all.length} onclick={() => bulk("install")}>Install all</button>
      <button class="st-btn quiet" disabled={bulkBusy || installedCount === 0} onclick={() => bulk("uninstall")}>Uninstall all</button>
    </div>
    {#if bulkLog}<pre class="st-sub st-mono">{bulkLog}</pre>{/if}

    {#each groups as { category, list } (category)}
      {@const done = list.filter((m) => m.installed).length}
      <div class="st-card">
        <div class="group-head">
          <span class="group-name">{CATEGORY_LABEL[category]}</span>
          <span class="st-dim group-count">{done}/{list.length}</span>
        </div>
        {#each list as m (m.manifest.id)}
          {@const busy = modules.busyId === m.manifest.id}
          <div class="st-row feature">
            <button class="ico-btn" class:off={!m.installed} title="Details" aria-label="Details for {m.manifest.name}" onclick={() => (sel = { id: m.manifest.id, ext: false })}>
              <Icon name={m.manifest.id} fallback={CATEGORY_ICON[category]} size={22} />
            </button>
            <div class="st-main">
              <div class="st-title">
                {#if m.installed}<a class="plain" href="/modules/{m.manifest.route}">{m.manifest.name}</a>{:else}{m.manifest.name}{/if}
                {#if m.manifest.id === "island"}<span class="badge">EXPERIMENTAL</span>{/if}
              </div>
              <div class="st-sub">{m.unavailable ? `Unavailable — ${m.unavailable}` : m.manifest.description}</div>
            </div>
            {#if m.installed}
              <label class="st-switch small" title={m.enabled ? "Disable" : "Enable"}>
                <input type="checkbox" checked={m.enabled} disabled={busy} onchange={(e) => modules.setEnabled(m.manifest.id, e.currentTarget.checked)} />
                <span></span>
              </label>
            {:else}
              <button class="st-btn primary" disabled={busy || !!m.unavailable} onclick={() => modules.install(m.manifest.id)}>{busy ? "Installing…" : "Install"}</button>
            {/if}
          </div>
        {/each}
      </div>
    {/each}

    <div class="st-card">
      <div class="group-head">
        <span class="group-name">Third-party</span>
        <button class="st-btn quiet" onclick={openExtDir}>Open folder</button>
        <button class="st-btn quiet" disabled={extBusy} onclick={rescan}>{extBusy ? "Scanning…" : "Rescan"}</button>
      </div>
      {#if extNote}<div class="st-sub st-danger">{extNote}</div>{/if}
      {#each thirdParty as x (x.dir)}
        {@const st = statusOf(x.id)}
        {@const busy = modules.busyId === x.id}
        <div class="st-row feature">
          <button class="ico-btn" class:off={!x.installed} title="Details" aria-label="Details for {x.name}" onclick={() => (sel = { id: x.id, ext: true })}>
            <Icon name={x.id} fallback={x.category ? CATEGORY_ICON[x.category] : "folder"} size={22} />
          </button>
          <div class="st-main">
            <div class="st-title">
              {#if x.valid && x.installed}<a class="plain" href="/modules/extension/{x.id}">{x.name}</a>{:else}{x.name}{/if}
              <span class="badge">THIRD-PARTY</span>
            </div>
            <div class="st-sub">{x.valid ? x.description : `Invalid: ${x.error}`}</div>
          </div>
          {#if x.valid}
            {#if x.installed && st}
              <label class="st-switch small" title={st.enabled ? "Disable" : "Enable"}>
                <input type="checkbox" checked={st.enabled} disabled={busy} onchange={(e) => modules.setEnabled(x.id, e.currentTarget.checked)} />
                <span></span>
              </label>
            {:else}
              <button class="st-btn primary" disabled={busy} onclick={() => installExt(x)}>{busy ? "Installing…" : "Install"}</button>
            {/if}
          {/if}
        </div>
      {:else}
        <div class="st-row"><div class="st-main st-dim">No third-party modules found. Drop a folder with a <code>module.toml</code> into the extensions folder and press Rescan. See docs/extensions.md.</div></div>
      {/each}
    </div>
  {/if}
</div>

{#if sel && (selMod || selExt)}
  {@const m = selMod}
  {@const x = selExt}
  {@const installed = m ? m.installed : !!x?.installed}
  {@const perms = m ? m.manifest.permissions : (x?.permissions ?? [])}
  <div class="scrim" role="presentation" onclick={() => (sel = null)}>
    <div class="dlg" role="dialog" aria-modal="true" aria-label={m?.manifest.name ?? x?.name} tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={() => {}}>
      <header>
        <span class="ico big"><Icon name={sel.id} fallback={m ? CATEGORY_ICON[m.manifest.category] : "folder"} size={28} /></span>
        <div class="ttl">
          <h2>{m?.manifest.name ?? x?.name}</h2>
          <div class="st-sub">
            {m ? CATEGORY_LABEL[m.manifest.category] : `Third-party · v${x?.version}${x?.author ? ` · ${x.author}` : ""}`}
            {#if sel.id === "island"}<span class="badge">EXPERIMENTAL</span>{/if}
          </div>
        </div>
        <button class="st-btn quiet x" aria-label="Close" onclick={() => (sel = null)}>✕</button>
      </header>

      {#if x && !x.valid}
        <p class="st-danger">Invalid: {x.error}</p>
        <p class="st-sub st-mono">{x.dir}</p>
      {:else}
        <p class="desc">{m?.manifest.description ?? x?.description}</p>
        {#if m?.unavailable}<p class="st-sub st-warn">Unavailable — {m.unavailable}</p>{/if}

        <h3>Permissions needed</h3>
        {#if perms.length}
          <div class="chips">{#each perms as p, i (i)}<span class="chip">{permissionLabel(p)}</span>{/each}</div>
        {:else}
          <p class="st-sub">None.</p>
        {/if}

        {#if installed && selStatus}
          <div class="revoke">
            <span class="st-sub">{selStatus.enabled ? "Allowed: it can use the permissions above." : "Revoked: paused, so it uses none of the permissions above."}</span>
            <button class="st-btn" disabled={selBusy} onclick={() => modules.setEnabled(sel!.id, !selStatus.enabled)}>
              {selStatus.enabled ? "Revoke permissions" : "Allow permissions"}
            </button>
          </div>
        {/if}

        {#if m}
          <p class="st-sub">{atRest(m)}</p>
          {#if m.manifest.touches.length}
            <p class="st-sub">Changes: {m.manifest.touches.map((t) => t.value).join(", ")}. All reverted on uninstall.</p>
          {/if}
        {:else if x}
          {#each x.commands as c, i (i)}
            <div class="st-sub st-mono">{c.kind === "state" ? "state" : `action ${c.id}`}: {c.argv.join(" ")}</div>
          {/each}
        {/if}

        <footer>
          {#if installed && selStatus}
            <span class="grow"></span>
            {#if m}<a class="st-btn" href="/modules/{m.manifest.route}" onclick={() => (sel = null)}>Open</a>{:else if x}<a class="st-btn" href="/modules/extension/{x.id}" onclick={() => (sel = null)}>Open</a>{/if}
            <button class="st-btn danger" disabled={selBusy} onclick={() => selStatus && removeModule(selStatus)}>Uninstall</button>
          {:else}
            <span class="grow"></span>
            {#if x}<button class="st-btn" disabled={selBusy} onclick={() => deleteExt(x)}>Delete files</button>{/if}
            <button class="st-btn primary" disabled={selBusy || !!m?.unavailable} onclick={() => (m ? modules.install(m.manifest.id) : x && installExt(x))}>
              {selBusy ? "Installing…" : "Install"}
            </button>
          {/if}
        </footer>
      {/if}
    </div>
  </div>
{/if}

<style>
  .bulk {
    display: flex;
    gap: 0.4rem;
    justify-content: flex-end;
    margin: -0.4rem 0 0.2rem;
  }
  .group-head {
    display: flex;
    align-items: center;
    gap: 0.7rem;
    padding: 0.8rem 0 0.3rem;
  }
  .group-name {
    font-weight: 700;
    flex: 1;
  }
  .group-count {
    font-size: 0.85rem;
  }
  .feature .st-title {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }
  a.plain {
    color: inherit;
    text-decoration: none;
  }
  a.plain:hover {
    text-decoration: underline;
  }
  .ico-btn {
    display: inline-flex;
    padding: 0.45rem;
    border: 0;
    border-radius: 10px;
    background: var(--surface-active);
    color: var(--accent);
    cursor: pointer;
  }
  .ico-btn:hover {
    background: color-mix(in srgb, var(--accent) 20%, var(--surface-active));
  }
  .ico-btn.off {
    color: var(--text-dim);
  }
  .ico {
    display: inline-flex;
    color: var(--accent);
  }
  .ico.big {
    padding: 0.55rem;
    border-radius: 12px;
    background: var(--surface-active);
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
    width: min(460px, 100%);
    max-height: 85vh;
    overflow: auto;
    padding: 1.1rem 1.2rem;
    border-radius: 16px;
    background: var(--bg);
    border: 1px solid var(--border);
    color: inherit;
    box-shadow: 0 20px 60px rgb(0 0 0 / 0.45);
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }
  header {
    display: flex;
    align-items: center;
    gap: 0.8rem;
  }
  .ttl {
    flex: 1;
    min-width: 0;
  }
  h2 {
    margin: 0;
    font-size: 1.2rem;
  }
  h3 {
    margin: 0.4rem 0 0;
    font-size: 0.75rem;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-dim);
  }
  .desc {
    margin: 0;
  }
  p {
    margin: 0;
  }
  .x {
    align-self: flex-start;
  }
  footer {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin-top: 0.6rem;
    padding-top: 0.8rem;
    border-top: 1px solid color-mix(in srgb, currentColor 12%, transparent);
  }
  footer .grow {
    flex: 1;
  }
  .revoke {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.8rem;
  }
  .badge {
    font-size: 0.65rem;
    font-weight: 700;
    letter-spacing: 0.06em;
    padding: 0.1rem 0.45rem;
    border-radius: 999px;
    background: color-mix(in srgb, var(--warn) 22%, transparent);
    color: var(--warn);
    margin-left: 0.4rem;
  }
  .chips {
    display: flex;
    gap: 0.3rem;
    flex-wrap: wrap;
  }
  .chip {
    font-size: 0.75rem;
    padding: 0.15rem 0.55rem;
    border-radius: 999px;
    background: var(--surface-active);
    color: var(--text-dim);
  }
  .st-switch.small {
    width: 40px;
    height: 22px;
  }
  .st-switch.small span::before {
    width: 18px;
    height: 18px;
  }
  .st-switch.small input:checked + span::before {
    transform: translateX(18px);
  }
</style>
