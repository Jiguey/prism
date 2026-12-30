<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { formatBytes, type CleanerPopoverState } from "$lib/stores/mod_cleaner.svelte";

  // The prop is called `state` (the popover host passes `{ state }`); bind it
  // under another local name so it doesn't shadow the `$state` rune.
  let { state: popState, onchange }: { state: CleanerPopoverState | null; onchange?: () => void } =
    $props();

  let scanning = $state(false);
  let error = $state<string | null>(null);

  const s = $derived(popState ?? { reclaimable_bytes: null, orphans: null, last_scan: null });

  async function scan() {
    scanning = true;
    error = null;
    try {
      await invoke("cleaner_scan");
      onchange?.();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      scanning = false;
    }
  }
</script>

<div class="widget">
  <div class="info">
    <div class="line">
      <span class="label">Reclaimable:</span>
      <strong>{s.reclaimable_bytes == null ? "not scanned" : formatBytes(s.reclaimable_bytes)}</strong>
    </div>
    <div class="line dim">
      {#if error}
        <span class="error">{error}</span>
      {:else if s.orphans == null}
        Run a scan to see what can be cleaned.
      {:else}
        {s.orphans} orphaned package{s.orphans === 1 ? "" : "s"}
        {#if s.last_scan}
          · scanned {new Date(s.last_scan * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}
        {/if}
      {/if}
    </div>
  </div>
  <button class="btn" disabled={scanning} onclick={scan}>{scanning ? "Scanning…" : "Scan"}</button>
</div>

<style>
  .widget {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    max-height: 90px;
    font-size: 0.8rem;
  }
  .info {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }
  .line {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .label {
    color: var(--text-dim);
    margin-right: 0.3rem;
  }
  .dim {
    color: var(--text-dim);
  }
  .error {
    color: var(--danger);
  }
  .btn {
    font: inherit;
    font-size: 0.8rem;
    padding: 0.3rem 0.7rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    cursor: pointer;
    flex-shrink: 0;
  }
  .btn:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
