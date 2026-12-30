<script lang="ts">
  import { onMount } from "svelte";
  import { panelOpacity, type PanelMode } from "$lib/stores/panelOpacity.svelte";
  import SliderInput from "./SliderInput.svelte";

  /** Which panel this page represents. Transparency, blur and mode are one
   * theme-wide setting shared by both; the shape targets are per panel. */
  let { part }: { part: "shared" | "taskbar" | "dock" } = $props();

  const panel = $derived(part === "dock" ? "dock" : "taskbar");
  const name = $derived(panel === "dock" ? "Dock" : "Taskbar");
  const modes: { id: PanelMode; label: string }[] = [
    { id: "opaque", label: "Opaque" },
    { id: "translucent", label: "Translucent" },
    { id: "adaptive", label: "Adaptive" },
  ];

  onMount(() => {
    panelOpacity.load();
  });

  const own = $derived(
    panelOpacity.shapeTargets.filter((t) => t.is_dock === (panel === "dock")),
  );
  const missing = $derived(panelOpacity.shapeTargets.length > 0 && own.length === 0);
  const off = $derived(panelOpacity.pendingMode !== "translucent");
  const border = $derived(panelOpacity.borderPending);
  /** The panel this section is about; its colour is its own. */
  const edge = $derived(own[0]?.edge ?? null);
  const ownColor = $derived(edge ? (panelOpacity.edgeColorsPending[edge] ?? null) : null);
  const noTargets = $derived(panelOpacity.appliedToPending.length === 0);
</script>

