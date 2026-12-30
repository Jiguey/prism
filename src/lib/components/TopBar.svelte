<script lang="ts">
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { invoke } from "@tauri-apps/api/core";
  import { pendingChanges } from "$lib/stores/pendingChanges.svelte";
  import RestartShellButton from "./RestartShellButton.svelte";

  let { title = "" }: { title?: string } = $props();

  const REPO = "https://github.com/Jiguey/prism";
  // TODO: needs an approved GitHub Sponsors listing (or change to another donation page).
  const DONATE_URL = "https://github.com/sponsors/Jiguey";

  /** Opens the bug form with the version and platform already filled in. */
  async function reportBug() {
    let version = "";
    try {
      version = await invoke<string>("app_version");
    } catch {
      /* leave it for the user to fill in */
    }
    const q = new URLSearchParams({ template: "bug.yml" });
    if (version) q.set("version", version);
    open(`${REPO}/issues/new?${q}`);
  }

  // No donation service to ask yet, so "has donated" is a local flag the user sets
  // (right-click the heart). A real check can replace this later.
  const KEY = "prism.donated";
  let donated = $state(false);
  try {
    donated = localStorage.getItem(KEY) === "1";
  } catch {
    /* storage unavailable: stay pulsing */
  }
  function markDonated(e: MouseEvent) {
    e.preventDefault();
    const next = !donated;
    const ok = confirm(next ? "Mark Prism as supported? The heart will stay red and stop pulsing." : "Clear the supporter mark? The heart will pulse again.");
    if (!ok) return;
    donated = next;
    try {
      localStorage.setItem(KEY, next ? "1" : "0");
    } catch {
      /* not saved; fine for this session */
    }
  }

  function open(url: string) {
    openUrl(url).catch(() => {});
  }
</script>

<header class="topbar">
  <h1 class="title">{title}</h1>
  <span class="grow"></span>
  <button class="icon" title="Report a bug" aria-label="Report a bug" onclick={reportBug}>
    <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <rect x="8" y="7" width="8" height="12" rx="4" />
      <path d="M9 7a3 3 0 0 1 6 0M4 12h4M16 12h4M5 6l3 3M19 6l-3 3M5 19l3-3M19 19l-3-3M12 11v8" />
    </svg>
  </button>
  <button
    class="icon heart"
    class:donated
    title={donated ? "Thank you for supporting Prism (right-click to change)" : "Support Prism"}
    aria-label="Donate"
    onclick={() => open(DONATE_URL)}
    oncontextmenu={markDonated}
  >
    <svg viewBox="0 0 24 24" width="22" height="22" fill="currentColor" aria-hidden="true">
      <path d="M12 21s-8-5.2-8-11a4.5 4.5 0 0 1 8-2.8A4.5 4.5 0 0 1 20 10c0 5.8-8 11-8 11z" />
    </svg>
  </button>
  <span class="sep"></span>
  <button
    class="pill apply"
    class:active={pendingChanges.hasChanges}
    disabled={!pendingChanges.hasChanges}
    onclick={() => pendingChanges.applyAll()}
  >
    Apply
  </button>
  <RestartShellButton />
</header>

<style>
  .topbar {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: 0.6rem;
    height: 58px;
    padding: 0 1.25rem;
    border-bottom: 1px solid var(--border);
    background: var(--bg);
  }
  .title {
    margin: 0;
    font-size: 1.5rem;
    font-weight: 700;
    letter-spacing: -0.01em;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .grow {
    flex: 1;
  }
  .sep {
    width: 1px;
    height: 26px;
    background: var(--border);
    margin: 0 0.3rem;
  }
  .icon {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border: 0;
    border-radius: 10px;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
  }
  .icon:hover {
    background: var(--surface-hover);
    color: var(--text);
  }
  .heart {
    color: #e5484d;
    animation: pulse 1.4s ease-in-out infinite;
  }
  .heart.donated {
    animation: none;
  }
  @keyframes pulse {
    0%,
    100% {
      transform: scale(1);
    }
    50% {
      transform: scale(1.22);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .heart {
      animation: none;
    }
  }
  .pill {
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--bg);
    color: var(--text-dim);
    padding: 0.5rem 1.3rem;
    font-size: 1rem;
    font-weight: 600;
    cursor: default;
  }
  .apply.active {
    background: var(--accent);
    color: white;
    border-color: var(--accent);
    cursor: pointer;
  }
  .apply.active:hover {
    filter: brightness(1.08);
  }
  .apply:disabled {
    opacity: 0.6;
  }
</style>
