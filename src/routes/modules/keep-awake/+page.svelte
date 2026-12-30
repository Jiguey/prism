<script lang="ts">
  import { onMount } from "svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import {
    keepAwake,
    DURATIONS,
    KEEP_AWAKE_ID,
    activeChip,
    durationLabel,
    fmtClock,
    nowSecs,
    parseUntil,
    statusText,
    type KeepAwakeSettings,
  } from "$lib/stores/mod_keep_awake.svelte";

  let now = $state(nowSecs());
  let untilInput = $state("");
  let saved = $state(false);
  /** Editable copy of the persisted settings. */
  let draft = $state<KeepAwakeSettings>({ default_minutes: 60, lid: false, notify_on_end: true });
  let loaded = $state(false);

  const status = $derived(modules.byId(KEEP_AWAKE_ID));
  const running = $derived(status?.running ?? false);
  const snap = $derived(keepAwake.status);
  const active = $derived(snap?.active ?? false);
  const current = $derived(activeChip(snap));
  const text = $derived(statusText(snap, now));
  const dirty = $derived(
    loaded &&
      (draft.default_minutes !== keepAwake.settings.default_minutes ||
        draft.lid !== keepAwake.settings.lid ||
        draft.notify_on_end !== keepAwake.settings.notify_on_end),
  );

  function clickChip(minutes: number) {
    if (active && current === minutes) keepAwake.stop();
    else keepAwake.start(minutes);
  }

  function startUntil() {
    const t = parseUntil(untilInput);
    if (t === null) {
      keepAwake.error = "Enter a time like 14:30";
      return;
    }
    keepAwake.startUntil(t);
  }

  function toggle(e: Event & { currentTarget: HTMLInputElement }) {
    if (e.currentTarget.checked) keepAwake.start(keepAwake.settings.default_minutes);
    else keepAwake.stop();
  }

  async function save() {
    saved = false;
    await keepAwake.saveSettings($state.snapshot(draft));
    if (!keepAwake.error) {
      saved = true;
      setTimeout(() => (saved = false), 2000);
    }
  }

  onMount(() => {
    if (!modules.value) modules.load();
    let unsub: (() => void) | null = null;
    (async () => {
      await keepAwake.loadSettings();
      draft = { ...keepAwake.settings };
      loaded = true;
      await keepAwake.load();
      unsub = await keepAwake.subscribe();
    })();
    const tick = setInterval(() => {
      now = nowSecs();
      // Fallback poll in case an event was missed (e.g. window was hidden).
      if (now % 15 === 0 && !document.hidden) keepAwake.load();
    }, 1000);
    return () => {
      clearInterval(tick);
      unsub?.();
      keepAwake.unsubscribe();
    };
  });
</script>