{#snippet slider(
  id: string,
  label: string,
  sub: string | null,
  min: number,
  max: number,
  value: number,
  text: string,
  oninput: (v: number) => void,
  disabled: boolean,
)}
  <div class="st-row" class:dim={disabled}>
    <div class="st-main">
      <label class="st-title" for={id}>{label}</label>
      {#if sub}<div class="st-sub">{sub}</div>{/if}
    </div>
    <SliderInput {id} {min} {max} {value} unit={text.endsWith("px") ? "px" : "%"} {disabled} onchange={oninput} />
  </div>
{/snippet}

{#if panelOpacity.loading}
  <p class="st-note">Loading…</p>
{:else if panelOpacity.pendingMode !== null}
  {#if part === "shared"}
  <div class="st-card">
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">Style</div>
        <div class="st-sub">
          Applies to the taskbar and the dock. Opaque and Adaptive are Plasma's own modes.
        </div>
      </div>
      <div class="st-seg" role="group" aria-label="Panel style">
        {#each modes as m (m.id)}
          <button
            class:active={panelOpacity.pendingMode === m.id}
            onclick={() => panelOpacity.setPendingMode(m.id)}>{m.label}</button
          >
        {/each}
      </div>
    </div>

    {@render slider(
      "panel-opacity",
      "Transparency",
      "Shared by the taskbar and dock. Needs a shell restart to show.",
      0,
      100,
      panelOpacity.pending ?? 0,
      `${panelOpacity.pending}%`,
      (v) => panelOpacity.setPendingPercent(v),
      off,
    )}
    {@render slider(
      "panel-blur",
      "Blur / Haze",
      "0% turns the blur behind the panel off. Applies live.",
      0,
      100,
      panelOpacity.blurPending ?? 0,
      `${panelOpacity.blurPending}%`,
      (v) => panelOpacity.setPendingBlur(v),
      off,
    )}
  </div>

  {/if}

  {#if part !== "shared" && panelOpacity.shapeSupported}
    <div class="st-card">
      {#if missing}
        <div class="st-row">
          <div class="st-main">
            <div class="st-sub">No {name.toLowerCase()} detected, so there is nothing to shape here.</div>
          </div>
        </div>
      {:else}
        {#if panelOpacity.shapeTargets.length > 1}
          <div class="st-row" class:dim={off}>
            <div class="st-main">
              <div class="st-title">Shape the {name.toLowerCase()}</div>
              <div class="st-sub">
                Corner radius, border and own transparency only touch the panels switched on.
                Others keep the theme's background.
              </div>
            </div>
            {#each own as target (target.edge)}
              <label class="st-switch" aria-label={`Shape the ${target.label}`}>
                <input
                  type="checkbox"
                  disabled={off}
                  checked={panelOpacity.appliedToPending.includes(target.edge)}
                  onchange={() => panelOpacity.toggleTarget(target.edge)}
                />
                <span></span>
              </label>
            {/each}
          </div>
        {/if}

        {#if edge && panelOpacity.baseColor}
          <div class="st-row" class:dim={off}>
            <div class="st-main">
              <label class="st-title" for="panel-bg-color">Background colour</label>
              <div class="st-sub">Just the {name.toLowerCase()}. Transparency above still applies on top.</div>
            </div>
            <div class="color">
              {#if ownColor}
                <button class="st-btn quiet" disabled={off} onclick={() => panelOpacity.setPendingEdgeColor(edge, null)}>Theme colour</button>
              {/if}
              <code class="st-mono st-dim">{ownColor ?? panelOpacity.baseColor}</code>
              <input
                id="panel-bg-color"
                type="color"
                disabled={off}
                value={ownColor ?? panelOpacity.baseColor}
                oninput={(e) => panelOpacity.setPendingEdgeColor(edge, e.currentTarget.value)}
              />
            </div>
          </div>
        {/if}

        {@render slider(
          "panel-corner-radius",
          "Corner radius",
          "Rounds the outer corners; 0 keeps the theme's square corners.",
          0,
          panelOpacity.cornerRadiusMax,
          panelOpacity.cornerRadiusPending ?? 0,
          `${panelOpacity.cornerRadiusPending}px`,
          (v) => panelOpacity.setPendingCornerRadius(v),
          off,
        )}
        {@render slider(
          "panel-border-width",
          "Border",
          "An outline hugging the panel's outer edge.",
          0,
          panelOpacity.borderMax,
          border?.width ?? 0,
          `${border?.width ?? 0}px`,
          (v) => panelOpacity.setPendingBorder({ width: v }),
          off,
        )}

        <div class="st-row" class:dim={off || (border?.width ?? 0) === 0}>
          <div class="st-main">
            <label class="st-title" for="panel-border-color">Border colour</label>
            {#if (border?.width ?? 0) === 0}<div class="st-sub">Set a border width above to use it.</div>{/if}
          </div>
            <div class="color">
              <code class="st-mono st-dim">{border?.color ?? "#ffffff"}</code>
              <input
                id="panel-border-color"
                type="color"
                disabled={off || (border?.width ?? 0) === 0}
                value={border?.color ?? "#ffffff"}
                oninput={(e) => panelOpacity.setPendingBorder({ color: e.currentTarget.value })}
              />
            </div>
          </div>
          {@render slider(
            "panel-border-opacity",
            "Border opacity",
            "Lower values let the wallpaper show through the border.",
            0,
            100,
            border?.opacity ?? 100,
            `${border?.opacity ?? 100}%`,
            (v) => panelOpacity.setPendingBorder({ opacity: v }),
            off || (border?.width ?? 0) === 0,
          )}

        <div class="st-row" class:dim={off || noTargets}>
          <div class="st-main">
            <label class="st-title" for="panel-edge-toggle">Own transparency</label>
            <div class="st-sub">
              Give the shaped panels their own transparency (0% is solid), e.g. a solid dock
              under a translucent taskbar. Blur stays shared.
            </div>
          </div>
          <label class="st-switch">
            <input
              id="panel-edge-toggle"
              type="checkbox"
              disabled={off || noTargets}
              checked={panelOpacity.edgeOpacityPending !== null}
              onchange={(e) =>
                panelOpacity.setPendingEdgeOpacity(
                  e.currentTarget.checked ? (panelOpacity.pending ?? 0) : null,
                )}
            />
            <span></span>
          </label>
        </div>
        {#if panelOpacity.edgeOpacityPending !== null}
          {@render slider(
            "panel-edge-opacity",
            "Transparency",
            null,
            0,
            100,
            panelOpacity.edgeOpacityPending,
            `${panelOpacity.edgeOpacityPending}%`,
            (v) => panelOpacity.setPendingEdgeOpacity(v),
            off || noTargets,
          )}
        {/if}
      {/if}
    </div>
  {/if}

  {#if part === "shared"}
  <div class="foot">
    <span class="st-sub">
      {#if panelOpacity.applying}
        Applying…
      {:else if panelOpacity.dirty}
        Unsaved changes. Use Apply, then restart the desktop shell.
      {:else if panelOpacity.mode === "translucent"}
        Translucent, {panelOpacity.value}% transparent
      {:else}
        {panelOpacity.mode === "opaque" ? "Opaque" : "Adaptive"}, no Prism override
      {/if}
    </span>
    <button class="st-btn" onclick={() => panelOpacity.reset()}>Reset</button>
  </div>
  {#if panelOpacity.error}
    <p class="st-note st-danger">{panelOpacity.error}</p>
  {/if}
  {/if}
{:else if panelOpacity.error}
  <p class="st-note st-danger">{panelOpacity.error}</p>
{/if}

<style>
  .dim {
    opacity: 0.5;
  }
  .color {
    display: flex;
    align-items: center;
    gap: 0.6rem;
  }
  .color input[type="color"] {
    width: 42px;
    height: 28px;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    cursor: pointer;
  }
  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    flex-wrap: wrap;
    padding: 0 0.25rem;
  }
  .foot .st-sub {
    margin: 0;
  }
  .st-row {
    flex-wrap: wrap;
  }
  .st-seg {
    flex-wrap: wrap;
  }
</style>
