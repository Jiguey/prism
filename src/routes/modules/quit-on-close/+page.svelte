<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import "$lib/components/settings/settings.css";
  import { quitOnClose as q } from "$lib/stores/mod_quit_on_close.svelte";

  let manual = $state("");
  let timer: ReturnType<typeof setInterval> | undefined;

  onMount(() => {
    q.load();
    timer = setInterval(() => q.refresh(), 3000);
  });
  onDestroy(() => clearInterval(timer));

  const nameOf = (c: string) => q.candidates.find((x) => x.class === c)?.name ?? null;
  const when = (s: number) => new Date(s * 1000).toLocaleTimeString();

  async function add() {
    await q.addApp(manual);
    manual = "";
  }
</script>

<div class="st-page">
  <h1 class="st-h1">Quit on close</h1>
  <p class="st-lead">
    When you close an app's last window, Prism asks the app to quit (SIGTERM) instead of leaving it
    running in the tray. Only apps you opt in are affected.
  </p>

  <div class="st-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-sub">
          Prism can't ask “are you sure?” when you close a window — KWin offers no hook for that. The
          app is asked to quit after a short grace period, and only if it still has no windows. Shell
          and desktop components (Plasma, KWin, KRunner, portals, Prism itself) are never touched.
        </div>
      </div>
    </div>
  </div>

  {#if q.error}<p class="st-danger">{q.error}</p>{/if}
  {#if q.status?.error}<p class="st-danger">{q.status.error}</p>{/if}

  <div class="st-section">Which apps</div>
  <div class="st-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Mode</div>
        <div class="st-sub">
          {q.settings.mode === "allowlist"
            ? "Only the apps listed below quit when their last window closes."
            : "Every app quits, except the ones listed below."}
        </div>
      </div>
      <div class="st-controls">
        <div class="st-seg">
          <button class:active={q.settings.mode === "allowlist"} onclick={() => q.setMode("allowlist")}>Only these apps</button>
          <button class:active={q.settings.mode === "all_except"} onclick={() => q.setMode("all_except")}>All apps except…</button>
        </div>
      </div>
    </div>

    {#each q.settings.apps as c (c)}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">{nameOf(c) ?? c}</div>
          <div class="st-sub"><span class="st-mono">{c}</span></div>
        </div>
        <div class="st-controls">
          <button class="st-btn danger" onclick={() => q.removeApp(c)}>Remove</button>
        </div>
      </div>
    {:else}
      <div class="st-row"><div class="st-main st-dim">No apps listed.</div></div>
    {/each}

    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Add app</div>
        <div class="st-sub">Pick a running app or type its window class (see Window rules for how to find one).</div>
      </div>
      <div class="st-controls">
        <input
          class="st-input"
          list="qoc-running"
          placeholder="window class"
          bind:value={manual}
          onkeydown={(e) => e.key === "Enter" && add()}
        />
        <datalist id="qoc-running">
          {#each q.candidates as c (c.class)}
            <option value={c.class}>{c.name ?? c.class}</option>
          {/each}
        </datalist>
        <button class="st-btn" disabled={!manual.trim()} onclick={add}>Add</button>
      </div>
    </div>
  </div>

  <div class="st-section">Timing</div>
  <div class="st-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Grace period</div>
        <div class="st-sub">How long to wait after the last window closes (so apps that reopen a window aren't killed).</div>
      </div>
      <div class="st-controls">
        <input
          class="st-input"
          type="number"
          min="0"
          max="30000"
          step="100"
          value={q.settings.grace_ms}
          onchange={(e) => q.setGrace(e.currentTarget.valueAsNumber)}
          style="width: 90px"
        />
        <span class="st-dim">ms</span>
      </div>
    </div>
  </div>

  <div class="st-section">Status</div>
  <div class="st-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">KWin script</div>
        <div class="st-sub">{q.status?.loaded ? "Loaded" : "Not loaded"} · {q.status?.tracked_windows ?? 0} windows tracked</div>
      </div>
      <div class="st-controls">
        <button class="st-btn" onclick={() => q.reload()}>Reload</button>
      </div>
    </div>
  </div>

  <div class="st-section">Recent actions</div>
  <div class="st-card">
    {#each q.status?.log ?? [] as l (l.at + ":" + l.pid + ":" + l.action)}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">{nameOf(l.class) ?? l.class}</div>
          <div class="st-sub"><span class="st-mono">{l.class}</span> · pid {l.pid} · {when(l.at)}</div>
        </div>
        <div class="st-controls"><span class={l.action === "quit" ? "" : "st-dim"}>{l.action}</span></div>
      </div>
    {:else}
      <div class="st-row"><div class="st-main st-dim">Nothing yet.</div></div>
    {/each}
  </div>
</div>
