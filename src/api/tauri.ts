import { invoke } from '@tauri-apps/api/core'

// Full version matching Rust backend HostEntry
export interface HostEntry {
  host: string
  /** Host 行尾的 # 注释，单独保存 */
  comment?: string
  hostname?: string
  user?: string
  port?: number
  identity_file?: string
  proxy_jump?: string
  proxy_command?: string
  forward_agent?: boolean
  strict_host_key_checking?: string
  server_alive_interval?: number
  server_alive_count_max?: number
  compression?: boolean
  connection_attempts?: number
  connect_timeout?: number
  local_forward?: string
  remote_forward?: string
  dynamic_forward?: string
  pubkey_accepted_key_types?: string
  host_key_algorithms?: string
  extra_options?: Record<string, string>
}

export interface SshConfig {
  hosts: HostEntry[]
  global_options?: Record<string, string>
}

export interface KeyInfo {
  path: string
  key_type: string
  fingerprint: string
  comment?: string
  size?: number
  created?: string
  is_encrypted: boolean
}

export interface BackupInfo {
  id: number
  timestamp: string
  file_path: string
  config_hash: string
  host_count: number
  size_bytes: number
}

// Config operations
export const loadSshConfig = (): Promise<SshConfig> =>
  invoke('load_ssh_config')

export const saveSshConfig = (config: SshConfig): Promise<void> =>
  invoke('save_ssh_config', { config })

export const serializeSshConfig = (config: SshConfig): Promise<string> =>
  invoke('serialize_ssh_config', { config })

export const parseSshConfig = (content: string): Promise<SshConfig> =>
  invoke('parse_ssh_config', { content })

export const addHost = (entry: HostEntry): Promise<void> =>
  invoke('add_host', { entry })

export const updateHost = (name: string, entry: HostEntry): Promise<void> =>
  invoke('update_host', { name, entry })

export const deleteHost = async (name: string): Promise<void> => {
  console.log('[tauri.ts deleteHost] 🔥 Invoking delete_host command with:', name)
  try {
    await invoke('delete_host', { name })
    console.log('[tauri.ts deleteHost] 🔥 Command succeeded')
  } catch (error) {
    console.error('[tauri.ts deleteHost] 🔥 Command failed with error:', error)
    throw error
  }
}

export const searchHosts = (query: string): Promise<HostEntry[]> =>
  invoke('search_hosts', { query })

// Key operations
export const scanSshKeys = (): Promise<KeyInfo[]> =>
  invoke('scan_ssh_keys')

export const getKeyFingerprint = (path: string): Promise<string> =>
  invoke('get_key_fingerprint', { path })

export const generateSshKey = (
  keyType: string,
  name: string,
  comment?: string,
  passphrase?: string,
  bits?: number
): Promise<void> =>
  invoke('generate_ssh_key', { keyType, name, comment, passphrase, bits })

export const deleteSshKey = (path: string): Promise<void> =>
  invoke('delete_ssh_key', { path })

export const readPublicKey = (privateKeyPath: string): Promise<string> =>
  invoke('read_public_key', { privateKeyPath })

// known_hosts operations（只读 ~/.ssh/known_hosts，不接受路径参数）
export interface KnownHostEntry {
  pattern: string
  host: string
  port: number
  key_types: string[]
  markers: string[]
  matched_host: string | null
  revoked: boolean
}

export interface KnownHostsReport {
  path: string
  exists: boolean
  entries: KnownHostEntry[]
  /** 唯一主机数 */
  host_count: number
  /** 密钥记录条数（文件里的有效记录数） */
  key_count: number
  matched_count: number
  unmatched_count: number
  hashed_count: number
  invalid_count: number
}

export interface KnownHostTarget {
  host: string
  port: number
}

export interface RemovalOutcome {
  removed_lines: number
  removed_patterns: number
  remaining_keys: number
  backup_path: string | null
  skipped_reason: string | null
}

export const listKnownHosts = (): Promise<KnownHostsReport> =>
  invoke('list_known_hosts')

/** 删除 known_hosts 中指定的主机记录（后端会先备份再原子写回）。 */
export const removeKnownHosts = (targets: KnownHostTarget[]): Promise<RemovalOutcome> =>
  invoke('remove_known_hosts_entries', { targets })

// Backup operations
export const listBackups = (): Promise<BackupInfo[]> =>
  invoke('list_backups')

export const restoreBackup = (backupId: number): Promise<void> =>
  invoke('restore_backup', { backupId })

export const deleteBackup = async (backupId: number): Promise<void> => {
  console.log('[tauri.ts deleteBackup] 🔥 Invoking delete_backup command with:', backupId)
  try {
    await invoke('delete_backup', { backupId })
    console.log('[tauri.ts deleteBackup] 🔥 Command succeeded')
  } catch (error) {
    console.error('[tauri.ts deleteBackup] 🔥 Command failed with error:', error)
    throw error
  }
}

// System operations
export const openConfigDir = (): Promise<void> =>
  invoke('open_config_dir')

export const getAppVersion = (): Promise<string> =>
  invoke('app_version')

// 让原生窗口标题栏跟随应用主题；'system' 表示交回系统
export const setWindowTheme = (mode: 'light' | 'dark' | 'system'): Promise<void> =>
  invoke('set_window_theme', { mode })

// Settings operations
export interface AppSettings {
  auto_backup: boolean
  backup_limit: number
  confirm_delete: boolean
  /** 点窗口关闭按钮时最小化到托盘（false = 直接退出） */
  close_to_tray: boolean
}

export const loadSettings = (): Promise<AppSettings> =>
  invoke('load_settings')

export const saveSettings = (settings: AppSettings): Promise<void> =>
  invoke('save_settings', { settings })
