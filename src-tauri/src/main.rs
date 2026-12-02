// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![recursion_limit = "512"]

mod commands;
mod tray;

use commands::{config, keys, backup, system, settings, known_hosts};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{Manager, PhysicalSize, Size, WindowEvent};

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

/// 窗口位置 + 尺寸的轻量持久化。不用新插件，也不改 Cargo.lock。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct WindowState {
    width: u32,
    height: u32,
    /// 窗口左上角坐标；旧版本文件没有这两个字段，缺省为 None。
    #[serde(default)]
    x: Option<i32>,
    #[serde(default)]
    y: Option<i32>,
}

fn window_state_path() -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join(".ssh-at").join("window-state.json"))
}

/// 读取上次保存的窗口状态；尺寸明显非法时直接忽略，回落到 tauri.conf.json。
fn load_window_state() -> Option<WindowState> {
    let path = window_state_path()?;
    let text = std::fs::read_to_string(path).ok()?;
    let state: WindowState = serde_json::from_str(&text).ok()?;
    let valid = (800..=8192).contains(&state.width) && (560..=8192).contains(&state.height);
    valid.then_some(state)
}

fn save_window_state(state: WindowState) {
    let Some(path) = window_state_path() else {
        return;
    };
    let Ok(content) = serde_json::to_string_pretty(&state) else {
        return;
    };
    if let Err(error) = ssh_at_storage::file_io::write_text(&path, &content, None, false) {
        eprintln!("[WINDOW] save window state failed: {error}");
    }
}

/// 窗口左上角是否落在某个显示器范围内。
/// 拔掉外接屏后旧坐标可能落在屏幕外，这时不恢复位置，交给系统默认摆放。
fn position_visible(window: &tauri::WebviewWindow, x: i32, y: i32) -> bool {
    let Ok(monitors) = window.available_monitors() else {
        return false;
    };
    monitors.iter().any(|monitor| {
        let origin = monitor.position();
        let size = monitor.size();
        let right = origin.x + size.width as i32;
        let bottom = origin.y + size.height as i32;
        x >= origin.x - 40 && x < right && y >= origin.y - 40 && y < bottom
    })
}

/// 状态有变化才落盘，避免拖动窗口时每移动一像素就写一次文件。
fn update_window_state(
    last: &Arc<Mutex<Option<WindowState>>>,
    width: u32,
    height: u32,
    x: Option<i32>,
    y: Option<i32>,
) {
    let mut guard = last.lock().unwrap_or_else(|e| e.into_inner());
    let changed = match guard.as_ref() {
        Some(prev) => {
            prev.width != width || prev.height != height || prev.x != x || prev.y != y
        }
        None => true,
    };
    if changed {
        let state = WindowState { width, height, x, y };
        save_window_state(state);
        *guard = Some(state);
    }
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

            if let Some(window) = app.get_webview_window("main") {
                // 恢复上次位置与尺寸；读不到/非法时用 tauri.conf.json 的默认值。
                let restored = load_window_state();
                if let Some(state) = restored.as_ref() {
                    if let Err(error) = window.set_size(Size::Physical(PhysicalSize {
                        width: state.width,
                        height: state.height,
                    })) {
                        eprintln!("[WINDOW] restore window size failed: {error}");
                    }
                    // 位置只在仍处于某个显示器可见范围时才恢复
                    if let (Some(x), Some(y)) = (state.x, state.y) {
                        if position_visible(&window, x, y) {
                            if let Err(error) = window.set_position(tauri::Position::Physical(
                                tauri::PhysicalPosition::new(x, y),
                            )) {
                                eprintln!("[WINDOW] restore window position failed: {error}");
                            }
                        }
                    }
                }
                // 窗口保持隐藏，等前端把主题（含原生标题栏配色）应用好后再由前端 show()，
                // 避免「默认色标题栏先出现、随即被改成深色」的启动闪烁。
                // 兜底：若前端 3 秒内没能 show（例如脚本异常），强制显示，防止窗口不出现。
                let window_fallback = window.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    if let Ok(false) = window_fallback.is_visible() {
                        let _ = window_fallback.show();
                    }
                });
                let last_state = Arc::new(Mutex::new(restored));

                let window_clone = window.clone();
                window.on_window_event(move |event| match event {
                    WindowEvent::CloseRequested { api, .. } => {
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
                    WindowEvent::Resized(size) => {
                        if size.width == 0 || size.height == 0 {
                            return;
                        }
                        // 尺寸变化时把当前位置一起保存
                        let position = window_clone.outer_position().ok();
                        update_window_state(
                            &last_state,
                            size.width,
                            size.height,
                            position.map(|p| p.x),
                            position.map(|p| p.y),
                        );
                    }
                    WindowEvent::Moved(position) => {
                        // 位置变化时把当前尺寸一起保存
                        let Ok(size) = window_clone.inner_size() else {
                            return;
                        };
                        if size.width == 0 || size.height == 0 {
                            return;
                        }
                        update_window_state(
                            &last_state,
                            size.width,
                            size.height,
                            Some(position.x),
                            Some(position.y),
                        );
                    }
                    _ => {}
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
            keys::generate_ssh_key,
            keys::delete_ssh_key,
            keys::read_public_key,
            backup::list_backups,
            backup::restore_backup,
            backup::delete_backup,
            system::open_config_dir,
            system::app_version,
            system::set_window_theme,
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
