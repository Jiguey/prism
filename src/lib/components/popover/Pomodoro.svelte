<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import {
    fmtClock,
    phaseMinutes,
    PHASE_LABEL,
    PHASE_PHRASE,
    progressAt,
    remainingAt,
    type Phase,
    type PomodoroSnapshot,
  } from "$lib/stores/mod_pomodoro.svelte";

  // The prop is called `state` (host contract); alias it locally so it does
  // not shadow the `$state` rune.
  let { state: snap, onchange }: { state: PomodoroSnapshot | null; onchange?: () => void } = $props();

  const PRESETS = [15, 25, 45, 60];

  // An action's result is shown until the host's next poll replaces the prop.
  let local = $state<PomodoroSnapshot | null>(null);
  let error = $state<string | null>(null);
  let now = $state(Date.now());

  $effect(() => {
    void snap;
    local = null;
  });

  $effect(() => {
    const t = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(t);
  });

  const s = $derived(local ?? snap);
  const idle = $derived(!s || s.phase === "idle");
  const remaining = $derived(s ? remainingAt(s, now) : 0);
  const progress = $derived(s ? progressAt(s, now) : 0);
  const tone = $derived<"ok" | "warn" | "">(!s || s.phase === "idle" ? "" : s.phase === "work" ? "ok" : "warn");
  const label = $derived(s ? PHASE_LABEL[s.phase] : "Idle");
  const dots = $derived.by(() => {
    if (!s) return [];
    const n = Math.max(1, s.cycles_before_long);
    return Array.from({ length: n }, (_, i) => i < s.cycle_position);
  });
  const hint = $derived.by(() => {
    if (!s) return "";
    if (!s.running) return "Module is not running";
    if (s.phase === "idle") {
      return `Next: ${PHASE_PHRASE[s.next_phase]} (${phaseMinutes(s.settings, s.next_phase)} min)`;
    }
    const after: Phase =
      s.phase === "work" ? (s.cycle_position + 1 >= s.cycles_before_long ? "long_break" : "short_break") : "work";
    const auto = s.phase === "work" ? s.settings.auto_start_breaks : s.settings.auto_start_work;
    return `Then: ${PHASE_PHRASE[after]} (${phaseMinutes(s.settings, after)} min)${auto ? " · auto-starts" : ""}`;
  });

  async function act(cmd: string, args?: Record<string, unknown>) {
    error = null;
    try {
      local = await invoke<PomodoroSnapshot>(cmd, args);
      onchange?.();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  const start = (minutes?: number) => act("pomodoro_start", { phase: "work", minutes: minutes ?? null });
  const toggle = (on: boolean) => (on ? act("pomodoro_start", { phase: null, minutes: null }) : act("pomodoro_reset"));
</script>

<div class="pv-card">
  <div class="pv-row">
    <span class="clock" class:dim={idle}>{fmtClock(remaining)}</span>
    <span class="pv-pill {tone}" class:neutral={!tone}>{label}</span>
    <span class="pv-grow"></span>
    <label class="pv-switch" title={idle ? "Start a focus session" : "Reset"}>
      <input type="checkbox" checked={!idle} disabled={!s?.running} onchange={(e) => toggle(e.currentTarget.checked)} />
      <span></span>
    </label>
  </div>

  <div class="pv-row slim">
    <div class="pv-bar"><i class={tone === "warn" ? "warn" : ""} style="width: {progress}%"></i></div>
  </div>

  {#if idle}
    <div class="pv-chips">
      {#each PRESETS as m (m)}
        <button class="pv-chip" class:active={m === s?.work_mins} disabled={!s?.running} onclick={() => start(m)}>
          {m}
        </button>
      {/each}
    </div>
  {:else}
    <div class="pv-row actions">
      {#if s?.paused}
        <button class="pv-btn primary" onclick={() => act("pomodoro_resume")}>Resume</button>
      {:else}
        <button class="pv-btn" onclick={() => act("pomodoro_pause")}>Pause</button>
      {/if}
      <button class="pv-btn" onclick={() => act("pomodoro_skip")}>Skip</button>
      <button class="pv-btn danger" onclick={() => act("pomodoro_reset")}>Reset</button>
    </div>
  {/if}

  <div class="pv-divider"></div>

  <div class="pv-row">
    <span class="pv-grow">Today</span>
    <span class="pv-value">
      {s?.completed_work_sessions_today ?? 0}
      {(s?.completed_work_sessions_today ?? 0) === 1 ? "session" : "sessions"}
    </span>
    <span class="dots" title="Work sessions until the long break">
      {#each dots as filled, i (i)}<i class:filled></i>{/each}
    </span>
  </div>

  <div class="pv-hint">{error ?? hint}</div>
</div>

<style>
  .clock {
    font-size: 2rem;
    font-weight: 700;
    line-height: 1;
    font-variant-numeric: tabular-nums;
    letter-spacing: 0.01em;
  }
  .clock.dim {
    color: var(--text-dim);
  }
  .pv-pill.neutral {
    color: var(--text-dim);
    background: var(--pv-chip);
  }
  .slim {
    padding-top: 0.2rem;
    padding-bottom: 0.4rem;
  }
  .actions {
    gap: 0.5rem;
  }
  .actions .pv-btn {
    flex: 1;
  }
  .dots {
    display: inline-flex;
    gap: 0.3rem;
    margin-left: 0.25rem;
  }
  .dots i {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    border: 1.5px solid var(--text-dim);
    box-sizing: border-box;
  }
  .dots i.filled {
    background: var(--accent);
    border-color: var(--accent);
  }
</style>
