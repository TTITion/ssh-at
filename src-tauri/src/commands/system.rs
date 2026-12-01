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

/// Windows Terminal 的可执行文件。
///
/// 直接从已知目录找：从开始菜单启动的应用，PATH 里不一定有 `WindowsApps`。
#[cfg(target_os = "windows")]
fn wt_path() -> Option<PathBuf> {
    let local = dirs::data_local_dir()?;

    let alias = local
        .join("Microsoft")
        .join("WindowsApps")
        .join("wt.exe");
    if alias.is_file() {
        return Some(alias);
    }

    let packages = PathBuf::from(r"C:\Program Files\WindowsApps");
    if let Ok(entries) = std::fs::read_dir(&packages) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("Microsoft.WindowsTerminal_") {
                let candidate = entry.path().join("wt.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    find_in_path("wt.exe")
}

#[cfg(target_os = "windows")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellKind {
    PowerShell,
    Cmd,
    Unknown,
}

/// SSH-AT 自己维护的隐藏 profile。
///
/// 为什么需要它：Windows Terminal 1.x 有个未修复的 bug（microsoft/terminal#12597）——
/// 向 `elevate: true` 的 profile 传 commandline 时，WT 会把整段命令行当成一个可执行
/// 文件名去启动，报 `0x80070002（系统找不到指定的文件）`。本机实测：三个 profile 全都
/// 设了 `elevate: true`，于是 `new-tab -p <默认 profile> <任何命令行>` 100% 失败，
/// 只有「不带命令行的标签」能开。而 `elevate: false` 的 profile 传命令行完全正常。
///
/// 所以注入一个 `elevate: false` + `hidden: true` 的 profile，commandline 抄默认 profile
/// 的 shell（保留 oh-my-posh），再用 `-p SSH-AT` 定位它。
#[cfg(target_os = "windows")]
const SSH_AT_PROFILE_GUID: &str = "{b8d1f5e0-7c2a-4f6b-9a3d-2e8f1c4a6b90}";
#[cfg(target_os = "windows")]
const SSH_AT_PROFILE_NAME: &str = "SSH-AT";

/// Windows Terminal 的默认 profile：名字用于 `-p`，shell 用于还原该 profile 的终端。
#[cfg(target_os = "windows")]
#[derive(Debug, Clone)]
struct TerminalProfile {
    name: String,
    /// profile 的原始 commandline（注入 SSH-AT profile 时照抄，保留 oh-my-posh 等配置）
    commandline: String,
    /// commandline 里的第一个可执行文件
    shell: Option<String>,
    kind: ShellKind,
}

/// 去掉 JSONC 里的 `//` 与 `/* */` 注释，字符串内部原样保留。
#[cfg(target_os = "windows")]
fn strip_json_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;

    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        if ch == '"' {
            in_string = true;
            out.push(ch);
            continue;
        }

        if ch == '/' {
            match chars.peek() {
                Some('/') => {
                    for next in chars.by_ref() {
                        if next == '\n' {
                            out.push('\n');
                            break;
                        }
                    }
                    continue;
                }
                Some('*') => {
                    chars.next();
                    let mut prev = '\0';
                    for next in chars.by_ref() {
                        if prev == '*' && next == '/' {
                            break;
                        }
                        prev = next;
                    }
                    continue;
                }
                _ => {}
            }
        }

        out.push(ch);
    }

    out
}

/// 去掉对象/数组末尾多余逗号（WT 生成的配置允许尾逗号，serde_json 不允许）。
#[cfg(target_os = "windows")]
fn strip_trailing_commas(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;

    for (index, &ch) in chars.iter().enumerate() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        if ch == '"' {
            in_string = true;
            out.push(ch);
            continue;
        }

        if ch == ',' {
            let mut next = index + 1;
            while next < chars.len() && chars[next].is_whitespace() {
                next += 1;
            }
            if next < chars.len() && (chars[next] == '}' || chars[next] == ']') {
                continue;
            }
        }

        out.push(ch);
    }

    out
}

/// 取 commandline 的第一个可执行文件，兼容带引号的绝对路径。
#[cfg(target_os = "windows")]
fn first_token(commandline: &str) -> Option<String> {
    let trimmed = commandline.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        return rest.find('"').map(|end| rest[..end].to_string());
    }
    trimmed.split_whitespace().next().map(str::to_string)
}

