//! Background-owned application core: the single writer for tasks, settings,
//! logs and worker/bridge side effects. The egui thread only reads snapshots.

use crate::bridge::process_bridge_envelope;
use crate::model::TaskRecord;
use crate::runner::{RequestHeaders, StartRequest, WorkerEvent, WorkerHandle};
use crate::store::{
    PersistedTasks, PROGRESS_FLUSH_INTERVAL, Settings, StateStore, recover_on_startup,
};
use crate::task_coordinator::TaskCoordinator;
use mdm_ipc::{
    CallerOriginKind, CallerScope, CapabilityScope, CollisionPolicy, ControlOp, DirectoryPolicy,
    ErrorCode, ErrorDetail, MediaIntent, MediaKind, MediaPreset, OutputPolicy,
    SizeKind, SourceSpec, SubtitlePolicy, TaskState,
};
use mdm_tools::video::extract_youtube_identity;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Info,
    Progress,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    pub time: String,
    pub level: LogLevel,
    pub task_id: String,
    pub message: String,
}

/// Locks through an `Arc` reference without borrowing the surrounding UI struct.
pub fn lock_core(core: &Arc<Mutex<AppCore>>) -> MutexGuard<'_, AppCore> {
    core.lock().unwrap_or_else(|err| err.into_inner())
}

pub fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn utc_now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn error(code: ErrorCode, message: impl Into<String>) -> ErrorDetail {
    ErrorDetail {
        code,
        message: message.into(),
        retryable: false,
        retry_after_ms: None,
    }
}

fn safe_file_stem(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == '_');
    if cleaned.is_empty() {
        "download".to_string()
    } else {
        cleaned.to_string()
    }
}

/// Default save directory: `Downloads` next to the running executable.
pub fn default_download_directory() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|parent| parent.join("Downloads")))
        .map(|path| path.to_string_lossy().to_string())
        .unwrap_or_else(|| "Downloads".to_string())
}

/// Maps a category-tree label to a predicate over task records.
pub fn task_matches_category(task: &TaskRecord, category: &str) -> bool {
    if category.starts_with("所有下载") {
        return true;
    }
    if category.starts_with("未完成") {
        return !matches!(task.state, TaskState::Completed | TaskState::Cancelled);
    }
    if category.starts_with("已完成") {
        return task.state == TaskState::Completed;
    }
    if category.starts_with("主队列") {
        return task.queue_id == "main";
    }
    if category.starts_with("同步队列") {
        return task.queue_id == "sync";
    }
    task.category == category
}

pub fn default_media_intent() -> MediaIntent {
    MediaIntent {
        version: 1,
        kind: MediaKind::VideoAudio,
        preset: MediaPreset::HighestQuality,
        max_height: None,
        codec_preference: vec!["av1".into(), "vp9".into(), "h264".into()],
        container: "auto".into(),
        hdr: "preserve".into(),
        audio_language: "original".into(),
        subtitles: SubtitlePolicy {
            languages: vec![],
            source: "manual_preferred".into(),
            mode: "sidecar".into(),
            required: false,
        },
        allow_quality_downgrade: false,
        allow_transcode: false,
        require_exact_format: false,
        selected_format_ids: vec![],
    }
}

pub fn ui_caller() -> CallerScope {
    CallerScope {
        os_user: "local-desktop-user".to_string(),
        origin_kind: CallerOriginKind::DesktopUi,
        instance_id: "desktop-ui".to_string(),
        profile_id: "default".to_string(),
        capabilities: vec![
            CapabilityScope::Read,
            CapabilityScope::Add,
            CapabilityScope::Control,
            CapabilityScope::DeleteFiles,
            CapabilityScope::InspectNetwork,
            CapabilityScope::ManageQueue,
            CapabilityScope::ManageLimits,
        ],
    }
}

