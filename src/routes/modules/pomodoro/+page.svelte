<script lang="ts">
  import { onMount } from "svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import {
    fmtClock,
    localDate,
    phaseMinutes,
    PHASE_LABEL,
    PHASE_PHRASE,
    pomodoro,
    progressAt,
    remainingAt,
    withDefaults,
    type Phase,
    type PomodoroSettings,
  } from "$lib/stores/mod_pomodoro.svelte";

  const PRESETS = [15, 25, 45, 60];
  const HISTORY_DAYS = 14;

  let settings = $state<PomodoroSettings>(withDefaults(null));
  let loaded = $state(false);
  let saved = $state(false);
  let loadError = $state<string | null>(null);
  let now = $state(Date.now());

  const status = $derived(modules.byId("pomodoro"));
  const saving = $derived(modules.busyId === "pomodoro");
  const s = $derived(pomodoro.snapshot);
  const idle = $derived(!s || s.phase === "idle");
  const remaining = $derived(s ? remainingAt(s, now) : 0);
  const progress = $derived(s ? progressAt(s, now) : 0);
  const tone = $derived(!s || s.phase === "idle" ? "idle" : s.phase === "work" ? "work" : "break");

  const dots = $derived.by(() => {
    if (!s) return [];
    const n = Math.max(1, s.cycles_before_long);
    return Array.from({ length: n }, (_, i) => i < s.cycle_position);
  });

  const hint = $derived.by(() => {
    if (!s) return "";
    if (!s.running) return "The module is not running, so the timer cannot tick.";
    if (s.phase === "idle") {
      return `Next: ${PHASE_PHRASE[s.next_phase]} (${phaseMinutes(s.settings, s.next_phase)} min)`;
    }
    const after: Phase =
      s.phase === "work" ? (s.cycle_position + 1 >= s.cycles_before_long ? "long_break" : "short_break") : "work";
    const auto = s.phase === "work" ? s.settings.auto_start_breaks : s.settings.auto_start_work;
    return `Then: ${PHASE_PHRASE[after]} (${phaseMinutes(s.settings, after)} min)${auto ? " · starts automatically" : " · starts manually"}`;
  });

  /** The last 14 days, oldest first, with 0 for days without sessions. */
  const days = $derived.by(() => {
    const byDate = new Map(pomodoro.history.map((d) => [d.date, d.sessions]));
    const out: { date: string; label: string; sessions: number; today: boolean }[] = [];
    for (let i = HISTORY_DAYS - 1; i >= 0; i--) {
      const d = new Date();
      d.setHours(12, 0, 0, 0);
      d.setDate(d.getDate() - i);
      const date = localDate(d);
      out.push({
        date,
        label: d.toLocaleDateString(undefined, { weekday: "short", day: "numeric" }),
        sessions: byDate.get(date) ?? 0,
        today: i === 0,
      });
    }
    // Today's bar reflects the live counter even before the file is re-read.
    if (s && out.length) out[out.length - 1].sessions = Math.max(out[out.length - 1].sessions, s.completed_work_sessions_today);
    return out;
  });
  const maxSessions = $derived(Math.max(1, ...days.map((d) => d.sessions)));
  const totalSessions = $derived(days.reduce((a, d) => a + d.sessions, 0));

  async function refresh() {
    await pomodoro.load();
    await pomodoro.loadHistory();
  }

  async function run(fn: () => Promise<unknown>) {
    await fn();
    await pomodoro.loadHistory();
  }

  async function save() {
    saved = false;
    await modules.setSettings("pomodoro", $state.snapshot(settings));
    if (!modules.error) {
      saved = true;
      setTimeout(() => (saved = false), 2000);
      await pomodoro.load();
    }
  }

  onMount(() => {
    if (!modules.value) modules.load();
    (async () => {
      try {
        settings = withDefaults(await modules.getSettings<Partial<PomodoroSettings>>("pomodoro"));
      } catch (err) {
        loadError = err instanceof Error ? err.message : String(err);
      } finally {
        loaded = true;
      }
      await refresh();
    })();
    const tick = setInterval(() => (now = Date.now()), 1000);
    const poll = setInterval(() => pomodoro.load(), 2000);
    return () => {
      clearInterval(tick);
      clearInterval(poll);
    };
  });
