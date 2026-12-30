mod app_bus;
mod backups;
mod commands;
pub mod detection;
mod export;
mod general;
mod applications;
mod icons;
mod kde;
pub mod modules;
mod modules_impl;
mod popover;
mod setup;
mod sharing;
mod sounds;
pub mod system;
mod tray;

use std::sync::Arc;
use tauri::{Emitter, Listener, Manager, WindowEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // A second launch shows the running copy's window and exits instead of
    // starting another instance (second tray icon, second set of modules).
    if app_bus::activate_existing(None) {
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let emit: Arc<dyn Fn(&str, serde_json::Value) + Send + Sync> =
                Arc::new(move |name, payload| {
                    let _ = handle.emit(name, payload);
                });
            modules::HOST.boot(modules::ModuleCtx { emit, app: Some(app.handle().clone()) });

            // Claim org.prism.App (single instance + popover placement), load
            // the popover placement script, then the tray icon; the popover
            // window itself is created per click (spec §4.1).
            app_bus::start(app.handle().clone());
            popover::install_placement_script();
            let _tray_stop = tray::start(app.handle().clone());

            // `--hidden` (autostart): live in the tray only.
            if std::env::args().any(|a| a == "--hidden") {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }
            general::apply_theme(app.handle(), &general::load().theme);

            // Modules (e.g. the Launcher) ask for the main window with
            // `prism:open { route }`; the window may be hidden to the tray.
            let handle = app.handle().clone();
            app.listen("prism:open", move |event| {
                let route = serde_json::from_str::<serde_json::Value>(event.payload())
                    .ok()
                    .and_then(|v| v.get("route").and_then(|r| r.as_str()).map(String::from));
                popover::open_main(&handle, route);
            });
            Ok(())
        })
        .on_window_event(|window, event| match (window.label(), event) {
            // Closing the main window hides it; the tray keeps Prism alive.
            ("main", WindowEvent::CloseRequested { api, .. }) => {
                api.prevent_close();
                let _ = window.hide();
            }
            (popover::LABEL, WindowEvent::Focused(focused)) => popover::on_focus(window, *focused),
            (popover::LABEL, WindowEvent::Destroyed) => popover::note_closed(),
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            popover::popover_hide,
            popover::popover_ready,
            popover::open_main_window,
            popover::quit_app,
            tray::tray_force_visible,
            tray::tray_set_icon,
            tray::tray_icon_name,
            general::general_get,
            general::general_set,
            general::app_version,
            general::general_desktop_icons_get,
            general::general_desktop_icons_set,
            modules::get_popover_prefs,
            modules::set_popover_prefs,
            modules::install_all_modules,
            modules::uninstall_all_modules,
            commands::resolve_icon_names,
            modules::list_modules,
            modules::install_module,
            modules::uninstall_module,
            modules::set_module_enabled,
            modules::get_module_settings,
            modules::set_module_settings,
            modules::list_permissions,
            modules::popover_snapshot,
            modules::module_journal,
            modules::external::extensions_list,
            modules::external::extensions_rescan,
            modules::external::extensions_run_action,
            modules::external::extensions_open_dir,
            modules::external::extensions_remove,
            modules::external::extensions_delete_files,
            modules_impl::sysinfo::sysinfo_snapshot,
            modules_impl::keep_awake::keep_awake_start,
            modules_impl::keep_awake::keep_awake_start_until,
            modules_impl::keep_awake::keep_awake_stop,
            modules_impl::keep_awake::keep_awake_status,
            modules_impl::keep_awake::keep_awake_set_lid,
            modules_impl::keep_awake::keep_awake_set_settings,
            modules_impl::pomodoro::pomodoro_status,
            modules_impl::pomodoro::pomodoro_start,
            modules_impl::pomodoro::pomodoro_pause,
            modules_impl::pomodoro::pomodoro_resume,
            modules_impl::pomodoro::pomodoro_skip,
            modules_impl::pomodoro::pomodoro_reset,
            modules_impl::pomodoro::pomodoro_history,
            modules_impl::island::island_status,
            modules_impl::island::island_expand,
            modules_impl::island::island_media,
            modules_impl::island::island_dismiss,
            modules_impl::island::island_quick,
            modules_impl::island::island_open_prism,
            modules_impl::island::island_visible,
            modules_impl::island::island_history,
            modules_impl::island::island_set_size,
            modules_impl::network::network_snapshot,
            modules_impl::network::network_interfaces,
            modules_impl::network::network_speed_test,
            modules_impl::disks::disks_snapshot,
            modules_impl::disks::disks_refresh,
            modules_impl::disks::disks_eject,
            modules_impl::disks::disks_eject_all,
            modules_impl::disks::disks_open,
            modules_impl::audio::audio_state,
            modules_impl::audio::audio_set_output_volume,
            modules_impl::audio::audio_set_app_volume,
            modules_impl::audio::audio_set_input_volume,
            modules_impl::audio::audio_set_mute,
            modules_impl::audio::audio_set_default_output,
            modules_impl::audio::audio_toggle_mic_mute,
            modules_impl::shelf::shelf_list,
            modules_impl::shelf::shelf_add,
            modules_impl::shelf::shelf_remove,
            modules_impl::shelf::shelf_clear,
            modules_impl::shelf::shelf_move_all,
            modules_impl::shelf::shelf_copy_all,
            modules_impl::shelf::shelf_reveal,
            modules_impl::shelf::shelf_open,
            modules_impl::shelf::shelf_show_window,
            modules_impl::shelf::shelf_window_open,
            modules_impl::ai_usage::ai_usage_report,
            modules_impl::ai_usage::ai_usage_refresh_now,
            modules_impl::window_rules::window_rules_list,
            modules_impl::window_rules::window_rules_save,
            modules_impl::window_rules::window_rules_delete,
            modules_impl::window_rules::window_rules_set_enabled,
            modules_impl::window_rules::window_rules_remove_all,
            modules_impl::window_rules::window_rules_windows,
            modules_impl::layouts::layouts_status,
            modules_impl::layouts::layouts_reload,
            modules_impl::layouts::layouts_preview_js,
            modules_impl::layouts::layouts_get_settings,
            modules_impl::layouts::layouts_set_settings,
            modules_impl::quit_on_close::quit_on_close_status,
            modules_impl::quit_on_close::quit_on_close_candidates,
            modules_impl::quit_on_close::quit_on_close_reload,
            modules_impl::power::power_snapshot,
            modules_impl::power::power_set_profile,
            modules_impl::controls::controls_list,
            modules_impl::controls::controls_set,
            modules_impl::controls::controls_reset,
            modules_impl::quick_toggles::quick_toggles_state,
            modules_impl::quick_toggles::quick_toggles_set,
            modules_impl::quick_toggles::quick_toggles_get_settings,
            modules_impl::quick_toggles::quick_toggles_set_settings,
            modules_impl::quick_toggles::quick_toggles_schemes,
            modules_impl::port_manager::port_manager_list,
            modules_impl::port_manager::port_manager_kill,
            modules_impl::processes::processes_list,
            modules_impl::processes::processes_count,
            modules_impl::processes::processes_kill,
            modules_impl::processes::processes_refresh_now,
            modules_impl::media::media_probe,
            modules_impl::media::media_start,
            modules_impl::media::media_cancel,
            modules_impl::media::media_jobs,
            modules_impl::notes::notes_list,
            modules_impl::notes::notes_read,
            modules_impl::notes::notes_write,
            modules_impl::notes::notes_create,
            modules_impl::notes::notes_delete,
            modules_impl::notes::notes_rename,
            modules_impl::notes::notes_commands,
            modules_impl::notes::notes_add_command,
            modules_impl::notes::notes_delete_command,
            modules_impl::notes::notes_search,
            modules_impl::uninstaller::uninstaller_list,
            modules_impl::uninstaller::uninstaller_leftovers,
            modules_impl::uninstaller::uninstaller_remove,
            modules_impl::uninstaller::uninstaller_find_in_repos,
            modules_impl::uninstaller::uninstaller_reinstall,
            modules_impl::uninstaller::uninstaller_identify,
            modules_impl::uninstaller::uninstaller_leftovers_for_tokens,
            modules_impl::uninstaller::uninstaller_delete_appimage,
            modules_impl::alerts::alerts_latest,
            modules_impl::alerts::alerts_history,
            modules_impl::alerts::alerts_clear_history,
            modules_impl::alerts::alerts_test_notification,
            modules_impl::clipboard::clipboard_current,
            modules_impl::clipboard::clipboard_history,
            modules_impl::clipboard::clipboard_clean_now,
            modules_impl::clipboard::clipboard_make_plain,
            modules_impl::clipboard::clipboard_clear_now,
            modules_impl::clipboard::clipboard_clear_history,
            modules_impl::cleaner::cleaner_scan,
            modules_impl::cleaner::cleaner_clean_pacman_cache,
            modules_impl::cleaner::cleaner_remove_orphans,
            modules_impl::cleaner::cleaner_vacuum_journal,
            modules_impl::cleaner::cleaner_trash_paths,
            modules_impl::apps::apps_list,
            modules_impl::apps::apps_install,
            modules_impl::apps::apps_remove,
            modules_impl::apps::apps_launch,
            modules_impl::desktops::desktops_snapshot,
            modules_impl::desktops::desktops_switch,
            modules_impl::desktops::desktops_create,
            modules_impl::desktops::desktops_rename,
            modules_impl::desktops::desktops_remove,
            setup::setup_report,
            setup::setup_apply_fix,
            setup::setup_mark_done,
            setup::setup_dismiss_guide,
            sharing::sharing_state,
            sharing::sharing_set_share,
            sharing::sharing_set_service,
            sharing::sharing_set_user,
            sharing::sharing_set_access,
            sharing::sharing_password,
            sharing::sharing_new_password,
            modules_impl::updates::updates_report,
            modules_impl::updates::updates_check_now,
            modules_impl::updates::updates_run_upgrade,
            modules_impl::launcher::launcher_status,
            modules_impl::launcher::launcher_restart_krunner,
            modules_impl::launcher::launcher_test_match,
            modules_impl::keybindings::keybindings_detect,
            modules_impl::keybindings::keybindings_preview,
            modules_impl::keybindings::keybindings_apply,
            modules_impl::keybindings::keybindings_revert_all,
            commands::get_capabilities,
            commands::get_appearance_state,
            commands::set_blur_enabled,
            commands::get_window_opacity,
            commands::set_window_opacity,
            commands::reset_window_opacity,
            commands::list_application_icons,
            commands::list_installed_apps,
            commands::list_panels,
            commands::list_dock_apps,
            commands::list_tray_items,
            commands::override_application_icon,
            commands::reset_application_icon,
            commands::list_icon_themes,
            commands::set_icon_theme,
            commands::reset_icon_theme,
            commands::restart_plasma_shell,
            commands::override_dock_icon,
            commands::reset_dock_icon,
            commands::override_tray_icon,
            commands::reset_tray_icon,
            commands::get_menu_style,
            commands::set_menu_style,
            commands::reset_menu_opacity,
            commands::get_panel_opacity,
            commands::set_panel_opacity,
            commands::reset_panel_opacity,
            commands::get_panel_mode,
            commands::set_panel_mode,
            commands::get_panel_blur,
            commands::set_panel_blur,
            commands::get_panel_corner_radius,
            commands::set_panel_corner_radius,
            commands::get_panel_edge_opacity,
            commands::set_panel_edge_opacity,
            commands::get_panel_edge_colors,
            commands::set_panel_edge_colors,
            commands::get_panel_border,
            commands::set_panel_border,
            commands::panel_shape_info,
            commands::list_system_settings_icons,
            commands::list_decoration_themes,
            commands::set_decoration_theme,
            commands::override_decoration_button,
            commands::reset_decoration_button,
            commands::list_folder_icons,
            commands::override_folder_icon,
            commands::reset_folder_icon,
            commands::list_mime_icons,
            commands::load_icon_brief,
            commands::save_icon_brief,
            commands::get_window_radius,
            commands::get_dock_height,
            commands::get_taskbar_height,
            commands::set_taskbar_height,
            commands::get_tray_spacing,
            commands::set_tray_spacing,
            commands::get_titlebar,
            commands::get_decoration,
            commands::get_decoration_buttons,
            commands::set_decoration_buttons,
            commands::set_decoration,
            commands::set_decoration_active,
            commands::refresh_decorations,
            commands::create_decoration_icon_set,
            commands::set_titlebar,
            commands::set_dock_height,
            commands::set_window_radius,
            commands::set_window_radius_effect,
            commands::list_theme_copies,
            commands::save_theme_copy,
            commands::use_theme_copy,
            commands::delete_theme_copy,
            commands::get_task_style,
            commands::set_task_style,
            commands::reset_task_style,
            commands::get_dock_spacing,
            commands::set_dock_spacing,
            commands::list_theme_icons,
            commands::list_designed_icons,
            commands::save_designed_icon,
            commands::apply_designed_icon,
            commands::add_icon_reference,
            commands::generate_icon,
            commands::open_icon_wizard,
            commands::get_theme_profile,
            commands::save_theme_profile,
            commands::generate_theme_profile,
            commands::wizard_save_icon,
            commands::wizard_replace_icon,
            commands::open_icon_studio,
            commands::override_mime_icon,
            commands::reset_mime_icon,
            commands::export_global_theme,
            commands::import_global_theme,
            commands::list_sound_events,
            commands::play_sound_event,
            commands::override_sound_event,
            commands::reset_sound_event,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