/// Stable CLI identity: idempotency keys survive process restarts.
pub fn cli_caller() -> CallerScope {
    CallerScope {
        os_user: std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "local-user".to_string()),
        origin_kind: CallerOriginKind::LocalCli,
        instance_id: "cli".to_string(),
        profile_id: "default".to_string(),
        capabilities: vec![
            CapabilityScope::Read,
            CapabilityScope::Add,
            CapabilityScope::Control,
            CapabilityScope::DeleteFiles,
            CapabilityScope::InspectNetwork,
            CapabilityScope::ManageQueue,
            CapabilityScope::ManageLimits,
        ],
    }
}

fn is_safe_http_url(url: &str) -> bool {
    !url.starts_with('-')
        && (url.starts_with("http://") || url.starts_with("https://"))
        && !url.chars().any(|c| c == '\r' || c == '\n' || c == '\0')
}

/// Input for `add` (shared by CLI dispatcher and UI add dialog).
#[derive(Debug, Clone)]
pub struct AddTaskRequest {
    pub url: String,
    pub media_url: Option<String>,
    pub media_kind: Option<String>,
    pub file_name_hint: Option<String>,
    pub directory: Option<String>,
    pub queue_id: Option<String>,
    pub request_headers: RequestHeaders,
    pub start: bool,
    pub idempotency_key: Option<String>,
    pub media_intent: Option<MediaIntent>,
}