</script>

<div class="page">
  <h1>Pomodoro</h1>
  <p class="dim">
    Work in focused sessions with short breaks in between and a longer break after every few sessions.
    A desktop notification marks the end of each phase.
  </p>

  {#if status && !status.enabled}
    <p class="notice">The module is disabled, so the timer cannot run. Enable it on the Modules page.</p>
  {:else if status && status.enabled && !status.running}
    <p class="notice">The module is enabled but not running{status.error ? `: ${status.error}` : "."}</p>
  {/if}

  {#if loadError}
    <p class="error">{loadError}</p>
  {/if}
  {#if modules.error}
    <p class="error">{modules.error}</p>
  {/if}
  {#if pomodoro.error}
    <p class="error">{pomodoro.error}</p>
  {/if}

  <div class="timer {tone}">
    <div class="timer-head">
      <span class="phase">{s ? PHASE_LABEL[s.phase] : "Idle"}{s?.paused ? " · paused" : ""}</span>
      <span class="dots" title="Work sessions until the long break">
        {#each dots as filled, i (i)}<i class:filled></i>{/each}
      </span>
    </div>
    <div class="clock">{fmtClock(remaining)}</div>
    <div class="bar"><i style="width: {progress}%"></i></div>
    <div class="hint">{hint}</div>

    {#if idle}
      <div class="presets">
        {#each PRESETS as m (m)}
          <button
            class="chip"
            class:active={m === s?.work_mins}
            disabled={!s?.running}
            onclick={() => run(() => pomodoro.start("work", m))}
          >
            {m} min
          </button>
        {/each}
        <button class="chip break" disabled={!s?.running} onclick={() => run(() => pomodoro.start("short_break"))}>
          Break {settings.short_break_mins} min
        </button>
      </div>
    {:else}
      <div class="controls">
        {#if s?.paused}
          <button class="btn primary" onclick={() => run(() => pomodoro.resume())}>Resume</button>
        {:else}
          <button class="btn" onclick={() => run(() => pomodoro.pause())}>Pause</button>
        {/if}
        <button class="btn" onclick={() => run(() => pomodoro.skip())}>Skip</button>
        <button class="btn danger" onclick={() => run(() => pomodoro.reset())}>Reset</button>
      </div>
    {/if}

    <div class="today">
      Today: <b>{s?.completed_work_sessions_today ?? 0}</b>
      {(s?.completed_work_sessions_today ?? 0) === 1 ? "session" : "sessions"}
    </div>
  </div>

  <h2>Settings</h2>
  <div class="fields">
    <label>
      <span>Work session</span>
      <span class="input">
        <input type="number" min="1" max="180" step="1" bind:value={settings.work_mins} disabled={!loaded} />
        <span class="unit">min</span>
      </span>
    </label>
    <label>
      <span>Short break</span>
      <span class="input">
        <input type="number" min="1" max="60" step="1" bind:value={settings.short_break_mins} disabled={!loaded} />
        <span class="unit">min</span>
      </span>
    </label>
    <label>
      <span>Long break</span>
      <span class="input">
        <input type="number" min="1" max="120" step="1" bind:value={settings.long_break_mins} disabled={!loaded} />
        <span class="unit">min</span>
      </span>
    </label>
    <label>
      <span>Long break after</span>
      <span class="input">
        <input type="number" min="1" max="12" step="1" bind:value={settings.cycles_before_long} disabled={!loaded} />
        <span class="unit">sessions</span>
      </span>
    </label>
  </div>
  <div class="checks">
    <label class="check">
      <input type="checkbox" bind:checked={settings.auto_start_breaks} disabled={!loaded} />
      <span>Start breaks automatically when a work session ends</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={settings.auto_start_work} disabled={!loaded} />
      <span>Start the next work session automatically when a break ends</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={settings.notify} disabled={!loaded} />
      <span>Send a desktop notification when a phase ends</span>
    </label>
  </div>
  <p class="dim small">
    Changing the lengths affects the next phase; a running phase keeps its length. Saving while a timer runs does not interrupt it.
  </p>

  <div class="actions">
    <button class="btn primary" onclick={save} disabled={!loaded || saving}>
      {saving ? "Saving…" : "Save"}
    </button>
    {#if saved}
      <span class="saved">Saved</span>
    {/if}
  </div>

  <div class="history-head">
    <h2>Last {HISTORY_DAYS} days</h2>
    <span class="dim small">{totalSessions} {totalSessions === 1 ? "session" : "sessions"}</span>
  </div>
  <div class="days">
    {#each days as d (d.date)}
      <div class="day" class:today={d.today} title="{d.date}: {d.sessions} {d.sessions === 1 ? 'session' : 'sessions'}">
        <span class="day-label">{d.label}</span>
        <span class="day-bar"><i style="width: {(d.sessions / maxSessions) * 100}%"></i></span>
        <span class="day-count">{d.sessions || "–"}</span>
      </div>
    {/each}
  </div>
</div>

<style>
  .page {
    max-width: 900px;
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

  .timer {
    --tone: var(--text-dim);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.75rem;
    padding: 1.5rem 1.25rem;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--surface);
    margin-top: 1rem;
  }
  .timer.work {
    --tone: var(--ok);
  }
  .timer.break {
    --tone: var(--warn);
  }
  .timer-head {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }
  .phase {
    font-size: 0.85rem;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--tone);
  }
  .dots {
    display: inline-flex;
    gap: 0.35rem;
  }
  .dots i {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    border: 1.5px solid var(--text-dim);
    box-sizing: border-box;
  }
  .dots i.filled {
    background: var(--accent);
    border-color: var(--accent);
  }
  .clock {
    font-size: 4.5rem;
    font-weight: 700;
    line-height: 1;
    font-variant-numeric: tabular-nums;
  }
  .timer.idle .clock {
    color: var(--text-dim);
  }
  .bar {
    width: 100%;
    max-width: 420px;
    height: 8px;
    border-radius: 999px;
    background: var(--surface-active);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    border-radius: 999px;
    background: var(--tone);
    transition: width 0.4s;
  }
  .hint {
    font-size: 0.85rem;
    color: var(--text-dim);
  }
  .presets,
  .controls {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 0.5rem;
  }
  .chip {
    font: inherit;
    font-size: 0.9rem;
    font-weight: 600;
    padding: 0.5rem 1rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--surface-active);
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
  .chip.break {
    color: var(--warn);
  }
  .chip:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .today {
    font-size: 0.9rem;
    color: var(--text-dim);
  }
  .today b {
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }

  .fields {
    display: flex;
    flex-wrap: wrap;
    gap: 1.25rem;
  }
  .fields label {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    font-size: 0.9rem;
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
  .checks {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    margin-top: 1rem;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.9rem;
    cursor: pointer;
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
    font-size: 0.86rem;
    padding: 0.45rem 1rem;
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
  .btn.danger {
    color: var(--danger);
  }

  .history-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
  }
  .history-head .small {
    margin: 0;
  }
  .days {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }
  .day {
    display: grid;
    grid-template-columns: 5.5em 1fr 2.5em;
    align-items: center;
    gap: 0.75rem;
    font-size: 0.85rem;
  }
  .day.today .day-label {
    color: var(--text);
    font-weight: 600;
  }
  .day-label {
    color: var(--text-dim);
    white-space: nowrap;
  }
  .day-bar {
    height: 10px;
    border-radius: 999px;
    background: var(--surface-active);
    overflow: hidden;
  }
  .day-bar i {
    display: block;
    height: 100%;
    border-radius: 999px;
    background: var(--accent);
    transition: width 0.3s;
  }
  .day-count {
    text-align: right;
    color: var(--text-dim);
    font-variant-numeric: tabular-nums;
  }
</style>
