//! `~/.ssh/known_hosts` 解析、主机关联、记录清理与原始文本读写。
//!
//! 设计约束（与 fork 的安全边界一致）：
//! - 只读写固定路径 `<home>/.ssh/known_hosts`，不接受前端传入的任意路径；
//! - 任何写操作前强制备份为同目录 `known_hosts.bak-<时间戳>`，备份失败即放弃写入；
//! - 不引入新的加密依赖：本模块只解析主机名/端口/密钥类型，不计算指纹；
//! - 哈希条目（`|1|...`）无法反解主机名，既不参与匹配也不参与删除，只计数。

use crate::config::HostEntry;
use serde::{Deserialize, Serialize};
use ssh_at_storage::backup::{create_backup_sync, BackupKind};
use ssh_at_storage::file_io;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// 一条 known_hosts 记录（同一 主机+端口 的多个密钥已聚合）。
#[derive(Debug, Clone, Serialize)]
pub struct KnownHostEntry {
    /// 规范化的展示形式：`host` 或 `[host]:port`
    pub pattern: String,
    /// 归一化后的主机名（小写、去尾点）
    pub host: String,
    pub port: u16,
    /// 该主机记录过的密钥类型（去重，保持出现顺序）
    pub key_types: Vec<String>,
    /// 该主机的密钥记录条数（同一类型出现多次会重复计入）
    pub key_count: usize,
    /// 出现超过一次的密钥类型：通常是服务器重装/换钥后旧记录没清
    pub duplicate_types: Vec<String>,
    /// `@cert-authority` / `@revoked` 等标记（去重）
    pub markers: Vec<String>,
    /// 命中的 SSH config 主机别名（可能不止一个：同一目标地址配了多个别名，如 tt / ttp）
    pub matched_hosts: Vec<String>,
    /// 兼容旧字段：取 `matched_hosts` 的第一个
    pub matched_host: Option<String>,
    /// 该主机的记录里含 `@revoked`（已被显式吊销）
    pub revoked: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct KnownHostsReport {
    pub path: String,
    pub exists: bool,
    /// 聚合后的主机（按 主机+端口 唯一）
    pub entries: Vec<KnownHostEntry>,
    /// 唯一主机数 = entries.len()
    pub host_count: usize,
    /// 密钥记录条数：文件里实际的有效记录数（每行每个主机算一条）
    pub key_count: usize,
    /// 已存在于 SSH config 的主机数
    pub matched_count: usize,
    /// 不在 SSH config 里的主机数（孤儿/僵尸记录）
    pub unmatched_count: usize,
    /// 含多种密钥算法的主机数
    pub multi_key_count: usize,
    /// 存在「同类型重复」的主机数
    pub duplicate_key_count: usize,
    /// 含 `@revoked` 的主机数
    pub revoked_count: usize,
    /// 哈希条目数量：不可逆，无法参与匹配
    pub hashed_count: usize,
    /// 无法解析的行数
    pub invalid_count: usize,
    /// 每个 SSH config 主机的信任状态（按主机独立判定，不共享别名）
    pub trust: Vec<HostTrust>,
}

/// 单个 SSH config 主机的信任状态。
#[derive(Debug, Clone, Serialize)]
pub struct HostTrust {
    pub host: String,
    pub hostname: String,
    pub port: u16,
    pub seen: bool,
    pub record_count: usize,
    pub key_types: Vec<String>,
    /// 同一种密钥算法出现多行：服务器换钥后旧记录没清
    pub duplicate: bool,
    pub revoked: bool,
}

/// 删除目标：主机名 + 端口（可选限定密钥类型）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownHostTarget {
    pub host: String,
    pub port: u16,
    /// `None` = 删除该主机全部记录；`Some(t)` = 只删除该密钥类型
    #[serde(default)]
    pub key_type: Option<String>,
}

/// 对 known_hosts 的精细化操作。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum KnownHostOp {
    /// 删除该主机在 known_hosts 里的全部记录
    #[serde(rename_all = "camelCase")]
    RemoveHost { host: String, port: u16 },
    /// 只删除该主机的指定密钥类型
    #[serde(rename_all = "camelCase")]
    RemoveKeyType {
        host: String,
        port: u16,
        key_type: String,
    },
    /// 只保留该主机的指定密钥类型，其它类型全部删除
    #[serde(rename_all = "camelCase")]
    KeepKeyType {
        host: String,
        port: u16,
        key_type: String,
    },
    /// 同一 (主机, 端口, 类型) 有多条时，只保留文件里最后一条
    #[serde(rename_all = "camelCase")]
    KeepLastKeyType {
        host: String,
        port: u16,
        key_type: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct RemovalOutcome {
    /// 被整行删除的行数
    pub removed_lines: usize,
    /// 被删掉的「主机记录」数（含从多主机行里摘除的单个 pattern）
    pub removed_patterns: usize,
    /// 剩余有效记录数
    pub remaining_keys: usize,
    /// 备份文件路径；没有实际改动时为 None
    pub backup_path: Option<String>,
    /// 没有实际改动时给出原因
    pub skipped_reason: Option<String>,
}

/// known_hosts 原始文本（供配置编辑器读取）。
#[derive(Debug, Clone, Serialize)]
pub struct RawFile {
    pub path: String,
    pub exists: bool,
    pub content: String,
    /// 内容指纹，保存时作为冲突检测基准
    pub hash: String,
    pub readonly: bool,
}

/// 原始文本保存结果。
#[derive(Debug, Clone, Serialize)]
pub struct WriteOutcome {
    /// 覆盖前的备份路径；文件原本不存在或关闭自动备份时为 None
    pub backup_path: Option<String>,
    pub line_count: usize,
    pub key_count: usize,
    /// 真正落盘的文本（换行风格已规范化），前端用它回填编辑器
    pub content: String,
    /// 落盘后的指纹，前端用它更新下一次保存的冲突基准
    pub hash: String,
}

/// 单行校验问题。
#[derive(Debug, Clone, Serialize)]
pub struct ValidationIssue {
    /// 1 起的行号
    pub line: usize,
    pub message: String,
}

struct ParsedEntry {
    pattern: String,
    host: String,
    port: u16,
    key_types: Vec<String>,
    type_counts: HashMap<String, usize>,
    key_count: usize,
    markers: Vec<String>,
}

struct ParseResult {
    entries: Vec<ParsedEntry>,
    key_count: usize,
    hashed_count: usize,
    invalid_count: usize,
}

/// `~/.ssh/known_hosts` 的固定位置。
pub fn known_hosts_path() -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join(".ssh").join("known_hosts"))
}

