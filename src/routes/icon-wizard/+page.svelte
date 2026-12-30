<script lang="ts">
  import "$lib/components/settings/settings.css";
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { invoke } from "@tauri-apps/api/core";
  import { emit } from "@tauri-apps/api/event";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { iconSrc } from "$lib/utilities/iconSrc";

  type Profile = { theme: string; text: string; exists: boolean; icon_count: number };

  const q = page.url.searchParams;
  const mode = q.get("mode") ?? "app";
  const appId = q.get("id") ?? "";
  const name = q.get("name") ?? appId;
  const iconRef = q.get("ref") ?? "";
  const current = q.get("path") ?? "";

  /** Where the new icon comes from. */
  let source = $state<"choose" | "file" | "claude">("choose");
  let file = $state<string | null>(null);
  let svg = $state<string | null>(null);
  let profile = $state<Profile | null>(null);
  let profileText = $state("");
  let profileBusy = $state(false);
  let prompt = $state("");
  let refs = $state<string[]>([]);
  let busy = $state(false);
  let message = $state<string | null>(null);
  let error = $state<string | null>(null);
  let hover = $state(false);

  const dataUri = (s: string) => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(s)}`;
  const shown = $derived(svg ? dataUri(svg) : file ? iconSrc(file) : null);
  const hasIcon = $derived(!!svg || !!file);
  const profileDirty = $derived(!!profile && profileText !== profile.text);

  onMount(() => {
    const un = getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (source !== "claude") return;
      if (p.type === "enter" || p.type === "over") hover = true;
      else if (p.type === "leave") hover = false;
      else if (p.type === "drop") {
        hover = false;
        addRefs(p.paths);
      }
    });
    return () => {
      un.then((f) => f());
    };
  });

  async function loadProfile(): Promise<void> {
    profile = await invoke<Profile>("get_theme_profile");
    profileText = profile.text;
  }

  /** The profile is made once per theme; when none exists, making it is the first step. */
  async function makeProfile() {
    profileBusy = true;
    error = null;
    try {
      profile = await invoke<Profile>("generate_theme_profile");
      profileText = profile.text;
    } catch (e) {
      error = String(e);
    } finally {
      profileBusy = false;
    }
  }

  async function chooseClaude() {
    source = "claude";
    error = null;
    message = null;
    try {
      await loadProfile();
    } catch (e) {
      error = String(e);
      return;
    }
    if (profile && !profile.exists) await makeProfile();
  }

  async function chooseFile() {
    error = null;
    message = null;
    const sel = await open({
      title: `Choose a new icon for ${name}`,
      filters: [{ name: "Icons", extensions: ["svg", "png"] }],
      multiple: false,
      directory: false,
    });
    if (!sel || Array.isArray(sel)) return;
    source = "file";
    file = sel;
    svg = null;
  }

  async function saveProfileEdits() {
    try {
      await invoke("save_theme_profile", { text: profileText });
      await loadProfile();
      message = "Style guide saved.";
    } catch (e) {
      error = String(e);
    }
  }

  async function addRefs(paths: string[]) {
    for (const p of paths) {
      try {
        refs = [...refs, await invoke<string>("add_icon_reference", { kind: "apps", name: appId || name, source: p })];
      } catch (e) {
        error = String(e);
      }
    }
  }

  async function pickRefs() {
    const sel = await open({
      title: "Add inspiration",
      multiple: true,
      filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp", "gif", "svg"] }],
    });
    if (sel) await addRefs(Array.isArray(sel) ? sel : [sel]);
  }

  async function generate() {
    busy = true;
    error = null;
    message = null;
    try {
      if (profileDirty) await saveProfileEdits();
      svg = await invoke<string>("generate_icon", {
        kind: "apps",
        name: appId || name,
        overall: profileText,
        prompt,
        current: current || null,
        references: refs,
      });
      file = null;
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  const payload = () => ({ svg, file: svg ? null : file });

  async function onSave() {
    error = null;
    try {
      const where = await invoke<string>("wizard_save_icon", { name: appId || name, ...payload(), dest: null });
      message = `Saved to ${where}`;
    } catch (e) {
      error = String(e);
    }
  }

  async function onSaveAs() {
    error = null;
    const ext = svg || file?.toLowerCase().endsWith(".svg") ? "svg" : "png";
    const dest = await save({ title: "Save icon as", defaultPath: `${appId || name}.${ext}`, filters: [{ name: "Icon", extensions: [ext] }] });
    if (!dest) return;
    try {
      const where = await invoke<string>("wizard_save_icon", { name: appId || name, ...payload(), dest });
      message = `Saved to ${where}`;
    } catch (e) {
      error = String(e);
    }
  }

  async function onReplace() {
    error = null;
    try {
      const live = await invoke<boolean>("wizard_replace_icon", { mode, appId, iconRef, ...payload() });
      await emit("icon-replaced", { appId });
      message =
        mode === "dock" && !live
          ? "Replaced. Restart the desktop shell to see it in the dock."
          : "Replaced. Running apps may need a restart to show it.";
    } catch (e) {
      error = String(e);
    }
  }
</script>

<div class="win" class:hover>
  <header>
    <div class="st-title">Replace icon: {name}</div>
    <span class="st-dim">{mode === "dock" ? "dock only" : "theme icon"}</span>
  </header>

  <div class="cols">
    <section class="col cur">
      <h2>Current</h2>
      <div class="stage">
        {#if current}<img src={iconSrc(current) ?? ""} alt="" />{:else}<span class="st-dim">No icon found</span>{/if}
      </div>
      <code>{iconRef || appId}</code>
    </section>

    <section class="col mid">
      {#if source === "choose"}
        <h2>Where should the new icon come from?</h2>
        <button class="choice" onclick={chooseFile}>
          <b>Choose a file from this computer</b>
          <span>Pick an SVG or PNG from any folder.</span>
        </button>
        <button class="choice" onclick={chooseClaude}>
          <b>Create one with Claude</b>
          <span>Claude studies the icon theme in use, then designs an icon to match it.</span>
        </button>
      {:else if source === "file"}
        <h2>Chosen file</h2>
        <code class="path">{file}</code>
        <div class="row">
          <button class="st-btn quiet" onclick={chooseFile}>Choose a different file…</button>
          <button class="st-btn quiet" onclick={() => { source = "choose"; file = null; message = null; }}>Back</button>
        </div>
      {:else}
        <h2>Style guide{profile ? ` for ${profile.theme}` : ""}</h2>
        {#if profileBusy}
          <p class="st-dim">
            No style guide exists for this theme yet. Claude is reading {profile?.icon_count ?? "its"} app icons to write one. This
            takes a few minutes and only happens once per theme.
          </p>
        {:else if profile}
          <textarea class="guide" rows="9" bind:value={profileText} placeholder="What the icons in this theme have in common and how to draw another one…"></textarea>
          <div class="row">
            <button class="st-btn quiet" disabled={!profileDirty} onclick={saveProfileEdits}>Save changes</button>
            <button class="st-btn quiet" disabled={busy} onclick={makeProfile}>Write it again from the icons</button>
          </div>
        {/if}

        <h2>This icon</h2>
        <textarea rows="4" bind:value={prompt} placeholder="Anything specific for {name}: what to show, colours, what to keep or change…"></textarea>

        <h2>Inspiration</h2>
        <div class="drop" class:active={hover}>
          {#if refs.length === 0}
            <span class="st-dim">Drop images here</span>
          {:else}
            {#each refs as r (r)}<img class="ref" src={iconSrc(r) ?? ""} alt="" />{/each}
          {/if}
        </div>
        <div class="row">
          <button class="st-btn quiet" onclick={pickRefs}>Add image…</button>
          {#if refs.length}<button class="st-btn quiet" onclick={() => (refs = [])}>Clear</button>{/if}
          <span class="grow"></span>
          <button class="st-btn quiet" onclick={() => { source = "choose"; svg = null; message = null; }}>Back</button>
          <button class="st-btn primary" disabled={busy || profileBusy || !profile?.exists} onclick={generate}>
            {busy ? "Generating…" : svg ? "Generate again" : "Generate"}
          </button>
        </div>
      {/if}
    </section>

    <section class="col out">
      <h2>New icon</h2>
      <div class="stage">
        {#if busy}
          <span class="st-dim">Designing…</span>
        {:else if shown}
          <img src={shown} alt="" />
        {:else}
          <span class="st-dim">Nothing yet.</span>
        {/if}
      </div>
      {#if shown && !busy}
        <div class="sizes">
          <img src={shown} alt="" width="48" height="48" />
          <img src={shown} alt="" width="32" height="32" />
          <img src={shown} alt="" width="22" height="22" />
          <img src={shown} alt="" width="16" height="16" />
        </div>
      {/if}
      <div class="row">
        <button class="st-btn" disabled={!hasIcon || busy} onclick={onSave}>Save</button>
        <button class="st-btn" disabled={!hasIcon || busy} onclick={onSaveAs}>Save as…</button>
        <button class="st-btn primary" disabled={!hasIcon || busy} onclick={onReplace}>Replace</button>
      </div>
      <p class="st-dim hint">Save puts a copy on the Desktop. Replace changes the icon in use.</p>
      {#if message}<p class="ok">{message}</p>{/if}
      {#if error}<p class="st-danger">{error}</p>{/if}
    </section>
  </div>
</div>

<style>
  :global(body) {
    background: var(--bg);
  }
  .win {
    display: flex;
    flex-direction: column;
    height: 100vh;
    padding: 0.9rem 1.1rem;
    box-sizing: border-box;
    color: var(--text);
  }
  header {
    display: flex;
    align-items: baseline;
    gap: 0.6rem;
    padding-bottom: 0.6rem;
    border-bottom: 1px solid var(--border);
  }
  .cols {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 200px minmax(0, 1fr) 280px;
    gap: 1.1rem;
    padding-top: 0.8rem;
  }
  .col {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
    min-height: 0;
    overflow-y: auto;
  }
  h2 {
    margin: 0;
    font-size: 0.78rem;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-dim);
  }
  .stage {
    display: grid;
    place-items: center;
    height: 190px;
    border-radius: 14px;
    background: var(--surface-active);
    border: 1px solid var(--border);
  }
  .stage img {
    width: 128px;
    height: 128px;
    object-fit: contain;
  }
  .sizes {
    display: flex;
    align-items: center;
    gap: 0.8rem;
  }
  .choice {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    text-align: left;
    font: inherit;
    padding: 0.9rem 1rem;
    border-radius: 12px;
    border: 1px solid var(--border);
    background: var(--surface-active);
    color: var(--text);
    cursor: pointer;
  }
  .choice:hover {
    border-color: var(--accent);
  }
  .choice span {
    font-size: 0.85rem;
    color: var(--text-dim);
  }
  textarea {
    width: 100%;
    box-sizing: border-box;
    font: inherit;
    padding: 0.55rem 0.7rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface-active);
    color: var(--text);
    resize: vertical;
  }
  .guide {
    font-size: 0.8rem;
  }
  .path {
    word-break: break-all;
  }
  .drop {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 0.5rem;
    min-height: 90px;
    padding: 0.6rem;
    border-radius: 12px;
    border: 1.5px dashed var(--border);
  }
  .drop.active {
    border-color: var(--accent);
    background: var(--surface-active);
  }
  .ref {
    width: 64px;
    height: 64px;
    object-fit: cover;
    border-radius: 8px;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
  }
  .grow {
    flex: 1;
  }
  .hint {
    margin: 0;
    font-size: 0.78rem;
  }
  .ok {
    margin: 0;
    font-size: 0.85rem;
    color: var(--ok);
    word-break: break-all;
  }
</style>
