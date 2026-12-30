<script lang="ts">
  import {
    controlsApi,
    type ControlValue,
    type ControlsPopoverItem,
    type ControlsPopoverState,
  } from "$lib/stores/mod_controls.svelte";

  let { state: snap, onchange }: { state: ControlsPopoverState | null; onchange?: () => void } = $props();

  let busy = $state(false);
  let error = $state<string | null>(null);
  // Optimistic slider text while dragging.
  let drag = $state<Record<string, number>>({});

  const items = $derived(snap?.items ?? []);

  async function apply(id: string, value: ControlValue) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await controlsApi.set(id, value);
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
      onchange?.();
    }
  }

  async function commitRange(it: ControlsPopoverItem, v: number) {
    await apply(it.id, v);
    delete drag[it.id];
  }
</script>

<div class="pv-card">
  {#each items as it (it.id)}
    <div class="pv-row">
      <div class="pv-grow">{it.label}</div>
      {#if it.kind === "bool"}
        <label class="pv-switch">
          <input
            type="checkbox"
            checked={it.value === true}
            disabled={busy}
            onchange={(e) => apply(it.id, e.currentTarget.checked)}
          />
          <span></span>
        </label>
      {:else if it.kind === "choice" && it.choices && it.choices.length <= 3}
        <div class="pv-chips">
          {#each it.choices as c (c.value)}
            <button
              class="pv-chip"
              class:active={it.value === c.value}
              disabled={busy}
              onclick={() => apply(it.id, c.value)}>{c.label}</button
            >
          {/each}
        </div>
      {:else if it.kind === "choice" && it.choices}
        <select
          class="pv-chip"
          value={it.value as string}
          disabled={busy}
          onchange={(e) => apply(it.id, e.currentTarget.value)}
        >
          {#each it.choices as c (c.value)}<option value={c.value}>{c.label}</option>{/each}
        </select>
      {:else}
        <input
          type="range"
          min={it.min ?? 0}
          max={it.max ?? 100}
          step={it.step ?? 1}
          value={drag[it.id] ?? (it.value as number)}
          disabled={busy}
          oninput={(e) => (drag[it.id] = e.currentTarget.valueAsNumber)}
          onchange={(e) => commitRange(it, e.currentTarget.valueAsNumber)}
        />
        <span class="pv-value">{Math.round((drag[it.id] ?? (it.value as number)) * 100) / 100}</span>
      {/if}
    </div>
  {/each}
  {#if error}<div class="pv-row"><div class="pv-grow">{error}</div></div>{/if}
</div>
