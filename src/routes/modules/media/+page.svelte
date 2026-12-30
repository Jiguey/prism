<script lang="ts">
  import "$lib/components/settings/settings.css";
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { openPath, revealItemInDir } from "@tauri-apps/plugin-opener";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import Icon from "$lib/components/popover/Icon.svelte";
  import { modules } from "$lib/stores/modules.svelte";
  import {
    basename,
    COMPRESSION_HINT,
    describe,
    dirname,
    FILTERS,
    formatBytes,
    media,
    savings,
    type Compression,
    type ImageFormat,
    type MediaInfo,
    type MediaJob,
    type MediaJobStatus,
    type MediaKind,
    type MediaMode,
  } from "$lib/stores/mod_media.svelte";

  const TABS: { key: MediaKind; label: string; noun: string }[] = [
    { key: "video", label: "Video", noun: "video" },
    { key: "gif", label: "GIF", noun: "GIF" },
    { key: "image", label: "Image", noun: "image" },
  ];
  const LEVELS: Compression[] = ["low", "medium", "high"];
  const FORMATS: { key: ImageFormat; label: string }[] = [
    { key: "keep", label: "Keep" },
    { key: "jpg", label: "JPG" },
    { key: "png", label: "PNG" },
    { key: "webp", label: "WebP" },
  ];

  let tab = $state<MediaKind>("video");
  let file = $state<string | null>(null);
  let info = $state<MediaInfo | null>(null);
  let probing = $state(false);
  let probeError = $state<string | null>(null);
  let over = $state(false);
  let outputDir = $state<string | null>(null);

  // Options (per tab where it matters; kept simple as one set).
  let startSecs = $state(0);
  let endSecs = $state(0);
  let mode = $state<MediaMode>("resolution");
  let compression = $state<Compression>("medium");
  let sizePx = $state(1280);
  let targetMb = $state(10);
  let gifFps = $state(12);
  let imageFormat = $state<ImageFormat>("keep");
  let quality = $state(80);

  let currentId = $state<string | null>(null);
  let startError = $state<string | null>(null);
  let revealError = $state<string | null>(null);

  const status = $derived(modules.byId("media"));
  const current = $derived(currentId ? media.byId(currentId) : null);
  const running = $derived(current?.state === "running");
  const noun = $derived(TABS.find((t) => t.key === tab)?.noun ?? "file");
  const recent = $derived([...media.jobs].reverse());

  const fileMismatch = $derived.by(() => {
    if (!info) return null;
    if (info.kind === "audio" || info.kind === "unknown") return "This file has no picture to compress.";
    if (tab === "image" && info.kind !== "image") return "This is not a still image; switch to the Video or GIF tab.";
    if (tab !== "image" && info.kind === "image") return "This is a still image; switch to the Image tab.";
    return null;
  });

  onMount(() => {
    modules.load();
    media.refresh();
    const unsub = media.subscribe();
    let unlistenDrop: (() => void) | null = null;
    let gone = false;
    getCurrentWebview()
      .onDragDropEvent((e) => {
        const t = e.payload.type;
        if (t === "enter" || t === "over") over = true;
        else if (t === "leave") over = false;
        else if (t === "drop") {
          over = false;
          const p = e.payload.paths[0];
          if (p) choose(p);
        }
      })
      .then((fn) => {
        if (gone) fn();
        else unlistenDrop = fn;
      });
    return () => {
      gone = true;
      unsub();
      unlistenDrop?.();
    };
  });

  async function choose(path: string) {
    file = path;
    info = null;
    probeError = null;
    startError = null;
    currentId = null;
    probing = true;
    try {
      const i = await media.probe(path);
      info = i;
      // Follow the file: a dropped PNG on the Video tab is still an image.
      if (i.kind === "image") tab = "image";
      else if (i.kind === "gif" && tab === "image") tab = "gif";
      else if (i.kind === "video" && tab === "image") tab = "video";
      if (i.duration_secs > 0) {
        startSecs = 0;
        endSecs = 0;
      }
    } catch (err) {
      probeError = err instanceof Error ? err.message : String(err);
    } finally {
      probing = false;
    }
  }

  async function pickFile() {
    const p = await open({ multiple: false, directory: false, filters: FILTERS[tab] });
    if (typeof p === "string") choose(p);
  }

  async function pickDir() {
    const p = await open({ directory: true, multiple: false, defaultPath: file ? dirname(file) : undefined });
    if (typeof p === "string") outputDir = p;
  }

  function num(v: unknown, fallback: number) {
    const n = Number(v);
    return Number.isFinite(n) ? n : fallback;
  }

  async function compress() {
    if (!file) return;
    startError = null;
    revealError = null;
    const job: MediaJob = {
      input: file,
      output_dir: outputDir,
      kind: tab,
      mode: tab === "video" ? mode : "resolution",
      compression,
      size_px: Math.max(16, Math.round(num(sizePx, 1280))),
      target_mb: tab === "video" && mode === "filesize" ? Math.max(0.1, num(targetMb, 10)) : null,
      start_secs: tab === "image" ? 0 : Math.max(0, num(startSecs, 0)),
      end_secs: tab === "image" ? 0 : Math.max(0, num(endSecs, 0)),
      gif_fps: tab === "gif" ? Math.max(1, Math.round(num(gifFps, 12))) : null,
      image_quality: tab === "image" ? Math.min(100, Math.max(1, Math.round(num(quality, 80)))) : null,
      image_format: tab === "image" ? imageFormat : null,
    };
    try {
      currentId = await media.start(job);
    } catch (err) {
      startError = err instanceof Error ? err.message : String(err);
    }
  }

  function cancel() {
    if (currentId) media.cancel(currentId);
  }

  function another() {
    file = null;
    info = null;
    currentId = null;
    probeError = null;
    startError = null;
  }

  async function reveal(j: MediaJobStatus) {
    if (!j.output) return;
    revealError = null;
    try {
      await revealItemInDir(j.output);
    } catch {
      try {
        await openPath(dirname(j.output));
      } catch (err) {
        revealError = err instanceof Error ? err.message : String(err);
      }
    }
  }

  function step(v: number, d: number, min: number, max: number, by: number) {
    return Math.min(max, Math.max(min, Math.round(v / by) * by + d * by));
  }

  function stateLabel(j: MediaJobStatus) {
    if (j.state === "running") return `${Math.round(j.percent)}%`;
    if (j.state === "done") return savings(j);
    if (j.state === "cancelled") return "Cancelled";
    return "Failed";
  }
