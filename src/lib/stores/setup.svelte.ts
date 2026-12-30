import { invoke } from "@tauri-apps/api/core";

export type CheckState = "ok" | "needs_action" | "unknown" | "unavailable";

export interface SetupFix {
  label: string;
  /** What will change, in plain words. Shown before anything runs. */
  explain: string;
  /** The exact command. Copyable, and the manual route when `automatic` is false. */
  command: string;
  needs_admin: boolean;
  /** Prism can run it itself; otherwise it is guidance only. */
  automatic: boolean;
}

export interface SetupCheck {
  id: string;
  title: string;
  state: CheckState;
  detail: string;
  fix: SetupFix | null;
  depends_on: string[];
}

export interface SetupFeature {
  id: string;
  name: string;
  ready: boolean;
  /** Every check the feature depends on. */
  needs: string[];
  /** Ids of the checks that are not ok. */
  blocked_by: string[];
}

export interface SetupReport {
  checks: SetupCheck[];
  features: SetupFeature[];
  guide_dismissed: boolean;
  needs_attention: number;
}

export const STATE_LABEL: Record<CheckState, string> = {
  ok: "Ready",
  needs_action: "Needs setup",
  unknown: "Can't verify",
  unavailable: "Waiting",
};

/**
 * Setup checks. Reading them never changes anything; the only writes are the
 * explicit fix buttons, the "I did this" marker and dismissing the guide. A
 * failed check only ever limits the feature that needs it.
 */
class SetupStore {
  report = $state<SetupReport | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);
  /** Id of the check a fix is running for. */
  busyId = $state<string | null>(null);

  /** Checks that need the user (the sidebar badge). */
  get attention() {
    return this.report?.needs_attention ?? 0;
  }

  feature(id: string) {
    return this.report?.features.find((f) => f.id === id) ?? null;
  }

  /** The checks one feature needs, in catalogue order. All of them when no feature is given. */
  checksFor(featureId?: string) {
    const checks = this.report?.checks ?? [];
    if (!featureId) return checks;
    const needs = new Set(this.feature(featureId)?.needs ?? []);
    return checks.filter((c) => needs.has(c.id));
  }

  async load() {
    this.loading = true;
    try {
      this.report = await invoke<SetupReport>("setup_report");
      this.error = null;
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  private async act(id: string, fn: () => Promise<SetupReport>) {
    this.busyId = id;
    this.error = null;
    try {
      this.report = await fn();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }

  applyFix(id: string) {
    return this.act(id, () => invoke<SetupReport>("setup_apply_fix", { id }));
  }

  markDone(id: string, done: boolean) {
    return this.act(id, () => invoke<SetupReport>("setup_mark_done", { id, done }));
  }

  dismissGuide(dismissed: boolean) {
    return this.act("guide", () => invoke<SetupReport>("setup_dismiss_guide", { dismissed }));
  }
}

export const setup = new SetupStore();
