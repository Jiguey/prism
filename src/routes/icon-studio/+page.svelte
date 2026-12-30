<script lang="ts">
  import "$lib/components/settings/settings.css";
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { invoke } from "@tauri-apps/api/core";
  import { emit } from "@tauri-apps/api/event";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { open } from "@tauri-apps/plugin-dialog";
  import { iconSrc } from "$lib/utilities/iconSrc";

  const q = page.url.searchParams;
  const kind = q.get("kind") ?? "apps";
  const name = q.get("name") ?? "";
  const dir = q.get("dir") ?? "";
  const path = q.get("path") ?? "";
  const key = `${kind}:${name}`;

  let overall = $state("");
  let prompt = $state("");
  let refs = $state<string[]>([]);
  let output = $state<string | null>(null);
  let savedPath = $state<string | null>(null);
  let busy = $state(false);
  let message = $state<string | null>(null);
  let error = $state<string | null>(null);
  let hover = $state(false);
  let ready = $state(false);

  const dataUri = (svg: string) => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;

  async function refreshSaved() {
    const list = await invoke<{ kind: string; name: string; path: string }[]>("list_designed_icons");
    savedPath = list.find((d) => d.kind === kind && d.name === name)?.path ?? null;
  }

  onMount(() => {
    (async () => {
      try {
        const raw = await invoke<string>("load_icon_brief");
        if (raw) {
          const j = JSON.parse(raw);
          overall = j.theme ?? "";
          prompt = j.notes?.[key]?.prompt ?? "";
        }
        await refreshSaved();
      } catch (e) {
        error = String(e);
      }
      ready = true;
    })();
    const un = getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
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

  // Keep the board's brief in step with what is typed here.
  let timer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    prompt;
    if (!ready) return;
    clearTimeout(timer);
    timer = setTimeout(() => {
      emit("icon-note", { key, note: { section: kind, name, detail: name, prompt } });
    }, 500);
  });

  async function addRefs(paths: string[]) {
    for (const p of paths) {
      try {
        refs = [...refs, await invoke<string>("add_icon_reference", { kind, name, source: p })];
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

  async function create() {
    busy = true;
    error = null;
    message = null;
    try {
      output = await invoke<string>("generate_icon", {
        kind,
        name,
        overall,
        prompt,
        current: savedPath ?? path,
        references: refs,
      });
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function save(): Promise<boolean> {
    if (!output) return false;
    try {
      const meta = JSON.stringify({ name, kind, prompt, overall, references: refs, saved: new Date().toISOString() }, null, 2);
      await invoke("save_designed_icon", { kind, name, svg: output, meta });
      await refreshSaved();
      emit("icon-designed", { kind, name });
      return true;
    } catch (e) {
      error = String(e);
      return false;
    }
  }

  async function onSave() {
    error = null;
    if (await save()) message = "Saved to the theme folder.";
  }

  async function onApply() {
    error = null;
    if (!(await save())) return;
    try {
      await invoke("apply_designed_icon", { kind, name, dir });
      message = "Saved and applied. Restart the shell or reopen apps to see it everywhere.";
    } catch (e) {
      error = String(e);
    }
  }

  function discard() {
    output = null;
    message = null;
    error = null;
  }

  const shownOutput = $derived(output ? dataUri(output) : savedPath ? iconSrc(savedPath) : null);
</script>

<div class="win" class:hover>
  <header>
    <div class="st-title">{name}</div>
    <span class="st-dim">{kind}</span>
  </header>

  <div class="cols">
    <section class="col cur">
      <h2>Current</h2>
      <div class="stage"><img src={iconSrc(path) ?? ""} alt="" /></div>
      <code>{name}</code>
      <div class="sizes">
        <img src={iconSrc(path) ?? ""} alt="" width="32" height="32" />
        <img src={iconSrc(path) ?? ""} alt="" width="22" height="22" />
        <img src={iconSrc(path) ?? ""} alt="" width="16" height="16" />
      </div>
    </section>

    <section class="col mid">
      <h2>How it should look</h2>
      <textarea rows="6" bind:value={prompt} placeholder="Describe this icon: shape, colour, mood, what to keep or change…"></textarea>
      {#if overall.trim()}
        <p class="overall"><b>Theme direction:</b> {overall}</p>
      {/if}

      <h2>Inspiration</h2>
      <div class="drop" class:active={hover}>
        {#if refs.length === 0}
          <span class="st-dim">Drop images here</span>
        {:else}
          {#each refs as r (r)}
            <img class="ref" src={iconSrc(r) ?? ""} alt="" />
          {/each}
        {/if}
      </div>
      <div class="row">
        <button class="st-btn quiet" onclick={pickRefs}>Add image…</button>
        {#if refs.length}<button class="st-btn quiet" onclick={() => (refs = [])}>Clear</button>{/if}
        <span class="grow"></span>
        <button class="st-btn primary" disabled={busy} onclick={create}>{busy ? "Creating…" : output ? "Create again" : "Create"}</button>
      </div>
    </section>

    <section class="col out">
      <h2>Result</h2>
      <div class="stage">
        {#if busy}
          <span class="st-dim">Designing…</span>
        {:else if shownOutput}
          <img src={shownOutput} alt="" />
        {:else}
          <span class="st-dim">Nothing yet. Press Create.</span>
        {/if}
      </div>
      {#if shownOutput && !busy}
        <div class="sizes">
          <img src={shownOutput} alt="" width="32" height="32" />
          <img src={shownOutput} alt="" width="22" height="22" />
          <img src={shownOutput} alt="" width="16" height="16" />
          {#if !output && savedPath}<span class="st-dim">saved design</span>{/if}
        </div>
      {/if}
      <div class="row">
        <button class="st-btn" disabled={!output || busy} onclick={onSave}>Save</button>
        <button class="st-btn primary" disabled={!output || busy} onclick={onApply}>Update using this icon</button>
        <button class="st-btn quiet" disabled={!output || busy} onclick={discard}>Discard</button>
      </div>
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
    grid-template-columns: 220px minmax(0, 1fr) 300px;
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
    height: 200px;
    border-radius: 14px;
    background: var(--surface-active);
    border: 1px solid var(--border);
  }
  .stage img {
    width: 144px;
    height: 144px;
    object-fit: contain;
  }
  .sizes {
    display: flex;
    align-items: center;
    gap: 0.8rem;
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
  .overall {
    margin: 0;
    font-size: 0.8rem;
    color: var(--text-dim);
  }
  .drop {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 0.5rem;
    min-height: 110px;
    padding: 0.6rem;
    border-radius: 12px;
    border: 1.5px dashed var(--border);
  }
  .drop.active {
    border-color: var(--accent);
    background: var(--surface-active);
  }
  .ref {
    width: 72px;
    height: 72px;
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
  .ok {
    margin: 0;
    font-size: 0.85rem;
    color: var(--ok);
  }
</style>
