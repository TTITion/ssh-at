//! 备份管理（config 与 known_hosts 共用一套目录与轮转规则）。
//!
//! 目录固定为 `<home>/.ssh-at/backups`，文件名 `<本地时间>.config` /
//! `<本地时间>.known_hosts`。两类文件各自按 `backup_limit` 轮转，互不挤占。
//!
//! 同步实现是主体：写文件的调用方本来就在 blocking 线程里，不需要再套一层
//! tokio runtime。异步版本只是给 Tauri 命令用的薄包装。

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// 备份对象类型。扩展名同时充当类型标记。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackupKind {
    Config,
    #[serde(rename = "known_hosts")]
    KnownHosts,
}

impl BackupKind {
    pub fn extension(self) -> &'static str {
        match self {
            BackupKind::Config => "config",
            BackupKind::KnownHosts => "known_hosts",
        }
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext {
            "config" => Some(BackupKind::Config),
            "known_hosts" => Some(BackupKind::KnownHosts),
            _ => None,
        }
    }

    /// 恢复时要写回的文件（固定路径，不接受调用方指定）。
    pub fn target_path(self, home: Option<&Path>) -> PathBuf {
        home_dir(home).join(".ssh").join(self.extension())
    }

    pub fn label(self) -> &'static str {
        match self {
            BackupKind::Config => "SSH 配置",
            BackupKind::KnownHosts => "known_hosts",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupInfo {
    pub id: i64,
    pub timestamp: String,
    pub file_path: String,
    pub config_hash: String,
    pub host_count: i32,
    pub size_bytes: i64,
    /// `config` / `known_hosts`，前端据此显示标签与分组
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AppSettings {
    #[serde(default = "default_true")]
    pub auto_backup: bool,
    #[serde(default = "default_limit")]
    pub backup_limit: u32,
    #[serde(default = "default_true")]
    pub confirm_delete: bool,
}

fn default_true() -> bool {
    true
}

fn default_limit() -> u32 {
    10
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_backup: true,
            backup_limit: 10,
            confirm_delete: true,
        }
    }
}

fn home_dir(home: Option<&Path>) -> PathBuf {
    home.map(Path::to_path_buf)
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn backup_dir(home: Option<&Path>) -> PathBuf {
    home_dir(home).join(".ssh-at").join("backups")
}

fn settings_path(home: Option<&Path>) -> PathBuf {
    home_dir(home).join(".ssh-at").join("settings.json")
}

fn load_settings(home: Option<&Path>) -> AppSettings {
    fs::read_to_string(settings_path(home))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn hash_of(content: &str) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(content.as_bytes()))
}

fn count_records(kind: BackupKind, content: &str) -> i32 {
    content
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            match kind {
                BackupKind::Config => {
                    trimmed.starts_with("Host ") || trimmed.starts_with("Host\t")
                }
                BackupKind::KnownHosts => !trimmed.is_empty() && !trimmed.starts_with('#'),
            }
        })
        .count() as i32
}

/// 创建一份备份，返回落盘信息。
pub fn create_backup_sync(kind: BackupKind, content: &str) -> Result<BackupInfo> {
    create_backup_with_home(kind, content, None)
}

fn create_backup_with_home(
    kind: BackupKind,
    content: &str,
    home: Option<&Path>,
) -> Result<BackupInfo> {
    create_backup_impl(kind, content, home, false)
}

