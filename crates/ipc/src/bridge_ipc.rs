//! Shared wire types and framing helpers for the local desktop bridge
//! (`rustcatch-nmhost` -> running `rustcatch.exe`). Only the current OS user can
//! reach the endpoint, and every envelope must carry the per-launch token.

use crate::protocol::BrowserBridgeRequest;
#[cfg(windows)]
use crate::task_api::BRIDGE_PIPE_NAME;
#[cfg(not(windows))]
use crate::task_api::BRIDGE_SOCKET_FILE;
use crate::task_api::{BRIDGE_TOKEN_FILE, MAX_FRAME_BYTES};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgeEnvelope {
    /// Per-launch random token written by the desktop app to `bridge_token_path()`.
    pub token: String,
    /// Instance id bound by the authenticated Native Messaging session.
    pub instance_id: String,
    /// Profile id bound by the authenticated Native Messaging session.
    pub profile_id: String,
    pub request: BrowserBridgeRequest,
}

/// Per-user directory holding the bridge token / unix socket.
pub fn bridge_state_dir() -> PathBuf {
    // Test/advanced override: isolates token and unix socket per instance.
    if let Some(dir) = std::env::var_os("RUSTCATCH_BRIDGE_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.trim().is_empty() {
                return PathBuf::from(local).join("RustCatch");
            }
        }
        std::env::temp_dir().join("RustCatch")
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("rustcatch");
            }
        }
        // macOS temp_dir() lives under /var/folders/... which easily exceeds the
        // 104-byte sun_path limit once the socket file name is appended.
        #[cfg(target_os = "macos")]
        let base = PathBuf::from("/tmp");
        #[cfg(not(target_os = "macos"))]
        let base = std::env::temp_dir();
        base.join(format!("rustcatch-{}", current_uid_hint()))
    }
}

#[cfg(not(windows))]
fn current_uid_hint() -> String {
    std::env::var("USER").unwrap_or_else(|_| "user".to_string())
}

pub fn bridge_token_path() -> PathBuf {
    bridge_state_dir().join(BRIDGE_TOKEN_FILE)
}

/// Named pipe on Windows, unix domain socket elsewhere.
pub fn bridge_endpoint() -> String {
    if let Ok(endpoint) = std::env::var("RUSTCATCH_BRIDGE_ENDPOINT") {
        if !endpoint.trim().is_empty() {
            return endpoint;
        }
    }
    #[cfg(windows)]
    {
        BRIDGE_PIPE_NAME.to_string()
    }
    #[cfg(not(windows))]
    {
        bridge_state_dir()
            .join(BRIDGE_SOCKET_FILE)
            .to_string_lossy()
            .to_string()
    }
}

/// Writes a 4-byte little-endian length prefix followed by UTF-8 JSON.
pub fn write_json_frame<W: Write, T: Serialize>(writer: &mut W, value: &T) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    if bytes.is_empty() || bytes.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("bridge frame length {} out of bounds", bytes.len()),
        ));
    }
    writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}

/// Reads one length-prefixed frame. Returns `Ok(None)` on clean EOF before any byte.
pub fn read_json_frame<R: Read>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(err),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("bridge frame length {} out of bounds", len),
        ));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    Ok(Some(payload))
}

/// Constant-time byte comparison for bridge tokens.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Parses a `DecimalU64`-style field that may arrive as a JSON string or integer.
pub fn parse_u64_field(value: &serde_json::Value) -> Option<u64> {
    value
        .as_str()
        .and_then(|text| text.parse::<u64>().ok())
        .or_else(|| value.as_u64())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_round_trip_and_bounds() {
        let mut buf = Vec::new();
        write_json_frame(&mut buf, &serde_json::json!({"ok": true})).unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        let frame = read_json_frame(&mut cursor).unwrap().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&frame).unwrap();
        assert_eq!(value["ok"], true);
        assert!(read_json_frame(&mut cursor).unwrap().is_none());

        let oversized = ((MAX_FRAME_BYTES + 1) as u32).to_le_bytes();
        let mut bad = std::io::Cursor::new(oversized.to_vec());
        assert!(read_json_frame(&mut bad).is_err());
    }

    #[test]
    fn token_comparison_is_exact() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
