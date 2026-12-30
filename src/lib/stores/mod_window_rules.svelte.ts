import { invoke } from "@tauri-apps/api/core";

export const WINDOW_RULES_ID = "window-rules";

export interface RuleProps {
  above: boolean | null;
  below: boolean | null;
  opacity_active: number | null;
  opacity_inactive: number | null;
  skip_taskbar: boolean | null;
  skip_pager: boolean | null;
  skip_switcher: boolean | null;
  fullscreen: boolean | null;
  noborder: boolean | null;
  size: [number, number] | null;
  position: [number, number] | null;
  desktops: string[] | null;
  minimize: boolean | null;
  maximize_h: boolean | null;
  maximize_v: boolean | null;
}

export interface Rule {
  id: string;
  name: string;
  wmclass: string;
  match_title: string | null;
  enabled: boolean;
  props: RuleProps;
}

export interface RuleView {
  rule: Rule | null;
  group: string;
  description: string;
  owned: boolean;
  enabled: boolean;
}

export interface WindowInfo {
  class: string;
  title: string;
}

export function emptyProps(): RuleProps {
  return {
    above: null, below: null, opacity_active: null, opacity_inactive: null,
    skip_taskbar: null, skip_pager: null, skip_switcher: null, fullscreen: null,
    noborder: null, size: null, position: null, desktops: null, minimize: null,
    maximize_h: null, maximize_v: null,
  };
}

export function emptyRule(): Rule {
  return { id: "", name: "", wmclass: "", match_title: null, enabled: true, props: emptyProps() };
}

export function summarize(r: Rule): string[] {
  const p = r.props;
  const out: string[] = [];
  if (p.above != null) out.push(p.above ? "Always on top" : "Not on top");
  if (p.below != null) out.push(p.below ? "Always below" : "Not below");
  if (p.opacity_active != null) out.push(`${p.opacity_active}% opacity`);
  if (p.opacity_inactive != null) out.push(`${p.opacity_inactive}% inactive`);
  if (p.size) out.push(`${p.size[0]}×${p.size[1]}`);
  if (p.position) out.push(`at ${p.position[0]},${p.position[1]}`);
  if (p.skip_taskbar != null) out.push(p.skip_taskbar ? "Hidden from taskbar" : "Shown in taskbar");
  if (p.skip_pager != null) out.push(p.skip_pager ? "Hidden from pager" : "Shown in pager");
  if (p.skip_switcher != null) out.push(p.skip_switcher ? "Hidden from switcher" : "Shown in switcher");
  if (p.fullscreen != null) out.push(p.fullscreen ? "Fullscreen" : "Not fullscreen");
  if (p.noborder != null) out.push(p.noborder ? "No titlebar" : "Titlebar");
  if (p.minimize != null) out.push(p.minimize ? "Minimized" : "Not minimized");
  if (p.maximize_h || p.maximize_v) out.push("Maximized");
  if (p.desktops) out.push("On set desktops");
  return out;
}

class WindowRulesStore {
  rules = $state<RuleView[]>([]);
  windows = $state<WindowInfo[]>([]);
  loading = $state(false);
  error = $state<string | null>(null);

  private fail(err: unknown) {
    this.error = err instanceof Error ? err.message : String(err);
  }

  async load() {
    this.loading = true;
    try {
      this.rules = await invoke<RuleView[]>("window_rules_list");
    } catch (err) {
      this.fail(err);
    } finally {
      this.loading = false;
    }
  }

  async loadWindows() {
    try {
      this.windows = await invoke<WindowInfo[]>("window_rules_windows");
    } catch {
      this.windows = [];
    }
  }

  private async act(fn: () => Promise<unknown>): Promise<boolean> {
    this.error = null;
    try {
      await fn();
      await this.load();
      return true;
    } catch (err) {
      this.fail(err);
      return false;
    }
  }

  save(rule: Rule) {
    return this.act(() => invoke("window_rules_save", { rule }));
  }
  remove(id: string) {
    return this.act(() => invoke("window_rules_delete", { id }));
  }
  setEnabled(id: string, enabled: boolean) {
    return this.act(() => invoke("window_rules_set_enabled", { id, enabled }));
  }
  removeAll() {
    return this.act(() => invoke("window_rules_remove_all"));
  }
}

export const windowRules = new WindowRulesStore();
