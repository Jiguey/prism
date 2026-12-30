<script lang="ts">
  let { label, reason }: { label: string; reason: string } = $props();
</script>

<div class="unavailable">
  <div class="header">
    <span class="glyph">⛔</span>
    <span class="label">{label}</span>
  </div>
  <p class="reason">{reason}</p>
</div>

<style>
  .unavailable {
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 0.85rem 1rem;
    background: var(--surface);
  }

  .header {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-weight: 600;
  }

  .glyph {
    opacity: 0.8;
  }

  .reason {
    margin: 0.4rem 0 0;
    color: var(--text-dim);
    font-size: 0.88rem;
    line-height: 1.45;
  }
</style>
