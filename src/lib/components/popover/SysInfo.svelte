<script lang="ts">
  import Icon from "./Icon.svelte";

  interface Disk {
    mount: string;
    used: number;
    total: number;
  }
  interface Snapshot {
    cpu_percent: number;
    cpu_count: number;
    gpu_percent: number | null;
    cpu_temp: number | null;
    gpu_temp: number | null;
    mem_used: number;
    mem_total: number;
    mem_available: number;
    mem_cached: number;
    mem_buffers: number;
    swap_used: number;
    swap_total: number;
    mem_pressure: number | null;
    mem_pressure_label: "normal" | "elevated" | "high";
    uptime_secs: number;
    load_avg: [number, number, number];
    hostname: string | null;
    kernel: string | null;
    disks: Disk[];
    history: { cpu: number[]; gpu: number[]; mem: number[] };
    settings?: {
      fahrenheit: boolean;
      blocks: { temperatures: boolean; cpu: boolean; gpu: boolean; memory: boolean; storage: boolean; uptime: boolean; graphs: boolean };
    };
  }

  let { state: snap }: { state: Snapshot | null; onchange?: () => void } = $props();

  const ALL = { temperatures: true, cpu: true, gpu: true, memory: true, storage: true, uptime: true, graphs: true };
  const blocks = $derived(snap?.settings?.blocks ?? ALL);
  const graphs = $derived(blocks.graphs);
  function temp(c: number | null) {
    if (c == null) return "—";
    return snap?.settings?.fahrenheit ? `${Math.round((c * 9) / 5 + 32)} °F` : `${Math.round(c)} °C`;
  }

  let openCpu = $state(false);
  let openGpu = $state(false);
  let openMem = $state(true);

  function gb(b: number) {
    return (b / 1024 ** 3).toFixed(2);
  }
  function gbShort(b: number) {
    const g = b / 1024 ** 3;
    return g >= 10 ? g.toFixed(0) : g.toFixed(1);
  }
  function pct(a: number, b: number) {
    return b > 0 ? Math.round((a / b) * 100) : 0;
  }
  function uptime(s: number) {
    const d = Math.floor(s / 86400);
    const h = Math.floor((s % 86400) / 3600);
    const m = Math.floor((s % 3600) / 60);
    return d > 0 ? `${d}d ${h}h` : h > 0 ? `${h}h ${m}m` : `${m}m`;
  }
  function band(p: number) {
    return p >= 90 ? "danger" : p >= 75 ? "warn" : "";
  }
  /** Polyline points for a 0–100 series in a W×H box. */
  function spark(series: number[], w = 300, h = 36) {
    const n = series.length;
    if (n < 2) return "";
    const step = w / (n - 1);
    return series.map((v, i) => `${(i * step).toFixed(1)},${(h - (Math.min(100, Math.max(0, v)) / 100) * h).toFixed(1)}`).join(" ");
  }
  function sparkFill(series: number[], w = 300, h = 36) {
    const line = spark(series, w, h);
    return line ? `0,${h} ${line} ${w},${h}` : "";
  }
  const pressureTone = $derived(
    snap?.mem_pressure_label === "high" ? "danger" : snap?.mem_pressure_label === "elevated" ? "warn" : "ok",
  );
</script>

