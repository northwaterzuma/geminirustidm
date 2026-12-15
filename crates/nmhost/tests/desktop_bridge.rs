//! End-to-end test: extension protocol -> rustcatch-nmhost -> local bridge pipe/socket
//! -> desktop TaskCoordinator. Verifies the browser handoff reaches the desktop app.

use mdm_app::bridge::{process_bridge_envelope, start_bridge_server_at};
use mdm_app::TaskCoordinator;
use mdm_ipc::{compute_hello_hmac, ErrorCode, ResponseStatus, TaskState};
use rustcatch_nmhost::{LocalDesktopBridge, NativeHostSession};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const ORIGIN: &str = "chrome-extension://rustcatch-test";

fn frame(
    session: &mut NativeHostSession,
    op: &str,
    request_id: &str,
    idem: &str,
    payload: serde_json::Value,
) -> mdm_ipc::BrowserBridgeResponse {
    let raw = serde_json::to_vec(&json!({
        "version": 1,
        "request_id": request_id,
        "idempotency_key": idem,
        "op": op,
        "payload": payload,
    }))
    .unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    session.handle_raw_frame(&raw, now)
}

fn authenticate(session: &mut NativeHostSession) -> String {
    let neg = frame(session, "hello", "h-neg", "", json!({"stage":"negotiate","supported_versions":[1]}));
    assert_eq!(neg.status, ResponseStatus::Ok, "negotiate failed: {:?}", neg.error);

    let enr = frame(session, "hello", "h-enr", "", json!({"stage":"enroll","supported_versions":[1]}));
    assert_eq!(enr.status, ResponseStatus::Ok, "enroll failed: {:?}", enr.error);
    let inst = enr.data.as_ref().unwrap()["registered_instance_id"]
        .as_str()
        .unwrap()
        .to_string();
    let secret_hex = enr.data.as_ref().unwrap()["enrollment_secret"]
        .as_str()
        .unwrap()
        .to_string();
    let secret = hex::decode(&secret_hex).unwrap();

    let chl = frame(
        session,
        "hello",
        "h-chl",
        "",
        json!({"stage":"challenge","supported_versions":[1],"registered_instance_id":inst}),
    );
    assert_eq!(chl.status, ResponseStatus::Ok, "challenge failed: {:?}", chl.error);
    let chal_id = chl.data.as_ref().unwrap()["challenge_id"].as_str().unwrap().to_string();
    let nonce = chl.data.as_ref().unwrap()["challenge"].as_str().unwrap().to_string();

    let proof = compute_hello_hmac(&secret, 1, &chal_id, &nonce, ORIGIN, &inst);
    let prove = frame(
        session,
        "hello",
        "h-prov",
        "",
        json!({
            "stage":"prove","supported_versions":[1],
            "registered_instance_id":inst,"challenge_id":chal_id,"auth_proof":proof
        }),
    );
    assert_eq!(prove.status, ResponseStatus::Ok, "prove failed: {:?}", prove.error);
    inst
}

fn unique(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("rustcatch-{}-{}-{}", tag, std::process::id(), nanos)
}

