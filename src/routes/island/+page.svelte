<script lang="ts">
  /**
   * The island window's page (bare, no app chrome). The island is part of the
   * top panel: a black shape, square top corners, rounded bottom corners,
   * centred and flush with the top of the screen (KWin places the window; see
   * island.rs). This page measures its own content and asks the backend for a
   * window of exactly that size (`island_set_size`).
   *
   * Three states: rest (one row), peek (hover: same height, wider, inline
   * controls), open (click: a card growing downward).
   */
  import { onMount } from "svelte";
  import {
    island,
    artSrc,
    fmtRemaining,
    fmtTimer,
    mediaLine,
    nowSecs,
    playerName,
  } from "$lib/stores/mod_island.svelte";
  import Glyph from "$lib/components/island/IslandGlyph.svelte";

  const MIN_W = 56;
  const MAX_W = 640;
  const CARD_W = 420;
  const CARD_MAX_H = 260;

  let now = $state(nowSecs());
  let hover = $state(false);
  let artFailed = $state(false);
  let iconFailed = $state(false);
  let leaveTimer: ReturnType<typeof setTimeout> | null = null;
  let collapseTimer: ReturnType<typeof setTimeout> | null = null;

  const st = $derived(island.status);
  const settings = $derived(st?.settings ?? null);
  const bar = $derived(st?.bar_height ?? 32);
  const square = $derived(st?.square ?? false);
  const open = $derived(st?.expanded ?? false);
  const peekOn = $derived(settings?.hover_peek ?? true);
  const mode = $derived<"rest" | "peek" | "open">(open ? "open" : hover && peekOn ? "peek" : "rest");

  const primary = $derived(st?.primary ?? "idle");
  const others = $derived(st?.others ?? []);
  const media = $derived(st?.media ?? null);
  const notification = $derived(st?.notification ?? null);
  const pomodoro = $derived(st?.pomodoro ?? null);
  const keepAwake = $derived(st?.keep_awake?.active ? st.keep_awake : null);
  const art = $derived(artFailed ? null : artSrc(media?.art_url));
  const nIcon = $derived(iconFailed ? null : artSrc(notification?.icon));
  const line = $derived(media ? mediaLine(media) : "");
  const progress = $derived.by(() => {
    const m = media;
    if (!m || m.position_secs === null || !m.length_secs) return null;
    return Math.min(100, Math.max(0, (m.position_secs / m.length_secs) * 100));
  });

  // Pomodoro time left, ticking locally between polls.
  const timer = $derived.by(() => {
    if (!pomodoro) return 0;
    if (pomodoro.paused || pomodoro.ends_at === null) return pomodoro.remaining_secs;
    return Math.max(0, pomodoro.ends_at - now);
  });

  $effect(() => {
    void media?.art_url;
    artFailed = false;
  });
  $effect(() => {
    void notification?.icon;
    iconFailed = false;
  });

  // ── hover / click ──
  function cancelLeave() {
    if (leaveTimer) clearTimeout(leaveTimer);
    leaveTimer = null;
  }
  function cancelCollapse() {
    if (collapseTimer) clearTimeout(collapseTimer);
    collapseTimer = null;
  }
  function enter() {
    cancelLeave();
    cancelCollapse();
    hover = true;
  }
  function leave() {
    cancelLeave();
    leaveTimer = setTimeout(() => (hover = false), 250);
    if (open) {
      cancelCollapse();
      const secs = settings?.collapse_after_secs ?? 4;
      collapseTimer = setTimeout(() => island.expand(false), secs * 1000);
    }
  }
  function openCard() {
    if (!open) island.expand(true);
  }
  function closeCard() {
    cancelCollapse();
    if (open) island.expand(false);
  }
  /** Control click: never bubbles to the background (which would open the card). */
  const act = (fn: () => void) => (e: MouseEvent) => {
    e.stopPropagation();
    fn();
  };

  // ── size: measure the content, ask the backend for a window of that size ──
  let iw = $state(0);
  let ih = $state(0);
  let shapeW = $state(0);
  let shapeH = $state(0);
  let animate = $state(false);
  let first = true;
  let winW = 0;
  let winH = 0;

  const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

  function setWin(w: number, h: number) {
    w = Math.round(w);
    h = Math.round(h);
    if (w === winW && h === winH) return; // no-op sizes are ignored
    winW = w;
    winH = h;
    island.setSize(w, h);
  }

  const want = $derived.by(() => {
    if (!iw || !ih) return null;
    const w = clamp(Math.ceil(iw), MIN_W, MAX_W);
    const h = mode === "open" ? clamp(Math.ceil(ih), bar, CARD_MAX_H) : bar;
    return { w, h };
  });

  $effect(() => {
    const t = want;
    if (!t) return;
    if (first) {
      first = false;
      shapeW = t.w;
      shapeH = t.h;
      setWin(t.w, t.h);
      requestAnimationFrame(() => requestAnimationFrame(() => (animate = true)));
      return;
    }
    // Grow the window first so the shape never clips while it animates;
    // shrink it once the transition is over.
    setWin(Math.max(winW, t.w), Math.max(winH, t.h));
    requestAnimationFrame(() => {
      shapeW = t.w;
      shapeH = t.h;
    });
    const shrink = setTimeout(() => setWin(t.w, t.h), 200);
    return () => clearTimeout(shrink);
  });

  const radius = $derived(square ? 0 : mode === "open" ? 22 : Math.round(bar / 2));

  // Poll faster while open; events arrive in between either way.
  $effect(() => {
    const period = open ? 1000 : 3000;
    const t = setInterval(() => {
      if (!document.hidden) island.load();
    }, period);
    return () => clearInterval(t);
  });

  onMount(() => {
    island.load();
    let unsub: (() => void) | null = null;
    island.subscribe().then((f) => (unsub = f));
    const tick = setInterval(() => (now = nowSecs()), 1000);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") closeCard();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      clearInterval(tick);
      cancelLeave();
      cancelCollapse();
      window.removeEventListener("keydown", onKey);
      unsub?.();
      island.unsubscribe();
    };
  });
