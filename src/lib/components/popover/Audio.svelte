<script lang="ts">
  import Icon from "./Icon.svelte";
  import {
    setAppVolume,
    setDefaultOutput,
    setInputVolume,
    setMute,
    setOutputVolume,
    throttle,
    type AudioState,
    type MuteKind,
  } from "$lib/stores/mod_audio.svelte";

  // The prop is called `state` (host contract); alias it so it does not shadow `$state`.
  let { state: snap, onchange }: { state: AudioState | null; onchange?: () => void } = $props();

  let error = $state<string | null>(null);
  /** Values being dragged, keyed by `kind:target`, so polling doesn't fight the thumb. */
  let drag = $state<Record<string, number>>({});

  const outputs = $derived(snap?.outputs ?? []);
  const apps = $derived(snap?.apps ?? []);
  const inputs = $derived(snap?.inputs ?? []);
  const output = $derived(outputs.find((o) => o.default) ?? outputs[0]);
  const mic = $derived(inputs.find((i) => i.default) ?? inputs[0]);

  async function act(fn: () => Promise<unknown>) {
    error = null;
    try {
      await fn();
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      onchange?.();
    }
  }

  const send: Record<MuteKind, (target: string, v: number) => Promise<unknown>> = {
    output: (t, v) => setOutputVolume(t, v),
    app: (t, v) => setAppVolume(Number(t), v),
    input: (t, v) => setInputVolume(t, v),
  };

  const live = throttle((kind: MuteKind, target: string, v: number) => {
    send[kind](target, v).catch(() => {});
  }, 100);

  function key(kind: MuteKind, target: string | number) {
    return `${kind}:${target}`;
  }
  function value(kind: MuteKind, target: string | number, fallback: number) {
    return drag[key(kind, target)] ?? fallback;
  }
  function oninput(kind: MuteKind, target: string | number, e: Event) {
    const v = Number((e.currentTarget as HTMLInputElement).value);
    drag[key(kind, target)] = v;
    live(kind, String(target), v);
  }
  async function onchangeVol(kind: MuteKind, target: string | number, e: Event) {
    const v = Number((e.currentTarget as HTMLInputElement).value);
    await act(() => send[kind](String(target), v));
    delete drag[key(kind, target)];
  }
  function toggleMute(kind: MuteKind, target: string | number, muted: boolean) {
    act(() => setMute(kind, String(target), !muted));
  }
</script>

{#snippet slider(kind: MuteKind, target: string | number, pct: number)}
  <div class="slider">
    <input
      type="range"
      min="0"
      max="150"
      step="1"
      value={value(kind, target, pct)}
      oninput={(e) => oninput(kind, target, e)}
      onchange={(e) => onchangeVol(kind, target, e)}
    />
    <span class="tick" aria-hidden="true"></span>
  </div>
  <span class="pv-value pct">{value(kind, target, pct)}%</span>
{/snippet}

{#if snap}
  {#if error}<p class="pv-hint err">{error}</p>{/if}

  <div class="pv-section-title">Output</div>
  <div class="pv-card">
    {#if output}
      <div class="pv-row">
        <div class="pv-grow">
          <div class="name">{output.description}</div>
          <div class="pv-sub">Default output</div>
        </div>
        {#if outputs.length > 1}
          <select class="sel" value={output.name} onchange={(e) => act(() => setDefaultOutput(e.currentTarget.value))} aria-label="Output device">
            {#each outputs as o (o.name)}
              <option value={o.name}>{o.description}</option>
            {/each}
          </select>
        {/if}
      </div>
      <div class="pv-row">
        <button class="mute" class:on={output.muted} onclick={() => toggleMute("output", output.name, output.muted)} title={output.muted ? "Unmute" : "Mute"} aria-label="Mute output">
          <Icon name="sound" size={18} />
        </button>
        {@render slider("output", output.name, output.volume_percent)}
      </div>
    {:else}
      <div class="pv-row"><span class="pv-sub">No output devices</span></div>
    {/if}
  </div>

  <div class="pv-section-title">Apps</div>
  <div class="pv-card">
    {#each apps as a, i (a.id)}
      {#if i > 0}<div class="pv-divider"></div>{/if}
      <div class="pv-row">
        <span class="glyph" aria-hidden="true">{(a.name[0] ?? "?").toUpperCase()}</span>
        <div class="pv-grow name">{a.name}</div>
        <button class="mute" class:on={a.muted} onclick={() => toggleMute("app", a.id, a.muted)} title={a.muted ? "Unmute" : "Mute"} aria-label="Mute {a.name}">
          <Icon name="sound" size={18} />
        </button>
      </div>
      <div class="pv-row sub-row">
        {@render slider("app", a.id, a.volume_percent)}
      </div>
    {:else}
      <div class="pv-row"><span class="pv-sub">Nothing is playing</span></div>
    {/each}
  </div>

  <div class="pv-section-title">Microphone</div>
  <div class="pv-card">
    {#if mic}
      <div class="pv-row">
        <div class="pv-grow">
          <div class="name">{mic.description}</div>
          <div class="pv-sub">{mic.muted ? "Muted" : "Live"}</div>
        </div>
        <label class="pv-switch" title={mic.muted ? "Unmute microphone" : "Mute microphone"}>
          <input type="checkbox" checked={mic.muted} onchange={() => toggleMute("input", mic.name, mic.muted)} aria-label="Mute microphone" />
          <span></span>
        </label>
      </div>
      <div class="pv-row sub-row">
        {@render slider("input", mic.name, mic.volume_percent)}
      </div>
    {:else}
      <div class="pv-row"><span class="pv-sub">No microphone found</span></div>
    {/if}
  </div>
{:else}
  <div class="pv-card"><div class="pv-row"><span class="pv-sub">Audio is unavailable</span></div></div>
{/if}

<style>
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sel {
    font: inherit;
    font-size: 0.85rem;
    max-width: 15rem;
    padding: 0.3rem 0.5rem;
    border-radius: 8px;
    border: 1px solid var(--pv-border);
    background: var(--pv-chip);
    color: var(--text);
  }
  .slider {
    position: relative;
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
  }
  .slider input {
    width: 100%;
    accent-color: var(--accent);
    margin: 0;
  }
  /* 100% marker: 100/150 of the track. */
  .tick {
    position: absolute;
    left: calc(100% / 1.5);
    top: 50%;
    width: 1px;
    height: 10px;
    transform: translateY(-50%);
    background: var(--text-dim);
    opacity: 0.5;
    pointer-events: none;
  }
  .pct {
    width: 3.2rem;
    text-align: right;
    flex-shrink: 0;
  }
  .sub-row {
    padding-top: 0;
  }
  .mute {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    flex-shrink: 0;
    border: none;
    border-radius: 50%;
    background: var(--pv-chip);
    color: var(--text);
    cursor: pointer;
  }
  .mute:hover {
    background: var(--pv-chip-hover);
  }
  .mute.on {
    color: var(--text-dim);
    opacity: 0.6;
    text-decoration: line-through;
  }
  .glyph {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 7px;
    background: var(--pv-chip);
    font-size: 0.8rem;
    font-weight: 700;
    flex-shrink: 0;
  }
  .err {
    color: var(--danger, #e5484d);
  }
</style>