#[test]
fn handoff_is_forwarded_to_desktop_coordinator_and_committed() {
    let name = unique("bridge-e2e");
    let (endpoint, token_path) = if cfg!(windows) {
        (
            format!(r"\\.\pipe\{}", name),
            std::env::temp_dir().join(format!("{}.token", name)),
        )
    } else {
        // Short unix socket paths: macOS sun_path is limited to 104 bytes.
        (
            format!("/tmp/{}.sock", name),
            std::env::temp_dir().join(format!("{}.token", name)),
        )
    };
    let runtime = start_bridge_server_at(&endpoint, &token_path).expect("bridge server starts");

    // Pump bridge jobs into a desktop-side coordinator, like the UI thread does.
    let stop = Arc::new(AtomicBool::new(false));
    let pump_stop = Arc::clone(&stop);
    let pump = std::thread::spawn(move || {
        let mut coordinator = TaskCoordinator::new();
        let mut handled = 0usize;
        loop {
            match runtime.jobs.recv_timeout(Duration::from_millis(100)) {
                Ok(job) => {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64;
                    let outcome = process_bridge_envelope(
                        &mut coordinator,
                        "tester",
                        &job.envelope,
                        now,
                    );
                    let _ = job.reply.send(outcome.response);
                    handled += 1;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if pump_stop.load(Ordering::SeqCst) {
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        (coordinator, handled)
    });

    let mut session = NativeHostSession::new(vec![ORIGIN.to_string()], ORIGIN.to_string())
        .with_desktop_bridge(Box::new(LocalDesktopBridge {
            endpoint: endpoint.clone(),
            token_path: token_path.clone(),
        }));
    let inst = authenticate(&mut session);

    let prepare = frame(
        &mut session,
        "handoff.prepare",
        "prep-1",
        "inst:profile-demo:download-42",
        json!({
            "mode": "browser_intercept",
            "browser": {
                "installation_id": inst,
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
        }),
    );
    assert_eq!(prepare.status, ResponseStatus::Prepared, "prepare={:?}", prepare.error);
    assert_eq!(prepare.durable, Some(true));
    let task_id = prepare.task_id.clone().expect("task id");
    let token = prepare.handoff_token.clone().expect("handoff token");
    let revision = prepare.revision.expect("revision").to_string();

    let commit = frame(
        &mut session,
        "handoff.commit",
        "commit-1",
        "inst:profile-demo:download-42",
        json!({
            "task_id": task_id,
            "expected_revision": revision,
            "handoff_token": token,
            "browser_download_id": 42,
            "browser_cancel_confirmed": true
        }),
    );
    assert_eq!(commit.status, ResponseStatus::Queued, "commit={:?}", commit.error);
    assert_eq!(commit.task_state, Some(TaskState::Queued));
    assert_eq!(commit.task_id.as_deref(), Some(task_id.as_str()));

    stop.store(true, Ordering::SeqCst);
    let (coordinator, handled) = pump.join().expect("pump thread");
    assert_eq!(handled, 2, "both prepare and commit must reach the desktop app");
    let task = coordinator.tasks.get(&task_id).expect("desktop task exists");
    assert_eq!(task.state, TaskState::Queued);
    assert_eq!(task.worker_source_url, "https://files.example.invalid/report.zip");
    assert_eq!(task.output.file_name_hint, "report.zip");
    let _ = std::fs::remove_file(&token_path);
    #[cfg(unix)]
    let _ = std::fs::remove_file(&endpoint);
}

#[test]
fn handoff_reports_tool_unavailable_when_desktop_is_not_running() {
    let missing_token = std::env::temp_dir().join(unique("missing-token"));
    let endpoint = if cfg!(windows) {
        format!(r"\\.\pipe\{}", unique("missing-pipe"))
    } else {
        format!("/tmp/{}.sock", unique("missing-sock"))
    };
    let mut session = NativeHostSession::new(vec![ORIGIN.to_string()], ORIGIN.to_string())
        .with_desktop_bridge(Box::new(LocalDesktopBridge {
            endpoint,
            token_path: missing_token,
        }));
    let inst = authenticate(&mut session);
    let prepare = frame(
        &mut session,
        "handoff.prepare",
        "prep-missing",
        "inst:profile-demo:download-7",
        json!({
            "browser": {
                "installation_id": inst,
                "profile_id": "profile-demo",
                "download_id": 7,
                "tab_id": 1,
                "frame_id": 0,
                "document_id": "doc-7",
                "nav_epoch": 1
            },
            "source": {
                "kind": "direct_http",
                "url": "https://files.example.invalid/a.zip",
                "page_url": "https://example.invalid/",
                "method": "GET",
                "replayability": "known_replayable",
                "replayability_evidence_ref": "ext:.zip"
            },
            "output": {"directory_policy": "category_default", "file_name_hint": "a.zip"}
        }),
    );
    assert_eq!(prepare.status, ResponseStatus::Error);
    let error = prepare.error.expect("error detail");
    assert_eq!(error.code, ErrorCode::ToolUnavailable);
    assert!(error.retryable);
    assert!(error.message.contains("rustcatch.exe"), "message={}", error.message);
}
