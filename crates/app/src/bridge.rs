//! Local desktop bridge: receives browser-handoff operations forwarded by
//! `rustcatch-nmhost` over a per-user named pipe (Windows) / unix socket and
//! applies them to the desktop app's single `TaskCoordinator`. A successful
//! `handoff.commit` resumes the task and starts the download worker.

use crate::task_coordinator::TaskCoordinator;
use mdm_ipc::*;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

pub const BRIDGE_HANDLE_TIMEOUT: Duration = Duration::from_secs(15);

/// Job queued from a bridge connection thread to the UI thread.
pub struct BridgeJob {
    pub envelope: BridgeEnvelope,
    pub reply: tokio::sync::oneshot::Sender<BrowserBridgeResponse>,
}

pub struct BridgeRuntime {
    pub jobs: Receiver<BridgeJob>,
    pub endpoint: String,
    pub token_path: PathBuf,
}

/// Result of applying one bridge envelope to the coordinator.
pub struct BridgeOutcome {
    pub response: BrowserBridgeResponse,
    /// Task id that was committed and must now be resumed + handed to the worker.
    pub start_task_id: Option<String>,
    /// Browser request headers captured for a sniffed media URL (Referer/UA/Cookie).
    pub request_headers: Option<mdm_tools::RequestHeaders>,
}

fn error_outcome(request_id: &str, code: ErrorCode, message: impl Into<String>) -> BridgeOutcome {
    BridgeOutcome {
        response: BrowserBridgeResponse::error(request_id, code, message, false, None),
        start_task_id: None,
        request_headers: None,
    }
}

fn is_safe_http_url(url: &str) -> bool {
    !url.starts_with('-')
        && (url.starts_with("https://") || url.starts_with("http://"))
        && !url.chars().any(|c| c == '\r' || c == '\n' || c == '\0')
}

/// Reads the optional `headers` object sent by the extension for a sniffed media
/// request. Values are trimmed, control characters rejected and lengths capped.
fn parse_bridge_request_headers(value: &serde_json::Value) -> mdm_tools::RequestHeaders {
    let read = |key: &str, max_chars: usize| -> Option<String> {
        value[key]
            .as_str()
            .map(str::trim)
            .filter(|v| {
                !v.is_empty()
                    && !v
                        .chars()
                        .any(|c| c == '\r' || c == '\n' || c == '\0')
            })
            .map(|v| v.chars().take(max_chars).collect::<String>())
    };
    mdm_tools::RequestHeaders {
        referer: read("referer", 2048),
        user_agent: read("user_agent", 512),
        origin: read("origin", 512),
        cookie: read("cookie", 8192),
    }
}

fn generate_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn write_token_file(token_path: &Path, token: &str) -> Result<(), String> {
    if let Some(parent) = token_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("创建桥接目录失败 {}: {}", parent.display(), err))?;
    }
    let _ = std::fs::remove_file(token_path);
    std::fs::write(token_path, token)
        .map_err(|err| format!("写入桥接令牌失败 {}: {}", token_path.display(), err))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(token_path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Starts the bridge server for the default per-user endpoint.
pub fn start_bridge_server() -> Result<BridgeRuntime, String> {
    start_bridge_server_at(&bridge_endpoint(), &bridge_token_path())
}

/// Starts the bridge server at explicit paths (also used by tests).
pub fn start_bridge_server_at(endpoint: &str, token_path: &Path) -> Result<BridgeRuntime, String> {
    let token = generate_token();
    write_token_file(token_path, &token)?;

    let (job_tx, job_rx) = channel::<BridgeJob>();
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
    let endpoint_owned = endpoint.to_string();
    let token_owned = token.clone();
    std::thread::Builder::new()
        .name("rustcatch-bridge".to_string())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(err) => {
                    let _ = ready_tx.send(Err(format!("创建桥接运行时失败: {}", err)));
                    return;
                }
            };
            rt.block_on(async move {
                #[cfg(windows)]
                serve_named_pipe(&endpoint_owned, token_owned, job_tx, ready_tx).await;
                #[cfg(unix)]
                serve_unix_socket(&endpoint_owned, token_owned, job_tx, ready_tx).await;
            });
        })
        .map_err(|err| format!("启动桥接线程失败: {}", err))?;

    // Wait until the pipe/socket actually exists so callers (nmhost) can connect immediately.
    match ready_rx.recv_timeout(Duration::from_secs(3)) {
        Ok(Ok(())) => {}
        Ok(Err(err)) => return Err(err),
        Err(_) => return Err(format!("本地桥接端点未在超时内就绪: {}", endpoint)),
    }

    Ok(BridgeRuntime {
        jobs: job_rx,
        endpoint: endpoint.to_string(),
        token_path: token_path.to_path_buf(),
    })
}

