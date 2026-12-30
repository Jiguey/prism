//! Volume mixer + microphone mute, driven entirely through `pactl
//! --format=json` (PipeWire's PulseAudio shim). No background worker: the
//! popover re-polls `popover_state()` which shells out on demand.

use crate::modules::{Category, Module, ModuleCtx, ModuleManifest, Permission, PopoverWidget, Requirement};
use crate::system;
use serde::Serialize;
use serde_json::Value;

pub static MANIFEST: ModuleManifest = ModuleManifest {
    id: "audio",
    name: "Volume",
    description: "Per-app volume sliders, output switching and a one-click microphone mute.",
    category: Category::Sound,
    version: "0.1.0",
    background: false,
    requires: &[Requirement::Binary("pactl")],
    permissions: &[Permission::SessionDBus("PipeWire/PulseAudio via pactl")],
    touches: &[],
    popover: Some(PopoverWidget { tab: Category::Sound, component: "audio" }),
    route: "audio",
};

#[derive(Default)]
pub struct Audio;

impl Module for Audio {
    fn manifest(&self) -> &'static ModuleManifest {
        &MANIFEST
    }
    fn start(&self, _ctx: &ModuleCtx) -> Result<(), String> {
        Ok(())
    }
    fn stop(&self) {}
    fn popover_state(&self) -> Value {
        serde_json::to_value(read_state().unwrap_or_default()).unwrap_or(Value::Null)
    }
}

// ── Types ───────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct Device {
    pub name: String,
    pub description: String,
    pub volume_percent: u32,
    pub muted: bool,
    pub default: bool,
}

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct App {
    /// Sink-input index.
    pub id: u32,
    pub name: String,
    pub icon: Option<String>,
    pub volume_percent: u32,
    pub muted: bool,
    /// Name of the sink this stream plays to.
    pub sink: String,
}

#[derive(Debug, Serialize, Clone, Default, PartialEq)]
pub struct State {
    pub outputs: Vec<Device>,
    pub apps: Vec<App>,
    pub inputs: Vec<Device>,
}

// ── Parsing (pure) ──────────────────────────────────────────────────────

/// Average of the channels' `value_percent` ("42%" -> 42).
pub fn avg_percent(volume: &Value) -> u32 {
    let Some(map) = volume.as_object() else { return 0 };
    let vals: Vec<f64> = map
        .values()
        .filter_map(|c| c.get("value_percent")?.as_str()?.trim().trim_end_matches('%').trim().parse().ok())
        .collect();
    if vals.is_empty() {
        return 0;
    }
    (vals.iter().sum::<f64>() / vals.len() as f64).round() as u32
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn is_monitor(v: &Value) -> bool {
    s(v, "name").ends_with(".monitor")
        || v.pointer("/properties/device.class").and_then(Value::as_str) == Some("monitor")
}

fn parse_devices(json: &str, default: &str, skip_monitors: bool) -> Vec<Device> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(json) else { return vec![] };
    items
        .iter()
        .filter(|d| !(skip_monitors && is_monitor(d)))
        .map(|d| {
            let name = s(d, "name").to_string();
            let desc = s(d, "description");
            Device {
                description: if desc.is_empty() { name.clone() } else { desc.to_string() },
                volume_percent: avg_percent(d.get("volume").unwrap_or(&Value::Null)),
                muted: d.get("mute").and_then(Value::as_bool).unwrap_or(false),
                default: name == default,
                name,
            }
        })
        .collect()
}

pub fn parse_sinks(json: &str, default: &str) -> Vec<Device> {
    parse_devices(json, default, false)
}

/// Capture devices, monitors excluded.
pub fn parse_sources(json: &str, default: &str) -> Vec<Device> {
    parse_devices(json, default, true)
}