</script>

<div class="st-page">
  <div class="head">
    <h1 class="st-h1">Media</h1>
    <span class="st-dim local">Local. No network.</span>
  </div>
  <p class="st-lead">Compress videos, GIFs and images with ffmpeg on this machine. Originals are never touched.</p>

  {#if status?.unavailable}
    <p class="st-note st-warn">{status.unavailable}. Install <code>ffmpeg</code> to use this module.</p>
  {/if}

  <div class="st-tabs">
    {#each TABS as t (t.key)}
      <button class:active={tab === t.key} disabled={running} onclick={() => (tab = t.key)}>{t.label}</button>
    {/each}
  </div>

  <!-- File + destination -->
  <div class="st-card">
    <div class="st-block">
      <div
        class="st-drop"
        class:over
        role="button"
        tabindex="0"
        onclick={() => !running && pickFile()}
        onkeydown={(e) => (e.key === "Enter" || e.key === " ") && !running && pickFile()}
      >
        {#if file}
          <span class="st-drop-title">{basename(file)}</span>
          {#if probing}
            <span>Reading…</span>
          {:else if info}
            <span>{describe(file, info).slice(basename(file).length + 3)}</span>
          {:else if probeError}
            <span class="st-danger">{probeError}</span>
          {/if}
          <span class="st-dim small">Drop another file or click to choose one.</span>
        {:else}
          <span class="st-drop-title">Choose file</span>
          <span>Drop a file here or click to choose one.</span>
        {/if}
      </div>
      {#if fileMismatch}
        <p class="st-note st-warn mismatch">{fileMismatch}</p>
      {/if}
    </div>
    <div class="st-row">
      <div class="st-icon"><Icon name="external" /></div>
      <div class="st-main">
        <div class="st-title">Output</div>
        <div class="st-sub">
          {#if outputDir}{outputDir}{:else}Automatic — next to the original as <span class="st-mono">name-compressed</span>{/if}
        </div>
      </div>
      <div class="st-controls">
        {#if outputDir}
          <button class="st-btn quiet" disabled={running} onclick={() => (outputDir = null)}>Automatic</button>
        {/if}
        <button class="st-btn" disabled={running} onclick={pickDir}>Destination</button>
      </div>
    </div>
  </div>

  <!-- Options -->
  <div class="st-card">
    <div class="st-card-title">Options</div>

    {#if tab !== "image"}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">Trim</div>
          <div class="st-sub">Seconds from the start; End 0 keeps everything to the end.</div>
        </div>
        <div class="st-controls">
          <label class="lbl">Start <input class="st-input num" type="number" min="0" step="0.1" bind:value={startSecs} disabled={running} /></label>
          <label class="lbl">End <input class="st-input num" type="number" min="0" step="0.1" bind:value={endSecs} disabled={running} /></label>
        </div>
      </div>
    {/if}

    {#if tab === "video"}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">Mode</div>
          <div class="st-sub">{mode === "resolution" ? "Quality-based (CRF); size follows." : "Two-pass encode aimed at a target size."}</div>
        </div>
        <div class="st-seg">
          <button class:active={mode === "resolution"} disabled={running} onclick={() => (mode = "resolution")}>Resolution</button>
          <button class:active={mode === "filesize"} disabled={running} onclick={() => (mode = "filesize")}>File size</button>
        </div>
      </div>
    {/if}

    {#if tab === "gif"}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">FPS</div>
          <div class="st-sub">Fewer frames per second make a much smaller GIF.</div>
        </div>
        <div class="st-controls">
          <button class="st-btn icon" disabled={running} onclick={() => (gifFps = step(gifFps, -1, 1, 60, 1))} aria-label="Lower FPS">−</button>
          <input class="st-input num" type="number" min="1" max="60" step="1" bind:value={gifFps} disabled={running} />
          <button class="st-btn icon" disabled={running} onclick={() => (gifFps = step(gifFps, 1, 1, 60, 1))} aria-label="Raise FPS">+</button>
        </div>
      </div>
    {/if}

    {#if tab === "image"}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">Format</div>
          <div class="st-sub">Keep uses the original format.</div>
        </div>
        <div class="st-seg">
          {#each FORMATS as f (f.key)}
            <button class:active={imageFormat === f.key} disabled={running} onclick={() => (imageFormat = f.key)}>{f.label}</button>
          {/each}
        </div>
      </div>
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">Quality</div>
          <div class="st-sub">Applies to JPG and WebP; PNG is lossless.</div>
        </div>
        <div class="st-controls">
          <input class="slider" type="range" min="1" max="100" step="1" bind:value={quality} disabled={running} />
          <span class="st-mono qv">{quality}</span>
        </div>
      </div>
    {:else}
      <div class="st-block">
        <div class="st-title">Compression</div>
        <div class="st-chip-grid three">
          {#each LEVELS as l (l)}
            <button class="st-chip grow" class:checked={compression === l} disabled={running} onclick={() => (compression = l)}>
              <span class="st-check">{compression === l ? "✓" : ""}</span>
              <span class="cap">{l}</span>
            </button>
          {/each}
        </div>
        <div class="st-sub">{COMPRESSION_HINT[compression]}</div>
      </div>
    {/if}

    {#if tab === "video" && mode === "filesize"}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">Target size</div>
          <div class="st-sub">Bitrate is derived from the clip length; very small targets bottom out at 200 kbit/s.</div>
        </div>
        <div class="st-controls">
          <input class="st-input num" type="number" min="0.1" step="0.5" bind:value={targetMb} disabled={running} />
          <span class="st-dim">MB</span>
        </div>
      </div>
    {:else}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">Size</div>
          <div class="st-sub">Maximum width in pixels; smaller inputs are not upscaled.</div>
        </div>
        <div class="st-controls">
          <button class="st-btn icon" disabled={running} onclick={() => (sizePx = step(sizePx, -1, 16, 7680, 160))} aria-label="Smaller">−</button>
          <input class="st-input num" type="number" min="16" max="7680" step="2" bind:value={sizePx} disabled={running} />
          <button class="st-btn icon" disabled={running} onclick={() => (sizePx = step(sizePx, 1, 16, 7680, 160))} aria-label="Larger">+</button>
          <span class="st-dim">px</span>
        </div>
      </div>
    {/if}
  </div>

  <!-- Action / progress / result -->
  <div class="st-card">
    {#if current && current.state === "done"}
      <div class="st-row">
        <div class="st-icon ok"><Icon name="dot" /></div>
        <div class="st-main">
          <div class="st-title">{savings(current)}</div>
          <div class="st-sub st-mono">{current.output}</div>
        </div>
        <div class="st-controls">
          <button class="st-btn" onclick={() => reveal(current)}>Show in folder</button>
          <button class="st-btn primary" onclick={another}>Compress another</button>
        </div>
      </div>
      {#if revealError}
        <p class="st-note st-danger">{revealError}</p>
      {/if}
    {:else}
      <div class="st-row">
        <div class="st-main">
          {#if current?.state === "running"}
            <div class="st-title">Compressing… {Math.round(current.percent)}%</div>
            <div class="st-progress bar"><i style="width:{current.percent}%"></i></div>
          {:else if current?.state === "failed"}
            <div class="st-title st-danger">Failed</div>
            <pre class="st-sub st-mono err">{current.error}</pre>
          {:else if current?.state === "cancelled"}
            <div class="st-title">Cancelled</div>
            <div class="st-sub">The partial output was removed.</div>
          {:else if startError}
            <div class="st-title st-danger">Could not start</div>
            <div class="st-sub">{startError}</div>
          {:else}
            <div class="st-title">Ready</div>
            <div class="st-sub">{file ? "Settings above apply to this file." : `Choose a ${noun} to begin.`}</div>
          {/if}
        </div>
        <div class="st-controls">
          {#if running}
            <button class="st-btn danger" onclick={cancel}>Cancel</button>
          {:else}
            <button
              class="st-btn primary"
              disabled={!file || !info || probing || !!fileMismatch || !!status?.unavailable}
              onclick={compress}
            >
              Compress {noun}
            </button>
          {/if}
        </div>
      </div>
    {/if}
  </div>

  <!-- Recent jobs -->
  {#if recent.length}
    <div class="st-section">Recent</div>
    <div class="st-card">
      {#each recent as j (j.id)}
        <div class="st-row">
          <div class="st-icon" class:ok={j.state === "done"} class:bad={j.state === "failed"}>
            <Icon name={j.kind === "image" ? "grid" : "clock"} />
          </div>
          <div class="st-main">
            <div class="st-title">{basename(j.input)} <span class="st-dim small">· {j.kind}</span></div>
            <div class="st-sub" class:st-danger={j.state === "failed"}>{stateLabel(j)}</div>
            {#if j.state === "running"}
              <div class="st-progress bar"><i style="width:{j.percent}%"></i></div>
            {/if}
          </div>
          <div class="st-controls">
            {#if j.state === "running"}
              <button class="st-btn quiet danger" onclick={() => media.cancel(j.id)}>Cancel</button>
            {:else if j.state === "done"}
              <button class="st-btn quiet" onclick={() => reveal(j)}>Show in folder</button>
            {/if}
          </div>
        </div>
      {/each}
    </div>
    <p class="st-note">This list is kept for the current session only. Sizes: {formatBytes(recent.reduce((a, j) => a + (j.output_bytes ?? 0), 0))} written.</p>
  {/if}

  {#if media.error}
    <p class="st-note st-danger">{media.error}</p>
  {/if}
</div>

<style>
  .head {
    display: flex;
    align-items: baseline;
    gap: 1rem;
  }
  .local {
    margin-left: auto;
    font-size: 0.85rem;
  }
  .st-drop {
    cursor: pointer;
  }
  .small {
    font-size: 0.8rem;
  }
  .mismatch {
    margin: 0.6rem 0 0;
  }
  .lbl {
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    font-size: 0.85rem;
    color: var(--text-dim);
  }
  .st-chip-grid.three {
    grid-template-columns: 1fr 1fr 1fr;
  }
  .cap {
    text-transform: capitalize;
    font-weight: 600;
  }
  .slider {
    width: 180px;
    accent-color: var(--accent);
  }
  .qv {
    min-width: 2.2rem;
    text-align: right;
  }
  .bar {
    margin-top: 0.5rem;
    width: 100%;
  }
  .err {
    white-space: pre-wrap;
    margin: 0.2rem 0 0;
    max-height: 8rem;
    overflow: auto;
  }
  .st-icon.ok {
    background: color-mix(in srgb, var(--ok) 18%, transparent);
    color: var(--ok);
  }
  .st-icon.bad {
    background: color-mix(in srgb, var(--danger) 18%, transparent);
    color: var(--danger);
  }
  code {
    font-size: 0.85em;
  }
</style>
