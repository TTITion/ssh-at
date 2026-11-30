use anyhow::Result;
use std::collections::HashMap;
use std::path::PathBuf;
use super::{SshConfig, HostEntry};

/// Simple line-by-line parser that doesn't use pest.
///
/// This parser must only interpret the text it is given: it deliberately does
/// not follow `Include` directives, because those paths can be supplied by the
/// frontend and would otherwise allow arbitrary local file reads.
pub fn parse_ssh_config(content: &str) -> Result<SshConfig> {
    let mut config = SshConfig {
        hosts: Vec::new(),
        global_options: HashMap::new(),
    };
    let mut current_host: Option<HostEntry> = None;

    for line in content.lines() {
        // 先切掉行尾注释，避免 `Host 2100  #备注` 把备注吞进主机名
        let (code, note) = split_inline_comment(line);
        let trimmed = code.trim();

        if trimmed.is_empty() {
            continue;
        }

        // Split on whitespace
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }

        let key = parts[0];
        let value = if parts.len() > 1 {
            parts[1..].join(" ")
        } else {
            continue;
        };

        // Check if it's a Host entry
        if key.eq_ignore_ascii_case("Host") {
            // Save previous host if exists
            if let Some(host) = current_host.take() {
                config.hosts.push(host);
            }
            let mut entry = HostEntry::new(value);
            entry.comment = note.map(|text| text.to_string());
            current_host = Some(entry);
            continue;
        }

        // Include directives are intentionally ignored. Never read files that
        // are referenced by user-supplied configuration text.
        if key.eq_ignore_ascii_case("Include") {
            continue;
        }

        // It's an option
        if let Some(ref mut host) = current_host {
            // Host-specific option
            apply_option_to_host(host, key, &value);
        } else {
            // Global option
            config.global_options.insert(key.to_string(), value);
        }
    }

    // Save last host if exists
    if let Some(host) = current_host {
        config.hosts.push(host);
    }

    Ok(config)
}

fn apply_option_to_host(host: &mut HostEntry, key: &str, value: &str) {
    match key.to_lowercase().as_str() {
        "hostname" => host.hostname = Some(value.to_string()),
        "user" => host.user = Some(value.to_string()),
        "port" => host.port = value.parse().ok(),
        "identityfile" => host.identity_file = Some(PathBuf::from(value)),
        "proxyjump" => host.proxy_jump = Some(value.to_string()),
        "proxycommand" => host.proxy_command = Some(value.to_string()),
        "forwardagent" => host.forward_agent = parse_yes_no(value),
        "stricthostkeychecking" => host.strict_host_key_checking = Some(value.to_string()),
        "serveraliveinterval" => host.server_alive_interval = value.parse().ok(),
        "serveralivecountmax" => host.server_alive_count_max = value.parse().ok(),
        "compression" => host.compression = parse_yes_no(value),
        "connectionattempts" => host.connection_attempts = value.parse().ok(),
        "connecttimeout" => host.connect_timeout = value.parse().ok(),
        "localforward" => host.local_forward = Some(value.to_string()),
        "remoteforward" => host.remote_forward = Some(value.to_string()),
        "dynamicforward" => host.dynamic_forward = Some(value.to_string()),
        "pubkeyacceptedkeytypes" => host.pubkey_accepted_key_types = Some(value.to_string()),
        "hostkeyalgorithms" => host.host_key_algorithms = Some(value.to_string()),
        _ => {
            host.extra_options.insert(key.to_string(), value.to_string());
        }
    }
}

fn parse_yes_no(value: &str) -> Option<bool> {
    match value.to_lowercase().as_str() {
        "yes" | "true" => Some(true),
        "no" | "false" => Some(false),
        _ => None,
    }
}

/// 切出行尾注释，返回 (代码段, 注释文本)。
///
/// 只有 `#` 位于行首、或紧跟在空白之后才算注释起点。这样 `Host web #备注`
/// 能剥出干净的 `web`，而 `ProxyCommand ssh -W %h:%p a#b` 里的 `#` 会被保留。
fn split_inline_comment(line: &str) -> (&str, Option<&str>) {
    let bytes = line.as_bytes();

    for (index, byte) in bytes.iter().enumerate() {
        if *byte != b'#' {
            continue;
        }
        let at_line_start = index == 0;
        let after_space = index > 0 && bytes[index - 1].is_ascii_whitespace();
        if !at_line_start && !after_space {
            continue;
        }

        let code = &line[..index];
        let comment = line[index + 1..].trim();
        return (code, if comment.is_empty() { None } else { Some(comment) });
    }

    (line, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_comment_is_not_part_of_host_name() {
        let content = "Host lab-01    #内网测试机\n  HostName 10.0.0.2\n  Port 2222\n";

        let config = parse_ssh_config(content).unwrap();

        assert_eq!(config.hosts.len(), 1);
        assert_eq!(config.hosts[0].host, "lab-01");
        assert_eq!(config.hosts[0].comment.as_deref(), Some("内网测试机"));
        assert_eq!(config.hosts[0].hostname.as_deref(), Some("10.0.0.2"));
        assert_eq!(config.hosts[0].port, Some(2222));
    }

    #[test]
    fn full_line_comments_and_blank_lines_are_skipped() {
        let content = "# 整行注释\n\n   \nHost a\n  User root\n\t# 缩进的整行注释\nHost b\n";

        let config = parse_ssh_config(content).unwrap();

        assert_eq!(config.hosts.len(), 2);
        assert_eq!(config.hosts[0].host, "a");
        assert_eq!(config.hosts[1].host, "b");
        assert!(config.hosts.iter().all(|host| host.comment.is_none()));
    }

    #[test]
    fn hash_inside_value_is_preserved() {
        let content = "Host x\n  ProxyCommand ssh -W %h:%p relay#1\n";

        let config = parse_ssh_config(content).unwrap();

        assert_eq!(
            config.hosts[0].proxy_command.as_deref(),
            Some("ssh -W %h:%p relay#1")
        );
        assert!(config.hosts[0].comment.is_none());
    }

    #[test]
    fn host_without_comment_keeps_none() {
        let config = parse_ssh_config("Host plain\n  HostName plain.example.com\n").unwrap();

        assert_eq!(config.hosts[0].host, "plain");
        assert!(config.hosts[0].comment.is_none());
    }
}
