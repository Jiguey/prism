<script lang="ts">
  import { onMount } from "svelte";
  import { keybindings, type KeybindingMode, type TerminalInfo } from "$lib/stores/mod_keybindings.svelte";

  onMount(() => {
    if (!keybindings.terminals) keybindings.load();
  });

  const MODES: { id: KeybindingMode; label: string; help: string }[] = [
    {
      id: "smart",
      label: "Smart Ctrl+C",
      help: "Ctrl+C copies when text is selected, otherwise interrupts (SIGINT) as usual. Ctrl+V pastes.",
    },
    {
      id: "meta",
      label: "Meta (Cmd-style)",
      help: "Meta+C copies and Meta+V pastes in the terminal. Ctrl+C stays a pure interrupt.",
    },
    {
      id: "standard",
      label: "Standard",
      help: "Terminal defaults (Ctrl+Shift+C/V). Applying removes any block Prism added.",
    },
  ];

  const mode = $derived(keybindings.settings.mode);
  const terminals = $derived(keybindings.terminals ?? []);

  function supports(t: TerminalInfo, m: KeybindingMode) {
    return m === "standard" || (m === "smart" ? t.supports_smart : t.supports_meta);
  }

  const willTouch = $derived(
    terminals.filter((t) => t.installed && t.config_path && keybindings.isEnabled(t.id)),
  );

  async function apply() {
    const files = willTouch.map((t) => `  ${t.config_path}`).join("\n");
    const what =
      mode === "standard"
        ? "Remove Prism's keybinding block from:"
        : `Write a ${MODES.find((m) => m.id === mode)?.label} block to:`;
    const ok = confirm(
      `${what}\n${files || "  (no enabled, installed terminal)"}\n\n` +
        "Every write is journaled and can be reverted. Afterwards reload each terminal: " +
        "kitty reloads with ctrl+shift+f5, WezTerm reloads automatically, Alacritty restarts.",
    );
    if (!ok) return;
    await keybindings.apply();
  }

  async function revertAll() {
    const ok = confirm(
      "Restore every terminal config Prism changed to its pre-Prism state and clear the journal?",
    );
    if (!ok) return;
    await keybindings.revertAll();
  }

  let copied = $state(false);
  async function copyPreview() {
    if (!keybindings.preview) return;
    await navigator.clipboard.writeText(keybindings.preview.text);
    copied = true;
    setTimeout(() => (copied = false), 1500);
  }

  function nameOf(id: string) {
    return terminals.find((t) => t.id === id)?.name ?? id;
  }
</script>

