<script lang="ts">
  import {
    killPort,
    type PortEntry,
    type PortManagerPopoverState,
  } from "$lib/stores/mod_port_manager.svelte";

  interface Props {
    /** `PortManager::popover_state()` payload. */
    state: PortManagerPopoverState | null | undefined;
    /** Called after a kill was sent so the host can refresh its snapshot. */
    onchange?: () => void;
  }

  // The prop is named `state` by the popover contract; alias it locally so
  // it doesn't shadow the `$state` rune.
  let { state: snapshot, onchange }: Props = $props();

  const ports = $derived((snapshot?.ports ?? []).slice(0, 8));
  const count = $derived(snapshot?.count ?? 0);

  let busyPid = $state<number | null>(null);
  let error = $state<string | null>(null);

  function locked(p: PortEntry) {
    return p.pid === null || !p.user_owned;
  }

  function tooltip(p: PortEntry, force: boolean) {
    if (locked(p)) return "Not owned by you";
    return force ? `Force kill ${p.process ?? p.pid}` : `Stop ${p.process ?? p.pid}`;
  }

  async function kill(p: PortEntry, force: boolean) {
    if (p.pid === null || locked(p)) return;
    const name = p.process ?? `pid ${p.pid}`;
    const what = force ? "Force kill (SIGKILL)" : "Stop (SIGTERM)";
    if (!confirm(`${what} ${name} (pid ${p.pid}) on ${p.proto} port ${p.port}?`)) return;
    busyPid = p.pid;
    error = null;
    try {
      await killPort(p.pid, force);
      onchange?.();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busyPid = null;
    }
  }
</script>

<div class="pv-card widget">
  {#if ports.length === 0}
    <div class="pv-hint">Nothing is listening.</div>
  {:else}
    {#each ports as p (`${p.proto}|${p.local_addr}|${p.port}|${p.pid ?? "-"}`)}
      <div
        class="row"
        class:locked={locked(p)}
        title="{p.proto} {p.local_addr}:{p.port}{p.pid !== null ? ` · pid ${p.pid}` : ''}{p.cmdline ? `\n${p.cmdline}` : ''}"
      >
        <span class="port">{p.port}</span>
        <span class="proc">{p.process ?? "unknown"}</span>
        <button
          class="act"
          disabled={locked(p) || busyPid === p.pid}
          title={tooltip(p, false)}
          aria-label={tooltip(p, false)}
          onclick={(e) => kill(p, e.shiftKey)}>✕</button
        >
      </div>
    {/each}
    {#if count > ports.length}
      <div class="pv-hint">+{count - ports.length} more in Port Manager</div>
    {/if}
  {/if}
  {#if error}
    <div class="pv-hint error">{error}</div>
  {/if}
</div>

<style>
  .widget {
    max-height: 260px;
    overflow-y: auto;
  }
  .row {
    display: grid;
    grid-template-columns: 3.2rem minmax(0, 1fr) auto;
    align-items: center;
    gap: 0.5rem;
    height: 28px;
    font-size: 0.82rem;
  }
  .port {
    font-weight: 500;
    font-variant-numeric: tabular-nums;
  }
  .proc {
    color: var(--text-dim);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row.locked .port {
    color: var(--text-dim);
  }
  .act {
    border: 0;
    background: none;
    color: var(--text-dim);
    width: 1.4rem;
    height: 1.4rem;
    border-radius: 6px;
    font-size: 0.75rem;
    cursor: pointer;
  }
  .act:hover:not(:disabled) {
    background: var(--pv-chip);
    color: var(--danger);
  }
  .act:disabled {
    opacity: 0.35;
    cursor: not-allowed;
  }
  .error {
    color: var(--danger);
  }
</style>
