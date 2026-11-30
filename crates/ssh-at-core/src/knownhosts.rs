//! `~/.ssh/known_hosts` 解析、主机关联与记录清理。
//!
//! 设计约束（与 fork 的安全边界一致）：
//! - 只读写固定路径 `<home>/.ssh/known_hosts`，不接受前端传入的任意路径；
//! - 删除前强制备份为同目录 `known_hosts.bak-<时间戳>`，再用临时文件原子替换；
//! - 不引入新的加密依赖：本模块只解析主机名/端口/密钥类型，不计算指纹；
//! - 哈希条目（`|1|...`）无法反解主机名，既不参与匹配也不参与删除，只计数。

use crate::config::HostEntry;
use serde::{Deserialize, Serialize};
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
    /// `@cert-authority` / `@revoked` 等标记（去重）
    pub markers: Vec<String>,
    /// 命中的 SSH config 主机别名；None 表示主机列表里没有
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
    /// 不在 SSH config 里的主机数
    pub unmatched_count: usize,
    /// 哈希条目数量：不可逆，无法参与匹配
    pub hashed_count: usize,
    /// 无法解析的行数
    pub invalid_count: usize,
}

/// 删除目标：主机名 + 端口。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownHostTarget {
    pub host: String,
    pub port: u16,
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

struct ParsedEntry {
    pattern: String,
    host: String,
    port: u16,
    key_types: Vec<String>,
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
        hashed_count: 0,
        invalid_count: 0,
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
    report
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
                    entries.push(ParsedEntry {
                        pattern: display_pattern(&host, port),
                        host,
                        port,
                        key_types: vec![key_type.clone()],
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
            let matched_host = targets
                .iter()
                .find(|(target, port, _)| *target == entry.host && *port == entry.port)
                .map(|(_, _, alias)| alias.clone());

            let revoked = entry.markers.iter().any(|m| m == "@revoked");

            KnownHostEntry {
                pattern: entry.pattern,
                host: entry.host,
                port: entry.port,
                key_types: entry.key_types,
                markers: entry.markers,
                matched_host,
                revoked,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 删除
// ---------------------------------------------------------------------------

/// 从 known_hosts 中移除指定 `主机+端口` 的记录。
///
/// - 同一行里若有多个主机（逗号分隔），只摘除命中的那个，其余保留；
/// - 哈希条目不动（无法确定是否命中）；
/// - 写入前备份为 `known_hosts.bak-<YYYYMMDD-HHMMSS>`，备份失败则拒绝写入。
pub fn remove_known_hosts(targets: &[KnownHostTarget]) -> Result<RemovalOutcome, String> {
    let wanted: HashSet<(String, u16)> = targets
        .iter()
        .map(|t| (normalize_host(&t.host), t.port))
        .filter(|(host, _)| !host.is_empty())
        .collect();

    if wanted.is_empty() {
        return Err("没有有效的主机可删除".to_string());
    }

    let path = known_hosts_path().ok_or_else(|| "无法定位 ~/.ssh/known_hosts".to_string())?;
    remove_at(&path, &wanted)
}

/// 在指定路径上执行删除。抽出来是为了让单测用临时文件，绝不碰真实的 `~/.ssh/known_hosts`。
fn remove_at(path: &Path, wanted: &HashSet<(String, u16)>) -> Result<RemovalOutcome, String> {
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

    let mut output: Vec<String> = Vec::new();
    let mut remaining_keys = 0usize;

    for line in content.lines() {
        let trimmed = line.trim();

        // 空行、注释、无法解析的行：原样保留
        if trimmed.is_empty() || trimmed.starts_with('#') {
            output.push(line.to_string());
            continue;
        }

        let mut fields: Vec<&str> = trimmed.split_whitespace().collect();
        let mut marker: Option<&str> = None;
        if fields[0].starts_with('@') {
            marker = Some(fields.remove(0));
        }

        if fields.len() < 3 {
            output.push(line.to_string());
            continue;
        }

        let patterns_field = fields[0];
        // fields[1] 是密钥类型、fields[2] 是密钥本体，两者都要保留
        let remainder = fields[1..].join(" ");

        // 哈希行不参与匹配，原样保留
        if patterns_field.starts_with("|1|") || patterns_field.starts_with("|2|") {
            output.push(line.to_string());
            remaining_keys += 1;
            continue;
        }

        let patterns: Vec<&str> = patterns_field
            .split(',')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect();

        let mut kept: Vec<&str> = Vec::new();
        let mut removed_here = 0usize;

        for pattern in &patterns {
            let (host, port) = split_host_port(pattern);
            if wanted.contains(&(host, port)) {
                removed_here += 1;
                outcome.removed_patterns += 1;
            } else {
                kept.push(pattern);
            }
        }

        if removed_here == 0 {
            output.push(line.to_string());
            remaining_keys += patterns.len().max(1);
            continue;
        }

        if kept.is_empty() {
            // 整行删除
            outcome.removed_lines += 1;
            continue;
        }

        // 只摘掉部分主机，重建该行
        let head = match marker {
            Some(m) => format!("{m} "),
            None => String::new(),
        };
        output.push(format!("{}{} {}", head, kept.join(","), remainder));
        remaining_keys += kept.len();
    }

    outcome.remaining_keys = remaining_keys;

    if outcome.removed_patterns == 0 {
        outcome.skipped_reason = Some("文件里没有匹配的记录（可能已被其它工具修改）".to_string());
        return Ok(outcome);
    }

    // 备份 + 原子写
    let backup = backup_file(path)?;
    outcome.backup_path = Some(backup.display().to_string());

    let mut text = output.join(if crlf { "\r\n" } else { "\n" });
    if !text.is_empty() && !text.ends_with('\n') {
        text.push_str(if crlf { "\r\n" } else { "\n" });
    }

    atomic_write(path, &text)?;

    Ok(outcome)
}

fn backup_file(path: &Path) -> Result<PathBuf, String> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let backup = path.with_file_name(format!("known_hosts.bak-{stamp}"));
    std::fs::copy(path, &backup).map_err(|e| format!("备份 known_hosts 失败，已取消删除: {e}"))?;
    Ok(backup)
}

fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    let tmp = path.with_file_name("known_hosts.ssh-at.tmp");
    std::fs::write(&tmp, content).map_err(|e| format!("写入临时文件失败: {e}"))?;

    if std::fs::rename(&tmp, path).is_err() {
        // Windows 上 rename 不能覆盖已存在的文件
        std::fs::remove_file(path).map_err(|e| format!("替换 known_hosts 失败: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("替换 known_hosts 失败: {e}"))?;
    }

    Ok(())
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
}
