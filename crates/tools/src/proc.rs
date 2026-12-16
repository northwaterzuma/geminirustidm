//! Structured argv builder for controlled yt-dlp and FFmpeg execution.
//! Never invokes a shell (`cmd.exe` / `/bin/sh`), never inherits untrusted PATH or user configs,
//! and enforces `--ignore-config` and locked binary paths.

use mdm_ipc::{ErrorCode, ErrorDetail};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlledCommandSpec {
    pub executable: String,
    pub args: Vec<String>,
    pub clean_env: Vec<(String, String)>,
}

/// Optional HTTP request headers captured from the browser for the media
/// request (Referer / User-Agent / Origin / Cookie). Passed to yt-dlp as
/// `--referer`, `--user-agent` and `--add-header` so signed HLS playlists and
/// their key/segment requests behave like the browser tab that played them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequestHeaders {
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub origin: Option<String>,
    pub cookie: Option<String>,
}

impl RequestHeaders {
    pub fn is_empty(&self) -> bool {
        self.referer.is_none()
            && self.user_agent.is_none()
            && self.origin.is_none()
            && self.cookie.is_none()
    }
}

fn usable_header_value(value: &str) -> Option<&str> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed
            .chars()
            .any(|c| c == '\r' || c == '\n' || c == '\0')
    {
        return None;
    }
    Some(trimmed)
}

fn usable_http_url(value: &str) -> Option<&str> {
    usable_header_value(value)
        .filter(|v| v.starts_with("http://") || v.starts_with("https://"))
}

/// Constructs a hardened `yt-dlp` argv invocation bound to a verified component set and local relay.
pub fn build_ytdlp_command(
    ytdlp_bin: &Path,
    ffmpeg_dir: &Path,
    deno_bin: &Path,
    local_relay_proxy_url: &str,
    format_expr: &str,
    output_template: &str,
    page_url: &str,
    fragment_concurrency: u8,
    request_headers: Option<&RequestHeaders>,
) -> Result<ControlledCommandSpec, ErrorDetail> {
    if page_url.starts_with('-')
        || !(page_url.starts_with("https://") || page_url.starts_with("http://"))
    {
        return Err(ErrorDetail {
            code: ErrorCode::InvalidRequest,
            message: "Invalid or unsafe media page URL".to_string(),
            retryable: false,
            retry_after_ms: None,
        });
    }
    let mut args = vec![
        "--ignore-config".to_string(),
        "--no-Playlist".to_ascii_lowercase(),
        "--newline".to_string(),
        "--no-exec".to_string(),
        "--keep-video".to_string(), // Preserve merge inputs until Rust verifies final output
        "--concurrent-fragments".to_string(),
        fragment_concurrency.clamp(1, 8).to_string(),
        "--ffmpeg-location".to_string(),
        ffmpeg_dir.to_string_lossy().to_string(),
    ];
    // Ship-time yt-dlp extractor plugins (e.g. the Douyin request-signing fix)
    // live next to the locked yt-dlp binary under `plugins/`. Only pass the flag
    // when the directory actually exists so dev/test invocations stay unchanged.
    if let Some(plugin_dir) = ytdlp_bin
        .parent()
        .map(|dir| dir.join("plugins"))
        .filter(|dir| dir.is_dir())
    {
        let plugin_dir = std::path::absolute(&plugin_dir).unwrap_or(plugin_dir);
        args.push("--plugin-dirs".to_string());
        args.push(plugin_dir.to_string_lossy().to_string());
    }
    if !local_relay_proxy_url.trim().is_empty() {
        args.push("--proxy".to_string());
        args.push(local_relay_proxy_url.to_string());
    }
    if let Some(headers) = request_headers {
        if let Some(referer) = headers.referer.as_deref().and_then(usable_http_url) {
            args.push("--referer".to_string());
            args.push(referer.to_string());
        }
        if let Some(user_agent) = headers.user_agent.as_deref().and_then(usable_header_value) {
            args.push("--user-agent".to_string());
            args.push(user_agent.to_string());
        }
        if let Some(origin) = headers.origin.as_deref().and_then(usable_http_url) {
            args.push("--add-header".to_string());
            args.push(format!("Origin: {}", origin));
        }
        if let Some(cookie) = headers.cookie.as_deref().and_then(usable_header_value) {
            args.push("--add-header".to_string());
            args.push(format!("Cookie: {}", cookie));
        }
    }
    // yt-dlp's EJS runtime probe resolves this value against the Windows
    // filesystem; a relative or mixed-separator path makes it silently report
    // "No supported JavaScript runtime" and YouTube falls back to storyboards.
    let deno_abs = std::path::absolute(deno_bin).unwrap_or_else(|_| deno_bin.to_path_buf());
    args.extend([
        "--js-runtimes".to_string(),
        format!("deno:{}", deno_abs.to_string_lossy()),
        "-f".to_string(),
        format_expr.to_string(),
        "-o".to_string(),
        output_template.to_string(),
        "--".to_string(),
        page_url.to_string(),
    ]);

    let clean_env = vec![
        (
            "DENO_INSTALL_ROOT".to_string(),
            deno_bin
                .parent()
                .unwrap_or(Path::new("."))
                .to_string_lossy()
                .to_string(),
        ),
        ("NO_COLOR".to_string(), "1".to_string()),
    ];

    Ok(ControlledCommandSpec {
        executable: ytdlp_bin.to_string_lossy().to_string(),
        args,
        clean_env,
    })
}