#[cfg(target_os = "windows")]
fn classify_shell(shell: &str) -> ShellKind {
    let lower = shell.to_ascii_lowercase();
    if lower.ends_with("pwsh.exe") || lower.ends_with("powershell.exe") {
        ShellKind::PowerShell
    } else if lower.ends_with("cmd.exe") {
        ShellKind::Cmd
    } else {
        ShellKind::Unknown
    }
}

#[cfg(target_os = "windows")]
fn parse_terminal_profile(text: &str) -> Option<TerminalProfile> {
    let cleaned = strip_trailing_commas(&strip_json_comments(text));
    let value: serde_json::Value = serde_json::from_str(&cleaned).ok()?;
    let profiles = value.get("profiles")?;

    let list = if let Some(items) = profiles.as_array() {
        items.clone()
    } else {
        profiles.get("list")?.as_array()?.clone()
    };

    // WT 1.x 把 defaultProfile 放在配置顶层；老版本/部分配置放在 profiles 内。两处都兼容。
    let default_guid = value
        .get("defaultProfile")
        .and_then(|item| item.as_str())
        .or_else(|| profiles.get("defaultProfile").and_then(|item| item.as_str()));

    let chosen = default_guid
        .and_then(|guid| {
            list.iter()
                .find(|item| item.get("guid").and_then(|v| v.as_str()) == Some(guid))
        })
        .or_else(|| {
            list.iter().find(|item| {
                !item
                    .get("hidden")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
            })
        })?;

    let name = chosen.get("name")?.as_str()?.to_string();
    let commandline = chosen
        .get("commandline")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let shell = first_token(&commandline);
    let kind = shell.as_deref().map(classify_shell).unwrap_or(ShellKind::Unknown);

    Some(TerminalProfile {
        name,
        commandline,
        shell,
        kind,
    })
}

/// 找到当前默认 profile 及其 settings.json（优先 stable，其次 preview）。
#[cfg(target_os = "windows")]
fn resolve_terminal_profile() -> Option<(TerminalProfile, PathBuf)> {
    let local = dirs::data_local_dir()?;

    for pkg in [
        "Microsoft.WindowsTerminal_8wekyb3d8bbwe",
        "Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe",
    ] {
        let settings = local
            .join("Packages")
            .join(pkg)
            .join("LocalState")
            .join("settings.json");
        if let Ok(text) = std::fs::read_to_string(&settings) {
            if let Some(profile) = parse_terminal_profile(&text) {
                return Some((profile, settings));
            }
        }
    }

    None
}

/// 跳过 JSONC 的空白与 `//`、`/* */` 注释，返回下一个有效字符的下标。
#[cfg(target_os = "windows")]
fn skip_json_noise(bytes: &[u8], mut i: usize) -> usize {
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        return i;
    }
}

