use std::path::PathBuf;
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
        Command::new("explorer")
            .arg(path_str)
            .spawn()
            .map_err(|e| format!("Failed to open directory: {}", e))?;
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// 连接：在新终端里启动 `ssh <alias>`
// ---------------------------------------------------------------------------

/// 连接结果，用于前端提示「用的是什么终端」。
#[derive(Debug, serde::Serialize)]
pub struct SessionLaunch {
    /// `windows-terminal` / `console` / `direct`
    pub terminal: String,
    /// 是否因为首选终端不可用而降级
    pub fell_back: bool,
    /// 附加说明（降级原因等）
    pub message: Option<String>,
}

/// 读取设置里的终端偏好；读不到时按 `auto` 处理。
fn terminal_preference() -> String {
    let Some(home) = dirs::home_dir() else {
        return "auto".to_string();
    };
    let Ok(text) = std::fs::read_to_string(home.join(".ssh-at").join("settings.json")) else {
        return "auto".to_string();
    };
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|value| {
            value
                .get("terminal")
                .and_then(|item| item.as_str())
                .map(|item| item.to_string())
        })
        .unwrap_or_else(|| "auto".to_string())
}

fn find_in_path(exe: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// 在用户配置的 Host 列表里启动 SSH 会话。
///
/// 安全边界：**不经过 shell**。别名既要通过字符白名单，又必须是当前
/// config 里真实存在的 Host，双重校验后作为独立参数传给 ssh，
/// 因此不存在命令注入面。
#[tauri::command]
pub async fn open_ssh_session(
    alias: String,
    terminal: Option<String>,
) -> Result<SessionLaunch, String> {
    let alias = alias.trim().to_string();

    if alias.is_empty() || alias.len() > 128 {
        return Err("主机别名不合法".to_string());
    }
    if !alias
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '@'))
    {
        return Err(format!("主机别名含不支持的字符: {alias:?}"));
    }

    // 必须是配置里真实存在的 Host，避免借 IPC 连任意地址
    let config = ssh_at_core::config::load_config()
        .await
        .map_err(|e| e.to_string())?;
    if !config.hosts.iter().any(|host| host.host == alias) {
        return Err(format!("主机 {alias} 不在 SSH 配置中"));
    }

    let mode = terminal
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(terminal_preference);

    tokio::task::spawn_blocking(move || launch_ssh(&alias, &mode))
        .await
        .map_err(|e| format!("Join error: {e}"))?
}

#[cfg(target_os = "windows")]
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Windows 上优先用标准 OpenSSH，其次才在 PATH 里找。
#[cfg(target_os = "windows")]
fn ssh_path() -> Option<PathBuf> {
    let system = PathBuf::from(r"C:\Windows\System32\OpenSSH\ssh.exe");
    if system.is_file() {
        return Some(system);
    }
    find_in_path("ssh.exe")
}

/// Windows Terminal 的真实安装痕迹。
///
/// 不能只看 `WindowsApps\wt.exe`：没装 Terminal 时那是一个 0 字节的应用别名，
/// 执行后会跳到 Microsoft Store，看起来像成功但什么也没开。
#[cfg(target_os = "windows")]
fn windows_terminal_installed() -> bool {
    let Some(local) = dirs::data_local_dir() else {
        return false;
    };

    ["Microsoft.WindowsTerminal_8wekyb3d8bbwe", "Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe"]
        .iter()
        .any(|pkg| local.join("Packages").join(pkg).is_dir())
        || local.join("Microsoft").join("Windows Terminal").is_dir()
}

