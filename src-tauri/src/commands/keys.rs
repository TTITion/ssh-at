use ssh_at_core::keys::{KeyInfo, KeyType};
use std::path::PathBuf;

/// Resolve a user-supplied key path and ensure it stays inside one of the
/// application's own key directories. Symlinks are resolved first, so a link
/// pointing outside the allowlist is rejected.
fn validate_key_path(raw: &str) -> Result<PathBuf, String> {
    if raw.trim().is_empty() {
        return Err("Key path cannot be empty".to_string());
    }

    let candidate = std::fs::canonicalize(raw)
        .map_err(|e| format!("Invalid key path: {}", e))?;

    let home = dirs::home_dir()
        .ok_or_else(|| "Failed to get home directory".to_string())?;

    let allowed_roots = [home.join(".ssh"), home.join(".ssh-at").join("creds")];
    let allowed = allowed_roots.iter().any(|root| {
        std::fs::canonicalize(root)
            .map(|canonical| candidate.starts_with(canonical))
            .unwrap_or(false)
    });

    if !allowed {
        return Err("Key path must be inside ~/.ssh or ~/.ssh-at/creds".to_string());
    }

    Ok(candidate)
}

fn public_key_path_for(private_key: &std::path::Path) -> PathBuf {
    let mut value = private_key.as_os_str().to_os_string();
    value.push(".pub");
    PathBuf::from(value)
}

#[tauri::command]
pub async fn scan_ssh_keys() -> Result<Vec<KeyInfo>, String> {
    eprintln!("[COMMAND] scan_ssh_keys called");

    // Spawn a thread with large stack directly (not through tokio spawn_blocking)
    let (tx, rx) = std::sync::mpsc::channel();

    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024) // 64MB stack
        .spawn(move || {
            eprintln!("[COMMAND] In 64MB stack thread");
            let result = ssh_at_core::keys::scan_keys_sync();
            tx.send(result).ok();
        })
        .map_err(|e| format!("Failed to spawn thread: {}", e))?;

    match rx.recv() {
        Ok(Ok(keys)) => {
            eprintln!("[COMMAND] Successfully scanned {} keys", keys.len());
            Ok(keys)
        }
        Ok(Err(e)) => {
            eprintln!("[COMMAND] scan_keys error: {}", e);
            Err(e.to_string())
        }
        Err(e) => {
            eprintln!("[COMMAND] channel recv error: {}", e);
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn get_key_fingerprint(path: String) -> Result<String, String> {
    let validated = validate_key_path(&path)?;
    ssh_at_core::keys::get_fingerprint(&validated.to_string_lossy())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn generate_ssh_key(
    key_type: KeyType,
    name: String,
    comment: Option<String>,
    passphrase: Option<String>,
    bits: Option<u32>,
) -> Result<(), String> {
    eprintln!("[COMMAND] generate_ssh_key called");
    eprintln!("[COMMAND]   key_type: {:?}", key_type);
    eprintln!("[COMMAND]   name: {}", name);
    eprintln!("[COMMAND]   comment: {:?}", comment);
    eprintln!("[COMMAND]   passphrase: {:?}", passphrase.as_ref().map(|_| "***"));
    eprintln!("[COMMAND]   bits: {:?}", bits);

    // Validate name to prevent path traversal
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("Key name cannot contain path separators or ..".to_string());
    }
    if name.trim().is_empty() {
        return Err("Key name cannot be empty".to_string());
    }

    // Create ~/.ssh-at/creds/ directory if it doesn't exist
    let home = dirs::home_dir()
        .ok_or("Failed to get home directory")?;
    let creds_dir = home.join(".ssh-at").join("creds");

    if !creds_dir.exists() {
        std::fs::create_dir_all(&creds_dir)
            .map_err(|e| format!("Failed to create directory {}: {}", creds_dir.display(), e))?;
        // 私钥目录按 ~/.ssh 惯例收紧到 0700（仅 Unix 生效）
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&creds_dir, std::fs::Permissions::from_mode(0o700));
        }
    }

    // Build full path
    let path = creds_dir.join(&name);
    if path.exists() {
        return Err(format!("密钥文件已存在：{}，请换一个名称", name));
    }
    let path_str = path.to_str().ok_or("Invalid path")?;

    eprintln!("[COMMAND]   full path: {}", path_str);

    let result = ssh_at_core::keys::generate_key(key_type, path_str, comment.as_deref(), passphrase.as_deref(), bits)
        .await
        .map_err(|e| e.to_string());

    match &result {
        Ok(_) => eprintln!("[COMMAND] generate_ssh_key succeeded"),
        Err(e) => eprintln!("[COMMAND] generate_ssh_key failed: {}", e),
    }

    result
}

#[tauri::command]
pub async fn delete_ssh_key(path: String) -> Result<(), String> {
    eprintln!("[COMMAND] delete_ssh_key called");
    eprintln!("[COMMAND]   path: {}", path);

    // Resolve symlinks and reject anything outside the application key directories.
    let private_key_path = validate_key_path(&path)?;
    if !private_key_path.is_file() {
        return Err(format!("Path is not a file: {}", path));
    }

    let public_key_path = public_key_path_for(&private_key_path);
    let validated_public_key_path = if public_key_path.exists() {
        Some(validate_key_path(&public_key_path.to_string_lossy())?)
    } else {
        None
    };

    // 先删公钥再删私钥：若公钥删除失败就中止，私钥仍在，
    // 不会留下「私钥已删、公钥残留」的孤儿 .pub。
    if let Some(public_key_path) = validated_public_key_path {
        std::fs::remove_file(&public_key_path)
            .map_err(|e| format!("Failed to delete public key {}: {}", public_key_path.display(), e))?;
        eprintln!("[COMMAND]   Deleted public key: {}", public_key_path.display());
    } else {
        eprintln!("[COMMAND]   Public key not found (skipped)");
    }

    std::fs::remove_file(&private_key_path)
        .map_err(|e| format!("Failed to delete private key {}: {}", path, e))?;
    eprintln!("[COMMAND]   Deleted private key: {}", private_key_path.display());

    eprintln!("[COMMAND] delete_ssh_key succeeded");
    Ok(())
}

#[tauri::command]
pub async fn read_public_key(private_key_path: String) -> Result<String, String> {
    let private_key = validate_key_path(&private_key_path)?;
    let public_key_path = public_key_path_for(&private_key);
    if !public_key_path.is_file() {
        return Err(format!("公钥文件不存在：{}", public_key_path.display()));
    }
    let validated = validate_key_path(&public_key_path.to_string_lossy())?;

    std::fs::read_to_string(&validated)
        .map_err(|e| format!("Failed to read public key {}: {}", validated.display(), e))
}
