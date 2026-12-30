<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import type { UnlistenFn } from "@tauri-apps/api/event";
  import { modules } from "$lib/stores/modules.svelte";
  import {
    DEFAULT_SETTINGS,
    clipboardApi,
    clipboardStore,
    errText,
    formatTime,
    type ClipboardSettings,
  } from "$lib/stores/mod_clipboard.svelte";

  const MODULE_ID = "clipboard-tools";

  let settings = $state<ClipboardSettings>({ ...DEFAULT_SETTINGS });
  let saved = $state<ClipboardSettings>({ ...DEFAULT_SETTINGS });
  let saving = $state(false);
  let saveError = $state<string | null>(null);
  let notice = $state<string | null>(null);

  let unlisten: UnlistenFn | null = null;
  let noticeTimer: ReturnType<typeof setTimeout> | null = null;

  const dirty = $derived(
    settings.clean_urls !== saved.clean_urls ||
      settings.auto_clear_secs !== saved.auto_clear_secs ||
      settings.plain_paste_shortcut_hint !== saved.plain_paste_shortcut_hint,
  );

  const status = $derived(modules.byId(MODULE_ID));

  onMount(async () => {
    if (!modules.value) modules.load();
    try {
      const s = await modules.getSettings<Partial<ClipboardSettings>>(MODULE_ID);
      saved = { ...DEFAULT_SETTINGS, ...s };
      settings = { ...saved };
    } catch (err) {
      saveError = errText(err);
    }
    await clipboardStore.refresh();
    unlisten = await clipboardApi.onChange((item) => {
      clipboardStore.push(item);
      clipboardStore.refresh();
    });
  });

  onDestroy(() => {
    unlisten?.();
    unlisten = null;
    if (noticeTimer) clearTimeout(noticeTimer);
  });

  function flash(msg: string | null) {
    notice = msg;
    if (noticeTimer) clearTimeout(noticeTimer);
    if (msg) noticeTimer = setTimeout(() => (notice = null), 4000);
  }

  async function save() {
    saving = true;
    saveError = null;
    const payload: ClipboardSettings = {
      clean_urls: settings.clean_urls,
      auto_clear_secs: Math.max(0, Math.floor(Number(settings.auto_clear_secs) || 0)),
      plain_paste_shortcut_hint: settings.plain_paste_shortcut_hint.trim(),
    };
    await modules.setSettings(MODULE_ID, payload);
    if (modules.error) {
      saveError = modules.error;
    } else {
      saved = { ...payload };
      settings = { ...payload };
      flash("Settings saved.");
    }
    saving = false;
  }

  async function cleanNow() {
    const msg = await clipboardStore.act("clean", async () => {
      const r = await clipboardApi.cleanNow();
      return r ? "URL cleaned." : "Nothing to clean — not a URL or already clean.";
    });
    flash(msg);
  }

  async function makePlain() {
    flash(
      await clipboardStore.act("plain", async () => {
        await clipboardApi.makePlain();
        return "Clipboard re-copied as plain text.";
      }),
    );
  }

  async function clearNow() {
    flash(
      await clipboardStore.act("clear", async () => {
        await clipboardApi.clearNow();
        return "Clipboard cleared.";
      }),
    );
  }

  async function clearHistory() {
    if (!confirm("Clear Klipper's entire clipboard history? This cannot be undone.")) return;
    flash(
      await clipboardStore.act("history", async () => {
        await clipboardApi.clearHistory();
        return "Klipper history cleared.";
      }),
    );
  }

  const KIND_LABEL: Record<string, string> = {
    cleaned: "Cleaned URL",
    cleared: "Cleared",
    plain: "Made plain",
  };
</script>