#[cfg(target_os = "windows")]
fn launch_ssh(alias: &str, mode: &str) -> Result<SessionLaunch, String> {
    use std::os::windows::process::CommandExt;

    let ssh = ssh_path().ok_or_else(|| {
        "未找到 ssh 客户端，请确认「设置 → 应用 → 可选功能」里已安装 OpenSSH 客户端".to_string()
    })?;

    let prefer_wt = !matches!(mode, "console" | "conhost");

    if prefer_wt {
        match try_windows_terminal(alias) {
            Ok(Some(launch)) => return Ok(launch),
            Ok(None) => {
                let mut cmd = Command::new(&ssh);
                cmd.arg(alias);
                cmd.creation_flags(CREATE_NEW_CONSOLE);
                cmd.spawn()
                    .map_err(|e| format!("启动 ssh 失败: {e}"))?;
                return Ok(SessionLaunch {
                    terminal: "console".to_string(),
                    fell_back: true,
                    message: Some("未检测到 Windows Terminal，已回退到系统控制台".to_string()),
                });
            }
            Err(message) => {
                let mut cmd = Command::new(&ssh);
                cmd.arg(alias);
                cmd.creation_flags(CREATE_NEW_CONSOLE);
                cmd.spawn()
                    .map_err(|e| format!("启动 ssh 失败: {e}"))?;
                return Ok(SessionLaunch {
                    terminal: "console".to_string(),
                    fell_back: true,
                    message: Some(message),
                });
            }
        }
    }

    let mut cmd = Command::new(&ssh);
    cmd.arg(alias);
    cmd.creation_flags(CREATE_NEW_CONSOLE);
    cmd.spawn().map_err(|e| format!("启动 ssh 失败: {e}"))?;

    Ok(SessionLaunch {
        terminal: "console".to_string(),
        fell_back: false,
        message: None,
    })
}

/// 尝试用 Windows Terminal 打开一个标签页。
///
/// - `Ok(Some(..))` 成功；
/// - `Ok(None)` 不可用（未安装 / 找不到 wt.exe / 启动即失败），调用方静默回退；
/// - `Err(..)` 明确失败，调用方回退并带上原因。
#[cfg(target_os = "windows")]
fn try_windows_terminal(alias: &str) -> Result<Option<SessionLaunch>, String> {
    use std::os::windows::process::CommandExt;
    use std::time::Duration;

    if !windows_terminal_installed() {
        return Ok(None);
    }

    let Some(wt) = find_in_path("wt.exe") else {
        return Ok(None);
    };

    let mut cmd = Command::new(wt);
    // -w 0：已有窗口就在其中开标签页，没有则新开窗口
    cmd.args(["-w", "0", "nt", "ssh", alias]);
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(_) => return Ok(None),
    };

    // wt.exe 是单实例启动器：交接成功后通常立刻以 0 退出，
    // 所以要等一小会儿看退出码，而不是等它「活着」。
    std::thread::sleep(Duration::from_millis(700));

    match child.try_wait() {
        Ok(Some(status)) => {
            if status.success() {
                Ok(Some(SessionLaunch {
                    terminal: "windows-terminal".to_string(),
                    fell_back: false,
                    message: None,
                }))
            } else {
                Err(format!(
                    "Windows Terminal 启动失败（退出码 {:?}），已回退到系统控制台",
                    status.code()
                ))
            }
        }
        // 还在运行：说明终端正在拉起，视为成功
        Ok(None) => Ok(Some(SessionLaunch {
            terminal: "windows-terminal".to_string(),
            fell_back: false,
            message: None,
        })),
        Err(_) => Ok(None),
    }
}

#[cfg(not(target_os = "windows"))]
fn launch_ssh(alias: &str, _mode: &str) -> Result<SessionLaunch, String> {
    let ssh = find_in_path("ssh").ok_or_else(|| "未找到 ssh 客户端".to_string())?;
    Command::new(ssh)
        .arg(alias)
        .spawn()
        .map_err(|e| format!("启动 ssh 失败: {e}"))?;

    Ok(SessionLaunch {
        terminal: "direct".to_string(),
        fell_back: false,
        message: Some("当前平台未集成终端窗口，已直接启动 ssh".to_string()),
    })
}
