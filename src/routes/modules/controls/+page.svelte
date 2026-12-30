<script lang="ts">
  import { onMount } from "svelte";
  import "$lib/components/settings/settings.css";
  import { controls, GROUP_ORDER, type ControlSetting } from "$lib/stores/mod_controls.svelte";

  let drag = $state<Record<string, number>>({});

  onMount(() => controls.load());

  async function commitRange(s: ControlSetting, v: number) {
    await controls.set(s.id, v);
    delete drag[s.id];
  }
  function shown(s: ControlSetting) {
    return Math.round(((drag[s.id] ?? (s.value as number)) as number) * 100) / 100;
  }
</script>

<div class="st-page">
  <h1 class="st-h1">Controls</h1>
  <p class="st-lead">Switches for mouse, keyboard and window features.</p>

  {#if controls.error}<p class="st-danger">{controls.error}</p>{/if}

  {#each GROUP_ORDER as group (group)}
    {@const rows = controls.byGroup(group)}
    {#if rows.length}
      <div class="st-section">{group}</div>
      <div class="st-card">
        {#each rows as s (s.id)}
          <div class="st-row">
            <div class="st-main">
              <div class="st-title">
                {#if s.changed}<span class="dot" title="Differs from the KDE default"></span>{/if}{s.label}
              </div>
              <div class="st-sub">
                {s.description}{#if s.needs} <span class="st-dim">({s.needs})</span>{/if}
              </div>
            </div>
            <div class="st-controls">
              {#if s.kind === "bool"}
                <label class="st-switch">
                  <input
                    type="checkbox"
                    checked={s.value === true}
                    onchange={(e) => controls.set(s.id, e.currentTarget.checked)}
                  />
                  <span></span>
                </label>
              {:else if s.kind === "choice" && s.choices}
                {#if s.choices.length <= 3}
                  <div class="st-seg">
                    {#each s.choices as c (c.value)}
                      <button class:active={s.value === c.value} onclick={() => controls.set(s.id, c.value)}
                        >{c.label}</button
                      >
                    {/each}
                  </div>
                {:else}
                  <select
                    class="st-select"
                    value={s.value as string}
                    onchange={(e) => controls.set(s.id, e.currentTarget.value)}
                  >
                    {#each s.choices as c (c.value)}<option value={c.value}>{c.label}</option>{/each}
                  </select>
                {/if}
              {:else}
                <input
                  type="range"
                  min={s.min ?? 0}
                  max={s.max ?? 100}
                  step={s.step ?? 1}
                  value={drag[s.id] ?? (s.value as number)}
                  oninput={(e) => (drag[s.id] = e.currentTarget.valueAsNumber)}
                  onchange={(e) => commitRange(s, e.currentTarget.valueAsNumber)}
                />
                <span class="st-mono num">{shown(s)}</span>
              {/if}
              {#if s.changed}
                <button class="st-btn quiet" onclick={() => controls.reset(s.id)}>Reset</button>
              {/if}
            </div>
          </div>
        {/each}
      </div>
    {/if}
  {/each}

  <p class="st-note">
    Settings are standard KDE settings; Prism records what they were so uninstalling this feature restores
    them.
  </p>
</div>

<style>
  .dot {
    display: inline-block;
    width: 7px;
    height: 7px;
    margin-right: 0.45rem;
    border-radius: 50%;
    background: var(--accent);
    vertical-align: middle;
  }
  .num {
    min-width: 3ch;
    text-align: right;
  }
</style>