/// `force = true` 时忽略「自动备份」开关，用于恢复前必须留下的安全副本。
fn create_backup_impl(
    kind: BackupKind,
    content: &str,
    home: Option<&Path>,
    force: bool,
) -> Result<BackupInfo> {
    let settings = load_settings(home);
    if !force && !settings.auto_backup {
        return Ok(BackupInfo {
            id: 0,
            timestamp: String::new(),
            file_path: String::new(),
            config_hash: String::new(),
            host_count: 0,
            size_bytes: 0,
            kind: kind.extension().to_string(),
        });
    }

    let dir = backup_dir(home);
    fs::create_dir_all(&dir)?;

    // 带毫秒，避免同一秒内两次保存互相覆盖。
    let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S_%3f").to_string();
    let path = dir.join(format!("{}.{}", timestamp, kind.extension()));

    fs::write(&path, content)?;

    let info = BackupInfo {
        // 与 list_with_home 口径一致：id 统一取文件实际 mtime，
        // 避免创建时与列表时用两套时间源导致 id 对不上。
        id: fs::metadata(&path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or_else(|| chrono::Local::now().timestamp_millis()),
        timestamp,
        file_path: path.to_string_lossy().to_string(),
        config_hash: hash_of(content),
        host_count: count_records(kind, content),
        size_bytes: content.len() as i64,
        kind: kind.extension().to_string(),
    };

    cleanup_with_home(settings.backup_limit as usize, home, Some(kind))?;

    Ok(info)
}

fn list_with_home(home: Option<&Path>, only: Option<BackupKind>) -> Result<Vec<BackupInfo>> {
    let dir = backup_dir(home);
    if !dir.exists() {
        return Ok(vec![]);
    }

    let mut backups = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }

        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let Some(kind) = BackupKind::from_extension(ext) else {
            continue;
        };
        if only.is_some_and(|want| want != kind) {
            continue;
        }

        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };

        let timestamp = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();

        backups.push(BackupInfo {
            id: modified
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0),
            timestamp,
            file_path: path.to_string_lossy().to_string(),
            config_hash: hash_of(&content),
            host_count: count_records(kind, &content),
            size_bytes: meta.len() as i64,
            kind: kind.extension().to_string(),
        });
    }

    backups.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    Ok(backups)
}

/// 列出备份；`only` 为 `None` 时返回全部类型。
pub fn list_backups_sync(only: Option<BackupKind>) -> Result<Vec<BackupInfo>> {
    list_with_home(None, only)
}

/// 把备份写回它对应的文件。写前会先给当前文件再做一份备份。
pub fn restore_backup_sync(id: i64) -> Result<BackupInfo> {
    let backup = list_with_home(None, None)?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| anyhow::anyhow!("备份不存在或已被清理"))?;

    let kind = BackupKind::from_extension(&backup.kind)
        .ok_or_else(|| anyhow::anyhow!("未知的备份类型: {}", backup.kind))?;

    let content = fs::read_to_string(&backup.file_path)?;
    let target = kind.target_path(None);

    if let Ok(current) = fs::read_to_string(&target) {
        // 恢复前必须留下安全副本：即使关闭了自动备份也要强制备份
        create_backup_impl(kind, &current, None, true)
            .map_err(|e| anyhow::anyhow!("恢复前备份当前文件失败，已取消恢复：{e}"))?;
    }

    crate::file_io::write_text(&target, &content, None, false)
        .map_err(|e| anyhow::anyhow!(e.json()))?;

    Ok(backup)
}

pub fn delete_backup_sync(id: i64) -> Result<()> {
    let backup = list_with_home(None, None)?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| anyhow::anyhow!("备份不存在或已被清理"))?;

    fs::remove_file(&backup.file_path)?;
    Ok(())
}

fn cleanup_with_home(limit: usize, home: Option<&Path>, only: Option<BackupKind>) -> Result<()> {
    let limit = limit.clamp(1, 100);
    let backups = list_with_home(home, only)?;
    for backup in backups.iter().skip(limit) {
        let _ = fs::remove_file(&backup.file_path);
    }
    Ok(())
}

/// 把旧版散落在 `~/.ssh/known_hosts.bak-*` 的备份迁进统一目录。
///
/// 采用「复制成功再删原件」的顺序，任何一步失败都保留原文件；
/// `known_hosts.old` 是 OpenSSH 自己生成的，不动。
pub fn migrate_legacy_known_hosts_backups() -> Result<usize> {
    migrate_legacy_at(None)
}

fn migrate_legacy_at(home: Option<&Path>) -> Result<usize> {
    let ssh_dir = home_dir(home).join(".ssh");
    if !ssh_dir.is_dir() {
        return Ok(0);
    }

    let dir = backup_dir(home);
    fs::create_dir_all(&dir)?;

    let mut migrated = 0usize;
    for entry in fs::read_dir(&ssh_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(suffix) = name.strip_prefix("known_hosts.bak-") else {
            continue;
        };
        // 旧格式 20261130-171854 → 新格式 20261130_171854
        let stamp = suffix.replace('-', "_");
        let target = dir.join(format!("{}.known_hosts", stamp));
        if target.exists() {
            continue;
        }
        if fs::copy(&path, &target).is_ok() {
            let _ = fs::remove_file(&path);
            migrated += 1;
        }
    }

    Ok(migrated)
}

