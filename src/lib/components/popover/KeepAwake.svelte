<script lang="ts">
  import { onMount } from "svelte";
  import {
    api,
    DURATIONS,
    activeChip,
    nowSecs,
    parseUntil,
    statusText,
    withDefaults,
    type KeepAwakePopoverState,
    type KeepAwakeSettings,
  } from "$lib/stores/mod_keep_awake.svelte";

  // The prop is called `state` (host contract); alias it locally so it does
  // not shadow the `$state` rune.
  let { state: snap, onchange }: { state: KeepAwakePopoverState | null; onchange?: () => void } = $props();

  let now = $state(nowSecs());
  let settings = $state<KeepAwakeSettings>(withDefaults(null));
  let options = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);

  const active = $derived(snap?.active ?? false);
  const text = $derived(statusText(snap, now));
  const current = $derived(activeChip(snap));
  const lidOn = $derived(snap ? snap.lid : settings.lid);

  async function run(fn: () => Promise<unknown>) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await fn();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
      onchange?.();
    }
  }

  function clickChip(minutes: number) {
    if (active && current === minutes) run(api.stop);
    else run(() => api.start(minutes));
  }

  function clickUntil() {
    if (active && current === "until") {
      run(api.stop);
      return;
    }
    const raw = prompt("Until what time? (HH:MM)");
    if (raw === null || raw.trim() === "") return;
    const t = parseUntil(raw);
    if (t === null) {
      error = "Enter a time like 14:30";
      return;
    }
    run(() => api.startUntil(t));
  }

  function toggle(e: Event & { currentTarget: HTMLInputElement }) {
    if (e.currentTarget.checked) run(() => api.start(settings.default_minutes));
    else run(api.stop);
  }

  function setNotify(v: boolean) {
    settings.notify_on_end = v;
    run(() => api.saveSettings($state.snapshot(settings)));
  }

  function setLid(v: boolean) {
    settings.lid = v;
    run(() => api.setLid(v));
  }

  onMount(() => {
    const t = setInterval(() => (now = nowSecs()), 1000);
    api
      .getSettings()
      .then((s) => (settings = s))
      .catch(() => {});
    return () => clearInterval(t);
  });
</script>

<div class="pv-card">
  <div class="pv-row">
    <div class="pv-grow status" class:on={active}>{text}</div>
    <label class="pv-switch" title={active ? "Turn off" : "Keep awake"}>
      <input type="checkbox" checked={active} disabled={busy} onchange={toggle} />
      <span></span>
    </label>
  </div>

  <div class="pv-chips">
    {#each DURATIONS as d (d.minutes)}
      <button
        class="pv-chip"
        class:active={active && current === d.minutes}
        disabled={busy}
        onclick={() => clickChip(d.minutes)}
        title={d.minutes === 0 ? "Until you turn it off" : `Keep awake for ${d.label}`}
      >
        {d.label}
      </button>
    {/each}
    <button
      class="pv-chip"
      class:active={active && current === "until"}
      disabled={busy}
      onclick={clickUntil}
      title="Keep awake until a time of day"
    >
      ⏱ Until…
    </button>
  </div>
  <div class="pv-hint">Click a chip to start. Click it again to stop.</div>
  {#if error}
    <div class="pv-hint err">{error}</div>
  {/if}

  <button class="pv-disclosure" class:open={options} onclick={() => (options = !options)}>Options</button>
  {#if options}
    <div class="pv-row">
      <div class="pv-grow">Notify when it ends</div>
      <label class="pv-switch">
        <input
          type="checkbox"
          checked={settings.notify_on_end}
          disabled={busy}
          onchange={(e) => setNotify(e.currentTarget.checked)}
        />
        <span></span>
      </label>
    </div>
  {/if}

  <div class="pv-divider"></div>

  <div class="pv-row">
    <div class="pv-grow">
      <div>Keep going with the lid closed</div>
      {#if snap?.lid_error}
        <div class="pv-sub err">Could not take the lid lock: {snap.lid_error}</div>
      {:else}
        <div class="pv-sub">May ask for the administrator password once</div>
      {/if}
    </div>
    <label class="pv-switch">
      <input type="checkbox" checked={lidOn} disabled={busy} onchange={(e) => setLid(e.currentTarget.checked)} />
      <span></span>
    </label>
  </div>
</div>

<style>
  .status {
    font-variant-numeric: tabular-nums;
  }
  .status.on {
    font-weight: 600;
  }
  .err {
    color: var(--danger);
  }
</style>
