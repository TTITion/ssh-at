use ssh_at_core::config::load_config;
use ssh_at_core::knownhosts::{
    apply_ops, load_known_hosts, read_raw, remove_known_hosts, write_raw_guarded, KnownHostOp,
    KnownHostTarget, KnownHostsReport, RawFile, RemovalOutcome, WriteOutcome,
};

/// 单次批量处理的条数上限，避免前端误传超大列表。
const MAX_OPS: usize = 500;

/// known_hosts 原始文本的大小上限（正常文件远小于此）。
const MAX_RAW_BYTES: usize = 4 * 1024 * 1024;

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

/// 主机名只允许常见字符，杜绝带空白/控制字符/分隔符的输入。
fn validate_host(host: &str) -> Result<(), String> {
    let host = host.trim();
    if host.is_empty()
        || host.len() > 255
        || host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == ',' || c == '#')
    {
        return Err(format!("无效的主机名: {:?}", host));
    }
    Ok(())
}

/// 删除 `~/.ssh/known_hosts` 里指定主机的记录（兼容旧接口）。
///
/// 只接受主机名 + 端口 + 可选密钥类型，路径固定；写盘前会自动备份为
/// `known_hosts.bak-<时间戳>`，备份失败则不写入。
#[tauri::command]
pub async fn remove_known_hosts_entries(
    targets: Vec<KnownHostTarget>,
) -> Result<RemovalOutcome, String> {
    if targets.is_empty() {
        return Err("没有选择要删除的记录".to_string());
    }
    if targets.len() > MAX_OPS {
        return Err(format!("一次最多处理 {MAX_OPS} 条记录"));
    }
    for target in &targets {
        validate_host(&target.host)?;
    }

    tokio::task::spawn_blocking(move || remove_known_hosts(&targets))
        .await
        .map_err(|e| format!("Join error: {}", e))?
}

/// 精细化改写 known_hosts：整机删除、按类型删除、仅保留某类型、同类型只留最后一条。
#[tauri::command]
pub async fn modify_known_hosts_entries(ops: Vec<KnownHostOp>) -> Result<RemovalOutcome, String> {
    if ops.is_empty() {
        return Err("没有选择要处理的记录".to_string());
    }
    if ops.len() > MAX_OPS {
        return Err(format!("一次最多处理 {MAX_OPS} 个操作"));
    }

    for op in &ops {
        let (host, key_type) = match op {
            KnownHostOp::RemoveHost { host, .. } => (host, None),
            KnownHostOp::RemoveKeyType {
                host, key_type, ..
            } => (host, Some(key_type)),
            KnownHostOp::KeepKeyType {
                host, key_type, ..
            } => (host, Some(key_type)),
            KnownHostOp::KeepLastKeyType {
                host, key_type, ..
            } => (host, Some(key_type)),
        };
        validate_host(host)?;
        if let Some(key_type) = key_type {
            if key_type.trim().is_empty()
                || key_type.len() > 64
                || key_type.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                return Err(format!("无效的密钥类型: {:?}", key_type));
            }
        }
    }

    tokio::task::spawn_blocking(move || apply_ops(&ops))
        .await
        .map_err(|e| format!("Join error: {}", e))?
}

/// 读取 known_hosts 原文，供配置编辑器展示/编辑。
#[tauri::command]
pub async fn read_known_hosts_text() -> Result<RawFile, String> {
    tokio::task::spawn_blocking(read_raw)
        .await
        .map_err(|e| format!("Join error: {}", e))?
}

/// 覆盖写入 known_hosts 原文。
///
/// 内容非法直接拒绝；若会清空全部记录，需要 `allow_empty = true`
/// 由前端在二次确认后传入。`expect_hash` 为读取时的指纹，
/// 磁盘内容变了会返回 CONFLICT，`force` 表示用户已选择强制写入。
#[tauri::command]
pub async fn write_known_hosts_text(
    content: String,
    allow_empty: bool,
    expect_hash: Option<String>,
    force: Option<bool>,
) -> Result<WriteOutcome, String> {
    if content.len() > MAX_RAW_BYTES {
        return Err(format!(
            "内容过大（{} 字节），超过 {} 字节上限",
            content.len(),
            MAX_RAW_BYTES
        ));
    }

    tokio::task::spawn_blocking(move || {
        write_raw_guarded(&content, allow_empty, expect_hash.as_deref(), force.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("Join error: {}", e))?
}
