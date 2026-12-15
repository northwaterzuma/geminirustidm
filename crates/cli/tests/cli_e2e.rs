//! Real process E2E: headless desktop + CLI over the authenticated local bridge.
//! Covers persistence across restart, idempotency, control states and recycle bin.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct AppGuard(Child);

impl Drop for AppGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn unique(tag: &str) -> String {
    format!(
        "rc-e2e-{}-{}-{}",
        tag,
        std::process::id(),
        chrono::Utc::now().format("%Y%m%d%H%M%S%f")
    )
}

fn app_binary(cli_exe: &Path) -> PathBuf {
    if let Ok(path) = std::env::var("RUSTCATCH_TEST_APP") {
        return PathBuf::from(path);
    }
    let name = if cfg!(windows) { "rustcatch.exe" } else { "rustcatch" };
    let direct = cli_exe.parent().unwrap_or(Path::new(".")).join(name);
    if direct.is_file() {
        return direct;
    }
    cli_exe
        .parent()
        .and_then(|deps| deps.parent())
        .unwrap_or(Path::new("."))
        .join(name)
}

struct Harness {
    state_dir: PathBuf,
    bridge_dir: PathBuf,
    endpoint: String,
    cli: PathBuf,
    app: PathBuf,
}

impl Harness {
    fn new() -> Self {
        let cli = PathBuf::from(env!("CARGO_BIN_EXE_rustcatch-cli"));
        let tag = unique("harness");
        let base = std::env::temp_dir().join(&tag);
        std::fs::create_dir_all(&base).unwrap();
        let endpoint = if cfg!(windows) {
            format!(r"\\.\pipe\{}", tag)
        } else {
            format!("/tmp/{}.sock", tag)
        };
        let app = app_binary(&cli);
        Self {
            state_dir: base.join("state"),
            bridge_dir: base.join("bridge"),
            endpoint,
            cli,
            app,
        }
    }

