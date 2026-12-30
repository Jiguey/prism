//! Media: compress videos, GIFs and images locally with ffmpeg.
//!
//! Pure-UI module with on-demand work: every job is one or more `ffmpeg`
//! processes run on a worker thread. Progress is parsed from
//! `-progress pipe:1` and broadcast as `module:media:progress`; the final
//! [`JobStatus`] goes out as `module:media:done`. Children are kept in
//! [`CHILDREN`] so `media_cancel` can kill them and drop the partial output.
//! Nothing touches the network: ffmpeg only reads the chosen input and
//! writes `<stem>-compressed.<ext>` next to it (or into the chosen folder),
//! never overwriting an existing file.

use crate::modules::{Category, Module, ModuleCtx, ModuleManifest, Permission, Requirement};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "media",
    name: "Media",
    description: "Compress videos, GIFs and images locally with ffmpeg. Nothing leaves your machine.",
    category: Category::Tools,
    version: "0.1.0",
    background: false,
    requires: &[Requirement::Binary("ffmpeg"), Requirement::Binary("ffprobe")],
    permissions: &[
        Permission::FilesRead("files you choose"),
        Permission::FilesWrite("the output folder you choose (default: next to the original)"),
    ],
    touches: &[],
    popover: None,
    route: "media",
};

pub const EVENT_PROGRESS: &str = "module:media:progress";
pub const EVENT_DONE: &str = "module:media:done";

/// Minimum gap between two progress events for one job.
const PROGRESS_THROTTLE: Duration = Duration::from_millis(250);
/// Lines of ffmpeg stderr kept for the error message.
const STDERR_TAIL: usize = 20;
/// Jobs remembered for `media_jobs` (session only).
const MAX_JOBS: usize = 50;

const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "tif", "tiff", "avif", "heic", "heif", "jxl"];

