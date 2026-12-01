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
  /** config / known_hosts */
  kind: 'config' | 'known_hosts'
}

/** 后端返回的结构化文件错误（写入被占用、冲突、无权限等）。 */
export interface AppError {
  code: string
  message: string
  path?: string
  hint?: string
}

/** 后端错误是一个 JSON 字符串；解析不出来就当作普通文本。 */
export function parseAppError(error: unknown): AppError {
  const text = error instanceof Error ? error.message : String(error)
  try {
    const parsed = JSON.parse(text)
    if (parsed && typeof parsed.code === 'string') {
      return {
        code: parsed.code,
        message: parsed.message ?? text,
        path: parsed.path,
        hint: parsed.hint ?? undefined,
      }
    }
  } catch {
    // not JSON
  }
  return { code: 'UNKNOWN', message: text }
}

/** 编辑器读取的文本快照。 */
export interface TextSnapshot {
  path: string
  exists: boolean
  content: string
  hash: string
  mtime_ms: number
  readonly: boolean
}

/** 编辑器保存结果；content 是规范化后真正落盘的内容。 */
export interface SaveOutcome {
  path: string
  content: string
  hash: string
  backup_path: string | null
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

/** 读取 config 原文（编辑器用，一次 IPC 拿到内容 + 指纹）。 */
export const readConfigText = (): Promise<TextSnapshot> =>
  invoke('read_config_text')

/** 保存编辑器里的 config；expectHash 用于冲突检测，force 表示强制写入。 */
export const saveConfigText = (
  content: string,
  expectHash?: string,
  force = false,
): Promise<SaveOutcome> =>
  invoke('save_config_text', { content, expectHash, force })

export const addHost = (entry: HostEntry): Promise<void> =>
  invoke('add_host', { entry })

export const updateHost = (name: string, entry: HostEntry): Promise<void> =>
  invoke('update_host', { name, entry })

export const deleteHost = (name: string): Promise<void> =>
  invoke('delete_host', { name })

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

// known_hosts operations（只读写 ~/.ssh/known_hosts，不接受路径参数）
export interface KnownHostEntry {
  pattern: string
  host: string
  port: number
  /** 该主机记录过的密钥类型（去重） */
  key_types: string[]
  /** 该主机的密钥记录条数（同类型重复会重复计入） */
  key_count: number
  /** 出现超过一次的密钥类型 */
  duplicate_types: string[]
  markers: string[]
  /** 引用这条记录的所有别名（同一目标可能配了 tt / ttp） */
  matched_hosts: string[]
  matched_host: string | null
  revoked: boolean
}

/** 单个 SSH config 主机的信任状态（后端按主机独立判定）。 */
export interface HostTrust {
  host: string
  hostname: string
  port: number
  seen: boolean
  record_count: number
  key_types: string[]
  duplicate: boolean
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
  multi_key_count: number
  duplicate_key_count: number
  revoked_count: number
  hashed_count: number
  invalid_count: number
  /** 每个 SSH config 主机的信任状态 */
  trust: HostTrust[]
}

export interface KnownHostTarget {
  host: string
  port: number
  /** 不传 = 删除该主机全部记录 */
  key_type?: string
}

/** 精细化操作：整机删除 / 按类型删除 / 仅保留某类型 / 同类型只留最后一条 */
export type KnownHostOp =
  | { kind: 'removeHost'; host: string; port: number }
  | { kind: 'removeKeyType'; host: string; port: number; keyType: string }
  | { kind: 'keepKeyType'; host: string; port: number; keyType: string }
  | { kind: 'keepLastKeyType'; host: string; port: number; keyType: string }

export interface RemovalOutcome {
  removed_lines: number
  removed_patterns: number
  remaining_keys: number
  backup_path: string | null
  skipped_reason: string | null
}

export interface RawFile {
  path: string
  exists: boolean
  content: string
  /** 内容指纹，保存时作为冲突检测基准 */
  hash: string
  readonly: boolean
}

export interface WriteOutcome {
  backup_path: string | null
  line_count: number
  key_count: number
  /** 真正落盘的文本（换行风格已规范化） */
  content: string
  /** 落盘后的指纹，作为下一次保存的冲突基准 */
  hash: string
}

export const listKnownHosts = (): Promise<KnownHostsReport> =>
  invoke('list_known_hosts')

/** 删除 known_hosts 中指定的主机记录（后端会先备份再原子写回）。 */
export const removeKnownHosts = (targets: KnownHostTarget[]): Promise<RemovalOutcome> =>
  invoke('remove_known_hosts_entries', { targets })

/** 精细化改写 known_hosts（按密钥类型瘦身、同类型去重等）。 */
export const modifyKnownHosts = (ops: KnownHostOp[]): Promise<RemovalOutcome> =>
  invoke('modify_known_hosts_entries', { ops })

/** 读取 known_hosts 原文（配置编辑器用）。 */
export const readKnownHostsText = (): Promise<RawFile> =>
  invoke('read_known_hosts_text')

/** 覆盖写入 known_hosts 原文；会清空全部记录时须显式 allowEmpty。 */
export const writeKnownHostsText = (
  content: string,
  allowEmpty: boolean,
  expectHash?: string,
  force = false,
): Promise<WriteOutcome> =>
  invoke('write_known_hosts_text', { content, allowEmpty, expectHash, force })

// Backup operations
export const listBackups = (): Promise<BackupInfo[]> =>
  invoke('list_backups')

export const restoreBackup = (backupId: number): Promise<void> =>
  invoke('restore_backup', { backupId })

export const deleteBackup = (backupId: number): Promise<void> =>
  invoke('delete_backup', { backupId })

// System operations
export const openConfigDir = (): Promise<void> =>
  invoke('open_config_dir')

export const getAppVersion = (): Promise<string> =>
  invoke('app_version')

/** 用默认浏览器打开仓库/反馈页（后端有白名单）。 */
export const openExternalUrl = (url: string): Promise<void> =>
  invoke('open_external_url', { url })

// 让原生窗口标题栏跟随应用主题；'system' 表示交回系统
export const setWindowTheme = (mode: 'light' | 'dark' | 'system'): Promise<void> =>
  invoke('set_window_theme', { mode })

export interface SessionLaunch {
  /** windows-terminal / console / direct */
  terminal: string
  fell_back: boolean
  message: string | null
}

/** 在新终端里打开 `ssh <alias>`（不经过 shell）。 */
export const openSshSession = (
  alias: string,
  terminal?: string
): Promise<SessionLaunch> =>
  invoke('open_ssh_session', { alias, terminal })

// Settings operations
export type TerminalPreference = 'auto' | 'wt' | 'console'

export interface AppSettings {
  auto_backup: boolean
  backup_limit: number
  confirm_delete: boolean
  /** 点窗口关闭按钮时最小化到托盘（false = 直接退出） */
  close_to_tray: boolean
  /** 「连接」时用哪个终端 */
  terminal: TerminalPreference
}

export const loadSettings = (): Promise<AppSettings> =>
  invoke('load_settings')

export const saveSettings = (settings: AppSettings): Promise<void> =>
  invoke('save_settings', { settings })
