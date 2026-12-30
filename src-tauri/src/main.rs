// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    prism_lib::detection::ensure_native_window_decorations();
    prism_lib::run()
}
