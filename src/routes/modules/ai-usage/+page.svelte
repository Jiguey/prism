<script lang="ts">
  import { onMount } from "svelte";
  import {
    aiUsage,
    DEFAULT_SETTINGS,
    formatCost,
    formatTokens,
    type AiUsageSettings,
    type SourceReport,
    type Totals,
  } from "$lib/stores/mod_ai_usage.svelte";
  import "$lib/components/settings/settings.css";

  let settings = $state<AiUsageSettings>({ ...DEFAULT_SETTINGS, sources: { ...DEFAULT_SETTINGS.sources } });
  let loaded = $state(false);
  let saving = $state(false);
  let saved = $state(false);
  let saveError = $state<string | null>(null);

  onMount(() => {
    aiUsage.load();
    aiUsage.getSettings().then((s) => {
      settings = s;
      loaded = true;
    });
    const un = aiUsage.subscribe();
    return un;
  });

  const report = $derived(aiUsage.report);
  const max = $derived(Math.max(1, ...(report?.daily.map((d) => d.total) ?? [0])));

  async function save() {
    saving = true;
    saveError = null;
    try {
      const s: AiUsageSettings = {
        ...settings,
        refresh_mins: Math.max(1, Math.floor(Number(settings.refresh_mins) || 5)),
      };
      await aiUsage.saveSettings(s);
      settings = s;
      saved = true;
      setTimeout(() => (saved = false), 2000);
    } catch (err) {
      saveError = err instanceof Error ? err.message : String(err);
    } finally {
      saving = false;
    }
  }

  const windows = (s: SourceReport): [string, Totals][] => [
    ["Today", s.today],
    ["7 days", s.week],
    ["30 days", s.month],
    ["All time", s.all],
  ];

  function dayLabel(d: string) {
    return d.slice(5);
  }
</script>

