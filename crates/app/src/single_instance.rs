//! Single-instance lock and "second launch wakes existing window" support.

use mdm_ipc::{
    BRIDGE_PIPE_NAME, BridgeEnvelope, BrowserBridgeRequest, BrowserBridgeResponse,
    PROTOCOL_VERSION_V1, RUSTCATCH_EXTENSION_ID, bridge_endpoint, bridge_token_path,
    read_json_frame, write_json_frame,
};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    pub path: PathBuf,
}

/// `File::try_lock` maps to LockFileEx on Windows and flock on unix. The guard
/// must be kept alive for the whole process lifetime.
pub fn acquire(state_dir: &Path) -> Result<InstanceLock, String> {
    std::fs::create_dir_all(state_dir)
        .map_err(|err| format!("创建状态目录失败 {}: {}", state_dir.display(), err))?;
    let path = state_dir.join("instance.lock");
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|err| format!("打开单实例锁失败: {}", err))?;
    match file.try_lock() {
        Ok(()) => Ok(InstanceLock {
            _file: file,
            path,
        }),
        Err(_) => Err("另一个 RustCatch 实例已在运行".to_string()),
    }
}

trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

fn open_stream(endpoint: &str) -> std::io::Result<Box<dyn ReadWrite>> {
    let mut last_err = None;
    for _ in 0..25 {
        #[cfg(windows)]
        let opened: std::io::Result<Box<dyn ReadWrite>> = OpenOptions::new()
            .read(true)
            .write(true)
            .open(endpoint)
            .map(|file| Box::new(file) as Box<dyn ReadWrite>);
        #[cfg(unix)]
        let opened: std::io::Result<Box<dyn ReadWrite>> =
            std::os::unix::net::UnixStream::connect(endpoint)
                .map(|stream| Box::new(stream) as Box<dyn ReadWrite>);
        match opened {
            Ok(stream) => return Ok(stream),
            Err(err) => {
                last_err = Some(err);
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("bridge endpoint unavailable")))
}

/// Asks the already-running instance to show its main window.
pub fn request_existing_instance_show() -> Result<BrowserBridgeResponse, String> {
    let token = std::fs::read_to_string(bridge_token_path())
        .map_err(|_| "找不到运行实例的桥接令牌".to_string())?
        .trim()
        .to_string();
    let mut stream = open_stream(&bridge_endpoint()).map_err(|err| err.to_string())?;
    let envelope = BridgeEnvelope {
        token,
        instance_id: "cli".to_string(),
        profile_id: "default".to_string(),
        request: BrowserBridgeRequest {
            version: PROTOCOL_VERSION_V1,
            request_id: format!("show-{}", std::process::id()),
            idempotency_key: String::new(),
            op: "app.command".to_string(),
            payload: serde_json::json!({"command": "show-window", "args": {}}),
        },
    };
    write_json_frame(&mut stream, &envelope).map_err(|err| err.to_string())?;
    let raw = read_json_frame(&mut stream)
        .map_err(|err| err.to_string())?
        .ok_or_else(|| "运行实例未返回响应".to_string())?;
    serde_json::from_slice::<BrowserBridgeResponse>(&raw).map_err(|err| err.to_string())
}

/// Returns true when a fixed extension id is embedded (sanity check for docs/tests).
pub fn extension_id_is_pinned() -> bool {
    RUSTCATCH_EXTENSION_ID.len() == 32 && BRIDGE_PIPE_NAME.starts_with(r"\\.\pipe\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_launch_is_rejected_while_lock_is_held() {
        let dir = std::env::temp_dir().join(format!("rc-lock-{}", uuid::Uuid::new_v4()));
        let first = acquire(&dir).expect("first instance acquires");
        assert!(first.path.exists());
        let second = acquire(&dir);
        assert!(second.is_err(), "second instance must be rejected");
        assert!(second.unwrap_err().contains("另一个"));
        drop(first);
        let third = acquire(&dir);
        assert!(third.is_ok(), "lock must be released on drop");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn defaults_are_pinned() {
        assert!(extension_id_is_pinned());
    }
}