/// 跳过一个 JSON 字符串（含转义），返回结束引号之后的下标。
#[cfg(target_os = "windows")]
fn skip_json_string(bytes: &[u8], mut i: usize) -> Option<usize> {
    if bytes.get(i) != Some(&b'"') {
        return None;
    }
    i += 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// 在 `profiles.list` 开头插入 SSH-AT 隐藏 profile。
///
/// 纯字符串插入，不做整体反序列化再序列化，用户配置里的注释、键顺序、缩进全部原样保留。
#[cfg(target_os = "windows")]
fn insert_ssh_at_profile(text: &str, default: &TerminalProfile) -> Option<String> {
    if text.contains(SSH_AT_PROFILE_GUID) {
        return Some(text.to_string());
    }

    let bytes = text.as_bytes();
    let mut i = 0;
    let mut profiles_at = None;
    while i < bytes.len() {
        i = skip_json_noise(bytes, i);
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'"' {
            let end = skip_json_string(bytes, i)?;
            if &text[i + 1..end - 1] == "profiles" {
                let mut j = skip_json_noise(bytes, end);
                if bytes.get(j) != Some(&b':') {
                    return None;
                }
                profiles_at = Some(skip_json_noise(bytes, j + 1));
                break;
            }
            i = end;
        } else {
            i += 1;
        }
    }

    let start = profiles_at?;
    let list_at = if bytes.get(start) == Some(&b'[') {
        // 旧格式：profiles 直接是数组
        start
    } else if bytes.get(start) == Some(&b'{') {
        // 新格式：在 profiles 的**顶层**找 "list"。必须跟踪嵌套深度，
        // 否则 "defaults": { ... } 的结束 `}` 会被误当成 profiles 结束。
        let mut j = start + 1;
        let mut found = None;
        let mut depth = 0usize;
        while j < bytes.len() {
            j = skip_json_noise(bytes, j);
            if j >= bytes.len() {
                break;
            }
            match bytes[j] {
                b'}' | b']' => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    j += 1;
                }
                b'{' | b'[' => {
                    depth += 1;
                    j += 1;
                }
                b'"' => {
                    let end = skip_json_string(bytes, j)?;
                    if depth == 0 && &text[j + 1..end - 1] == "list" {
                        let mut k = skip_json_noise(bytes, end);
                        if bytes.get(k) != Some(&b':') {
                            return None;
                        }
                        k = skip_json_noise(bytes, k + 1);
                        if bytes.get(k) != Some(&b'[') {
                            return None;
                        }
                        found = Some(k);
                        break;
                    }
                    j = end;
                }
                _ => j += 1,
            }
        }
        found?
    } else {
        return None;
    };

    let insert_at = list_at + 1;
    let empty = bytes.get(skip_json_noise(bytes, insert_at)) == Some(&b']');
    let commandline = if default.commandline.trim().is_empty() {
        r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".to_string()
    } else {
        default.commandline.clone()
    };
    let entry = serde_json::json!({
        "guid": SSH_AT_PROFILE_GUID,
        "name": SSH_AT_PROFILE_NAME,
        "commandline": commandline,
        "elevate": false,
        "hidden": true,
    });
    let entry_text = serde_json::to_string(&entry).ok()?;

    let mut out = String::with_capacity(text.len() + entry_text.len() + 2);
    out.push_str(&text[..insert_at]);
    out.push_str(&entry_text);
    if !empty {
        out.push(',');
    }
    out.push_str(&text[insert_at..]);
    Some(out)
}

