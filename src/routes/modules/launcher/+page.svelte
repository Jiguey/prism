<script lang="ts">
  import "$lib/components/settings/settings.css";
  import { onMount } from "svelte";
  import { launcher, type MatchPreview } from "$lib/stores/mod_launcher.svelte";

  onMount(() => {
    launcher.load();
  });

  let query = $state("");
  let results = $state<MatchPreview[]>([]);
  let searching = $state(false);
  let searchError = $state<string | null>(null);
  let seq = 0;

  $effect(() => {
    const q = query;
    const mine = ++seq;
    if (q.trim().length < 2) {
      results = [];
      searching = false;
      return;
    }
    searching = true;
    const t = setTimeout(async () => {
      try {
        const r = await launcher.testMatch(q);
        if (mine === seq) {
          results = r;
          searchError = null;
        }
      } catch (err) {
        if (mine === seq) searchError = err instanceof Error ? err.message : String(err);
      } finally {
        if (mine === seq) searching = false;
      }
    }, 120);
    return () => clearTimeout(t);
  });

  const status = $derived(launcher.status);
  const allGood = $derived(
    !!status && status.plugin_installed && status.service_running && status.krunner_running,
  );

  function kindOf(id: string) {
    if (id.startsWith("cmd:")) return "command";
    if (id.startsWith("note:")) return "note";
    if (id.startsWith("mod:")) return "module";
    if (id.startsWith("page:")) return "page";
    return "other";
  }
</script>

