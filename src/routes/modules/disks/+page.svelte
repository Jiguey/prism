<script lang="ts">
  import { onMount } from "svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import Icon from "$lib/components/popover/Icon.svelte";
  import DisksWidget from "$lib/components/popover/Disks.svelte";
  import SetupChecks from "$lib/components/setup/SetupChecks.svelte";
  import SharingSettings from "$lib/components/settings/SharingSettings.svelte";
  import { setup } from "$lib/stores/setup.svelte";
  import {
    canEject,
    disks,
    DISKS_ID,
    fmtHours,
    fmtRate,
    fmtSize,
    smartTone,
    usageBand,
    type DiskEntry,
  } from "$lib/stores/mod_disks.svelte";
  import "$lib/components/settings/settings.css";
  import "$lib/components/popover/popover.css";

  let timer: ReturnType<typeof setInterval> | null = null;

  const status = $derived(modules.byId(DISKS_ID));
  const snap = $derived(disks.value);
  const list = $derived(snap?.disks ?? []);
  const ejectable = $derived(snap?.ejectable ?? []);

  /** One row per physical drive (several filesystems may share one). */
  const drives = $derived.by(() => {
    const m = new Map<string, { key: string; model: string; serial: string; internal: boolean; fs: DiskEntry[] }>();
    for (const d of list) {
      const key = d.drive_path ?? d.parent_device;
      const e = m.get(key) ?? { key, model: d.model || d.parent_device, serial: d.serial, internal: d.internal, fs: [] };
      e.fs.push(d);
      m.set(key, e);
    }
    return [...m.values()];
  });

  onMount(() => {
    if (!modules.value) modules.load();
    setup.load();
    disks.refresh();
    timer = setInterval(() => {
      if (!document.hidden) disks.load();
    }, 2000);
    return () => {
      if (timer) clearInterval(timer);
    };
  });

  function eject(d: DiskEntry) {
    if (!d.drive_path) return;
    if (!confirm(`Eject ${d.name}? Open files on it will be closed and it will be unmounted.`)) return;
    disks.eject(d.drive_path);
  }
  function ejectAll() {
    if (!ejectable.length) return;
    if (!confirm(`Eject ${ejectable.length === 1 ? ejectable[0].name : `all ${ejectable.length} external disks`}?`)) return;
    disks.ejectAll();
  }

  function smartRows(d: DiskEntry): [string, string][] {
    const s = d.smart;
    if (!s) return [];
    const na = "Not available";
    const rows: [string, string][] = [
      ["Status", s.status + (s.warnings.length ? ` (${s.warnings.join(", ")})` : "")],
      ["Temperature", s.temperature_c != null ? `${Math.round(s.temperature_c)} °C` : na],
    ];
    if (s.health_percent != null) rows.push(["Health (100 − % used)", `${s.health_percent}%`]);
    if (s.bad_sectors != null) rows.push([s.health_percent != null ? "Media errors" : "Bad sectors", String(s.bad_sectors)]);
    rows.push(["Power cycles", s.power_cycles != null ? s.power_cycles.toLocaleString() : na]);
    rows.push(["Power on", s.power_on_hours != null ? fmtHours(s.power_on_hours) : na]);
    rows.push(["Total written", s.total_written != null ? fmtSize(s.total_written) : na]);
    rows.push(["Total read", s.total_read != null ? fmtSize(s.total_read) : na]);
    if (s.selftest) rows.push(["Last self-test", s.selftest]);
    return rows;
  }
</script>