<div class="page">
  <h1>Clipboard Tools</h1>
  <p class="dim">
    Strips tracking parameters from copied links, re-copies rich text as plain text, and can
    wipe the clipboard a few seconds after each copy. Nothing here is written to disk: the
    history below lives only for this session.
  </p>

  {#if status && !status.running}
    <p class="warn">
      The module is {status.enabled ? "enabled but not running" : "disabled"}; URL cleaning and
      auto-clear are inactive. The buttons below still work.
    </p>
  {/if}

  <section>
    <h2>Settings</h2>
    <div class="card">
      <label class="row">
        <span>
          <strong>Clean URLs automatically</strong>
          <small>When a single http(s) link is copied, remove utm_*, fbclid, gclid and similar tracking parameters.</small>
        </span>
        <span class="toggle">
          <input type="checkbox" bind:checked={settings.clean_urls} />
          <span></span>
        </span>
      </label>

      <label class="row">
        <span>
          <strong>Auto-clear after</strong>
          <small>Seconds after a copy before the clipboard is cleared. 0 = off.</small>
        </span>
        <span class="field">
          <input type="number" min="0" step="1" bind:value={settings.auto_clear_secs} />
          <span class="unit">s</span>
        </span>
      </label>

      <label class="row">
        <span>
          <strong>Paste-as-plain shortcut</strong>
          <small>Display only — a reminder of the shortcut you bound in System Settings.</small>
        </span>
        <input
          class="text"
          type="text"
          placeholder="e.g. Ctrl+Shift+V"
          bind:value={settings.plain_paste_shortcut_hint}
        />
      </label>

      <div class="actions">
        <button class="btn primary" disabled={!dirty || saving} onclick={save}>
          {saving ? "Saving…" : "Save"}
        </button>
        {#if saveError}
          <span class="error">{saveError}</span>
        {/if}
      </div>
    </div>
  </section>

  <section>
    <h2>Actions</h2>
    <div class="buttons">
      <button class="btn" disabled={!!clipboardStore.busy} onclick={cleanNow}>Clean current URL</button>
      <button class="btn" disabled={!!clipboardStore.busy} onclick={makePlain}>Make plain text</button>
      <button class="btn danger" disabled={!!clipboardStore.busy} onclick={clearNow}>Clear clipboard</button>
      <button class="btn danger" disabled={!!clipboardStore.busy} onclick={clearHistory}>
        Clear Klipper history
      </button>
    </div>
    {#if notice}
      <p class="notice">{notice}</p>
    {/if}
    {#if clipboardStore.error}
      <p class="error">{clipboardStore.error}</p>
    {/if}
  </section>

  <section>
    <h2>Current clipboard</h2>
    <pre class="preview">{clipboardStore.current ?? "(empty or not text)"}</pre>
  </section>

  <section>
    <h2>Session history</h2>
    {#if clipboardStore.history.length === 0}
      <p class="dim">Nothing yet. Items appear here when a URL is cleaned, the clipboard is cleared, or text is made plain.</p>
    {:else}
      <ul class="history">
        {#each clipboardStore.history as item, i (item.ts + ":" + i)}
          <li>
            <span class="time">{formatTime(item.ts)}</span>
            <span class="kind {item.kind}">{KIND_LABEL[item.kind] ?? item.kind}</span>
            <span class="detail">
              {#if item.kind === "cleaned"}
                <code class="before">{item.before}</code>
                <code class="after">{item.after}</code>
              {:else if item.before}
                <code>{item.before}</code>
              {:else if item.after}
                <code>{item.after}</code>
              {/if}
            </span>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
</div>

<style>
  .page {
    max-width: 900px;
  }
  .dim {
    color: var(--text-dim);
    font-size: 0.9rem;
  }
  .warn {
    color: var(--warn);
    font-size: 0.88rem;
  }
  h2 {
    margin: 1.5rem 0 0.6rem;
    font-size: 1rem;
    color: var(--text-dim);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .card {
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 0.4rem 1rem;
    background: var(--surface);
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 0.7rem 0;
    border-bottom: 1px solid var(--border);
    cursor: pointer;
  }
  .row:last-of-type {
    border-bottom: none;
  }
  .row strong {
    display: block;
    font-weight: 500;
    font-size: 0.92rem;
  }
  .row small {
    display: block;
    color: var(--text-dim);
    font-size: 0.78rem;
    margin-top: 0.15rem;
  }
  .field {
    display: flex;
    align-items: center;
    gap: 0.35rem;
  }
  .unit {
    font-size: 0.82rem;
    color: var(--text-dim);
  }
  input[type="number"],
  input.text {
    font: inherit;
    font-size: 0.88rem;
    padding: 0.4rem 0.6rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
  }
  input[type="number"] {
    width: 5.5rem;
  }
  input.text {
    width: 12rem;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    padding: 0.7rem 0;
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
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
  .notice {
    font-size: 0.85rem;
    color: var(--ok);
    margin: 0.6rem 0 0;
  }
  .error {
    color: var(--danger);
    font-size: 0.85rem;
  }
  .preview {
    margin: 0;
    padding: 0.7rem 0.9rem;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
    font-family: monospace;
    font-size: 0.8rem;
    white-space: pre-wrap;
    word-break: break-all;
    max-height: 9rem;
    overflow: auto;
    color: var(--text);
  }
  .history {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }
  .history li {
    display: grid;
    grid-template-columns: auto auto 1fr;
    gap: 0.6rem;
    align-items: start;
    padding: 0.5rem 0.7rem;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
    font-size: 0.82rem;
  }
  .time {
    color: var(--text-dim);
    font-variant-numeric: tabular-nums;
  }
  .kind {
    font-size: 0.72rem;
    font-weight: 600;
    padding: 0.1rem 0.5rem;
    border-radius: 999px;
    color: #fff;
    background: var(--accent);
    white-space: nowrap;
  }
  .kind.cleared {
    background: var(--danger);
  }
  .kind.plain {
    background: var(--ok);
  }
  .detail {
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
    min-width: 0;
  }
  .detail code {
    font-family: monospace;
    font-size: 0.76rem;
    word-break: break-all;
    white-space: pre-wrap;
  }
  .detail .before {
    color: var(--text-dim);
    text-decoration: line-through;
  }
  .toggle {
    position: relative;
    width: 36px;
    height: 20px;
    flex-shrink: 0;
  }
  .toggle input {
    opacity: 0;
    width: 0;
    height: 0;
  }
  .toggle span {
    position: absolute;
    inset: 0;
    border-radius: 999px;
    background: var(--surface-active);
    transition: background 0.15s;
    cursor: pointer;
  }
  .toggle span::before {
    content: "";
    position: absolute;
    width: 16px;
    height: 16px;
    left: 2px;
    top: 2px;
    border-radius: 50%;
    background: #fff;
    transition: transform 0.15s;
  }
  .toggle input:checked + span {
    background: var(--accent);
  }
  .toggle input:checked + span::before {
    transform: translateX(16px);
  }
</style>
