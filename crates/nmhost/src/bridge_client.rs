//! Blocking client used by `rustcatch-nmhost` to forward browser-handoff
//! operations to the running desktop app over the local bridge endpoint.

use mdm_ipc::*;
use std::io::{Read, Write};
use std::path::PathBuf;

/// Forwards one already-authenticated request to the desktop app.
pub trait DesktopBridgeClient: Send {
    fn forward(
        &mut self,
        instance_id: &str,
        profile_id: &str,
        request: &BrowserBridgeRequest,
    ) -> Result<BrowserBridgeResponse, ErrorDetail>;
}

/// Connects to the desktop app's named pipe (Windows) / unix socket and performs
/// one request/response exchange with the per-launch bridge token.
pub struct LocalDesktopBridge {
    pub endpoint: String,
    pub token_path: PathBuf,
}

impl LocalDesktopBridge {
    pub fn default_paths() -> Self {
        Self {
            endpoint: bridge_endpoint(),
            token_path: bridge_token_path(),
        }
    }
}

fn unavailable(message: impl Into<String>) -> ErrorDetail {
    ErrorDetail {
        code: ErrorCode::ToolUnavailable,
        message: message.into(),
        retryable: true,
        retry_after_ms: None,
    }
}

fn open_stream(endpoint: &str) -> std::io::Result<Box<dyn ReadWrite>> {
    // The desktop app recreates the next pipe/socket instance right after accepting a
    // connection, so retry briefly on transient not-found/busy errors.
    let mut last_err = None;
    for attempt in 0..25 {
        #[cfg(windows)]
        let opened: std::io::Result<Box<dyn ReadWrite>> = std::fs::OpenOptions::new()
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
                if attempt < 24 {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("bridge endpoint unavailable")))
}

trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

impl DesktopBridgeClient for LocalDesktopBridge {
    fn forward(
        &mut self,
        instance_id: &str,
        profile_id: &str,
        request: &BrowserBridgeRequest,
    ) -> Result<BrowserBridgeResponse, ErrorDetail> {
        let token = std::fs::read_to_string(&self.token_path).map_err(|_| {
            unavailable("RustCatch 桌面程序未运行（找不到本地桥接令牌），请先启动 rustcatch.exe")
        })?;
        let token = token.trim().to_string();
        if token.is_empty() {
            return Err(unavailable("RustCatch 本地桥接令牌为空，请重启 rustcatch.exe"));
        }
        let envelope = BridgeEnvelope {
            token,
            instance_id: instance_id.to_string(),
            profile_id: profile_id.to_string(),
            request: request.clone(),
        };
        let mut stream = open_stream(&self.endpoint).map_err(|err| {
            unavailable(format!(
                "无法连接 RustCatch 桌面程序本地桥接（{}）：{}。请先启动 rustcatch.exe",
                self.endpoint, err
            ))
        })?;
        write_json_frame(&mut stream, &envelope)
            .map_err(|err| unavailable(format!("发送桥接请求失败: {}", err)))?;
        let raw = read_json_frame(&mut stream)
            .map_err(|err| unavailable(format!("读取桥接响应失败: {}", err)))?
            .ok_or_else(|| unavailable("桌面程序未返回桥接响应（连接被关闭）"))?;
        serde_json::from_slice::<BrowserBridgeResponse>(&raw)
            .map_err(|err| unavailable(format!("桥接响应解析失败: {}", err)))
    }
}
