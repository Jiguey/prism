<script lang="ts">
  import Icon from "./Icon.svelte";

  interface Tab {
    id: string;
    icon: string;
    label: string;
  }

  /**
   * The icon bar of the tray popover. Used by the popover itself AND by the
   * Tray settings preview, so the preview shows exactly what will be drawn.
   *
   * Layout rule: one row up to `maxPerRow` tabs; beyond that the tabs split
   * into the fewest rows needed, balanced (10 tabs -> 5 + 5, not 8 + 2), and
   * every button stretches so each row fills the full width.
   */
  let {
    tabs,
    activeId = null,
    onselect,
    onreorder,
    maxPerRow = 8,
    iconSize = 22,
    compact = false,
  }: {
    tabs: Tab[];
    activeId?: string | null;
    onselect?: (id: string) => void;
    /** Given, the icons can be dragged into a new order. */
    onreorder?: (from: string, to: string) => void;
    maxPerRow?: number;
    iconSize?: number;
    compact?: boolean;
  } = $props();

  let dragging = $state<string | null>(null);
  let over = $state<string | null>(null);

  /** True just after a drag ends, so the click the browser fires on release doesn't select the tab. */
  let justDragged = false;

  /**
   * Drag with pointer events, not HTML5 drag-and-drop: webviews are unreliable at
   * dragging a <button> (and some swallow the events), while pointer events work everywhere.
   */
  function press(e: PointerEvent, id: string) {
    if (!onreorder || e.button !== 0) return;
    const sx = e.clientX;
    const sy = e.clientY;
    let moved = false;
    const move = (ev: PointerEvent) => {
      if (!moved && Math.hypot(ev.clientX - sx, ev.clientY - sy) < 5) return;
      moved = true;
      dragging = id;
      over = document.elementFromPoint(ev.clientX, ev.clientY)?.closest<HTMLElement>("[data-tab-id]")?.dataset.tabId ?? null;
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
      if (moved) {
        justDragged = true;
        setTimeout(() => (justDragged = false), 0);
        if (over && over !== id) onreorder?.(id, over);
      }
      dragging = null;
      over = null;
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  }

  const perRow = $derived(
    tabs.length > maxPerRow ? Math.ceil(tabs.length / Math.ceil(tabs.length / maxPerRow)) : Math.max(tabs.length, 1),
  );
</script>

<div class="bar" class:compact style:--per={perRow}>
  {#each tabs as t (t.id)}
    <button
      type="button"
      class="tab"
      class:active={activeId === t.id}
      class:dragging={dragging === t.id}
      class:over={!!dragging && over === t.id && dragging !== t.id}
      data-tab-id={t.id}
      class:reorderable={!!onreorder}
      onpointerdown={(e) => press(e, t.id)}
      title={t.label}
      aria-label={t.label}
      onclick={() => !justDragged && onselect?.(t.id)}
    >
      <Icon name={t.icon} size={iconSize} />
    </button>
  {/each}
</div>

<style>
  .bar {
    --gap: 0.25rem;
    display: flex;
    flex-wrap: wrap;
    gap: var(--gap);
    padding: 0.35rem;
    background: var(--pv-card);
    border: 1px solid var(--pv-border);
    border-radius: 14px;
  }
  .tab {
    /* Basis = an equal share of the row; grow lets short last rows fill up. */
    flex: 1 1 calc((100% - (var(--per) - 1) * var(--gap)) / var(--per) - 1px);
    min-width: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    height: 2.7rem;
    border-radius: 10px;
    border: none;
    background: none;
    color: var(--text-dim);
    cursor: pointer;
  }
  .tab:hover {
    background: var(--pv-chip);
    color: var(--text);
  }
  .tab.reorderable {
    user-select: none;
    touch-action: none;
  }
  .tab.dragging {
    opacity: 0.35;
  }
  .tab.over {
    background: color-mix(in srgb, var(--accent) 22%, transparent);
    outline: 1px dashed var(--accent);
  }
  .tab.active {
    background: color-mix(in srgb, var(--accent) 28%, transparent);
    color: color-mix(in srgb, var(--accent) 70%, #fff);
  }
  .compact {
    padding: 0.2rem;
    --gap: 0.15rem;
    border-radius: 9px;
  }
  .compact .tab {
    height: 1.75rem;
    border-radius: 6px;
    cursor: default;
  }
</style>
