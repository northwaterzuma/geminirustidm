//! `rustcatch-cli` command parser and exit-code mapper:
//! 0 = Accepted/Query Ok, 2 = Invalid Arguments, 3 = Service Unreachable,
//! 4 = Permission/Context Error, 5 = State/Revision Conflict, 10 = Execution Failed.

use mdm_ipc::{ErrorCode, RUSTCATCH_EXTENSION_ID};
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;

pub const NATIVE_HOST_NAME: &str = "com.rustcatch.bridge";

pub fn map_error_to_exit_code(code: ErrorCode) -> i32 {
    match code {
        ErrorCode::InvalidRequest | ErrorCode::UnsupportedVersion | ErrorCode::TooLarge => 2,
        ErrorCode::PermissionDenied | ErrorCode::ContextExpired | ErrorCode::AuthRequired | ErrorCode::AuthRejected => 4,
        ErrorCode::InvalidState
        | ErrorCode::IdempotencyConflict
        | ErrorCode::RevisionConflict
        | ErrorCode::LeaseExpired
        | ErrorCode::AlreadyCommitted => 5,
        _ => 10,
    }
}

/// Generates platform-specific Native Messaging host manifest JSON (`com.rustcatch.bridge.json`).
pub fn generate_native_host_manifest(host_exe_abs_path: &str, allowed_extension_ids: &[String]) -> serde_json::Value {
    let origins: Vec<String> = allowed_extension_ids
        .iter()
        .map(|id| format!("chrome-extension://{}/", id.trim_matches('/')))
        .collect();
    serde_json::json!({
        "name": NATIVE_HOST_NAME,
        "description": "RustCatch Native Messaging Host Bridge",
        "path": host_exe_abs_path,
        "type": "stdio",
        "allowed_origins": origins
    })
}

/// Directory holding `com.rustcatch.bridge.json` for the current user.
pub fn native_host_manifest_dir() -> PathBuf {
    #[cfg(windows)]
    {
        let base = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join("RustCatch").join("NativeMessagingHosts")
    }
    #[cfg(not(windows))]
    {
        let base = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join(".config").join("rustcatch").join("NativeMessagingHosts")
    }
}

pub fn native_host_manifest_path() -> PathBuf {
    native_host_manifest_dir().join("com.rustcatch.bridge.json")
}

/// Registry keys (Windows) that point Chrome / Edge at the native host manifest.
pub fn registry_keys() -> Vec<String> {
    #[cfg(windows)]
    {
        vec![
            format!(r"HKCU\Software\Google\Chrome\NativeMessagingHosts\{}", NATIVE_HOST_NAME),
            format!(r"HKCU\Software\Microsoft\Edge\NativeMessagingHosts\{}", NATIVE_HOST_NAME),
        ]
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Writes the native host manifest for the pinned RustCatch extension ID and
/// registers it for Chrome and Edge (Windows registry). Returns a summary JSON.
pub fn install_native_host(host_exe: &Path, manifest_path: &Path) -> Result<serde_json::Value, String> {
    if !host_exe.is_file() {
        return Err(format!(
            "找不到 Native Host 可执行文件: {}（请先解压完整发布包，或用 --host-exe 指定 rustcatch-nmhost.exe）",
            host_exe.display()
        ));
    }
    let abs = host_exe
        .canonicalize()
        .map_err(|err| format!("解析 Native Host 路径失败 {}: {}", host_exe.display(), err))?;
    let manifest = generate_native_host_manifest(
        &abs.to_string_lossy(),
        &[RUSTCATCH_EXTENSION_ID.to_string()],
    );
    if let Some(parent) = manifest_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("创建清单目录失败 {}: {}", parent.display(), err))?;
    }
    let manifest_text = serde_json::to_string_pretty(&manifest)
        .map_err(|err| format!("序列化 Native Host 清单失败: {}", err))?;
    std::fs::write(manifest_path, manifest_text)
        .map_err(|err| format!("写入清单失败 {}: {}", manifest_path.display(), err))?;

    let manifest_str = manifest_path.to_string_lossy().to_string();
    #[cfg(windows)]
    let mut registered_keys: Vec<String> = Vec::new();
    #[cfg(not(windows))]
    let registered_keys: Vec<String> = Vec::new();
    #[cfg(windows)]
    {
        for key in registry_keys() {
            let output = Command::new("reg")
                .args(["add", &key, "/ve", "/t", "REG_SZ", "/d", &manifest_str, "/f"])
                .output()
                .map_err(|err| format!("调用 reg add 失败 ({}): {}", key, err))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(format!("写入注册表失败 {}: {}", key, stderr.trim()));
            }
            registered_keys.push(key);
        }
    }

    Ok(serde_json::json!({
        "status": "registered",
        "native_host": NATIVE_HOST_NAME,
        "host_exe": abs.to_string_lossy(),
        "manifest_path": manifest_str,
        "extension_id": RUSTCATCH_EXTENSION_ID,
        "allowed_origins": [format!("chrome-extension://{}/", RUSTCATCH_EXTENSION_ID)],
        "registry_keys": registered_keys
    }))
}

/// Removes registry entries written by `install_native_host` and deletes the manifest.
pub fn uninstall_native_host(manifest_path: &Path) -> Result<serde_json::Value, String> {
    #[cfg(windows)]
    let mut removed_keys: Vec<String> = Vec::new();
    #[cfg(not(windows))]
    let removed_keys: Vec<String> = Vec::new();
    #[cfg(windows)]
    {
        for key in registry_keys() {
            let output = Command::new("reg")
                .args(["delete", &key, "/f"])
                .output()
                .map_err(|err| format!("调用 reg delete 失败 ({}): {}", key, err))?;
            if output.status.success() {
                removed_keys.push(key);
            }
        }
    }
    let manifest_removed = std::fs::remove_file(manifest_path).is_ok();
    Ok(serde_json::json!({
        "status": "unregistered",
        "removed_registry_keys": removed_keys,
        "manifest_removed": manifest_removed
    }))
}