{#if snap}
  <div class="pv-card">
    {#if blocks.temperatures}
      <div class="group-title">Temperatures</div>
      <div class="pv-tiles">
        <div class="pv-tile">
          <div class="pv-tile-label"><Icon name="cpu" size={15} /> CPU</div>
          <div class="pv-tile-value">{temp(snap.cpu_temp)}</div>
        </div>
        <div class="pv-tile">
          <div class="pv-tile-label"><Icon name="gpu" size={15} /> GPU</div>
          <div class="pv-tile-value">{temp(snap.gpu_temp)}</div>
        </div>
      </div>
      <div class="pv-divider"></div>
    {/if}

    {#if blocks.cpu || (blocks.gpu && snap.gpu_percent != null)}
      <div class="group-title">Hardware usage</div>
    {/if}

    {#if blocks.cpu}
      <button class="usage" onclick={() => (openCpu = !openCpu)}>
        <span class="chev" class:open={openCpu}><Icon name="chevron" size={14} /></span>
        <span class="usage-label">CPU</span>
        <span class="pv-bar"><i class={band(snap.cpu_percent)} style:width="{snap.cpu_percent}%"></i></span>
        <span class="usage-value">{Math.round(snap.cpu_percent)}%</span>
      </button>
      {#if graphs}
        <div class="spark">
          <span class="spark-cap">100%</span>
          <svg viewBox="0 0 300 36" preserveAspectRatio="none">
            <polygon class="fill cpu" points={sparkFill(snap.history.cpu)} />
            <polyline class="line cpu" points={spark(snap.history.cpu)} />
          </svg>
        </div>
      {/if}
      {#if openCpu}
        <div class="pv-kv"><span>Threads</span><b>{snap.cpu_count}</b></div>
        <div class="pv-kv"><span>Load 1 / 5 / 15 min</span><b>{snap.load_avg.map((v) => v.toFixed(2)).join(" · ")}</b></div>
      {/if}
    {/if}

    {#if blocks.gpu && snap.gpu_percent != null}
      <button class="usage" onclick={() => (openGpu = !openGpu)}>
        <span class="chev" class:open={openGpu}><Icon name="chevron" size={14} /></span>
        <span class="usage-label">GPU</span>
        <span class="pv-bar"><i class={band(snap.gpu_percent)} style:width="{snap.gpu_percent}%"></i></span>
        <span class="usage-value">{Math.round(snap.gpu_percent)}%</span>
      </button>
      {#if graphs}
        <div class="spark">
          <span class="spark-cap">100%</span>
          <svg viewBox="0 0 300 36" preserveAspectRatio="none">
            <polygon class="fill gpu" points={sparkFill(snap.history.gpu)} />
            <polyline class="line gpu" points={spark(snap.history.gpu)} />
          </svg>
        </div>
      {/if}
      {#if openGpu}
        <div class="pv-kv"><span>Temperature</span><b>{temp(snap.gpu_temp)}</b></div>
      {/if}
    {/if}

    {#if blocks.memory}
      <div class="pv-divider"></div>
      <div class="group-title">Memory</div>
      <button class="usage" onclick={() => (openMem = !openMem)}>
        <span class="chev" class:open={openMem}><Icon name="chevron" size={14} /></span>
        <span class="usage-label">Pressure</span>
        <span class="pv-pill {pressureTone}">{snap.mem_pressure_label[0].toUpperCase() + snap.mem_pressure_label.slice(1)}</span>
        <span class="pv-grow"></span>
        <span class="usage-value">{gb(snap.mem_used)} GB / {gbShort(snap.mem_total)} GB</span>
      </button>
      {#if openMem}
        <div class="pv-kv"><span>Available</span><b>{gb(snap.mem_available)} GB</b></div>
        <div class="pv-kv"><span>Cached files</span><b>{gb(snap.mem_cached)} GB</b></div>
        <div class="pv-kv"><span>Buffers</span><b>{(snap.mem_buffers / 1024 ** 2).toFixed(0)} MB</b></div>
        {#if snap.swap_total > 0}
          <div class="pv-kv"><span>Swap used</span><b>{(snap.swap_used / 1024 ** 2).toFixed(0)} MB</b></div>
        {/if}
      {/if}
      {#if graphs}
        <div class="spark">
          <span class="spark-cap">100%</span>
          <svg viewBox="0 0 300 36" preserveAspectRatio="none">
            <polygon class="fill mem" points={sparkFill(snap.history.mem)} />
            <polyline class="line mem" points={spark(snap.history.mem)} />
          </svg>
        </div>
      {/if}
    {/if}

    {#if blocks.storage && snap.disks.length}
      <div class="pv-divider"></div>
      <div class="group-title">Storage</div>
      {#each snap.disks.slice(0, 3) as d (d.mount)}
        <div class="usage static">
          <span class="usage-label mono">{d.mount}</span>
          <span class="pv-bar"><i class={band(pct(d.used, d.total))} style:width="{pct(d.used, d.total)}%"></i></span>
          <span class="usage-value">{gbShort(d.used)} / {gbShort(d.total)} GB</span>
        </div>
      {/each}
    {/if}

    {#if blocks.uptime}
      <div class="pv-divider"></div>
      <div class="pv-row uptime"><Icon name="clock" size={16} /> Up for {uptime(snap.uptime_secs)}</div>
    {/if}
  </div>
{:else}
  <div class="pv-card"><p class="pv-hint">Sampling… enable the System module if this persists.</p></div>
{/if}

<style>
  .group-title {
    font-weight: 600;
    font-size: 0.95rem;
    padding: 0.6rem 0 0.3rem;
  }
  .usage {
    display: flex;
    align-items: center;
    gap: 0.55rem;
    width: 100%;
    padding: 0.4rem 0;
    font: inherit;
    font-size: 0.92rem;
    color: inherit;
    background: none;
    border: none;
    cursor: pointer;
    text-align: left;
  }
  .usage.static {
    cursor: default;
    padding-left: 1.4rem;
  }
  .chev {
    display: inline-flex;
    color: var(--text-dim);
    transition: transform 0.15s;
  }
  .chev.open {
    transform: rotate(90deg);
  }
  .usage-label {
    width: 3.6rem;
    flex-shrink: 0;
  }
  .usage-label.mono {
    font-family: monospace;
    font-size: 0.82rem;
    width: 4.2rem;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .usage-value {
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .spark {
    position: relative;
    height: 40px;
    margin: 0 0 0.3rem;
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
    left: 2.2rem;
    right: 0;
    top: 0.45rem;
    border-top: 1px dashed var(--pv-border);
  }
  .line {
    fill: none;
    stroke-width: 1.6;
    vector-effect: non-scaling-stroke;
  }
  .line.cpu {
    stroke: #4f8df7;
  }
  .line.gpu {
    stroke: #58c6e8;
  }
  .line.mem {
    stroke: #3fd0b8;
  }
  .fill {
    opacity: 0.18;
  }
  .fill.cpu {
    fill: #4f8df7;
  }
  .fill.gpu {
    fill: #58c6e8;
  }
  .fill.mem {
    fill: #3fd0b8;
  }
  .uptime {
    color: var(--text-dim);
    font-size: 0.88rem;
    gap: 0.5rem;
  }
</style>