</script>

<svelte:head>
  <title>Prism Island</title>
</svelte:head>

{#snippet dots()}
  {#if others.length}
    <span class="dots" aria-hidden="true">
      {#each others as o (o)}<i></i>{/each}
    </span>
  {/if}
{/snippet}

<!-- The resting row; also the header of the open card. -->
{#snippet rest()}
  {#if primary === "notification" && notification}
    <span class="g">
      {#if nIcon}
        <img src={nIcon} alt="" onerror={() => (iconFailed = true)} />
      {:else}
        <Glyph name="bell" size={14} />
      {/if}
    </span>
    <span class="t">{notification.summary || notification.body || notification.app_name}</span>
  {:else if primary === "media" && media}
    <span class="g"><Glyph name="music" size={14} /></span>
    <span class="t">{line}</span>
  {:else if primary === "pomodoro" && pomodoro}
    <span class="g"><Glyph name="timer" size={14} /></span>
    <span class="t tab" class:paused={pomodoro.paused}>{fmtTimer(timer)}</span>
  {:else if primary === "keep_awake" && keepAwake}
    <span class="g"><Glyph name="moon" size={14} /></span>
    <span class="t tab">{fmtRemaining(keepAwake.remaining_secs)}</span>
  {:else}
    <span class="idle"></span>
  {/if}
  {@render dots()}
{/snippet}

<!-- Inline controls shown on hover, per primary item. -->
{#snippet peek()}
  {#if primary === "media" && media}
    <button class="b" title="Previous" onclick={act(() => island.media("previous"))}><Glyph name="prev" size={13} /></button>
    <span class="t wide">{line}</span>
    <button class="b" title={media.playing ? "Pause" : "Play"} onclick={act(() => island.media("playpause"))}>
      <Glyph name={media.playing ? "pause" : "play"} size={13} />
    </button>
    <button class="b" title="Next" onclick={act(() => island.media("next"))}><Glyph name="next" size={13} /></button>
  {:else if primary === "notification" && notification}
    <span class="t wide">{notification.body || notification.summary}</span>
    <button class="b" title="Dismiss" onclick={act(() => island.dismiss())}><Glyph name="close" size={12} /></button>
  {:else if primary === "pomodoro" && pomodoro}
    <button class="b" title={pomodoro.paused ? "Resume" : "Pause"} onclick={act(() => island.quick("pomodoro_toggle"))}>
      <Glyph name={pomodoro.paused ? "play" : "pause"} size={13} />
    </button>
    <span class="t tab" class:paused={pomodoro.paused}>{fmtTimer(timer)}</span>
    <button class="b" title="Skip" onclick={act(() => island.quick("pomodoro_skip"))}><Glyph name="next" size={13} /></button>
  {:else if primary === "keep_awake" && keepAwake}
    <button class="b" title="Stop keeping awake" onclick={act(() => island.quick("keep_awake_stop"))}>
      <Glyph name="stop" size={12} />
    </button>
    <span class="t tab">{fmtRemaining(keepAwake.remaining_secs)}</span>
  {:else}
    <button class="b" title="Start focus timer" onclick={act(() => island.quick("pomodoro_toggle"))}><Glyph name="timer" size={14} /></button>
    <button class="b" title="Keep awake" onclick={act(() => island.quick("keep_awake_toggle"))}><Glyph name="moon" size={14} /></button>
    <button class="b" title="Open Prism" onclick={act(() => island.openPrism())}><Glyph name="open" size={14} /></button>
  {/if}
{/snippet}

{#snippet card()}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="row head" title="Collapse" onclick={act(closeCard)}>
    {@render rest()}
  </div>
  <div class="body">
    {#if media}
      <div class="media">
        <div class="art">
          {#if art}
            <img src={art} alt="" onerror={() => (artFailed = true)} />
          {:else}
            <Glyph name="music" size={20} />
          {/if}
        </div>
        <div class="meta">
          <div class="title">{media.title || playerName(media.player)}</div>
          <div class="sub">{media.artist || playerName(media.player)}</div>
          {#if progress !== null}
            <div class="prog"><i style="width:{progress}%"></i></div>
          {/if}
        </div>
        <div class="ctl">
          <button class="b" title="Previous" onclick={act(() => island.media("previous"))}><Glyph name="prev" size={14} /></button>
          <button class="b big" title={media.playing ? "Pause" : "Play"} onclick={act(() => island.media("playpause"))}>
            <Glyph name={media.playing ? "pause" : "play"} size={15} />
          </button>
          <button class="b" title="Next" onclick={act(() => island.media("next"))}><Glyph name="next" size={14} /></button>
        </div>
      </div>
    {/if}
    {#if notification}
      <div class="note">
        <div class="ntext">
          <div class="nh"><b>{notification.app_name || "Notification"}</b> {notification.summary}</div>
          {#if notification.body}<div class="nb">{notification.body}</div>{/if}
        </div>
        <button class="chip" onclick={act(() => island.dismiss())}>Dismiss</button>
      </div>
    {/if}
    <div class="chips">
      <button class="chip" class:on={!!pomodoro && !pomodoro.paused} onclick={act(() => island.quick("pomodoro_toggle"))}>
        <Glyph name={pomodoro && !pomodoro.paused ? "pause" : "timer"} size={12} />
        {pomodoro ? (pomodoro.paused ? "Resume" : "Pause") : "Focus"}
      </button>
      <button class="chip" class:on={!!keepAwake} onclick={act(() => island.quick("keep_awake_toggle"))}>
        <Glyph name="moon" size={12} />
        {keepAwake ? "Awake" : "Keep awake"}
      </button>
      <button class="chip" onclick={act(() => island.openPrism())}>
        <Glyph name="open" size={12} />
        Open Prism
      </button>
    </div>
  </div>
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_click_events_have_key_events -->
<div class="stage">
  <div
    class="shape"
    class:animate
    class:outline={settings?.outline}
    style="--bar:{bar}px; width:{shapeW}px; height:{shapeH}px; border-radius:0 0 {radius}px {radius}px"
    role="region"
    aria-label="Prism Island"
    onmouseenter={enter}
    onmouseleave={leave}
    onclick={openCard}
  >
    <div
      class="inner"
      class:card={mode === "open"}
      style={mode === "open" ? `width:${CARD_W}px` : ""}
      bind:offsetWidth={iw}
      bind:offsetHeight={ih}
    >
      {#key mode}
        <div class="fade">
          {#if mode === "open"}
            {@render card()}
          {:else}
            <div class="row" class:idle-row={primary === "idle" && mode === "rest"}>
              {#if mode === "peek"}
                {@render peek()}
              {:else}
                {@render rest()}
              {/if}
            </div>
          {/if}
        </div>
      {/key}
    </div>
  </div>
</div>

<style>
  :global(html),
  :global(body) {
    background: transparent !important;
    overflow: hidden;
    user-select: none;
    margin: 0;
  }

  .stage {
    position: fixed;
    inset: 0;
    display: flex;
    justify-content: center;
    align-items: flex-start;
    overflow: hidden;
  }

  .shape {
    position: relative;
    flex-shrink: 0;
    box-sizing: border-box;
    background: #000;
    color: #fff;
    font: 12.5px/1 system-ui, -apple-system, "Segoe UI", sans-serif;
    overflow: hidden;
    cursor: default;
  }
  .shape.animate {
    transition:
      width 0.16s ease,
      height 0.16s ease,
      border-radius 0.16s ease;
  }
  .shape.outline {
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.14);
  }

  /* Natural-size content box that gets measured. */
  .inner {
    position: absolute;
    top: 0;
    left: 50%;
    transform: translateX(-50%);
    width: max-content;
    box-sizing: border-box;
  }
  .fade {
    animation: fade 0.14s ease-out;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }

  .row {
    height: var(--bar);
    box-sizing: border-box;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    padding: 0 14px;
    white-space: nowrap;
  }
  .row.idle-row {
    min-width: 72px;
  }
  .row.head {
    cursor: pointer;
    padding: 0 16px;
  }
  .g {
    display: inline-flex;
    line-height: 0;
    flex-shrink: 0;
    opacity: 0.9;
  }
  .g img {
    width: 14px;
    height: 14px;
    border-radius: 3px;
    object-fit: cover;
  }
  .t {
    min-width: 0;
    max-width: 260px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .t.wide {
    max-width: 300px;
  }
  .t.tab {
    font-variant-numeric: tabular-nums;
  }
  .t.paused {
    opacity: 0.55;
  }
  .idle {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: rgba(255, 255, 255, 0.28);
  }
  .dots {
    display: inline-flex;
    gap: 3px;
    margin-left: 2px;
    flex-shrink: 0;
  }
  .dots i {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: rgba(255, 255, 255, 0.45);
  }

  .b {
    all: unset;
    box-sizing: border-box;
    width: 22px;
    height: 22px;
    border-radius: 50%;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    cursor: pointer;
    color: #fff;
  }
  .b:hover {
    background: rgba(255, 255, 255, 0.16);
  }
  .b.big {
    width: 28px;
    height: 28px;
    background: rgba(255, 255, 255, 0.14);
  }

  /* ── open card ── */
  .body {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 2px 14px 12px;
  }
  .media {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .art {
    width: 48px;
    height: 48px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.1);
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
    flex-shrink: 0;
    color: rgba(255, 255, 255, 0.7);
  }
  .art img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .meta {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .title,
  .sub,
  .nh,
  .nb {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .title {
    font-weight: 600;
    line-height: 1.2;
  }
  .sub,
  .nb {
    opacity: 0.6;
    line-height: 1.2;
  }
  .prog {
    height: 2px;
    border-radius: 1px;
    background: rgba(255, 255, 255, 0.16);
    overflow: hidden;
  }
  .prog i {
    display: block;
    height: 100%;
    background: #fff;
  }
  .ctl {
    display: flex;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
  }

  .note {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .ntext {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .nh b {
    font-weight: 600;
    margin-right: 4px;
  }

  .chips {
    display: flex;
    gap: 6px;
  }
  .chip {
    all: unset;
    box-sizing: border-box;
    height: 24px;
    padding: 0 10px;
    border-radius: 12px;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    background: rgba(255, 255, 255, 0.1);
    color: #fff;
    font: inherit;
    cursor: pointer;
    white-space: nowrap;
    flex-shrink: 0;
  }
  .chip:hover {
    background: rgba(255, 255, 255, 0.18);
  }
  .chip.on {
    background: #fff;
    color: #000;
  }
</style>