// ── Types ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Default)]
pub struct MediaInfo {
    /// "video" | "gif" | "image" | "audio" | "unknown"
    pub kind: String,
    pub width: u32,
    pub height: u32,
    /// 0 for images.
    pub duration_secs: f64,
    pub size_bytes: u64,
    pub fps: f64,
    pub codec: String,
    pub has_audio: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Job {
    pub input: String,
    pub output_dir: Option<String>,
    /// "video" | "gif" | "image"
    pub kind: String,
    /// "resolution" | "filesize"
    pub mode: String,
    /// "low" | "medium" | "high"
    pub compression: String,
    /// Max width in px; aspect kept, even dimensions for video.
    pub size_px: Option<u32>,
    pub target_mb: Option<f64>,
    pub start_secs: f64,
    /// 0 = to the end.
    pub end_secs: f64,
    pub gif_fps: Option<u32>,
    /// 1–100.
    pub image_quality: Option<u32>,
    /// "keep" | "jpg" | "png" | "webp"
    pub image_format: Option<String>,
}

impl Default for Job {
    fn default() -> Self {
        Self {
            input: String::new(),
            output_dir: None,
            kind: "video".into(),
            mode: "resolution".into(),
            compression: "medium".into(),
            size_px: None,
            target_mb: None,
            start_secs: 0.0,
            end_secs: 0.0,
            gif_fps: None,
            image_quality: None,
            image_format: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct JobStatus {
    pub id: String,
    pub input: String,
    pub output: Option<String>,
    pub kind: String,
    /// "running" | "done" | "failed" | "cancelled"
    pub state: String,
    pub percent: f32,
    pub input_bytes: u64,
    pub output_bytes: Option<u64>,
    pub error: Option<String>,
    /// Unix seconds.
    pub started_at: u64,
}

// ── Shared state ────────────────────────────────────────────────────────

static JOBS: Lazy<Mutex<Vec<JobStatus>>> = Lazy::new(|| Mutex::new(Vec::new()));
static CHILDREN: Lazy<Mutex<HashMap<String, Child>>> = Lazy::new(|| Mutex::new(HashMap::new()));
static CTX: Lazy<Mutex<Option<ModuleCtx>>> = Lazy::new(|| Mutex::new(None));
static COUNTER: AtomicU64 = AtomicU64::new(1);

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn emit(event: &str, payload: Value) {
    if let Some(ctx) = CTX.lock().unwrap().as_ref() {
        (ctx.emit)(event, payload);
    }
}

fn with_job<R>(id: &str, f: impl FnOnce(&mut JobStatus) -> R) -> Option<R> {
    JOBS.lock().unwrap().iter_mut().find(|j| j.id == id).map(f)
}

fn job_state(id: &str) -> Option<String> {
    with_job(id, |j| j.state.clone())
}

// ── Probe ───────────────────────────────────────────────────────────────

fn ext_of(path: &str) -> String {
    Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn parse_rate(s: &str) -> f64 {
    let mut it = s.split('/');
    let num: f64 = it.next().and_then(|n| n.trim().parse().ok()).unwrap_or(0.0);
    let den: f64 = it.next().and_then(|n| n.trim().parse().ok()).unwrap_or(1.0);
    if den == 0.0 { 0.0 } else { num / den }
}

fn str_num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// Classify + extract from ffprobe's JSON. Split out so it is testable
/// without running ffprobe.
fn info_from_probe(path: &str, v: &Value, size_bytes: u64) -> MediaInfo {
    let ext = ext_of(path);
    let format = &v["format"];
    let format_name = format["format_name"].as_str().unwrap_or("");
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let video = streams.iter().find(|s| s["codec_type"] == "video");
    let has_audio = streams.iter().any(|s| s["codec_type"] == "audio");

    let mut info = MediaInfo { size_bytes, has_audio, ..Default::default() };
    info.duration_secs = str_num(&format["duration"]);

    let Some(vs) = video else {
        info.kind = if has_audio { "audio" } else { "unknown" }.into();
        return info;
    };
    info.width = str_num(&vs["width"]) as u32;
    info.height = str_num(&vs["height"]) as u32;
    info.codec = vs["codec_name"].as_str().unwrap_or("").to_string();
    let nb_frames = str_num(&vs["nb_frames"]);
    let mut fps = parse_rate(vs["avg_frame_rate"].as_str().unwrap_or("0/0"));
    if fps <= 0.0 {
        fps = parse_rate(vs["r_frame_rate"].as_str().unwrap_or("0/0"));
    }

    let is_image = IMAGE_EXTS.contains(&ext.as_str())
        || nb_frames == 1.0
        || format_name.contains("image2")
        || format_name.ends_with("_pipe");
    if ext == "gif" || format_name == "gif" {
        info.kind = "gif".into();
        info.fps = fps;
    } else if is_image {
        info.kind = "image".into();
        info.duration_secs = 0.0;
        info.fps = 0.0;
    } else {
        info.kind = "video".into();
        info.fps = fps;
    }
    info
}

pub fn probe(path: &str) -> Result<MediaInfo, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{path}: not a file"));
    }
    let out = crate::system::run(
        "ffprobe",
        &["-v", "error", "-print_format", "json", "-show_format", "-show_streams", path],
    )?;
    let v: Value = serde_json::from_str(&out).map_err(|e| format!("ffprobe output: {e}"))?;
    Ok(info_from_probe(path, &v, meta.len()))
}

// ── Mappings ────────────────────────────────────────────────────────────

pub fn crf_for(compression: &str) -> u32 {
    match compression {
        "low" => 23,
        "high" => 33,
        _ => 28,
    }
}

pub fn palette_colors(compression: &str) -> u32 {
    match compression {
        "low" => 256,
        "high" => 64,
        _ => 128,
    }
}

/// Video bitrate (kbit/s) to hit `target_mb` over `duration` seconds after
/// reserving 128 kbit/s for audio; never below 200 kbit/s.
pub fn video_bitrate_kbit(target_mb: f64, duration: f64) -> u64 {
    if duration <= 0.0 || target_mb <= 0.0 {
        return 200;
    }
    let total = target_mb * 8192.0 / duration;
    (total - 128.0).max(200.0).floor() as u64
}

/// Quality 1–100 → mjpeg `-q:v` 31–2 (lower is better).
pub fn jpg_q(quality: u32) -> u32 {
    let q = quality.clamp(1, 100);
    2 + ((100 - q) * 29 + 49) / 99
}

/// Duration of the trimmed region used for progress and bitrate.
pub fn effective_duration(full: f64, start: f64, end: f64) -> f64 {
    let start = start.max(0.0);
    let end = if end > 0.0 { end.min(full.max(end)) } else { full };
    let d = end - start;
    if d > 0.0 { d } else { (full - start).max(0.0) }
}

// ── Output naming ───────────────────────────────────────────────────────

/// `<stem>-compressed.<ext>` in `dir`, with -2, -3… appended when taken.
pub fn unique_output(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}-compressed.{ext}"));
    if !first.exists() {
        return first;
    }
    let mut n = 2;
    loop {
        let p = dir.join(format!("{stem}-compressed-{n}.{ext}"));
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

fn output_ext(job: &Job) -> String {
    match job.kind.as_str() {
        "video" => "mp4".into(),
        "gif" => "gif".into(),
        _ => {
            let fmt = job.image_format.as_deref().unwrap_or("keep");
            match fmt {
                "jpg" | "png" | "webp" => fmt.into(),
                _ => match ext_of(&job.input).as_str() {
                    "jpeg" => "jpg".into(),
                    "" => "png".into(),
                    e => e.to_string(),
                },
            }
        }
    }
}

fn output_path(job: &Job) -> Result<PathBuf, String> {
    let input = Path::new(&job.input);
    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("output");
    let dir = match job.output_dir.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => input.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(".")),
    };
    if !dir.is_dir() {
        return Err(format!("output folder does not exist: {}", dir.display()));
    }
    Ok(unique_output(&dir, stem, &output_ext(job)))
}

// ── Argument builders ───────────────────────────────────────────────────

fn trim_in(job: &Job) -> Vec<String> {
    let mut v = Vec::new();
    if job.start_secs > 0.0 {
        v.extend(["-ss".to_string(), format!("{:.3}", job.start_secs)]);
    }
    v
}

fn trim_out(job: &Job) -> Vec<String> {
    let mut v = Vec::new();
    if job.end_secs > 0.0 && job.end_secs > job.start_secs.max(0.0) {
        v.extend(["-t".to_string(), format!("{:.3}", job.end_secs - job.start_secs.max(0.0))]);
    }
    v
}

fn video_scale(job: &Job) -> Option<String> {
    job.size_px.filter(|w| *w > 0).map(|w| format!("scale='min(iw,{w})':-2"))
}

fn image_scale(job: &Job) -> Option<String> {
    job.size_px.filter(|w| *w > 0).map(|w| format!("scale='min(iw,{w})':-1"))
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// One or two ffmpeg invocations for a video → mp4 job. `passlog` is the
/// `-passlogfile` prefix used in filesize mode.
pub fn video_args(job: &Job, duration: f64, out: &Path, passlog: &Path) -> Vec<Vec<String>> {
    let out_s = out.to_string_lossy().to_string();
    let mut common = vec!["-y".to_string()];
    common.extend(trim_in(job));
    common.extend(["-i".to_string(), job.input.clone()]);
    common.extend(trim_out(job));
    if let Some(vf) = video_scale(job) {
        common.extend(["-vf".to_string(), vf]);
    }
    common.extend(s(&["-c:v", "libx264", "-preset", "medium", "-pix_fmt", "yuv420p"]));

    if job.mode == "filesize" {
        let kbit = video_bitrate_kbit(job.target_mb.unwrap_or(0.0), duration);
        let rate = format!("{kbit}k");
        let log = passlog.to_string_lossy().to_string();
        let mut p1 = common.clone();
        p1.extend(s(&["-b:v", &rate, "-pass", "1", "-passlogfile", &log, "-an", "-f", "null", "/dev/null"]));
        let mut p2 = common;
        p2.extend(s(&[
            "-b:v", &rate, "-pass", "2", "-passlogfile", &log, "-movflags", "+faststart", "-c:a", "aac",
            "-b:a", "128k", &out_s,
        ]));
        vec![p1, p2]
    } else {
        let crf = crf_for(&job.compression).to_string();
        let mut p = common;
        p.extend(s(&["-crf", &crf, "-movflags", "+faststart", "-c:a", "aac", "-b:a", "128k", &out_s]));
        vec![p]
    }
}

/// Two invocations for a GIF job: palettegen → paletteuse.
pub fn gif_args(job: &Job, out: &Path, palette: &Path) -> Vec<Vec<String>> {
    let fps = job.gif_fps.filter(|f| *f > 0).unwrap_or(12);
    let w = job.size_px.filter(|w| *w > 0);
    let mut chain = format!("fps={fps}");
    if let Some(w) = w {
        chain.push_str(&format!(",scale='min(iw,{w})':-1:flags=lanczos"));
    }
    let colors = palette_colors(&job.compression);
    let pal = palette.to_string_lossy().to_string();

    let mut p1 = vec!["-y".to_string()];
    p1.extend(trim_in(job));
    p1.extend(["-i".to_string(), job.input.clone()]);
    p1.extend(trim_out(job));
    p1.extend(["-vf".to_string(), format!("{chain},palettegen=max_colors={colors}:stats_mode=diff"), pal.clone()]);

    let mut p2 = vec!["-y".to_string()];
    p2.extend(trim_in(job));
    p2.extend(["-i".to_string(), job.input.clone(), "-i".to_string(), pal]);
    p2.extend(trim_out(job));
    p2.extend([
        "-lavfi".to_string(),
        format!("{chain} [x]; [x][1:v] paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle"),
        out.to_string_lossy().to_string(),
    ]);
    vec![p1, p2]
}

/// One invocation for an image job; codec options follow the output ext.
pub fn image_args(job: &Job, out: &Path) -> Vec<Vec<String>> {
    let quality = job.image_quality.unwrap_or(80).clamp(1, 100);
    let mut p = s(&["-y", "-i", &job.input]);
    if let Some(vf) = image_scale(job) {
        p.extend(["-vf".to_string(), vf]);
    }
    match ext_of(&out.to_string_lossy()).as_str() {
        "jpg" | "jpeg" => p.extend(s(&["-c:v", "mjpeg", "-q:v", &jpg_q(quality).to_string()])),
        "webp" => p.extend(s(&["-c:v", "libwebp", "-quality", &quality.to_string()])),
        "png" => p.extend(s(&["-c:v", "png", "-compression_level", "9"])),
        _ => {}
    }
    p.extend(s(&["-frames:v", "1", "-update", "1", &out.to_string_lossy()]));
    vec![p]
}

// ── Running ─────────────────────────────────────────────────────────────

struct Progress {
    id: String,
    last_emit: Instant,
}

impl Progress {
    fn set(&mut self, percent: f32, force: bool) {
        let p = percent.clamp(0.0, 100.0);
        let changed = with_job(&self.id, |j| {
            if j.state == "running" && p > j.percent {
                j.percent = p;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
        if changed && (force || self.last_emit.elapsed() >= PROGRESS_THROTTLE) {
            self.last_emit = Instant::now();
            emit(EVENT_PROGRESS, json!({ "id": self.id, "percent": p }));
        }
    }
}

/// Run one ffmpeg process, mapping its `out_time` over `duration` onto the
/// `lo..hi` percent range. Returns the stderr tail on failure.
fn run_step(prog: &mut Progress, args: &[String], duration: f64, lo: f32, hi: f32) -> Result<(), String> {
    if job_state(&prog.id).as_deref() == Some("cancelled") {
        return Err("cancelled".into());
    }
    let mut child = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "warning", "-nostdin", "-progress", "pipe:1", "-nostats"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    CHILDREN.lock().unwrap().insert(prog.id.clone(), child);

    let err_thread = std::thread::spawn(move || {
        let mut tail: std::collections::VecDeque<String> = std::collections::VecDeque::new();
        if let Some(e) = stderr {
            let mut text = String::new();
            let _ = BufReader::new(e).read_to_string(&mut text);
            for l in text.lines().filter(|l| !l.trim().is_empty()) {
                if tail.len() == STDERR_TAIL {
                    tail.pop_front();
                }
                tail.push_back(l.to_string());
            }
        }
        tail.into_iter().collect::<Vec<_>>().join("\n")
    });

    if let Some(out) = stdout {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let Some((k, v)) = line.split_once('=') else { continue };
            if (k == "out_time_us" || k == "out_time_ms") && duration > 0.0 {
                if let Ok(us) = v.trim().parse::<i64>() {
                    let frac = (us as f64 / 1_000_000.0 / duration).clamp(0.0, 1.0) as f32;
                    prog.set(lo + (hi - lo) * frac, false);
                }
            }
        }
    }

    let child = CHILDREN.lock().unwrap().remove(&prog.id);
    let status = match child {
        Some(mut c) => c.wait().map_err(|e| format!("ffmpeg: {e}"))?,
        None => return Err("ffmpeg process vanished".into()),
    };
    let tail = err_thread.join().unwrap_or_default();
    if job_state(&prog.id).as_deref() == Some("cancelled") {
        return Err("cancelled".into());
    }
    if !status.success() {
        return Err(if tail.is_empty() { format!("ffmpeg exited with {status}") } else { tail });
    }
    prog.set(hi, true);
    Ok(())
}

/// Remove `path` if it exists; errors are not interesting here.
fn remove_quiet(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// Run a whole job synchronously (steps in order), updating [`JOBS`].
fn run_job(id: &str, job: &Job) -> Result<PathBuf, String> {
    let info = probe(&job.input)?;
    let out = output_path(job)?;
    let duration = effective_duration(info.duration_secs, job.start_secs, job.end_secs);
    let tmp = std::env::temp_dir().join(format!("prism-media-{id}"));
    let mut prog = Progress { id: id.to_string(), last_emit: Instant::now() - PROGRESS_THROTTLE };

    let (steps, scratch): (Vec<Vec<String>>, Vec<PathBuf>) = match job.kind.as_str() {
        "video" => {
            if info.kind == "image" || info.kind == "audio" || info.kind == "unknown" {
                return Err(format!("{} is not a video", job.input));
            }
            let passlog = tmp.clone();
            let steps = video_args(job, duration, &out, &passlog);
            let scratch = vec![
                PathBuf::from(format!("{}-0.log", passlog.display())),
                PathBuf::from(format!("{}-0.log.mbtree", passlog.display())),
            ];
            (steps, scratch)
        }
        "gif" => {
            if info.kind == "audio" || info.kind == "unknown" {
                return Err(format!("{} has no picture", job.input));
            }
            let palette = tmp.with_extension("png");
            (gif_args(job, &out, &palette), vec![palette])
        }
        "image" => {
            if info.kind == "audio" || info.kind == "unknown" {
                return Err(format!("{} is not an image", job.input));
            }
            (image_args(job, &out), vec![])
        }
        other => return Err(format!("unknown job kind `{other}`")),
    };

    let n = steps.len() as f32;
    let mut result = Ok(());
    for (i, args) in steps.iter().enumerate() {
        let lo = 100.0 * i as f32 / n;
        let hi = 100.0 * (i as f32 + 1.0) / n;
        // Palette generation and the first x264 pass produce nothing the
        // user sees, so their share of the bar is smaller.
        let (lo, hi) = if n == 2.0 { if i == 0 { (0.0, 35.0) } else { (35.0, 100.0) } } else { (lo, hi) };
        result = run_step(&mut prog, args, if job.kind == "image" { 0.0 } else { duration }, lo, hi);
        if result.is_err() {
            break;
        }
    }
    for p in &scratch {
        remove_quiet(p);
    }
    match result {
        Ok(()) => {
            if !out.is_file() {
                return Err("ffmpeg finished but produced no output".into());
            }
            Ok(out)
        }
        Err(e) => {
            remove_quiet(&out);
            Err(e)
        }
    }
}

fn finish(id: &str, result: Result<PathBuf, String>) {
    let status = with_job(id, |j| {
        match result {
            Ok(out) => {
                j.output_bytes = std::fs::metadata(&out).map(|m| m.len()).ok();
                j.output = Some(out.to_string_lossy().to_string());
                j.percent = 100.0;
                j.state = "done".into();
            }
            Err(e) => {
                if j.state != "cancelled" {
                    j.state = "failed".into();
                    j.error = Some(e);
                }
            }
        }
        j.clone()
    });
    if let Some(st) = status {
        emit(EVENT_DONE, json!({ "id": id, "status": st }));
    }
}

fn start_job(job: Job) -> Result<String, String> {
    if job.input.trim().is_empty() {
        return Err("no input file".into());
    }
    let meta = std::fs::metadata(&job.input).map_err(|e| format!("{}: {e}", job.input))?;
    if !matches!(job.kind.as_str(), "video" | "gif" | "image") {
        return Err(format!("unknown job kind `{}`", job.kind));
    }
    let id = format!("{}-{}", now_secs(), COUNTER.fetch_add(1, Ordering::Relaxed));
    {
        let mut jobs = JOBS.lock().unwrap();
        jobs.push(JobStatus {
            id: id.clone(),
            input: job.input.clone(),
            output: None,
            kind: job.kind.clone(),
            state: "running".into(),
            percent: 0.0,
            input_bytes: meta.len(),
            output_bytes: None,
            error: None,
            started_at: now_secs(),
        });
        // Forget the oldest finished jobs; never drop a running one.
        while jobs.len() > MAX_JOBS {
            match jobs.iter().position(|j| j.state != "running") {
                Some(i) => {
                    jobs.remove(i);
                }
                None => break,
            }
        }
    }
    let tid = id.clone();
    std::thread::Builder::new()
        .name(format!("prism-media-{id}"))
        .spawn(move || {
            let r = run_job(&tid, &job);
            finish(&tid, r);
        })
        .map_err(|e| format!("spawn media worker: {e}"))?;
    Ok(id)
}

fn cancel_job(id: &str) -> Result<(), String> {
    let was_running = with_job(id, |j| {
        if j.state == "running" {
            j.state = "cancelled".into();
            true
        } else {
            false
        }
    })
    .ok_or("unknown job")?;
    if !was_running {
        return Err("job is not running".into());
    }
    if let Some(c) = CHILDREN.lock().unwrap().get_mut(id) {
        let _ = c.kill();
    }
    // The worker thread notices the state on exit, removes the partial
    // output and emits the done event.
    Ok(())
}

// ── Module ──────────────────────────────────────────────────────────────

#[derive(Default)]
pub struct Media;

impl Module for Media {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }

    fn start(&self, ctx: &ModuleCtx) -> Result<(), String> {
        *CTX.lock().unwrap() = Some(ctx.clone());
        Ok(())
    }

    fn stop(&self) {
        let ids: Vec<String> = JOBS.lock().unwrap().iter().filter(|j| j.state == "running").map(|j| j.id.clone()).collect();
        for id in ids {
            let _ = cancel_job(&id);
        }
    }
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command(async)]
pub fn media_probe(path: String) -> Result<MediaInfo, String> {
    probe(&path)
}

#[tauri::command]
pub fn media_start(job: Job) -> Result<String, String> {
    start_job(job)
}

#[tauri::command]
pub fn media_cancel(id: String) -> Result<(), String> {
    cancel_job(&id)
}

#[tauri::command]
pub fn media_jobs() -> Vec<JobStatus> {
    JOBS.lock().unwrap().clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(kind: &str, input: &str) -> Job {
        Job { kind: kind.into(), input: input.into(), size_px: Some(1280), ..Default::default() }
    }

    #[test]
    fn mappings() {
        assert_eq!(crf_for("low"), 23);
        assert_eq!(crf_for("medium"), 28);
        assert_eq!(crf_for("high"), 33);
        assert_eq!(crf_for("bogus"), 28);
        assert_eq!(palette_colors("low"), 256);
        assert_eq!(palette_colors("medium"), 128);
        assert_eq!(palette_colors("high"), 64);
        // 10 MB over 60 s = 1365 kbit/s total, minus audio.
        assert_eq!(video_bitrate_kbit(10.0, 60.0), 1237);
        // Floors at 200k.
        assert_eq!(video_bitrate_kbit(0.1, 600.0), 200);
        assert_eq!(video_bitrate_kbit(5.0, 0.0), 200);
        assert_eq!(jpg_q(100), 2);
        assert_eq!(jpg_q(1), 31);
        assert!(jpg_q(80) < jpg_q(50));
        assert_eq!(effective_duration(10.0, 0.0, 0.0), 10.0);
        assert_eq!(effective_duration(10.0, 2.0, 5.0), 3.0);
        assert_eq!(effective_duration(10.0, 2.0, 0.0), 8.0);
        assert_eq!(effective_duration(10.0, 5.0, 2.0), 5.0);
    }

    #[test]
    fn output_name_is_unique() {
        let dir = std::env::temp_dir().join(format!("prism-media-test-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = unique_output(&dir, "clip", "mp4");
        assert_eq!(a.file_name().unwrap(), "clip-compressed.mp4");
        std::fs::write(&a, b"x").unwrap();
        let b = unique_output(&dir, "clip", "mp4");
        assert_eq!(b.file_name().unwrap(), "clip-compressed-2.mp4");
        std::fs::write(&b, b"x").unwrap();
        let c = unique_output(&dir, "clip", "mp4");
        assert_eq!(c.file_name().unwrap(), "clip-compressed-3.mp4");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn output_ext_follows_kind_and_format() {
        assert_eq!(output_ext(&job("video", "/x/a.mkv")), "mp4");
        assert_eq!(output_ext(&job("gif", "/x/a.mp4")), "gif");
        assert_eq!(output_ext(&job("image", "/x/a.JPEG")), "jpg");
        assert_eq!(output_ext(&job("image", "/x/a.png")), "png");
        let mut j = job("image", "/x/a.png");
        j.image_format = Some("webp".into());
        assert_eq!(output_ext(&j), "webp");
    }

    #[test]
    fn video_arguments() {
        let mut j = job("video", "/x/in.mkv");
        j.start_secs = 1.5;
        j.end_secs = 4.0;
        let steps = video_args(&j, 2.5, Path::new("/x/out.mp4"), Path::new("/tmp/log"));
        assert_eq!(steps.len(), 1);
        let a = steps[0].join(" ");
        assert!(a.starts_with("-y -ss 1.500 -i /x/in.mkv -t 2.500 -vf scale='min(iw,1280)':-2 -c:v libx264"));
        assert!(a.contains("-crf 28"));
        assert!(a.contains("-movflags +faststart -c:a aac -b:a 128k /x/out.mp4"));

        j.mode = "filesize".into();
        j.target_mb = Some(1.0);
        let steps = video_args(&j, 2.5, Path::new("/x/out.mp4"), Path::new("/tmp/log"));
        assert_eq!(steps.len(), 2);
        let kbit = video_bitrate_kbit(1.0, 2.5);
        assert!(steps[0].join(" ").contains(&format!("-b:v {kbit}k -pass 1 -passlogfile /tmp/log -an -f null /dev/null")));
        assert!(steps[1].join(" ").contains(&format!("-b:v {kbit}k -pass 2 -passlogfile /tmp/log")));
        assert!(!steps[0].join(" ").contains("-crf"));
    }

    #[test]
    fn gif_arguments() {
        let mut j = job("gif", "/x/in.mp4");
        j.gif_fps = Some(10);
        j.compression = "high".into();
        let steps = gif_args(&j, Path::new("/x/out.gif"), Path::new("/tmp/pal.png"));
        assert_eq!(steps.len(), 2);
        let p1 = steps[0].join(" ");
        assert!(p1.contains("-vf fps=10,scale='min(iw,1280)':-1:flags=lanczos,palettegen=max_colors=64"));
        assert!(p1.ends_with("/tmp/pal.png"));
        let p2 = steps[1].join(" ");
        assert!(p2.contains("-i /x/in.mp4 -i /tmp/pal.png"));
        assert!(p2.contains("paletteuse"));
        assert!(p2.ends_with("/x/out.gif"));
        // Default fps.
        j.gif_fps = None;
        assert!(gif_args(&j, Path::new("/x/o.gif"), Path::new("/tmp/p.png"))[0].join(" ").contains("fps=12,"));
    }

    #[test]
    fn image_arguments() {
        let mut j = job("image", "/x/in.png");
        j.image_quality = Some(90);
        let a = image_args(&j, Path::new("/x/out.jpg"))[0].join(" ");
        assert!(a.contains("-vf scale='min(iw,1280)':-1"));
        assert!(a.contains(&format!("-c:v mjpeg -q:v {}", jpg_q(90))));
        let a = image_args(&j, Path::new("/x/out.webp"))[0].join(" ");
        assert!(a.contains("-c:v libwebp -quality 90"));
        let a = image_args(&j, Path::new("/x/out.png"))[0].join(" ");
        assert!(a.contains("-c:v png -compression_level 9"));
        assert!(a.ends_with("-frames:v 1 -update 1 /x/out.png"));
    }

    #[test]
    fn classifies_probe_json() {
        let video = json!({
            "format": { "format_name": "mov,mp4,m4a,3gp,3g2,mj2", "duration": "12.4" },
            "streams": [
                { "codec_type": "video", "codec_name": "h264", "width": 1920, "height": 1080, "r_frame_rate": "30000/1001", "avg_frame_rate": "30000/1001", "nb_frames": "372" },
                { "codec_type": "audio", "codec_name": "aac" }
            ]
        });
        let i = info_from_probe("/x/a.mp4", &video, 10);
        assert_eq!(i.kind, "video");
        assert_eq!((i.width, i.height), (1920, 1080));
        assert!(i.has_audio);
        assert!((i.fps - 29.97).abs() < 0.01);
        assert!((i.duration_secs - 12.4).abs() < 1e-9);

        let png = json!({
            "format": { "format_name": "png_pipe" },
            "streams": [{ "codec_type": "video", "codec_name": "png", "width": 64, "height": 32, "r_frame_rate": "25/1" }]
        });
        let i = info_from_probe("/x/a.png", &png, 5);
        assert_eq!(i.kind, "image");
        assert_eq!(i.duration_secs, 0.0);
        assert_eq!(i.fps, 0.0);

        let gif = json!({
            "format": { "format_name": "gif", "duration": "2.0" },
            "streams": [{ "codec_type": "video", "codec_name": "gif", "width": 10, "height": 10, "avg_frame_rate": "10/1" }]
        });
        assert_eq!(info_from_probe("/x/a.gif", &gif, 1).kind, "gif");

        let audio = json!({ "format": { "format_name": "mp3" }, "streams": [{ "codec_type": "audio" }] });
        assert_eq!(info_from_probe("/x/a.mp3", &audio, 1).kind, "audio");
        assert_eq!(info_from_probe("/x/a", &json!({}), 1).kind, "unknown");
    }

    /// Real ffmpeg: a 1-second test clip → mp4 and → gif, synchronously
    /// through `run_job`, checking the output exists and the bar hit 100.
    #[test]
    fn real_ffmpeg_roundtrip() {
        if !crate::modules::which("ffmpeg") || !crate::modules::which("ffprobe") {
            eprintln!("ffmpeg/ffprobe not installed; skipping");
            return;
        }
        let dir = std::env::temp_dir().join(format!("prism-media-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("in.mp4");
        let st = Command::new("ffmpeg")
            .args(["-y", "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=1:size=64x64:rate=10"])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=1", "-pix_fmt", "yuv420p", "-c:v", "libx264", "-c:a", "aac", "-shortest"])
            .arg(&input)
            .status()
            .unwrap();
        assert!(st.success(), "could not generate test input");

        let info = probe(input.to_str().unwrap()).unwrap();
        assert_eq!(info.kind, "video");
        assert_eq!((info.width, info.height), (64, 64));
        assert!(info.has_audio);
        assert!((info.duration_secs - 1.0).abs() < 0.2, "duration {}", info.duration_secs);

        let run = |j: Job| -> JobStatus {
            let id = start_job(j).unwrap();
            // Wait for the worker (bounded).
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                let st = with_job(&id, |j| j.clone()).unwrap();
                if st.state != "running" {
                    return st;
                }
                assert!(Instant::now() < deadline, "job timed out");
                std::thread::sleep(Duration::from_millis(50));
            }
        };

        // video → mp4 (crf mode)
        let mut j = job("video", input.to_str().unwrap());
        j.output_dir = Some(dir.to_string_lossy().to_string());
        j.size_px = Some(32);
        let st = run(j.clone());
        assert_eq!(st.state, "done", "error: {:?}", st.error);
        assert_eq!(st.percent, 100.0);
        let out = PathBuf::from(st.output.clone().unwrap());
        assert_eq!(out.file_name().unwrap(), "in-compressed.mp4");
        assert!(out.is_file());
        assert!(st.output_bytes.unwrap() > 0);
        let oi = probe(out.to_str().unwrap()).unwrap();
        assert_eq!((oi.width, oi.height), (32, 32));

        // video → mp4 (filesize mode, two-pass); second run → "-2" suffix
        j.mode = "filesize".into();
        j.target_mb = Some(0.5);
        let st = run(j.clone());
        assert_eq!(st.state, "done", "error: {:?}", st.error);
        assert_eq!(st.percent, 100.0);
        assert!(st.output.unwrap().ends_with("in-compressed-2.mp4"));
        assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains(".log")));

        // video → gif (palette two-pass), trimmed
        let mut g = job("gif", input.to_str().unwrap());
        g.output_dir = Some(dir.to_string_lossy().to_string());
        g.gif_fps = Some(5);
        g.size_px = Some(32);
        g.start_secs = 0.2;
        g.end_secs = 0.8;
        let st = run(g);
        assert_eq!(st.state, "done", "error: {:?}", st.error);
        assert_eq!(st.percent, 100.0);
        let out = PathBuf::from(st.output.unwrap());
        assert_eq!(out.file_name().unwrap(), "in-compressed.gif");
        assert!(out.is_file());
        assert_eq!(probe(out.to_str().unwrap()).unwrap().kind, "gif");

        // image: a frame as png → jpg
        let png = dir.join("frame.png");
        let st_png = Command::new("ffmpeg")
            .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(&input)
            .args(["-frames:v", "1", "-update", "1"])
            .arg(&png)
            .status()
            .unwrap();
        assert!(st_png.success());
        let mut im = job("image", png.to_str().unwrap());
        im.output_dir = Some(dir.to_string_lossy().to_string());
        im.image_format = Some("jpg".into());
        im.image_quality = Some(70);
        let st = run(im);
        assert_eq!(st.state, "done", "error: {:?}", st.error);
        assert_eq!(st.percent, 100.0);
        let out = PathBuf::from(st.output.unwrap());
        assert_eq!(out.file_name().unwrap(), "frame-compressed.jpg");
        assert_eq!(probe(out.to_str().unwrap()).unwrap().kind, "image");

        // failure path: nonexistent input is rejected before a job exists
        assert!(start_job(job("video", "/nonexistent/clip.mp4")).is_err());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Real ffmpeg: cancelling a running job kills it and removes the
    /// partial output.
    #[test]
    fn real_ffmpeg_cancel() {
        if !crate::modules::which("ffmpeg") || !crate::modules::which("ffprobe") {
            eprintln!("ffmpeg/ffprobe not installed; skipping");
            return;
        }
        let dir = std::env::temp_dir().join(format!("prism-media-cancel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("long.mp4");
        // Cheap to generate (ultrafast), slow enough to re-encode at medium.
        let st = Command::new("ffmpeg")
            .args(["-y", "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=180:size=640x480:rate=30"])
            .args(["-pix_fmt", "yuv420p", "-c:v", "libx264", "-preset", "ultrafast"])
            .arg(&input)
            .status()
            .unwrap();
        assert!(st.success());

        let mut j = job("video", input.to_str().unwrap());
        j.output_dir = Some(dir.to_string_lossy().to_string());
        j.compression = "low".into();
        let id = start_job(j).unwrap();
        // Wait until ffmpeg is actually running and has reported progress.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let st = with_job(&id, |j| j.clone()).unwrap();
            if st.state != "running" {
                panic!("finished before cancel: {:?}", st);
            }
            if st.percent > 0.0 && st.percent < 90.0 && CHILDREN.lock().unwrap().contains_key(&id) {
                break;
            }
            assert!(Instant::now() < deadline, "no progress");
            std::thread::sleep(Duration::from_millis(20));
        }
        cancel_job(&id).unwrap();
        assert!(cancel_job(&id).is_err(), "second cancel is rejected");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if !CHILDREN.lock().unwrap().contains_key(&id) {
                break;
            }
            assert!(Instant::now() < deadline, "child not reaped");
            std::thread::sleep(Duration::from_millis(20));
        }
        // Give the worker a moment to clean up after reaping.
        std::thread::sleep(Duration::from_millis(200));
        let st = with_job(&id, |j| j.clone()).unwrap();
        assert_eq!(st.state, "cancelled");
        assert!(st.output.is_none());
        assert!(!dir.join("long-compressed.mp4").exists(), "partial output must be removed");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
