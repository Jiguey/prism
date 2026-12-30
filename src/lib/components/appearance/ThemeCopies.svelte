<script lang="ts">
  import { onMount } from "svelte";
  import { themeCopies } from "$lib/stores/themeCopies.svelte";

  onMount(() => themeCopies.load());

  const when = (s: number) => (s ? new Date(s * 1000).toLocaleString() : "");
  let confirmUse = $state<string | null>(null);
</script>

<div class="st-card">
  <div class="group-head">
    <span class="group-name">Saved theme copies</span>
    <span class="st-dim">{themeCopies.value?.length ?? 0}</span>
  </div>
  <div class="st-row">
    <div class="st-main">
      <div class="st-sub">
        Every Apply above also saves a numbered copy of your Plasma theme here. Restart the desktop to see the change.
        Copies are restore points: nothing switches to one unless you choose it.
      </div>
    </div>
  </div>
  {#if themeCopies.error}<p class="st-danger">{themeCopies.error}</p>{/if}
  {#each themeCopies.value ?? [] as c (c.dir_name)}
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">{c.label}{#if c.active} <span class="now">in use</span>{/if}</div>
        <div class="st-sub">{when(c.saved_at)}</div>
      </div>
      {#if confirmUse === c.dir_name}
        <span class="st-sub">Switching themes can upset Configure Panel.</span>
        <button class="st-btn quiet" onclick={() => (confirmUse = null)}>Cancel</button>
        <button
          class="st-btn primary"
          disabled={themeCopies.busy !== null}
          onclick={async () => {
            await themeCopies.use(c);
            confirmUse = null;
          }}>Switch anyway</button>
      {:else}
        <button class="st-btn" disabled={c.active || themeCopies.busy !== null} onclick={() => (confirmUse = c.dir_name)}>Use this copy</button>
        <button class="st-btn quiet" disabled={c.active || themeCopies.busy !== null} onclick={() => themeCopies.remove(c)}>Delete</button>
      {/if}
    </div>
  {:else}
    <div class="st-row"><div class="st-main"><div class="st-sub">None yet. Apply a change above to save the first one.</div></div></div>
  {/each}
</div>

<style>
  .group-head {
    display: flex;
    align-items: center;
    gap: 0.7rem;
    padding: 0.8rem 0 0.3rem;
  }
  .group-name {
    font-weight: 700;
    flex: 1;
  }
  .now {
    font-size: 0.7rem;
    color: var(--ok);
    font-weight: 600;
  }
</style>
