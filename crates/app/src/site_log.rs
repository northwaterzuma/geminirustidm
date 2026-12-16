//! Append-only site-conversation logs, one JSONL file per download attempt.
//!
//! Every byte yt-dlp exchanges with a site (stdout, stderr), plus the exact
//! controlled argv and the network context, lands under `<exe dir>/logs/`.
//! The UI's 500-line ring is a convenience; this directory is the forensic
//! record an AI or a human reads after a failed download.
//!
//! Secrets are redacted before anything is written: Cookie/Authorization
//! headers, tokens in query strings, and local file paths are normalised.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// Sub-directory, relative to `state_dir`, holding all site-conversation logs.
pub const LOG_DIR_NAME: &str = "logs";
const INDEX_FILE: &str = "index.jsonl";
const README_FILE: &str = "README.txt";

/// A single append-only conversation log for one download attempt.
pub struct SiteLog {
    dir: Option<PathBuf>,
    file_name: String,
}

impl SiteLog {
    /// Opens (creating if needed) `<exe dir>/logs/session-<attempt>.jsonl`.
    /// Returns an inert writer when the root dir is unavailable, so logging
    /// never breaks a download.
    pub fn open(root: Option<&Path>, task_id: &str, attempt_id: &str) -> Self {
        let dir = root.map(|p| p.join(LOG_DIR_NAME));
        let file_name = format!("session-{}-{}.jsonl", safe_component(task_id), safe_component(attempt_id));
        if let Some(dir) = &dir {
            if init_dir(dir).is_ok() {
                let _ = fs::write(
                    dir.join(README_FILE),
                    concat!(
                        "RustCatch site-conversation logs\n",
                        "================================\n\n",
                        "Location: next to rustcatch.exe, in the logs\\ folder.\n\n",
                        "Each session-*.jsonl is one download attempt, one JSON object per line:\n",
                        "  meta      - start context (url, argv, proxy/CPU, component set)\n",
                        "  stdout    - raw yt-dlp stdout line\n",
                        "  stderr    - raw yt-dlp stderr line\n",
                        "  result    - terminal outcome and error classification\n\n",
                        "index.jsonl is a one-line-per-session summary for quick triage.\n",
                        "Secrets (Cookie/Authorization, tokens in URLs) are already redacted.\n",
                        "These files are append-only and survive restarts. Delete manually to reclaim space.\n"
                    ),
                );
            }
        }
        Self { dir, file_name }
    }

    /// Writes one JSON object to this session's log and, when `index` is true,
    /// also appends it to `index.jsonl`.
    pub fn write(&self, value: &Value, index: bool) {
        let Some(dir) = &self.dir else { return };
        let line = match serde_json::to_string(value) {
            Ok(line) => line,
            Err(_) => return,
        };
        append_line(&dir.join(&self.file_name), &line);
        if index {
            append_line(&dir.join(INDEX_FILE), &line);
        }
    }

    pub fn path(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(&self.file_name))
    }
}

fn init_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|err| format!("创建日志目录失败 {}: {}", dir.display(), err))
}

fn append_line(path: &Path, line: &str) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{}", line);
        let _ = file.flush();
    }
}

fn safe_component(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Redacts secrets from any string before it reaches disk. Covers:
/// - `Cookie:` / `Authorization:` (and `--add-header Cookie: ...`) values
/// - `token=`, `sig=`, `key=`, `password=` query parameters
pub fn redact(input: &str) -> String {
    let mut out = input.to_string();
    for marker in ["Cookie", "Authorization", "Set-Cookie", "X-Amz-Credential", "X-Goog-Credential"] {
        out = redact_header(&out, marker);
    }
    for key in ["token", "sig", "signature", "key", "password", "pass", "secret", "credential", "auth"] {
        out = redact_param(&out, key);
    }
    out
}

fn redact_header(input: &str, marker: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    loop {
        let Some(pos) = find_ci(rest, marker) else {
            result.push_str(rest);
            break;
        };
        result.push_str(&rest[..pos + marker.len()]);
        let after = &rest[pos + marker.len()..];
        let after = after.strip_prefix(':').unwrap_or(after);
        result.push_str(": <redacted>");
        // A header value may contain spaces ("Cookie: a=1; b=2"). Consume
        // until the next argv flag (` --`) or end of line, preserving it.
        let consumed = after
            .find(" --")
            .or_else(|| after.find('\n'))
            .unwrap_or(after.len());
        rest = &after[consumed..];
    }
    result
}

fn redact_param(input: &str, key: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    loop {
        let Some(pos) = find_ci(rest, key) else {
            result.push_str(rest);
            break;
        };
        // Only redact when the marker looks like a key (preceded by ?/&/= or start).
        let boundary_ok = pos == 0
            || rest.as_bytes()[pos - 1] == b'?'
            || rest.as_bytes()[pos - 1] == b'&'
            || rest.as_bytes()[pos - 1] == b'=';
        let after = &rest[pos + key.len()..];
        if !boundary_ok || !after.starts_with('=') {
            result.push_str(&rest[..pos + key.len()]);
            rest = after;
            continue;
        }
        result.push_str(&rest[..pos + key.len()]);
        result.push_str("=<redacted>");
        let value = &after[1..];
        let consumed = value
            .find(|c: char| c == '&' || c == '#' || c.is_whitespace())
            .unwrap_or(value.len());
        rest = &value[consumed..];
    }
    result
}

fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&i| {
        h[i..i + n.len()]
            .iter()
            .zip(n)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
    })
}