/// `sinks_json` is used to resolve each stream's sink index to a name.
pub fn parse_sink_inputs(json: &str, sinks_json: &str) -> Vec<App> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(json) else { return vec![] };
    let sinks: Vec<Value> = serde_json::from_str(sinks_json).unwrap_or_default();
    items
        .iter()
        .filter_map(|i| {
            let id = i.get("index")?.as_u64()? as u32;
            let p = |k: &str| i.pointer(&format!("/properties/{k}")).and_then(Value::as_str).filter(|x| !x.is_empty());
            let name = p("application.name").or_else(|| p("media.name")).unwrap_or("Unknown").to_string();
            let sink_idx = i.get("sink").and_then(Value::as_u64);
            let sink = sinks
                .iter()
                .find(|d| d.get("index").and_then(Value::as_u64) == sink_idx)
                .map(|d| s(d, "name").to_string())
                .unwrap_or_default();
            Some(App {
                id,
                name,
                icon: p("application.icon_name").map(String::from),
                volume_percent: avg_percent(i.get("volume").unwrap_or(&Value::Null)),
                muted: i.get("mute").and_then(Value::as_bool).unwrap_or(false),
                sink,
            })
        })
        .collect()
}

// ── Arg construction (pure) ─────────────────────────────────────────────

pub fn clamp_percent(p: i64) -> u32 {
    p.clamp(0, 150) as u32
}

pub fn volume_args(subcmd: &str, target: &str, percent: i64) -> Vec<String> {
    vec![subcmd.into(), target.into(), format!("{}%", clamp_percent(percent))]
}

pub fn mute_args(kind: &str, target: &str, muted: bool) -> Result<Vec<String>, String> {
    let sub = match kind {
        "output" => "set-sink-mute",
        "app" => "set-sink-input-mute",
        "input" => "set-source-mute",
        other => return Err(format!("unknown mute kind '{other}'")),
    };
    Ok(vec![sub.into(), target.into(), if muted { "1" } else { "0" }.into()])
}

// ── pactl ───────────────────────────────────────────────────────────────

fn pactl(args: &[String]) -> Result<String, String> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    system::run("pactl", &refs)
}

fn default_names() -> (String, String) {
    let v: Value = system::run("pactl", &["--format=json", "info"])
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    (s(&v, "default_sink_name").to_string(), s(&v, "default_source_name").to_string())
}

fn read_state() -> Result<State, String> {
    let sinks = system::run("pactl", &["--format=json", "list", "sinks"])?;
    let inputs = system::run("pactl", &["--format=json", "list", "sink-inputs"]).unwrap_or_default();
    let sources = system::run("pactl", &["--format=json", "list", "sources"]).unwrap_or_default();
    let (dsink, dsource) = default_names();
    Ok(State {
        outputs: parse_sinks(&sinks, &dsink),
        apps: parse_sink_inputs(&inputs, &sinks),
        inputs: parse_sources(&sources, &dsource),
    })
}

// ── Commands ────────────────────────────────────────────────────────────

#[tauri::command]
pub fn audio_state() -> Result<State, String> {
    read_state()
}

#[tauri::command]
pub fn audio_set_output_volume(name: String, percent: i64) -> Result<(), String> {
    pactl(&volume_args("set-sink-volume", &name, percent)).map(|_| ())
}

#[tauri::command]
pub fn audio_set_app_volume(id: u32, percent: i64) -> Result<(), String> {
    pactl(&volume_args("set-sink-input-volume", &id.to_string(), percent)).map(|_| ())
}

#[tauri::command]
pub fn audio_set_input_volume(name: String, percent: i64) -> Result<(), String> {
    pactl(&volume_args("set-source-volume", &name, percent)).map(|_| ())
}

#[tauri::command]
pub fn audio_set_mute(kind: String, target: String, muted: bool) -> Result<(), String> {
    pactl(&mute_args(&kind, &target, muted)?).map(|_| ())
}

