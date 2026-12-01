pub mod simple_parser;
pub mod crud;

use serde::{Deserialize, Serialize, Deserializer};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshConfig {
    pub hosts: Vec<HostEntry>,
    pub global_options: HashMap<String, String>,
}

// Simplified version for Tauri IPC - avoid nested HashMap
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostEntrySimple {
    pub host: String,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_file: Option<String>,  // PathBuf -> String
    pub proxy_jump: Option<String>,
    pub proxy_command: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshConfigSimple {
    pub hosts: Vec<HostEntrySimple>,
}

// identity_file 可能是一个路径或多个路径：
// - 旧前端/单值场景传字符串；
// - 新前端传字符串数组；
// - 缺省或空字符串视为没有配置。
fn deserialize_pathbuf_vec<'de, D>(deserializer: D) -> Result<Vec<PathBuf>, D::Error>
where
    D: Deserializer<'de>,
{
    use serde::de::Error;
    let value: Option<serde_json::Value> = Option::deserialize(deserializer)?;

    match value {
        None => Ok(Vec::new()),
        Some(serde_json::Value::String(s)) => {
            if s.is_empty() {
                Ok(Vec::new())
            } else {
                Ok(vec![PathBuf::from(s)])
            }
        }
        Some(serde_json::Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    serde_json::Value::String(s) if !s.is_empty() => out.push(PathBuf::from(s)),
                    serde_json::Value::Null => {}
                    other => {
                        return Err(D::Error::custom(format!(
                            "Expected string in identity_file array, got: {:?}",
                            other
                        )))
                    }
                }
            }
            Ok(out)
        }
        Some(v) => Err(D::Error::custom(format!(
            "Expected string or array for identity_file, got: {:?}",
            v
        ))),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostEntry {
    pub host: String,
    /// `Host` 行尾的 `#` 注释，单独保存，不进主机名
    #[serde(default)]
    pub comment: Option<String>,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    #[serde(default, deserialize_with = "deserialize_pathbuf_vec")]
    pub identity_file: Vec<PathBuf>,
    pub proxy_jump: Option<String>,
    pub proxy_command: Option<String>,
    pub forward_agent: Option<bool>,
    pub strict_host_key_checking: Option<String>,
    pub server_alive_interval: Option<u32>,
    pub server_alive_count_max: Option<u32>,
    pub compression: Option<bool>,
    pub connection_attempts: Option<u32>,
    pub connect_timeout: Option<u32>,
    pub local_forward: Option<String>,
    pub remote_forward: Option<String>,
    pub dynamic_forward: Option<String>,
    pub pubkey_accepted_key_types: Option<String>,
    pub host_key_algorithms: Option<String>,
    pub extra_options: HashMap<String, String>,
}

impl HostEntry {
    pub fn new(host: String) -> Self {
        Self {
            host,
            comment: None,
            hostname: None,
            user: None,
            port: None,
            identity_file: Vec::new(),
            proxy_jump: None,
            proxy_command: None,
            forward_agent: None,
            strict_host_key_checking: None,
            server_alive_interval: None,
            server_alive_count_max: None,
            compression: None,
            connection_attempts: None,
            connect_timeout: None,
            local_forward: None,
            remote_forward: None,
            dynamic_forward: None,
            pubkey_accepted_key_types: None,
            host_key_algorithms: None,
            extra_options: HashMap::new(),
        }
    }
}

// Re-export CRUD functions
pub use crud::{
    add_host, delete_host, load_config, load_config_sync, read_config_text, save_config,
    save_config_text, search_hosts, serialize_ssh_config, update_host, SaveOutcome,
};
