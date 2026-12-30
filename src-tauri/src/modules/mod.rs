//! Module framework (spec `modular-architecture.md` §3).
//!
//! v1 runs the module host *inside* the Prism process rather than in a
//! separate `prismd`; the `Module` trait is the seam a later daemon split
//! goes through, so modules never touch Tauri directly.
//!
//! Every module declares a static [`ModuleManifest`]: what it needs
//! (`requires`), what it may do (`permissions`) and what it changes on the
//! system (`touches`). Install/uninstall go through [`journal`] so that
//! uninstall restores a byte-identical config tree.

pub mod external;
pub mod journal;
pub mod state;

use once_cell::sync::Lazy;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

// ── Manifest ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    System,
    Tools,
    Clipboard,
    Maintenance,
    Launcher,
    Input,
    Windows,
    Sound,
}

/// A hard requirement checked before a module can be installed or started.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
pub enum Requirement {
    /// An executable on `$PATH`.
    Binary(&'static str),
    /// A well-known name on the session bus.
    DBus(&'static str),
    /// The session must be Wayland (`true`) or X11 (`false`).
    Wayland(bool),
}

/// Permissions a module needs; listed on the Permissions page with a plain
/// explanation (spec §3.3). Linux has no TCC prompts, so Prism supplies the
/// explanation itself.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Permission {
    SessionDBus(&'static str),
    GlobalShortcut,
    KWinScript,
    InputDevice,
    Privileged(&'static str),
    FilesRead(&'static str),
    FilesWrite(&'static str),
    Network(&'static str),
    Notifications,
    ProcessKill,
    /// Free-text permission declared by a third-party extension that has
    /// no dedicated variant (leaked once per manifest, see `external`).
    Custom(&'static str),
}

/// A side effect on the system the module may perform. Drives both the
/// permissions page and clean uninstall: a module may not write outside
/// what it declares here (the journal API is the only write path).
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Touch {
    File(&'static str),
    KConfig(&'static str),
    DBusName(&'static str),
}

/// Quick-access widget shown in the tray popover for an enabled module.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct PopoverWidget {
    /// Tab the widget appears under in the popover.
    pub tab: Category,
    /// Frontend component key; the popover maps this to a Svelte component.
    pub component: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ModuleManifest {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub category: Category,
    pub version: &'static str,
    /// Whether the module runs background work (threads/watchers) while
    /// enabled. Pure-UI modules are `false`.
    pub background: bool,
    pub requires: &'static [Requirement],
    pub permissions: &'static [Permission],
    pub touches: &'static [Touch],
    pub popover: Option<PopoverWidget>,
    /// Route under `/modules/` for the module's settings page.
    pub route: &'static str,
}

// ── Module trait ────────────────────────────────────────────────────────

/// Runtime context handed to modules on start. Lets background modules
/// publish state and events without depending on Tauri.
#[derive(Clone)]
pub struct ModuleCtx {
    /// Sends `(event_name, payload)` to the UI; a no-op if no window listens.
    pub emit: Arc<dyn Fn(&str, Value) + Send + Sync>,
    /// Tauri handle for modules that own a window of their own (e.g. the
    /// Notification Island). `None` in tests.
    pub app: Option<tauri::AppHandle>,
}

pub trait Module: Send + Sync {
    fn manifest(&self) -> &'static ModuleManifest;

    /// Begin background work. Called once when the module becomes enabled
    /// (and at app start for already-enabled modules). Pure-UI modules
    /// keep the default.
    fn start(&self, _ctx: &ModuleCtx) -> Result<(), String> {
        Ok(())
    }

    /// Stop background work and release everything `start` registered.
    fn stop(&self) {}

    /// One-time system setup on install, through `journal` so it can be
    /// reversed. Most modules need nothing.
    fn install(&self, _j: &mut journal::Journal) -> Result<(), String> {
        Ok(())
    }

    /// Current state for the popover widget, if any. Must be cheap.
    fn popover_state(&self) -> Value {
        Value::Null
    }

    /// `Some` for third-party (extension) modules; built-ins keep `None`.
    fn as_extension(&self) -> Option<&external::ExtensionModule> {
        None
    }
}

// ── Registry ────────────────────────────────────────────────────────────

/// Every built-in module, in catalog order. Third-party modules are added by
/// the Host from the extensions folder (see [`external`]).
pub fn builtin_modules() -> Vec<Arc<dyn Module>> {
    let v: Vec<Box<dyn Module>> = vec![
        Box::new(crate::modules_impl::sysinfo::SystemInfo::default()),
        Box::new(crate::modules_impl::keep_awake::KeepAwake::default()),
        Box::new(crate::modules_impl::island::Island::default()),
        Box::new(crate::modules_impl::network::Network::default()),
        Box::new(crate::modules_impl::disks::Disks::default()),
        Box::new(crate::modules_impl::audio::Audio::default()),
        Box::new(crate::modules_impl::shelf::Shelf::default()),
        Box::new(crate::modules_impl::ai_usage::AiUsage::default()),
        Box::new(crate::modules_impl::window_rules::WindowRules::default()),
        Box::new(crate::modules_impl::layouts::Layouts::default()),
        Box::new(crate::modules_impl::quit_on_close::QuitOnClose::default()),
        Box::new(crate::modules_impl::power::Power::default()),
        Box::new(crate::modules_impl::controls::Controls::default()),
        Box::new(crate::modules_impl::quick_toggles::QuickToggles::default()),
        Box::new(crate::modules_impl::pomodoro::Pomodoro::default()),
        Box::new(crate::modules_impl::port_manager::PortManager::default()),
        Box::new(crate::modules_impl::processes::Processes::default()),
        Box::new(crate::modules_impl::media::Media::default()),
        Box::new(crate::modules_impl::notes::Notes::default()),
        Box::new(crate::modules_impl::uninstaller::Uninstaller::default()),
        Box::new(crate::modules_impl::alerts::Alerts::default()),
        Box::new(crate::modules_impl::clipboard::ClipboardTools::default()),
        Box::new(crate::modules_impl::cleaner::Cleaner::default()),
        Box::new(crate::modules_impl::updates::Updates::default()),
        Box::new(crate::modules_impl::apps::Apps::default()),
        Box::new(crate::modules_impl::desktops::Desktops::default()),
        Box::new(crate::modules_impl::launcher::Launcher::default()),
        Box::new(crate::modules_impl::keybindings::KeybindingLayer::default()),
    ];
    v.into_iter().map(Arc::from).collect()
}

// ── Host ────────────────────────────────────────────────────────────────

pub struct Host {
    /// Built-ins first, then extensions. Replaced by `rescan_extensions`.
    modules: RwLock<Vec<Arc<dyn Module>>>,
    running: Mutex<HashMap<&'static str, bool>>,
    ctx: Mutex<Option<ModuleCtx>>,
}

pub static HOST: Lazy<Host> = Lazy::new(|| {
    let mut mods = builtin_modules();
    let ids: Vec<&str> = mods.iter().map(|m| m.manifest().id).collect();
    let ext = external::scan(&ids);
    mods.extend(ext.into_iter().map(|e| e as Arc<dyn Module>));
    Host::with_modules(mods)
});

impl Host {
    fn with_modules(mods: Vec<Arc<dyn Module>>) -> Self {
        Host {
            modules: RwLock::new(mods),
            running: Mutex::new(HashMap::new()),
            ctx: Mutex::new(None),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ModuleStatus {
    pub manifest: ModuleManifest,
    pub installed: bool,
    pub enabled: bool,
    pub running: bool,
    /// `None` = available; `Some(reason)` = a requirement is unmet.
    pub unavailable: Option<String>,
    pub error: Option<String>,
    /// `"builtin"` or `"extension"` (third-party, from the extensions folder).
    pub source: &'static str,
    pub author: Option<String>,
    pub extension_dir: Option<String>,
}

fn check_requirement(r: &Requirement) -> Option<String> {
    match r {
        Requirement::Binary(b) => {
            if which(b) { None } else { Some(format!("`{b}` is not installed")) }
        }
        Requirement::DBus(name) => {
            if crate::system::dbus::name_has_owner(name) {
                None
            } else {
                Some(format!("{name} is not on the session bus"))
            }
        }
        Requirement::Wayland(want) => {
            let is_wayland = std::env::var("WAYLAND_DISPLAY").is_ok();
            if is_wayland == *want {
                None
            } else {
                Some(if *want { "needs a Wayland session".into() } else { "needs an X11 session".into() })
            }
        }
    }
}

pub fn which(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false)
}

impl Host {
    fn all(&self) -> Vec<Arc<dyn Module>> {
        self.modules.read().unwrap().clone()
    }

    pub fn module(&self, id: &str) -> Option<Arc<dyn Module>> {
        self.modules.read().unwrap().iter().find(|m| m.manifest().id == id).cloned()
    }

    pub fn manifests(&self) -> Vec<&'static ModuleManifest> {
        self.modules.read().unwrap().iter().map(|m| m.manifest()).collect()
    }

    /// Re-read the extensions folder. Unchanged extensions (same
    /// `module.toml` + path) keep running; changed or removed ones are
    /// stopped, and new/changed ones that are installed+enabled are started.
    /// Nothing is ever installed or enabled by a scan.
    pub fn rescan_extensions(&self) {
        let ids: Vec<&str> = builtin_modules().iter().map(|m| m.manifest().id).collect();
        let found = external::scan(&ids);
        let mut stopped: Vec<Arc<dyn Module>> = Vec::new();
        let mut to_start: Vec<&'static str> = Vec::new();
        {
            let mut list = self.modules.write().unwrap();
            let old = std::mem::take(&mut *list);
            let (builtin, old_ext): (Vec<_>, Vec<_>) = old.into_iter().partition(|m| m.as_extension().is_none());
            *list = builtin;
            for e in found {
                let same = old_ext.iter().find(|o| o.as_extension().is_some_and(|x| x.spec.id == e.spec.id && x.fingerprint == e.fingerprint));
                match same {
                    Some(o) => list.push(o.clone()),
                    None => {
                        to_start.push(e.manifest().id);
                        list.push(e);
                    }
                }
            }
            for o in old_ext {
                if !list.iter().any(|n| Arc::ptr_eq(n, &o)) {
                    stopped.push(o);
                }
            }
        }
        for o in stopped {
            o.stop();
            self.running.lock().unwrap().insert(o.manifest().id, false);
        }
        let st = state::load();
        for id in to_start {
            if st.is_enabled(id) {
                if let Err(e) = self.start_module(id) {
                    eprintln!("[modules] failed to start {id}: {e}");
                }
            }
        }
    }

    /// Attach the UI event sink and start every enabled module. Called once
    /// from Tauri setup.
    pub fn boot(&self, ctx: ModuleCtx) {
        *self.ctx.lock().unwrap() = Some(ctx);
        let st = state::load();
        for m in self.all() {
            let id = m.manifest().id;
            if st.is_enabled(id) {
                if let Err(e) = self.start_module(id) {
                    eprintln!("[modules] failed to start {id}: {e}");
                }
            }
        }
        self.seed_defaults();
    }

    /// First launch only: install the everyday, non-invasive modules so the
    /// tray popover has its tabs straight away. Anything experimental or
    /// that acts on windows/processes (Island, Quit on close, Window rules,
    /// Window layout) stays opt-in. Runs once (`defaults_seeded`); users who
    /// later uninstall a module are never re-seeded.
    fn seed_defaults(&self) {
        const DEFAULTS: &[&str] =
            &["sysinfo", "keep-awake", "audio", "pomodoro", "network", "disks", "power", "controls", "quick-toggles"];
        // Power is only useful with a battery (or a UPS/peripherals); skip it
        // on desktops. It stays installable from Features.
        let has_battery = std::fs::read_dir("/sys/class/power_supply")
            .map(|rd| rd.flatten().any(|e| e.file_name().to_string_lossy().starts_with("BAT")))
            .unwrap_or(false);
        let mut st = state::load();
        if st.defaults_seeded {
            return;
        }
        st.defaults_seeded = true;
        let _ = state::save(&st);
        for id in DEFAULTS {
            if *id == "power" && !has_battery {
                continue;
            }
            if state::load().is_installed(id) {
                continue;
            }
            if let Err(e) = self.install(id) {
                eprintln!("[modules] default install of {id} skipped: {e}");
            }
        }
    }

    fn start_module(&self, id: &str) -> Result<(), String> {
        let m = self.module(id).ok_or("unknown module")?;
        if let Some(r) = m.manifest().requires.iter().find_map(check_requirement) {
            return Err(r);
        }
        let ctx = self.ctx.lock().unwrap().clone().ok_or("host not booted")?;
        m.start(&ctx)?;
        self.running.lock().unwrap().insert(m.manifest().id, true);
        Ok(())
    }

    fn stop_module(&self, id: &str) {
        if let Some(m) = self.module(id) {
            m.stop();
            self.running.lock().unwrap().insert(m.manifest().id, false);
        }
    }

    pub fn statuses(&self) -> Vec<ModuleStatus> {
        let st = state::load();
        let running = self.running.lock().unwrap();
        self.all()
            .iter()
            .map(|m| {
                let man = m.manifest();
                let ext = m.as_extension();
                ModuleStatus {
                    manifest: *man,
                    installed: st.is_installed(man.id),
                    enabled: st.is_enabled(man.id),
                    running: *running.get(man.id).unwrap_or(&false),
                    unavailable: man.requires.iter().find_map(check_requirement),
                    error: None,
                    source: if ext.is_some() { "extension" } else { "builtin" },
                    author: ext.and_then(|e| e.author.clone()),
                    extension_dir: ext.map(|e| e.spec.dir.to_string_lossy().into_owned()),
                }
            })
            .collect()
    }

    pub fn install(&self, id: &str) -> Result<(), String> {
        let m = self.module(id).ok_or("unknown module")?;
        if let Some(r) = m.manifest().requires.iter().find_map(check_requirement) {
            return Err(format!("Unavailable: {r}"));
        }
        let mut j = journal::Journal::open(id)?;
        j.ensure_dirs()?;
        m.install(&mut j)?;
        let mut st = state::load();
        st.set_installed(id, true);
        st.set_enabled(id, true);
        state::save(&st)?;
        self.start_module(id)
    }

    pub fn uninstall(&self, id: &str, keep_settings: bool) -> Result<(), String> {
        self.stop_module(id);
        let mut j = journal::Journal::open(id)?;
        j.revert_all()?;
        let mut st = state::load();
        st.set_enabled(id, false);
        st.set_installed(id, false);
        if !keep_settings {
            st.clear_settings(id);
            journal::remove_data_dir(id);
        }
        state::save(&st)
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        let mut st = state::load();
        if !st.is_installed(id) {
            return Err("module is not installed".into());
        }
        st.set_enabled(id, enabled);
        state::save(&st)?;
        if enabled { self.start_module(id) } else { self.stop_module(id); Ok(()) }
    }

    /// Popover payload: every enabled, not-hidden module's widget plus live
    /// state, in the user's tab order (Tray page), then catalog order.
    pub fn popover_snapshot(&self) -> Vec<PopoverEntry> {
        let st = state::load();
        let mut entries: Vec<PopoverEntry> = self
            .all()
            .iter()
            .filter(|m| st.is_enabled(m.manifest().id))
            .filter(|m| !st.popover.hidden.iter().any(|h| h == m.manifest().id))
            .filter_map(|m| {
                let man = m.manifest();
                man.popover.map(|w| PopoverEntry {
                    id: man.id,
                    name: man.name,
                    tab: w.tab,
                    component: w.component,
                    state: m.popover_state(),
                })
            })
            .collect();
        let order = &st.popover.order;
        let rank = |id: &str| order.iter().position(|o| o == id).unwrap_or(usize::MAX);
        entries.sort_by_key(|e| rank(e.id));
        entries
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PopoverEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub tab: Category,
    pub component: &'static str,
    pub state: Value,
}

// ── Permissions page data ───────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct PermissionUse {
    pub permission: Permission,
    pub explanation: String,
    /// Installed modules that declare this permission.
    pub used_by: Vec<&'static str>,
    /// Modules that declare it but are not installed (so it's "granted but
    /// unused" from the user's perspective — nothing is actually granted
    /// on Linux; this mirrors the Vorssaint page).
    pub declared_by_uninstalled: Vec<&'static str>,
}

pub fn explain(p: &Permission) -> String {
    match p {
        Permission::SessionDBus(n) => format!("Talks to the {n} service on your session bus."),
        Permission::GlobalShortcut => "Registers a global keyboard shortcut via KGlobalAccel (rebind it in System Settings → Shortcuts).".into(),
        Permission::KWinScript => "Installs and loads a KWin script.".into(),
        Permission::InputDevice => "Reads raw input devices (/dev/input); needs the `input` group.".into(),
        Permission::Privileged(what) => format!("Runs {what} as root through a polkit (pkexec) prompt."),
        Permission::FilesRead(p) => format!("Reads files under {p}."),
        Permission::FilesWrite(p) => format!("Writes files under {p}."),
        Permission::Network(why) => format!("Makes network requests: {why}."),
        Permission::Notifications => "Sends desktop notifications.".into(),
        Permission::ProcessKill => "Can terminate processes you own.".into(),
        Permission::Custom(what) => format!("Third-party module declares: {what}."),
    }
}

pub fn permission_uses() -> Vec<PermissionUse> {
    let st = state::load();
    let mut map: Vec<PermissionUse> = Vec::new();
    for man in HOST.manifests() {
        for p in man.permissions {
            let key = serde_json::to_string(p).unwrap_or_default();
            let entry = match map.iter_mut().find(|u| serde_json::to_string(&u.permission).unwrap_or_default() == key) {
                Some(e) => e,
                None => {
                    map.push(PermissionUse {
                        permission: *p,
                        explanation: explain(p),
                        used_by: vec![],
                        declared_by_uninstalled: vec![],
                    });
                    map.last_mut().unwrap()
                }
            };
            if st.is_installed(man.id) {
                entry.used_by.push(man.id);
            } else {
                entry.declared_by_uninstalled.push(man.id);
            }
        }
    }
    map
}

// ── Tauri commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn list_modules() -> Vec<ModuleStatus> {
    HOST.statuses()
}

#[tauri::command]
pub fn install_module(id: String) -> Result<(), String> {
    HOST.install(&id)
}

#[tauri::command]
pub fn uninstall_module(id: String, keep_settings: bool) -> Result<(), String> {
    HOST.uninstall(&id, keep_settings)
}

#[tauri::command]
pub fn set_module_enabled(id: String, enabled: bool) -> Result<(), String> {
    HOST.set_enabled(&id, enabled)
}

#[tauri::command]
pub fn get_module_settings(id: String) -> Value {
    state::load().settings(&id)
}

#[tauri::command]
pub fn set_module_settings(id: String, settings: Value) -> Result<(), String> {
    let mut st = state::load();
    st.set_settings(&id, settings);
    state::save(&st)?;
    // Let a running module pick up new settings without a restart cycle.
    if st.is_enabled(&id) {
        HOST.stop_module(&id);
        HOST.start_module(&id)?;
    }
    Ok(())
}

#[tauri::command]
pub fn list_permissions() -> Vec<PermissionUse> {
    permission_uses()
}

#[tauri::command]
pub fn popover_snapshot() -> Vec<PopoverEntry> {
    HOST.popover_snapshot()
}

#[tauri::command]
pub fn module_journal(id: String) -> Result<Vec<journal::Entry>, String> {
    journal::Journal::open(&id).map(|j| j.entries().to_vec())
}

#[tauri::command]
pub fn get_popover_prefs() -> state::PopoverPrefs {
    state::load().popover
}

#[tauri::command]
pub fn set_popover_prefs(prefs: state::PopoverPrefs) -> Result<(), String> {
    let mut st = state::load();
    st.popover = prefs;
    state::save(&st)
}

/// Install every available module (Features page "Install all").
#[tauri::command]
pub fn install_all_modules() -> Vec<(String, Option<String>)> {
    // Third-party modules are never bulk-installed: each needs its own review.
    HOST.statuses()
        .iter()
        .map(|s| &s.manifest)
        .filter(|m| HOST.module(m.id).is_some_and(|x| x.as_extension().is_none()))
        .filter(|m| !state::load().is_installed(m.id))
        .map(|m| (m.id.to_string(), HOST.install(m.id).err()))
        .collect()
}

/// Uninstall every installed module, keeping settings.
#[tauri::command]
pub fn uninstall_all_modules() -> Vec<(String, Option<String>)> {
    HOST.manifests()
        .iter()
        .filter(|m| state::load().is_installed(m.id))
        .map(|m| (m.id.to_string(), HOST.uninstall(m.id, true).err()))
        .collect()
}
