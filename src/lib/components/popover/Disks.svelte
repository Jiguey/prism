<script module lang="ts">
  /** Selected disk (block object path). Module-level so it survives the
   * popover re-rendering the widget on every 2 s snapshot. */
  let selected = $state<string | null>(null);
</script>

<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import Icon from "./Icon.svelte";
  import DiskShare from "./DiskShare.svelte";
  import {
    canEject,
    disksEject,
    disksEjectAll,
    disksOpen,
    fmtHours,
    fmtRate,
    fmtSize,
    niceCap,
    smartTone,
    usageBand,
    type DiskEntry,
    type DisksSnapshot,
  } from "$lib/stores/mod_disks.svelte";

  // The prop is called `state` by the popover contract; alias it locally so
  // it doesn't shadow the `$state` rune.
  let { state: snap, onchange }: { state: DisksSnapshot | null; onchange?: () => void } = $props();

  const list = $derived(snap?.disks ?? []);
  const disk = $derived<DiskEntry | null>(
    list.find((d) => d.id === selected) ?? list.find((d) => d.mount === "/") ?? list[0] ?? null,
  );
  const ejectable = $derived(snap?.ejectable ?? []);

  let busy = $state<string | null>(null);
  let message = $state<string | null>(null);
  let error = $state<string | null>(null);

  function pick(d: DiskEntry) {
    selected = d.id;
  }

  const W = 300;
  const H = 36;
  const cap = $derived(niceCap(Math.max(1, ...(disk?.history.read ?? []), ...(disk?.history.write ?? []))));

  /** Polyline points for a bytes/s series scaled to `cap` in a W×H box. */
  function spark(series: number[], scale: number) {
    const n = series.length;
    if (n < 2) return "";
    const step = W / (n - 1);
    return series
      .map((v, i) => `${(i * step).toFixed(1)},${(H - (Math.min(scale, Math.max(0, v)) / scale) * H).toFixed(1)}`)
      .join(" ");
  }
  function sparkFill(series: number[], scale: number) {
    const line = spark(series, scale);
    return line ? `0,${H} ${line} ${W},${H}` : "";
  }

  async function run(label: string, fn: () => Promise<unknown>, key: string) {
    busy = key;
    message = null;
    error = null;
    try {
      const r = await fn();
      message = Array.isArray(r) ? r.join(" ") : typeof r === "string" ? r : label;
      onchange?.();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = null;
    }
  }

  function eject(drivePath: string, name: string) {
    if (!confirm(`Eject ${name}? Open files on it will be closed and it will be unmounted.`)) return;
    run("Ejected.", () => disksEject(drivePath), drivePath);
  }
  function ejectAll() {
    if (!ejectable.length) return;
    if (!confirm(`Eject ${ejectable.length === 1 ? ejectable[0].name : `all ${ejectable.length} external disks`}?`)) return;
    run("Ejected.", () => disksEjectAll(), "*");
  }
  function openFolder(mount: string) {
    run("Opened.", () => disksOpen(mount), `open:${mount}`);
  }
  function openStorage() {
    invoke("open_main_window", { route: "/modules/cleaner" });
  }

  function smartRow(label: string, value: string | null | undefined) {
    return { label, value: value ?? "Not available" };
  }
  const smartRows = $derived.by(() => {
    const s = disk?.smart;
    if (!s) return [];
    const rows = [
      smartRow("Status", s.status + (s.warnings.length ? ` (${s.warnings.join(", ")})` : "")),
      smartRow("Temperature", s.temperature_c != null ? `${Math.round(s.temperature_c)} °C` : null),
    ];
    if (s.health_percent != null) rows.push(smartRow("Health", `${s.health_percent}%`));
    else if (s.bad_sectors != null) rows.push(smartRow("Bad sectors", String(s.bad_sectors)));
    rows.push(smartRow("Power cycles", s.power_cycles != null ? s.power_cycles.toLocaleString() : null));
    rows.push(smartRow("Power on", s.power_on_hours != null ? fmtHours(s.power_on_hours) : null));
    rows.push(smartRow("Total written", s.total_written != null ? fmtSize(s.total_written) : null));
    rows.push(smartRow("Total read", s.total_read != null ? fmtSize(s.total_read) : null));
    return rows;
  });
</script>