impl Default for AddTaskRequest {
    fn default() -> Self {
        Self {
            url: String::new(),
            media_url: None,
            media_kind: None,
            file_name_hint: None,
            directory: None,
            queue_id: None,
            request_headers: RequestHeaders::default(),
            start: true,
            idempotency_key: None,
            media_intent: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AddTaskOutcome {
    pub task: TaskRecord,
    pub started: bool,
    pub already_existed: bool,
}

/// Derives a file name hint from a URL the same way the UI add dialog does.
pub fn derive_file_name_hint(raw_url: &str) -> String {
    let Ok(parsed) = url::Url::parse(raw_url) else {
        return "download.bin".to_string();
    };
    if let Some((_, media_id)) = extract_youtube_identity(raw_url) {
        return format!("youtube_{}.mp4", safe_file_stem(&media_id));
    }
    let last = parsed
        .path_segments()
        .and_then(|segments| segments.last().map(str::to_string))
        .filter(|segment| !segment.is_empty())
        .unwrap_or_else(|| "download.bin".to_string());
    let stem = safe_file_stem(&last);
    if stem.contains('.') {
        stem
    } else {
        format!("{}.bin", stem)
    }
}

/// The authoritative in-memory state, owned by the background service thread.
pub struct AppCore {
    pub coordinator: TaskCoordinator,
    pub settings: Settings,
    pub store: StateStore,
    pub worker: WorkerHandle,
    pub worker_headers: HashMap<String, RequestHeaders>,
    pub log_lines: Vec<LogLine>,
    pub queue_running: bool,
    pub shutdown_requested: bool,
    pub show_requested: bool,
    pub startup_warnings: Vec<String>,
    pub last_flush_error: Option<String>,
    state_dirty: bool,
    pub(crate) progress_dirty: bool,
    last_progress_flush: Instant,
    started_at: Instant,
}

impl AppCore {
    pub fn new(store: StateStore, worker: WorkerHandle) -> Self {
        let (settings, mut warnings) = store.load_settings();
        let loaded = store.load_tasks();
        warnings.extend(loaded.warnings);
        let mut coordinator = TaskCoordinator::new();
        if let Some(state) = loaded.state {
            if let Err(err) = state.apply_to(&mut coordinator) {
                warnings.push(format!("恢复任务状态失败: {}", err));
            }
        }
        let recovered = recover_on_startup(&mut coordinator);
        let mut core = Self {
            coordinator,
            settings,
            store,
            worker,
            worker_headers: HashMap::new(),
            log_lines: Vec::new(),
            queue_running: false,
            shutdown_requested: false,
            show_requested: false,
            startup_warnings: warnings.clone(),
            last_flush_error: None,
            state_dirty: recovered > 0 || !warnings.is_empty(),
            progress_dirty: false,
            last_progress_flush: Instant::now(),
            started_at: Instant::now(),
        };
        for warning in warnings {
            core.push_log(LogLevel::Error, "startup", warning);
        }
        if recovered > 0 {
            core.push_log(
                LogLevel::Info,
                "startup",
                format!("已从上次异常退出恢复 {} 个任务（可继续/重试）", recovered),
            );
        }
        if core.state_dirty {
            core.persist_state_now();
        }
        core
    }

    pub fn effective_download_dir(&self) -> String {
        self.settings
            .download_dir
            .clone()
            .filter(|dir| !dir.trim().is_empty())
            .unwrap_or_else(default_download_directory)
    }

    pub fn push_log(&mut self, level: LogLevel, task_id: &str, message: impl Into<String>) {
        let line = LogLine {
            time: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            level,
            task_id: task_id.to_string(),
            message: message.into(),
        };
        // Append every line to <state_dir>/rustcatch.log for post-mortem
        // debugging (yt-dlp stdout/stderr, failure classification). The UI
        // buffer stays capped; the on-disk log is append-only and never fails
        // the caller.
        if let Ok(json) = serde_json::to_string(&line) {
            self.store.append_log_line(&json);
        }
        self.log_lines.push(line);
        if self.log_lines.len() > 500 {
            self.log_lines.remove(0);
        }
    }

    /// Synchronous atomic save for state transitions. Progress-only changes use `flush_progress_if_due`.
    pub fn persist_state_now(&mut self) {
        if !self.store.is_persistent() {
            self.state_dirty = false;
            self.progress_dirty = false;
            return;
        }
        let state = PersistedTasks::from_coordinator(&self.coordinator, utc_now());
        match self.store.save_tasks(&state, true) {
            Ok(()) => {
                self.last_flush_error = None;
                self.state_dirty = false;
                self.progress_dirty = false;
                self.last_progress_flush = Instant::now();
            }
            Err(err) => {
                self.last_flush_error = Some(err.clone());
                self.state_dirty = true;
                self.push_log(LogLevel::Error, "persistence", err);
            }
        }
    }

    /// Throttled progress flush. Returns true when a write happened.
    pub fn flush_progress_if_due(&mut self, now: Instant) -> bool {
        if !self.store.is_persistent() || !self.progress_dirty {
            return false;
        }
        if now.duration_since(self.last_progress_flush) < PROGRESS_FLUSH_INTERVAL {
            return false;
        }
        let state = PersistedTasks::from_coordinator(&self.coordinator, utc_now());
        match self.store.save_tasks(&state, false) {
            Ok(()) => {
                self.last_flush_error = None;
                self.progress_dirty = false;
                self.state_dirty = false;
                self.last_progress_flush = now;
                true
            }
            Err(err) => {
                self.last_flush_error = Some(err.clone());
                self.push_log(LogLevel::Error, "persistence", err);
                false
            }
        }
    }

    pub fn set_setting(&mut self, key: &str, value: &str) -> Result<(), ErrorDetail> {
        match key {
            "download_dir" => {
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    return Err(error(ErrorCode::InvalidRequest, "download_dir 不能为空"));
                }
                if trimmed.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
                    return Err(error(ErrorCode::InvalidRequest, "download_dir 含非法控制字符"));
                }
                self.settings.download_dir = Some(trimmed.to_string());
            }
            "close_to_tray" => {
                let parsed = match value.trim().to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" => true,
                    "false" | "0" | "no" => false,
                    _ => {
                        return Err(error(
                            ErrorCode::InvalidRequest,
                            "close_to_tray 只接受 true/false",
                        ));
                    }
                };
                self.settings.close_to_tray = parsed;
            }
            _ => {
                return Err(error(
                    ErrorCode::InvalidRequest,
                    format!("未知设置项: {}（本期仅 download_dir / close_to_tray）", key),
                ));
            }
        }
        self.store
            .save_settings(&self.settings)
            .map_err(|err| error(ErrorCode::InternalError, err))?;
        Ok(())
    }

