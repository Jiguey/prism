<script lang="ts">
  import { clipboardApi, errText, type ClipboardPopoverState } from "$lib/stores/mod_clipboard.svelte";

  // The prop is `state` (host contract); bound locally as `snap` so it does
  // not shadow the `$state` rune.
  let {
    state: snap,
    onchange,
  }: {
    state: ClipboardPopoverState | null | undefined;
    onchange?: () => void;
  } = $props();

  let busy = $state<string | null>(null);
  let msg = $state<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | null = null;

  const current = $derived(snap?.current ?? null);

  function flash(text: string) {
    msg = text;
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => (msg = null), 2500);
  }

  async function run(name: string, fn: () => Promise<string>) {
    busy = name;
    try {
      flash(await fn());
    } catch (err) {
      flash(errText(err));
    } finally {
      busy = null;
      onchange?.();
    }
  }

  const clean = () =>
    run("clean", async () => ((await clipboardApi.cleanNow()) ? "Cleaned" : "Nothing to clean"));
  const plain = () => run("plain", async () => (await clipboardApi.makePlain(), "Plain text"));
  const clear = () => run("clear", async () => (await clipboardApi.clearNow(), "Cleared"));
</script>

<div class="widget">
  <div class="text" class:empty={!current} title={current ?? ""}>
    {current ?? "Clipboard is empty or not text"}
  </div>
  <div class="bar">
    <button disabled={!!busy || !current} onclick={clean}>Clean URL</button>
    <button disabled={!!busy || !current} onclick={plain}>Plain</button>
    <button class="danger" disabled={!!busy} onclick={clear}>Clear</button>
    <span class="msg">
      {#if msg}
        {msg}
      {:else if snap?.auto_clear_secs}
        auto-clear {snap.auto_clear_secs}s
      {:else if snap?.clean_urls}
        clean URLs on
      {/if}
    </span>
  </div>
</div>

<style>
  .widget {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    max-height: 120px;
    font-size: 0.8rem;
  }
  .text {
    font-family: monospace;
    line-height: 1.3;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    word-break: break-all;
    padding: 0.35rem 0.5rem;
    border-radius: 8px;
    background: var(--surface);
    border: 1px solid var(--border);
  }
  .text.empty {
    color: var(--text-dim);
    font-family: inherit;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 0.35rem;
  }
  button {
    font: inherit;
    font-size: 0.75rem;
    padding: 0.2rem 0.55rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: inherit;
    cursor: pointer;
  }
  button:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  button.danger:hover:not(:disabled) {
    color: var(--danger);
    border-color: var(--danger);
  }
  .msg {
    margin-left: auto;
    font-size: 0.72rem;
    color: var(--text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
