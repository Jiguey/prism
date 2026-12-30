<script lang="ts">
  import DecorationControls from "$lib/components/appearance/DecorationControls.svelte";
  import ButtonLayout from "$lib/components/appearance/ButtonLayout.svelte";
  import WindowRadius from "$lib/components/appearance/WindowRadius.svelte";
  import TitleBarControls from "$lib/components/appearance/TitleBarControls.svelte";
  import WindowsTab from "$lib/components/appearance/WindowsTab.svelte";
  import PanelControls from "$lib/components/appearance/PanelControls.svelte";
  import TaskbarControls from "$lib/components/appearance/TaskbarControls.svelte";
  import DockIconControls from "$lib/components/appearance/DockIconControls.svelte";
  import ThemeCopies from "$lib/components/appearance/ThemeCopies.svelte";
  import MenuControls from "$lib/components/appearance/MenuControls.svelte";
</script>

<div class="st-page">
  <h1 class="st-h1">Appearance</h1>

  <section>
    <h2 class="area">Decorations</h2>
    <DecorationControls />
    <ButtonLayout />
  </section>

  <section>
    <h2 class="area">Taskbar</h2>
    <PanelControls part="shared" />
    <PanelControls part="taskbar" />
    <TaskbarControls />
  </section>

  <section>
    <h2 class="area">Dock</h2>
    <PanelControls part="dock" />
    <DockIconControls />
  </section>

  <section>
    <h2 class="area">Menu</h2>
    <MenuControls />
  </section>

  <section>
    <h2 class="area">Windows</h2>
    <WindowRadius />
    <TitleBarControls />
    <WindowsTab />
  </section>

  <section>
    <h2 class="area">Theme copies</h2>
    <ThemeCopies />
  </section>
</div>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }
  section + section {
    margin-top: 0.8rem;
    padding-top: 0.9rem;
    border-top: 1px solid var(--border);
  }
  .area {
    margin: 0;
    font-size: 0.75rem;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-dim);
  }
</style>
