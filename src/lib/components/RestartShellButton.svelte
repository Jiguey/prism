<script lang="ts">
  import { iconThemes } from "$lib/stores/iconThemes.svelte";
</script>

<button
  class="restart"
  disabled={iconThemes.restartingShell}
  onclick={() => iconThemes.restartShell()}
>
  {iconThemes.restartingShell ? "Restarting…" : "Restart desktop"}
</button>

<style>
  .restart {
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--bg);
    color: var(--text-dim);
    padding: 0.5rem 1.3rem;
    font-size: 1rem;
    font-weight: 600;
    cursor: pointer;
    white-space: nowrap;
  }

  .restart:not(:disabled):hover {
    background: var(--surface-hover);
  }

  .restart:disabled {
    opacity: 0.6;
    cursor: default;
  }
</style>
