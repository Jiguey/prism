import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { SoundEvent } from "$lib/types/sounds";

class SoundEventsStore {
  value = $state<SoundEvent[] | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);
  /** id of the event currently playing, for a "now playing" highlight. */
  playingId = $state<string | null>(null);
  /** id of the event currently being replaced/reset, for a busy state. */
  busyId = $state<string | null>(null);

  async load() {
    this.loading = true;
    this.error = null;
    try {
      this.value = await invoke<SoundEvent[]>("list_sound_events");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loading = false;
    }
  }

  /** Plays an event's sound — the backend stops whatever was already
   * playing first, so only one is ever audible at a time. */
  async play(event: SoundEvent) {
    if (!event.available) return;
    this.error = null;
    this.playingId = event.id;
    try {
      await invoke("play_sound_event", { eventId: event.id });
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
      this.playingId = null;
      return;
    }
    // No "finished playing" signal from the backend (canberra-gtk-play
    // exits on its own) — clear the highlight after a duration generous
    // enough for these short event sounds, unless already superseded.
    setTimeout(() => {
      if (this.playingId === event.id) this.playingId = null;
    }, 2500);
  }

  async replace(event: SoundEvent) {
    const sourcePath = await open({
      title: `Choose a replacement sound for ${event.label}`,
      filters: [{ name: "Audio", extensions: ["oga", "ogg", "wav", "mp3"] }],
      multiple: false,
      directory: false,
    });
    if (!sourcePath) return;

    this.busyId = event.id;
    this.error = null;
    try {
      await invoke("override_sound_event", { eventId: event.id, sourcePath });
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }

  async reset(event: SoundEvent) {
    this.busyId = event.id;
    this.error = null;
    try {
      await invoke("reset_sound_event", { eventId: event.id });
      await this.load();
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.busyId = null;
    }
  }
}

export const soundEvents = new SoundEventsStore();
