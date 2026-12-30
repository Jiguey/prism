<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { sharing, SYSTEM_WARNING, SYSTEM_WRITE_WARNING } from "$lib/stores/mod_sharing.svelte";

  /** Mount point of the disk selected in the Disks tab. */
  let { mount }: { mount: string } = $props();

  const row = $derived(sharing.rowFor(mount));
  const st = $derived(sharing.state);
  const busy = $derived(sharing.busy !== null);
  const blocked = $derived((st?.blocked_by.length ?? 0) > 0);
  const canToggle = $derived(!!row?.eligible && (row.shared || !blocked) && !busy);

  let copied = $state(false);
  /** Someone besides this computer's owner may connect. */
  const othersAllowed = $derived((st?.users ?? []).some((u) => !u.is_you && u.allowed));

  onMount(() => {
    sharing.load();
    // Cheap enough to keep fresh while the popover is open; the backend caches the setup checks.
    const t = setInterval(() => {
      if (!document.hidden) sharing.load();
    }, 5000);
    return () => clearInterval(t);
  });

  type Changed = Event & { currentTarget: HTMLInputElement };

  function toggle(e: Changed) {
    const on = e.currentTarget.checked;
    if (on && row?.sensitive && !confirm(SYSTEM_WARNING)) {
      e.currentTarget.checked = false;
      return;
    }
    sharing.setShare(mount, on, { confirmSystem: on && row?.sensitive ? true : undefined });
  }
  function setWritable(e: Changed) {
    const on = e.currentTarget.checked;
    if (on && row?.sensitive && !confirm(SYSTEM_WRITE_WARNING)) {
      e.currentTarget.checked = false;
      return;
    }
    sharing.setShare(mount, true, { writable: on, confirmSystem: on && row?.sensitive ? true : undefined });
  }
  function options() {
    invoke("open_main_window", { route: "/modules/disks" });
  }
  function setup() {
    invoke("open_main_window", { route: "/setup" });
  }
  async function copy() {
    if (!row?.address) return;
    try {
      await navigator.clipboard.writeText(row.address);
      copied = true;
      setTimeout(() => (copied = false), 1500);
    } catch {
      /* the address is on screen to select */
    }
  }

  /** One plain sentence about where sharing stands for this disk. */
  const line = $derived.by(() => {
    if (!row) return "Checking…";
    if (!row.eligible) return row.reason ?? "This disk can't be shared.";
    if (!row.shared) {
      if (blocked) return `Finish setup first: ${st?.blocked_by.join(", ")}.`;
      return row.sensitive ? "Off. This is a system or home disk, so you'll be asked to confirm before it is shared." : "Off. Other devices can't see this disk.";
    }
    if (row.live) {
      const what = row.writable ? "Shared. Allowed people can read and change files." : "Shared read-only. Allowed people can read files.";
      return othersAllowed ? what : `${what} Nobody else is allowed yet: open ⋯ to allow your other devices.`;
    }
    if (!st?.service_enabled) return "Sharing is paused in settings.";
    if (st?.status?.error) return st.status.error;
    return "Starting…";
  });
</script>

<div class="head">
  <span class="group-title">Sharing</span>
  <span class="pv-grow"></span>
  <button class="more" title="Sharing options" aria-label="Sharing options" onclick={options}>⋯</button>
</div>

<div class="pv-row">
  <span class="pv-grow">Share on Tailscale</span>
  <label class="pv-switch" title={row?.shared ? "Stop sharing this disk" : "Share this disk"}>
    <input type="checkbox" checked={row?.shared ?? false} disabled={!canToggle} onchange={toggle} />
    <span></span>
  </label>
</div>
<p class="pv-hint" class:err={!!row?.shared && !row.live && !!st?.status?.error}>{line}</p>

{#if blocked && row?.eligible && !row.shared}
  <button class="link" onclick={setup}>Open Setup</button>
{/if}

{#if row?.shared}
  <div class="pv-row">
    <span class="pv-grow">Let others change files</span>
    <label class="pv-switch" title="Allow writing and deleting">
      <input type="checkbox" checked={row.writable} disabled={busy} onchange={setWritable} />
      <span></span>
    </label>
  </div>
  {#if row.address}
    <div class="pv-row addr">
      <code class="mono ellipsis" title={row.address}>{row.address}</code>
      <button class="pv-btn" onclick={copy}>{copied ? "Copied" : "Copy"}</button>
    </div>
  {/if}
{/if}

{#if !blocked && (st?.warnings.length ?? 0) > 0 && row?.eligible}
  <p class="pv-hint">Can't verify: {st?.warnings.join(", ")}. Sharing works if that is set.</p>
{/if}
{#if sharing.error}<p class="pv-hint err">{sharing.error}</p>{/if}

<style>
  .head {
    display: flex;
    align-items: center;
  }
  .group-title {
    font-weight: 600;
    font-size: 0.95rem;
    padding: 0.6rem 0 0.3rem;
  }
  .more {
    border: 0;
    background: transparent;
    color: inherit;
    opacity: 0.6;
    font-size: 1.2rem;
    line-height: 1;
    padding: 0.1rem 0.5rem;
    border-radius: 6px;
    cursor: pointer;
  }
  .more:hover {
    opacity: 1;
    background: color-mix(in srgb, currentColor 10%, transparent);
  }
  .link {
    border: 0;
    background: none;
    color: var(--accent);
    font: inherit;
    font-size: 0.85rem;
    padding: 0.1rem 0;
    cursor: pointer;
    text-align: left;
  }
  .addr {
    gap: 0.5rem;
  }
  .addr code {
    flex: 1;
    min-width: 0;
    font-size: 0.8rem;
  }
  .err {
    color: var(--danger);
  }
</style>
