<script lang="ts">
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { goto } from "$app/navigation";
  import { setup } from "$lib/stores/setup.svelte";

  /**
   * Loads the setup checks, keeps them fresh, and, until dismissed, shows a
   * quiet banner when something needs attention. It never blocks or hides
   * anything: "Not now" just closes it, and the Setup page stays in the
   * sidebar with a badge.
   */
  onMount(() => {
    setup.load();
    const onFocus = () => setup.load();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  });

  const show = $derived(
    !!setup.report && !setup.report.guide_dismissed && setup.attention > 0 && !page.url.pathname.startsWith("/setup"),
  );
  const limited = $derived((setup.report?.features ?? []).filter((f) => !f.ready).map((f) => f.name));
</script>

{#if show}
  <aside class="guide" aria-label="Setup">
    <div class="text">
      <strong>{setup.attention === 1 ? "One thing" : `${setup.attention} things`} to set up</strong>
      <span>
        {limited.length ? `${limited.join(", ")} won't work until they're done.` : "Some features need a quick setup."}
        Everything else works as it is.
      </span>
    </div>
    <div class="buttons">
      <button class="st-btn primary" onclick={() => goto("/setup")}>Review setup</button>
      <button class="st-btn quiet" disabled={setup.busyId !== null} onclick={() => setup.dismissGuide(true)}>Not now</button>
    </div>
  </aside>
{/if}

<style>
  .guide {
    display: flex;
    align-items: center;
    gap: 1rem;
    margin-bottom: 1.4rem;
    padding: 0.8rem 1rem;
    border-radius: 12px;
    border: 1px solid color-mix(in srgb, var(--accent) 40%, transparent);
    background: color-mix(in srgb, var(--accent) 9%, transparent);
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
    font-size: 0.88rem;
    color: var(--text-dim);
  }
  .text strong {
    color: var(--text);
    font-size: 0.95rem;
  }
  .buttons {
    display: flex;
    gap: 0.4rem;
    flex: none;
  }
</style>