#[tauri::command]
pub fn audio_set_default_output(name: String) -> Result<(), String> {
    pactl(&["set-default-sink".into(), name.clone()])?;
    let inputs = system::run("pactl", &["--format=json", "list", "sink-inputs"]).unwrap_or_default();
    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&inputs) {
        for id in items.iter().filter_map(|i| i.get("index").and_then(Value::as_u64)) {
            // Some streams refuse to move; that must not fail the switch.
            let _ = pactl(&["move-sink-input".into(), id.to_string(), name.clone()]);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn audio_toggle_mic_mute() -> Result<(), String> {
    let (_, source) = default_names();
    if source.is_empty() {
        return Err("No default microphone".into());
    }
    pactl(&["set-source-mute".into(), source, "toggle".into()]).map(|_| ())
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const SINKS: &str = r#"[
      {"index":51,"name":"alsa_output.pci.analog","description":"Built-in Audio","mute":false,
       "volume":{"front-left":{"value":65536,"value_percent":"100%"},"front-right":{"value":58000,"value_percent":"89%"}},
       "properties":{"device.class":"sound"}},
      {"index":60,"name":"sink-sunshine-stereo","description":"Sunshine","mute":true,
       "volume":{"front-left":{"value":32768,"value_percent":"50%"}},"properties":{}}]"#;
    const INPUTS: &str = r#"[
      {"index":123,"sink":60,"mute":false,
       "volume":{"front-left":{"value_percent":"75%"},"front-right":{"value_percent":"75%"}},
       "properties":{"application.name":"Firefox","media.name":"Playback","application.icon_name":"firefox"}},
      {"index":124,"sink":51,"mute":true,"volume":{"mono":{"value_percent":"120%"}},
       "properties":{"media.name":"Track 1"}}]"#;
    const SOURCES: &str = r#"[
      {"index":51,"name":"alsa_output.pci.analog.monitor","description":"Monitor of Built-in","mute":false,
       "volume":{"front-left":{"value_percent":"100%"}},"properties":{"device.class":"monitor"}},
      {"index":52,"name":"alsa_input.pci.mic","description":"Mic","mute":true,
       "volume":{"front-left":{"value_percent":"40%"}},"properties":{"device.class":"sound"}},
      {"index":53,"name":"weird","description":"X","mute":false,"volume":{},"properties":{"device.class":"monitor"}}]"#;

    #[test]
    fn averages_percent() {
        let v: Value = serde_json::from_str(r#"{"a":{"value_percent":"100%"},"b":{"value_percent":"89%"}}"#).unwrap();
        assert_eq!(avg_percent(&v), 95);
        assert_eq!(avg_percent(&Value::Null), 0);
        assert_eq!(avg_percent(&serde_json::json!({})), 0);
    }

    #[test]
    fn parses_sinks() {
        let o = parse_sinks(SINKS, "sink-sunshine-stereo");
        assert_eq!(o.len(), 2);
        assert_eq!(o[0].volume_percent, 95);
        assert!(!o[0].default);
        assert!(o[1].default && o[1].muted);
    }

    #[test]
    fn parses_sink_inputs() {
        let a = parse_sink_inputs(INPUTS, SINKS);
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].name, "Firefox");
        assert_eq!(a[0].icon.as_deref(), Some("firefox"));
        assert_eq!(a[0].sink, "sink-sunshine-stereo");
        assert_eq!(a[1].name, "Track 1");
        assert_eq!(a[1].volume_percent, 120);
        assert!(a[1].muted);
        assert!(parse_sink_inputs("[]", SINKS).is_empty());
        assert!(parse_sink_inputs("garbage", SINKS).is_empty());
    }

    #[test]
    fn excludes_monitors() {
        let i = parse_sources(SOURCES, "alsa_input.pci.mic");
        assert_eq!(i.len(), 1);
        assert_eq!(i[0].name, "alsa_input.pci.mic");
        assert!(i[0].default && i[0].muted);
    }

    #[test]
    fn builds_args() {
        assert_eq!(volume_args("set-sink-volume", "x", 200), ["set-sink-volume", "x", "150%"]);
        assert_eq!(volume_args("set-sink-input-volume", "7", -5), ["set-sink-input-volume", "7", "0%"]);
        assert_eq!(mute_args("app", "7", true).unwrap(), ["set-sink-input-mute", "7", "1"]);
        assert_eq!(mute_args("output", "s", false).unwrap(), ["set-sink-mute", "s", "0"]);
        assert_eq!(mute_args("input", "m", true).unwrap(), ["set-source-mute", "m", "1"]);
        assert!(mute_args("bogus", "m", true).is_err());
    }

    /// Read-only: prints the live state.
    #[test]
    #[ignore]
    fn live_state() {
        println!("{:#?}", read_state());
    }
}
