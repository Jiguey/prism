<script lang="ts">
  import { onMount } from "svelte";
  import "$lib/components/settings/settings.css";
  import {
    emptyRule,
    summarize,
    windowRules,
    type Rule,
    type RuleProps,
  } from "$lib/stores/mod_window_rules.svelte";

  let draft = $state<Rule | null>(null);
  let titleText = $state("");
  let saving = $state(false);
  let confirmAll = $state(false);

  onMount(() => {
    windowRules.load();
    windowRules.loadWindows();
  });

  const owned = $derived(windowRules.rules.filter((r) => r.owned));
  const others = $derived(windowRules.rules.filter((r) => !r.owned));

  function startNew() {
    draft = emptyRule();
    titleText = "";
  }
  function edit(r: Rule) {
    draft = structuredClone($state.snapshot(r));
    titleText = r.match_title ?? "";
  }
  async function save() {
    if (!draft) return;
    saving = true;
    const r = $state.snapshot(draft) as Rule;
    r.match_title = titleText.trim() || null;
    if (await windowRules.save(r)) draft = null;
    saving = false;
  }
  async function removeAll() {
    confirmAll = false;
    await windowRules.removeAll();
  }

  type BoolKey = {
    [K in keyof RuleProps]: RuleProps[K] extends boolean | null ? K : never;
  }[keyof RuleProps];

  const boolRows: { key: BoolKey; label: string }[] = [
    { key: "above", label: "Keep above other windows" },
    { key: "below", label: "Keep below other windows" },
    { key: "skip_taskbar", label: "Skip taskbar" },
    { key: "skip_pager", label: "Skip pager" },
    { key: "skip_switcher", label: "Skip window switcher" },
    { key: "noborder", label: "No titlebar and frame" },
    { key: "fullscreen", label: "Fullscreen" },
    { key: "minimize", label: "Minimized" },
    { key: "maximize_h", label: "Maximize horizontally" },
    { key: "maximize_v", label: "Maximize vertically" },
  ];

  function toggleBool(key: BoolKey, on: boolean) {
    if (draft) draft.props[key] = on ? true : null;
  }
  function toggleNum(key: "opacity_active" | "opacity_inactive", on: boolean) {
    if (draft) draft.props[key] = on ? 80 : null;
  }
  function toggleSize(on: boolean) {
    if (draft) draft.props.size = on ? [800, 600] : null;
  }
  function togglePos(on: boolean) {
    if (draft) draft.props.position = on ? [100, 100] : null;
  }
  function pickApp(v: string) {
    if (!draft) return;
    draft.wmclass = v;
  }
</script>