    fn spawn_app(&self) -> AppGuard {
        assert!(self.app.is_file(), "app binary missing: {}", self.app.display());
        // A previous run may have left its token; require a fresh one.
        let _ = std::fs::remove_file(self.bridge_dir.join("bridge-token"));
        let child = Command::new(&self.app)
            .args(["--headless", "--state-dir"])
            .arg(&self.state_dir)
            .env("RUSTCATCH_BRIDGE_DIR", &self.bridge_dir)
            .env("RUSTCATCH_BRIDGE_ENDPOINT", &self.endpoint)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn headless desktop");
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if self.bridge_dir.join("bridge-token").is_file() {
                let guard = AppGuard(child);
                // Wait until the new pipe accepts the new token (old process may still be exiting).
                let ready_deadline = Instant::now() + Duration::from_secs(10);
                while Instant::now() < ready_deadline {
                    let (code, _) = self.cli(&["status"]);
                    if code == 0 {
                        return guard;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                panic!("headless desktop bridge never accepted the fresh token");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("headless desktop did not publish a bridge token");
    }

    fn cli(&self, args: &[&str]) -> (i32, Value) {
        let output = Command::new(&self.cli)
            .arg("--no-start")
            .arg("--timeout-secs")
            .arg("10")
            .args(args)
            .env("RUSTCATCH_BRIDGE_DIR", &self.bridge_dir)
            .env("RUSTCATCH_BRIDGE_ENDPOINT", &self.endpoint)
            .env("RUSTCATCH_STATE_DIR", &self.state_dir)
            .output()
            .expect("run CLI");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let value: Value = serde_json::from_str(stdout.trim())
            .unwrap_or_else(|err| panic!("CLI JSON invalid: {} (stderr={})", err, String::from_utf8_lossy(&output.stderr)));
        (output.status.code().unwrap_or(-1), value)
    }

    fn ok(&self, args: &[&str]) -> Value {
        let (code, value) = self.cli(args);
        assert_eq!(code, 0, "args={:?} response={}", args, value);
        assert_eq!(value["ok"], true, "args={:?} response={}", args, value);
        value
    }
}

#[test]
fn full_cli_e2e_with_restart_and_recycle_bin() {
    let harness = Harness::new();
    let second_id;
    {
        let _app = harness.spawn_app();
        let status = harness.ok(&["status"]);
        assert_eq!(status["data"]["tasks_total"], 0);

        let download_dir = harness.state_dir.join("Downloads");
        let set = harness.ok(&["settings", "set", "download_dir", &download_dir.to_string_lossy()]);
        assert_eq!(
            set["data"]["settings"]["download_dir"],
            download_dir.to_string_lossy().as_ref()
        );
        let get = harness.ok(&["settings", "get"]);
        assert_eq!(
            get["data"]["effective_download_dir"],
            download_dir.to_string_lossy().as_ref()
        );

        let add = harness.ok(&[
            "add",
            "--url",
            "https://example.com/a.mp4",
            "--file-name",
            "a.mp4",
            "--no-start",
            "--idempotency-key",
            "e2e-idem-1",
        ]);
        let task_id = add["task_id"].as_str().unwrap().to_string();
        assert_eq!(add["data"]["already_existed"], false);
        assert_eq!(add["data"]["task"]["state"], "Queued");
        assert_eq!(
            add["data"]["task"]["directory"],
            download_dir.to_string_lossy().as_ref()
        );

        // Idempotent replay and dry-run must not create additional tasks.
        let replay = harness.ok(&[
            "add",
            "--url",
            "https://example.com/a.mp4",
            "--no-start",
            "--idempotency-key",
            "e2e-idem-1",
        ]);
        assert_eq!(replay["data"]["already_existed"], true);
        assert_eq!(replay["task_id"], task_id);
        harness.ok(&["add", "--url", "https://example.com/b.mp4", "--dry-run"]);
        let list = harness.ok(&["list"]);
        assert_eq!(list["data"]["total"], 1);

        let show = harness.ok(&["show", &task_id]);
        assert_eq!(show["data"]["task"]["file_name_hint"], "a.mp4");
        let cancel = harness.ok(&["cancel", &task_id]);
        assert_eq!(cancel["task_state"], "Cancelled");
        let dry = harness.ok(&["remove", &task_id, "--dry-run"]);
        assert_eq!(dry["data"]["will_remove_record"], true);
        assert_eq!(dry["data"]["files_touched"], json!([]));
        harness.ok(&["remove", &task_id]);

        // New task id proves counters survived state writes.
        let second = harness.ok(&["add", "--url", "https://example.com/c.mp4", "--no-start"]);
        second_id = second["task_id"].as_str().unwrap().to_string();
        assert_ne!(second_id, task_id);
        harness.ok(&["logs", "--lines", "10"]);
        harness.ok(&["shutdown"]);
    }

    // Inject a completed artifact into the persisted record to exercise delete-files.
    let artifact = harness.state_dir.join("artifact.mp4");
    std::fs::write(&artifact, b"video").unwrap();
    let tasks_path = harness.state_dir.join("tasks.json");
    let mut document: Value =
        serde_json::from_slice(&std::fs::read(&tasks_path).unwrap()).expect("tasks.json");
    {
        let tasks = document["tasks"].as_array_mut().expect("tasks array");
        let record = tasks
            .iter_mut()
            .find(|task| task["task_id"] == second_id)
            .expect("persisted task");
        record["owned_artifact_paths"] = json!([artifact.to_string_lossy()]);
    }
    std::fs::write(&tasks_path, serde_json::to_vec_pretty(&document).unwrap()).unwrap();
    assert!(artifact.is_file());

    {
        let _app = harness.spawn_app();
        let list = harness.ok(&["list"]);
        assert_eq!(list["data"]["total"], 1, "state must survive restart");
        let get = harness.ok(&["settings", "get"]);
        assert_eq!(
            get["data"]["settings"]["download_dir"],
            harness.state_dir.join("Downloads").to_string_lossy().as_ref()
        );
        let dry = harness.ok(&["delete-files", &second_id, "--dry-run"]);
        assert_eq!(dry["data"]["action"], "recycle_bin");
        assert_eq!(dry["data"]["files"][0]["path"], artifact.to_string_lossy().as_ref());
        assert!(artifact.is_file(), "dry-run must not delete anything");
        let (code, response) = harness.cli(&["delete-files", &second_id]);
        assert_eq!(code, 2, "missing --yes must be rejected");
        assert_eq!(response["ok"], false);
        harness.ok(&["delete-files", &second_id, "--yes"]);
        assert!(!artifact.exists(), "file must leave the download directory");
        let show = harness.ok(&["show", &second_id]);
        assert_eq!(show["data"]["task"]["state"], "Queued", "record must remain after delete-files");
        harness.ok(&["shutdown"]);
    }
}
