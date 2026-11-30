use ssh_at_core::config::load_config;
use ssh_at_core::knownhosts::{load_known_hosts, KnownHostsReport};

/// 读取 `~/.ssh/known_hosts`，并与当前 SSH config 的主机列表做关联。
///
/// 路径固定为 home 下的 `.ssh/known_hosts`，**不接受前端传入路径**，
/// 避免通过 IPC 指定任意文件读取。
#[tauri::command]
pub async fn list_known_hosts() -> Result<KnownHostsReport, String> {
    let config = load_config().await.map_err(|e| e.to_string())?;

    tokio::task::spawn_blocking(move || load_known_hosts(&config.hosts))
        .await
        .map_err(|e| format!("Join error: {}", e))
}
