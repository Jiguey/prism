import { invoke } from "@tauri-apps/api/core";
import { pendingChanges } from "./pendingChanges.svelte";
import { themeCopies } from "./themeCopies.svelte";

const ID = "panelOpacity";

export type PanelMode = "opaque" | "translucent" | "adaptive";

/** Panel outline: thickness in px, `#rrggbb` colour, 0-100 opacity. */
export type Border = { width: number; color: string; opacity: number };

/** The screen edge a panel sits on — and the element prefix Plasma looks
 * that panel's background up under, which is what lets the dock be
 * shaped without touching the taskbar. */
export type PanelEdge = "north" | "south" | "east" | "west";

/** A panel the shape controls can be pointed at, named as the user
 * thinks of it ("Dock" / "Taskbar"). */
export type EdgeColors = Partial<Record<PanelEdge, string>>;

export type PanelTarget = { edge: PanelEdge; label: string; is_dock: boolean };

/**
 * Taskbar/dock background mode + transparency (spec's PanelOpacity/
 * DockOpacity gap). KDE's own "Configure Panel" dropdown for this exists,
 * but was found locked on this system for reasons unrelated to Prism (see
 * kde.md) — exposed directly here instead, per request. Only Translucent
 * needs Prism's generated theme at all; Opaque/Adaptive go through
 * `set_panel_mode` and don't touch the active theme.
 *
 * Like windowOpacity but *not* debounced-live-apply: writing the
 * Translucent percentage regenerates a Plasma theme and activates it,
 * which needs a full shell restart to actually become visible (spec
 * §24.2 rule 1: never triggered automatically). So `setPendingMode`/
 * `setPendingPercent` only update local state — `flush()` (registered
 * with the global `pendingChanges` tracker, run when the floating Apply
 * button is clicked) is what actually writes it. A separate "Restart
 * desktop shell" click is still required to see it.
 */
/** Hard ceiling for the panel/dock corner radius (px); mirrors the backend. */
export const MAX_CORNER_RADIUS_PX = 30;

class PanelOpacityStore {
  mode = $state<PanelMode | null>(null);
  pendingMode = $state<PanelMode | null>(null);
  value = $state<number | null>(null);
  pending = $state<number | null>(null);
  /**
   * Independent Blur/Haze level (0-100, 100 = the theme's own original
   * shadow weight) — added 2026-08-27 after confirming live that even
   * with the mask/shadow scaling bugs fixed, Amethyst.Haze's panel still
   * reads as hazy at low opacity because its own layered-gradient design
   * (the theme's namesake) becomes visually dominant as the solid base
   * fades — not a bug, so exposed as its own control instead of forcing
   * it to track the main Transparency slider. See `kde::panel_theme`'s
   * `rewrite_opacity` doc comment on the Rust side for the full story.
   */
  blurValue = $state<number | null>(null);
  blurPending = $state<number | null>(null);
  /**
   * Corner radius and border, both in SVG user units (≈ px at 1×) and
   * both carved into the same visible 9-patch tiles — see
   * `kde::panel_theme`'s `Tile` doc comment on the Rust side. Not every
   * theme's tiles are in a shape Prism can reshape; `shapeSupported`
   * gates whether these controls are shown at all, checked fresh per
   * theme rather than baked into the static capability gaps table.
   */
  cornerRadiusValue = $state<number | null>(null);
  cornerRadiusPending = $state<number | null>(null);
  /** Separate transparency (0-100) for the ticked panels; `null` = they
   * follow the main Transparency slider. */
  edgeOpacityValue = $state<number | null>(null);
  edgeOpacityPending = $state<number | null>(null);
  /** Each panel's own background colour; a panel not listed follows the theme. */
  edgeColorsValue = $state<EdgeColors>({});
  edgeColorsPending = $state<EdgeColors>({});
  /** The theme's own colour; `null` when Prism can't recolour this theme. */
  baseColor = $state<string | null>(null);
  borderValue = $state<Border | null>(null);
  borderPending = $state<Border | null>(null);
  shapeSupported = $state(true);
  cornerRadiusMax = $state(0);
  borderMax = $state(0);
  /** Panels that can be shaped independently, and which of them the
   * shape is currently applied to. */
  shapeTargets = $state<PanelTarget[]>([]);
  appliedTo = $state<PanelEdge[]>([]);
  appliedToPending = $state<PanelEdge[]>([]);
  loading = $state(true);
  applying = $state(false);
  error = $state<string | null>(null);

