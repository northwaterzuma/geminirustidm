//! Background media worker. The egui thread never spawns or waits on processes.

use mdm_ipc::{ErrorCode, ErrorDetail, MediaIntent, MediaKind};
pub use mdm_tools::RequestHeaders;
use mdm_tools::{
    ComponentLockManifest, build_ytdlp_command, classify_ytdlp_stderr,
    extract_weibo_visitor_target,
};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

const COMPONENT_LOCK_JSON: &str = include_str!("../../../COMPONENT_LOCK.json");

#[derive(Debug, Clone)]
pub struct StartRequest {
    pub task_id: String,
    pub attempt_id: String,
    pub page_url: String,
    pub file_name_hint: String,
    pub output_dir: Option<String>,
    pub media_intent: Option<MediaIntent>,
    /// Browser request headers captured for sniffed media URLs (Referer/UA/Cookie).
    pub request_headers: RequestHeaders,
}

#[derive(Debug, Clone)]
pub enum WorkerEvent {
    Log {
        task_id: String,
        message: String,
    },
    Progress {
        task_id: String,
        attempt_id: String,
        bytes: u64,
    },
    Completed {
        task_id: String,
        attempt_id: String,
        /// Absolute path of the verified final artifact, when finalize_output found it.
        output_path: Option<String>,
    },
    Failed {
        task_id: String,
        attempt_id: String,
        error: ErrorDetail,
    },
}

fn cancel_key(task_id: &str, attempt_id: &str) -> String {
    format!("{}:{}", task_id, attempt_id)
}

struct RunningTask {
    cancelled: AtomicBool,
    pid: AtomicU32,
}

#[derive(Default)]
struct WorkerShared {
    running: Mutex<HashMap<String, Arc<RunningTask>>>,
    pre_cancelled: Mutex<HashSet<String>>,
    log_dir: Option<PathBuf>,
}

#[derive(Clone)]
pub struct WorkerHandle {
    start_tx: Sender<StartRequest>,
    shared: Arc<WorkerShared>,
}

impl WorkerHandle {
    pub fn start(&self, request: StartRequest) {
        let _ = self.start_tx.send(request);
    }

    /// Stops the given attempt: kills a running yt-dlp process tree, or marks a
    /// still-queued request so the worker skips it when dequeued.
    pub fn cancel(&self, task_id: &str, attempt_id: &str) {
        let key = cancel_key(task_id, attempt_id);
        let running = self
            .shared
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
            .cloned();
        match running {
            Some(task) => {
                task.cancelled.store(true, Ordering::SeqCst);
                let pid = task.pid.load(Ordering::SeqCst);
                if pid != 0 {
                    kill_process_tree(pid);
                }
            }
            None => {
                self.shared
                    .pre_cancelled
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(key);
            }
        }
    }
}

/// Terminates a yt-dlp process tree. On Windows `taskkill /T /F` also reaps
/// ffmpeg children; on unix TERM is followed by KILL after a short grace period.
pub fn kill_process_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let pid_owned = pid;
        thread::spawn(move || {
            thread::sleep(std::time::Duration::from_millis(400));
            let _ = Command::new("kill")
                .args(["-KILL", &pid_owned.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
    }
}

pub fn spawn_worker() -> (WorkerHandle, Receiver<WorkerEvent>) {
    spawn_worker_with_log_dir(None)
}

/// Same worker, but site-conversation logs are written under `state_dir/log_dir`.
pub fn spawn_worker_with_log_dir(
    log_dir: Option<PathBuf>,
) -> (WorkerHandle, Receiver<WorkerEvent>) {
    let (start_tx, start_rx) = mpsc::channel::<StartRequest>();
    let (event_tx, event_rx) = mpsc::channel::<WorkerEvent>();
    let shared = Arc::new(WorkerShared {
        log_dir,
        ..WorkerShared::default()
    });
    let shared_for_thread = Arc::clone(&shared);
    thread::spawn(move || {
        while let Ok(request) = start_rx.recv() {
            let key = cancel_key(&request.task_id, &request.attempt_id);
            let pre_cancelled = shared_for_thread
                .pre_cancelled
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key);
            if pre_cancelled {
                log(
                    &event_tx,
                    &request.task_id,
                    "任务已暂停/取消，跳过排队中的下载请求",
                );
                continue;
            }
            let running = Arc::new(RunningTask {
                cancelled: AtomicBool::new(false),
                pid: AtomicU32::new(0),
            });
            shared_for_thread
                .running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(key.clone(), Arc::clone(&running));
            handle_request(request, &event_tx, &running, shared_for_thread.log_dir.as_deref());
            shared_for_thread
                .running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key);
        }
    });
    (
        WorkerHandle {
            start_tx,
            shared,
        },
        event_rx,
    )
}

