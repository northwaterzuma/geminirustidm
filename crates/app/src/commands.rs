//! Command-bus dispatcher. Full command implementation lands with the CLI client;
//! this stub keeps the bridge protocol wired while the core service is being built.

use crate::core::AppCore;
use mdm_ipc::{BridgeEnvelope, BrowserBridgeResponse, ErrorCode};

pub fn handle_app_command(
    _core: &mut AppCore,
    envelope: &BridgeEnvelope,
    _os_user: &str,
) -> (BrowserBridgeResponse, bool) {
    (
        BrowserBridgeResponse::error(
            &envelope.request.request_id,
            ErrorCode::InvalidRequest,
            "app.command is not available in this build",
            false,
            None,
        ),
        false,
    )
}
