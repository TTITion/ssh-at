//! `~/.ssh/known_hosts` 解析与主机关联。
//!
//! 设计约束（与 fork 的安全边界一致）：
//! - 只读固定路径 `<home>/.ssh/known_hosts`，不接受前端传入的任意路径；
//! - 只解析传入的文本，不跟随任何链接、不读取文件以外的内容；
//! - 不引入新的加密依赖：本模块只解析主机名/端口/密钥类型，不计算指纹。

use crate::config::HostEntry;
use serde::Serialize;
use std::collections::HashSet;
use std::path::PathBuf;

/// known_hosts 里的一条记录（已按主机名+端口去重）。
#[derive(Debug, Clone, Serialize)]
pub struct KnownHostEntry {
    /// 原始 pattern（已去掉 `[host]:port` 的包装）
    pub pattern: String,
    /// 归一化后的主机名（小写、去尾点）
    pub host: String,
    pub port: u16,
    pub key_type: String,
    /// `@cert-authority` / `@revoked` 等标记
    pub marker: Option<String>,
    /// 命中的 SSH config 主机别名；None 表示主机列表里没有
    pub matched_host: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct KnownHostsReport {
    pub path: String,
    pub exists: bool,
    pub entries: Vec<KnownHostEntry>,
    /// 哈希条目（`|1|salt|hash`）数量：不可逆，无法参与匹配
    pub hashed_count: usize,
    /// 无法解析或被去重的行数
    pub skipped_count: usize,
}

struct ParsedEntry {
    pattern: String,
    host: String,
    port: u16,
    key_type: String,
    marker: Option<String>,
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
        hashed_count: 0,
        skipped_count: 0,
    };

    let Some(path) = known_hosts_path() else {
        return report;
    };

    report.path = path.display().to_string();
    report.exists = path.exists();

    let Ok(content) = std::fs::read_to_string(&path) else {
        return report;
    };

    let (parsed, hashed_count, skipped_count) = parse_entries(&content);
    report.entries = link(parsed, hosts);
    report.hashed_count = hashed_count;
    report.skipped_count = skipped_count;
    report
}

/// 解析 known_hosts 文本，返回（去重后的记录, 哈希条目数, 跳过行数）。
fn parse_entries(content: &str) -> (Vec<ParsedEntry>, usize, usize) {
    let mut entries = Vec::new();
    let mut seen: HashSet<(String, u16)> = HashSet::new();
    let mut hashed_count = 0usize;
    let mut skipped_count = 0usize;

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
            skipped_count += 1;
            continue;
        }

        let patterns = fields[0];
        let key_type = fields[1].to_string();

        for pattern in patterns.split(',') {
            let pattern = pattern.trim();
            if pattern.is_empty() {
                skipped_count += 1;
                continue;
            }

            // |1|salt|hash 是不可逆的哈希主机名，只能计数
            if pattern.starts_with("|1|") || pattern.starts_with("|2|") {
                hashed_count += 1;
                continue;
            }

            let (host, port) = split_host_port(pattern);
            if host.is_empty() {
                skipped_count += 1;
                continue;
            }

            if !seen.insert((host.clone(), port)) {
                skipped_count += 1;
                continue;
            }

            entries.push(ParsedEntry {
                pattern: pattern.to_string(),
                host,
                port,
                key_type: key_type.clone(),
                marker: marker.clone(),
            });
        }
    }

    (entries, hashed_count, skipped_count)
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

            KnownHostEntry {
                pattern: entry.pattern,
                host: entry.host,
                port: entry.port,
                key_type: entry.key_type,
                marker: entry.marker,
                matched_host,
            }
        })
        .collect()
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
        let (entries, hashed, skipped) = parse_entries(content);

        assert_eq!(entries.len(), 3);
        assert_eq!(hashed, 0);
        assert_eq!(skipped, 0);
        assert_eq!(entries[0].host, "10.0.0.1");
        assert_eq!(entries[0].port, 22);
        assert_eq!(entries[1].host, "lab.example.com");
        assert_eq!(entries[1].port, 2222);
        assert_eq!(entries[2].port, 22);
    }

    #[test]
    fn hashed_entries_are_counted_not_parsed() {
        let content = "|1|abc=|def= ssh-ed25519 AAAA\n10.0.0.1 ssh-ed25519 BBBB\n";

        let (entries, hashed, _) = parse_entries(content);

        assert_eq!(entries.len(), 1);
        assert_eq!(hashed, 1);
    }

    #[test]
    fn comma_patterns_and_markers_are_handled() {
        let content = "@revoked 10.0.0.1,10.0.0.2 ssh-ed25519 AAAA\n";

        let (entries, _, _) = parse_entries(content);

        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].marker.as_deref(), Some("@revoked"));
        assert_eq!(entries[1].host, "10.0.0.2");
    }

    #[test]
    fn malformed_lines_are_skipped() {
        let content = "10.0.0.1 ssh-ed25519\n\n# comment\njunk\n";

        let (entries, hashed, skipped) = parse_entries(content);

        assert!(entries.is_empty());
        assert_eq!(hashed, 0);
        assert_eq!(skipped, 2);
    }

    #[test]
    fn duplicate_host_port_pairs_are_deduped() {
        let content = "10.0.0.1 ssh-ed25519 AAAA\n10.0.0.1 ssh-rsa BBBB\n";

        let (entries, _, skipped) = parse_entries(content);

        assert_eq!(entries.len(), 1);
        assert_eq!(skipped, 1);
    }

    #[test]
    fn links_by_alias_hostname_and_port() {
        let content = "\
10.0.0.1 ssh-ed25519 AAAA
10.0.0.2 ssh-ed25519 BBBB
[10.0.0.3]:2222 ssh-ed25519 CCCC
";
        let (parsed, _, _) = parse_entries(content);
        let hosts = vec![
            host("lab", "10.0.0.1", 22),
            host("other", "10.0.0.2", 2200),
            host("with-port", "10.0.0.3", 2222),
        ];

        let linked = link(parsed, &hosts);

        assert_eq!(linked[0].matched_host.as_deref(), Some("lab"));
        assert!(linked[1].matched_host.is_none());
        assert_eq!(linked[2].matched_host.as_deref(), Some("with-port"));
    }

    #[test]
    fn alias_itself_can_be_the_known_host_name() {
        let content = "lab ssh-ed25519 AAAA\n";
        let (parsed, _, _) = parse_entries(content);
        let hosts = vec![host("lab", "10.0.0.1", 22)];

        let linked = link(parsed, &hosts);

        assert_eq!(linked[0].matched_host.as_deref(), Some("lab"));
    }
}
