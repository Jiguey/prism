<script lang="ts">
  import { onMount } from "svelte";
  import { portManager, type PortEntry } from "$lib/stores/mod_port_manager.svelte";
  import "$lib/components/settings/settings.css";

  const REFRESH_MS = 5000;

  onMount(() => {
    portManager.load();
    const timer = setInterval(() => {
      // Skip a tick while a kill is in flight so the list doesn't jump under
      // the confirm dialog.
      if (portManager.busyPid === null) portManager.load();
    }, REFRESH_MS);
    return () => clearInterval(timer);
  });

  let query = $state("");
  let protoFilter = $state<"all" | "tcp" | "udp">("all");

  const all = $derived(portManager.value ?? []);

  const filtered = $derived(
    all.filter((p) => {
      if (protoFilter !== "all" && p.proto !== protoFilter) return false;
      const q = query.trim().toLowerCase();
      if (!q) return true;
      return (
        String(p.port).includes(q) ||
        p.local_addr.toLowerCase().includes(q) ||
        (p.process ?? "").toLowerCase().includes(q) ||
        (p.cmdline ?? "").toLowerCase().includes(q) ||
        (p.pid !== null && String(p.pid) === q)
      );
    }),
  );

  function rowKey(p: PortEntry) {
    return `${p.proto}|${p.local_addr}|${p.port}|${p.pid ?? "-"}`;
  }

  function killTooltip(p: PortEntry) {
    if (p.pid === null) return "Owner unknown — the socket belongs to another user or the kernel";
    if (!p.user_owned) return "Owned by another user; Prism only stops your own processes";
    return "";
  }

  async function kill(p: PortEntry, force: boolean) {
    if (p.pid === null || !p.user_owned) return;
    const name = p.process ?? `pid ${p.pid}`;
    const what = force ? "Force kill (SIGKILL)" : "Stop (SIGTERM)";
    const ok = confirm(
      `${what} ${name} (pid ${p.pid}) listening on ${p.proto} ${p.local_addr}:${p.port}?` +
        (force ? "\n\nThe process gets no chance to clean up." : ""),
    );
    if (!ok) return;
    await portManager.kill(p.pid, force);
  }
</script>

<div class="st-page">
  <h1 class="st-h1">Port Manager</h1>

  <div class="toolbar">
    <input
      class="st-input search"
      type="text"
      placeholder="Filter by port, process, or PID"
      bind:value={query}
    />
    <div class="st-seg" role="group" aria-label="Protocol">
      <button class:active={protoFilter === "all"} onclick={() => (protoFilter = "all")}>All</button>
      <button class:active={protoFilter === "tcp"} onclick={() => (protoFilter = "tcp")}>TCP</button>
      <button class:active={protoFilter === "udp"} onclick={() => (protoFilter = "udp")}>UDP</button>
    </div>
    <button
      class="st-btn icon"
      title={portManager.loading ? "Refreshing…" : "Refresh now"}
      aria-label="Refresh"
      disabled={portManager.loading}
      onclick={() => portManager.load()}
    >
      <svg
        width="15"
        height="15"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
        class:spin={portManager.loading}
      >
        <path d="M20 12a8 8 0 1 1-2.3-5.7M20 4v5h-5" />
      </svg>
    </button>
    {#if portManager.value}
      <span class="count st-dim">
        {filtered.length === all.length ? all.length : `${filtered.length} of ${all.length}`} ports
      </span>
    {/if}
  </div>

  {#if portManager.error}
    <p class="st-note st-danger">{portManager.error}</p>
  {/if}

  <div class="list st-card">
    {#if !portManager.value}
      <div class="empty st-dim">{portManager.loading ? "Scanning…" : "Nothing loaded yet."}</div>
    {:else if filtered.length === 0}
      <div class="empty st-dim">No listening ports match.</div>
    {:else}
      {#each filtered as p (rowKey(p))}
        {@const busy = portManager.busyPid === p.pid && p.pid !== null}
        {@const locked = p.pid === null || !p.user_owned}
        <div class="row" class:locked>
          <span class="port">
            {#if p.scope === "all"}
              <span class="dot" title="Listening on all interfaces"></span>
            {/if}
            {p.port}
          </span>
          <span class="proto">{p.proto}</span>
          <span class="proc" title={p.cmdline ?? p.process ?? ""}>
            {p.process ?? "unknown"}
          </span>
          <span class="addr st-mono" title="{p.local_addr}:{p.port}">{p.local_addr}</span>
          <span class="pid">{p.pid ?? "–"}</span>
          <span class="actions">
            <button
              class="act force"
              disabled={locked || busy}
              title={killTooltip(p) || "Force kill (SIGKILL)"}
              aria-label="Force kill"
              onclick={() => kill(p, true)}>⚡</button
            >
            <button
              class="act"
              disabled={locked || busy}
              title={killTooltip(p) || "Stop (SIGTERM)"}
              aria-label="Kill"
              onclick={() => kill(p, false)}>{busy ? "…" : "✕"}</button
            >
          </span>
        </div>
      {/each}
    {/if}
  </div>
</div>

<style>
  .toolbar {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }
  .toolbar .st-input.search {
    flex: 1;
    width: auto;
    padding-block: 0.25rem;
    font-size: 0.85rem;
  }
  .toolbar .st-seg button {
    padding-block: 0.15rem;
    font-size: 0.78rem;
  }
  .count {
    font-size: 0.78rem;
    white-space: nowrap;
  }

  .spin {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .row {
    display: grid;
    grid-template-columns: 4.5rem 2.2rem minmax(0, 1fr) 9rem 4rem 3.6rem;
    align-items: center;
    column-gap: 0.75rem;
    height: 31px;
    padding: 0;
    border-bottom: 1px solid var(--border);
    font-size: 0.85rem;
  }
  .row:hover {
    background: var(--surface-active);
  }
  .port {
    position: relative;
    font-weight: 500;
    font-variant-numeric: tabular-nums;
  }
  .dot {
    position: absolute;
    left: -0.6rem;
    top: 50%;
    width: 6px;
    height: 6px;
    margin-top: -3px;
    border-radius: 50%;
    background: var(--warn);
  }
  .proto,
  .addr,
  .pid {
    color: var(--text-dim);
    font-size: 0.75rem;
  }
  .pid {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .proc,
  .addr {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row.locked .port,
  .row.locked .proc {
    color: var(--text-dim);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.15rem;
  }
  .act {
    border: 0;
    background: none;
    color: var(--text-dim);
    font-size: 0.75rem;
    line-height: 1;
    width: 1.5rem;
    height: 1.5rem;
    border-radius: 6px;
    cursor: pointer;
  }
  .act:hover:not(:disabled) {
    background: var(--surface-active);
    color: var(--danger);
  }
  .act:disabled {
    opacity: 0.35;
    cursor: not-allowed;
  }
  .act.force {
    opacity: 0;
  }
  .row:hover .act.force:not(:disabled) {
    opacity: 1;
  }
  .row:hover .act.force:disabled {
    opacity: 0.35;
  }

  .empty {
    padding: 0.75rem 0.5rem;
    font-size: 0.85rem;
  }
</style>