<div class="page">
  <h1>Keep Awake</h1>
  <p class="dim">
    Prevents the screen from dimming or locking and the system from sleeping for a chosen duration,
    or until you turn it off. Closing the lid still suspends unless the lid option is on.
  </p>

  {#if status && !status.enabled}
    <p class="notice">The module is disabled, so Keep Awake cannot be started. Enable it on the Modules page.</p>
  {:else if status && status.enabled && !status.running}
    <p class="notice">The module is enabled but not running{status.error ? `: ${status.error}` : "."}</p>
  {/if}
  {#if keepAwake.error}
    <p class="error">{keepAwake.error}</p>
  {/if}
  {#if modules.error}
    <p class="error">{modules.error}</p>
  {/if}

  <h2>Status</h2>
  <div class="card">
    <div class="row head">
      <div class="grow">
        <div class="status" class:on={active}>{text}</div>
        {#if snap?.active && snap.since !== null}
          <div class="sub">
            Started {fmtClock(snap.since)}{#if current !== null && current !== "until"}
              · {durationLabel(current)}{/if}
          </div>
        {/if}
      </div>
      <label class="switch" title={active ? "Turn off" : "Keep awake for the default duration"}>
        <input type="checkbox" checked={active} disabled={!running || keepAwake.busy} onchange={toggle} />
        <span></span>
      </label>
    </div>

    <div class="chips">
      {#each DURATIONS as d (d.minutes)}
        <button
          class="chip"
          class:active={active && current === d.minutes}
          disabled={!running || keepAwake.busy}
          onclick={() => clickChip(d.minutes)}
        >
          {d.label}
        </button>
      {/each}
    </div>
    <div class="row until">
      <span>Until</span>
      <input type="time" bind:value={untilInput} disabled={!running || keepAwake.busy} />
      <button class="btn" onclick={startUntil} disabled={!running || keepAwake.busy || !untilInput}>Start</button>
      {#if active && current === "until"}
        <span class="dim small">Running until a custom time; click the switch or a chip to change it.</span>
      {/if}
    </div>
    <p class="dim small">Click a chip to start. Click it again to stop. Picking another chip re-times the session.</p>

    {#if snap?.lid_error}
      <p class="error small">Could not take the lid lock: {snap.lid_error}</p>
    {:else if active && snap?.lid}
      <p class="dim small">The lid lock is held: closing the lid will not suspend.</p>
    {/if}
  </div>

  <h2>Settings</h2>
  <div class="settings">
    <label class="field">
      <span>Default duration</span>
      <span class="input">
        <input type="number" min="0" max="1440" step="5" bind:value={draft.default_minutes} disabled={!loaded} />
        <span class="unit">min</span>
      </span>
      <span class="hint">Used by the on/off switch here and in the tray. 0 means until you turn it off.</span>
    </label>

    <label class="check">
      <input type="checkbox" bind:checked={draft.notify_on_end} disabled={!loaded} />
      <span>
        <span class="label">Notify when it ends</span>
        <span class="hint">A desktop notification when a timed session expires.</span>
      </span>
    </label>

    <label class="check">
      <input type="checkbox" bind:checked={draft.lid} disabled={!loaded} />
      <span>
        <span class="label">Keep going with the lid closed</span>
        <span class="hint">
          Also blocks logind's lid-switch handling while awake (<code>systemd-inhibit --what=handle-lid-switch</code>).
          Depending on the distribution's polkit policy this may ask for the administrator password once per session;
          on Plasma the prompt is kept for a few minutes. If the lock cannot be taken, the status above says why.
          Applies immediately to a running session.
        </span>
      </span>
    </label>
  </div>

  <div class="actions">
    <button class="btn primary" onclick={save} disabled={!loaded || !dirty || keepAwake.busy}>
      {keepAwake.busy ? "Saving…" : "Save"}
    </button>
    {#if saved}
      <span class="saved">Saved</span>
    {/if}
  </div>

  <h2>How it works</h2>
  <p class="dim small">
    While awake, Prism holds <code>org.freedesktop.ScreenSaver</code> and
    <code>org.freedesktop.PowerManagement.Inhibit</code> inhibitions on their own D-Bus connections, plus a
    <code>systemd-inhibit --what=idle:sleep</code> lock. Everything is released when the timer runs out, when you turn
    it off, when the module is disabled, or if Prism quits.
  </p>
</div>

<style>
  .page {
    max-width: 760px;
  }
  .dim {
    color: var(--text-dim);
    font-size: 0.9rem;
  }
  .small {
    font-size: 0.8rem;
    margin-top: 0.4rem;
  }
  h2 {
    margin: 1.5rem 0 0.6rem;
    font-size: 1rem;
    color: var(--text-dim);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .notice {
    font-size: 0.86rem;
    padding: 0.5rem 0.75rem;
    border-radius: 8px;
    border: 1px solid color-mix(in srgb, var(--warn) 50%, var(--border));
    background: color-mix(in srgb, var(--warn) 10%, transparent);
  }
  .error {
    color: var(--danger);
  }
  code {
    font-size: 0.85em;
  }

  .card {
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--surface);
    padding: 0.9rem 1.1rem;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }
  .row.head {
    padding-bottom: 0.75rem;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .status {
    font-size: 1.1rem;
    font-variant-numeric: tabular-nums;
  }
  .status.on {
    font-weight: 600;
    color: var(--accent);
  }
  .sub {
    font-size: 0.8rem;
    color: var(--text-dim);
    margin-top: 0.15rem;
  }

  .switch {
    position: relative;
    width: 50px;
    height: 28px;
    flex-shrink: 0;
  }
  .switch input {
    opacity: 0;
    width: 0;
    height: 0;
    position: absolute;
  }
  .switch span {
    position: absolute;
    inset: 0;
    border-radius: 999px;
    background: var(--surface-active);
    cursor: pointer;
    transition: background 0.15s;
  }
  .switch span::before {
    content: "";
    position: absolute;
    width: 24px;
    height: 24px;
    left: 2px;
    top: 2px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.3);
    transition: transform 0.15s;
  }
  .switch input:checked + span {
    background: var(--accent);
  }
  .switch input:checked + span::before {
    transform: translateX(22px);
  }
  .switch input:disabled + span {
    opacity: 0.5;
    cursor: default;
  }

  .chips {
    display: grid;
    grid-template-columns: repeat(7, 1fr);
    gap: 0.5rem;
    padding: 0.3rem 0;
  }
  .chip {
    font: inherit;
    font-size: 0.95rem;
    font-weight: 600;
    padding: 0.6rem 0.4rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    cursor: pointer;
  }
  .chip:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  .chip.active {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }
  .chip:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .until {
    margin-top: 0.6rem;
    font-size: 0.9rem;
  }
  .until input {
    font: inherit;
    font-size: 0.9rem;
    padding: 0.35rem 0.5rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
  }

  .settings {
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
  }
  .field {
    display: grid;
    grid-template-columns: 160px auto;
    align-items: center;
    gap: 0.25rem 0.75rem;
    font-size: 0.9rem;
  }
  .field .hint {
    grid-column: 1 / -1;
  }
  .input {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
  }
  .input input {
    width: 5.2em;
    padding: 0.35rem 0.5rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    font: inherit;
    font-size: 0.9rem;
    text-align: right;
  }
  .unit {
    font-size: 0.8rem;
    color: var(--text-dim);
  }
  .check {
    display: flex;
    align-items: flex-start;
    gap: 0.6rem;
    cursor: pointer;
    font-size: 0.9rem;
  }
  .check input {
    margin-top: 0.2rem;
  }
  .check > span {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }
  .label {
    font-weight: 600;
  }
  .hint {
    font-size: 0.8rem;
    color: var(--text-dim);
  }

  .actions {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin-top: 1.25rem;
  }
  .saved {
    font-size: 0.82rem;
    color: var(--ok);
  }
  .btn {
    font: inherit;
    font-size: 0.82rem;
    padding: 0.35rem 0.8rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    cursor: pointer;
  }
  .btn:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .btn.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }
</style>