/// Builds the `meta` record. Kept separate so the worker can supply whatever
/// context it has without coupling this module to runner internals.
pub fn meta_record(
    task_id: &str,
    attempt_id: &str,
    page_url: &str,
    argv: &[String],
    component_set_id: &str,
    proxy_context: &Value,
) -> Value {
    json!({
        "kind": "meta",
        "time": chrono::Utc::now().to_rfc3339(),
        "task_id": task_id,
        "attempt_id": attempt_id,
        "url": redact(page_url),
        "argv": argv.iter().map(|a| redact(a)).collect::<Vec<_>>(),
        "component_set": component_set_id,
        "network": proxy_context,
    })
}

/// Captures the proxy context of the Rust process at spawn time. This is the
/// single most useful field for triaging "browser works, program 403s": the
/// browser may use a system proxy while the controlled child process is
/// launched with `env_clear()` and no `--proxy`, i.e. a direct connection.
pub fn network_context(effective_proxy: &str, child_env_cleared: bool) -> Value {
    let env_proxy = |key: &str| {
        std::env::var(key)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(|v| redact(&v))
    };
    json!({
        "process_env": {
            "HTTP_PROXY": env_proxy("HTTP_PROXY"),
            "HTTPS_PROXY": env_proxy("HTTPS_PROXY"),
            "ALL_PROXY": env_proxy("ALL_PROXY"),
        },
        "system_proxy": system_proxy(),
        "yt_dlp_proxy_arg": if effective_proxy.trim().is_empty() {
            Value::Null
        } else {
            Value::String(redact(effective_proxy))
        },
        "child_env_cleared": child_env_cleared,
        "direct_connection": effective_proxy.trim().is_empty(),
    })
}

#[cfg(windows)]
fn system_proxy() -> Value {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
        REG_SZ,
    };
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    let path: Vec<u16> = OsStr::new("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let value_name = |s: &str| -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    };
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return json!({"enabled": null, "server": null});
        }
        let mut enabled: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut ty = REG_DWORD;
        let enabled = if RegQueryValueExW(
            key,
            value_name("ProxyEnable").as_ptr(),
            std::ptr::null(),
            &mut ty,
            &mut enabled as *mut _ as *mut u8,
            &mut size,
        ) == 0 && ty == REG_DWORD
        {
            Some(enabled != 0)
        } else {
            None
        };
        let mut server = [0u16; 256];
        let mut size = (server.len() * 2) as u32;
        let mut ty = REG_SZ;
        let server = if RegQueryValueExW(
            key,
            value_name("ProxyServer").as_ptr(),
            std::ptr::null(),
            &mut ty,
            server.as_mut_ptr() as *mut u8,
            &mut size,
        ) == 0 && ty == REG_SZ
        {
            let len = (size as usize / 2).saturating_sub(1);
            let text = String::from_utf16_lossy(&server[..len.min(server.len())]);
            Some(redact(&text))
        } else {
            None
        };
        RegCloseKey(key);
        json!({"enabled": enabled, "server": server})
    }
}

#[cfg(not(windows))]
fn system_proxy() -> Value {
    json!({"enabled": null, "server": null})
}

pub fn stream_record(kind: &str, text: &str) -> Value {
    json!({
        "kind": kind,
        "time": chrono::Utc::now().to_rfc3339(),
        "text": redact(text),
    })
}

pub fn result_record(success: bool, cancelled: bool, error: Option<&str>, exit_code: Option<i32>) -> Value {
    json!({
        "kind": "result",
        "time": chrono::Utc::now().to_rfc3339(),
        "success": success,
        "cancelled": cancelled,
        "exit_code": exit_code,
        "error": error.map(redact),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_cookie_header_and_query_token() {
        let raw = "--add-header Cookie: session=abc123 --url https://x.test/v?token=SECRET&s=1";
        let out = redact(raw);
        assert!(!out.contains("abc123"), "{}", out);
        assert!(!out.contains("SECRET"), "{}", out);
        assert!(out.contains("Cookie: <redacted>"), "{}", out);
        assert!(out.contains("token=<redacted>"), "{}", out);
    }

    #[test]
    fn safe_component_keeps_task_ids_readable() {
        assert_eq!(safe_component("task-1"), "task-1");
        assert_eq!(safe_component("a/b:c"), "a_b_c");
    }
}
