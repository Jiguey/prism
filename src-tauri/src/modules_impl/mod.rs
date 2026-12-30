//! Built-in module implementations. One file per module; each exposes a
//! struct implementing `crate::modules::Module` plus its Tauri commands.
//! Registration order lives in `crate::modules::builtin_modules`.

pub mod alerts;
pub mod apps;
pub mod cleaner;
pub mod clipboard;
pub mod disks;
pub mod island;
pub mod keep_awake;
pub mod keybindings;
pub mod launcher;
pub mod media;
pub mod network;
pub mod notes;
pub mod pomodoro;
pub mod port_manager;
pub mod processes;
pub mod sysinfo;
pub mod uninstaller;
pub mod updates;
pub mod window_rules;
pub mod shelf;
pub mod audio;
pub mod ai_usage;
pub mod layouts;
pub mod quit_on_close;
pub mod controls;
pub mod quick_toggles;
pub mod power;
pub mod desktops;
