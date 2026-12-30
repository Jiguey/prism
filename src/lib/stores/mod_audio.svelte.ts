import { invoke } from "@tauri-apps/api/core";

export const AUDIO_ID = "audio";

export interface AudioDevice {
  name: string;
  description: string;
  volume_percent: number;
  muted: boolean;
  default: boolean;
}

export interface AudioApp {
  id: number;
  name: string;
  icon: string | null;
  volume_percent: number;
  muted: boolean;
  sink: string;
}

/** Shape of `Audio::popover_state()` / `audio_state()`. */
export interface AudioState {
  outputs: AudioDevice[];
  apps: AudioApp[];
  inputs: AudioDevice[];
}

export type MuteKind = "output" | "app" | "input";

export const getAudioState = () => invoke<AudioState>("audio_state");
export const setOutputVolume = (name: string, percent: number) => invoke("audio_set_output_volume", { name, percent });
export const setAppVolume = (id: number, percent: number) => invoke("audio_set_app_volume", { id, percent });
export const setInputVolume = (name: string, percent: number) => invoke("audio_set_input_volume", { name, percent });
export const setMute = (kind: MuteKind, target: string, muted: boolean) =>
  invoke("audio_set_mute", { kind, target, muted });
export const setDefaultOutput = (name: string) => invoke("audio_set_default_output", { name });
export const toggleMicMute = () => invoke("audio_toggle_mic_mute");

/** Leading-edge throttle that always delivers the last value (trailing call). */
export function throttle<A extends unknown[]>(fn: (...a: A) => void, ms: number) {
  let last = 0;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let pending: A | null = null;
  return (...a: A) => {
    const now = Date.now();
    if (now - last >= ms) {
      last = now;
      fn(...a);
      return;
    }
    pending = a;
    if (!timer) {
      timer = setTimeout(() => {
        timer = null;
        last = Date.now();
        if (pending) fn(...pending);
        pending = null;
      }, ms - (now - last));
    }
  };
}
