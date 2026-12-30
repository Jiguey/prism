import { invoke } from "@tauri-apps/api/core";
import { pendingChanges } from "./pendingChanges.svelte";

export interface OpacityRuleState {
  active: number;
  inactive: number;
  enabled: boolean;
}

const DEBOUNCE_MS = 200; // spec §24.1: 100-250ms for slider drags

/** Shared shape for any "active/inactive opacity via a kwinrulesrc rule"
 * control — window opacity and panel opacity are the same interaction
 * pattern against different backend commands. `id` registers this
 * instance's in-flight debounce with the global `pendingChanges` tracker
 * (spec §25) so the floating Apply button can flush it immediately instead
 * of waiting out the debounce window. */
export function createOpacityRuleStore(commands: {
  id: string;
  get: string;
  set: string;
  reset: string;
}) {
  let value = $state<OpacityRuleState | null>(null);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let applying = $state(false);
  let debounceHandle: ReturnType<typeof setTimeout> | null = null;

  async function load() {
    loading = true;
    error = null;
    try {
      value = await invoke<OpacityRuleState>(commands.get);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      loading = false;
    }
  }

  async function applyNow(active: number, inactive: number) {
    if (debounceHandle) {
      clearTimeout(debounceHandle);
      debounceHandle = null;
    }
    pendingChanges.clear(commands.id);
    applying = true;
    error = null;
    try {
      await invoke(commands.set, { active, inactive });
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      applying = false;
    }
  }

  function setOpacity(active: number, inactive: number) {
    value = { active, inactive, enabled: active !== 100 || inactive !== 100 };
    if (debounceHandle) clearTimeout(debounceHandle);
    pendingChanges.register(commands.id, () => applyNow(active, inactive));
    debounceHandle = setTimeout(() => applyNow(active, inactive), DEBOUNCE_MS);
  }

  async function reset() {
    if (debounceHandle) clearTimeout(debounceHandle);
    pendingChanges.clear(commands.id);
    value = { active: 100, inactive: 100, enabled: false };
    applying = true;
    error = null;
    try {
      await invoke(commands.reset);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      applying = false;
    }
  }

  return {
    get value() {
      return value;
    },
    get loading() {
      return loading;
    },
    get error() {
      return error;
    },
    get applying() {
      return applying;
    },
    load,
    setOpacity,
    reset,
  };
}
