<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { formatCheckedAt, type UpdatesPopoverState } from "$lib/stores/mod_updates.svelte";

  // The prop is called `state` (host contract); alias it locally so it does
  // not shadow the `$state` rune.
  let { state: popState, onchange }: { state: UpdatesPopoverState | null; onchange?: () => void } =
    $props();

  let checking = $state(false);
  let error = $state<string | null>(null);

  const s = $derived(
    popState ?? { total: 0, pacman: 0, aur: 0, flatpak: 0, checked_at: null, top: [], errors: [] },
  );

  async function check() {
    if (checking) return;
    checking = true;
    error = null;
    try {
      await invoke("updates_check_now");
      onchange?.();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      checking = false;
    }
  }

  async function upgradeAll() {
    error = null;
    try {
      await invoke("updates_run_upgrade", { what: "all" });
      onchange?.();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }
</script>

<div class="widget">
  <div class="row">
    <span class="headline" class:none={s.total === 0}>
      {s.total} {s.total === 1 ? "update" : "updates"}
    </span>
    <span class="breakdown">(pacman {s.pacman} · aur {s.aur} · flatpak {s.flatpak})</span>
  </div>
  <div class="top" title={s.top.join(", ")}>
    {#if error}
      <span class="error">{error}</span>
    {:else if s.errors.length && s.total === 0}
      <span class="warn">{s.errors[0]}</span>
    {:else if s.top.length}
      {s.top.join(", ")}{s.total > s.top.length ? ", …" : ""}
    {:else}
      Up to date · checked {formatCheckedAt(s.checked_at)}
    {/if}
  </div>
  <div class="row buttons">
    <button disabled={checking} onclick={check}>{checking ? "Checking…" : "Check"}</button>
    <button class="primary" disabled={s.total === 0} onclick={upgradeAll}>Upgrade all</button>
    <span class="checked">{formatCheckedAt(s.checked_at)}</span>
  </div>
</div>

<style>
  .widget {
    max-height: 110px;
    box-sizing: border-box;
    font-size: 0.8rem;
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    padding: 0.4rem 0;
  }
  .row {
    display: flex;
    align-items: baseline;
    gap: 0.4rem;
    min-width: 0;
  }
  .headline {
    font-weight: 600;
    color: var(--warn);
    white-space: nowrap;
  }
  .headline.none {
    color: var(--ok);
  }
  .breakdown {
    color: var(--text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .top {
    color: var(--text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    font-family: monospace;
    font-size: 0.75rem;
  }
  .buttons {
    align-items: center;
  }
  button {
    font: inherit;
    font-size: 0.75rem;
    padding: 0.25rem 0.6rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    cursor: pointer;
  }
  button:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  button.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }
  .checked {
    margin-left: auto;
    color: var(--text-dim);
    font-size: 0.72rem;
    white-space: nowrap;
  }
  .error {
    color: var(--danger);
    font-family: inherit;
  }
  .warn {
    color: var(--warn);
    font-family: inherit;
  }
</style>
