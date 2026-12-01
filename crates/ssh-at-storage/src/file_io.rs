//! 统一的文本文件读写层。
//!
//! 这一层存在的理由是 Windows 的「文件被占用」语义：
//! 只要有别的进程打开着目标文件（记事本、VSCode、杀毒软件实时扫描），
//! `rename` 覆盖就会返回 `Access denied (os error 5)`。用户看到的
//! 「没有权限」绝大多数其实是「被占用」，所以这里做了三件事：
//!
//! 1. 写前记录快照（内容指纹 + mtime），保存时做 compare-and-swap；
//! 2. 原子替换失败时先短暂重试，躲开杀软的瞬时扫描；
//! 3. 仍然失败时用「独占打开」探测区分「被占用」和「真无权限」，
//!    并给出可执行的中文提示，前端按 `code` 分别处理。
//!
//! 路径由调用方给出且必须来自固定位置，本模块不接受任意路径。

use serde::Serialize;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 失败原因分类，前端按 `code` 决定交互（重试 / 强制写入 / 重新加载）。
#[derive(Debug, Clone, Serialize)]
pub struct FileError {
    pub code: String,
    pub message: String,
    pub path: String,
    pub hint: Option<String>,
}

impl FileError {
    pub fn new(code: &str, message: impl Into<String>, path: &Path, hint: Option<&str>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            path: path.display().to_string(),
            hint: hint.map(str::to_string),
        }
    }

    pub fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| {
            format!(r#"{{"code":"IO_ERROR","message":"{}"}}"#, self.message)
        })
    }
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 沿用项目里 ValidationError 的约定：错误字符串是 JSON，
        // 前端解析后按 code 查翻译。
        write!(f, "{}", self.json())
    }
}

impl std::error::Error for FileError {}

pub type FileResult<T> = Result<T, FileError>;

/// 一次读取的快照，`hash` 用于保存时的冲突检测。
#[derive(Debug, Clone, Serialize)]
pub struct TextSnapshot {
    pub path: String,
    pub exists: bool,
    pub content: String,
    pub hash: String,
    pub mtime_ms: u64,
    pub readonly: bool,
}

/// 写入结果；`hash` 是**落盘后**的指纹，前端要拿它更新基准。
#[derive(Debug, Clone, Serialize)]
pub struct WriteReport {
    pub path: String,
    pub hash: String,
    pub bytes: usize,
    pub mtime_ms: u64,
}

/// 内容指纹（FNV-1a 64）。只用于「有没有被外部改过」，不做安全用途。
pub fn fingerprint(content: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in content.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn mtime_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0)
        })
}

fn is_readonly(meta: &fs::Metadata) -> bool {
    meta.permissions().readonly()
}