#[cfg(windows)]
async fn serve_named_pipe(
    endpoint: &str,
    token: String,
    job_tx: Sender<BridgeJob>,
    ready: std::sync::mpsc::SyncSender<Result<(), String>>,
) {
    use tokio::net::windows::named_pipe::ServerOptions;
    let mut server = match ServerOptions::new().first_pipe_instance(true).create(endpoint) {
        Ok(server) => server,
        Err(err) => {
            let _ = ready.send(Err(format!("创建命名管道失败 {}: {}", endpoint, err)));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    loop {
        if server.connect().await.is_err() {
            break;
        }
        let connected = server;
        match ServerOptions::new().create(endpoint) {
            Ok(next) => server = next,
            Err(_) => break,
        }
        let token = token.clone();
        let job_tx = job_tx.clone();
        tokio::spawn(async move {
            handle_connection(connected, token, job_tx).await;
        });
    }
}

#[cfg(unix)]
async fn serve_unix_socket(
    endpoint: &str,
    token: String,
    job_tx: Sender<BridgeJob>,
    ready: std::sync::mpsc::SyncSender<Result<(), String>>,
) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::remove_file(endpoint);
    if let Some(parent) = Path::new(endpoint).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let listener = match tokio::net::UnixListener::bind(endpoint) {
        Ok(listener) => listener,
        Err(err) => {
            let _ = ready.send(Err(format!("创建本地套接字失败 {}: {}", endpoint, err)));
            return;
        }
    };
    let _ = std::fs::set_permissions(endpoint, std::fs::Permissions::from_mode(0o600));
    let _ = ready.send(Ok(()));
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let token = token.clone();
                let job_tx = job_tx.clone();
                tokio::spawn(async move {
                    handle_connection(stream, token, job_tx).await;
                });
            }
            Err(_) => break,
        }
    }
}

async fn handle_connection<S>(mut stream: S, token: String, job_tx: Sender<BridgeJob>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::AsyncReadExt;

    let mut len_buf = [0u8; 4];
    if tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut len_buf))
        .await
        .is_err()
    {
        return;
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        let resp = BrowserBridgeResponse::error(
            "bridge-frame",
            ErrorCode::TooLarge,
            "bridge frame length out of bounds",
            false,
            None,
        );
        let _ = write_bridge_response(&mut stream, &resp).await;
        return;
    }
    let mut payload = vec![0u8; len];
    if tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut payload))
        .await
        .is_err()
    {
        return;
    }
    let envelope: BridgeEnvelope = match serde_json::from_slice(&payload) {
        Ok(envelope) => envelope,
        Err(err) => {
            let resp = BrowserBridgeResponse::error(
                "bridge-parse",
                ErrorCode::InvalidRequest,
                format!("invalid bridge envelope: {}", err),
                false,
                None,
            );
            let _ = write_bridge_response(&mut stream, &resp).await;
            return;
        }
    };
    if !constant_time_eq(envelope.token.as_bytes(), token.as_bytes()) {
        let resp = BrowserBridgeResponse::error(
            envelope.request.request_id.clone(),
            ErrorCode::PermissionDenied,
            "bridge token mismatch",
            false,
            None,
        );
        let _ = write_bridge_response(&mut stream, &resp).await;
        return;
    }
    let request_id = envelope.request.request_id.clone();
    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
    if job_tx
        .send(BridgeJob {
            envelope,
            reply: reply_tx,
        })
        .is_err()
    {
        let resp = BrowserBridgeResponse::error(
            request_id,
            ErrorCode::InternalError,
            "desktop app is not accepting bridge requests",
            true,
            None,
        );
        let _ = write_bridge_response(&mut stream, &resp).await;
        return;
    }
    let resp = match tokio::time::timeout(BRIDGE_HANDLE_TIMEOUT, reply_rx).await {
        Ok(Ok(resp)) => resp,
        _ => BrowserBridgeResponse::error(
            request_id,
            ErrorCode::InternalError,
            "desktop app did not answer the bridge request in time",
            true,
            None,
        ),
    };
    let _ = write_bridge_response(&mut stream, &resp).await;
}

