/**
 * Global "has anything changed" tracker for the floating Apply button
 * (spec §25's Original/Current/Pending model, applied at the app level
 * rather than per-control) — a debounced control (currently the
 * opacity-rule stores) registers a `flush` callback here while a change is
 * in flight and calls `clear()` once it's been sent to the backend. The
 * floating Apply button in the root layout becomes active whenever any
 * flush is registered, and clicking it runs every registered flush
 * immediately instead of waiting out the debounce.
 */
let flushers = $state<Map<string, () => void>>(new Map());

function register(id: string, flush: () => void) {
  flushers.set(id, flush);
  flushers = new Map(flushers);
}

function clear(id: string) {
  if (!flushers.has(id)) return;
  flushers.delete(id);
  flushers = new Map(flushers);
}

function applyAll() {
  for (const flush of flushers.values()) flush();
}

export const pendingChanges = {
  get hasChanges() {
    return flushers.size > 0;
  },
  register,
  clear,
  applyAll,
};
