<script lang="ts">
  /**
   * Glyphs the island needs that the popover icon set lacks (24×24 viewBox,
   * `currentColor`). Transport glyphs are filled; the rest are strokes.
   */
  let { name, size = 18 }: { name: string; size?: number } = $props();

  const STROKE: Record<string, string> = {
    music: "M9 18V5l12-2v13M6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM18 19a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
    bell: "M18 8a6 6 0 0 0-12 0c0 7-3 9-3 9h18s-3-2-3-9M13.7 21a2 2 0 0 1-3.4 0",
    moon: "M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z",
    timer: "M12 7v5l3 2M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z",
    open: "M14 4h6v6M20 4l-9 9M18 13v6a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h6",
    close: "M6 6l12 12M18 6L6 18",
    prev: "M19 20L9 12l10-8zM5 4v16",
    next: "M5 4l10 8-10 8zM19 4v16",
  };
  const FILL: Record<string, string> = {
    play: "M7 4l13 8-13 8z",
    pause: "M6 4h4v16H6zM14 4h4v16h-4z",
    stop: "M6 6h12v12H6z",
  };

  const filled = $derived(name in FILL);
  const d = $derived(FILL[name] ?? STROKE[name] ?? STROKE.music);
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill={filled ? "currentColor" : "none"}
  stroke={filled ? "none" : "currentColor"}
  stroke-width="1.8"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  <path {d} />
</svg>
