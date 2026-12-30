<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { page } from "$app/state";
  import "$lib/components/settings/settings.css";
  import { installedApps } from "$lib/stores/installedApps.svelte";
  import { applicationIcons } from "$lib/stores/applicationIcons.svelte";
  import { dockApps } from "$lib/stores/panels.svelte";
  import { SOURCE_LABEL, type InstallSource } from "$lib/types/applications";
  import AppRow from "$lib/components/apps/AppRow.svelte";
  import { buildRows } from "$lib/components/apps/model";

  type Filter = "all" | "dock" | "poor";

  onMount(() => {
    if (!installedApps.value) installedApps.load();
    if (!applicationIcons.value) applicationIcons.load();
    if (!dockApps.value) dockApps.load();
    // The replacement wizard is its own window; reload when it changes an icon.
    const un = listen("icon-replaced", () => {
      applicationIcons.load();
      dockApps.load();
    });
    return () => {
      un.then((f) => f());
    };
  });

  const f = page.url.searchParams.get("filter");
  let filter = $state<Filter>(f === "dock" || f === "poor" ? f : "all");
  let query = $state(page.url.searchParams.get("q") ?? "");

  const rows = $derived(
    buildRows(installedApps.value ?? [], applicationIcons.value ?? [], dockApps.value ?? []),
  );
  const dockCount = $derived(rows.filter((r) => r.inDock).length);
  const poorCount = $derived(rows.filter((r) => r.installed?.icon_support === "poor").length);
  const filtered = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return rows.filter((r) => {
      // Dock launchers that aren't desktop apps only appear under "In dock".
      if (!r.installed && !r.icon && filter !== "dock") return false;
      if (filter === "dock" && !r.inDock) return false;
      if (filter === "poor" && r.installed?.icon_support !== "poor") return false;
      return (
        !q ||
        r.name.toLowerCase().includes(q) ||
        r.id.toLowerCase().includes(q) ||
        (r.installed?.package ?? "").toLowerCase().includes(q)
      );
    });
  });

  /** One card per way the app was installed; entries without a desktop file go last. */
  type Key = InstallSource | "other";
  const groups = $derived.by(() => {
    const g = new Map<Key, typeof filtered>();
    for (const r of filtered) {
      const k: Key = r.installed?.source ?? "other";
      g.set(k, [...(g.get(k) ?? []), r]);
    }
    const order: Key[] = ["pacman", "aur", "flatpak", "snap", "appimage", "manual", "other"];
    return order.filter((k) => g.has(k)).map((k) => ({ key: k, label: k === "other" ? "Other launchers" : SOURCE_LABEL[k], list: g.get(k)! }));
  });

  const loading = $derived(installedApps.loading && applicationIcons.loading);
  const error = $derived(installedApps.error ?? applicationIcons.error ?? dockApps.error);
</script>

<div class="st-page">
  <h1 class="st-h1">Apps</h1>

  <div class="bar">
    <input class="st-input search" type="search" placeholder="Search apps" bind:value={query} />
    <div class="st-seg">
      <button class:active={filter === "all"} onclick={() => (filter = "all")}>All</button>
      <button class:active={filter === "dock"} onclick={() => (filter = "dock")}
        >In dock · {dockCount}</button
      >
      <button class:active={filter === "poor"} onclick={() => (filter = "poor")}
        >Poor icon support · {poorCount}</button
      >
    </div>
  </div>

  {#if error}<p class="st-danger">{error}</p>{/if}

  {#if loading}
    <p class="st-dim">Scanning…</p>
  {:else}
    {#if filter === "dock"}
      <p class="st-note">
        Dock icons are separate from app icons: changing one here only changes the dock, not the app menu.
      </p>
    {/if}
    {#if dockApps.note}<p class="st-note">{dockApps.note}</p>{/if}
    <div class="st-dim count">{filtered.length} {filtered.length === 1 ? "app" : "apps"}</div>
    {#each groups as g (g.key)}
      <div class="st-card">
        <div class="group-head">
          <span class="group-name">{g.label}</span>
          <span class="st-dim group-count">{g.list.length}</span>
        </div>
        {#each g.list as r (r.key)}
          {@const inDockView = filter === "dock"}
          {@const target = inDockView
            ? r.dock && r.dock.app_id
              ? {
                  busy: dockApps.busyId === r.dock.raw,
                  replace: () => dockApps.replace(r.dock!),
                  reset: () => dockApps.reset(r.dock!),
                }
              : null
            : r.icon
              ? {
                  busy: applicationIcons.busyId === r.icon.id,
                  replace: () => applicationIcons.replace(r.icon!),
                  reset: () => applicationIcons.reset(r.icon!),
                }
              : r.dock && r.dock.app_id && r.dock.icon_ref !== null
                ? {
                    busy: dockApps.busyId === r.dock.raw,
                    replace: () => dockApps.replace(r.dock!),
                    reset: () => dockApps.reset(r.dock!),
                  }
                : null}
          <AppRow
            row={inDockView
              ? { ...r, path: r.dock?.resolved_path ?? r.path, overridden: r.dock?.dock_overridden ?? false }
              : r}
            busy={target?.busy ?? false}
            onReplace={target?.replace}
            onReset={target?.reset}
          />
        {/each}
      </div>
    {/each}
  {/if}
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
  }
  .bar .search {
    flex: 1;
    min-width: 180px;
    width: auto;
  }
  .st-seg button {
    padding: 0.3rem 0.75rem;
    font-size: 0.85rem;
  }
  .group-head {
    display: flex;
    align-items: center;
    gap: 0.7rem;
    padding: 0.8rem 0 0.3rem;
  }
  .group-name {
    font-weight: 700;
    flex: 1;
  }
  .group-count {
    font-size: 0.85rem;
  }
  .count {
    font-size: 0.8rem;
    margin-bottom: -0.5rem;
  }
</style>