<div class="st-page">
  <h1 class="st-h1">Window rules</h1>
  <p class="st-lead">
    Rules are standard KDE window rules and also appear in System Settings → Window Management →
    Window Rules.
  </p>

  {#if windowRules.error}<p class="st-danger">{windowRules.error}</p>{/if}

  <div class="st-section">Your rules</div>
  <div class="st-card">
    {#each owned as v (v.group)}
      {#if v.rule}
        <div class="st-row">
          <div class="st-main">
            <div class="st-title">{v.rule.name}</div>
            <div class="st-sub">
              <span class="st-mono">{v.rule.wmclass}</span>{v.rule.match_title
                ? ` · title contains “${v.rule.match_title}”`
                : ""}
            </div>
            <div class="chips">
              {#each summarize(v.rule) as c (c)}<span class="chip">{c}</span>{/each}
            </div>
          </div>
          <div class="st-controls">
            <label class="st-switch">
              <input
                type="checkbox"
                checked={v.enabled}
                onchange={(e) => windowRules.setEnabled(v.rule!.id, e.currentTarget.checked)}
              />
              <span></span>
            </label>
            <button class="st-btn" onclick={() => edit(v.rule!)}>Edit</button>
            <button class="st-btn danger" onclick={() => windowRules.remove(v.rule!.id)}>Delete</button>
          </div>
        </div>
      {/if}
    {:else}
      <div class="st-row"><div class="st-main st-dim">No rules yet.</div></div>
    {/each}
  </div>
  {#if !draft}
    <div><button class="st-btn primary" onclick={startNew}>Add rule</button></div>
  {/if}

  {#if draft}
    <div class="st-section">{draft.id ? "Edit rule" : "New rule"}</div>
    <div class="st-card editor">
      <div class="st-row">
        <div class="st-main"><div class="st-title">Name</div></div>
        <input class="st-input wide" bind:value={draft.name} placeholder="Terminal on top" />
      </div>
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">Application</div>
          <div class="st-sub">Window class (substring match). Pick a running app or type one.</div>
        </div>
        <input
          class="st-input wide"
          list="wr-windows"
          value={draft.wmclass}
          oninput={(e) => pickApp(e.currentTarget.value)}
          placeholder="org.kde.konsole"
        />
        <datalist id="wr-windows">
          {#each windowRules.windows as w (w.class + w.title)}
            <option value={w.class}>{w.title}</option>
          {/each}
        </datalist>
      </div>
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">Title contains</div>
          <div class="st-sub">Optional.</div>
        </div>
        <input class="st-input wide" bind:value={titleText} />
      </div>

      {#each boolRows as row (row.key)}
        <div class="st-row">
          <label class="st-main prop">
            <input
              type="checkbox"
              checked={draft.props[row.key] != null}
              onchange={(e) => toggleBool(row.key, e.currentTarget.checked)}
            />
            <span class="st-title">{row.label}</span>
          </label>
          {#if draft.props[row.key] != null}
            <label class="st-switch">
              <input type="checkbox" bind:checked={draft.props[row.key] as boolean} />
              <span></span>
            </label>
          {/if}
        </div>
      {/each}

      {#each [{ key: "opacity_active", label: "Opacity (active)" }, { key: "opacity_inactive", label: "Opacity (inactive)" }] as const as row (row.key)}
        <div class="st-row">
          <label class="st-main prop">
            <input
              type="checkbox"
              checked={draft.props[row.key] != null}
              onchange={(e) => toggleNum(row.key, e.currentTarget.checked)}
            />
            <span class="st-title">{row.label}</span>
          </label>
          {#if draft.props[row.key] != null}
            <input type="range" min="10" max="100" bind:value={draft.props[row.key] as number} />
            <span class="st-mono pct">{draft.props[row.key]}%</span>
          {/if}
        </div>
      {/each}

      <div class="st-row">
        <label class="st-main prop">
          <input type="checkbox" checked={draft.props.size != null} onchange={(e) => toggleSize(e.currentTarget.checked)} />
          <span class="st-title">Initial size</span>
        </label>
        {#if draft.props.size}
          <input class="st-input num" type="number" min="100" bind:value={draft.props.size[0]} />
          <span>×</span>
          <input class="st-input num" type="number" min="100" bind:value={draft.props.size[1]} />
        {/if}
      </div>
      <div class="st-row">
        <label class="st-main prop">
          <input type="checkbox" checked={draft.props.position != null} onchange={(e) => togglePos(e.currentTarget.checked)} />
          <span class="st-title">Initial position</span>
        </label>
        {#if draft.props.position}
          <input class="st-input num" type="number" bind:value={draft.props.position[0]} />
          <span>,</span>
          <input class="st-input num" type="number" bind:value={draft.props.position[1]} />
        {/if}
      </div>
      <div class="st-row">
        <div class="st-main"></div>
        <button class="st-btn" onclick={() => (draft = null)}>Cancel</button>
        <button class="st-btn primary" disabled={saving} onclick={save}>Save</button>
      </div>
    </div>
  {/if}

  {#if others.length}
    <div class="st-section">Other rules on this system</div>
    <div class="st-card">
      {#each others as v (v.group)}
        <div class="st-row">
          <div class="st-main">
            <div class="st-title">{v.description}</div>
            <div class="st-sub">Managed in System Settings — read only</div>
          </div>
        </div>
      {/each}
    </div>
  {/if}

  <div class="st-section">Uninstall</div>
  <div class="st-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Remove all Prism rules</div>
        <div class="st-sub">
          Uninstalling this module does not remove rules from the rules list reliably. Remove them
          here first.
        </div>
      </div>
      {#if confirmAll}
        <button class="st-btn danger" onclick={removeAll}>Confirm remove</button>
        <button class="st-btn" onclick={() => (confirmAll = false)}>Cancel</button>
      {:else}
        <button class="st-btn danger" disabled={!owned.length} onclick={() => (confirmAll = true)}>Remove all</button>
      {/if}
    </div>
  </div>
</div>

<style>
  .chips { display: flex; flex-wrap: wrap; gap: 0.3rem; margin-top: 0.4rem; }
  .chip {
    font-size: 0.75rem;
    padding: 0.1rem 0.5rem;
    border-radius: 999px;
    background: var(--surface-active);
    color: var(--text-dim);
  }
  .st-input.wide { width: 16rem; }
  .prop { display: flex; align-items: center; gap: 0.6rem; cursor: pointer; }
  .pct { width: 3rem; text-align: right; }
  .editor .st-row { gap: 0.6rem; }
</style>