    pub fn start_task_worker(&mut self, task_id: &str) -> Result<(), ErrorDetail> {
        let task = self
            .coordinator
            .tasks
            .get(task_id)
            .ok_or_else(|| error(ErrorCode::NotFound, format!("任务不存在: {}", task_id)))?
            .clone();
        let Some(attempt_id) = task.attempt_id.clone() else {
            return Err(error(ErrorCode::InvalidState, "任务没有 attempt_id，无法启动 worker"));
        };
        if task.worker_source_url.trim().is_empty() {
            return Err(error(ErrorCode::InvalidState, "任务缺少源地址，无法启动 worker"));
        }
        self.worker.start(StartRequest {
            task_id: task.task_id.clone(),
            attempt_id,
            page_url: task.worker_source_url.clone(),
            file_name_hint: task.output.file_name_hint.clone(),
            output_dir: task.output.directory_ref.clone(),
            media_intent: task.media_intent.clone(),
            request_headers: self.worker_headers.get(task_id).cloned().unwrap_or_default(),
        });
        self.push_log(LogLevel::Info, task_id, "已提交下载任务到后台 worker");
        Ok(())
    }

    /// Validates an `add` request and returns exactly what would be created.
    pub fn dry_run_add(req: &AddTaskRequest) -> Result<serde_json::Value, ErrorDetail> {
        if !is_safe_http_url(&req.url) {
            return Err(error(ErrorCode::InvalidRequest, "url 必须是 http(s) 地址"));
        }
        let media_url = req.media_url.as_deref().filter(|url| !url.trim().is_empty());
        if let Some(url) = media_url {
            if !is_safe_http_url(url) {
                return Err(error(ErrorCode::InvalidRequest, "media_url 必须是 http(s) 地址"));
            }
        }
        let kind = req.media_kind.as_deref().unwrap_or("hls").to_ascii_lowercase();
        if media_url.is_some() && !matches!(kind.as_str(), "hls" | "dash" | "video" | "audio") {
            return Err(error(ErrorCode::InvalidRequest, "media_kind 只接受 hls / dash / video / audio"));
        }
        let file_name_hint = req
            .file_name_hint
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| derive_file_name_hint(&req.url));
        let directory = req
            .directory
            .clone()
            .filter(|dir| !dir.trim().is_empty())
            .unwrap_or_else(default_download_directory);
        Ok(serde_json::json!({
            "source_kind": if media_url.is_some() { kind } else { "page_url".to_string() },
            "url": mdm_ipc::redact_sensitive_url(&req.url),
            "media_url": media_url.map(mdm_ipc::redact_sensitive_url),
            "file_name_hint": file_name_hint,
            "directory": directory,
            "queue_id": req.queue_id.clone().unwrap_or_else(|| "main".to_string()),
            "start": req.start,
            "note": "dry-run: 未创建任务，也未提交 worker"
        }))
    }

    /// Bridge endpoint hint shown by `status`.
    pub fn bridge_endpoint_hint(&self) -> String {
        mdm_ipc::bridge_endpoint()
    }

    /// Creates a task from a fully validated request; optionally starts the worker.
    pub fn add_task(&mut self, req: AddTaskRequest) -> Result<AddTaskOutcome, ErrorDetail> {
        if !is_safe_http_url(&req.url) {
            return Err(error(ErrorCode::InvalidRequest, "url 必须是 http(s) 地址"));
        }
        let media_url = match req.media_url.as_deref() {
            Some(url) if !url.trim().is_empty() => {
                if !is_safe_http_url(url) {
                    return Err(error(ErrorCode::InvalidRequest, "media_url 必须是 http(s) 地址"));
                }
                Some(url.to_string())
            }
            _ => None,
        };
        let media_kind = req
            .media_kind
            .as_deref()
            .unwrap_or("hls")
            .to_ascii_lowercase();
        if media_url.is_some() && !matches!(media_kind.as_str(), "hls" | "dash" | "video" | "audio") {
            return Err(error(
                ErrorCode::InvalidRequest,
                "media_kind 只接受 hls / dash / video / audio",
            ));
        }
        let caller = cli_caller();
        let idempotency_key = req
            .idempotency_key
            .filter(|key| !key.trim().is_empty())
            .unwrap_or_else(|| format!("add:{}", Uuid::new_v4()));
        let already_existed = self
            .coordinator
            .task_id_for_idem(&caller, &idempotency_key)
            .is_some();

        let identity = extract_youtube_identity(&req.url);
        let file_name_hint = req
            .file_name_hint
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| derive_file_name_hint(&req.url));
        mdm_ipc::sanitize_file_name(&file_name_hint).map_err(|e| error(e.code, e.message))?;
        let directory = req
            .directory
            .map(|dir| dir.trim().to_string())
            .filter(|dir| !dir.is_empty())
            .unwrap_or_else(|| self.effective_download_dir());
        let page_url = req.url.clone();

        let source = match (&media_url, media_kind.as_str()) {
            (Some(url), "hls") => SourceSpec::Hls {
                url: url.clone(),
                page_url,
                candidate_id: "cli-hls".to_string(),
            },
            (Some(url), "dash") => SourceSpec::Dash {
                url: url.clone(),
                page_url,
                candidate_id: "cli-dash".to_string(),
            },
            (Some(url), kind) => SourceSpec::CapturedFile {
                url: url.clone(),
                page_url,
                candidate_id: format!("cli-{}", kind),
            },
            (None, _) => SourceSpec::PageUrl {
                url: req.url.clone(),
                page_url: Some(page_url),
                platform_media_id: identity.as_ref().map(|(_, id)| id.clone()),
            },
        };
        let output = OutputPolicy {
            directory_policy: DirectoryPolicy::UserSelected,
            file_name_hint: file_name_hint.clone(),
            directory_ref: Some(directory),
            queue_id: Some(req.queue_id.unwrap_or_else(|| "main".to_string())),
            collision: CollisionPolicy::Rename,
        };
        let media_intent = req.media_intent.or_else(|| identity.as_ref().map(|_| default_media_intent()));
        let response = self.coordinator.add_task(
            &caller,
            &format!("cli-add-{}", Uuid::new_v4()),
            &idempotency_key,
            &source,
            output,
            None,
            "default".to_string(),
            media_intent,
        );
        if let Some(err) = response.error {
            return Err(err);
        }
        let task_id = response.task_id.ok_or_else(|| error(ErrorCode::InternalError, "add_task 未返回任务 id"))?;
        if !req.request_headers.is_empty() {
            self.worker_headers.insert(task_id.clone(), req.request_headers);
        }
        let mut task = self
            .coordinator
            .tasks
            .get(&task_id)
            .cloned()
            .ok_or_else(|| error(ErrorCode::InternalError, "新建任务丢失"))?;
        let mut started = false;
        if req.start && task.state == TaskState::Queued && task.attempt_id.is_none() {
            self.control_task(
                &caller,
                &task_id,
                ControlOp::Resume,
                &format!("cli-start-{}", Uuid::new_v4()),
            )?;
            started = true;
            task = self.coordinator.tasks.get(&task_id).cloned().unwrap_or(task);
        }
        self.persist_state_now();
        self.push_log(LogLevel::Info, &task_id, format!("任务已创建: {}", file_name_hint));
        Ok(AddTaskOutcome {
            task,
            started,
            already_existed,
        })
    }

    /// State machine control with strict CLI preconditions, worker cancellation and persistence.
    pub fn control_task(
        &mut self,
        caller: &CallerScope,
        task_id: &str,
        op: ControlOp,
        request_id: &str,
    ) -> Result<TaskRecord, ErrorDetail> {
        let task = self
            .coordinator
            .tasks
            .get(task_id)
            .cloned()
            .ok_or_else(|| error(ErrorCode::NotFound, format!("任务不存在: {}", task_id)))?;
        let attempt_before = task.attempt_id.clone();
        match op {
            ControlOp::Pause => {
                if task.state.is_terminal() {
                    return Err(error(ErrorCode::InvalidState, "终态任务不能暂停"));
                }
                if task.state == TaskState::Paused {
                    return Ok(task);
                }
            }
            ControlOp::Resume => {
                if !matches!(task.state, TaskState::Paused | TaskState::Queued) {
                    return Err(error(ErrorCode::InvalidState, "只有暂停或排队的任务可以恢复"));
                }
            }
            ControlOp::Retry => {
                if !matches!(task.state, TaskState::Failed | TaskState::Cancelled) {
                    return Err(error(ErrorCode::InvalidState, "只有失败或已取消的任务可以重试"));
                }
            }
            ControlOp::Cancel => {
                if task.state == TaskState::Completed {
                    return Err(error(ErrorCode::InvalidState, "已完成任务不能取消"));
                }
                if task.state == TaskState::Cancelled {
                    return Ok(task);
                }
            }
            ControlOp::RemoveRecord => {
                if matches!(
                    task.state,
                    TaskState::Running
                        | TaskState::Resolving
                        | TaskState::Finishing
                        | TaskState::Pausing
                        | TaskState::Cancelling
                ) {
                    return Err(error(
                        ErrorCode::InvalidState,
                        "活跃任务不能直接移除记录，请先 cancel 或 pause",
                    ));
                }
            }
            ControlOp::DeleteFiles => {
                return Err(error(
                    ErrorCode::InvalidRequest,
                    "删除文件请用 delete-files 命令（支持 --dry-run 和回收站）",
                ));
            }
        }
        let response = self.coordinator.control_task(
            caller,
            request_id,
            task_id,
            task.revision,
            op,
            now_epoch_ms(),
        );
        if let Some(err) = response.error {
            return Err(err);
        }
        match op {
            ControlOp::Pause | ControlOp::Cancel => {
                if let Some(attempt_id) = attempt_before {
                    self.worker.cancel(task_id, &attempt_id);
                }
            }
            ControlOp::Resume | ControlOp::Retry => {
                if let Err(err) = self.start_task_worker(task_id) {
                    self.push_log(LogLevel::Error, task_id, format!("启动 worker 失败: {}", err.message));
                }
            }
            _ => {}
        }
        self.persist_state_now();
        Ok(self
            .coordinator
            .tasks
            .get(task_id)
            .cloned()
            .unwrap_or(task))
    }

    /// Applies a worker event. Returns true when the UI should repaint.
    pub fn handle_worker_event(&mut self, event: WorkerEvent) -> bool {
        match event {
            WorkerEvent::Log { task_id, message } => {
                let level = if message.contains("stderr")
                    || message.contains("失败")
                    || message.contains("拒绝执行")
                {
                    LogLevel::Error
                } else {
                    LogLevel::Info
                };
                self.push_log(level, &task_id, message);
            }
            WorkerEvent::Progress {
                task_id,
                attempt_id,
                bytes,
            } => {
                let _ = self
                    .coordinator
                    .apply_worker_event(&task_id, &attempt_id, bytes, false);
                self.progress_dirty = true;
                self.push_log(LogLevel::Progress, &task_id, format!("已接收 {} B", bytes));
            }
            WorkerEvent::Completed {
                task_id,
                attempt_id,
                output_path,
            } => {
                let bytes = self
                    .coordinator
                    .tasks
                    .get(&task_id)
                    .map(|task| task.bytes_received)
                    .unwrap_or(0);
                match self
                    .coordinator
                    .apply_worker_event(&task_id, &attempt_id, bytes, true)
                {
                    Ok(_) => {
                        if let Some(task) = self.coordinator.tasks.get_mut(&task_id) {
                            if let Some(path) = output_path {
                                if let Ok(size) = std::fs::metadata(&path).map(|m| m.len()) {
                                    if size > task.bytes_received {
                                        task.bytes_received = size;
                                    }
                                    task.total_bytes = Some(size);
                                    task.size_kind = SizeKind::Exact;
                                }
                                task.owned_artifact_paths = vec![path];
                            }
                            task.revision += 1;
                        }
                        self.push_log(LogLevel::Info, &task_id, "下载完成");
                    }
                    Err(error) => self.push_log(
                        LogLevel::Error,
                        &task_id,
                        format!("完成事件被拒绝: {}", error.message),
                    ),
                }
                self.persist_state_now();
            }
            WorkerEvent::Failed {
                task_id,
                attempt_id,
                error,
            } => {
                if let Err(reject) = self.coordinator.mark_task_failed(
                    &task_id,
                    &attempt_id,
                    &error,
                    now_epoch_ms(),
                ) {
                    self.push_log(
                        LogLevel::Error,
                        &task_id,
                        format!("失败事件被拒绝: {}", reject.message),
                    );
                }
                self.push_log(
                    LogLevel::Error,
                    &task_id,
                    format!("{:?}: {}", error.code, error.message),
                );
                self.persist_state_now();
            }
        }
        true
    }

    /// Applies a browser/NMHost bridge envelope. Returns (response, state_changed).
    pub fn handle_bridge_envelope(
        &mut self,
        envelope: &mdm_ipc::BridgeEnvelope,
        os_user: &str,
    ) -> (mdm_ipc::BrowserBridgeResponse, bool) {
        if envelope.request.op == "app.command" {
            return crate::commands::handle_app_command(self, envelope, os_user);
        }
        let outcome = process_bridge_envelope(&mut self.coordinator, os_user, envelope, now_epoch_ms());
        if outcome.response.error.is_some() {
            return (outcome.response, false);
        }
        let mut changed = true;
        if let (Some(task_id), Some(headers)) =
            (outcome.start_task_id.as_ref(), outcome.request_headers.clone())
        {
            self.worker_headers.insert(task_id.clone(), headers);
        }
        if let Some(task_id) = outcome.start_task_id {
            let caller = ui_caller();
            match self.control_task(
                &caller,
                &task_id,
                ControlOp::Resume,
                &format!("bridge-start-{}", Uuid::new_v4()),
            ) {
                Ok(_) => {
                    self.queue_running = true;
                    self.show_requested = false;
                }
                Err(err) => self.push_log(
                    LogLevel::Error,
                    &task_id,
                    format!("浏览器接管任务启动失败: {}", err.message),
                ),
            }
        }
        self.persist_state_now();
        let _ = &mut changed;
        (outcome.response, true)
    }

    pub fn uptime_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    pub fn shutdown_now(&mut self) {
        self.persist_state_now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdm_ipc::ResponseStatus;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("rustcatch-core-{}-{}", tag, Uuid::new_v4()))
    }

    fn core_in(dir: &std::path::Path) -> AppCore {
        let store = StateStore::open(dir).unwrap();
        let (worker, _events) = crate::runner::spawn_worker();
        AppCore::new(store, worker)
    }

    #[test]
    fn add_task_persists_and_replays_idempotently() {
        let dir = temp_dir("add");
        let mut core = core_in(&dir);
        let req = AddTaskRequest {
            url: "https://example.com/video.mp4".into(),
            start: false,
            idempotency_key: Some("cli-test-add".into()),
            ..Default::default()
        };
        let first = core.add_task(req.clone()).expect("add");
        assert!(!first.already_existed);
        assert_eq!(first.task.state, TaskState::Queued);
        assert!(dir.join("tasks.json").exists());
        let again = core.add_task(req).expect("replay");
        assert!(again.already_existed);
        assert_eq!(again.task.task_id, first.task.task_id);
        assert_eq!(core.coordinator.tasks.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn control_preconditions_and_pause_clear_attempt() {
        let dir = temp_dir("control");
        let mut core = core_in(&dir);
        let task = core
            .add_task(AddTaskRequest {
                url: "https://example.com/a.mp4".into(),
                start: false,
                ..Default::default()
            })
            .expect("add")
            .task;
        assert_eq!(task.state, TaskState::Queued);
        assert!(core
            .control_task(&cli_caller(), &task.task_id, ControlOp::Retry, "r1")
            .is_err());
        let paused = core
            .control_task(&cli_caller(), &task.task_id, ControlOp::Resume, "r2")
            .expect("resume queued");
        assert_eq!(paused.state, TaskState::Running);
        let att = paused.attempt_id.clone().unwrap();
        let paused = core
            .control_task(&cli_caller(), &task.task_id, ControlOp::Pause, "r3")
            .expect("pause");
        assert_eq!(paused.state, TaskState::Paused);
        assert!(paused.attempt_id.is_none());
        // Late worker event from the cancelled attempt is rejected.
        assert!(core
            .coordinator
            .apply_worker_event(&task.task_id, &att, 999, false)
            .is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn completed_event_records_output_path_and_persists() {
        let dir = temp_dir("complete");
        let mut core = core_in(&dir);
        let task = core
            .add_task(AddTaskRequest {
                url: "https://example.com/a.mp4".into(),
                start: false,
                ..Default::default()
            })
            .expect("add")
            .task;
        let running = core
            .control_task(&cli_caller(), &task.task_id, ControlOp::Resume, "r1")
            .expect("resume");
        let attempt = running.attempt_id.unwrap();
        let file = dir.join("artifact.mp4");
        std::fs::write(&file, b"video").unwrap();
        core.handle_worker_event(WorkerEvent::Completed {
            task_id: task.task_id.clone(),
            attempt_id: attempt,
            output_path: Some(file.to_string_lossy().to_string()),
        });
        let stored = core.coordinator.tasks.get(&task.task_id).unwrap();
        assert_eq!(stored.state, TaskState::Completed);
        assert_eq!(stored.owned_artifact_paths, vec![file.to_string_lossy().to_string()]);
        let persisted = std::fs::read_to_string(dir.join("tasks.json")).unwrap();
        assert!(persisted.contains("artifact.mp4"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_are_persisted_immediately() {
        let dir = temp_dir("settings");
        let mut core = core_in(&dir);
        core.set_setting("download_dir", "D:/downloads").unwrap();
        core.set_setting("close_to_tray", "false").unwrap();
        assert_eq!(core.effective_download_dir(), "D:/downloads");
        assert!(!core.settings.close_to_tray);
        assert!(core.set_setting("proxy", "x").is_err());
        let reloaded = StateStore::open(&dir).unwrap().load_settings().0;
        assert_eq!(reloaded.download_dir.as_deref(), Some("D:/downloads"));
        assert!(!reloaded.close_to_tray);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bridge_media_enqueue_persists_task_and_headers() {
        let dir = temp_dir("bridge");
        let mut core = core_in(&dir);
        let envelope = mdm_ipc::BridgeEnvelope {
            token: "test-token".into(),
            instance_id: "inst".into(),
            profile_id: "default".into(),
            request: mdm_ipc::BrowserBridgeRequest {
                version: 1,
                request_id: "e1".into(),
                idempotency_key: "float:1".into(),
                op: "media.enqueue".into(),
                payload: serde_json::json!({
                    "page_url": "https://abc.example/sl/1",
                    "media_url": "https://cdn.example/playlist.m3u8?sign=s&t=1",
                    "media_kind": "hls",
                    "file_name_hint": "movie.mp4",
                    "headers": {"referer": "https://abc.example/sl/1", "cookie": "sid=x"}
                }),
            },
        };
        let (response, changed) = core.handle_bridge_envelope(&envelope, "tester");
        assert_eq!(response.status, ResponseStatus::Accepted, "resp={:?}", response.error);
        assert!(changed);
        let task_id = response.task_id.unwrap();
        assert_eq!(
            core.worker_headers.get(&task_id).unwrap().cookie.as_deref(),
            Some("sid=x")
        );
        let persisted = std::fs::read_to_string(dir.join("tasks.json")).unwrap();
        assert!(persisted.contains("playlist.m3u8?sign=s"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn push_log_appends_json_line_to_disk() {
        let dir = temp_dir("log-file");
        let mut core = core_in(&dir);
        core.push_log(LogLevel::Error, "task-9", "ytdlp failed 403");
        let text = std::fs::read_to_string(dir.join("rustcatch.log")).unwrap();
        let line = text.lines().last().unwrap();
        let parsed: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(parsed["task_id"], "task-9");
        assert_eq!(parsed["level"], "error");
        assert_eq!(parsed["message"], "ytdlp failed 403");
        assert!(parsed["time"].as_str().unwrap().contains('-'));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