fn log(event_tx: &Sender<WorkerEvent>, task_id: &str, message: impl Into<String>) {
    let _ = event_tx.send(WorkerEvent::Log {
        task_id: task_id.to_string(),
        message: message.into(),
    });
}

fn fail(event_tx: &Sender<WorkerEvent>, task_id: &str, attempt_id: &str, error: ErrorDetail) {
    let _ = event_tx.send(WorkerEvent::Failed {
        task_id: task_id.to_string(),
        attempt_id: attempt_id.to_string(),
        error,
    });
}

fn load_manifest(root: &Path) -> Result<ComponentLockManifest, ErrorDetail> {
    let runtime_path = root.join("COMPONENT_LOCK.json");
    let json = match std::fs::read_to_string(&runtime_path) {
        Ok(json) => json,
        Err(_) => COMPONENT_LOCK_JSON.to_string(),
    };
    serde_json::from_str(&json).map_err(|err| ErrorDetail {
        code: ErrorCode::InternalError,
        message: format!("COMPONENT_LOCK.json 解析失败: {}", err),
        retryable: false,
        retry_after_ms: None,
    })
}

/// Directory containing rustcatch.exe. Site logs live here so they sit next
/// to the program, alongside the downloaded files, not in %LOCALAPPDATA%.
pub fn install_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn component_path(manifest: &ComponentLockManifest, root: &Path, id: &str) -> Option<PathBuf> {
    manifest
        .components
        .iter()
        .find(|component| component.id == id)
        .and_then(|component| component.relative_executable.as_ref())
        .map(|relative| root.join(relative))
}

fn format_expr(intent: Option<&MediaIntent>) -> &'static str {
    match intent.map(|intent| intent.kind) {
        Some(MediaKind::AudioOnly) => "ba/b",
        Some(MediaKind::VideoOnly) => "bv*/b",
        Some(MediaKind::SubtitlesOnly) => "sub",
        _ => "bv*+ba/b",
    }
}

fn output_stem(file_name_hint: &str) -> &str {
    file_name_hint
        .rsplit_once('.')
        .map(|(stem, _)| stem)
        .filter(|stem| !stem.is_empty())
        .unwrap_or(file_name_hint)
}

/// Empty output directory falls back to a `Downloads` sub-folder next to the executable.
fn resolve_output_dir(requested: Option<&str>, root: &Path) -> PathBuf {
    match requested.map(str::trim) {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => root.join("Downloads"),
    }
}

fn output_template(request: &StartRequest, out_dir: &Path) -> String {
    // Keep `%(ext)s` so yt-dlp writes the real container extension (e.g. `.mp4`)
    // instead of an extensionless file that Windows cannot open by double-click.
    format!(
        "{}.%(ext)s",
        out_dir
            .join(output_stem(&request.file_name_hint))
            .to_string_lossy()
    )
}

