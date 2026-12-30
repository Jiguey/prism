<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import "$lib/components/settings/settings.css";

  interface AppRow {
    id: string;
    name: string;
    description: string;
    package: string;
    source: "repo" | "aur" | "local";
    url: string;
    installed: boolean;
    version: string | null;
    launchable: boolean;
    removable: boolean;
    blocked: string | null;
  }

  const SOURCE_LABEL = { repo: "pacman", aur: "AUR", local: "local PKGBUILD" } as const;

  let apps = $state<AppRow[]>([]);
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  let busy = $state<string | null>(null);
  let timer: ReturnType<typeof setInterval> | undefined;

  async function load() {
    try {
      apps = await invoke<AppRow[]>("apps_list");
    } catch (err) {
      error = String(err);
    }
  }

  // Installs happen in a separate terminal; poll so the row flips when pacman finishes.
  onMount(() => {
    load();
    timer = setInterval(load, 4000);
  });
  onDestroy(() => clearInterval(timer));

  async function run(a: AppRow, cmd: "apps_install" | "apps_remove" | "apps_launch") {
    if (cmd === "apps_remove" && !confirm(`Remove ${a.name} (${a.package})?\n\nA terminal opens and runs: sudo pacman -Rns ${a.package}`)) return;
    busy = a.id;
    error = null;
    note = null;
    try {
      await invoke(cmd, { id: a.id });
      if (cmd !== "apps_launch") note = `Opened a terminal for ${a.name}. This list updates when it finishes.`;
    } catch (err) {
      error = String(err);
    } finally {
      busy = null;
    }
  }
</script>

<div class="st-page">
  <h1 class="st-h1">App installer</h1>
  <p class="st-lead">
    Apps installed through pacman, so the system tracks them and their own developers keep them
    updated. Installs and removals open a terminal where you can see everything and enter your
    password.
  </p>

  {#if error}<p class="st-danger">{error}</p>{/if}
  {#if note}<p class="st-note">{note}</p>{/if}

  <div class="st-card">
    {#each apps as a (a.id)}
      <div class="st-row">
        <div class="st-main">
          <div class="st-title">{a.name}{#if a.installed && a.version} <span class="st-sub">· {a.version}</span>{/if}</div>
          <div class="st-sub">{a.description}</div>
          <div class="st-sub">{a.package} · {SOURCE_LABEL[a.source]} · <a href={a.url} target="_blank" rel="noreferrer">{a.url.replace("https://", "")}</a></div>
          {#if !a.installed && a.blocked}<div class="st-sub">Can't install: {a.blocked}</div>{/if}
        </div>
        {#if a.installed}
          {#if a.launchable}
            <button class="st-btn" disabled={busy === a.id} onclick={() => run(a, "apps_launch")}>Open</button>
          {/if}
          {#if a.removable}
            <button class="st-btn danger" disabled={busy === a.id} onclick={() => run(a, "apps_remove")}>Remove</button>
          {:else}
            <span class="st-sub">Installed</span>
          {/if}
        {:else}
          <button class="st-btn primary" disabled={busy === a.id || !!a.blocked} onclick={() => run(a, "apps_install")}>Install</button>
        {/if}
      </div>
    {/each}
  </div>
</div>
