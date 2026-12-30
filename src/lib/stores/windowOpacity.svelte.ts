import { createOpacityRuleStore } from "./opacityRule.svelte";

export const windowOpacity = createOpacityRuleStore({
  id: "windowOpacity",
  get: "get_window_opacity",
  set: "set_window_opacity",
  reset: "reset_window_opacity",
});
