//! IDM Classic Light UI view-model and egui/eframe window bindings (UI-01 .. UI-12).
//! All business state lives in `AppCore`; this module only holds dialog/UI state.

use crate::core::{AddTaskRequest, AppCore, ui_caller};
use crate::service::AppService;
use crate::widgets::ToastQueue;
use mdm_ipc::{ControlOp, TaskSnapshot, TaskState};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};

pub use crate::core::{
    default_download_directory, default_media_intent, task_matches_category, LogLevel, LogLine,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdmWindowId {
    Ui01Main,
    Ui02AddUrl,
    Ui03DownloadInfo,
    Ui04Progress,
    Ui05VideoSelector,
    Ui06CompletionProperties,
    Ui07Options,
    Ui08QueueScheduler,
    Ui09BrowserFloatingBar,
    Ui10BatchGrabberWizard,
    Ui11RecoveryDiagnostics,
    Ui12DesktopTrayBasket,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiDialog {
    AddUrl,
    DownloadInfo,
    Options,
    QueueScheduler,
    SiteGrabber,
    TaskLog,
    About,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppAction {
    OpenAddUrl,
    PrepareAddUrl(String),
    OpenDownloadInfo,
    OpenFolder,
    StartQueue,
    StopQueue,
    ResumeSelected,
    StopSelected,
    RemoveSelected,
    DeleteSelectedFiles,
    OpenOptions,
    OpenScheduler,
    OpenGrabber,
    OpenTaskLog,
    ClearLog,
    OpenAbout,
    CloseDialog,
    SelectCategory(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolbarButtonStates {
    pub can_add: bool,
    pub can_resume: bool,
    pub can_stop: bool,
    pub can_stop_all: bool,
    pub can_delete_record: bool,
    pub can_open_options: bool,
    pub can_open_scheduler: bool,
    pub can_start_queue: bool,
    pub can_stop_queue: bool,
    pub can_open_grabber: bool,
}

/// Computes IDM classic toolbar button enable/disable states based on current selection.
pub fn compute_toolbar_states(selected: &[TaskSnapshot], any_running: bool) -> ToolbarButtonStates {
    let can_resume = selected.iter().any(|t| {
        matches!(
            t.state,
            TaskState::Paused | TaskState::Failed | TaskState::Queued
        )
    });
    let can_stop = selected.iter().any(|t| {
        matches!(
            t.state,
            TaskState::Running | TaskState::Resolving | TaskState::Finishing
        )
    });
    let can_delete_record = !selected.is_empty();

    ToolbarButtonStates {
        can_add: true,
        can_resume,
        can_stop,
        can_stop_all: any_running,
        can_delete_record,
        can_open_options: true,
        can_open_scheduler: true,
        can_start_queue: true,
        can_stop_queue: true,
        can_open_grabber: true,
    }
}

pub struct RustCatchDesktopApp {
    /// Business state, shared with the background service thread.
    pub core: Arc<Mutex<AppCore>>,
    /// Background service (worker events, bridge, throttled persistence). `None` in unit tests.
    pub service: Option<Arc<AppService>>,
    pub visible: Arc<AtomicBool>,
    /// `--background`: hide again after eframe's first-frame reveal.
    pub pending_hide: bool,
    pub dark_mode: bool,
    pub last_applied_dark: Option<bool>,
    pub toasts: ToastQueue,
    /// Set by `--bench-ui` to print first-frame latency once.
    pub bench_start: Option<std::time::Instant>,
    /// One-time zoom normalisation for DPI-unaware viewport sizing.
    pub dpi_normalized: bool,
    // UI-only state:
    pub selected_category: String,
    pub selected_task_ids: Vec<String>,
    pub add_url_input: String,
    pub status_message: String,
    pub open_dialog: Option<UiDialog>,
    pub pending_task_id: Option<String>,
    pub pending_url: String,
    pub pending_file_name: String,
    pub pending_directory: String,
    pub pending_category: String,
    pub pending_queue_id: String,
    pub pending_media_id: Option<String>,
    pub pending_start_now: bool,
    pub dialog_error: Option<String>,
    pub add_url_history: Vec<String>,
    pub last_task_id: Option<String>,
}

impl RustCatchDesktopApp {
    pub fn new(
        core: Arc<Mutex<AppCore>>,
        service: Arc<AppService>,
        visible: Arc<AtomicBool>,
    ) -> Self {
        Self {
            core,
            service: Some(service),
            visible,
            pending_hide: false,
            dark_mode: false,
            last_applied_dark: None,
            toasts: ToastQueue::default(),
            bench_start: None,
            dpi_normalized: false,
            selected_category: "所有下载 (All Downloads)".to_string(),
            selected_task_ids: Vec::new(),
            add_url_input: String::new(),
            status_message: "就绪 (Ready) | 全局速度: 0 B/s".to_string(),
            open_dialog: None,
            pending_task_id: None,
            pending_url: String::new(),
            pending_file_name: String::new(),
            pending_directory: String::new(),
            pending_category: "视频 (Video)".to_string(),
            pending_queue_id: "main".to_string(),
            pending_media_id: None,
            pending_start_now: true,
            dialog_error: None,
            add_url_history: Vec::new(),
            last_task_id: None,
        }
    }

    pub fn core(&self) -> MutexGuard<'_, AppCore> {
        self.core.lock().unwrap_or_else(|err| err.into_inner())
    }

    pub fn push_log(&mut self, level: LogLevel, task_id: &str, message: impl Into<String>) {
        crate::core::lock_core(&self.core).push_log(level, task_id, message);
    }

    /// Kept for tests that feed worker events directly into the view-model.
    pub fn record_worker_event(&mut self, event: crate::runner::WorkerEvent) {
        crate::core::lock_core(&self.core).handle_worker_event(event);
    }

    pub fn prepare_add_url(&mut self, raw_url: &str) -> bool {
        let trimmed = raw_url.trim();
        self.dialog_error = None;
        if trimmed.is_empty() {
            self.dialog_error = Some("请输入 HTTP/HTTPS 直链或视频页面地址".to_string());
            return false;
        }
        let parsed = match url::Url::parse(trimmed) {
            Ok(parsed) => parsed,
            Err(_) => {
                self.dialog_error = Some(format!("地址格式无效: {}", trimmed));
                return false;
            }
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            self.dialog_error = Some(format!(
                "不支持的协议: {}（仅支持 http/https）",
                parsed.scheme()
            ));
            return false;
        }

        let file_name = derive_ui_file_name(trimmed);
        if let Err(err) = mdm_ipc::sanitize_file_name(&file_name) {
            self.dialog_error = Some(format!("{:?}: {}", err.code, err.message));
            return false;
        }
        let identity = mdm_tools::video::extract_youtube_identity(trimmed);
        let default_dir = crate::core::lock_core(&self.core).effective_download_dir();
        self.add_url_input = trimmed.to_string();
        self.pending_task_id = None;
        self.pending_url = trimmed.to_string();
        self.pending_file_name = file_name;
        self.pending_directory = default_dir;
        self.pending_category = if identity.is_some() {
            "视频 (Video)".to_string()
        } else {
            "所有下载 (All Downloads)".to_string()
        };
        self.pending_queue_id = "main".to_string();
        self.pending_media_id = identity.map(|(_, media_id)| media_id);
        self.pending_start_now = true;
        self.open_dialog = Some(UiDialog::DownloadInfo);
        self.status_message = format!("地址已解析，等待确认: {}", trimmed);
        true
    }

    /// Confirms the download-info dialog: creates a task or saves edits to an existing one.
    pub fn confirm_pending_download(&mut self) -> bool {
        self.dialog_error = None;
        if self.pending_url.trim().is_empty() && self.pending_task_id.is_none() {
            self.dialog_error = Some("下载地址为空，无法创建任务".to_string());
            return false;
        }
        if let Err(err) = mdm_ipc::sanitize_file_name(&self.pending_file_name) {
            self.dialog_error = Some(format!("{:?}: {}", err.code, err.message));
            return false;
        }
        if let Some(task_id) = self.pending_task_id.clone() {
            let mut core = crate::core::lock_core(&self.core);
            let Some(task) = core.coordinator.tasks.get_mut(&task_id) else {
                self.dialog_error = Some(format!("任务不存在: {}", task_id));
                return false;
            };
            task.output.file_name_hint = self.pending_file_name.clone();
            task.output.directory_ref = Some(self.pending_directory.trim().to_string()).filter(|d| !d.is_empty());
            task.output.queue_id = Some(self.pending_queue_id.clone());
            task.revision += 1;
            core.persist_state_now();
            drop(core);
            self.status_message = format!("下载信息已保存: {}", task_id);
            self.open_dialog = None;
            return true;
        }

        let directory = Some(self.pending_directory.trim().to_string()).filter(|d| !d.is_empty());
        let media_intent = if self.pending_media_id.is_some() {
            Some(default_media_intent())
        } else {
            None
        };
        let request = AddTaskRequest {
            url: self.pending_url.clone(),
            media_url: None,
            media_kind: None,
            file_name_hint: Some(self.pending_file_name.clone()),
            directory,
            queue_id: Some(self.pending_queue_id.clone()),
            request_headers: Default::default(),
            start: self.pending_start_now,
            idempotency_key: None,
            media_intent,
        };
        let outcome = match crate::core::lock_core(&self.core).add_task(request) {
            Ok(outcome) => outcome,
            Err(err) => {
                self.dialog_error = Some(format!("{:?}: {}", err.code, err.message));
                return false;
            }
        };
        let task_id = outcome.task.task_id.clone();
        self.selected_task_ids = vec![task_id.clone()];
        self.last_task_id = Some(task_id.clone());
        self.push_log(
            LogLevel::Info,
            &task_id,
            format!("任务已创建: {}，来源=page_url", self.pending_file_name),
        );
        if !self.add_url_history.contains(&self.pending_url) {
            self.add_url_history.push(self.pending_url.clone());
            if self.add_url_history.len() > 20 {
                self.add_url_history.remove(0);
            }
        }
        self.status_message = if outcome.started {
            format!("任务已提交后台 worker: {} | {}", task_id, self.pending_file_name)
        } else {
            format!("任务已加入队列: {} | {}", task_id, self.pending_file_name)
        };
        self.open_dialog = None;
        true
    }

    pub fn open_download_info_for_selected(&mut self) {
        let task_id = self
            .selected_task_ids
            .first()
            .cloned()
            .or_else(|| self.last_task_id.clone());
        let Some(task_id) = task_id else {
            self.status_message = "请先选择一个任务，再打开下载信息".to_string();
            return;
        };
        let core = crate::core::lock_core(&self.core);
        let Some(task) = core.coordinator.tasks.get(&task_id) else {
            self.status_message = format!("任务不存在: {}", task_id);
            return;
        };
        self.pending_task_id = Some(task_id.clone());
        self.pending_url = task.source_display.clone();
        self.pending_file_name = task.output.file_name_hint.clone();
        self.pending_directory = task.output.directory_ref.clone().unwrap_or_default();
        self.pending_category = task.category.clone();
        self.pending_queue_id = task
            .output
            .queue_id
            .clone()
            .unwrap_or_else(|| "main".to_string());
        self.pending_media_id = task.media_intent.as_ref().map(|_| task.task_id.clone());
        self.pending_start_now = false;
        self.dialog_error = None;
        self.open_dialog = Some(UiDialog::DownloadInfo);
        drop(core);
        self.status_message = format!("已打开下载信息: {}", task_id);
    }

    /// Reveals the finished artifact in the OS file manager. With a concrete
    /// artifact path we select the file itself; otherwise we open the task's
    /// output directory. Works for both double-click and the context menu.
    pub fn open_folder_for_selected(&mut self) {
        let task_id = self
            .selected_task_ids
            .first()
            .cloned()
            .or_else(|| self.last_task_id.clone());
        let Some(task_id) = task_id else {
            self.status_message = "请先选择一个任务，再打开所在文件夹".to_string();
            return;
        };
        let (artifact, directory) = {
            let core = crate::core::lock_core(&self.core);
            let Some(task) = core.coordinator.tasks.get(&task_id) else {
                self.status_message = format!("任务不存在: {}", task_id);
                return;
            };
            let artifact = task
                .owned_artifact_paths
                .iter()
                .rev()
                .find(|p| std::path::Path::new(p).exists())
                .cloned();
            let directory = task
                .output
                .directory_ref
                .clone()
                .filter(|d| std::path::Path::new(d).is_dir())
                .unwrap_or_else(|| core.effective_download_dir());
            (artifact, directory)
        };

        let target = artifact.clone().unwrap_or_else(|| directory.clone());
        match reveal_in_file_manager(&target, artifact.is_some()) {
            Ok(()) => {
                self.status_message = format!("已打开所在文件夹: {}", target);
                self.push_log(LogLevel::Info, &task_id, format!("打开文件夹: {}", target));
            }
            Err(message) => {
                self.status_message = message.clone();
                self.push_log(LogLevel::Error, &task_id, &message);
            }
        }
    }

    pub fn control_selected(&mut self, op: ControlOp, label: &str) {
        if self.selected_task_ids.is_empty() {
            self.status_message = format!("请先选择任务，再执行“{}”", label);
            return;
        }
        if op == ControlOp::RemoveRecord {
            self.handle_delete_key(false);
            return;
        }
        let ids = self.selected_task_ids.clone();
        let caller = ui_caller();
        let mut changed = 0usize;
        for id in ids {
            if self
                .core()
                .control_task(&caller, &id, op, &format!("ui-{}-{}", label, uuid::Uuid::new_v4()))
                .is_ok()
            {
                changed += 1;
            }
        }
        self.status_message = format!("{}: {} 个任务状态已更新", label, changed);
    }

    pub fn set_queue_running(&mut self, running: bool) {
        let ids: Vec<String> = self
            .core()
            .coordinator
            .tasks
            .values()
            .filter(|task| {
                if running {
                    task.state == TaskState::Queued
                } else {
                    matches!(
                        task.state,
                        TaskState::Running | TaskState::Resolving | TaskState::Finishing
                    )
                }
            })
            .map(|task| task.task_id.clone())
            .collect();
        let op = if running {
            ControlOp::Resume
        } else {
            ControlOp::Pause
        };
        let caller = ui_caller();
        let mut changed = 0usize;
        for id in ids {
            if self
                .core()
                .control_task(&caller, &id, op, &format!("ui-queue-{}", uuid::Uuid::new_v4()))
                .is_ok()
            {
                changed += 1;
            }
        }
        crate::core::lock_core(&self.core).queue_running = running;
        self.status_message = format!(
            "{}: {} 个任务状态已更新",
            if running { "开始队列" } else { "停止队列" },
            changed
        );
    }

    /// Delete key only removes records. File deletion requires the CLI `delete-files --yes`.
    pub fn handle_delete_key(&mut self, _shift_delete_files: bool) {
        let ids = self.selected_task_ids.clone();
        let caller = ui_caller();
        let mut removed = 0usize;
        for id in ids {
            if self
                .core()
                .control_task(&caller, &id, ControlOp::RemoveRecord, &format!("ui-rm-{}", uuid::Uuid::new_v4()))
                .is_ok()
            {
                removed += 1;
            }
        }
        self.selected_task_ids.clear();
        self.status_message = format!(
            "已移除 {} 条任务记录（未删除下载文件；删文件请用 CLI delete-files --yes）",
            removed
        );
    }

    pub fn apply_action(&mut self, action: AppAction) {
        match action {
            AppAction::OpenAddUrl => {
                self.dialog_error = None;
                self.open_dialog = Some(UiDialog::AddUrl);
                self.status_message = "已打开“添加地址”窗口".to_string();
            }
            AppAction::PrepareAddUrl(url) => {
                if !self.prepare_add_url(&url) {
                    self.open_dialog = Some(UiDialog::AddUrl);
                }
            }
            AppAction::OpenDownloadInfo => self.open_download_info_for_selected(),
            AppAction::OpenFolder => self.open_folder_for_selected(),
            AppAction::StartQueue => self.set_queue_running(true),
            AppAction::StopQueue => self.set_queue_running(false),
            AppAction::ResumeSelected => self.control_selected(ControlOp::Resume, "恢复"),
            AppAction::StopSelected => self.control_selected(ControlOp::Pause, "停止"),
            AppAction::RemoveSelected => self.control_selected(ControlOp::RemoveRecord, "移除记录"),
            AppAction::DeleteSelectedFiles => {
                self.status_message = "删除文件请用 CLI：rustcatch-cli delete-files <task_id> --yes".to_string();
            }
            AppAction::OpenOptions => {
                self.open_dialog = Some(UiDialog::Options);
                self.status_message = "已打开“选项”窗口".to_string();
            }
            AppAction::OpenScheduler => {
                self.open_dialog = Some(UiDialog::QueueScheduler);
                self.status_message = "已打开“计划任务/队列”窗口".to_string();
            }
            AppAction::OpenGrabber => {
                self.open_dialog = Some(UiDialog::SiteGrabber);
                self.status_message = "已打开“站点抓取”窗口".to_string();
            }
            AppAction::OpenTaskLog => {
                self.open_dialog = Some(UiDialog::TaskLog);
                self.status_message = format!("已打开任务日志，共 {} 行", crate::core::lock_core(&self.core).log_lines.len());
            }
            AppAction::ClearLog => {
                crate::core::lock_core(&self.core).log_lines.clear();
                self.status_message = "任务日志已清空".to_string();
            }
            AppAction::OpenAbout => {
                self.open_dialog = Some(UiDialog::About);
                self.status_message = "已打开“关于”窗口".to_string();
            }
            AppAction::CloseDialog => {
                self.open_dialog = None;
                self.dialog_error = None;
            }
            AppAction::SelectCategory(category) => {
                self.selected_category = category.clone();
                self.status_message = format!("当前分类: {}", category);
            }
        }
    }
}

fn derive_ui_file_name(raw_url: &str) -> String {
    crate::core::derive_file_name_hint(raw_url)
}

impl Default for RustCatchDesktopApp {
    /// Isolated in-memory default for unit tests; the real app is built from `new`.
    fn default() -> Self {
        use crate::runner::spawn_worker;
        let (worker, _events) = spawn_worker();
        let core = Arc::new(Mutex::new(AppCore::new(
            crate::store::StateStore::memory(),
            worker,
        )));
        Self {
            core,
            service: None,
            visible: Arc::new(AtomicBool::new(true)),
            pending_hide: false,
            dark_mode: false,
            last_applied_dark: None,
            toasts: ToastQueue::default(),
            bench_start: None,
            dpi_normalized: false,
            selected_category: "所有下载 (All Downloads)".to_string(),
            selected_task_ids: Vec::new(),
            add_url_input: String::new(),
            status_message: "就绪 (Ready) | 全局速度: 0 B/s".to_string(),
            open_dialog: None,
            pending_task_id: None,
            pending_url: String::new(),
            pending_file_name: String::new(),
            pending_directory: default_download_directory(),
            pending_category: "视频 (Video)".to_string(),
            pending_queue_id: "main".to_string(),
            pending_media_id: None,
            pending_start_now: true,
            dialog_error: None,
            add_url_history: Vec::new(),
            last_task_id: None,
        }
    }
}

/// Opens the OS file manager at `path`: selects the file when `select_file`
/// is true, otherwise opens the folder itself. Spawns detached so the UI never
/// blocks on the explorer process.
fn reveal_in_file_manager(path: &str, select_file: bool) -> Result<(), String> {
    use std::process::Command;

    #[cfg(windows)]
    {
        if select_file {
            // explorer /select, splits on commas, so reject commas in the path.
            if path.contains(',') {
                return Err(format!("路径含逗号，无法定位: {}", path));
            }
            Command::new("explorer")
                .arg(format!("/select,{}", path))
                .spawn()
                .map_err(|err| format!("启动资源管理器失败: {}", err))?;
        } else {
            Command::new("explorer")
                .arg(path)
                .spawn()
                .map_err(|err| format!("启动资源管理器失败: {}", err))?;
        }
    }
    #[cfg(target_os = "macos")]
    {
        if select_file {
            Command::new("open").arg("-R").arg(path).spawn()
        } else {
            Command::new("open").arg(path).spawn()
        }
        .map_err(|err| format!("打开 Finder 失败: {}", err))?;
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let dir = if select_file {
            std::path::Path::new(path)
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| std::path::PathBuf::from(path))
        } else {
            std::path::PathBuf::from(path)
        };
        Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|err| format!("打开文件管理器失败: {}", err))?;
    }
    Ok(())
}