/// yt-dlp fragment files look like `<stem>.f399.mp4`; the merged file keeps only `<stem>.<ext>`.
fn is_fragment(name: &str, stem: &str) -> bool {
    let prefix = format!("{}.f", stem);
    let Some(rest) = name.strip_prefix(&prefix) else {
        return false;
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    !digits.is_empty() && rest[digits.len()..].starts_with('.')
}

fn probe_has_audio(ffprobe: &Path, file: &Path) -> bool {
    Command::new(ffprobe)
        .args(["-v", "error", "-show_entries", "stream=codec_type", "-of", "csv=p=0"])
        .arg(file)
        .output()
        .map(|out| {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .any(|line| line.trim() == "audio")
        })
        .unwrap_or(false)
}

/// Verifies the merged output, removes yt-dlp fragments kept by `--keep-video`,
/// and returns a human-readable completion line with the final absolute path.
fn finalize_output(
    out_dir: &Path,
    file_name_hint: &str,
    ffprobe: &Path,
) -> Result<(String, PathBuf), String> {
    let stem = output_stem(file_name_hint);
    let entries = std::fs::read_dir(out_dir)
        .map_err(|err| format!("读取输出目录失败: {}", err))?;
    let mut media_candidates = Vec::new();
    let mut other_candidates = Vec::new();
    let mut fragments = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(stem) {
            continue;
        }
        if is_fragment(&name, stem) {
            fragments.push(entry.path());
            continue;
        }
        let ext = name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .unwrap_or_default();
        // Partial / sidecar files are never finished artifacts.
        if matches!(ext.as_str(), "part" | "ytdl" | "tmp" | "aria2") {
            continue;
        }
        if matches!(
            ext.as_str(),
            "mp4" | "webm" | "mkv" | "mov" | "m4a" | "mp3" | "flac" | "opus"
        ) {
            media_candidates.push(entry.path());
        } else {
            other_candidates.push(entry.path());
        }
    }
    let pick_latest = |mut paths: Vec<PathBuf>| {
        paths.sort_by_key(|path| std::fs::metadata(path).and_then(|m| m.modified()).ok());
        paths.pop()
    };
    // Direct browser downloads (zip/exe/pdf/...) produce no merged media file.
    let final_path = pick_latest(media_candidates)
        .or_else(|| pick_latest(other_candidates))
        .ok_or_else(|| format!("未在 {} 找到下载成品", out_dir.display()))?;
    let has_audio = probe_has_audio(ffprobe, &final_path);
    let mut removed = 0usize;
    for fragment in fragments {
        if std::fs::remove_file(&fragment).is_ok() {
            removed += 1;
        }
    }
    Ok((
        format!(
            "下载完成: {} | 音轨: {} | 已清理 {} 个中间文件",
            final_path.display(),
            if has_audio { "有" } else { "无" },
            removed
        ),
        final_path,
    ))
}

fn parse_size_token(token: &str) -> Option<u64> {
    let lower = token.to_ascii_lowercase();
    for (suffix, factor) in [
        ("gib", 1024.0 * 1024.0 * 1024.0),
        ("mib", 1024.0 * 1024.0),
        ("kib", 1024.0),
        ("gb", 1000.0 * 1000.0 * 1000.0),
        ("mb", 1000.0 * 1000.0),
        ("kb", 1000.0),
    ] {
        if let Some(number) = lower.strip_suffix(suffix) {
            if let Ok(value) = number.parse::<f64>() {
                return Some((value * factor) as u64);
            }
        }
    }
    None
}

/// Parses yt-dlp `[download]` progress lines into downloaded bytes.
/// HLS lines look like `[download]  75.4% of ~   2.51GiB at 38.82MiB/s ...`;
/// the size after `of` is the *total*, so downloaded bytes = percentage * total.
fn parse_downloaded_bytes(line: &str) -> Option<u64> {
    let body = line.split_once("] ").map(|(_, rest)| rest).unwrap_or(line);
    let tokens: Vec<&str> = body.split_whitespace().collect();
    let percentage = tokens.iter().find_map(|token| {
        token
            .strip_suffix('%')
            .and_then(|number| number.parse::<f64>().ok())
    });
    let total = tokens.iter().find_map(|token| parse_size_token(token));
    match (percentage, total) {
        (Some(pct), Some(total)) => Some(((total as f64) * pct.clamp(0.0, 100.0) / 100.0) as u64),
        (None, Some(total)) => Some(total),
        _ => None,
    }
}

/// Writes the terminal `result` record on drop, whatever path `handle_request`
/// takes. Explicit success/cancel/error can be set by the caller.
struct SiteLogOutcome<'a> {
    log: &'a crate::site_log::SiteLog,
    success: bool,
    cancelled: bool,
    error: Option<String>,
}

impl<'a> SiteLogOutcome<'a> {
    fn new(log: &'a crate::site_log::SiteLog) -> Self {
        Self {
            log,
            success: false,
            cancelled: false,
            error: Some("未完成（worker 提前退出）".to_string()),
        }
    }