/// 读取文件；不存在时返回 `exists: false` 而不是错误（首次创建是正常场景）。
pub fn read_text(path: &Path) -> FileResult<TextSnapshot> {
    match fs::metadata(path) {
        Ok(meta) => {
            let content = fs::read_to_string(path).map_err(|e| classify(&e, path))?;
            Ok(TextSnapshot {
                path: path.display().to_string(),
                exists: true,
                hash: fingerprint(&content),
                content,
                mtime_ms: mtime_ms(&meta),
                readonly: is_readonly(&meta),
            })
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(TextSnapshot {
            path: path.display().to_string(),
            exists: false,
            content: String::new(),
            hash: String::new(),
            mtime_ms: 0,
            readonly: false,
        }),
        Err(e) => Err(classify(&e, path)),
    }
}

/// 写入文本。
///
/// - `expect_hash`：`Some(h)` 时要求磁盘当前指纹等于 `h`，否则返回 `CONFLICT`；
///   传 `None` 表示不做冲突检测（程序内部增删改用）。
/// - `force`：跳过原子替换，直接截断写入。对方以「共享读」方式打开时能成功，
///   代价是失去原子性；只在用户明确选择「强制写入」时使用。
pub fn write_text(
    path: &Path,
    content: &str,
    expect_hash: Option<&str>,
    force: bool,
) -> FileResult<WriteReport> {
    let current = read_text(path)?;

    if let Some(expected) = expect_hash {
        if !expected.is_empty() && current.exists && current.hash != expected {
            return Err(FileError::new(
                "CONFLICT",
                "文件已被外部修改，未写入",
                path,
                Some("选择「重新加载」查看磁盘最新内容，或「覆盖」用当前编辑内容写入"),
            ));
        }
    }

    if current.readonly {
        return Err(FileError::new(
            "PERMISSION_DENIED",
            "文件是只读的，无法写入",
            path,
            Some("右键文件 → 属性 → 取消「只读」后再试"),
        ));
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| classify(&e, path))?;
    }

    if force {
        write_in_place(path, content)?;
        return finish(path, content);
    }

    let temp = temp_sibling(path);
    // 先完整写入并 fsync 再 rename：rename 只保证目录项原子切换，
    // 不保证数据已落盘，掉电/崩溃后可能得到空文件。
    if let Err(e) = write_and_sync(&temp, content) {
        let _ = fs::remove_file(&temp);
        return Err(classify(&e, path));
    }

    // 二次校验：从开头读取快照到真正 rename 之间，若外部改了文件就拒绝覆盖。
    // 无法彻底消除 TOCTOU，但把「读-比」与「写」之间的窗口压到最小。
    let latest = read_text(path)?;
    if latest.exists != current.exists
        || latest.hash != current.hash
        || latest.mtime_ms != current.mtime_ms
    {
        let _ = fs::remove_file(&temp);
        return Err(FileError::new(
            "CONFLICT",
            "文件在保存过程中被外部修改，未覆盖",
            path,
            Some("重新加载查看磁盘最新内容后再保存"),
        ));
    }

    // 杀毒软件/索引器会在文件刚写入时短暂持有句柄，重试几次通常就过了。
    let mut last: Option<std::io::Error> = None;
    for attempt in 0..4 {
        match fs::rename(&temp, path) {
            Ok(()) => return finish(path, content),
            Err(e) => {
                last = Some(e);
                if attempt < 3 {
                    std::thread::sleep(Duration::from_millis(150));
                }
            }
        }
    }

    let _ = fs::remove_file(&temp);
    Err(classify(
        &last.unwrap_or_else(|| std::io::Error::other("rename failed")),
        path,
    ))
}

/// 写入并强制刷盘，确保 rename 前数据已真正落到磁盘。
fn write_and_sync(path: &Path, content: &str) -> std::io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()
}

fn write_in_place(path: &Path, content: &str) -> FileResult<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .map_err(|e| classify(&e, path))?;
    file.write_all(content.as_bytes())
        .map_err(|e| classify(&e, path))?;
    file.flush().map_err(|e| classify(&e, path))?;
    Ok(())
}

fn finish(path: &Path, content: &str) -> FileResult<WriteReport> {
    let meta = fs::metadata(path).map_err(|e| classify(&e, path))?;
    Ok(WriteReport {
        path: path.display().to_string(),
        hash: fingerprint(content),
        bytes: content.len(),
        mtime_ms: mtime_ms(&meta),
    })
}

/// 临时文件放在目标同目录（保证 rename 不跨卷），名字带 pid 与时间戳，
/// 避免两个保存请求同时写同一个 `config.tmp`。
fn temp_sibling(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    path.with_file_name(format!(".{name}.{}.{stamp}.tmp", std::process::id()))
}

/// 写前预检：能否独占打开。用于在删除/保存前提前告知「被占用」。
pub fn probe_writable(path: &Path) -> FileResult<()> {
    if !path.exists() {
        // 文件不存在：检查父目录能不能写。
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        return match fs::metadata(parent) {
            Ok(meta) if meta.permissions().readonly() => Err(FileError::new(
                "PERMISSION_DENIED",
                "所在目录不可写",
                parent,
                None,
            )),
            Ok(_) => Ok(()),
            Err(e) => Err(classify(&e, parent)),
        };
    }

    if fs::metadata(path).map(|m| is_readonly(&m)).unwrap_or(false) {
        return Err(FileError::new(
            "PERMISSION_DENIED",
            "文件是只读的",
            path,
            Some("右键文件 → 属性 → 取消「只读」"),
        ));
    }

    match exclusive_open(path) {
        Ok(_) => Ok(()),
        Err(e) => Err(classify(&e, path)),
    }
}

