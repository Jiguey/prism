import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export const MEDIA_ID = "media";
export const MEDIA_PROGRESS_EVENT = "module:media:progress";
export const MEDIA_DONE_EVENT = "module:media:done";

export type MediaKind = "video" | "gif" | "image";
export type MediaMode = "resolution" | "filesize";
export type Compression = "low" | "medium" | "high";
export type ImageFormat = "keep" | "jpg" | "png" | "webp";
export type JobState = "running" | "done" | "failed" | "cancelled";

export interface MediaInfo {
  kind: "video" | "gif" | "image" | "audio" | "unknown";
  width: number;
  height: number;
  duration_secs: number;
  size_bytes: number;
  fps: number;
  codec: string;
  has_audio: boolean;
}

export interface MediaJob {
  input: string;
  output_dir: string | null;
  kind: MediaKind;
  mode: MediaMode;
  compression: Compression;
  size_px: number | null;
  target_mb: number | null;
  start_secs: number;
  end_secs: number;
  gif_fps: number | null;
  image_quality: number | null;
  image_format: ImageFormat | null;
}

export interface MediaJobStatus {
  id: string;
  input: string;
  output: string | null;
  kind: MediaKind;
  state: JobState;
  percent: number;
  input_bytes: number;
  output_bytes: number | null;
  error: string | null;
  started_at: number;
}

/** Dialog filters per tab. */
export const FILTERS: Record<MediaKind, { name: string; extensions: string[] }[]> = {
  video: [{ name: "Video", extensions: ["mp4", "mkv", "mov", "webm", "avi", "m4v", "mpg", "mpeg", "wmv", "flv", "ts", "gif"] }],
  gif: [{ name: "Video or GIF", extensions: ["gif", "mp4", "mkv", "mov", "webm", "avi", "m4v", "mpg", "mpeg", "wmv", "flv", "ts"] }],
  image: [{ name: "Image", extensions: ["jpg", "jpeg", "png", "webp", "bmp", "tif", "tiff", "avif", "heic", "heif", "jxl"] }],
};

export const COMPRESSION_HINT: Record<Compression, string> = {
  low: "Best quality, larger file",
  medium: "Balanced quality and file size",
  high: "Smallest file, visible quality loss",
};

export function formatBytes(n: number | null | undefined): string {
  if (n == null || !Number.isFinite(n)) return "—";
  if (n < 1024) return `${n} B`;
  const kb = n / 1024;
  if (kb < 1024) return `${kb.toFixed(kb < 10 ? 1 : 0)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb.toFixed(mb < 10 ? 1 : 0)} MB`;
  return `${(mb / 1024).toFixed(2)} GB`;
}

export function formatDuration(s: number): string {
  if (!Number.isFinite(s) || s <= 0) return "0 s";
  if (s < 60) return `${s.toFixed(1)} s`;
  const m = Math.floor(s / 60);
  const r = Math.round(s - m * 60);
  if (m < 60) return `${m}:${String(r).padStart(2, "0")} min`;
  const h = Math.floor(m / 60);
  return `${h}:${String(m - h * 60).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
}

export function basename(path: string): string {
  const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return i >= 0 ? path.slice(i + 1) : path;
}

export function dirname(path: string): string {
  const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return i > 0 ? path.slice(0, i) : "/";
}

/** "name · 1920×1080 · 12.4 s · 48 MB" */
export function describe(path: string, info: MediaInfo): string {
  const parts = [basename(path)];
  if (info.width && info.height) parts.push(`${info.width}×${info.height}`);
  if (info.duration_secs > 0) parts.push(formatDuration(info.duration_secs));
  parts.push(formatBytes(info.size_bytes));
  return parts.join(" · ");
}

/** "48 MB → 9.2 MB (−81%)" */
export function savings(j: MediaJobStatus): string {
  if (j.output_bytes == null) return formatBytes(j.input_bytes);
  const pct = j.input_bytes > 0 ? Math.round((1 - j.output_bytes / j.input_bytes) * 100) : 0;
  const sign = pct >= 0 ? "−" : "+";
  return `${formatBytes(j.input_bytes)} → ${formatBytes(j.output_bytes)} (${sign}${Math.abs(pct)}%)`;
}

class MediaStore {
  /** Session job list, oldest first (mirrors the backend). */
  jobs = $state<MediaJobStatus[]>([]);
  error = $state<string | null>(null);

  get running() {
    return this.jobs.filter((j) => j.state === "running");
  }

  byId(id: string) {
    return this.jobs.find((j) => j.id === id) ?? null;
  }

  probe(path: string) {
    return invoke<MediaInfo>("media_probe", { path });
  }

  async refresh() {
    try {
      this.jobs = await invoke<MediaJobStatus[]>("media_jobs");
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  async start(job: MediaJob): Promise<string> {
    this.error = null;
    const id = await invoke<string>("media_start", { job });
    await this.refresh();
    return id;
  }

  async cancel(id: string) {
    try {
      await invoke("media_cancel", { id });
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    }
  }

  private patch(id: string, fn: (j: MediaJobStatus) => MediaJobStatus) {
    const i = this.jobs.findIndex((j) => j.id === id);
    if (i >= 0) this.jobs[i] = fn(this.jobs[i]);
  }

  /** Follow progress/done events; returns the unsubscribe function. */
  subscribe(): () => void {
    const fns: UnlistenFn[] = [];
    let cancelled = false;
    const keep = (p: Promise<UnlistenFn>) =>
      p.then((fn) => {
        if (cancelled) fn();
        else fns.push(fn);
      });
    keep(
      listen<{ id: string; percent: number }>(MEDIA_PROGRESS_EVENT, (e) => {
        this.patch(e.payload.id, (j) => ({ ...j, percent: e.payload.percent }));
      }),
    );
    keep(
      listen<{ id: string; status: MediaJobStatus }>(MEDIA_DONE_EVENT, (e) => {
        if (this.byId(e.payload.id)) this.patch(e.payload.id, () => e.payload.status);
        else this.jobs = [...this.jobs, e.payload.status];
      }),
    );
    return () => {
      cancelled = true;
      for (const fn of fns) fn();
    };
  }
}

export const media = new MediaStore();
