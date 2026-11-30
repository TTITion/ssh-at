use ssh_at_core::config::load_config;
use ssh_at_core::knownhosts::{
    load_known_hosts, remove_known_hosts, KnownHostTarget, KnownHostsReport, RemovalOutcome,
};

/// 单次删除的条数上限，避免前端误传超大列表。
const MAX_REMOVE_TARGETS: usize = 500;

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

/// 删除 `~/.ssh/known_hosts` 里指定主机的记录。
///
/// 只接受主机名 + 端口，路径固定；写盘前会自动备份为
/// `known_hosts.bak-<时间戳>`，备份失败则不写入。
#[tauri::command]
pub async fn remove_known_hosts_entries(
    targets: Vec<KnownHostTarget>,
) -> Result<RemovalOutcome, String> {
    if targets.is_empty() {
        return Err("没有选择要删除的记录".to_string());
    }
    if targets.len() > MAX_REMOVE_TARGETS {
        return Err(format!("一次最多删除 {MAX_REMOVE_TARGETS} 条记录"));
    }
    // 主机名只允许常见字符，杜绝带空白/控制字符的输入
    for target in &targets {
        let host = target.host.trim();
        if host.is_empty()
            || host.len() > 255
            || host
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || c == ',' || c == '#')
        {
            return Err(format!("无效的主机名: {:?}", target.host));
        }
    }

    tokio::task::spawn_blocking(move || remove_known_hosts(&targets))
        .await
        .map_err(|e| format!("Join error: {}", e))?
}
