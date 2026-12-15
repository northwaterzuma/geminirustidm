use mdm_ipc::RUSTCATCH_EXTENSION_ORIGIN;
use rustcatch_nmhost::{LocalDesktopBridge, NativeHostSession};
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn main() -> io::Result<()> {
    // Chrome/Edge pass the calling extension origin as argv[1].
    let origin = std::env::args()
        .nth(1)
        .unwrap_or_else(|| RUSTCATCH_EXTENSION_ORIGIN.to_string());
    let allowed = vec![RUSTCATCH_EXTENSION_ORIGIN.to_string()];
    let mut session = NativeHostSession::new(allowed, origin)
        .with_desktop_bridge(Box::new(LocalDesktopBridge::default_paths()));
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();

    while let Some(frame_res) = NativeHostSession::read_native_frame(&mut reader)? {
        let resp = match frame_res {
            Ok(bytes) => session.handle_raw_frame(&bytes, now_epoch_ms()),
            Err(err) => {
                mdm_ipc::BrowserBridgeResponse::error("frame-err", err.code, err.message, false, None)
            }
        };
        NativeHostSession::write_native_frame(&mut writer, &resp)?;
    }
    Ok(())
}
