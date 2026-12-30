<script lang="ts">
  import { onMount } from "svelte";
  import { sharing, SYSTEM_WARNING, SYSTEM_WRITE_WARNING, type AccessChoice, type DiskShare, type TailUser } from "$lib/stores/mod_sharing.svelte";
  import { fmtSize } from "$lib/stores/mod_disks.svelte";
  import "$lib/components/settings/settings.css";

  const st = $derived(sharing.state);
  const busy = $derived(sharing.busy !== null);
  const blocked = $derived((st?.blocked_by.length ?? 0) > 0);
  const anyShared = $derived((st?.disks ?? []).some((d) => d.shared));

  /** Passwords the user has chosen to show, by person id. They are never kept in the polled state. */
  let shown = $state<Record<string, string>>({});
  let copied = $state<string | null>(null);
  let names = $state<Record<string, string>>({});

  onMount(() => {
    sharing.load();
    const t = setInterval(() => {
      if (!document.hidden) sharing.load();
    }, 5000);
    return () => clearInterval(t);
  });

  async function reveal(id: string) {
    try {
      shown[id] = await sharing.password(id);
    } catch (err) {
      sharing.error = err instanceof Error ? err.message : String(err);
    }
  }
  function hide(id: string) {
    delete shown[id];
  }
  async function newPassword(u: TailUser) {
    if (!confirm(`Make a new password for ${u.is_you ? "yourself" : u.login}? Their devices have to sign in again with it.`)) return;
    delete shown[u.id];
    await sharing.newPassword(u.id);
  }
  async function copy(key: string, text: string) {
    try {
      await navigator.clipboard.writeText(text);
      copied = key;
      setTimeout(() => {
        if (copied === key) copied = null;
      }, 1500);
    } catch {
      /* the text is on screen to select */
    }
  }

  type Changed = Event & { currentTarget: HTMLInputElement };

  /** Switch a disk on or off. A system or home disk asks first; cancelling puts the switch back. */
  function toggleShare(d: DiskShare, e: Changed) {
    const on = e.currentTarget.checked;
    if (on && d.sensitive && !confirm(SYSTEM_WARNING)) {
      e.currentTarget.checked = false;
      return;
    }
    sharing.setShare(d.mount, on, { confirmSystem: on && d.sensitive ? true : undefined });
  }
  function toggleWrite(d: DiskShare, e: Changed) {
    const on = e.currentTarget.checked;
    if (on && d.sensitive && !confirm(SYSTEM_WRITE_WARNING)) {
      e.currentTarget.checked = false;
      return;
    }
    sharing.setShare(d.mount, true, { writable: on, confirmSystem: on && d.sensitive ? true : undefined });
  }
  const LEVEL_LABEL: Record<AccessChoice, string> = { none: "No access", ro: "Read only", rw: "Read and change" };

  /** What this person may do on a disk right now. */
  function levelOf(u: TailUser, d: DiskShare): AccessChoice {
    return u.access[d.mount] ?? "none";
  }

  /** Change one person's access to one disk. Read-and-change on a system disk asks first; cancelling puts the choice back. */
  function changeAccess(u: TailUser, d: DiskShare, e: Event & { currentTarget: HTMLSelectElement }) {
    const level = e.currentTarget.value as AccessChoice;
    const was = levelOf(u, d);
    if (level === "rw" && was !== "rw" && d.sensitive && !confirm(SYSTEM_WRITE_WARNING)) {
      e.currentTarget.value = was;
      return;
    }
    sharing.setAccess(u.id, d.mount, level, level === "rw" && d.sensitive ? true : undefined);
  }
  function rename(d: DiskShare) {
    const n = (names[d.mount] ?? d.share_name).trim();
    if (n && n !== d.share_name) sharing.setShare(d.mount, true, { name: n });
    else delete names[d.mount];
  }
  function stateLine(d: DiskShare) {
    if (!d.eligible) return d.reason ?? "Can't be shared.";
    if (!d.shared) return "Not shared.";
    if (d.live) return d.writable ? "Shared. Others can read and change files." : "Shared read-only.";
    return st?.status?.error ?? "Starting…";
  }
