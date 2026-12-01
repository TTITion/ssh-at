// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![recursion_limit = "512"]

mod commands;
mod tray;

use commands::{config, keys, backup, system, settings, known_hosts};
use tauri::Manager;

#[cfg(target_os = "macos")]
use objc2_app_kit::NSApplication;
#[cfg(target_os = "macos")]
use objc2_foundation::MainThreadMarker;

/// 读取设置里的 `close_to_tray`（点关闭按钮时是否最小化到托盘）。
/// 读不到文件或字段时按「最小化到托盘」处理，保持原有行为。
fn close_to_tray_enabled() -> bool {
    let Some(home) = dirs::home_dir() else {
        return true;
    };
    let Ok(text) = std::fs::read_to_string(home.join(".ssh-at").join("settings.json")) else {
        return true;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return true;
    };
    value
        .get("close_to_tray")
        .and_then(|item| item.as_bool())
        .unwrap_or(true)
}

fn main() {
    eprintln!("[MAIN] Starting application...");

    eprintln!("[MAIN] Building Tauri app...");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            // Removed startup test - load_config() manages its own stack internally
            eprintln!("[SETUP] Application initialized, ready to handle commands");

            // 旧版 known_hosts 备份散落在 ~/.ssh 下，启动时一次性迁进统一备份目录（幂等）
            match ssh_at_storage::backup::migrate_legacy_known_hosts_backups() {
                Ok(0) => {}
                Ok(count) => eprintln!("[SETUP] migrated {count} legacy known_hosts backup(s)"),
                Err(error) => eprintln!("[SETUP] legacy backup migration failed: {error}"),
            }

            // Initialize system tray
            tray::create_tray(app.handle())?;
            eprintln!("[SETUP] System tray initialized");

            // Intercept window close event to minimize to tray instead of exit
            if let Some(window) = app.get_webview_window("main") {
                let window_clone = window.clone();
                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        // 设置里关掉「最小化到托盘」时，直接退出应用
                        if !close_to_tray_enabled() {
                            eprintln!("[WINDOW] close_to_tray=false, quitting");
                            window_clone.app_handle().exit(0);
                            return;
                        }

                        api.prevent_close();
                        let _ = window_clone.hide();

                        #[cfg(target_os = "macos")]
                        {
                            let mtm = unsafe { MainThreadMarker::new_unchecked() };
                            let app = NSApplication::sharedApplication(mtm);
                            app.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Accessory);
                        }

                        eprintln!("[WINDOW] Close button clicked, minimized to tray and hid Dock icon");
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            config::test_simple,
            config::load_ssh_config,
            config::save_ssh_config,
            config::read_config_text,
            config::save_config_text,
            config::serialize_ssh_config,
            config::parse_ssh_config,
            config::add_host,
            config::update_host,
            config::delete_host,
            config::search_hosts,
            keys::scan_ssh_keys,
            keys::get_key_fingerprint,
            keys::generate_ssh_key,
            keys::delete_ssh_key,
            keys::read_public_key,
            backup::list_backups,
            backup::restore_backup,
            backup::delete_backup,
            system::open_config_dir,
            system::app_version,
            system::set_window_theme,
            system::open_ssh_session,
            system::open_external_url,
            known_hosts::list_known_hosts,
            known_hosts::remove_known_hosts_entries,
            known_hosts::modify_known_hosts_entries,
            known_hosts::read_known_hosts_text,
            known_hosts::write_known_hosts_text,
            settings::load_settings,
            settings::save_settings,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