/// 读取 known_hosts 并与当前 SSH config 的主机列表做关联。
pub fn load_known_hosts(hosts: &[HostEntry]) -> KnownHostsReport {
    let mut report = KnownHostsReport {
        path: String::new(),
        exists: false,
        entries: Vec::new(),
        host_count: 0,
        key_count: 0,
        matched_count: 0,
        unmatched_count: 0,
        multi_key_count: 0,
        duplicate_key_count: 0,
        revoked_count: 0,
        hashed_count: 0,
        invalid_count: 0,
        trust: Vec::new(),
    };

    let Some(path) = known_hosts_path() else {
        return report;
    };

    report.path = path.display().to_string();
    report.exists = path.exists();

    let Ok(content) = std::fs::read_to_string(&path) else {
        return report;
    };

    let parsed = parse_entries(&content);
    report.entries = link(parsed.entries, hosts);
    report.key_count = parsed.key_count;
    report.hashed_count = parsed.hashed_count;
    report.invalid_count = parsed.invalid_count;
    report.host_count = report.entries.len();
    report.matched_count = report
        .entries
        .iter()
        .filter(|e| e.matched_host.is_some())
        .count();
    report.unmatched_count = report.host_count - report.matched_count;
    report.multi_key_count = report
        .entries
        .iter()
        .filter(|e| e.key_types.len() > 1)
        .count();
    report.duplicate_key_count = report
        .entries
        .iter()
        .filter(|e| !e.duplicate_types.is_empty())
        .count();
    report.revoked_count = report.entries.iter().filter(|e| e.revoked).count();
    report.trust = resolve_trust(hosts, &report.entries);
    report
}

/// 按每个 Host 自己的「目标地址 + 端口」判定信任状态。
///
/// 这是 v0.3.0 修复的核心：以前靠 `entry.matched_host` 反查，一条记录只归属
/// 第一个命中的别名，`tt` / `ttp` 这种同目标双别名里，第二个永远显示「未见」。
pub fn resolve_trust(hosts: &[HostEntry], entries: &[KnownHostEntry]) -> Vec<HostTrust> {
    hosts
        .iter()
        .map(|host| {
            let port = host.port.unwrap_or(22);
            let alias = normalize_host(&host.host);
            let hostname = host
                .hostname
                .as_deref()
                .map(normalize_host)
                .filter(|value| !value.is_empty());

            let matched: Vec<&KnownHostEntry> = entries
                .iter()
                .filter(|entry| {
                    entry.port == port
                        && (Some(&entry.host) == hostname.as_ref() || entry.host == alias)
                })
                .collect();

            let mut key_types: Vec<String> = Vec::new();
            for entry in &matched {
                for key_type in &entry.key_types {
                    if !key_types.contains(key_type) {
                        key_types.push(key_type.clone());
                    }
                }
            }

            let record_count = matched.iter().map(|entry| entry.key_count).sum();
            let duplicate = matched.iter().any(|entry| !entry.duplicate_types.is_empty());
            let revoked = matched.iter().any(|entry| entry.revoked);

            HostTrust {
                host: host.host.clone(),
                hostname: hostname.unwrap_or_else(|| alias.clone()),
                port,
                seen: record_count > 0,
                record_count,
                key_types,
                duplicate,
                revoked,
            }
        })
        .collect()
}

/// 解析 known_hosts 文本，按「主机+端口」聚合同一主机的多个密钥。
fn parse_entries(content: &str) -> ParseResult {
    let mut entries: Vec<ParsedEntry> = Vec::new();
    let mut positions: HashMap<(String, u16), usize> = HashMap::new();
    let mut key_count = 0usize;
    let mut hashed_count = 0usize;
    let mut invalid_count = 0usize;

    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let mut fields: Vec<&str> = line.split_whitespace().collect();

        let mut marker = None;
        if fields[0].starts_with('@') {
            marker = Some(fields.remove(0).to_string());
        }

        // 至少要有 pattern / keytype / key 三段
        if fields.len() < 3 {
            invalid_count += 1;
            continue;
        }

        let patterns = fields[0];
        let key_type = fields[1].to_string();

        let mut line_has_valid = false;
        for pattern in patterns.split(',') {
            let pattern = pattern.trim();
            if pattern.is_empty() {
                continue;
            }

            // |1|salt|hash 是不可逆的哈希主机名，只能计数
            if pattern.starts_with("|1|") || pattern.starts_with("|2|") {
                hashed_count += 1;
                // 哈希行本身是合法记录，不能让它落进 invalid_count
                line_has_valid = true;
                continue;
            }

            let (host, port) = split_host_port(pattern);
            if host.is_empty() {
                continue;
            }

            line_has_valid = true;
            key_count += 1;

            let key = (host.clone(), port);
            match positions.get(&key) {
                Some(&index) => {
                    let entry = &mut entries[index];
                    entry.key_count += 1;
                    *entry.type_counts.entry(key_type.clone()).or_insert(0) += 1;
                    if !entry.key_types.iter().any(|t| t == &key_type) {
                        entry.key_types.push(key_type.clone());
                    }
                    if let Some(m) = marker.as_ref() {
                        if !entry.markers.contains(m) {
                            entry.markers.push(m.clone());
                        }
                    }
                }
                None => {
                    positions.insert(key, entries.len());
                    let mut type_counts = HashMap::new();
                    type_counts.insert(key_type.clone(), 1usize);
                    entries.push(ParsedEntry {
                        pattern: display_pattern(&host, port),
                        host,
                        port,
                        key_types: vec![key_type.clone()],
                        type_counts,
                        key_count: 1,
                        markers: marker.iter().cloned().collect(),
                    });
                }
            }
        }

        if !line_has_valid {
            invalid_count += 1;
        }
    }

    ParseResult {
        entries,
        key_count,
        hashed_count,
        invalid_count,
    }
}

