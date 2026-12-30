//! Cross-file consistency checks. Prism wires every module through several
//! places by hand (manifest, command registration, popover registry, page,
//! tab layout). A typo in any of them fails silently at runtime — a missing
//! command only errors when someone clicks the button — so these tests read
//! the sources and fail the build instead. Nothing here touches the system.

use prism_lib::modules::builtin_modules;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn walk(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if ["node_modules", "target", ".svelte-kit", "build", "gen", ".git", "releases"].contains(&name.as_str()) {
                continue;
            }
            walk(&p, exts, out);
        } else if p.extension().and_then(|x| x.to_str()).map(|x| exts.contains(&x)).unwrap_or(false) {
            out.push(p);
        }
    }
}

fn files(sub: &str, exts: &[&str]) -> Vec<PathBuf> {
    let mut v = Vec::new();
    walk(&root().join(sub), exts, &mut v);
    v.sort();
    v
}

/// Names declared with `#[tauri::command]` anywhere under src-tauri/src.
fn declared_commands() -> BTreeMap<String, String> {
    let re = Regex::new(r"#\[tauri::command(?:\([^)]*\))?\]\s*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)").unwrap();
    let mut out = BTreeMap::new();
    for f in files("src-tauri/src", &["rs"]) {
        let text = fs::read_to_string(&f).unwrap();
        for c in re.captures_iter(&text) {
            out.insert(c[1].to_string(), f.strip_prefix(root()).unwrap().display().to_string());
        }
    }
    out
}