<div class="st-page">
  <h1>Launcher</h1>
  <p class="st-lead">
    Prism registers itself as a KRunner plugin. Press KRunner's shortcut (usually
    <kbd>Alt</kbd>+<kbd>Space</kbd>) and type: saved commands, notes, module toggles and Prism
    pages show up next to KRunner's own results. Saved commands are copied to the clipboard,
    never run.
  </p>

  {#if launcher.error}
    <p class="error">{launcher.error}</p>
  {/if}

  <section>
    <h2>Status</h2>
    {#if !status}
      <p class="dim">Checking…</p>
    {:else}
      <ul class="rows">
        <li>
          <span class="dot" class:ok={status.plugin_installed} class:bad={!status.plugin_installed}
          ></span>
          <div>
            <div class="label">Plugin file</div>
            <div class="detail" title={status.plugin_path}>
              {status.plugin_installed
                ? "Registered in KRunner's plugin directory"
                : "Missing — reinstall the module"}
            </div>
          </div>
        </li>
        <li>
          <span class="dot" class:ok={status.service_running} class:bad={!status.service_running}
          ></span>
          <div>
            <div class="label">Runner service</div>
            <div class="detail">
              {status.service_running
                ? "org.prism.Runner is on the session bus"
                : "Not running — enable the module on the Modules page"}
            </div>
          </div>
        </li>
        <li>
          <span class="dot" class:ok={status.krunner_running} class:warn={!status.krunner_running}
          ></span>
          <div>
            <div class="label">KRunner</div>
            <div class="detail">
              {status.krunner_running
                ? "Running"
                : "Not running right now — it starts on its shortcut and will load the plugin then"}
            </div>
          </div>
        </li>
      </ul>
      <div class="actions">
        <button class="st-btn" onclick={() => launcher.load()} disabled={launcher.loading}>
          Refresh
        </button>
        <button
          class="st-btn primary"
          onclick={() => launcher.restartKrunner()}
          disabled={launcher.restarting}
        >
          {launcher.restarting ? "Restarting…" : "Restart KRunner"}
        </button>
        {#if launcher.restartedAt}
          <span class="dim small">Done — press the KRunner shortcut to bring it back.</span>
        {/if}
      </div>
      <p class="dim small">
        KRunner reads its plugin list only at startup, so a restart is needed once after
        installing (or uninstalling) this module. Prism asks it to quit; it comes back by itself
        the next time you press its shortcut.
        {#if allGood}
          Everything is in place.
        {/if}
      </p>
    {/if}
  </section>

  <section>
    <h2>Try a query</h2>
    <p class="dim small">
      Runs the same matcher KRunner calls, without opening KRunner. Results need at least two
      characters.
    </p>
    <input
      type="text"
      class="query"
      placeholder="e.g. cmd ports, prism appearance, prism disable cleaner, todo"
      bind:value={query}
    />
    {#if searchError}
      <p class="error">{searchError}</p>
    {:else if query.trim().length >= 2 && !searching && results.length === 0}
      <p class="dim small">No Prism results for “{query}”.</p>
    {:else if results.length}
      <ul class="results">
        {#each results as r (r.id)}
          <li>
            <span class="kind {kindOf(r.id)}">{kindOf(r.id)}</span>
            <div>
              <div class="label">{r.text}</div>
              {#if r.subtext}
                <div class="detail mono">{r.subtext}</div>
              {/if}
            </div>
            <span class="id">{r.id}</span>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  <section>
    <h2>Triggers</h2>
    <table>
      <tbody>
        <tr>
          <td><code>cmd &lt;text&gt;</code></td>
          <td>
            Saved commands from the Notes module's <em>Commands</em> notebook, matched on title,
            tags and the command itself. <code>cmd</code> alone lists them all. Selecting one
            copies the command to the clipboard; commands with <code>{"{{placeholders}}"}</code>
            are copied as-is.
          </td>
        </tr>
        <tr>
          <td><code>prism &lt;page&gt;</code></td>
          <td>
            Opens a Prism page: general, appearance, applications, modules, permissions, icons,
            themes, sounds, settings.
          </td>
        </tr>
        <tr>
          <td><code>prism enable &lt;module&gt;</code><br /><code>prism disable &lt;module&gt;</code></td>
          <td>Turns an installed module on or off.</td>
        </tr>
        <tr>
          <td><code>&lt;anything&gt;</code></td>
          <td>
            Without a trigger word, KRunner also gets saved commands, notes (by file name) and
            module toggles whose name contains the text, ranked below its own results.
          </td>
        </tr>
      </tbody>
    </table>
    <p class="dim small">
      Every match offers a secondary <em>Copy to clipboard</em> action (notes copy their full
      text). Prism never executes a saved command.
    </p>
  </section>
</div>

<style>
  .dim {
    color: var(--text-dim);
    font-size: 0.9rem;
  }
  .small {
    font-size: 0.82rem;
  }
  .error {
    color: var(--danger);
  }
  kbd {
    font-family: inherit;
    font-size: 0.8em;
    padding: 0.05rem 0.35rem;
    border: 1px solid var(--border);
    border-bottom-width: 2px;
    border-radius: 4px;
    background: var(--surface);
  }
  code {
    font-family: monospace;
    font-size: 0.85em;
    padding: 0.05rem 0.3rem;
    border-radius: 4px;
    background: var(--surface-active);
  }
  h2 {
    margin: 0 0 0.4rem;
    font-size: 1.05rem;
    font-weight: 700;
  }
  .rows,
  .results {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .rows li,
  .results li {
    display: flex;
    align-items: center;
    gap: 0.8rem;
    padding: 0.55rem 0;
    border-bottom: 1px solid var(--border);
  }
  .rows li:last-child,
  .results li:last-child {
    border-bottom: 0;
  }
  .dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--surface-active);
    flex-shrink: 0;
  }
  .dot.ok {
    background: var(--ok);
  }
  .dot.warn {
    background: var(--warn);
  }
  .dot.bad {
    background: var(--danger);
  }
  .label {
    font-weight: 500;
    font-size: 0.92rem;
  }
  .detail {
    font-size: 0.8rem;
    color: var(--text-dim);
  }
  .mono {
    font-family: monospace;
    white-space: pre-wrap;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin-top: 0.8rem;
  }
  .query {
    width: 100%;
    box-sizing: border-box;
    padding: 0.55rem 0.8rem;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--surface-active);
    color: inherit;
    font-size: 0.95rem;
    margin-bottom: 0.8rem;
  }
  .kind {
    font-size: 0.7rem;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    padding: 0.12rem 0.45rem;
    border-radius: 999px;
    background: var(--surface-active);
    color: var(--text-dim);
    flex-shrink: 0;
    min-width: 4.5rem;
    text-align: center;
  }
  .kind.command {
    color: var(--accent);
  }
  .results .id {
    margin-left: auto;
    font-family: monospace;
    font-size: 0.72rem;
    color: var(--text-dim);
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.88rem;
  }
  td {
    padding: 0.5rem 0.6rem;
    border-bottom: 1px solid var(--border);
    vertical-align: top;
  }
  td:first-child {
    white-space: nowrap;
    width: 1%;
  }
  section {
    background: var(--surface);
    border-radius: 10px;
    padding: 0.7rem 0.9rem;
  }
</style>
