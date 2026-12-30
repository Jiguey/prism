import type { Component } from "svelte";
import SysInfo from "./SysInfo.svelte";
import PortManager from "./PortManager.svelte";
import Notes from "./Notes.svelte";
import Alerts from "./Alerts.svelte";
import ClipboardTools from "./ClipboardTools.svelte";
import Cleaner from "./Cleaner.svelte";
import Updates from "./Updates.svelte";
import KeepAwake from "./KeepAwake.svelte";
import Pomodoro from "./Pomodoro.svelte";
import Processes from "./Processes.svelte";
import Network from "./Network.svelte";
import Disks from "./Disks.svelte";
import Audio from "./Audio.svelte";
import Shelf from "./Shelf.svelte";
import AiUsage from "./AiUsage.svelte";
import Power from "./Power.svelte";
import Controls from "./Controls.svelte";
import QuickToggles from "./QuickToggles.svelte";
import Desktops from "./Desktops.svelte";
import External from "./External.svelte";

/**
 * Maps a module manifest's `popover.component` key to the Svelte widget that
 * renders it inside the tray popover. Each widget receives `state` (the
 * module's `popover_state()` JSON) and an optional `onchange` callback to
 * request a refresh after an action, plus `moduleId` (the module's id).
 */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export const POPOVER_WIDGETS: Record<string, Component<any>> = {
  sysinfo: SysInfo,
  "keep-awake": KeepAwake,
  pomodoro: Pomodoro,
  "port-manager": PortManager,
  processes: Processes,
  network: Network,
  disks: Disks,
  audio: Audio,
  shelf: Shelf,
  "ai-usage": AiUsage,
  power: Power,
  controls: Controls,
  "quick-toggles": QuickToggles,
  desktops: Desktops,
  notes: Notes,
  alerts: Alerts,
  "clipboard-tools": ClipboardTools,
  cleaner: Cleaner,
  updates: Updates,
  // Third-party modules: rendered declaratively from their state JSON.
  external: External,
};
