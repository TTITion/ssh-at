use std::process::Command;
use tauri::Manager;

/// 应用版本号：直接取编译进二进制的 tauri.conf.json 版本，
/// 避免前端硬编码导致「关于」与安装包版本不一致。
#[tauri::command]
pub fn app_version(app: tauri::AppHandle) -> String {
    app.package_info().version.to_string()
}

/// 让 Windows 原生标题栏跟随应用主题（深色/浅色），传 "system" 交回系统决定。
#[tauri::command]
pub fn set_window_theme(window: tauri::WebviewWindow, mode: String) -> Result<(), String> {
    let theme = match mode.as_str() {
        "dark" => Some(tauri::Theme::Dark),
        "light" => Some(tauri::Theme::Light),
        _ => None,
    };

    window.set_theme(theme).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_config_dir() -> Result<(), String> {
    let home_dir = dirs::home_dir().ok_or("Failed to get home directory")?;
    let ssh_at_dir = home_dir.join(".ssh-at");

    // 确保目录存在
    if !ssh_at_dir.exists() {
        std::fs::create_dir_all(&ssh_at_dir).map_err(|e| e.to_string())?;
    }

    let path_str = ssh_at_dir.to_str().ok_or("Invalid path")?;

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(path_str)
            .spawn()
            .map_err(|e| format!("Failed to open directory: {}", e))?;
    }

    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(path_str)
            .spawn()
            .map_err(|e| format!("Failed to open directory: {}", e))?;
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("explorer");
        ssh_at_core::process_util::hide_console_window(&mut cmd);
        cmd.arg(path_str)
            .spawn()
            .map_err(|e| format!("Failed to open directory: {}", e))?;
    }

    Ok(())
}

/// 允许打开的链接：固定白名单，不接受前端传入任意 URL。
const ALLOWED_URLS: [&str; 2] = [
    "https://github.com/TTITion/ssh-at",
    "https://github.com/TTITion/ssh-at/issues",
];

/// 用系统默认浏览器打开仓库/反馈页。
#[tauri::command]
pub async fn open_external_url(url: String) -> Result<(), String> {
    if !ALLOWED_URLS.contains(&url.as_str()) {
        return Err("该链接不在允许列表内".to_string());
    }

    tokio::task::spawn_blocking(move || open_url(&url))
        .await
        .map_err(|e| format!("Join error: {e}"))?
}

#[cfg(target_os = "windows")]
fn open_url(url: &str) -> Result<(), String> {
    let mut cmd = Command::new("rundll32.exe");
    ssh_at_core::process_util::hide_console_window(&mut cmd);
    cmd.args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打开链接失败: {e}"))
}

#[cfg(target_os = "macos")]
fn open_url(url: &str) -> Result<(), String> {
    Command::new("open")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打开链接失败: {e}"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_url(url: &str) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打开链接失败: {e}"))
}