// ---------------------------------------------------------------------------
// 异步包装（Tauri 命令用）
// ---------------------------------------------------------------------------

pub async fn list_backups() -> Result<Vec<BackupInfo>> {
    tokio::task::spawn_blocking(|| list_backups_sync(None))
        .await
        .map_err(|e| anyhow::anyhow!("Join error: {e}"))?
}

pub async fn restore_backup(id: i64) -> Result<()> {
    tokio::task::spawn_blocking(move || restore_backup_sync(id).map(|_| ()))
        .await
        .map_err(|e| anyhow::anyhow!("Join error: {e}"))?
}

pub async fn delete_backup(id: i64) -> Result<()> {
    tokio::task::spawn_blocking(move || delete_backup_sync(id))
        .await
        .map_err(|e| anyhow::anyhow!("Join error: {e}"))?
}

pub async fn create_backup(kind: BackupKind, content: String) -> Result<BackupInfo> {
    tokio::task::spawn_blocking(move || create_backup_sync(kind, &content))
        .await
        .map_err(|e| anyhow::anyhow!("Join error: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn backup_lands_in_unified_dir_with_kind_extension() {
        let temp = TempDir::new().unwrap();
        let info =
            create_backup_with_home(BackupKind::KnownHosts, "a ssh-ed25519 AAA\n", Some(temp.path()))
                .unwrap();

        assert!(info.file_path.contains(".ssh-at"));
        assert!(info.file_path.ends_with(".known_hosts"));
        assert_eq!(info.host_count, 1);
        assert!(PathBuf::from(&info.file_path).exists());
    }

    #[test]
    fn kinds_are_listed_and_rotated_separately() {
        let temp = TempDir::new().unwrap();
        fs::create_dir_all(temp.path().join(".ssh-at")).unwrap();
        fs::write(
            temp.path().join(".ssh-at").join("settings.json"),
            r#"{"auto_backup":true,"backup_limit":2,"confirm_delete":true}"#,
        )
        .unwrap();

        for i in 0..4 {
            create_backup_with_home(BackupKind::Config, &format!("Host c{i}\n"), Some(temp.path()))
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for i in 0..3 {
            create_backup_with_home(
                BackupKind::KnownHosts,
                &format!("h{i} ssh-ed25519 A\n"),
                Some(temp.path()),
            )
            .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        let configs = list_with_home(Some(temp.path()), Some(BackupKind::Config)).unwrap();
        let known = list_with_home(Some(temp.path()), Some(BackupKind::KnownHosts)).unwrap();
        assert_eq!(configs.len(), 2);
        assert_eq!(known.len(), 2);
        assert!(configs.iter().all(|b| b.kind == "config"));
        assert!(known.iter().all(|b| b.kind == "known_hosts"));
    }

    #[test]
    fn legacy_backups_are_migrated_and_openssh_old_is_kept() {
        let temp = TempDir::new().unwrap();
        let ssh = temp.path().join(".ssh");
        fs::create_dir_all(&ssh).unwrap();
        fs::write(
            ssh.join("known_hosts.bak-20261130-171854"),
            "legacy ssh-ed25519 A\n",
        )
        .unwrap();
        fs::write(ssh.join("known_hosts.old"), "openssh own backup\n").unwrap();

        let migrated = migrate_legacy_at(Some(temp.path())).unwrap();

        assert_eq!(migrated, 1);
        assert!(!ssh.join("known_hosts.bak-20261130-171854").exists());
        assert!(ssh.join("known_hosts.old").exists());
        assert!(temp
            .path()
            .join(".ssh-at/backups/20261130_171854.known_hosts")
            .exists());
    }

    #[test]
    fn kind_roundtrips_through_extension() {
        assert_eq!(BackupKind::from_extension("config"), Some(BackupKind::Config));
        assert_eq!(
            BackupKind::from_extension("known_hosts"),
            Some(BackupKind::KnownHosts)
        );
        assert_eq!(BackupKind::from_extension("tmp"), None);
    }
}