/// Last path segment of every entry in `generate_handler![ ... ]`.
fn registered_commands() -> BTreeSet<String> {
    let text = fs::read_to_string(root().join("src-tauri/src/lib.rs")).unwrap();
    let start = text.find("generate_handler![").expect("generate_handler! not found") + "generate_handler![".len();
    let end = start + text[start..].find(']').expect("unterminated generate_handler!");
    text[start..end]
        .split(',')
        .map(|s| s.trim().rsplit("::").next().unwrap_or("").to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Command names the frontend passes to `invoke(...)`.
fn invoked_commands() -> BTreeMap<String, String> {
    let re = Regex::new(r#"\binvoke\b[^("]{0,200}?\(\s*["']([a-z0-9_]+)["']"#).unwrap();
    let mut out = BTreeMap::new();
    for f in files("src", &["ts", "svelte"]) {
        let text = fs::read_to_string(&f).unwrap();
        for c in re.captures_iter(&text) {
            out.entry(c[1].to_string()).or_insert_with(|| f.strip_prefix(root()).unwrap().display().to_string());
        }
    }
    out
}

#[test]
fn every_tauri_command_is_registered() {
    let registered = registered_commands();
    let missing: Vec<String> = declared_commands()
        .into_iter()
        .filter(|(name, _)| !registered.contains(name))
        .map(|(name, file)| format!("{name} ({file})"))
        .collect();
    assert!(missing.is_empty(), "declared #[tauri::command] but not in generate_handler!: {missing:#?}");
}

#[test]
fn every_frontend_invoke_targets_a_registered_command() {
    let registered = registered_commands();
    let bad: Vec<String> = invoked_commands()
        .into_iter()
        .filter(|(name, _)| !registered.contains(name))
        .map(|(name, file)| format!("{name} (first used in {file})"))
        .collect();
    assert!(bad.is_empty(), "frontend calls commands that are not registered: {bad:#?}");
}

#[test]
fn module_manifests_are_unique_and_complete() {
    let mut ids = BTreeSet::new();
    let mut routes = BTreeSet::new();
    let mut names = BTreeSet::new();
    for m in builtin_modules() {
        let man = m.manifest();
        assert!(!man.id.is_empty() && man.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "bad id {:?}", man.id);
        assert!(!man.name.is_empty() && !man.description.is_empty(), "{} needs a name and description", man.id);
        assert!(!man.route.is_empty(), "{} has no route", man.id);
        assert!(ids.insert(man.id), "duplicate module id {}", man.id);
        assert!(routes.insert(man.route), "duplicate route {} ({})", man.route, man.id);
        assert!(names.insert(man.name), "duplicate module name {} ({})", man.name, man.id);
    }
}

#[test]
fn every_module_has_a_settings_page() {
    let missing: Vec<String> = builtin_modules()
        .iter()
        .map(|m| m.manifest())
        .filter(|man| !root().join(format!("src/routes/modules/{}/+page.svelte", man.route)).is_file())
        .map(|man| format!("{} (expected src/routes/modules/{}/+page.svelte)", man.id, man.route))
        .collect();
    assert!(missing.is_empty(), "modules without a page: {missing:#?}");
}

#[test]
fn every_popover_component_has_a_registered_widget() {
    let text = fs::read_to_string(root().join("src/lib/components/popover/registry.ts")).unwrap();
    let body = &text[text.find("POPOVER_WIDGETS").expect("POPOVER_WIDGETS missing")..];
    let key = Regex::new(r#"(?m)^\s*(?:"([a-z0-9-]+)"|([a-zA-Z0-9_]+))\s*:\s*[A-Za-z0-9_]+\s*,"#).unwrap();
    let keys: BTreeSet<String> = key
        .captures_iter(body)
        .map(|c| c.get(1).or_else(|| c.get(2)).unwrap().as_str().to_string())
        .collect();
    let missing: Vec<String> = builtin_modules()
        .iter()
        .map(|m| m.manifest())
        .filter_map(|man| man.popover.map(|w| (man.id, w.component)))
        .filter(|(_, comp)| !keys.contains(*comp))
        .map(|(id, comp)| format!("{id} -> component {comp:?}"))
        .collect();
    assert!(missing.is_empty(), "popover components missing from registry.ts: {missing:#?}\nregistered: {keys:?}");
}

#[test]
fn popover_layout_only_names_real_modules() {
    let ids: BTreeSet<&str> = builtin_modules().iter().map(|m| m.manifest().id).collect();
    let text = fs::read_to_string(root().join("src/lib/components/popover/layout.ts")).unwrap();
    let re = Regex::new(r#"\{\s*id:\s*"([a-z0-9-]+)""#).unwrap();
    let bad: Vec<String> = re
        .captures_iter(&text)
        .map(|c| c[1].to_string())
        .filter(|id| !ids.contains(id.as_str()) && id != "utilities")
        .collect();
    assert!(bad.is_empty(), "layout.ts names modules that do not exist: {bad:?}");
}

/// Every popover widget's state must be producible without panicking, even
/// with the module stopped (the popover polls `popover_state` regardless).
#[test]
fn popover_state_never_panics_when_stopped() {
    for m in builtin_modules() {
        let id = m.manifest().id;
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.popover_state()));
        assert!(res.is_ok(), "{id}: popover_state() panicked while the module was stopped");
        let state = res.unwrap();
        assert!(serde_json::to_string(&state).is_ok(), "{id}: popover_state is not serializable");
    }
}

#[test]
fn permission_explanations_are_never_empty() {
    for m in builtin_modules() {
        for p in m.manifest().permissions {
            assert!(!prism_lib::modules::explain(p).trim().is_empty(), "{}: empty explanation for {p:?}", m.manifest().id);
        }
    }
}

/// Guards the guards: if a regex stops matching (a refactor changes how
/// commands are declared or invoked), the checks above would pass vacuously.
#[test]
fn source_parsers_find_a_realistic_amount() {
    let declared = declared_commands();
    let registered = registered_commands();
    let invoked = invoked_commands();
    eprintln!("declared={} registered={} invoked={} modules={}", declared.len(), registered.len(), invoked.len(), builtin_modules().len());
    assert!(declared.len() > 100, "found only {} declared commands", declared.len());
    assert!(registered.len() >= declared.len(), "fewer registered ({}) than declared ({})", registered.len(), declared.len());
    assert!(invoked.len() > 60, "found only {} invoked commands", invoked.len());
    assert!(builtin_modules().len() >= 20, "only {} modules", builtin_modules().len());
}