/// 确保 SSH-AT 隐藏 profile 存在。返回 true 表示本次真的写入了（调用方需等 WT 热重载）。
///
/// 写入前先用和解析同一个清洗流程验证一遍，避免把用户的配置文件写坏。
#[cfg(target_os = "windows")]
fn ensure_ssh_at_profile(
    settings_path: &std::path::Path,
    default: &TerminalProfile,
) -> Result<bool, String> {
    let text = std::fs::read_to_string(settings_path)
        .map_err(|e| format!("读取 Windows Terminal 设置失败: {e}"))?;
    if text.contains(SSH_AT_PROFILE_GUID) {
        return Ok(false);
    }

    let updated = insert_ssh_at_profile(&text, default)
        .ok_or_else(|| "无法定位 Windows Terminal 的 profiles.list".to_string())?;
    let cleaned = strip_trailing_commas(&strip_json_comments(&updated));
    if serde_json::from_str::<serde_json::Value>(&cleaned).is_err() {
        return Err("生成的终端设置不是合法 JSON，已放弃写入".to_string());
    }

    // 先写临时文件再原子替换：避免中途失败留下半个配置。
    let tmp = settings_path.with_file_name("settings.json.ssh-at-tmp");
    std::fs::write(&tmp, updated.as_bytes())
        .map_err(|e| format!("写入终端设置临时文件失败: {e}"))?;
    std::fs::rename(&tmp, settings_path)
        .map_err(|e| format!("替换终端设置失败: {e}"))?;
    Ok(true)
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

/// 把脚本编码成 PowerShell `-EncodedCommand` 需要的 UTF-16LE Base64。
///
/// 不引 base64 依赖：命令文本很短，手写编码器即可，避免改动 Cargo.lock。
#[cfg(target_os = "windows")]
fn encode_powershell_command(script: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    let mut bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }

    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (chunk.get(1).copied().unwrap_or(0) as u32) << 8
            | chunk.get(2).copied().unwrap_or(0) as u32;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// 构造在 profile shell 里执行的脚本：`& '<ssh>' '<alias>'`。
/// alias 已过字符白名单；路径里若有单引号，按 PowerShell 规则翻倍转义。
#[cfg(target_os = "windows")]
fn powershell_ssh_script(ssh: &PathBuf, alias: &str) -> String {
    let path = ssh.to_string_lossy().replace('\'', "''");
    format!("& '{path}' '{alias}'")
}

/// 构造 `wt.exe` 的参数。
///
/// 这几条都是在本机逐条实测出来的，别随手改（见 docs/terminal-launch-notes.md）：
///
/// 1. `-w last`（等价于 `-w 0`）：把 `new-tab` 交给自己已有的窗口。
///    `-w new` / `-w -1` 才是「总是新开窗口」，别写反。
/// 2. **必须显式给 `-p`**。不给 `-p` 时 WT 会用 commandline 去反查 profile，
///    匹配到 `elevate: true` 的默认 profile 后改走提权启动，失败即回退成新建窗口。
/// 3. **`-p` 指向的那个 profile 必须是 `elevate: false`**。提权 profile 带 commandline
///    会被 WT 整段当成可执行文件名（microsoft/terminal#12597），必报 `0x80070002`。
///    所以 `-p` 用的是 SSH-AT 自建的隐藏 profile，而不是用户的默认 profile。
///
/// PowerShell 分支用 `-EncodedCommand`：WT 会把带空格的参数再包一层引号，
/// `-Command "ssh alias"` 会被拼成一个带引号的命令名，同样报 `0x80070002`。
/// Base64 是单个无空格 token，不会被破坏；PowerShell 仍会加载 profile，
/// oh-my-posh 等 prompt 配置照常生效。
#[cfg(target_os = "windows")]
fn terminal_command_args(
    profile: Option<&TerminalProfile>,
    alias: &str,
    ssh: &PathBuf,
) -> Vec<String> {
    let mut args = vec![
        // last = 最近使用的窗口；窗口不存在时 WT 会自己新建。
        "-w".to_string(),
        "last".to_string(),
        "new-tab".to_string(),
    ];

    // 显式绑定 profile，避免 WT 按 commandline 反查 profile 后改走提权路径。
    if let Some(profile) = profile {
        args.push("-p".to_string());
        args.push(profile.name.clone());
    }    args.push("--title".to_string());
    args.push(format!("ssh {alias}"));

    let ssh_path = ssh.to_string_lossy().into_owned();
    match profile.map(|p| (p.kind, p.shell.as_deref())) {
        Some((ShellKind::PowerShell, Some(shell))) => {
            let encoded = encode_powershell_command(&powershell_ssh_script(ssh, alias));
            args.push(shell.to_string());
            args.extend([
                "-NoLogo".to_string(),
                "-NoExit".to_string(),
                "-EncodedCommand".to_string(),
                encoded,
            ]);
        }
        Some((ShellKind::Cmd, Some(shell))) => {
            args.push(shell.to_string());
            args.push("/k".to_string());
            args.push(ssh_path);
            args.push(alias.to_string());
        }
        _ => {
            args.push(ssh_path);
            args.push(alias.to_string());
        }
    }

    args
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

    let Some(wt) = wt_path() else {
        return Ok(None);
    };

    let Some((default_profile, settings)) = resolve_terminal_profile() else {
        return Ok(None);
    };

    // 用户的默认 profile 通常是 elevate:true，直接传命令行必崩（#12597）。
    // 换成 SSH-AT 自建的 elevate:false 隐藏 profile。
    let mut target = default_profile.clone();
    let mut warning = None;
    match ensure_ssh_at_profile(&settings, &default_profile) {
        Ok(injected) => {
            target.name = SSH_AT_PROFILE_NAME.to_string();
            if injected {
                // WT 会热重载 settings.json，但刚写完时 `-p SSH-AT` 还解析不到；
                // 这时启动会回退到默认（提权）profile 并新开窗口，正好是要避免的表现。
                std::thread::sleep(Duration::from_millis(2000));
            }
        }
        Err(error) => {
            // 写不进用户配置就退回默认 profile：没设 elevate 的用户依然能正常用。
            warning = Some(format!("未能创建 SSH-AT 终端配置（{error}）"));
        }
    }

    let ssh = ssh_path().unwrap_or_else(|| PathBuf::from("ssh"));

    let mut cmd = Command::new(wt);
    cmd.args(terminal_command_args(Some(&target), alias, &ssh));
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(_) => return Ok(None),
    };

    // wt.exe 是单实例启动器：交接成功后通常立刻以 0 退出。
    // 250ms 足够判断「明显失败」，又不会让点击明显迟滞。
    std::thread::sleep(Duration::from_millis(250));

    let launched = SessionLaunch {
        terminal: "windows-terminal".to_string(),
        fell_back: false,
        message: Some(match warning {
            Some(text) => format!("{text}，已改用默认 profile"),
            None => format!(
                "已在 Windows Terminal 的「{}」配置中新开标签页",
                default_profile.name
            ),
        }),
    };

    match child.try_wait() {
        Ok(Some(status)) if status.success() => Ok(Some(launched)),
        Ok(Some(status)) => Err(format!(
            "Windows Terminal 启动失败（退出码 {:?}），已回退到系统控制台",
            status.code()
        )),
        // 还在运行：终端正在拉起，视为成功
        Ok(None) => Ok(Some(launched)),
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
    Command::new("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", url])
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

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn encoded_command_matches_powershell_output() {
        // PowerShell: [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes("A"))
        assert_eq!(encode_powershell_command("A"), "QQA=");
        assert_eq!(encode_powershell_command("AB"), "QQBCAA==");
    }

    #[test]
    fn wt_args_use_encoded_command_for_powershell() {
        let profile = TerminalProfile {
            name: "Oh My Posh".to_string(),
            commandline: r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoLogo"#.to_string(),
            shell: Some(r"C:\Program Files\PowerShell\7\pwsh.exe".to_string()),
            kind: ShellKind::PowerShell,
        };
        let ssh = PathBuf::from(r"C:\Windows\System32\OpenSSH\ssh.exe");

        let args = terminal_command_args(Some(&profile), "k2p", &ssh);

        assert_eq!(args.len(), 12);
        assert_eq!(args[0], "-w");
        assert_eq!(args[1], "last");
        assert_eq!(args[2], "new-tab");
        assert_eq!(args[3], "-p");
        assert_eq!(args[4], "Oh My Posh");
        assert_eq!(args[5], "--title");
        assert_eq!(args[6], "ssh k2p");
        assert_eq!(args[7], r"C:\Program Files\PowerShell\7\pwsh.exe");
        assert_eq!(args[8], "-NoLogo");
        assert_eq!(args[9], "-NoExit");
        assert_eq!(args[10], "-EncodedCommand");
        // 与 PowerShell 的 UTF-16LE Base64 输出逐字节一致。
        assert_eq!(
            args[11],
            "JgAgACcAQwA6AFwAVwBpAG4AZABvAHcAcwBcAFMAeQBzAHQAZQBtADMAMgBcAE8AcABlAG4AUwBTAEgAXABzAHMAaAAuAGUAeABlACcAIAAnAGsAMgBwACcA"
        );
        // 单个无空格 token：WT 不会二次加引号，PowerShell 也不会把整段当命令名。
        assert!(!args[11].contains(' '));
        assert!(!args[11].contains('"'));
    }

    #[test]
    fn wt_args_bind_profile_explicitly() {
        // 回归护栏：`-p` 必须显式带上。少了它，WT 会用 commandline 反查 profile，
        // 匹配到 elevate:true 的默认 profile 后改走提权路径，最终新开一个窗口。
        let profile = TerminalProfile {
            name: "CMD".to_string(),
            commandline: r"C:\Windows\System32\cmd.exe".to_string(),
            shell: Some(r"C:\Windows\System32\cmd.exe".to_string()),
            kind: ShellKind::Cmd,
        };
        let ssh = PathBuf::from(r"C:\Windows\System32\OpenSSH\ssh.exe");

        let args = terminal_command_args(Some(&profile), "k2p", &ssh);

        assert_eq!(args[0..3], ["-w", "last", "new-tab"]);
        assert_eq!(args[3..5], ["-p", "CMD"]);
        assert_eq!(args[5..7], ["--title", "ssh k2p"]);
        assert_eq!(
            args[7..],
            [
                r"C:\Windows\System32\cmd.exe",
                "/k",
                r"C:\Windows\System32\OpenSSH\ssh.exe",
                "k2p",
            ]
        );
    }

    #[test]
    fn parse_profile_uses_top_level_default_profile() {
        // WT 1.x 把 defaultProfile 放在配置顶层；JSONC 注释与尾逗号都要能吃掉。
        let text = r#"{
            // JSONC 注释
            "defaultProfile": "a",
            "profiles": {
                "defaults": { "font": { "size": 13 }, "opacity": 66 },
                "list": [
                    { "guid": "b", "name": "不该被选", "commandline": "C:\\Windows\\System32\\cmd.exe" },
                    {
                        "guid": "a",
                        "name": "Oh My Posh",
                        "commandline": "\"C:\\Program Files\\PowerShell\\7\\pwsh.exe\" -NoLogo",
                        "elevate": true,
                    },
                ]
            }
        }"#;
        let profile = parse_terminal_profile(text).unwrap();
        assert_eq!(profile.name, "Oh My Posh");
        // 带引号的绝对路径也要能正确取出 shell
        assert_eq!(
            profile.shell.as_deref(),
            Some(r"C:\Program Files\PowerShell\7\pwsh.exe")
        );
        assert_eq!(profile.kind, ShellKind::PowerShell);
    }

    #[test]
    fn parse_profile_fallback_skips_hidden() {
        let text = r#"{
            "profiles": {
                "list": [
                    { "guid": "x", "name": "隐藏的", "hidden": true },
                    { "guid": "y", "name": "CMD", "commandline": "C:\\Windows\\System32\\cmd.exe" }
                ]
            }
        }"#;
        let profile = parse_terminal_profile(text).unwrap();
        assert_eq!(profile.name, "CMD");
        assert_eq!(profile.kind, ShellKind::Cmd);
    }

    #[test]
    fn insert_profile_keeps_comments_and_is_idempotent() {
        let text = r#"{
            // 用户自己的注释要留着
            "profiles": {
                "list": [
                    { "guid": "a", "name": "Oh My Posh", "commandline": "\"C:\\Program Files\\PowerShell\\7\\pwsh.exe\" -NoLogo" }
                ]
            }
        }"#;
        let profile = parse_terminal_profile(text).unwrap();

        let once = insert_ssh_at_profile(text, &profile).unwrap();
        assert!(once.contains("// 用户自己的注释要留着"));
        assert!(once.contains(SSH_AT_PROFILE_GUID));
        assert!(once.contains(r#""name":"SSH-AT""#));
        // 关键两条：必须非提权（否则 #12597 必崩），必须隐藏（不污染用户菜单）
        assert!(once.contains(r#""elevate":false"#));
        assert!(once.contains(r#""hidden":true"#));
        // commandline 抄默认 profile，保留带空格的路径与引号（JSON 里是转义后的形态）
        assert!(once.contains(r#"C:\\Program Files\\PowerShell\\7\\pwsh.exe\" -NoLogo"#));

        let twice = insert_ssh_at_profile(&once, &profile).unwrap();
        assert_eq!(twice, once, "重复调用不应写入第二份 profile");
    }

    #[test]
    fn insert_profile_lands_inside_profiles_list() {
        // 真实 WT 配置：profiles 下先有 defaults 对象，再有 list。
        // 扫描器不能把 defaults 的结束 `}` 当成 profiles 结束，否则会插到对象外层。
        let text = r#"{
            "profiles": {
                "defaults": { "font": { "face": "Hack", "size": 13 }, "opacity": 66 },
                "list": [
                    { "guid": "a", "name": "Oh My Posh", "commandline": "C:\\Windows\\System32\\cmd.exe" }
                ]
            },
            "schemes": []
        }"#;
        let profile = parse_terminal_profile(text).unwrap();

        let out = insert_ssh_at_profile(text, &profile).unwrap();
        let cleaned = strip_trailing_commas(&strip_json_comments(&out));
        let value: serde_json::Value = serde_json::from_str(&cleaned).unwrap();
        let list = value["profiles"]["list"].as_array().unwrap();

        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["name"], "SSH-AT", "必须插在 list 内");
        assert_eq!(list[1]["name"], "Oh My Posh");
    }

    #[test]
    fn insert_profile_handles_empty_list() {
        let text = r#"{"profiles":{"list":[]}}"#;
        let profile = TerminalProfile {
            name: "A".to_string(),
            commandline: String::new(),
            shell: None,
            kind: ShellKind::Unknown,
        };

        let out = insert_ssh_at_profile(text, &profile).unwrap();
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(value["profiles"]["list"].as_array().unwrap().len(), 1);
        // commandline 为空时退回 powershell.exe，避免 profile 起不来
        assert!(out.contains("powershell.exe"));
        assert!(!out.contains(",]"));
    }
}
