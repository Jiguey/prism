<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { iconSrc } from "$lib/utilities/iconSrc";
  import { trayItems } from "$lib/stores/trayItems.svelte";
  import { folderIcons } from "$lib/stores/folderIcons.svelte";
  import { mimeIcons } from "$lib/stores/mimeIcons.svelte";
  import { systemSettingsIcons } from "$lib/stores/systemSettingsIcons.svelte";
  import { applicationIcons } from "$lib/stores/applicationIcons.svelte";

  type Kind = "apps" | "files" | "settings" | "tray" | "other";
  type ThemeIcon = { name: string; kind: Kind; dir: string; path: string };
  type Designed = { kind: Kind; name: string; path: string };
  type Note = { section: Kind; name: string; detail: string; prompt: string };

  const KINDS: { id: Kind; label: string }[] = [
    { id: "apps", label: "Apps" },
    { id: "files", label: "Folders & files" },
    { id: "settings", label: "Settings" },
    { id: "tray", label: "Tray" },
    { id: "other", label: "Other" },
  ];
  const PAGE = 180;

  let themeIcons = $state<ThemeIcon[]>([]);
  let designed = $state<Designed[]>([]);
  let loadingIcons = $state(true);
  let { kind }: { kind: Kind } = $props();
  let query = $state("");
  let onlyInUse = $state(false);
  let limit = $state(PAGE);
  let theme = $state("");
  let notes = $state<Record<string, Note>>({});
  let loaded = $state(false);
  let savedTo = $state<string | null>(null);
  let saveError = $state<string | null>(null);
  let copied = $state(false);

  async function loadDesigned() {
    designed = await invoke<Designed[]>("list_designed_icons");
  }

  async function loadBrief() {
    const raw = await invoke<string>("load_icon_brief");
    if (raw) {
      const j = JSON.parse(raw);
      theme = j.theme ?? "";
      notes = j.notes ?? {};
    }
  }

  onMount(() => {
    trayItems.value || trayItems.load();
    folderIcons.value || folderIcons.load();
    mimeIcons.value || mimeIcons.load();
    systemSettingsIcons.value || systemSettingsIcons.load();
    applicationIcons.value || applicationIcons.load();
    invoke<ThemeIcon[]>("list_theme_icons")
      .then((v) => (themeIcons = v))
      .catch((e) => (saveError = String(e)))
      .finally(() => (loadingIcons = false));
    loadBrief()
      .catch((e) => (saveError = String(e)))
      .finally(() => (loaded = true));
    loadDesigned();

    // The studio window reports prompts it saved and icons it designed.
    const offs = [
      listen<{ key: string; note: Note }>("icon-note", (e) => {
        notes[e.payload.key] = e.payload.note;
      }),
      listen("icon-designed", loadDesigned),
    ];
    return () => offs.forEach((p) => p.then((off) => off()));
  });

  /** Icons in use that the base theme doesn't ship (they come from hicolor, an app's own files…). */
  const all = $derived.by<ThemeIcon[]>(() => {
    const have = new Set(themeIcons.map((i) => `${i.kind}:${i.name}`));
    const extra: ThemeIcon[] = [];
    const add = (kind: Kind, dir: string, name: string | null | undefined, path: string | null) => {
      if (!name || !path || name.startsWith("/")) return;
      const k = `${kind}:${name}`;
      if (have.has(k)) return;
      have.add(k);
      extra.push({ name, kind, dir, path });
    };
    for (const a of applicationIcons.value ?? []) add("apps", "apps", a.icon_ref, a.resolved_path);
    for (const f of folderIcons.value ?? []) add("files", "places", f.name, f.resolved_path);
    for (const m of mimeIcons.value ?? []) add("files", "mimes", m.name, m.resolved_path);
    for (const s of systemSettingsIcons.value ?? []) add("settings", "apps", s.icon_ref, s.resolved_path);
    for (const t of trayItems.value ?? []) {
      if (t.kind.kind === "NameBased") add("tray", "status", t.kind.icon_name, t.resolved_path);
      for (const v of t.variants) add("tray", "status", v.icon_name, v.path);
    }
    return [...themeIcons, ...extra];
  });

  /** Names currently used by something installed or running. */
  const inUse = $derived.by(() => {
    const s = new Set<string>();
    for (const a of applicationIcons.value ?? []) s.add(a.icon_ref);
    for (const f of folderIcons.value ?? []) s.add(f.name);
    for (const m of mimeIcons.value ?? []) s.add(m.name);
    for (const x of systemSettingsIcons.value ?? []) s.add(x.icon_ref);
    for (const t of trayItems.value ?? []) {
      if (t.kind.kind === "NameBased") s.add(t.kind.icon_name);
      for (const v of t.variants) if (v.icon_name) s.add(v.icon_name);
    }
    return s;
  });

  const designedKeys = $derived(new Set(designed.map((d) => `${d.kind}:${d.name}`)));
  const noteKey = (i: { kind: Kind; name: string }) => `${i.kind}:${i.name}`;

  const ofKind = $derived(all.filter((i) => i.kind === kind));
  const matching = $derived.by(() => {
    const q = query.trim().toLowerCase();
    const list = ofKind.filter((i) => (!q || i.name.toLowerCase().includes(q)) && (!onlyInUse || inUse.has(i.name)));
    // Icons in use first, then the rest of the theme.
    return [...list.filter((i) => inUse.has(i.name)), ...list.filter((i) => !inUse.has(i.name))];
  });
  const shown = $derived(matching.slice(0, limit));
  const count = (k: Kind) => all.filter((i) => i.kind === k).length;
  const totalNotes = $derived(Object.values(notes).filter((n) => n.prompt.trim()).length);

  $effect(() => {
    kind;
    query;
    onlyInUse;
    limit = PAGE;
  });

  function openStudio(i: ThemeIcon) {
    invoke("open_icon_studio", { kind: i.kind, name: i.name, dir: i.dir, path: i.path }).catch((e) => (saveError = String(e)));
  }

  function markdown(): string {
    const lines = ["# Icon theme brief", "", "## Overall direction", "", theme.trim() || "_(not written yet)_", ""];
    for (const k of KINDS) {
      const items = Object.values(notes).filter((n) => n.section === k.id && n.prompt.trim());
      if (!items.length) continue;
      lines.push(`## ${k.label}`, "");
      for (const n of items) lines.push(`- **${n.name}** (\`${n.detail}\`): ${n.prompt.trim().replace(/\n+/g, " ")}`);
      lines.push("");
    }
    return lines.join("\n");
  }

  let timer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    if (!loaded) return;
    JSON.stringify(notes);
    theme;
    clearTimeout(timer);
    timer = setTimeout(async () => {
      try {
        const clean = Object.fromEntries(Object.entries(notes).filter(([, n]) => n.prompt.trim()));
        savedTo = await invoke<string>("save_icon_brief", { json: JSON.stringify({ theme, notes: clean }, null, 2), markdown: markdown() });
        saveError = null;
      } catch (e) {
        saveError = String(e);
      }
    }, 600);
  });

  async function copyBrief() {
    await navigator.clipboard.writeText(markdown());
    copied = true;
    setTimeout(() => (copied = false), 1500);
  }