</script>

{#if !st}
  <p class="st-note">{sharing.error ?? "Reading sharing settings…"}</p>
{:else}
  <div class="st-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Disk sharing</div>
        <div class="st-sub">
          {#if !st.service_enabled}
            Paused. Nothing is shared, whatever is switched on below.
          {:else if !anyShared}
            On, but no disk is shared yet. Switch one on below.
          {:else if st.status?.running}
            Running{st.status.host ? ` on ${st.status.host}` : ""}, reachable only over your tailnet.
          {:else}
            {st.status?.error ?? "Starting…"}
          {/if}
        </div>
      </div>
      <label class="st-switch" title="Turn all sharing on or off">
        <input type="checkbox" checked={st.service_enabled} disabled={busy} onchange={(e) => sharing.setService(e.currentTarget.checked)} />
        <span></span>
      </label>
    </div>
  </div>

  {#if blocked}
    <p class="st-warn">Sharing needs setup first: {st.blocked_by.join(", ")}. See the checks below.</p>
  {:else if st.warnings.length}
    <p class="st-note">Can't verify: {st.warnings.join(", ")}. Sharing works if that is in place.</p>
  {/if}

  <div class="st-section">Your disks</div>
  <div class="st-card">
    {#each st.disks as d (d.mount)}
      <div class="st-block disk">
        <div class="head">
          <div class="st-main">
            <div class="st-title">
              {d.label || d.mount} <span class="st-dim">{d.fs_type} · {fmtSize(d.total)}</span>
              {#if d.sensitive}<span class="tag" title="Holds system files and personal data. You're asked to confirm before sharing it.">System disk</span>{/if}
            </div>
            <div class="st-sub"><span class="st-mono">{d.mount}</span></div>
            <div class="st-sub" class:st-danger={d.shared && !d.live && !!st.status?.error}>{stateLine(d)}</div>
          </div>
          <label class="st-switch" title={d.shared ? "Stop sharing" : "Share this disk"}>
            <input
              type="checkbox"
              checked={d.shared}
              disabled={busy || !d.eligible || (!d.shared && blocked)}
              onchange={(e) => toggleShare(d, e)}
            />
            <span></span>
          </label>
        </div>
        {#if d.shared}
          <div class="detail">
            <label class="line">
              <span>Name on other devices</span>
              <input
                class="st-input"
                maxlength="63"
                value={names[d.mount] ?? d.share_name}
                oninput={(e) => (names[d.mount] = e.currentTarget.value)}
                onblur={() => rename(d)}
                onkeydown={(e) => e.key === "Enter" && e.currentTarget.blur()}
                disabled={busy}
              />
            </label>
            <label class="line">
              <span>Let others change and delete files</span>
              <span class="st-switch">
                <input type="checkbox" checked={d.writable} disabled={busy} onchange={(e) => toggleWrite(d, e)} />
                <span></span>
              </span>
            </label>
            {#if d.address}
              <div class="line">
                <code class="st-mono addr">{d.address}</code>
                <button class="st-btn" onclick={() => copy(d.mount, d.address ?? "")}>{copied === d.mount ? "Copied" : "Copy address"}</button>
              </div>
            {/if}
          </div>
        {/if}
      </div>
    {:else}
      <div class="st-row"><div class="st-main"><div class="st-sub">No disks found.</div></div></div>
    {/each}
  </div>
  <p class="st-note">
    Every mounted disk can be shared. Disks marked <b>System disk</b> (the system, home and boot disks) hold passwords, keys and
    settings, so Prism asks you to confirm before sharing one and again before allowing writes. Shares start read-only.
  </p>

  <div class="st-section">Who can connect</div>
  <p class="st-note">
    Each person has their own password and their own access to each disk. Nobody else on your tailnet can reach the shares at all.
    A new person starts with read-only access.
  </p>
  {#each st.users as u (u.id)}
    <div class="st-card person">
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">{u.is_you ? "You" : u.login}</div>
          <div class="st-sub">{u.is_you ? `${u.login}, ` : ""}{u.devices.join(", ")}</div>
        </div>
        <label class="st-switch" title={u.is_you ? "You are always allowed" : "Let this person's devices connect"}>
          <input type="checkbox" checked={u.allowed} disabled={u.is_you || busy} onchange={(e) => sharing.setUser(u.id, e.currentTarget.checked)} />
          <span></span>
        </label>
      </div>

      {#if u.allowed}
        {#if !anyShared}
          <div class="st-block"><div class="st-sub">Share a disk above, then choose what {u.is_you ? "you" : "they"} can do with it here.</div></div>
        {:else}
          <div class="st-block access">
            {#each st.disks.filter((d) => d.shared) as d (d.mount)}
              <label class="line">
                <span>{d.label || d.mount} <span class="st-dim st-mono">{d.share_name}</span></span>
                <select class="st-select" value={levelOf(u, d)} disabled={busy} onchange={(e) => changeAccess(u, d, e)}>
                  {#each ["none", "ro", "rw"] as lvl}
                    <option value={lvl}>{LEVEL_LABEL[lvl as AccessChoice]}</option>
                  {/each}
                </select>
              </label>
            {/each}
          </div>
        {/if}
        <div class="st-row">
          <div class="st-main">
            <div class="st-title">Password</div>
            <div class="st-sub">
              {#if shown[u.id]}<code class="st-mono">{shown[u.id]}</code>{:else}Hidden. Sign in as <b>{st.login}</b> with it.{/if}
            </div>
          </div>
          {#if shown[u.id]}
            <button class="st-btn" onclick={() => copy("pw:" + u.id, shown[u.id])}>{copied === "pw:" + u.id ? "Copied" : "Copy"}</button>
            <button class="st-btn quiet" onclick={() => hide(u.id)}>Hide</button>
          {:else}
            <button class="st-btn" onclick={() => reveal(u.id)}>Show</button>
          {/if}
          <button class="st-btn quiet" disabled={busy} onclick={() => newPassword(u)}>New password</button>
        </div>
      {/if}
    </div>
  {:else}
    <div class="st-card"><div class="st-row"><div class="st-main"><div class="st-sub">No tailnet people found. Is Tailscale connected?</div></div></div></div>
  {/each}

  <div class="st-section">Connecting from another computer</div>
  <div class="st-card">
    <div class="st-block">
      <div class="st-sub">
        On a Mac: Finder → Go → Connect to Server, enter a disk's address from above, sign in as <b>{st.login}</b> with that person's
        password, and tick "Remember this password in my keychain" so it never asks again. Each disk opens as its own drive. If
        the drive doesn't show in Finder's sidebar, tick "Connected servers" under Finder → Settings → Sidebar, then relaunch Finder.
      </div>
    </div>
  </div>
{/if}
{#if sharing.error}<p class="st-danger">{sharing.error}</p>{/if}

<style>
  .disk {
    display: flex;
    flex-direction: column;
    gap: 0.7rem;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 1rem;
  }
  .detail {
    margin-left: 0.2rem;
    padding: 0.7rem 0.9rem;
    border-radius: 10px;
    background: color-mix(in srgb, currentColor 5%, transparent);
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }
  .line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    font-size: 0.9rem;
  }
  .line .st-input {
    max-width: 14rem;
  }
  .tag {
    margin-left: 0.4rem;
    font-size: 0.7rem;
    font-weight: 600;
    padding: 0.1rem 0.45rem;
    border-radius: 999px;
    color: var(--warn);
    border: 1px solid color-mix(in srgb, var(--warn) 45%, transparent);
    vertical-align: middle;
  }
  .person {
    margin-bottom: 0.7rem;
  }
  .access {
    display: flex;
    flex-direction: column;
    gap: 0.55rem;
  }
  .access .line .st-select {
    min-width: 11rem;
  }
  .addr {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 0.82rem;
  }
</style>
