<script lang="ts">
  import { fmtCpu, fmtMem, killProcess, type ProcessesPopoverState } from "$lib/stores/mod_processes.svelte";

  interface Props {
    /** `Processes::popover_state()` payload. */
    state: ProcessesPopoverState | null | undefined;
    /** Called after a kill was sent so the host can refresh its snapshot. */
    onchange?: () => void;
  }

  // The prop is named `state` by the popover contract; alias it locally so
  // it doesn't shadow the `$state` rune.
  let { state: snap, onchange }: Props = $props();

  const top = $derived((snap?.top ?? []).slice(0, 6));
  const count = $derived(snap?.count ?? 0);

  let busyPid = $state<number | null>(null);
  let error = $state<string | null>(null);

  async function kill(pid: number) {
    busyPid = pid;
    error = null;
    try {
      await killProcess(pid, false, true);
      // Let the backend re-sample before the host re-reads the snapshot.
      await new Promise((r) => setTimeout(r, 400));
      onchange?.();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busyPid = null;
    }
  }
</script>

<div class="widget">
  <div class="pv-card">
    {#if top.length === 0}
      <div class="pv-row"><span class="pv-sub">Sampling…</span></div>
    {:else}
      {#each top as p (p.pid)}
        <div class="pv-row proc">
          <span class="name" title="pid {p.pid}">{p.name}</span>
          <span class="pv-value cpu">{fmtCpu(p.cpu_percent)}</span>
          <span class="mem">{fmtMem(p.mem_bytes)}</span>
          <button
            class="kill"
            disabled={!p.user_owned || busyPid === p.pid}
            title={p.user_owned ? `Stop ${p.name}` : "Not owned by you"}
            aria-label="Stop {p.name}"
            onclick={() => kill(p.pid)}
          >
            ×
          </button>
        </div>
      {/each}
    {/if}
  </div>
  <div class="pv-hint foot">
    {count} {count === 1 ? "process" : "processes"}
    {#if error}
      <span class="error"> · {error}</span>
    {/if}
  </div>
</div>

<style>
  .widget {
    max-height: 230px;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .pv-row.proc {
    padding: 0.3rem 0;
    font-size: 0.84rem;
    gap: 0.5rem;
  }

  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .cpu {
    min-width: 3.6em;
    text-align: right;
  }

  .mem {
    min-width: 4.5em;
    text-align: right;
    color: var(--text-dim);
    font-variant-numeric: tabular-nums;
  }

  .kill {
    font: inherit;
    line-height: 1;
    width: 1.3rem;
    height: 1.3rem;
    padding: 0;
    border-radius: 4px;
    border: 1px solid transparent;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
    flex-shrink: 0;
  }

  .kill:hover:not(:disabled) {
    color: var(--danger);
    border-color: var(--danger);
  }

  .kill:disabled {
    opacity: 0.3;
    cursor: not-allowed;
  }

  .foot {
    padding: 0.35rem 0.2rem 0;
  }

  .error {
    color: var(--danger);
  }
</style>