    fn succeed(&mut self) {
        self.success = true;
        self.error = None;
    }

    fn cancel(&mut self) {
        self.cancelled = true;
        self.error = None;
    }

    fn fail(&mut self, message: impl Into<String>) {
        self.error = Some(message.into());
    }
}

impl Drop for SiteLogOutcome<'_> {
    fn drop(&mut self) {
        self.log.write(
            &crate::site_log::result_record(
                self.success,
                self.cancelled,
                self.error.as_deref(),
                None,
            ),
            true,
        );
    }
}

/// yt-dlp prints a deprecation notice when cookies are passed via `--add-header`;
/// it is harmless and must not be logged as an error line.
fn strip_deprecation_warnings(stderr: &str) -> String {
    stderr
        .lines()
        .filter(|line| !line.trim_start().starts_with("Deprecated Feature:"))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn handle_request(
    request: StartRequest,
    event_tx: &Sender<WorkerEvent>,
    running: &RunningTask,
    log_dir: Option<&Path>,
) {
    if running.cancelled.load(Ordering::SeqCst) {
        return;
    }
    let site_log = crate::site_log::SiteLog::open(
        log_dir,
        &request.task_id,
        &request.attempt_id,
    );
    // A Drop guard guarantees a `result` line on every exit path (cancel,
    // component-gate rejection, spawn error, success), so no session file is
    // ever left without an outcome for the AI to read.
    let mut outcome_state = SiteLogOutcome::new(&site_log);
    log(
        event_tx,
        &request.task_id,
        format!(
            "worker 已启动，attempt={}，准备校验媒体组件",
            request.attempt_id
        ),
    );

    let root = install_root();
    let manifest = match load_manifest(&root) {
        Ok(manifest) => manifest,
        Err(error) => {
            log(event_tx, &request.task_id, error.message.clone());
            outcome_state.fail(&error.message);
            fail(event_tx, &request.task_id, &request.attempt_id, error);
            return;
        }
    };
    let component_set_id = match manifest.verify_ready_for_execution(&root) {
        Ok(set_id) => set_id,
        Err(error) => {
            let message = format!(
                "组件闸门拒绝执行：{}。COMPONENT_LOCK 必须先解析并核验 yt-dlp/EJS/Deno/FFmpeg；当前包未内置已验证组件。",
                error.message
            );
            log(event_tx, &request.task_id, &message);
            outcome_state.fail(&message);
            fail(
                event_tx,
                &request.task_id,
                &request.attempt_id,
                ErrorDetail {
                    code: error.code,
                    message,
                    retryable: false,
                    retry_after_ms: None,
                },
            );
            return;
        }
    };
    log(
        event_tx,
        &request.task_id,
        format!("组件集 {} 校验通过，准备调用受控 yt-dlp", component_set_id),
    );

    let ytdlp_bin = match component_path(&manifest, &root, "yt-dlp") {
        Some(path) => path,
        None => {
            let error = ErrorDetail {
                code: ErrorCode::ToolUnavailable,
                message: "COMPONENT_LOCK 缺少 yt-dlp 可执行路径".to_string(),
                retryable: false,
                retry_after_ms: None,
            };
            outcome_state.fail(&error.message);
            fail(event_tx, &request.task_id, &request.attempt_id, error);
            return;
        }
    };
    let deno_bin = component_path(&manifest, &root, "deno")
        .unwrap_or_else(|| root.join("components/deno/deno.exe"));
    let ffmpeg_bin = component_path(&manifest, &root, "ffmpeg")
        .unwrap_or_else(|| root.join("components/ffmpeg/ffmpeg.exe"));
    let ffprobe_bin = component_path(&manifest, &root, "ffprobe")
        .unwrap_or_else(|| root.join("components/ffmpeg/ffprobe.exe"));
    let out_dir = resolve_output_dir(request.output_dir.as_deref(), &root);
    if let Err(error) = std::fs::create_dir_all(&out_dir) {
        let detail = ErrorDetail {
            code: ErrorCode::InternalError,
            message: format!("创建下载目录失败 {}: {}", out_dir.display(), error),
            retryable: false,
            retry_after_ms: None,
        };
        log(event_tx, &request.task_id, detail.message.clone());
        outcome_state.fail(&detail.message);
        fail(event_tx, &request.task_id, &request.attempt_id, detail);
        return;
    }
    log(
        event_tx,
        &request.task_id,
        format!("下载目录: {}", out_dir.display()),
    );
    // Run yt-dlp with a controlled argv. Returns (success, stderr, all stdout lines).
    // stdout lines are retained so a Weibo visitor-gate redirect can be recovered
    // on failure and the real media page retried once.
    struct RunOutcome {
        success: bool,
        cancelled: bool,
        stderr: String,
        stdout_lines: Vec<String>,
    }

    let run_once = |page_url: &str,
                    event_tx: &Sender<WorkerEvent>,
                    request: &StartRequest|
     -> Result<RunOutcome, ErrorDetail> {
        let spec = build_ytdlp_command(
            &ytdlp_bin,
            ffmpeg_bin.parent().unwrap_or(&root),
            &deno_bin,
            "",
            format_expr(request.media_intent.as_ref()),
            &output_template(request, &out_dir),
            page_url,
            4,
            if request.request_headers.is_empty() {
                None
            } else {
                Some(&request.request_headers)
            },
        )?;
        log(
            event_tx,
            &request.task_id,
            format!(
                "执行命令: {}（argv 由受控构造器生成，不经 shell）",
                spec.executable
            ),
        );

        // Forensic record: exact argv and network context, before any process
        // is spawned. The effective proxy here is the `--proxy` value the
        // controlled constructor produced (empty means direct connection).
        let effective_proxy = spec
            .args
            .iter()
            .position(|a| a == "--proxy")
            .and_then(|i| spec.args.get(i + 1))
            .cloned()
            .unwrap_or_default();
        site_log.write(
            &crate::site_log::meta_record(
                &request.task_id,
                &request.attempt_id,
                page_url,
                &spec.args,
                &component_set_id,
                &crate::site_log::network_context(&effective_proxy, true),
            ),
            true,
        );

        let mut command = Command::new(&spec.executable);
        command.args(&spec.args);
        command.env_clear();
        for key in ["SystemRoot", "TEMP", "TMP"] {
            if let Ok(value) = std::env::var(key) {
                command.env(key, value);
            }
        }
        command.envs(spec.clean_env.clone());
        command.stdout(Stdio::piped()).stderr(Stdio::piped());

        let mut child = command.spawn().map_err(|error| ErrorDetail {
            code: ErrorCode::ToolUnavailable,
            message: format!("yt-dlp 启动失败: {}", error),
            retryable: false,
            retry_after_ms: None,
        })?;
        let pid = child.id();
        running.pid.store(pid, Ordering::SeqCst);
        if running.cancelled.load(Ordering::SeqCst) {
            kill_process_tree(pid);
        }
        let stdout = child.stdout.take().expect("stdout piped");
        let stderr = child.stderr.take().expect("stderr piped");
        let stderr_thread = thread::spawn(move || {
            BufReader::new(stderr)
                .lines()
                .filter_map(Result::ok)
                .collect::<Vec<_>>()
                .join("\n")
        });

        let mut stdout_lines = Vec::new();
        for line_result in BufReader::new(stdout).lines() {
            let line = match line_result {
                Ok(line) => line,
                Err(error) => {
                    log(
                        event_tx,
                        &request.task_id,
                        format!("读取 stdout 失败: {}", error),
                    );
                    break;
                }
            };
            log(event_tx, &request.task_id, line.clone());
            site_log.write(&crate::site_log::stream_record("stdout", &line), false);
            if let Some(bytes) = parse_downloaded_bytes(&line) {
                let _ = event_tx.send(WorkerEvent::Progress {
                    task_id: request.task_id.clone(),
                    attempt_id: request.attempt_id.clone(),
                    bytes,
                });
            }
            stdout_lines.push(line);
        }

        let status = child.wait().map_err(|error| ErrorDetail {
            code: ErrorCode::InternalError,
            message: format!("等待 yt-dlp 失败: {}", error),
            retryable: false,
            retry_after_ms: None,
        })?;
        let cancelled = running.cancelled.load(Ordering::SeqCst);
        let stderr_text = strip_deprecation_warnings(&stderr_thread.join().unwrap_or_default());
        for line in stderr_text.lines() {
            site_log.write(&crate::site_log::stream_record("stderr", line), false);
        }
        if !stderr_text.trim().is_empty() && !cancelled {
            log(
                event_tx,
                &request.task_id,
                format!("yt-dlp stderr: {}", stderr_text),
            );
        }
        Ok(RunOutcome {
            success: status.success() && !cancelled,
            cancelled,
            stderr: stderr_text,
            stdout_lines,
        })
    };

    let mut current_url = request.page_url.clone();
    let (success, stderr_text) = match run_once(&current_url, event_tx, &request) {
        Ok(outcome) if outcome.cancelled => {
            outcome_state.cancel();
            log(
                event_tx,
                &request.task_id,
                "下载已暂停/取消，yt-dlp 进程已终止",
            );
            return;
        }
        Ok(RunOutcome { success: true, stderr, .. }) => {
            outcome_state.succeed();
            (true, stderr)
        }
        Ok(outcome) => {
            let stderr = outcome.stderr;
            let stdout_lines = outcome.stdout_lines;
            // The gate URL can appear on stdout (`[redirect] Following redirect to ...`)
            // or only on stderr (`ERROR: Unsupported URL: https://passport.weibo.com/...`).
            let recovered = stdout_lines
                .iter()
                .map(String::as_str)
                .chain(stderr.lines())
                .find_map(|line| extract_weibo_visitor_target(line));
            if let Some(real_url) = recovered.filter(|url| url != &current_url) {
                log(
                    event_tx,
                    &request.task_id,
                    format!(
                        "检测到微博访客校验跳转，已从重定向中还原真实地址并重试一次: {}",
                        real_url
                    ),
                );
                current_url = real_url;
                match run_once(&current_url, event_tx, &request) {
                    Ok(outcome) if outcome.cancelled => {
                        outcome_state.cancel();
                        log(
                            event_tx,
                            &request.task_id,
                            "下载已暂停/取消，yt-dlp 进程已终止",
                        );
                        return;
                    }
                    Ok(outcome) => {
                        if outcome.success {
                            outcome_state.succeed();
                        }
                        (outcome.success, outcome.stderr)
                    }
                    Err(error) => {
                        outcome_state.fail(&error.message);
            fail(event_tx, &request.task_id, &request.attempt_id, error);
                        return;
                    }
                }
            } else {
                let (_, error) = classify_ytdlp_stderr(&stderr);
                let error = if stderr.trim().is_empty() {
                    ErrorDetail {
                        code: ErrorCode::InternalError,
                        message: "yt-dlp 失败且 stderr 为空".to_string(),
                        retryable: false,
                        retry_after_ms: None,
                    }
                } else {
                    error
                };
                outcome_state.fail(&error.message);
            fail(event_tx, &request.task_id, &request.attempt_id, error);
                return;
            }
        }
        Err(error) => {
            outcome_state.fail(&error.message);
            fail(event_tx, &request.task_id, &request.attempt_id, error);
            return;
        }
    };

    if success {
        if running.cancelled.load(Ordering::SeqCst) {
            log(
                event_tx,
                &request.task_id,
                "下载已暂停/取消，未提交成品",
            );
            return;
        }
        let mut output_path = None;
        match finalize_output(&out_dir, &request.file_name_hint, &ffprobe_bin) {
            Ok((summary, path)) => {
                output_path = Some(path.to_string_lossy().to_string());
                log(event_tx, &request.task_id, summary);
            }
            Err(error) => log(
                event_tx,
                &request.task_id,
                format!("成品校验提示: {}", error),
            ),
        }
        let _ = event_tx.send(WorkerEvent::Completed {
            task_id: request.task_id.clone(),
            attempt_id: request.attempt_id.clone(),
            output_path,
        });
    } else {
        let (_, error) = classify_ytdlp_stderr(&stderr_text);
        let error = if stderr_text.trim().is_empty() {
            ErrorDetail {
                code: ErrorCode::InternalError,
                message: "yt-dlp 失败且 stderr 为空".to_string(),
                retryable: false,
                retry_after_ms: None,
            }
        } else {
            error
        };
        outcome_state.fail(&error.message);
        fail(event_tx, &request.task_id, &request.attempt_id, error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_log_is_written_with_meta_and_result() {
        let dir = std::env::temp_dir().join(format!("rc-sitelog-{}", uuid::Uuid::new_v4()));
        let log_root = dir.join("logs");
        let (handle, events) = spawn_worker_with_log_dir(Some(dir.clone()));
        handle.start(StartRequest {
            task_id: "task-site-log".to_string(),
            attempt_id: "att-site-log".to_string(),
            page_url: "https://youtu.be/abc?token=SECRET".to_string(),
            file_name_hint: "abc.mp4".to_string(),
            output_dir: None,
            media_intent: None,
            request_headers: RequestHeaders::default(),
        });
        // Component gate rejects before any network call; a result line must
        // still be present via the Drop guard.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if matches!(events.recv_timeout(std::time::Duration::from_millis(100)), Ok(WorkerEvent::Failed { .. })) {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        let files: Vec<_> = std::fs::read_dir(&log_root)
            .expect("logs dir created")
            .flatten()
            .map(|e| e.path())
            .collect();
        assert!(files.iter().any(|p| p.file_name().unwrap().to_string_lossy() == "README.txt"));
        assert!(files.iter().any(|p| p.file_name().unwrap().to_string_lossy() == "index.jsonl"));
        let session = files
            .iter()
            .find(|p| p.file_name().unwrap().to_string_lossy().starts_with("session-"))
            .expect("session file created");
        let text = std::fs::read_to_string(session).unwrap();
        // Component gate rejects before argv/meta is built, so only result is
        // expected here; full meta+stream records are covered by the real E2E.
        assert!(text.contains("\"kind\":\"result\""), "{}", text);
        assert!(!text.contains("SECRET"), "URL token must be redacted: {}", text);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unresolved_component_lock_reports_tool_unavailable() {
        let (handle, events) = spawn_worker();
        handle.start(StartRequest {
            task_id: "task-test".to_string(),
            attempt_id: "att-test".to_string(),
            page_url: "https://youtu.be/l7sCL3geF0U".to_string(),
            file_name_hint: "youtube_l7sCL3geF0U.mp4".to_string(),
            output_dir: None,
            media_intent: None,
            request_headers: RequestHeaders::default(),
        });

        let mut failure = None;
        for _ in 0..4 {
            match events.recv_timeout(std::time::Duration::from_secs(2)) {
                Ok(WorkerEvent::Failed { error, .. }) => {
                    failure = Some(error);
                    break;
                }
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        let failure = failure.expect("worker must report a terminal failure");
        assert_eq!(failure.code, ErrorCode::ToolUnavailable);
        assert!(failure.message.contains("COMPONENT_LOCK"));
    }

    #[test]
    fn cancel_before_start_skips_queued_request_without_failing_task() {
        let (handle, events) = spawn_worker();
        handle.cancel("task-skip", "att-skip");
        handle.start(StartRequest {
            task_id: "task-skip".to_string(),
            attempt_id: "att-skip".to_string(),
            page_url: "https://youtu.be/l7sCL3geF0U".to_string(),
            file_name_hint: "skip.mp4".to_string(),
            output_dir: None,
            media_intent: None,
            request_headers: RequestHeaders::default(),
        });
        let mut saw_skip_log = false;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            match events.recv_timeout(std::time::Duration::from_millis(200)) {
                Ok(WorkerEvent::Log { message, .. }) if message.contains("跳过排队") => {
                    saw_skip_log = true;
                    break;
                }
                Ok(WorkerEvent::Failed { .. }) => panic!("cancelled request must not emit Failed"),
                Ok(_) => continue,
                Err(_) => continue,
            }
        }
        assert!(saw_skip_log, "worker must skip a pre-cancelled queued request");
    }

    #[test]
    fn kill_process_tree_terminates_a_child_process() {
        #[cfg(windows)]
        let mut child = Command::new("cmd")
            .args(["/C", "ping -n 30 127.0.0.1 > nul"])
            .spawn()
            .expect("spawn ping");
        #[cfg(unix)]
        let mut child = Command::new("sleep").arg("30").spawn().expect("spawn sleep");
        let pid = child.id();
        kill_process_tree(pid);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut exited = false;
        while std::time::Instant::now() < deadline {
            if let Ok(Some(_)) = child.try_wait() {
                exited = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if !exited {
            let _ = child.kill();
        }
        assert!(exited, "kill_process_tree must terminate pid {}", pid);
    }

    #[test]
    fn empty_output_dir_falls_back_to_downloads_subfolder() {
        let root = Path::new("C:/apps/rustcatch");
        let resolved = resolve_output_dir(None, root);
        assert_eq!(resolved, root.join("Downloads"));
        assert_eq!(
            resolve_output_dir(Some("  D:/videos  "), root),
            PathBuf::from("D:/videos")
        );
        assert_eq!(
            resolve_output_dir(Some("   "), root),
            root.join("Downloads")
        );

        let request = StartRequest {
            task_id: "t".into(),
            attempt_id: "a".into(),
            page_url: "https://youtu.be/x".into(),
            file_name_hint: "youtube_x.mp4".into(),
            output_dir: None,
            media_intent: None,
            request_headers: RequestHeaders::default(),
        };
        assert_eq!(
            output_template(&request, &resolved),
            format!(
                "{}.%(ext)s",
                root.join("Downloads").join("youtube_x").to_string_lossy()
            )
        );
    }

    #[test]
    fn progress_line_reports_downloaded_bytes_not_total() {
        // HLS progress line: 75.4% of ~2.51GiB => ~1.89GiB downloaded.
        let line = "[download]  75.4% of ~   2.51GiB at   38.82MiB/s ETA 00:17 (frag 711/943)";
        let bytes = parse_downloaded_bytes(line).expect("bytes");
        let expected = (2.51 * 1024.0 * 1024.0 * 1024.0_f64 * 0.754) as u64;
        let diff = bytes.abs_diff(expected);
        assert!(diff < 1024 * 1024, "bytes={} expected≈{}", bytes, expected);
        // Completed line still reports the full size.
        assert_eq!(
            parse_downloaded_bytes("[download] 100% of 62.58MiB in 00:00:14"),
            Some((62.58 * 1024.0 * 1024.0) as u64)
        );
        // Speed tokens (MiB/s) are not mistaken for sizes.
        assert_eq!(parse_downloaded_bytes("[download] Destination: out.mp4"), None);
    }

    #[test]
    fn fragment_files_are_detected_but_merged_output_is_kept() {
        assert!(is_fragment("youtube_x.f399.mp4", "youtube_x"));
        assert!(is_fragment("youtube_x.f251.webm", "youtube_x"));
        assert!(!is_fragment("youtube_x.webm", "youtube_x"));
        assert!(!is_fragment("youtube_x.mp4", "youtube_x"));
        assert!(!is_fragment("other.f399.mp4", "youtube_x"));
    }

    #[test]
    fn finalize_output_removes_fragments_and_reports_final_path() {
        let root = std::env::temp_dir().join(format!(
            "rustcatch-finalize-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&root).expect("create temp dir");
        let stem = "youtube_x";
        std::fs::write(root.join(format!("{}.f399.mp4", stem)), b"video").unwrap();
        std::fs::write(root.join(format!("{}.f251.webm", stem)), b"audio").unwrap();
        std::fs::write(root.join(format!("{}.webm", stem)), b"merged").unwrap();
        std::fs::write(root.join("unrelated.txt"), b"keep").unwrap();

        let (summary, final_path) = finalize_output(
            &root,
            "youtube_x.mp4",
            Path::new("C:/nonexistent/ffprobe.exe"),
        )
        .expect("finalize must find merged output");
        assert!(summary.contains("音轨: 无"), "summary={}", summary);
        assert!(summary.contains("已清理 2 个中间文件"), "summary={}", summary);
        assert_eq!(final_path, root.join(format!("{}.webm", stem)));
        assert!(!root.join(format!("{}.f399.mp4", stem)).exists());
        assert!(!root.join(format!("{}.f251.webm", stem)).exists());
        assert!(root.join(format!("{}.webm", stem)).exists());
        assert!(root.join("unrelated.txt").exists());

        let _ = std::fs::remove_dir_all(&root);
    }
}
