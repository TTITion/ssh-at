//! 系统托盘。
//!
//! 交互约定（2026-12-01 按用户要求调整）：
//! - 左键单击：把窗口调到前台（不隐藏、不切换）；
//! - 左键双击：不响应、不弹菜单（第二次点击在防抖窗口内直接忽略）；
//! - 右键：中文菜单（显示 / 隐藏 / 退出）。

use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, Runtime,
};

#[cfg(target_os = "macos")]
use objc2_app_kit::NSApplication;
#[cfg(target_os = "macos")]
use objc2_foundation::MainThreadMarker;

/// 双击判定窗口：两次左键抬起间隔小于它就算双击。
const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(400);

#[cfg(target_os = "macos")]
fn set_activation_policy_regular() {
    let mtm = unsafe { MainThreadMarker::new_unchecked() };
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Regular);
}

#[cfg(not(target_os = "macos"))]
fn set_activation_policy_regular() {}

fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    set_activation_policy_regular();
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn create_tray<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let show_i = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
    let hide_i = MenuItem::with_id(app, "hide", "隐藏到托盘", true, None::<&str>)?;
    let quit_i = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&show_i, &hide_i, &quit_i])?;

    // Load and decode icon from embedded bytes - use icon.png for consistency with Dock icon
    let icon_bytes = include_bytes!("../icons/icon.png");
    let img = image::load_from_memory(icon_bytes)
        .map_err(|e| tauri::Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e)))?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    let raw_pixels = rgba.into_raw();
    let icon = tauri::image::Image::new(&raw_pixels, width, height);

    let last_click: Mutex<Option<Instant>> = Mutex::new(None);

    let _tray = TrayIconBuilder::new()
        .icon(icon)
        .tooltip("SSH-AT — 单击显示窗口，右键更多操作")
        .menu(&menu)
        // Windows 上默认左键也会弹菜单，这里显式关掉：只有右键才出菜单
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "quit" => {
                app.exit(0);
            }
            "show" => show_main_window(app),
            "hide" => {
                #[cfg(target_os = "macos")]
                {
                    let mtm = unsafe { MainThreadMarker::new_unchecked() };
                    let app = NSApplication::sharedApplication(mtm);
                    app.setActivationPolicy(
                        objc2_app_kit::NSApplicationActivationPolicy::Accessory,
                    );
                }

                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
            _ => {}
        })
        .on_tray_icon_event(move |tray, event| match event {
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } => {
                let now = Instant::now();
                let mut previous = last_click.lock().unwrap_or_else(|e| e.into_inner());

                // 第二次点击落在双击窗口内：忽略，既不动窗口也不弹菜单。
                if let Some(last) = *previous {
                    if now.duration_since(last) < DOUBLE_CLICK_WINDOW {
                        *previous = Some(now);
                        return;
                    }
                }

                *previous = Some(now);
                show_main_window(tray.app_handle());
            }
            // 双击事件本身也不做任何事
            TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } => {}
            _ => {}
        })
        .build(app)?;

    Ok(())
}