  private sameBorder(a: Border | null, b: Border | null) {
    if (a === null || b === null) return a === b;
    return a.width === b.width && a.color === b.color && a.opacity === b.opacity;
  }

  private sameColors(a: EdgeColors, b: EdgeColors) {
    const keys = new Set([...Object.keys(a), ...Object.keys(b)]) as Set<PanelEdge>;
    return [...keys].every((k) => (a[k] ?? null) === (b[k] ?? null));
  }

  private sameEdges(a: PanelEdge[], b: PanelEdge[]) {
    return a.length === b.length && a.every((e) => b.includes(e));
  }

  /** Anything staged but not yet written — drives both the "Pending —
   * click Apply" hint and whether this store registers with the global
   * Apply button. */
  get dirty() {
    return (
      this.pendingMode !== this.mode ||
      this.pending !== this.value ||
      this.blurPending !== this.blurValue ||
      this.cornerRadiusPending !== this.cornerRadiusValue ||
      this.edgeOpacityPending !== this.edgeOpacityValue ||
      !this.sameBorder(this.borderPending, this.borderValue) ||
      !this.sameColors(this.edgeColorsPending, this.edgeColorsValue) ||
      !this.sameEdges(this.appliedToPending, this.appliedTo)
    );
  }

  private syncPending() {
    if (this.dirty) {
      pendingChanges.register(ID, () => this.flush());
    } else {
      pendingChanges.clear(ID);
    }
  }