<div class="st-page">
  <h1 class="st-h1">AI Usage</h1>
  <p class="st-lead">
    Tokens and sessions used by Claude Code, Codex and OpenCode, read from their local logs. Total =
    input + output + cache read + cache write.
  </p>

  <div class="st-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Status</div>
        <div class="st-sub">
          {#if report?.scanning}
            Scanning logs… {report.progress.done}/{report.progress.total} files
          {:else if report?.last_scan}
            Last scan {new Date(report.last_scan * 1000).toLocaleTimeString()}
          {:else}
            No scan has completed yet.
          {/if}
        </div>
      </div>
      <button class="st-btn" onclick={() => aiUsage.refresh()} disabled={report?.scanning}>Refresh now</button>
    </div>
    <div class="st-row">
      <div class="st-main"><div class="st-title">Refresh every</div></div>
      <div class="st-controls">
        <input class="st-input num" type="number" min="1" step="1" bind:value={settings.refresh_mins} disabled={!loaded} />
        <span class="st-sub">min</span>
      </div>
    </div>
    {#each [["claude", "Claude Code", "~/.claude/projects"], ["codex", "Codex CLI", "~/.codex/sessions"], ["opencode", "OpenCode", "~/.local/share/opencode/opencode.db"]] as [id, name, path] (id)}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">{name}</div>
          <div class="st-sub st-mono">{path}</div>
        </div>
        <label class="st-switch">
          <input
            type="checkbox"
            checked={settings.sources[id as keyof AiUsageSettings["sources"]]}
            disabled={!loaded}
            onchange={(e) => (settings.sources[id as keyof AiUsageSettings["sources"]] = e.currentTarget.checked)}
          />
          <span></span>
        </label>
      </div>
    {/each}
    <div class="st-row">
      <div class="st-main">
        {#if saveError}<span class="st-danger">{saveError}</span>{/if}
      </div>
      <button class="st-btn primary" onclick={save} disabled={saving || !loaded}>
        {saving ? "Saving…" : saved ? "Saved" : "Save"}
      </button>
    </div>
  </div>

  {#if report?.errors.length}
    {#each report.errors as e, i (i)}
      <p class="st-warn">{e}</p>
    {/each}
  {/if}

  {#if report}
    <div class="st-section">Last 14 days</div>
    <div class="st-card">
      <svg class="chart" viewBox="0 0 280 90" preserveAspectRatio="none" role="img" aria-label="Tokens per day">
        {#each report.daily as d, i (d.date)}
          {@const h = d.total > 0 ? Math.max(2, (d.total / max) * 70) : 1}
          <rect x={i * 20 + 2} y={75 - h} width="16" height={h} rx="2" class:today={i === report.daily.length - 1}>
            <title>{d.date}: {formatTokens(d.total)} tokens</title>
          </rect>
          {#if i % 2 === 1 || i === 0}
            <text x={i * 20 + 10} y="88" text-anchor="middle">{dayLabel(d.date)}</text>
          {/if}
        {/each}
      </svg>
    </div>

    {#each report.sources as s (s.id)}
      <div class="st-section">{s.name}</div>
      <div class="st-card">
        {#if !s.enabled}
          <p class="st-sub pad">Disabled.</p>
        {:else if !s.found}
          <p class="st-sub pad">Not found on this machine.</p>
        {:else}
          <table>
            <thead>
              <tr>
                <th></th><th>Input</th><th>Output</th><th>Cache read</th><th>Cache write</th><th>Total</th>
                <th>Sessions</th><th>Cost</th>
              </tr>
            </thead>
            <tbody>
              {#each windows(s) as [label, t] (label)}
                <tr>
                  <td class="lbl">{label}</td>
                  <td>{formatTokens(t.input)}</td>
                  <td>{formatTokens(t.output)}</td>
                  <td>{formatTokens(t.cache_read)}</td>
                  <td>{formatTokens(t.cache_write)}</td>
                  <td class="tot">{formatTokens(t.total)}</td>
                  <td>{t.sessions}</td>
                  <td>{formatCost(t.cost_usd)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
          {#if s.models.length}
            <div class="st-sub models">
              Top models, 7 days:
              {#each s.models as m, i (m.model)}{i ? " · " : " "}<span class="st-mono">{m.model}</span> {formatTokens(m.total)}{/each}
            </div>
          {/if}
        {/if}
      </div>
    {/each}

    <div class="st-section">Top models, 7 days (all sources)</div>
    <div class="st-card">
      {#each report.overall.models as m (m.model)}
        <div class="st-row">
          <div class="st-main">
            <div class="st-title st-mono">{m.model}</div>
            <div class="st-sub">{m.messages} messages · in {formatTokens(m.input)} · out {formatTokens(m.output)}</div>
          </div>
          <div class="st-title">{formatTokens(m.total)}</div>
        </div>
      {:else}
        <p class="st-sub pad">No usage in the last 7 days.</p>
      {/each}
    </div>
  {:else}
    <p class="st-sub">Waiting for the first scan… (is the module enabled?)</p>
  {/if}

  <p class="st-note">
    Reads local logs only. Message text is never read into Prism's memory beyond parsing token counters.
    Cost is shown only where a log records it; Prism never estimates prices.
  </p>
</div>

<style>
  .chart {
    width: 100%;
    height: 120px;
    display: block;
    margin: 0.8rem 0;
  }
  .chart rect {
    fill: var(--accent);
    opacity: 0.6;
  }
  .chart rect.today {
    opacity: 1;
  }
  .chart text {
    fill: var(--text-dim);
    font-size: 7px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.85rem;
    font-variant-numeric: tabular-nums;
  }
  th {
    text-align: right;
    font-weight: 600;
    font-size: 0.75rem;
    color: var(--text-dim);
    padding: 0.6rem 0.4rem 0.4rem;
    border-bottom: 1px solid var(--border);
  }
  td {
    text-align: right;
    padding: 0.45rem 0.4rem;
    border-bottom: 1px solid var(--border);
  }
  tr:last-child td {
    border-bottom: none;
  }
  td.lbl {
    text-align: left;
    color: var(--text-dim);
  }
  td.tot {
    font-weight: 600;
  }
  .models {
    padding: 0.2rem 0 0.8rem;
  }
  .pad {
    padding: 0.8rem 0;
    margin: 0;
  }
</style>
