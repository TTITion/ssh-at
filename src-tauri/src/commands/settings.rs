use serde::{Deserialize, Serialize};
use ssh_at_storage::file_io;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub auto_backup: bool,
    pub backup_limit: u32,
    pub confirm_delete: bool,
    /// 点窗口关闭按钮时最小化到托盘（false = 直接退出）
    pub close_to_tray: bool,
    /// 「连接」时用哪个终端：auto / wt / console
    pub terminal: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_backup: true,
            backup_limit: 10,
            confirm_delete: true,
            close_to_tray: true,
            terminal: "auto".to_string(),
        }
    }
}

fn get_settings_path() -> Result<PathBuf, String> {
    let home_dir = dirs::home_dir().ok_or("Failed to get home directory")?;
    let ssh_at_dir = home_dir.join(".ssh-at");

    if !ssh_at_dir.exists() {
        fs::create_dir_all(&ssh_at_dir).map_err(|e| e.to_string())?;
    }

    Ok(ssh_at_dir.join("settings.json"))
}

#[tauri::command]
pub async fn load_settings() -> Result<AppSettings, String> {
    let settings_path = get_settings_path()?;

    if !settings_path.exists() {
        // 返回默认设置
        return Ok(AppSettings::default());
    }

    let content = fs::read_to_string(&settings_path)
        .map_err(|e| format!("Failed to read settings: {}", e))?;

    let settings: AppSettings = serde_json::from_str(&content)
        .map_err(|e| format!("Failed to parse settings: {}", e))?;

    Ok(settings)
}

#[tauri::command]
pub async fn save_settings(settings: AppSettings) -> Result<(), String> {
    let settings_path = get_settings_path()?;

    let content = serde_json::to_string_pretty(&settings)
        .map_err(|e| format!("Failed to serialize settings: {}", e))?;

    file_io::write_text(&settings_path, &content, None, false)
        .map_err(|e| e.to_string())?;

    Ok(())
}