  async load() {
    this.loading = true;
    this.error = null;
    try {
      const [mode, value, blurValue, cornerRadiusValue, borderValue, shapeInfo] = await Promise.all([
        invoke<PanelMode>("get_panel_mode"),
        invoke<number>("get_panel_opacity"),
        invoke<number>("get_panel_blur"),
        invoke<number>("get_panel_corner_radius"),
        invoke<Border>("get_panel_border"),
        invoke<{
          supported: boolean;
          max_radius: number;
          max_border: number;
          targets: PanelTarget[];
          applied_to: PanelEdge[];
          edge_opacity: number | null;
          edge_colors: { edge: PanelEdge; color: string }[];
          base_color: string | null;
        }>("panel_shape_info"),
      ]);
      this.mode = mode;
      this.pendingMode = mode;
      this.value = value;
      this.pending = value;
      this.blurValue = blurValue;
      this.blurPending = blurValue;
      this.cornerRadiusValue = cornerRadiusValue;
      this.cornerRadiusPending = Math.min(cornerRadiusValue, MAX_CORNER_RADIUS_PX);
      this.edgeOpacityValue = shapeInfo.edge_opacity;
      this.edgeOpacityPending = shapeInfo.edge_opacity;
      const colors: EdgeColors = {};
      for (const c of shapeInfo.edge_colors) colors[c.edge] = c.color;
      this.edgeColorsValue = colors;
      this.edgeColorsPending = { ...colors };
      this.baseColor = shapeInfo.base_color;
      this.borderValue = borderValue;
      this.borderPending = { ...borderValue };
      this.shapeSupported = shapeInfo.supported;
      this.cornerRadiusMax = Math.min(shapeInfo.max_radius, MAX_CORNER_RADIUS_PX);
      this.borderMax = shapeInfo.max_border;
      this.shapeTargets = shapeInfo.targets;
      // Nothing shaped yet: default to the Dock, which is what people
      // mean by "round the corners" — the taskbar is left alone until
      // it's ticked explicitly.
      const applied = shapeInfo.applied_to.length
        ? shapeInfo.applied_to
        : shapeInfo.targets.filter((t) => t.is_dock).map((t) => t.edge);
      this.appliedTo = applied;
      this.appliedToPending = [...applied];
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  setPendingMode(mode: PanelMode) {
    this.pendingMode = mode;
    this.syncPending();
  }

  setPendingPercent(percent: number) {
    this.pending = percent;
    this.syncPending();
  }

  setPendingBlur(percent: number) {
    this.blurPending = percent;
    this.syncPending();
  }

  setPendingCornerRadius(radius: number) {
    this.cornerRadiusPending = radius;
    this.syncPending();
  }

  /** `null` = follow the main Transparency; a number = the ticked panels'
   * own transparency. */
  setPendingEdgeOpacity(percent: number | null) {
    this.edgeOpacityPending = percent;
    this.syncPending();
  }

  /** `null` = follow the theme's colour. Setting one also switches the panel on. */
  setPendingEdgeColor(edge: PanelEdge, color: string | null) {
    const next = { ...this.edgeColorsPending };
    if (color === null) delete next[edge];
    else {
      next[edge] = color;
      if (!this.appliedToPending.includes(edge)) this.appliedToPending = [...this.appliedToPending, edge];
    }
    this.edgeColorsPending = next;
    this.syncPending();
  }

  toggleTarget(edge: PanelEdge) {
    this.appliedToPending = this.appliedToPending.includes(edge)
      ? this.appliedToPending.filter((e) => e !== edge)
      : [...this.appliedToPending, edge];
    this.syncPending();
  }

  setPendingBorder(patch: Partial<Border>) {
    this.borderPending = { ...(this.borderPending ?? { width: 0, color: "#ffffff", opacity: 60 }), ...patch };
    this.syncPending();
  }

  async flush() {
    const mode = this.pendingMode;
    const percent = this.pending;
    const blurPercent = this.blurPending;
    const cornerRadius = this.cornerRadiusPending;
    const border = this.borderPending;
    const edgeOpacity = this.edgeOpacityPending;
    const edgeColors = { ...this.edgeColorsPending };
    const edges = [...this.appliedToPending];
    pendingChanges.clear(ID);
    if (mode === null) return;
    this.applying = true;
    this.error = null;
    try {
      if (mode === "translucent") {
        // Order matters: each of these reads the *current on-disk*
        // values for the other two sliders to combine all three into
        // one write, so the last one to run "wins" any pending change
        // for the others that haven't landed yet — opacity first, then
        // blur, then corner radius, matches the order they appear in
        // the UI.
        await invoke("set_panel_opacity", { percent: percent ?? 50 });
        this.value = percent ?? 50;
        await invoke("set_panel_blur", { percent: blurPercent ?? 100 });
        this.blurValue = blurPercent ?? 100;
        if (this.shapeSupported) {
          await invoke("set_panel_corner_radius", { radius: cornerRadius ?? 0, edges });
          this.cornerRadiusValue = cornerRadius ?? 0;
          if (border) {
            await invoke("set_panel_border", { border, edges });
            this.borderValue = { ...border };
          }
          // Last, with the final edges: the writes above each preserve
          // the previously stored edge opacity, this one sets it.
          const effectiveEdgeOpacity = edges.length ? edgeOpacity : null;
          await invoke("set_panel_edge_opacity", { percent: effectiveEdgeOpacity, edges });
          this.edgeOpacityValue = effectiveEdgeOpacity;
          this.edgeOpacityPending = effectiveEdgeOpacity;
          // Colours last too, for the same reason.
          const colors = edges
            .filter((e) => edgeColors[e])
            .map((e) => ({ edge: e, color: edgeColors[e]! }));
          await invoke("set_panel_edge_colors", { colors, edges });
          const kept: EdgeColors = {};
          for (const c of colors) kept[c.edge] = c.color;
          this.edgeColorsValue = kept;
          this.edgeColorsPending = { ...kept };
          this.appliedTo = edges;
        }
      } else {
        await invoke("set_panel_mode", { mode });
      }
      this.mode = mode;
      await themeCopies.save();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.applying = false;
    }
  }

  async reset() {
    pendingChanges.clear(ID);
    this.applying = true;
    this.error = null;
    try {
      await invoke("reset_panel_opacity");
      this.mode = "adaptive";
      this.pendingMode = "adaptive";
      this.value = 0;
      this.pending = 0;
      this.blurValue = 100;
      this.blurPending = 100;
      this.cornerRadiusValue = 0;
      this.cornerRadiusPending = 0;
      this.edgeOpacityValue = null;
      this.edgeOpacityPending = null;
      this.edgeColorsValue = {};
      this.edgeColorsPending = {};
      const noBorder: Border = { width: 0, color: "#ffffff", opacity: 60 };
      this.borderValue = noBorder;
      this.borderPending = { ...noBorder };
      this.appliedTo = [];
      this.appliedToPending = [];
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.applying = false;
    }
  }
}

export const panelOpacity = new PanelOpacityStore();
