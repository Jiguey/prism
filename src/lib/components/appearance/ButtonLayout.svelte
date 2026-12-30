<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";

  const NAMES: Record<string, string> = {
    M: "Menu",
    S: "Pin (all desktops)",
    H: "Help",
    I: "Minimise",
    A: "Maximise",
    X: "Close",
    F: "Keep above",
    B: "Keep below",
    L: "Shade",
  };
  const ALL = Object.keys(NAMES);

  let left = $state<string[]>([]);
  let right = $state<string[]>([]);
  let error = $state<string | null>(null);

  const unused = $derived(ALL.filter((c) => !left.includes(c) && !right.includes(c)));

  onMount(async () => {
    try {
      const l = await invoke<{ left: string; right: string }>("get_decoration_buttons");
      left = [...l.left].filter((c) => c in NAMES);
      right = [...l.right].filter((c) => c in NAMES);
    } catch (e) {
      error = String(e);
    }
  });

  async function flush() {
    try {
      await invoke("set_decoration_buttons", { left: left.join(""), right: right.join("") });
    } catch (e) {
      error = String(e);
    }
  }
  function save() {
    error = null;
    flush();
  }

  function move(side: "left" | "right", i: number, by: number) {
    const list = side === "left" ? left : right;
    const j = i + by;
    if (j < 0 || j >= list.length) return;
    [list[i], list[j]] = [list[j], list[i]];
    save();
  }
  function remove(side: "left" | "right", i: number) {
    (side === "left" ? left : right).splice(i, 1);
    save();
  }
  function across(side: "left" | "right", i: number) {
    const from = side === "left" ? left : right;
    const to = side === "left" ? right : left;
    const [c] = from.splice(i, 1);
    // Closest to the middle of the other side.
    if (side === "left") to.unshift(c);
    else to.push(c);
    save();
  }
  function add(side: "left" | "right", c: string) {
    (side === "left" ? left : right).push(c);
    save();
  }
</script>

<div class="st-card">
  <div class="st-card-title">Button layout</div>
  {#each [["Left side", "left"], ["Right side", "right"]] as [label, key] (key)}
    {@const side = key as "left" | "right"}
    {@const list = side === "left" ? left : right}
    <div class="st-row">
      <div class="st-main">
        <div class="st-title">{label}</div>
        <div class="chips">
          {#each list as c, i (c)}
            <span class="chip">
              <button title="Move earlier" disabled={i === 0} onclick={() => move(side, i, -1)}>‹</button>
              <span>{NAMES[c]}</span>
              <button title="Move later" disabled={i === list.length - 1} onclick={() => move(side, i, 1)}>›</button>
              <button title={side === "left" ? "Move to the right side" : "Move to the left side"} onclick={() => across(side, i)}>{side === "left" ? "⇥" : "⇤"}</button>
              <button title="Remove" onclick={() => remove(side, i)}>×</button>
            </span>
          {:else}
            <span class="st-sub">No buttons</span>
          {/each}
        </div>
      </div>
    </div>
  {/each}
  <div class="st-row">
    <div class="st-main">
      <div class="st-title">Not shown</div>
      <div class="chips">
        {#each unused as c (c)}
          <span class="chip">
            <span>{NAMES[c]}</span>
            <button title="Add to the left side" onclick={() => add("left", c)}>← Left</button>
            <button title="Add to the right side" onclick={() => add("right", c)}>Right →</button>
          </span>
        {:else}
          <span class="st-sub">Every button is placed.</span>
        {/each}
      </div>
    </div>
  </div>
  {#if error}<p class="st-danger">{error}</p>{/if}
</div>

<style>
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    margin-top: 0.4rem;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 0.15rem;
    padding: 0.15rem 0.3rem 0.15rem 0.6rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--surface);
    font-size: 0.8rem;
  }
  .chip button {
    font: inherit;
    font-size: 0.8rem;
    border: 0;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
    padding: 0 0.3rem;
    border-radius: 6px;
  }
  .chip button:hover:not(:disabled) {
    color: var(--text);
    background: var(--surface-active);
  }
  .chip button:disabled {
    opacity: 0.3;
    cursor: default;
  }
</style>
