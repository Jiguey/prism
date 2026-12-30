<script lang="ts">
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { modules } from "$lib/stores/modules.svelte";
  import { setup } from "$lib/stores/setup.svelte";
  import { CATEGORY_LABEL, type ModuleStatus } from "$lib/types/modules";
  import Icon from "$lib/components/popover/Icon.svelte";

  type Item = { label: string; href: string; icon: string; keywords?: string };
  type Group = { label: string; items: Item[] };

  onMount(() => {
    if (!modules.value) modules.load();
  });

  let query = $state("");
  let collapsed = $state<Record<string, boolean>>({});

  /**
   * Fixed pages first, then every INSTALLED feature as its own entry,
   * grouped by what it does, so each one can be opened and edited on its
   * own. The Features entry is the hub for installing / removing them.
   * `keywords` lets a search for a merged-away page (tray, sounds, dock…)
   * still land on the page that now holds it.
   */
  /** Where each feature sits; unknown ids (e.g. third-party) fall back to their category. */
  const FEATURE_GROUP: Record<string, string> = {
    launcher: "Utilities",
    "port-manager": "Utilities",
    processes: "Utilities",
    cleaner: "Utilities",
    updates: "Utilities",
    uninstaller: "Utilities",
    apps: "Utilities",
    media: "Utilities",
    notes: "Tools",
    pomodoro: "Tools",
    "ai-usage": "Tools",
    "quick-toggles": "Tools",
    shelf: "Tools",
    "clipboard-tools": "Tools",
    "keep-awake": "System",
    audio: "System",
    sysinfo: "System",
    network: "System",
    disks: "System",
    power: "System",
    alerts: "System",
    island: "System",
    "window-rules": "Windows and input",
    layouts: "Windows and input",
    "quit-on-close": "Windows and input",
    keybindings: "Windows and input",
    controls: "Windows and input",
  };
  const FEATURE_ORDER = ["Utilities", "Tools", "System", "Windows and input"];
  const GROUPS: Group[] = [
    {
      label: "Essentials",
      items: [
        { label: "General", href: "/general", icon: "settings", keywords: "tray menu bar popover launch login startup export import theme backup version desktop icons" },
        { label: "Features", href: "/modules", icon: "apps", keywords: "modules permissions install uninstall" },
        { label: "Apps", href: "/apps", icon: "apps", keywords: "applications install source dock icons app icons uninstall pacman flatpak" },
        { label: "Setup", href: "/setup", icon: "check", keywords: "tailscale firewall port operator requirements prerequisites sharing smb checks fix" },
      ],
    },
    {
      label: "Look and feel",
      items: [
        { label: "Appearance", href: "/appearance", icon: "window", keywords: "windows taskbar dock effects blur transparency opacity corner radius border panel" },
        { label: "Themes & sounds", href: "/themes", icon: "palette", keywords: "theme sounds system sounds notification" },
        { label: "Icons", href: "/icons", icon: "grid", keywords: "tray icons folders file types settings icons window buttons decorations" },
      ],
    },
  ];

  const featureItem = (m: ModuleStatus): Item => ({ label: m.manifest.name, href: `/modules/${m.manifest.route}`, icon: m.manifest.id });

  /** One group per category, each listing the installed features in it. */
  const featureGroups = $derived.by<Group[]>(() => {
    const by = new Map<string, Item[]>();
    for (const m of modules.installed) {
      const g = FEATURE_GROUP[m.manifest.id] ?? CATEGORY_LABEL[m.manifest.category];
      by.set(g, [...(by.get(g) ?? []), featureItem(m)]);
    }
    const out: Group[] = [];
    for (const label of FEATURE_ORDER) {
      const items = by.get(label);
      if (items?.length) out.push({ label, items });
      by.delete(label);
    }
    for (const [label, items] of by) out.push({ label, items });
    return out;
  });

  const groups = $derived.by<Group[]>(() => {
    const q = query.trim().toLowerCase();
    const all = [...GROUPS.slice(0, 2), ...featureGroups, ...GROUPS.slice(2)];
    if (!q) return all;
    const hits = all
      .map((g) => ({
        ...g,
        items: g.items.filter(
          (i) => i.label.toLowerCase().includes(q) || g.label.toLowerCase().includes(q) || (i.keywords ?? "").includes(q),
        ),
      }))
      .filter((g) => g.items.length);
    // Features that are not installed yet still turn up when searched for.
    const missing: Item[] = (modules.value ?? [])
      .filter((m) => !m.installed && (m.manifest.name.toLowerCase().includes(q) || m.manifest.description.toLowerCase().includes(q)))
      .map(featureItem);
    return missing.length ? [...hits, { label: "Not installed", items: missing }] : hits;
  });

  function isActive(href: string) {
    const p = page.url.pathname;
    // Feature pages and Permissions all live under the Features entry.
    // The hub is only "active" on its own page; each feature has its own entry.
    if (href === "/modules") return p === "/modules";
    return p === href || p.startsWith(href + "/");
  }