<div class="st-page">
  <h1 class="st-h1">Disks</h1>
  <p class="st-lead">Free space, live read/write activity, SMART health and safe eject for your drives.</p>

  {#if status && !status.installed}
    <div class="st-card">
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">The Disks feature isn't installed</div>
          <div class="st-sub">It reads UDisks2 on the system bus and /proc/diskstats in the background.</div>
        </div>
        <button class="st-btn primary" disabled={modules.busyId === DISKS_ID} onclick={() => modules.install(DISKS_ID)}>Install</button>
      </div>
    </div>
  {:else if status && status.installed && !status.enabled}
    <div class="st-card">
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">Disks is turned off</div>
          <div class="st-sub">Live activity and the popover tab need the module running.</div>
        </div>
        <button class="st-btn primary" disabled={modules.busyId === DISKS_ID} onclick={() => modules.setEnabled(DISKS_ID, true)}>Turn on</button>
      </div>
    </div>
  {/if}

  <div class="toolbar">
    <div class="st-section"><Icon name="disks" size={18} /> Drives</div>
    <span class="st-right"></span>
    {#if disks.error}<span class="st-danger small">{disks.error}</span>{/if}
    {#if disks.message}<span class="st-ok small pre">{disks.message}</span>{/if}
    <button class="st-btn" disabled={!ejectable.length || disks.busy != null} onclick={ejectAll}>⏏ Eject all</button>
    <button class="st-btn icon" title="Re-read drives" disabled={disks.loading} onclick={() => disks.refresh()}>
      <Icon name="refresh" size={16} />
    </button>
  </div>

  {#if snap?.error && !list.length}
    <div class="st-card"><p class="st-sub" style="padding:0.8rem 0">{snap.error}</p></div>
  {:else if !list.length}
    <div class="st-card"><p class="st-sub" style="padding:0.8rem 0">{disks.loading ? "Reading drives…" : "No mounted filesystems found."}</p></div>
  {/if}

  {#each drives as dr (dr.key)}
    <div class="st-card">
      <div class="st-row">
        <span class="st-icon"><Icon name={dr.internal ? "disks" : "external"} /></span>
        <div class="st-main">
          <div class="st-title">{dr.model}</div>
          <div class="st-sub">
            {dr.internal ? "Internal" : "External"}
            {#if dr.serial}· serial <span class="st-mono">{dr.serial}</span>{/if}
            · {dr.fs.length} filesystem{dr.fs.length === 1 ? "" : "s"}
          </div>
        </div>
        {#if dr.fs[0]?.smart}
          <span class="pv-pill {smartTone(dr.fs[0].smart)}">SMART {dr.fs[0].smart.status}</span>
        {/if}
      </div>

      {#each dr.fs as d (d.id)}
        <div class="st-block fs">
          <div class="fs-head">
            <span class="fs-name">{d.name}</span>
            <span class="badge">{d.fs_type.toUpperCase()}</span>
            <span class="st-mono st-dim">{d.device}</span>
            <span class="st-right"></span>
            <span class="st-dim small">{fmtRate(d.read_bps)} read · {fmtRate(d.write_bps)} write</span>
          </div>
          <div class="st-progress"><i class={usageBand(d.percent)} style:width="{d.percent}%"></i></div>
          <div class="fs-foot">
            <span><b>{Math.round(d.percent)}% used</b> · {fmtSize(d.used)} of {fmtSize(d.total)} · {fmtSize(d.available)} free</span>
            <span class="st-right"></span>
            <span class="st-mono st-dim">{d.mount}</span>
            <button class="st-btn quiet" onclick={() => disks.open(d.mount)}><Icon name="folder" size={14} /> Open</button>
            {#if canEject(d)}
              <button class="st-btn" disabled={disks.busy != null} onclick={() => eject(d)}>⏏ Eject</button>
            {/if}
          </div>
        </div>
      {/each}

      {#if dr.fs[0]?.smart}
        <div class="st-block">
          <div class="smart-title">SMART</div>
          <table class="smart">
            <tbody>
              {#each smartRows(dr.fs[0]) as [k, v] (k)}
                <tr><td>{k}</td><td>{v}</td></tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <div class="st-block st-sub">SMART: not available for this drive.</div>
      {/if}
    </div>
  {/each}

  <div class="st-section"><Icon name="external" size={18} /> External protection</div>
  <div class="st-card">
    {#if ejectable.length}
      {#each ejectable as e (e.drive_path)}
        <div class="st-row">
          <span class="st-icon"><Icon name="external" /></span>
          <div class="st-main"><div class="st-title">{e.name}</div><div class="st-sub st-mono">{e.drive_path}</div></div>
          <button class="st-btn" disabled={disks.busy != null} onclick={() => { if (confirm(`Eject ${e.name}?`)) disks.eject(e.drive_path); }}>
            ⏏ Eject
          </button>
        </div>
      {/each}
    {:else}
      <div class="st-row"><div class="st-main"><div class="st-sub">No external disk ready to eject. Removable and USB drives with media appear here.</div></div></div>
    {/if}
  </div>

  <div class="st-section"><Icon name="disks" size={18} /> Live</div>
  <div class="panel">
    <DisksWidget state={snap} onchange={() => disks.load()} />
  </div>

  <div class="st-section"><Icon name="network" size={18} /> Share disks over Tailscale</div>
  <p class="st-note">
    Let your other devices open a disk as a normal drive. Off until you switch a disk on, read-only until you allow writing,
    and only reachable by the people you pick on your tailnet.
  </p>
  <SharingSettings />

  <div class="st-section"><Icon name="check" size={18} /> Sharing setup</div>
  <p class="st-note">
    What sharing a disk with your other devices needs. Without it everything above works as normal. Setup items that
    other features also use are on the <a href="/setup">Setup page</a>.
  </p>
  <SetupChecks feature="disk-sharing" />
</div>

<style>
  .panel {
    --pv-card: var(--surface);
    --pv-border: var(--border);
    --pv-chip: var(--surface-active);
    --pv-chip-hover: var(--surface-hover);
  }
  .toolbar {
    display: flex;
    align-items: center;
    gap: 0.6rem;
  }
  .toolbar .st-section {
    margin: 0;
  }
  .small {
    font-size: 0.82rem;
  }
  .pre {
    white-space: pre-line;
  }
  .badge {
    font-size: 0.68rem;
    font-weight: 600;
    letter-spacing: 0.04em;
    padding: 0.12rem 0.5rem;
    border-radius: 999px;
    background: var(--surface-active);
    color: var(--text-dim);
  }
  .fs {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .fs-head,
  .fs-foot {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    font-size: 0.9rem;
    min-width: 0;
  }
  .fs-name {
    font-weight: 600;
  }
  .fs-foot .st-btn {
    padding: 0.3rem 0.7rem;
    font-size: 0.82rem;
    display: inline-flex;
    align-items: center;
    gap: 0.3rem;
  }
  .st-progress > i.warn {
    background: var(--warn);
  }
  .st-progress > i.danger {
    background: var(--danger);
  }
  .smart-title {
    font-weight: 600;
    margin-bottom: 0.4rem;
  }
  table.smart {
    border-collapse: collapse;
    width: 100%;
    font-size: 0.9rem;
  }
  table.smart td {
    padding: 0.3rem 0;
    border-top: 1px solid var(--border);
  }
  table.smart td:first-child {
    color: var(--text-dim);
    width: 40%;
  }
  table.smart td:last-child {
    font-variant-numeric: tabular-nums;
  }
</style>
