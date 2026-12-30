<script lang="ts">
  /** A slider with its number editable: type a value or drag. */
  let {
    id,
    min,
    max,
    value,
    unit = "%",
    disabled = false,
    onchange,
  }: {
    id?: string;
    min: number;
    max: number;
    value: number;
    unit?: string;
    disabled?: boolean;
    onchange: (v: number) => void;
  } = $props();

  let draft = $state("");
  let editing = $state(false);
  $effect(() => {
    if (!editing) draft = String(value);
  });

  const clamp = (n: number) => Math.min(max, Math.max(min, Math.round(n)));

  function commit() {
    editing = false;
    const n = Number(draft);
    if (draft.trim() === "" || Number.isNaN(n)) {
      draft = String(value);
      return;
    }
    const v = clamp(n);
    draft = String(v);
    if (v !== value) onchange(v);
  }
</script>

<div class="slide">
  <input
    {id}
    type="range"
    {min}
    {max}
    {value}
    {disabled}
    oninput={(e) => onchange(Number(e.currentTarget.value))}
  />
  <span class="num" class:off={disabled}>
    <input
      type="text"
      inputmode="numeric"
      aria-label={id ? `${id} value` : "value"}
      {disabled}
      bind:value={draft}
      onfocus={() => (editing = true)}
      onblur={commit}
      onkeydown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
        if (e.key === "Escape") {
          draft = String(value);
          e.currentTarget.blur();
        }
      }}
    />
    <i>{unit}</i>
  </span>
</div>

<style>
  .slide {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    flex: 0 1 260px;
    min-width: 0;
  }
  .slide > input[type="range"] {
    flex: 1;
    min-width: 0;
    accent-color: var(--accent);
  }
  .num {
    display: inline-flex;
    align-items: center;
    gap: 0.15rem;
    padding: 0.1rem 0.45rem;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--surface);
    font-size: 0.85rem;
    font-variant-numeric: tabular-nums;
  }
  .num:focus-within {
    border-color: var(--accent);
  }
  .num input {
    width: 2.4em;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: right;
    outline: none;
    padding: 0;
  }
  .num i {
    font-style: normal;
    color: var(--text-dim);
  }
  .num.off {
    opacity: 0.5;
  }
</style>