{#if snap && list.length}
  <div class="pv-card">
    <div class="dim-label">Select disk</div>
    <div class="pv-chips disks" style:grid-template-columns="repeat({Math.min(4, Math.max(2, list.length))}, 1fr)">
      {#each list as d (d.id)}
        <button class="pv-chip two-line" class:active={disk?.id === d.id} title={d.mount} onclick={() => pick(d)}>
          <span class="chip-name">{d.name}</span>
          <span class="chip-sub">{Math.round(d.percent)}% used</span>
        </button>
      {/each}
    </div>

    {#if disk}
      <div class="pv-divider"></div>
      <div class="group-title">Disk usage</div>
      <div class="pv-row head">
        <span class="name">{disk.name}</span>
        <span class="badge">{disk.fs_type.toUpperCase() || "?"}</span>
        <span class="badge" class:ext={!disk.internal}>{disk.internal ? "Internal" : "External"}</span>
      </div>
      <div class="pv-row bar-row">
        <span class="pv-bar"><i class={usageBand(disk.percent)} style:width="{disk.percent}%"></i></span>
      </div>
      <div class="pv-row stats">
        <span class="strong">{Math.round(disk.percent)}% used</span>
        <span class="pv-grow"></span>
        <span class="strong">{fmtSize(disk.available)} available</span>
      </div>
      <div class="pv-row stats dim">
        <span>{fmtSize(disk.used)} / {fmtSize(disk.total)}</span>
        <span class="pv-grow"></span>
        <span class="ellipsis" title={disk.serial}>{disk.model || disk.device}</span>
      </div>

      <div class="pv-divider"></div>
      <DiskShare mount={disk.mount} />

      <div class="pv-divider"></div>
      <div class="group-title">Live activity</div>
      <div class="pv-row stats">
        <span class="rw read">↓ {fmtRate(disk.read_bps)} <small>Read</small></span>
        <span class="sep">|</span>
        <span class="rw write">↑ {fmtRate(disk.write_bps)} <small>Write</small></span>
      </div>
      <div class="spark">
        <span class="spark-cap">{fmtRate(cap)}</span>
        <svg viewBox="0 0 {W} {H}" preserveAspectRatio="none">
          <polygon class="fill read" points={sparkFill(disk.history.read, cap)} />
          <polygon class="fill write" points={sparkFill(disk.history.write, cap)} />
          <polyline class="line read" points={spark(disk.history.read, cap)} />
          <polyline class="line write" points={spark(disk.history.write, cap)} />
        </svg>
      </div>
      <div class="pv-row stats dim">
        <span>This session</span>
        <span class="pv-grow"></span>
        <span class="read">↓ {fmtSize(disk.session_read)}</span>
        <span class="write">↑ {fmtSize(disk.session_write)}</span>
      </div>

      <div class="pv-divider"></div>
      <div class="group-title row">
        SMART
        {#if disk.smart}
          <span class="pv-pill {smartTone(disk.smart)}">{disk.smart.status}</span>
        {/if}
      </div>
      {#if smartRows.length}
        {#each smartRows as r (r.label)}
          <div class="pv-kv"><span>{r.label}</span><b>{r.value}</b></div>
        {/each}
      {:else}
        <p class="pv-hint">Not available for this drive.</p>
      {/if}

      <div class="pv-divider"></div>
      <div class="group-title">External protection</div>
      <div class="pv-row tools">
        <button
          class="pv-btn"
          disabled={!canEject(disk) || busy != null}
          title={canEject(disk) ? `Eject ${disk.name}` : "Internal drive"}
          onclick={() => disk?.drive_path && eject(disk.drive_path, disk.name)}
        >
          ⏏ Eject
        </button>
        <button class="pv-btn" disabled={!ejectable.length || busy != null} onclick={ejectAll}>⏏ Eject all</button>
      </div>
      {#if ejectable.length}
        {#each ejectable as e (e.drive_path)}
          <div class="pv-kv">
            <span class="ellipsis">{e.name}</span>
            <button class="link" disabled={busy != null} onclick={() => eject(e.drive_path, e.name)}>Eject</button>
          </div>
        {/each}
      {:else}
        <p class="pv-hint">No external disk ready to eject.</p>
      {/if}
      {#if message}<p class="pv-hint ok">{message}</p>{/if}
      {#if error}<p class="pv-hint err">{error}</p>{/if}

      <div class="pv-divider"></div>
      <div class="group-title">Tools</div>
      <div class="pv-row tools">
        <span class="ellipsis mono">{disk.mount}</span>
        <span class="pv-grow"></span>
        <button class="pv-btn" disabled={busy != null} onclick={() => disk && openFolder(disk.mount)}>
          <Icon name="folder" size={14} /> Open
        </button>
        <button class="pv-btn" onclick={openStorage}><Icon name="settings" size={14} /> Storage</button>
      </div>
    {/if}
  </div>
{:else if snap?.error}
  <div class="pv-card"><p class="pv-hint err">{snap.error}</p></div>
{:else}
  <div class="pv-card"><p class="pv-hint">Reading disks… enable the Disks module if this persists.</p></div>
{/if}

<style>
  .dim-label {
    font-size: 0.8rem;
    color: var(--text-dim);
    padding: 0.6rem 0 0.2rem;
  }
  .group-title {
    font-weight: 600;
    font-size: 0.95rem;
    padding: 0.6rem 0 0.3rem;
  }
  .group-title.row {
    display: flex;
    align-items: center;
    gap: 0.6rem;
  }
  .pv-chips.disks {
    padding-bottom: 0.5rem;
  }
  .pv-chip.two-line {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.1rem;
    border-radius: 12px;
    padding: 0.45rem 0.4rem;
    line-height: 1.2;
  }
  .chip-name {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 0.86rem;
  }
  .chip-sub {
    font-size: 0.72rem;
    font-weight: 500;
    opacity: 0.75;
  }
  .pv-row.head {
    padding: 0.35rem 0 0.2rem;
    gap: 0.45rem;
  }
  .pv-row.head .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .badge {
    font-size: 0.68rem;
    font-weight: 600;
    letter-spacing: 0.04em;
    padding: 0.12rem 0.5rem;
    border-radius: 999px;
    background: var(--pv-chip);
    color: var(--text-dim);
    flex-shrink: 0;
  }
  .badge.ext {
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 15%, transparent);
  }
  .pv-row.bar-row {
    padding: 0.2rem 0;
  }
  .pv-row.stats {
    padding: 0.15rem 0;
    font-size: 0.86rem;
    gap: 0.5rem;
  }
  .pv-row.stats.dim {
    color: var(--text-dim);
    font-size: 0.8rem;
  }
  .strong {
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .ellipsis {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .mono {
    font-family: monospace;
    font-size: 0.82rem;
    color: var(--text-dim);
  }
  .rw {
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .rw small {
    font-weight: 500;
    color: var(--text-dim);
    margin-left: 0.2rem;
  }
  .sep {
    color: var(--pv-border);
  }
  .read {
    color: #4f8df7;
  }
  .write {
    color: #f06aa8;
  }
  .spark {
    position: relative;
    height: 40px;
    margin: 0.2rem 0 0.3rem;
    border-bottom: 1px solid var(--pv-border);
  }
  .spark-cap {
    position: absolute;
    left: 0;
    top: 0;
    font-size: 0.7rem;
    color: var(--text-dim);
    background: var(--pv-card);
    padding-right: 0.3rem;
    z-index: 1;
  }
  .spark svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  .spark::before {
    content: "";
    position: absolute;
    left: 3.4rem;
    right: 0;
    top: 0.45rem;
    border-top: 1px dashed var(--pv-border);
  }
  .line {
    fill: none;
    stroke-width: 1.6;
    vector-effect: non-scaling-stroke;
  }
  .line.read {
    stroke: #4f8df7;
  }
  .line.write {
    stroke: #f06aa8;
  }
  .fill {
    opacity: 0.16;
  }
  .fill.read {
    fill: #4f8df7;
  }
  .fill.write {
    fill: #f06aa8;
  }
  .pv-row.tools {
    padding: 0.3rem 0 0.5rem;
    gap: 0.5rem;
  }
  .pv-row.tools .pv-btn {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
  }
  .link {
    font: inherit;
    font-size: 0.82rem;
    color: var(--accent);
    background: none;
    border: none;
    cursor: pointer;
    padding: 0;
  }
  .link:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .pv-hint.ok {
    color: var(--ok);
    white-space: pre-line;
  }
  .pv-hint.err {
    color: var(--danger);
  }
</style>