/// 把 `host` / `[host]:port` 拆成（归一化主机名, 端口）。
fn split_host_port(pattern: &str) -> (String, u16) {
    if let Some(rest) = pattern.strip_prefix('[') {
        if let Some(index) = rest.find(']') {
            let host = &rest[..index];
            let port = rest[index + 1..]
                .strip_prefix(':')
                .and_then(|text| text.parse::<u16>().ok())
                .unwrap_or(22);
            return (normalize_host(host), port);
        }
    }

    (normalize_host(pattern), 22)
}

fn normalize_host(host: &str) -> String {
    host.trim().trim_end_matches('.').to_lowercase()
}

fn display_pattern(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_string()
    } else {
        format!("[{}]:{}", host, port)
    }
}

/// 用 SSH config 的别名/主机名 + 端口去匹配 known_hosts 记录。
fn link(entries: Vec<ParsedEntry>, hosts: &[HostEntry]) -> Vec<KnownHostEntry> {
    let mut targets: Vec<(String, u16, String)> = Vec::new();

    for host in hosts {
        let port = host.port.unwrap_or(22);
        targets.push((normalize_host(&host.host), port, host.host.clone()));

        if let Some(hostname) = host.hostname.as_deref() {
            let hostname = normalize_host(hostname);
            if !hostname.is_empty() {
                targets.push((hostname, port, host.host.clone()));
            }
        }
    }

    entries
        .into_iter()
        .map(|entry| {
            // 一条记录可能同时被多个别名引用（同一目标地址配了 tt / ttp）。
            // 这里全部收集，避免「第二个别名永远匹配不到」。
            let mut matched_hosts: Vec<String> = Vec::new();
            for (target, port, alias) in targets.iter() {
                if *target == entry.host
                    && *port == entry.port
                    && !matched_hosts.iter().any(|name| name == alias)
                {
                    matched_hosts.push(alias.clone());
                }
            }
            let matched_host = matched_hosts.first().cloned();

            let revoked = entry.markers.iter().any(|m| m == "@revoked");
            let duplicate_types = entry
                .key_types
                .iter()
                .filter(|t| entry.type_counts.get(*t).copied().unwrap_or(0) > 1)
                .cloned()
                .collect();

            KnownHostEntry {
                pattern: entry.pattern,
                host: entry.host,
                port: entry.port,
                key_types: entry.key_types,
                key_count: entry.key_count,
                duplicate_types,
                markers: entry.markers,
                matched_hosts,
                matched_host,
                revoked,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 原始文本读写（配置编辑器用）
// ---------------------------------------------------------------------------

/// 读取 known_hosts 原文。文件不存在时返回 `exists: false` + 空内容。
pub fn read_raw() -> Result<RawFile, String> {
    let path = known_hosts_path().ok_or_else(|| "无法定位 ~/.ssh/known_hosts".to_string())?;
    let snapshot = file_io::read_text(&path).map_err(|e| e.json())?;

    Ok(RawFile {
        path: snapshot.path,
        exists: snapshot.exists,
        content: snapshot.content,
        hash: snapshot.hash,
        readonly: snapshot.readonly,
    })
}

/// 校验待写入的 known_hosts 文本，返回所有问题（由调用方截断展示）。
///
/// 规则刻意保守：宁可拒绝保存，也不让文件变成 OpenSSH 解析不了的样子。
pub fn validate_raw(content: &str) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();

    for (index, line) in content.lines().enumerate() {
        let line_no = index + 1;
        let trimmed = line.trim();

        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        if line.contains('\0') {
            issues.push(ValidationIssue {
                line: line_no,
                message: "包含 NUL 字符".to_string(),
            });
            continue;
        }

        let mut fields: Vec<&str> = trimmed.split_whitespace().collect();
        if fields[0].starts_with('@') {
            fields.remove(0);
        }

        if fields.len() < 3 {
            issues.push(ValidationIssue {
                line: line_no,
                message: "少于 3 段（应为：主机 密钥类型 密钥）".to_string(),
            });
            continue;
        }

        let key_type = fields[1];
        let looks_valid = key_type.starts_with("ssh-")
            || key_type.starts_with("ecdsa-")
            || key_type.starts_with("sk-")
            || key_type.starts_with("rsa-")
            || key_type == "ssh-dss"
            || key_type.contains("@openssh.com");

        if !looks_valid {
            issues.push(ValidationIssue {
                line: line_no,
                message: format!("第 2 段 {:?} 不像密钥类型", key_type),
            });
        }
    }

    issues
}

/// 覆盖写入 known_hosts 原文。
///
/// - 内容非法（见 [`validate_raw`]）时不写；
/// - 若原本有记录、新内容里一条有效记录都没有，必须显式 `allow_empty`；
/// - 写前备份，写后原子替换，换行风格沿用原文件。
pub fn write_raw(content: &str, allow_empty: bool) -> Result<WriteOutcome, String> {
    write_raw_guarded(content, allow_empty, None, false)
}

/// 带冲突检测与强制写入的原始文本保存。
pub fn write_raw_guarded(
    content: &str,
    allow_empty: bool,
    expect_hash: Option<&str>,
    force: bool,
) -> Result<WriteOutcome, String> {
    let path = known_hosts_path().ok_or_else(|| "无法定位 ~/.ssh/known_hosts".to_string())?;
    write_raw_at(&path, content, allow_empty, expect_hash, force)
}

fn write_raw_at(
    path: &Path,
    content: &str,
    allow_empty: bool,
    expect_hash: Option<&str>,
    force: bool,
) -> Result<WriteOutcome, String> {
    let issues = validate_raw(content);
    if !issues.is_empty() {
        let detail = issues
            .iter()
            .take(3)
            .map(|issue| format!("第 {} 行：{}", issue.line, issue.message))
            .collect::<Vec<_>>()
            .join("；");
        return Err(file_io::FileError::new(
            "VALIDATION_ERROR",
            format!("内容校验未通过 —— {detail}"),
            path,
            None,
        )
        .json());
    }

    let parsed = parse_entries(content);
    if parsed.key_count == 0 && !allow_empty {
        let previous = std::fs::read_to_string(path)
            .map(|text| parse_entries(&text).key_count)
            .unwrap_or(0);
        if previous > 0 {
            return Err(file_io::FileError::new(
                "EMPTY_NOT_ALLOWED",
                "新内容里没有任何有效记录，这会清空全部信任记录，需要显式确认",
                path,
                Some("确认清空后才会写入"),
            )
            .json());
        }
    }

    let snapshot = file_io::read_text(path).map_err(|e| e.json())?;

    if !force {
        if let Some(expected) = expect_hash {
            if !expected.is_empty() && snapshot.exists && snapshot.hash != expected {
                return Err(file_io::FileError::new(
                    "CONFLICT",
                    "known_hosts 已被外部修改，未写入",
                    path,
                    Some("点「重新加载」查看磁盘最新内容，或选择「覆盖」"),
                )
                .json());
            }
        }
    }

    let crlf = if snapshot.exists {
        snapshot.content.contains("\r\n")
    } else {
        content.contains("\r\n")
    };

    let mut text = content.replace("\r\n", "\n");
    if crlf {
        text = text.replace('\n', "\r\n");
    }

    let backup_path = if snapshot.exists {
        backup_file(path)?.map(|path| path.display().to_string())
    } else {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建 .ssh 目录失败: {e}"))?;
        }
        None
    };

    // 保留 FileError 的结构化 code，前端才能弹「占用/冲突」对话框。
    let report = file_io::write_text(
        path,
        &text,
        if force { None } else { expect_hash },
        force,
    )
    .map_err(|e| e.json())?;

    Ok(WriteOutcome {
        backup_path,
        line_count: text.lines().count(),
        key_count: parsed.key_count,
        content: text,
        hash: report.hash,
    })
}

// ---------------------------------------------------------------------------
// 记录清理
// ---------------------------------------------------------------------------

/// 一次清理操作被翻译成的「删除计划」。
#[derive(Default)]
struct RemovalPlan {
    /// 整机删除
    drop_all: HashSet<(String, u16)>,
    /// 按密钥类型删除
    drop_type: HashSet<(String, u16, String)>,
    /// 只保留指定类型
    keep_type: HashMap<(String, u16), String>,
    /// 同类型重复时只保留最后一条
    keep_last: HashSet<(String, u16, String)>,
}

impl RemovalPlan {
    fn is_empty(&self) -> bool {
        self.drop_all.is_empty()
            && self.drop_type.is_empty()
            && self.keep_type.is_empty()
            && self.keep_last.is_empty()
    }
}

/// 从 known_hosts 中移除指定 `主机+端口` 的全部记录（兼容旧调用）。
pub fn remove_known_hosts(targets: &[KnownHostTarget]) -> Result<RemovalOutcome, String> {
    let ops: Vec<KnownHostOp> = targets
        .iter()
        .map(|target| match &target.key_type {
            Some(key_type) => KnownHostOp::RemoveKeyType {
                host: target.host.clone(),
                port: target.port,
                key_type: key_type.clone(),
            },
            None => KnownHostOp::RemoveHost {
                host: target.host.clone(),
                port: target.port,
            },
        })
        .collect();

    apply_ops(&ops)
}

/// 按精细化操作清单改写 known_hosts。
///
/// - 同一行里若有多个主机（逗号分隔），只摘除命中的那个，其余保留；
/// - 哈希条目不动（无法确定是否命中）；
/// - 写入前备份为 `known_hosts.bak-<YYYYMMDD-HHMMSS>`，备份失败则拒绝写入。
pub fn apply_ops(ops: &[KnownHostOp]) -> Result<RemovalOutcome, String> {
    let plan = build_plan(ops);

    if plan.is_empty() {
        return Err("没有有效的主机可处理".to_string());
    }

    let path = known_hosts_path().ok_or_else(|| "无法定位 ~/.ssh/known_hosts".to_string())?;
    rewrite_at(&path, &plan)
}

fn build_plan(ops: &[KnownHostOp]) -> RemovalPlan {
    let mut plan = RemovalPlan::default();

    for op in ops {
        match op {
            KnownHostOp::RemoveHost { host, port } => {
                let host = normalize_host(host);
                if !host.is_empty() {
                    plan.drop_all.insert((host, *port));
                }
            }
            KnownHostOp::RemoveKeyType {
                host,
                port,
                key_type,
            } => {
                let host = normalize_host(host);
                if !host.is_empty() && !key_type.trim().is_empty() {
                    plan.drop_type
                        .insert((host, *port, key_type.trim().to_string()));
                }
            }
            KnownHostOp::KeepKeyType {
                host,
                port,
                key_type,
            } => {
                let host = normalize_host(host);
                if !host.is_empty() && !key_type.trim().is_empty() {
                    plan.keep_type
                        .insert((host, *port), key_type.trim().to_string());
                }
            }
            KnownHostOp::KeepLastKeyType {
                host,
                port,
                key_type,
            } => {
                let host = normalize_host(host);
                if !host.is_empty() && !key_type.trim().is_empty() {
                    // 同一条主机既要求整机删除又要求去重时，以去重为准
                    plan.drop_all.remove(&(host.clone(), *port));
                    plan.keep_last
                        .insert((host, *port, key_type.trim().to_string()));
                }
            }
        }
    }

    plan
}

/// 在指定路径上执行删除。抽出来是为了让单测用临时文件，绝不碰真实的 `~/.ssh/known_hosts`。
fn remove_at(path: &Path, wanted: &HashSet<(String, u16)>) -> Result<RemovalOutcome, String> {
    let plan = RemovalPlan {
        drop_all: wanted.clone(),
        ..Default::default()
    };
    rewrite_at(path, &plan)
}

fn rewrite_at(path: &Path, plan: &RemovalPlan) -> Result<RemovalOutcome, String> {
    let mut outcome = RemovalOutcome {
        removed_lines: 0,
        removed_patterns: 0,
        remaining_keys: 0,
        backup_path: None,
        skipped_reason: None,
    };

    if !path.exists() {
        return Err("~/.ssh/known_hosts 不存在".to_string());
    }

    let content =
        std::fs::read_to_string(path).map_err(|e| format!("读取 known_hosts 失败: {e}"))?;
    let crlf = content.contains("\r\n");

    // 第一遍：为「只保留最后一条」记录每种 (host, port, type) 最后一次出现的行号
    let mut last_line: HashMap<(String, u16, String), usize> = HashMap::new();
    if !plan.keep_last.is_empty() {
        for (index, line) in content.lines().enumerate() {
            let Some(record) = parse_line(line) else {
                continue;
            };
            if record.key_type.is_empty() {
                continue;
            }
            for pattern in &record.patterns {
                let (host, port) = split_host_port(pattern);
                let triple = (host, port, record.key_type.clone());
                if plan.keep_last.contains(&triple) {
                    last_line.insert(triple, index);
                }
            }
        }
    }

    // 第二遍：重建文件
    let mut output: Vec<String> = Vec::new();
    let mut remaining_keys = 0usize;

    for (index, line) in content.lines().enumerate() {
        let Some(record) = parse_line(line) else {
            // 空行 / 注释 / 无法解析：原样保留
            output.push(line.to_string());
            continue;
        };

        if record.key_type.is_empty() {
            // 哈希行：不参与匹配，原样保留
            output.push(line.to_string());
            remaining_keys += 1;
            continue;
        }

        let mut kept: Vec<&str> = Vec::new();
        let mut removed_here = 0usize;

        for pattern in &record.patterns {
            let (host, port) = split_host_port(pattern);
            if host.is_empty() {
                kept.push(pattern);
                continue;
            }

            let key = (host.clone(), port);
            let triple = (host, port, record.key_type.clone());

            let mut drop = plan.drop_all.contains(&key) || plan.drop_type.contains(&triple);

            if !drop {
                if let Some(keep) = plan.keep_type.get(&key) {
                    if keep != &record.key_type {
                        drop = true;
                    }
                }
            }

            if !drop && plan.keep_last.contains(&triple) {
                if let Some(&last) = last_line.get(&triple) {
                    if last != index {
                        drop = true;
                    }
                }
            }

            if drop {
                removed_here += 1;
                outcome.removed_patterns += 1;
            } else {
                kept.push(pattern);
            }
        }

        if removed_here == 0 {
            output.push(line.to_string());
            remaining_keys += kept.len();
            continue;
        }

        if kept.is_empty() {
            outcome.removed_lines += 1;
            continue;
        }

        // 只摘掉部分主机，重建该行（保留 @marker 与密钥类型/密钥本体）
        let head = match record.marker {
            Some(m) => format!("{m} "),
            None => String::new(),
        };
        output.push(format!("{}{} {}", head, kept.join(","), record.remainder));
        remaining_keys += kept.len();
    }

    outcome.remaining_keys = remaining_keys;

    if outcome.removed_patterns == 0 {
        outcome.skipped_reason = Some("文件里没有匹配的记录（可能已被其它工具修改）".to_string());
        return Ok(outcome);
    }

    // 备份 + 原子写
    outcome.backup_path = backup_file(path)?.map(|path| path.display().to_string());

    let mut text = output.join(if crlf { "\r\n" } else { "\n" });
    if !text.is_empty() && !text.ends_with('\n') {
        text.push_str(if crlf { "\r\n" } else { "\n" });
    }

    file_io::write_text(path, &text, None, false).map_err(|e| e.json())?;

    Ok(outcome)
}

/// 解析单行的结构：可选的 `@marker`、pattern 列表、密钥类型、剩余部分（类型 + 密钥）。
struct LineRecord<'a> {
    marker: Option<&'a str>,
    patterns: Vec<&'a str>,
    /// 空字符串表示哈希行（不参与匹配）
    key_type: String,
    /// `key_type key...` 拼回原样的内容
    remainder: String,
}

fn parse_line(line: &str) -> Option<LineRecord<'_>> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }

    let mut fields: Vec<&str> = trimmed.split_whitespace().collect();
    let mut marker = None;
    if fields.first().is_some_and(|f| f.starts_with('@')) {
        marker = Some(fields.remove(0));
    }

    if fields.len() < 3 {
        return None;
    }

    let patterns_field = fields[0];
    if patterns_field.starts_with("|1|") || patterns_field.starts_with("|2|") {
        return Some(LineRecord {
            marker,
            patterns: Vec::new(),
            key_type: String::new(),
            remainder: String::new(),
        });
    }

    let patterns: Vec<&str> = patterns_field
        .split(',')
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect();

    // fields[1] 是密钥类型、fields[2] 是密钥本体，两者都要保留
    let remainder = fields[1..].join(" ");

    Some(LineRecord {
        marker,
        patterns,
        key_type: fields[1].to_string(),
        remainder,
    })
}

