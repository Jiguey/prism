<script lang="ts">
  /**
   * Small line-icon set for the popover (24×24 viewBox, stroke-based, so it
   * inherits `currentColor`). Keys match module ids plus a few UI glyphs.
   */
  let { name, size = 20, fallback = "dot" }: { name: string; size?: number; fallback?: string } = $props();

  const PATHS: Record<string, string> = {
    // modules
    sysinfo: "M9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3M8 6h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2zM10 10h4v4h-4z",
    "port-manager": "M4 7h16M4 17h16M8 4l-4 3 4 3M16 14l4 3-4 3",
    notes: "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5M9 13h6M9 17h6",
    alerts: "M12 3 2.5 19.5h19zM12 10v4M12 17.5v.5",
    "clipboard-tools": "M9 4h6v3H9zM9 5H7a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V7a2 2 0 0 0-2-2h-2M9 12h6M9 16h4",
    cleaner: "M14 3l7 7-4 4-7-7zM10 7 4 13l2 6 6-2 6-6M6 19l-2 2",
    updates: "M12 20V6M6 12l6-6 6 6M5 20h14",
    uninstaller: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6",
    launcher: "M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13zM15.5 15.5 21 21",
    keybindings: "M3 7a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM7 9h.01M11 9h.01M15 9h.01M7 13h.01M11 13h.01M15 13h.01M8 17h8",
    "keep-awake": "M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5zM16 3h4l-4 4h4",
    pomodoro: "M12 8v5l3 2M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM9 2h6",
    island: "M3 12a4 4 0 0 1 4-4h10a4 4 0 0 1 0 8H7a4 4 0 0 1-4-4zM8 12h.01M12 12h.01M16 12h.01",
    bolt: "M13 3 5 13.5h6L10 21l8-10.5h-6z",
    toggles: "M3 8a3 3 0 0 1 3-3h12a3 3 0 0 1 0 6H6a3 3 0 0 1-3-3zM9 8h.01M21 16a3 3 0 0 0-3-3H6a3 3 0 0 0 0 6h12a3 3 0 0 0 3-3zM15 16h.01",
    "quick-toggles": "M3 8a3 3 0 0 1 3-3h12a3 3 0 0 1 0 6H6a3 3 0 0 1-3-3zM9 8h.01M21 16a3 3 0 0 0-3-3H6a3 3 0 0 0 0 6h12a3 3 0 0 0 3-3zM15 16h.01",
    audio: "M4 10v4h3l5 4V6L7 10zM15 9a4 4 0 0 1 0 6M18 6a8 8 0 0 1 0 12",
    mic: "M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM6 11a6 6 0 0 0 12 0M12 17v4M9 21h6",
    "ai-usage": "M12 3l1.8 4.7L18.5 9l-4.7 1.8L12 15.5l-1.8-4.7L5.5 9l4.7-1.3zM18 15l.9 2.1L21 18l-2.1.9L18 21l-.9-2.1L15 18l2.1-.9zM6 15l.6 1.4L8 17l-1.4.6L6 19l-.6-1.4L4 17l1.4-.6z",
    "window-rules": "M3 5h18v14H3zM3 9h18M13 13h5v4h-5z",
    shelf: "M4 7h16M4 7v11a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1V7M4 7l2-3h12l2 3M9 12h6",
    network: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c-3 3-3 15 0 18M12 3c3 3 3 15 0 18M5 7.5h14M5 16.5h14",
    disks: "M4 13.5 6.5 6h11l2.5 7.5M4 13.5V18h16v-4.5zM4 13.5h16M15.5 15.75h.01",
    utilities: "M14.5 4.5a4 4 0 0 0-5 5L4 15l2.5 2.5 1.5-1.5 2 2L15 13a4 4 0 0 0 5-5l-2.5 2.5-2-2zM7 17l-1 1",
    controls: "M5 7h14M5 17h14M9 7a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM15 17a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM9 5v4M15 15v4",
    timer: "M12 8v5l3 2M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM9 2h6",
    moon: "M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z",
    back: "M15 6l-6 6 6 6",
    processes: "M4 5h16v4H4zM4 15h16v4H4zM7 7h.01M7 17h.01M11 7h6M11 17h6",
    media: "M4 6h16v12H4zM4 10h16M8 6v12M16 6v12M10 13l4 2-4 2z",
    // ui
    palette: "M12 3a9 9 0 1 0 0 18h1a2 2 0 0 0 1.4-3.4A2 2 0 0 1 16 14h2a3 3 0 0 0 3-3 8 8 0 0 0-9-8zM7.5 10.5h.01M10.5 7.5h.01M15 7.5h.01",
    sound: "M4 10v4h3l5 4V6L7 10zM15 9a4 4 0 0 1 0 6M18 6a8 8 0 0 1 0 12",
    window: "M3 5h18v14H3zM3 9h18M7 7h.01",
    folder: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
    file: "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5",
    search: "M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13zM15.5 15.5 21 21",
    apps: "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z",
    desktops: "M3 5h8v6H3zM13 5h8v6h-8zM3 13h8v6H3zM13 13h8v6h-8z",
    drag: "M9 6h.01M15 6h.01M9 12h.01M15 12h.01M9 18h.01M15 18h.01",
    check: "M5 12l5 5L20 7",
    info: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v5M12 8v.01",
    refresh: "M20 12a8 8 0 1 1-2.3-5.7M20 4v5h-5",
    feedback: "M4 5h16v11H9l-5 4zM8 9h8M8 12h5",
    login: "M10 17l5-5-5-5M15 12H3M20 4v16",
    settings: "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z",
    sliders: "M4 6h10M18 6h2M4 12h2M10 12h10M4 18h12M20 18h0M14 4v4M6 10v4M16 16v4",
    power: "M12 3v9M18.4 6.6a9 9 0 1 1-12.8 0",
    grid: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
    external: "M14 4h6v6M20 4l-9 9M18 13v6a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h6",
    chevron: "M9 6l6 6-6 6",
    menu: "M4 7h16M4 12h16M4 17h16",
    cpu: "M9 2v3M15 2v3M9 19v3M15 19v3M2 9h3M2 15h3M19 9h3M19 15h3M7 5h10a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2zM9 9h6v6H9z",
    gpu: "M3 6h18v10H3zM7 16v3M17 16v3M7 10a2 2 0 1 0 4 0 2 2 0 0 0-4 0zM14 9h4M14 13h4",
    clock: "M12 7v5l3 2M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z",
    dot: "M12 12m-3 0a3 3 0 1 0 6 0a3 3 0 1 0-6 0",
  };

  const d = $derived(PATHS[name] ?? PATHS[fallback] ?? PATHS.dot);
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.8"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  <path {d} />
</svg>