<div class="page">
  <h1>Keybinding Layer</h1>
  <p class="dim">
    Make copy and paste behave consistently in terminals without ever losing a running job to a
    stray Ctrl+C. Prism writes a clearly marked block into each terminal's own config (tier 1);
    nothing is intercepted system-wide. Terminals that cannot express a mode are marked as such
    rather than faked.
  </p>

  {#if keybindings.loading && !keybindings.terminals}
    <p class="dim">Detecting terminals…</p>
  {:else}
    <h2>Mode</h2>
    <div class="modes">
      {#each MODES as m (m.id)}
        <label class="mode" class:active={mode === m.id}>
          <input
            type="radio"
            name="mode"
            value={m.id}
            checked={mode === m.id}
            disabled={keybindings.busy}
            onchange={() => (keybindings.settings = { ...keybindings.settings, mode: m.id })}
          />
          <div>
            <div class="mode-label">{m.label}</div>
            <div class="mode-help">{m.help}</div>
          </div>
        </label>
      {/each}
    </div>

    <h2>Terminals</h2>
    <table>
      <thead>
        <tr>
          <th>Terminal</th>
          <th>Installed</th>
          <th>Smart</th>
          <th>Meta</th>
          <th>Enabled</th>
          <th>Status</th>
          <th></th>
        </tr>
      </thead>
      <tbody>
        {#each terminals as t (t.id)}
          {@const usable = t.installed && supports(t, mode) && keybindings.isEnabled(t.id)}
          <tr class:muted={!t.installed}>
            <td>
              <div class="name">{t.name}</div>
              <div class="path" title={t.note}>{t.config_path ?? "no config adapter in tier 1"}</div>
            </td>
            <td class="mark" class:yes={t.installed} class:no={!t.installed}>
              {t.installed ? "✓" : "✗"}
            </td>
            <td class="mark" class:yes={t.supports_smart} class:no={!t.supports_smart}>
              {t.supports_smart ? "✓" : "✗"}
            </td>
            <td class="mark" class:yes={t.supports_meta} class:no={!t.supports_meta}>
              {t.supports_meta ? "✓" : "✗"}
            </td>
            <td>
              <input
                type="checkbox"
                checked={keybindings.isEnabled(t.id)}
                disabled={keybindings.busy || !t.installed || !t.config_path}
                onchange={(e) => keybindings.setEnabled(t.id, e.currentTarget.checked)}
              />
            </td>
            <td>
              {#if t.applied}
                <span class="badge applied">Applied</span>
              {:else if !t.config_path}
                <span class="badge unavailable" title={t.note}>Unavailable</span>
              {:else if mode !== "standard" && !supports(t, mode)}
                <span class="badge unsupported" title={t.note}>Unsupported in this mode</span>
              {:else}
                <span class="badge none">Not applied</span>
              {/if}
            </td>
            <td class="actions">
              {#if t.config_path && mode !== "standard"}
                <button
                  class="btn"
                  disabled={!supports(t, mode)}
                  title={supports(t, mode) ? "Show the exact text Prism will write" : t.note}
                  onclick={() => keybindings.showPreview(t.id, mode)}
                >
                  Preview snippet
                </button>
              {/if}
              {#if !usable && t.installed && !t.config_path}
                <span class="note">{t.note}</span>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>

    <div class="toolbar">
      <button class="btn primary" disabled={keybindings.busy} onclick={apply}>
        {keybindings.busy ? "Working…" : "Apply"}
      </button>
      <button class="btn danger" disabled={keybindings.busy} onclick={revertAll}>Revert all</button>
      <span class="hint">
        After applying: kitty reloads with ctrl+shift+f5, WezTerm reloads automatically, Alacritty
        needs a restart.
      </span>
    </div>

    {#if keybindings.error}
      <p class="error">{keybindings.error}</p>
    {/if}
    {#if keybindings.status}
      <p class="status">{keybindings.status}</p>
    {/if}
    {#if keybindings.results.length}
      <ul class="results">
        {#each keybindings.results as r (r.terminal)}
          <li class:ok={r.ok} class:fail={!r.ok}>
            <strong>{nameOf(r.terminal)}</strong>: {r.message}
          </li>
        {/each}
      </ul>
    {/if}

    {#if keybindings.preview}
      {@const p = keybindings.preview}
      <div class="preview">
        <div class="preview-head">
          <span>
            {nameOf(p.terminal)} — {MODES.find((m) => m.id === p.mode)?.label}.
            {#if p.text}
              This exact text is written by Apply; paste it by hand if you prefer.
            {:else}
              Nothing is written in this mode.
            {/if}
          </span>
          <span class="preview-actions">
            <button class="btn" disabled={!p.text} onclick={copyPreview}>
              {copied ? "Copied" : "Copy"}
            </button>
            <button class="btn" onclick={() => (keybindings.preview = null)}>Close</button>
          </span>
        </div>
        <pre>{p.text || "(empty)"}</pre>
      </div>
    {/if}
  {/if}
</div>

<style>
  .page {
    max-width: 1000px;
  }
  .dim {
    color: var(--text-dim);
    font-size: 0.9rem;
  }
  h2 {
    margin: 1.5rem 0 0.6rem;
    font-size: 1rem;
    color: var(--text-dim);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .modes {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
    gap: 0.75rem;
  }
  .mode {
    display: flex;
    gap: 0.6rem;
    align-items: flex-start;
    padding: 0.8rem 0.9rem;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--surface);
    cursor: pointer;
  }
  .mode.active {
    border-color: var(--accent);
  }
  .mode input {
    margin-top: 0.2rem;
  }
  .mode-label {
    font-weight: 600;
  }
  .mode-help {
    font-size: 0.82rem;
    color: var(--text-dim);
    margin-top: 0.15rem;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.9rem;
  }
  th {
    text-align: left;
    font-weight: 600;
    font-size: 0.8rem;
    color: var(--text-dim);
    padding: 0.4rem 0.6rem;
    border-bottom: 1px solid var(--border);
  }
  td {
    padding: 0.5rem 0.6rem;
    border-bottom: 1px solid var(--border);
    vertical-align: middle;
  }
  tr:hover td {
    background: var(--surface-hover);
  }
  tr.muted td {
    opacity: 0.6;
  }
  .name {
    font-weight: 500;
  }
  .path {
    font-family: monospace;
    font-size: 0.76rem;
    color: var(--text-dim);
  }
  .mark {
    font-weight: 600;
    text-align: center;
  }
  .mark.yes {
    color: var(--ok);
  }
  .mark.no {
    color: var(--text-dim);
  }
  .badge {
    font-size: 0.76rem;
    font-weight: 600;
    padding: 0.15rem 0.55rem;
    border-radius: 999px;
    white-space: nowrap;
  }
  .badge.applied {
    background: var(--ok);
    color: #fff;
  }
  .badge.unsupported,
  .badge.unavailable {
    background: var(--warn);
    color: #fff;
    cursor: help;
  }
  .badge.none {
    background: var(--surface-active);
    color: var(--text-dim);
  }
  .actions {
    white-space: nowrap;
  }
  .note {
    font-size: 0.78rem;
    color: var(--text-dim);
    white-space: normal;
  }
  .toolbar {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin: 1rem 0 0.5rem;
    flex-wrap: wrap;
  }
  .hint {
    font-size: 0.8rem;
    color: var(--text-dim);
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
  .btn.danger:hover:not(:disabled) {
    color: var(--danger);
    border-color: var(--danger);
  }
  .error {
    color: var(--danger);
  }
  .status {
    color: var(--ok);
    font-size: 0.9rem;
  }
  .results {
    margin: 0.4rem 0 0;
    padding-left: 1.2rem;
    font-size: 0.86rem;
  }
  .results li.fail {
    color: var(--danger);
  }
  .preview {
    margin-top: 1.25rem;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--surface);
    overflow: hidden;
  }
  .preview-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    padding: 0.6rem 0.9rem;
    font-size: 0.84rem;
    border-bottom: 1px solid var(--border);
  }
  .preview-actions {
    display: flex;
    gap: 0.4rem;
    flex-shrink: 0;
  }
  pre {
    margin: 0;
    padding: 0.9rem;
    font-size: 0.8rem;
    overflow-x: auto;
    white-space: pre;
  }
</style>