/// 备份 known_hosts。
///
/// 真实文件写进统一备份目录（与 config 同一套轮转规则）；
/// 单测传入的临时路径备份到同目录，避免污染用户的 `~/.ssh-at/backups`。
fn backup_file(path: &Path) -> Result<Option<PathBuf>, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("读取 known_hosts 失败，已取消写入: {e}"))?;

    if known_hosts_path().as_deref() == Some(path) {
        let info = create_backup_sync(BackupKind::KnownHosts, &content)
            .map_err(|e| format!("备份 known_hosts 失败，已取消写入: {e}"))?;
        // 关闭自动备份时没有真实备份文件。
        return Ok((!info.file_path.is_empty()).then(|| PathBuf::from(info.file_path)));
    }

    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let backup = path.with_file_name(format!("known_hosts.bak-{stamp}"));
    std::fs::copy(path, &backup).map_err(|e| format!("备份 known_hosts 失败，已取消写入: {e}"))?;
    Ok(Some(backup))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(alias: &str, hostname: &str, port: u16) -> HostEntry {
        let mut entry = HostEntry::new(alias.to_string());
        entry.hostname = Some(hostname.to_string());
        entry.port = Some(port);
        entry
    }

    #[test]
    fn parses_plain_and_bracketed_entries() {
        let content = "\
10.0.0.1 ssh-ed25519 AAAA
[lab.example.com]:2222 ecdsa-sha2-nistp256 BBBB extra-comment
::1 ssh-rsa CCCC
";
        let parsed = parse_entries(content);

        assert_eq!(parsed.entries.len(), 3);
        assert_eq!(parsed.key_count, 3);
        assert_eq!(parsed.hashed_count, 0);
        assert_eq!(parsed.invalid_count, 0);
        assert_eq!(parsed.entries[0].host, "10.0.0.1");
        assert_eq!(parsed.entries[0].port, 22);
        assert_eq!(parsed.entries[0].pattern, "10.0.0.1");
        assert_eq!(parsed.entries[1].host, "lab.example.com");
        assert_eq!(parsed.entries[1].port, 2222);
        assert_eq!(parsed.entries[1].pattern, "[lab.example.com]:2222");
        assert_eq!(parsed.entries[2].port, 22);
    }

    #[test]
    fn same_host_with_multiple_keys_is_aggregated() {
        let content = "\
10.0.0.1 ecdsa-sha2-nistp256 AAAA
10.0.0.1 ssh-rsa BBBB
10.0.0.1 ssh-ed25519 CCCC
";
        let parsed = parse_entries(content);

        // 唯一主机 1 个，密钥记录 3 条
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.key_count, 3);
        assert_eq!(parsed.entries[0].key_types.len(), 3);
        assert_eq!(parsed.entries[0].key_count, 3);
        assert!(parsed.entries[0].type_counts.values().all(|c| *c == 1));
    }

    #[test]
    fn same_type_written_twice_is_flagged_as_duplicate() {
        let content = "\
10.0.0.1 ssh-ed25519 AAAA
10.0.0.1 ssh-ed25519 BBBB
";
        let parsed = parse_entries(content);
        let linked = link(parsed.entries, &[]);

        assert_eq!(linked[0].key_count, 2);
        assert_eq!(linked[0].key_types.len(), 1);
        assert_eq!(linked[0].duplicate_types, vec!["ssh-ed25519".to_string()]);
    }

    #[test]
    fn hashed_entries_are_counted_not_parsed() {
        let content = "|1|abc=|def= ssh-ed25519 AAAA\n10.0.0.1 ssh-ed25519 BBBB\n";

        let parsed = parse_entries(content);

        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.key_count, 1);
        assert_eq!(parsed.hashed_count, 1);
    }

    #[test]
    fn comma_patterns_and_markers_are_handled() {
        let content = "@revoked 10.0.0.1,10.0.0.2 ssh-ed25519 AAAA\n";

        let parsed = parse_entries(content);

        assert_eq!(parsed.entries.len(), 2);
        assert_eq!(parsed.key_count, 2);
        assert_eq!(parsed.entries[0].markers[0], "@revoked");
        assert_eq!(parsed.entries[1].host, "10.0.0.2");
    }

    #[test]
    fn malformed_lines_are_marked_invalid() {
        let content = "10.0.0.1 ssh-ed25519\n\n# comment\njunk\n";

        let parsed = parse_entries(content);

        assert!(parsed.entries.is_empty());
        assert_eq!(parsed.hashed_count, 0);
        assert_eq!(parsed.invalid_count, 2);
    }

    #[test]
    fn links_by_alias_hostname_and_port() {
        let content = "\
10.0.0.1 ssh-ed25519 AAAA
10.0.0.2 ssh-ed25519 BBBB
[10.0.0.3]:2222 ssh-ed25519 CCCC
";
        let parsed = parse_entries(content);
        let hosts = vec![
            host("lab", "10.0.0.1", 22),
            host("other", "10.0.0.2", 2200),
            host("with-port", "10.0.0.3", 2222),
        ];

        let linked = link(parsed.entries, &hosts);

        assert_eq!(linked[0].matched_host.as_deref(), Some("lab"));
        assert!(linked[1].matched_host.is_none());
        assert_eq!(linked[2].matched_host.as_deref(), Some("with-port"));
    }

    #[test]
    fn alias_itself_can_be_the_known_host_name() {
        let content = "lab ssh-ed25519 AAAA\n";
        let parsed = parse_entries(content);
        let hosts = vec![host("lab", "10.0.0.1", 22)];

        let linked = link(parsed.entries, &hosts);

        assert_eq!(linked[0].matched_host.as_deref(), Some("lab"));
    }

    #[test]
    fn same_target_multiple_aliases_are_all_seen() {
        // tt / ttp 指向同一地址：两条记录都要算到两个别名頭上
        let content = "[10.0.0.9]:2222 ssh-ed25519 AAAA\n[10.0.0.9]:2222 ssh-rsa BBBB\n";
        let parsed = parse_entries(content);
        let hosts = vec![host("tt", "10.0.0.9", 2222), host("ttp", "10.0.0.9", 2222)];

        let linked = link(parsed.entries, &hosts);
        assert_eq!(
            linked[0].matched_hosts,
            vec!["tt".to_string(), "ttp".to_string()]
        );

        let trust = resolve_trust(&hosts, &linked);
        assert!(trust[0].seen, "tt 应为已见");
        assert!(trust[1].seen, "ttp 应为已见");
        assert_eq!(trust[1].record_count, 2);
        assert_eq!(trust[0].key_types.len(), 2);
    }

    #[test]
    fn trust_requires_matching_port() {
        let content = "[10.0.0.9]:2222 ssh-ed25519 AAAA\n";
        let parsed = parse_entries(content);
        let hosts = vec![host("alias", "10.0.0.9", 22)];

        let trust = resolve_trust(&hosts, &link(parsed.entries, &hosts));
        assert!(!trust[0].seen);
    }

    #[test]
    fn revoked_marker_is_flagged() {
        let content = "@revoked 10.0.0.9 ssh-ed25519 AAAA\n";
        let parsed = parse_entries(content);
        let linked = link(parsed.entries, &[]);

        assert!(linked[0].revoked);
        assert_eq!(linked[0].markers[0], "@revoked");
    }

    fn targets(items: &[(&str, u16)]) -> HashSet<(String, u16)> {
        items
            .iter()
            .map(|(host, port)| (host.to_string(), *port))
            .collect()
    }

    #[test]
    fn remove_drops_matching_lines_and_keeps_comments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        std::fs::write(
            &path,
            "# keep me\n10.0.0.1 ssh-ed25519 AAAA\n[lab.example.com]:2222 ssh-rsa BBBB\n10.0.0.2 ssh-ed25519 CCCC\n\n",
        )
        .unwrap();

        let outcome = remove_at(&path, &targets(&[("lab.example.com", 2222)])).unwrap();

        assert_eq!(outcome.removed_patterns, 1);
        assert_eq!(outcome.removed_lines, 1);
        assert_eq!(outcome.remaining_keys, 2);
        assert!(outcome.backup_path.is_some());

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# keep me"));
        assert!(text.contains("10.0.0.1"));
        assert!(!text.contains("lab.example.com"));
    }

    #[test]
    fn remove_partial_multi_pattern_line_keeps_key_type() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        std::fs::write(&path, "a.example.com,b.example.com ssh-ed25519 AAAA\n").unwrap();

        let outcome = remove_at(&path, &targets(&[("a.example.com", 22)])).unwrap();

        assert_eq!(outcome.removed_patterns, 1);
        assert_eq!(outcome.removed_lines, 0);

        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.trim(), "b.example.com ssh-ed25519 AAAA");
    }

    #[test]
    fn remove_is_noop_when_nothing_matches() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        std::fs::write(&path, "10.0.0.1 ssh-ed25519 AAAA\n").unwrap();

        let outcome = remove_at(&path, &targets(&[("10.9.9.9", 22)])).unwrap();

        assert_eq!(outcome.removed_patterns, 0);
        assert!(outcome.backup_path.is_none());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "10.0.0.1 ssh-ed25519 AAAA\n"
        );
    }

    #[test]
    fn remove_keeps_hashed_lines_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        let hashed = "|1|abc=|def= ssh-ed25519 AAAA";
        std::fs::write(&path, format!("{hashed}\n10.0.0.1 ssh-ed25519 BBBB\n")).unwrap();

        let outcome = remove_at(&path, &targets(&[("10.0.0.1", 22)])).unwrap();

        assert_eq!(outcome.removed_patterns, 1);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(hashed));
        assert!(!text.contains("10.0.0.1"));
    }

    #[test]
    fn remove_key_type_keeps_other_algorithms() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        std::fs::write(
            &path,
            "10.0.0.1 ecdsa-sha2-nistp256 AAAA\n10.0.0.1 ssh-rsa BBBB\n10.0.0.1 ssh-ed25519 CCCC\n",
        )
        .unwrap();

        let plan = build_plan(&[KnownHostOp::RemoveKeyType {
            host: "10.0.0.1".to_string(),
            port: 22,
            key_type: "ssh-rsa".to_string(),
        }]);
        let outcome = rewrite_at(&path, &plan).unwrap();

        assert_eq!(outcome.removed_patterns, 1);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("ssh-rsa"));
        assert!(text.contains("ecdsa-sha2-nistp256"));
        assert!(text.contains("ssh-ed25519"));
    }

    #[test]
    fn keep_key_type_drops_all_others() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        std::fs::write(
            &path,
            "10.0.0.1 ecdsa-sha2-nistp256 AAAA\n10.0.0.1 ssh-rsa BBBB\n10.0.0.1 ssh-ed25519 CCCC\n10.0.0.2 ssh-rsa DDDD\n",
        )
        .unwrap();

        let plan = build_plan(&[KnownHostOp::KeepKeyType {
            host: "10.0.0.1".to_string(),
            port: 22,
            key_type: "ssh-ed25519".to_string(),
        }]);
        let outcome = rewrite_at(&path, &plan).unwrap();

        assert_eq!(outcome.removed_patterns, 2);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text.trim(),
            "10.0.0.1 ssh-ed25519 CCCC\n10.0.0.2 ssh-rsa DDDD"
        );
    }

    #[test]
    fn keep_last_key_type_removes_earlier_duplicates_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        std::fs::write(
            &path,
            "10.0.0.1 ssh-ed25519 OLD\n10.0.0.1 ssh-rsa KEEP\n10.0.0.1 ssh-ed25519 NEW\n",
        )
        .unwrap();

        let plan = build_plan(&[KnownHostOp::KeepLastKeyType {
            host: "10.0.0.1".to_string(),
            port: 22,
            key_type: "ssh-ed25519".to_string(),
        }]);
        let outcome = rewrite_at(&path, &plan).unwrap();

        assert_eq!(outcome.removed_patterns, 1);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("ssh-rsa KEEP"));
        assert!(text.contains("ssh-ed25519 NEW"));
        assert!(!text.contains("ssh-ed25519 OLD"));
    }

    #[test]
    fn keep_last_keeps_the_final_line_across_multi_pattern_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        std::fs::write(
            &path,
            "a.example.com,b.example.com ssh-ed25519 OLD\na.example.com ssh-ed25519 NEW\n",
        )
        .unwrap();

        let plan = build_plan(&[KnownHostOp::KeepLastKeyType {
            host: "a.example.com".to_string(),
            port: 22,
            key_type: "ssh-ed25519".to_string(),
        }]);
        let outcome = rewrite_at(&path, &plan).unwrap();

        assert_eq!(outcome.removed_patterns, 1);
        let text = std::fs::read_to_string(&path).unwrap();
        // 第一行只摘掉 a，b 保留
        assert!(text.contains("b.example.com ssh-ed25519 OLD"));
        assert!(text.contains("a.example.com ssh-ed25519 NEW"));
    }

    #[test]
    fn validate_rejects_short_lines_and_bad_key_types() {
        let issues = validate_raw("10.0.0.1 ssh-ed25519\n10.0.0.1 not-a-key AAAA\n");

        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].line, 1);
        assert_eq!(issues[1].line, 2);
    }

    #[test]
    fn validate_accepts_markers_hash_and_comments() {
        let content = "\
# comment
@cert-authority *.example.com ssh-rsa AAAA
@revoked 10.0.0.1 ssh-ed25519 BBBB
|1|abc=|def= ssh-ed25519 CCCC
sk-ssh-ed25519@openssh.com DDDD
";
        // 最后一行只有 2 段，应当被拒
        let issues = validate_raw(content);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].line, 5);
    }

    #[test]
    fn write_raw_backs_up_and_normalizes_newlines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        std::fs::write(&path, "10.0.0.1 ssh-ed25519 AAAA\r\n").unwrap();

        let outcome = write_raw_at(&path, "10.0.0.2 ssh-ed25519 BBBB\n", false, None, false).unwrap();

        assert!(outcome.backup_path.is_some());
        assert_eq!(outcome.key_count, 1);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\r\n"), "应沿用原文件的 CRLF");
        assert!(text.contains("10.0.0.2"));
        assert_eq!(outcome.content, text, "返回内容必须是真正落盘的文本");
        assert_eq!(outcome.hash, file_io::fingerprint(&text));
    }

    #[test]
    fn write_raw_refuses_to_wipe_without_confirmation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        std::fs::write(&path, "10.0.0.1 ssh-ed25519 AAAA\n").unwrap();

        let err = write_raw_at(&path, "# only a comment\n", false, None, false).unwrap_err();
        assert!(err.contains("清空"), "错误信息应说明会清空: {err}");

        // 显式允许后才写得进去
        let outcome = write_raw_at(&path, "# only a comment\n", true, None, false).unwrap();
        assert_eq!(outcome.key_count, 0);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# only a comment\n");
    }

    #[test]
    fn write_raw_rejects_invalid_content_without_touching_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts");
        std::fs::write(&path, "10.0.0.1 ssh-ed25519 AAAA\n").unwrap();

        let err = write_raw_at(&path, "10.0.0.2 ssh-ed25519\n", false, None, false).unwrap_err();
        assert!(err.contains("第 1 行"), "应指出行号: {err}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "10.0.0.1 ssh-ed25519 AAAA\n"
        );
    }

    #[test]
    fn apply_ops_rejects_empty_plan() {
        let err = apply_ops(&[]).unwrap_err();
        assert!(err.contains("没有有效的主机"));
    }
}
