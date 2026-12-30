<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import type { ExtState } from "$lib/types/modules";

  /**
   * Declarative renderer for third-party modules: draws the `rows` the
   * extension's state command printed. Actions go to `extensions_run_action`
   * (the backend validates the action id and never uses a shell).
   */
  let { state: snap, onchange, moduleId }: { state: ExtState | null; onchange?: () => void; moduleId?: string } = $props();

  let busy = $state(false);
  let error = $state<string | null>(null);
  let drafts = $state<Record<number, string>>({});

  const rows = $derived(snap?.rows ?? []);

  async function run(action: string, value?: string) {
    if (!moduleId || busy) return;
    busy = true;
    error = null;
    try {
      await invoke("extensions_run_action", { id: moduleId, action, value: value ?? null });
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
    // The backend re-polls right after an action; read twice to catch it.
    onchange?.();
    setTimeout(() => onchange?.(), 600);
  }

  function toneClass(t: string | null | undefined) {
    return t && t !== "neutral" ? t : "";
  }
</script>

<div class="pv-card ext">
  {#if !snap || snap.updated_at === null}
    <div class="pv-row"><div class="pv-grow pv-sub">Waiting for the first reading…</div></div>
  {:else if rows.length === 0 && !snap.error}
    <div class="pv-row"><div class="pv-grow pv-sub">{snap.summary ?? "Nothing to show."}</div></div>
  {/if}

  {#each rows as row, i (i)}
    {#if i > 0}<div class="pv-divider"></div>{/if}
    <div class="pv-row">
      {#if row.type === "text"}
        <div class="pv-grow">{row.label}</div>
        <span class="pv-value {toneClass(row.tone)}">{row.value ?? ""}</span>
      {:else if row.type === "toggle"}
        <div class="pv-grow">{row.label}</div>
        <label class="pv-switch">
          <input type="checkbox" checked={row.value} disabled={busy} onchange={(e) => run(row.action, String(e.currentTarget.checked))} />
          <span></span>
        </label>
      {:else if row.type === "button"}
        <div class="pv-grow">{row.label}</div>
        <button class="pv-btn" disabled={busy} onclick={() => run(row.action)}>Run</button>
      {:else if row.type === "progress"}
        <div class="pv-grow">{row.label}</div>
        <div class="pv-bar bar"><i class={toneClass(row.tone)} style:width="{Math.round(row.value * 100)}%"></i></div>
        <span class="pv-value pct">{Math.round(row.value * 100)}%</span>
      {:else if row.type === "chips"}
        <div class="pv-grow">
          <div>{row.label}</div>
          <div class="pv-chips opts">
            {#each row.options as o (o)}
              <button class="pv-chip" class:active={row.value === o} disabled={busy} onclick={() => run(row.action, o)}>{o}</button>
            {/each}
          </div>
        </div>
      {:else if row.type === "input"}
        <div class="pv-grow">{row.label}</div>
        <input
          class="field"
          type="text"
          maxlength="200"
          value={drafts[i] ?? row.value ?? ""}
          disabled={busy}
          oninput={(e) => (drafts[i] = e.currentTarget.value)}
          onkeydown={(e) => {
            if (e.key === "Enter") run(row.action, e.currentTarget.value);
          }}
        />
      {/if}
    </div>
  {/each}

  {#if snap?.error}<div class="pv-hint err">{snap.error}</div>{/if}
  {#if error}<div class="pv-hint err">{error}</div>{/if}
</div>

<style>
  .ext .pv-value.ok {
    color: var(--ok);
  }
  .ext .pv-value.warn {
    color: var(--warn);
  }
  .ext .pv-value.danger {
    color: var(--danger);
  }
  .bar {
    flex: 0 0 90px;
  }
  .pct {
    min-width: 2.6rem;
    text-align: right;
  }
  .opts {
    grid-template-columns: repeat(auto-fill, minmax(70px, 1fr));
    margin-top: 0.3rem;
  }
  .field {
    font: inherit;
    font-size: 0.86rem;
    width: 9rem;
    padding: 0.35rem 0.55rem;
    border-radius: 8px;
    border: 1px solid var(--pv-border);
    background: var(--pv-chip);
    color: var(--text);
    user-select: text;
  }
  .err {
    color: var(--danger);
    word-break: break-word;
  }
</style>