async fn write_bridge_response<S>(stream: &mut S, resp: &BrowserBridgeResponse) -> std::io::Result<()>
where
    S: tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::AsyncWriteExt;
    let bytes = serde_json::to_vec(resp)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
    stream.write_all(&(bytes.len() as u32).to_le_bytes()).await?;
    stream.write_all(&bytes).await?;
    stream.flush().await
}

/// Applies one authenticated bridge envelope to the desktop coordinator.
/// `start_task_id` is set only when a handoff was (or already had been) committed.
pub fn process_bridge_envelope(
    coordinator: &mut TaskCoordinator,
    os_user: &str,
    envelope: &BridgeEnvelope,
    now_epoch_ms: u64,
) -> BridgeOutcome {
    let req = &envelope.request;
    let caller = CallerScope {
        os_user: os_user.to_string(),
        origin_kind: CallerOriginKind::NativeExtension,
        instance_id: envelope.instance_id.clone(),
        profile_id: envelope.profile_id.clone(),
        capabilities: vec![
            CapabilityScope::Read,
            CapabilityScope::Add,
            CapabilityScope::Control,
        ],
    };
    match req.op.as_str() {
        "handoff.prepare" => {
            let browser: BrowserMeta = match serde_json::from_value(req.payload["browser"].clone())
            {
                Ok(browser) => browser,
                Err(err) => {
                    return error_outcome(
                        &req.request_id,
                        ErrorCode::InvalidRequest,
                        format!("Invalid browser: {}", err),
                    );
                }
            };
            if browser.installation_id != envelope.instance_id {
                return error_outcome(
                    &req.request_id,
                    ErrorCode::PermissionDenied,
                    "installation_id mismatch",
                );
            }
            let source: SourceSpec = match serde_json::from_value(req.payload["source"].clone()) {
                Ok(source) => source,
                Err(err) => {
                    return error_outcome(
                        &req.request_id,
                        ErrorCode::InvalidRequest,
                        format!("Invalid source: {}", err),
                    );
                }
            };
            let output: OutputPolicy = match serde_json::from_value(req.payload["output"].clone()) {
                Ok(output) => output,
                Err(err) => {
                    return error_outcome(
                        &req.request_id,
                        ErrorCode::InvalidRequest,
                        format!("Invalid output: {}", err),
                    );
                }
            };
            let context_ref = req.payload["context_ref"].as_str().map(str::to_string);
            let network_profile_id = req.payload["network_profile_id"]
                .as_str()
                .unwrap_or("system-default")
                .to_string();
            let media_intent: Option<MediaIntent> =
                serde_json::from_value(req.payload["media_intent"].clone()).ok();
            let response = coordinator.prepare_handoff(
                &caller,
                &req.request_id,
                &req.idempotency_key,
                &browser,
                &source,
                output,
                context_ref,
                network_profile_id,
                media_intent,
                now_epoch_ms,
            );
            BridgeOutcome {
                response,
                start_task_id: None,
                request_headers: None,
            }
        }
        "handoff.commit" => {
            let task_id = req.payload["task_id"].as_str().unwrap_or_default().to_string();
            let expected_revision =
                parse_u64_field(&req.payload["expected_revision"]).unwrap_or(0);
            let token = req.payload["handoff_token"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            let dl_id = parse_u64_field(&req.payload["browser_download_id"]).unwrap_or(0);
            let cancelled = req.payload["browser_cancel_confirmed"]
                .as_bool()
                .unwrap_or(false);
            let response = coordinator.commit_handoff(
                &caller,
                &req.request_id,
                &req.idempotency_key,
                &task_id,
                expected_revision,
                &token,
                dl_id,
                cancelled,
                now_epoch_ms,
            );
            let start_task_id = if response.status == ResponseStatus::Queued
                && response.error.is_none()
            {
                response.task_id.clone()
            } else {
                None
            };
            BridgeOutcome {
                response,
                start_task_id,
                request_headers: None,
            }
        }
        "handoff.abort" => {
            let task_id = req.payload["task_id"].as_str().unwrap_or_default().to_string();
            let expected_revision =
                parse_u64_field(&req.payload["expected_revision"]).unwrap_or(0);
            let token = req.payload["handoff_token"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            let response = coordinator.abort_handoff(
                &caller,
                &req.request_id,
                &req.idempotency_key,
                &task_id,
                expected_revision,
                &token,
                now_epoch_ms,
            );
            BridgeOutcome {
                response,
                start_task_id: None,
                request_headers: None,
            }
        }
        "media.enqueue" => {
            // Floating-button / popup / page-level download request. When the
            // extension sniffed the real media request (e.g. a signed HLS
            // playlist) the payload carries `media_url` plus the browser's
            // request headers; otherwise fall back to letting yt-dlp resolve
            // the page URL.
            let page_url = req.payload["page_url"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_string();
            if !is_safe_http_url(&page_url) {
                return error_outcome(
                    &req.request_id,
                    ErrorCode::InvalidRequest,
                    "media.enqueue requires an http(s) page_url",
                );
            }
            let media_url = req.payload["media_url"]
                .as_str()
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .map(str::to_string);
            if let Some(url) = &media_url {
                if !is_safe_http_url(url) {
                    return error_outcome(
                        &req.request_id,
                        ErrorCode::InvalidRequest,
                        "media.enqueue media_url must be an http(s) URL",
                    );
                }
            }
            let media_kind = req.payload["media_kind"]
                .as_str()
                .unwrap_or("hls")
                .to_ascii_lowercase();
            let request_headers = parse_bridge_request_headers(&req.payload["headers"]);
            let file_name_hint = req.payload["file_name_hint"]
                .as_str()
                .map(str::trim)
                .filter(|hint| !hint.is_empty())
                .unwrap_or("rustcatch-video.mp4")
                .to_string();
            let source = match &media_url {
                Some(url) if media_kind == "hls" => SourceSpec::Hls {
                    url: url.clone(),
                    page_url: page_url.clone(),
                    candidate_id: "sniffed-hls".to_string(),
                },
                Some(url) => SourceSpec::CapturedFile {
                    url: url.clone(),
                    page_url: page_url.clone(),
                    candidate_id: format!("sniffed-{}", media_kind),
                },
                None => SourceSpec::PageUrl {
                    url: page_url.clone(),
                    page_url: Some(page_url.clone()),
                    platform_media_id: None,
                },
            };
            let output = OutputPolicy {
                directory_policy: DirectoryPolicy::CategoryDefault,
                file_name_hint,
                directory_ref: None,
                queue_id: Some("main".to_string()),
                collision: CollisionPolicy::Rename,
            };
            let media_intent: Option<MediaIntent> =
                serde_json::from_value(req.payload["media_intent"].clone()).ok();
            let response = coordinator.add_task(
                &caller,
                &req.request_id,
                &req.idempotency_key,
                &source,
                output,
                None,
                "system-default".to_string(),
                media_intent,
            );
            let start_task_id = if response.error.is_none()
                && matches!(response.status, ResponseStatus::Accepted | ResponseStatus::Ok)
            {
                response.task_id.clone()
            } else {
                None
            };
            BridgeOutcome {
                response,
                start_task_id,
                request_headers: if request_headers.is_empty() {
                    None
                } else {
                    Some(request_headers)
                },
            }
        }
        "handoff.status" => {
            let response =
                coordinator.query_handoff_status(&caller, &req.request_id, &req.idempotency_key);
            BridgeOutcome {
                response,
                start_task_id: None,
                request_headers: None,
            }
        }
        other => error_outcome(
            &req.request_id,
            ErrorCode::InvalidRequest,
            format!("Unsupported op on desktop bridge: {}", other),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn envelope(instance: &str, op: &str, request_id: &str, idem: &str, payload: serde_json::Value) -> BridgeEnvelope {
        BridgeEnvelope {
            token: "t".to_string(),
            instance_id: instance.to_string(),
            profile_id: "profile-demo".to_string(),
            request: BrowserBridgeRequest {
                version: 1,
                request_id: request_id.to_string(),
                idempotency_key: idem.to_string(),
                op: op.to_string(),
                payload,
            },
        }
    }

    fn prepare_payload(instance: &str) -> serde_json::Value {
        json!({
            "browser": {
                "installation_id": instance,
                "profile_id": "profile-demo",
                "download_id": 42,
                "tab_id": 3,
                "frame_id": 0,
                "document_id": "doc-42",
                "nav_epoch": 1
            },
            "source": {
                "kind": "direct_http",
                "url": "https://files.example.invalid/report.zip",
                "page_url": "https://example.invalid/",
                "method": "GET",
                "replayability": "known_replayable",
                "replayability_evidence_ref": "ext:.zip"
            },
            "output": {"directory_policy": "category_default", "file_name_hint": "report.zip"},
            "context_ref": null,
            "network_profile_id": "system-default",
            "media_intent": null
        })
    }

    #[test]
    fn bridge_prepare_commit_returns_task_to_start() {
        let mut coordinator = TaskCoordinator::new();
        let now = 1_800_000_000_000;
        let prep = process_bridge_envelope(
            &mut coordinator,
            "tester",
            &envelope("inst-9", "handoff.prepare", "p1", "idem-1", prepare_payload("inst-9")),
            now,
        );
        assert_eq!(prep.response.status, ResponseStatus::Prepared, "prep={:?}", prep.response.error);
        assert!(prep.start_task_id.is_none());
        let task_id = prep.response.task_id.clone().unwrap();
        let token = prep.response.handoff_token.clone().unwrap();

        let commit = process_bridge_envelope(
            &mut coordinator,
            "tester",
            &envelope(
                "inst-9",
                "handoff.commit",
                "c1",
                "idem-1",
                json!({
                    "task_id": task_id,
                    "expected_revision": prep.response.revision.unwrap().to_string(),
                    "handoff_token": token,
                    "browser_download_id": 42,
                    "browser_cancel_confirmed": true
                }),
            ),
            now + 1000,
        );
        assert_eq!(commit.response.status, ResponseStatus::Queued, "commit={:?}", commit.response.error);
        assert_eq!(commit.start_task_id.as_deref(), Some(task_id.as_str()));
        let task = coordinator.tasks.get(&task_id).unwrap();
        assert_eq!(task.state, TaskState::Queued);
        assert_eq!(task.worker_source_url, "https://files.example.invalid/report.zip");
        assert_eq!(task.output.file_name_hint, "report.zip");
    }

    #[test]
    fn bridge_media_enqueue_creates_page_url_task_and_returns_start_id() {
        let mut coordinator = TaskCoordinator::new();
        let enqueue = process_bridge_envelope(
            &mut coordinator,
            "tester",
            &envelope(
                "inst-9",
                "media.enqueue",
                "e1",
                "floating:1",
                json!({
                    "page_url": "https://weibo.com/tv/show/1034:5376390116081672?from=old_pc_videoshow",
                    "file_name_hint": "张雪谈消费税改革.mp4",
                    "media_intent": null
                }),
            ),
            1_800_000_000_000,
        );
        assert_eq!(
            enqueue.response.status,
            ResponseStatus::Accepted,
            "enqueue={:?}",
            enqueue.response.error
        );
        let task_id = enqueue.response.task_id.clone().expect("task id");
        assert_eq!(enqueue.start_task_id.as_deref(), Some(task_id.as_str()));
        let task = coordinator.tasks.get(&task_id).unwrap();
        assert_eq!(task.state, TaskState::Queued);
        assert_eq!(
            task.worker_source_url,
            "https://weibo.com/tv/show/1034:5376390116081672?from=old_pc_videoshow"
        );
        assert_eq!(task.output.file_name_hint, "张雪谈消费税改革.mp4");

        // Non-http(s) targets are rejected before any task is created.
        let bad = process_bridge_envelope(
            &mut coordinator,
            "tester",
            &envelope("inst-9", "media.enqueue", "e2", "floating:2", json!({"page_url": "file:///etc/passwd"})),
            1_800_000_000_000,
        );
        assert_eq!(bad.response.error.unwrap().code, ErrorCode::InvalidRequest);
        assert!(bad.start_task_id.is_none());
    }

    #[test]
    fn bridge_media_enqueue_with_sniffed_hls_url_uses_media_source_and_headers() {
        let mut coordinator = TaskCoordinator::new();
        let signed = "https://encrypt-k-vod.xet.tech/522ff1e0vodcq1252524126/580629745001834832415418330/playlist_eof.m3u8?sign=abc&t=6b21e615&us=x&time=1797340501420&uuid=u_api_1";
        let enqueue = process_bridge_envelope(
            &mut coordinator,
            "tester",
            &envelope(
                "inst-9",
                "media.enqueue",
                "e3",
                "floating:3",
                json!({
                    "page_url": "https://abc.h5.xeknow.com/sl/xxxx",
                    "media_url": signed,
                    "media_kind": "hls",
                    "file_name_hint": "聊聊可能出人意料的跨年行情.mp4",
                    "headers": {
                        "referer": "https://abc.h5.xeknow.com/sl/xxxx",
                        "user_agent": "Mozilla/5.0 Test",
                        "origin": "https://abc.h5.xeknow.com",
                        "cookie": "uid=abc; sid=xyz"
                    },
                    "media_intent": null
                }),
            ),
            1_800_000_000_000,
        );
        assert_eq!(
            enqueue.response.status,
            ResponseStatus::Accepted,
            "enqueue={:?}",
            enqueue.response.error
        );
        let task_id = enqueue.response.task_id.clone().expect("task id");
        assert_eq!(enqueue.start_task_id.as_deref(), Some(task_id.as_str()));
        let task = coordinator.tasks.get(&task_id).unwrap();
        assert_eq!(task.source_kind, "hls");
        assert_eq!(task.worker_source_url, signed);
        // Signed query parameters are redacted from the user-facing display.
        assert!(!task.source_display.contains("sign=abc"), "display={}", task.source_display);
        assert!(task.source_display.contains("sign=REDACTED"), "display={}", task.source_display);
        let headers = enqueue.request_headers.expect("headers forwarded to worker");
        assert_eq!(headers.referer.as_deref(), Some("https://abc.h5.xeknow.com/sl/xxxx"));
        assert_eq!(headers.user_agent.as_deref(), Some("Mozilla/5.0 Test"));
        assert_eq!(headers.origin.as_deref(), Some("https://abc.h5.xeknow.com"));
        assert_eq!(headers.cookie.as_deref(), Some("uid=abc; sid=xyz"));

        // Unsafe media_url (file:// or flag-looking) is rejected.
        let bad = process_bridge_envelope(
            &mut coordinator,
            "tester",
            &envelope(
                "inst-9",
                "media.enqueue",
                "e4",
                "floating:4",
                json!({"page_url": "https://a.example/", "media_url": "file:///etc/passwd"}),
            ),
            1_800_000_000_000,
        );
        assert_eq!(bad.response.error.unwrap().code, ErrorCode::InvalidRequest);
    }

    #[test]
    fn bridge_rejects_installation_mismatch_and_unknown_ops() {
        let mut coordinator = TaskCoordinator::new();
        let prep = process_bridge_envelope(
            &mut coordinator,
            "tester",
            &envelope("inst-9", "handoff.prepare", "p1", "idem-1", prepare_payload("inst-other")),
            1_800_000_000_000,
        );
        assert_eq!(prep.response.error.unwrap().code, ErrorCode::PermissionDenied);

        let bad = process_bridge_envelope(
            &mut coordinator,
            "tester",
            &envelope("inst-9", "task.add", "x1", "idem-x", json!({})),
            1_800_000_000_000,
        );
        assert_eq!(bad.response.error.unwrap().code, ErrorCode::InvalidRequest);
    }

    #[test]
    fn bridge_abort_cancels_pending_handoff() {
        let mut coordinator = TaskCoordinator::new();
        let now = 1_800_000_000_000;
        let prep = process_bridge_envelope(
            &mut coordinator,
            "tester",
            &envelope("inst-9", "handoff.prepare", "p1", "idem-2", prepare_payload("inst-9")),
            now,
        );
        let task_id = prep.response.task_id.clone().unwrap();
        let token = prep.response.handoff_token.clone().unwrap();
        let abort = process_bridge_envelope(
            &mut coordinator,
            "tester",
            &envelope(
                "inst-9",
                "handoff.abort",
                "a1",
                "idem-2",
                json!({
                    "task_id": task_id,
                    "expected_revision": prep.response.revision.unwrap().to_string(),
                    "handoff_token": token
                }),
            ),
            now + 500,
        );
        assert_eq!(abort.response.status, ResponseStatus::Aborted);
        assert!(abort.start_task_id.is_none());
        assert_eq!(coordinator.tasks.get(&task_id).unwrap().state, TaskState::Cancelled);
    }

    #[test]
    fn bridge_server_rejects_bad_token_and_forwards_valid_envelope() {
        let unique = uuid::Uuid::new_v4().simple().to_string();
        let (endpoint, token_path) = if cfg!(windows) {
            (
                format!(r"\\.\pipe\rustcatch-test-{}", unique),
                std::env::temp_dir().join(format!("rustcatch-test-token-{}", unique)),
            )
        } else {
            // Keep unix socket paths short: macOS sun_path is limited to 104 bytes.
            (
                format!("/tmp/rc-{}.sock", unique),
                PathBuf::from(format!("/tmp/rc-{}.token", unique)),
            )
        };
        let runtime = start_bridge_server_at(&endpoint, &token_path).expect("bridge starts");
        let token = std::fs::read_to_string(&token_path).unwrap();

        // Bad token is rejected before any job is queued.
        let bad_env = envelope("inst-9", "handoff.status", "bad-1", "", json!({}));
        let mut bad_env = bad_env;
        bad_env.token = "wrong".to_string();
        let bad_resp = std::thread::spawn({
            let endpoint = runtime.endpoint.clone();
            move || blocking_round_trip(&endpoint, &bad_env)
        })
        .join()
        .expect("client thread");
        assert_eq!(bad_resp.error.unwrap().code, ErrorCode::PermissionDenied);
        assert!(runtime.jobs.try_recv().is_err());

        // Valid token reaches the desktop job queue and gets the reply back.
        let mut good_env = envelope("inst-9", "handoff.status", "ok-1", "", json!({}));
        good_env.token = token.trim().to_string();
        let client = std::thread::spawn({
            let endpoint = runtime.endpoint.clone();
            move || blocking_round_trip(&endpoint, &good_env)
        });
        let job = runtime
            .jobs
            .recv_timeout(Duration::from_secs(5))
            .expect("job forwarded");
        assert_eq!(job.envelope.request.request_id, "ok-1");
        let _ = job.reply.send(BrowserBridgeResponse {
            version: 1,
            request_id: "ok-1".to_string(),
            status: ResponseStatus::Ok,
            task_id: None,
            task_state: None,
            revision: None,
            durable: Some(true),
            handoff_token: None,
            expires_at: None,
            data: None,
            error: None,
        });
        let resp = client.join().expect("client thread");
        assert_eq!(resp.status, ResponseStatus::Ok);
        let _ = std::fs::remove_file(&token_path);
        #[cfg(unix)]
        let _ = std::fs::remove_file(&runtime.endpoint);
    }

    /// Minimal blocking client used by the bridge test (same wire format as nmhost).
    fn blocking_round_trip(endpoint: &str, envelope: &BridgeEnvelope) -> BrowserBridgeResponse {
        let mut stream: Box<dyn ReadWrite> = {
            #[cfg(windows)]
            {
                let mut last_err = None;
                let mut opened = None;
                for _ in 0..100 {
                    match std::fs::OpenOptions::new().read(true).write(true).open(endpoint) {
                        Ok(file) => {
                            opened = Some(file);
                            break;
                        }
                        Err(err) => {
                            last_err = Some(err);
                            std::thread::sleep(Duration::from_millis(20));
                        }
                    }
                }
                Box::new(opened.unwrap_or_else(|| panic!("open pipe: {:?}", last_err)))
            }
            #[cfg(unix)]
            {
                use std::os::unix::net::UnixStream;
                let mut last_err = None;
                let mut opened = None;
                for _ in 0..100 {
                    match UnixStream::connect(endpoint) {
                        Ok(stream) => {
                            opened = Some(stream);
                            break;
                        }
                        Err(err) => {
                            last_err = Some(err);
                            std::thread::sleep(Duration::from_millis(20));
                        }
                    }
                }
                Box::new(opened.unwrap_or_else(|| panic!("connect socket: {:?}", last_err)))
            }
        };
        write_json_frame(&mut stream, envelope).expect("write envelope");
        let raw = read_json_frame(&mut stream).expect("read frame").expect("response frame");
        serde_json::from_slice(&raw).expect("decode response")
    }

    trait ReadWrite: std::io::Read + std::io::Write {}
    impl<T: std::io::Read + std::io::Write> ReadWrite for T {}
}