</script>

<nav class="sidebar">
  <div class="search">
    <Icon name="search" size={16} />
    <input type="text" placeholder="Search settings" bind:value={query} />
    {#if query}<button class="clear" title="Clear" onclick={() => (query = "")}>×</button>{/if}
  </div>

  {#each groups as g (g.label)}
    <div class="group">
      <button class="group-head" onclick={() => (collapsed[g.label] = !collapsed[g.label])}>
        <span class="chev" class:closed={collapsed[g.label] && !query}><Icon name="chevron" size={12} /></span>
        {g.label}
      </button>
      {#if !collapsed[g.label] || query}
        <ul>
          {#each g.items as item (item.href)}
            <li>
              <a href={item.href} class:active={isActive(item.href)}>
                <span class="ico"><Icon name={item.icon} size={18} /></span>
                <span class="label">{item.label}</span>
                {#if item.href === "/setup" && setup.attention > 0}
                  <span class="badge" title="{setup.attention} to set up">{setup.attention}</span>
                {/if}
              </a>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {/each}
</nav>

<style>
  .sidebar {
    width: 252px;
    flex-shrink: 0;
    background: var(--sidebar-bg);
    border-right: 1px solid var(--sidebar-edge);
    padding: 1rem 0.65rem 0.8rem;
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
    overflow-y: auto;
    scrollbar-width: thin;
  }

  .search {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    padding: 0.5rem 0.7rem;
    border-radius: 9px;
    background: var(--sidebar-field);
    color: var(--text-dim);
    margin-bottom: 0.9rem;
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: none;
    background: none;
    color: var(--text);
    font: inherit;
    font-size: 0.88rem;
    outline: none;
  }

  .badge {
    margin-left: auto;
    min-width: 1.2rem;
    padding: 0.05rem 0.4rem;
    border-radius: 999px;
    background: var(--accent);
    color: #fff;
    font-size: 0.72rem;
    font-weight: 600;
    text-align: center;
  }

  .group-head {
    display: flex;
    align-items: center;
    gap: 0.3rem;
    width: 100%;
    font: inherit;
    font-size: 0.74rem;
    font-weight: 600;
    color: var(--text-dim);
    background: none;
    border: none;
    padding: 1rem 0.6rem 0.35rem;
    cursor: pointer;
    text-align: left;
  }
  .chev {
    display: inline-flex;
    transform: rotate(90deg);
    transition: transform 0.15s, opacity 0.15s;
    opacity: 0;
    width: 10px;
  }
  .group-head:hover .chev {
    opacity: 1;
  }
  .chev.closed {
    transform: rotate(0deg);
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  a {
    display: flex;
    align-items: center;
    gap: 0.7rem;
    padding: 0.5rem 0.7rem;
    border-radius: 8px;
    color: inherit;
    text-decoration: none;
    font-size: 0.95rem;
  }
  .ico {
    display: inline-flex;
    color: var(--accent);
    width: 18px;
    justify-content: center;
  }
  a:hover {
    background: color-mix(in srgb, var(--sidebar-sel) 55%, transparent);
  }
  /* Quiet selection: neutral grey pill, coloured icon stays. */
  a.active {
    background: var(--sidebar-sel);
  }
  .clear {
    border: none;
    background: var(--sidebar-sel);
    color: var(--text-dim);
    width: 16px;
    height: 16px;
    border-radius: 50%;
    line-height: 1;
    cursor: pointer;
    padding: 0;
    font-size: 0.85rem;
  }
  .label {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