</script>

<div class="board">
  <p class="st-lead">
    Every icon in the theme, installed or not. Click one to open the studio: describe it, add inspiration, create,
    then save or apply. Designs are kept in <code>~/.local/share/prism/icon-theme/</code>, sorted by type.
  </p>

  <div class="st-card theme-card">
    <label class="st-title" for="theme">Overall direction</label>
    <textarea id="theme" rows="3" bind:value={theme} placeholder="How should the whole theme feel? Style, colours, corner shape, weight, mood…"></textarea>
    <div class="theme-foot">
      <span class="st-dim">{totalNotes} icon note{totalNotes === 1 ? "" : "s"} · {designed.length} designed</span>
      {#if saveError}<span class="st-danger">{saveError}</span>{/if}
      <span class="grow"></span>
      <button class="st-btn quiet" onclick={copyBrief}>{copied ? "Copied" : "Copy brief"}</button>
    </div>
  </div>

  <div class="bar">
    <input class="search" type="text" placeholder="Search {count(kind)} icons…" bind:value={query} />
    <label class="chk"><input type="checkbox" bind:checked={onlyInUse} /> Only icons in use</label>
  </div>

  {#if loadingIcons}
    <p class="st-dim">Reading the theme…</p>
  {:else}
    <div class="grid">
      {#each shown as i (i.kind + i.name)}
        <button class="tile" onclick={() => openStudio(i)} title="{i.name}">
          {#if notes[noteKey(i)]?.prompt?.trim()}<i class="mark" title="has a note"></i>{/if}
          {#if designedKeys.has(noteKey(i))}<i class="done" title="designed">✓</i>{/if}
          <img src={iconSrc(i.path) ?? ""} alt="" loading="lazy" />
          <span class="nm">{i.name}</span>
        </button>
      {/each}
    </div>
    {#if shown.length < matching.length}
      <div class="more">
        <button class="st-btn" onclick={() => (limit += PAGE)}>Show more ({matching.length - shown.length} left)</button>
      </div>
    {:else if matching.length === 0}
      <p class="st-dim">Nothing matches.</p>
    {/if}
  {/if}
</div>

<style>
  textarea,
  .search {
    width: 100%;
    box-sizing: border-box;
    font: inherit;
    padding: 0.5rem 0.7rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface-active);
    color: var(--text);
    resize: vertical;
  }
  .theme-card {
    padding: 0.8rem 0;
    margin-bottom: 0.8rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .theme-foot {
    display: flex;
    align-items: center;
    gap: 0.7rem;
    font-size: 0.85rem;
  }
  .grow {
    flex: 1;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 0.8rem;
    margin: 0.6rem 0;
  }
  .chk {
    display: flex;
    align-items: center;
    gap: 0.35rem;
    font-size: 0.85rem;
    white-space: nowrap;
    color: var(--text-dim);
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(104px, 1fr));
    gap: 0.35rem;
  }
  .tile {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.35rem;
    padding: 0.6rem 0.3rem;
    border-radius: 10px;
    border: 1px solid transparent;
    background: transparent;
    color: var(--text);
    cursor: pointer;
    font: inherit;
    content-visibility: auto;
    contain-intrinsic-size: 104px 96px;
  }
  .tile:hover {
    background: var(--surface-active);
  }
  .tile img {
    width: 48px;
    height: 48px;
    object-fit: contain;
  }
  .nm {
    font-size: 0.72rem;
    text-align: center;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mark {
    position: absolute;
    top: 6px;
    left: 8px;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent);
  }
  .done {
    position: absolute;
    top: 3px;
    right: 8px;
    font-style: normal;
    font-size: 0.8rem;
    color: var(--ok);
  }
  .more {
    display: flex;
    justify-content: center;
    padding: 1rem 0;
  }
</style>
