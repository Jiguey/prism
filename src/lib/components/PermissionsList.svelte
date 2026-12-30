<script lang="ts">
  import { onMount } from "svelte";
  import { modules, permissions } from "$lib/stores/modules.svelte";
  import { permissionLabel } from "$lib/types/modules";
  import "$lib/components/settings/settings.css";

  onMount(() => {
    permissions.load();
    if (!modules.value) modules.load();
  });

  function nameOf(id: string) {
    return modules.byId(id)?.manifest.name ?? id;
  }

  /** Allowed while any installed feature that needs it is switched on. */
  const allowed = (ids: string[]) => ids.some((id) => modules.byId(id)?.enabled);
  async function setAllowed(ids: string[], on: boolean) {
    for (const id of ids) {
      if (modules.byId(id)?.enabled !== on) await modules.setEnabled(id, on);
    }
    await permissions.load();
  }

  const inUse = $derived((permissions.value ?? []).filter((p) => p.used_by.length > 0));
  const unused = $derived((permissions.value ?? []).filter((p) => p.used_by.length === 0));
</script>

<p class="st-lead">
  Allow or revoke what features may do. Revoking a permission switches off every installed feature
  that needs it (nothing is uninstalled); allowing it switches them back on.
</p>

{#if permissions.error}
  <p class="st-danger">{permissions.error}</p>
{:else if !permissions.value}
  <p class="st-dim">Loading…</p>
{:else}
  <div class="st-card">
    {#each inUse as p, i (i)}
      {@const on = allowed(p.used_by)}
      {@const busy = p.used_by.some((id) => modules.busyId === id)}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">{permissionLabel(p.permission)}</div>
          <div class="st-sub">{p.explanation}</div>
          <div class="chips">
            {#each p.used_by as id (id)}<span class="chip" class:off={!modules.byId(id)?.enabled}>{nameOf(id)}</span>{/each}
          </div>
        </div>
        <label class="st-switch" title={on ? "Revoke" : "Allow"}>
          <input type="checkbox" checked={on} disabled={busy} onchange={(e) => setAllowed(p.used_by, e.currentTarget.checked)} />
          <span></span>
        </label>
      </div>
    {:else}
      <div class="st-row"><div class="st-main st-dim">No features installed.</div></div>
    {/each}
  </div>

  {#if unused.length}
    <div class="st-section">Needed by features you haven't installed</div>
    <div class="st-card dim">
      {#each unused as p, i (i)}
        <div class="st-row">
          <div class="st-main">
            <div class="st-title">{permissionLabel(p.permission)}</div>
            <div class="st-sub">{p.explanation}</div>
            <div class="chips">
              {#each p.declared_by_uninstalled as id (id)}<span class="chip">{nameOf(id)}</span>{/each}
            </div>
          </div>
        </div>
      {/each}
    </div>
  {/if}
{/if}

<style>
  .chips {
    display: flex;
    gap: 0.3rem;
    flex-wrap: wrap;
    margin-top: 0.4rem;
  }
  .chip.off {
    opacity: 0.45;
    text-decoration: line-through;
  }
  .chip {
    font-size: 0.75rem;
    padding: 0.15rem 0.55rem;
    border-radius: 999px;
    background: var(--surface-active);
  }
  .dim {
    opacity: 0.65;
  }
</style>