#[cfg(windows)]
fn exclusive_open(path: &Path) -> std::io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const NO_SHARING: u32 = 0;
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(NO_SHARING)
        .open(path)
}

#[cfg(not(windows))]
fn exclusive_open(path: &Path) -> std::io::Result<fs::File> {
    fs::OpenOptions::new().read(true).write(true).open(path)
}

#[cfg(windows)]
fn occupied(path: &Path) -> bool {
    // 独占打开失败且错误码是 5/32/33，说明有别的句柄握着它。
    match exclusive_open(path) {
        Ok(_) => false,
        Err(e) => matches!(e.raw_os_error(), Some(5) | Some(32) | Some(33)),
    }
}

#[cfg(not(windows))]
fn occupied(_path: &Path) -> bool {
    false
}

/// 把 io 错误翻译成带处理建议的结构化错误。
pub fn classify(err: &std::io::Error, path: &Path) -> FileError {
    let raw = err.raw_os_error();

    if matches!(raw, Some(5) | Some(32) | Some(33)) && occupied(path) {
        return FileError::new(
            "FILE_LOCKED",
            "文件正被其它程序占用",
            path,
            Some("常见占用者：记事本、VSCode、杀毒软件。关闭后点「重试」，或选择「强制写入」"),
        );
    }

    match err.kind() {
        ErrorKind::PermissionDenied => FileError::new(
            "PERMISSION_DENIED",
            "没有写入权限",
            path,
            Some("检查文件属性与账户权限"),
        ),
        ErrorKind::NotFound => FileError::new("PATH_NOT_FOUND", "路径不存在", path, None),
        ErrorKind::AlreadyExists => {
            FileError::new("ALREADY_EXISTS", "目标已存在", path, None)
        }
        _ => {
            let message = match raw {
                Some(112) => "磁盘空间不足".to_string(),
                Some(206) => "文件名或路径过长".to_string(),
                _ => err.to_string(),
            };
            let code = if raw == Some(112) { "DISK_FULL" } else { "IO_ERROR" };
            FileError::new(code, message, path, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_changes_with_content() {
        assert_ne!(fingerprint("a"), fingerprint("b"));
        assert_eq!(fingerprint("same"), fingerprint("same"));
        assert_eq!(fingerprint("").len(), 16);
    }

    #[test]
    fn read_missing_file_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing");
        let snap = read_text(&path).unwrap();
        assert!(!snap.exists);
        assert!(snap.content.is_empty());
    }

    #[test]
    fn write_then_read_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config");
        let report = write_text(&path, "Host a\n", None, false).unwrap();
        assert_eq!(report.hash, fingerprint("Host a\n"));
        let snap = read_text(&path).unwrap();
        assert_eq!(snap.content, "Host a\n");
        assert_eq!(snap.hash, report.hash);
    }

    #[test]
    fn conflict_is_reported_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config");
        write_text(&path, "old", None, false).unwrap();

        let err = write_text(&path, "new", Some("deadbeef"), false).unwrap_err();
        assert_eq!(err.code, "CONFLICT");
        assert_eq!(read_text(&path).unwrap().content, "old");
    }

    #[test]
    fn matching_hash_allows_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config");
        write_text(&path, "old", None, false).unwrap();
        let hash = read_text(&path).unwrap().hash;

        write_text(&path, "new", Some(&hash), false).unwrap();
        assert_eq!(read_text(&path).unwrap().content, "new");
    }

    #[test]
    fn force_write_bypasses_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config");
        write_text(&path, "old", None, false).unwrap();
        write_text(&path, "forced", None, true).unwrap();
        assert_eq!(read_text(&path).unwrap().content, "forced");
    }

    #[test]
    fn temp_files_are_cleaned_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config");
        write_text(&path, "x", None, false).unwrap();
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "临时文件未清理: {leftovers:?}");
    }
}
