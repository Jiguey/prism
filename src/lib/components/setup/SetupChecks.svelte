<script lang="ts">
  import { setup, STATE_LABEL, type SetupCheck } from "$lib/stores/setup.svelte";
  import "$lib/components/settings/settings.css";

  /** Show only the checks this feature needs. All checks when omitted. */
  let { feature, title, ready }: { feature?: string; title?: string; ready?: boolean } = $props();

  const checks = $derived(setup.checksFor(feature));
  /** Id of the check whose "how to fix" panel is open. */
  let open = $state<string | null>(null);
  let copied = $state<string | null>(null);

  function toggle(c: SetupCheck) {
    open = open === c.id ? null : c.id;
  }

  async function copy(c: SetupCheck) {
    if (!c.fix) return;
    try {
      await navigator.clipboard.writeText(c.fix.command);
      copied = c.id;
      setTimeout(() => {
        if (copied === c.id) copied = null;
      }, 1500);
    } catch {
      /* clipboard unavailable: the command is on screen to select by hand */
    }
  }
</script>

{#if !setup.report}
  <p class="st-note">{setup.error ?? "Checking…"}</p>
{:else}
  <div class="st-card">
    {#if title}
      <div class="group-head">
        <span class="group-name">{title}</span>
        <span class="state" class:ready>{ready ? "Ready" : "Limited"}</span>
      </div>
    {/if}
    {#each checks as c (c.id)}
      <div class="st-block check">
        <div class="st-row head">
          <i class="dot {c.state}" title={STATE_LABEL[c.state]}></i>
          <div class="st-main">
            <div class="st-title">{c.title}</div>
            <div class="st-sub">{c.detail}</div>
          </div>
          <span class="st-sub state-label">{STATE_LABEL[c.state]}</span>
          {#if c.fix}
            <button class="st-btn quiet" onclick={() => toggle(c)}>{open === c.id ? "Hide" : c.fix.automatic ? "Fix…" : "How to fix"}</button>
          {/if}
        </div>

        {#if c.fix && open === c.id}
          <div class="panel">
            <p class="what">{c.fix.explain}</p>
            <code class="st-mono cmd">{c.fix.command}</code>
            <div class="actions">
              {#if c.fix.automatic}
                <button class="st-btn primary" disabled={setup.busyId !== null} onclick={() => setup.applyFix(c.id)}>
                  {setup.busyId === c.id ? "Working…" : c.fix.label}
                </button>
              {/if}
              <button class="st-btn" onclick={() => copy(c)}>{copied === c.id ? "Copied" : "Copy command"}</button>
              {#if c.id === "firewall-445" && c.state === "unknown"}
                <button class="st-btn quiet" disabled={setup.busyId !== null} onclick={() => setup.markDone(c.id, true)}>
                  I already did this
                </button>
              {/if}
            </div>
            {#if c.fix.needs_admin}
              <p class="hint">Needs administrator rights, so you'll be asked for your password.</p>
            {/if}
          </div>
        {/if}

        {#if c.id === "firewall-445" && c.state === "ok" && c.detail.startsWith("The rule")}
          <button class="st-btn quiet small" onclick={() => setup.markDone(c.id, false)}>Forget that I did this</button>
        {/if}
      </div>
    {/each}
  </div>
  {#if setup.error}<p class="st-danger">{setup.error}</p>{/if}
{/if}

<style>
  .check {
    display: flex;
    flex-direction: column;
  }
  .head {
    padding: 0;
  }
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
  .state {
    font-size: 0.8rem;
    color: var(--warn);
  }
  .state.ready {
    color: var(--ok);
  }
  .dot {
    flex: none;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--text-dim);
  }
  .dot.ok {
    background: var(--ok);
  }
  .dot.needs_action {
    background: var(--danger);
  }
  .dot.unknown {
    background: var(--warn);
  }
  .state-label {
    margin: 0;
    white-space: nowrap;
  }
  .panel {
    margin: 0.6rem 0 0.2rem 1.35rem;
    padding: 0.8rem 1rem;
    border-radius: 10px;
    background: var(--surface-active);
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }
  .what,
  .hint {
    margin: 0;
    font-size: 0.86rem;
    line-height: 1.45;
  }
  .hint {
    color: var(--text-dim);
  }
  .cmd {
    display: block;
    padding: 0.5rem 0.7rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    font-size: 0.82rem;
    overflow-x: auto;
    white-space: pre;
    user-select: all;
  }
  .actions {
    display: flex;
    gap: 0.5rem;
    flex-wrap: wrap;
  }
  .small {
    align-self: flex-start;
    margin-left: 1.35rem;
    font-size: 0.8rem;
    padding: 0.2rem 0.5rem;
  }
</style>
