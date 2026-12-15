use mdm_app::{
    AppAction, RustCatchDesktopApp, TaskRecord, UiDialog, WorkerEvent, default_download_directory,
    task_matches_category,
};
use mdm_ipc::{ErrorCode, ErrorDetail, TaskState};
use std::sync::MutexGuard;

fn core(app: &RustCatchDesktopApp) -> MutexGuard<'_, mdm_app::AppCore> {
    app.core.lock().unwrap()
}

#[test]
fn add_url_prepares_download_info_for_youtube_and_creates_task() {
    let mut app = RustCatchDesktopApp::default();

    assert!(app.prepare_add_url("https://youtu.be/l7sCL3geF0U"));
    assert!(matches!(app.open_dialog, Some(UiDialog::DownloadInfo)));
    assert_eq!(app.pending_media_id.as_deref(), Some("l7sCL3geF0U"));
    assert_eq!(app.pending_file_name, "youtube_l7sCL3geF0U.mp4");

    app.pending_start_now = false;
    assert!(app.confirm_pending_download());
    assert_eq!(core(&app).coordinator.tasks.len(), 1);

    let c = core(&app);
    let task = c.coordinator.tasks.values().next().expect("task must exist");
    assert_eq!(task.source_kind, "page_url");
    assert_eq!(task.state, TaskState::Queued);
    assert!(task.media_intent.is_some());
    drop(c);
    assert_eq!(
        app.add_url_history,
        vec!["https://youtu.be/l7sCL3geF0U".to_string()]
    );
    assert!(app.open_dialog.is_none());
}

#[test]
fn empty_url_reports_error_and_does_not_create_task() {
    let mut app = RustCatchDesktopApp::default();

    assert!(!app.prepare_add_url("   "));
    assert!(app.dialog_error.is_some());
    assert!(core(&app).coordinator.tasks.is_empty());
}

#[test]
fn prepare_add_url_action_skips_the_extra_click_when_address_is_present() {
    let mut app = RustCatchDesktopApp::default();

    app.apply_action(AppAction::PrepareAddUrl(
        "https://youtu.be/l7sCL3geF0U".to_string(),
    ));

    assert!(matches!(app.open_dialog, Some(UiDialog::DownloadInfo)));
    assert_eq!(app.add_url_input, "https://youtu.be/l7sCL3geF0U");
}

#[test]
fn worker_failure_marks_task_failed_and_writes_log() {
    let mut app = RustCatchDesktopApp::default();
    assert!(app.prepare_add_url("https://youtu.be/l7sCL3geF0U"));
    assert!(app.confirm_pending_download());

    let (task_id, attempt_id) = {
        let c = core(&app);
        c.coordinator
            .tasks
            .values()
            .next()
            .map(|task| {
                (
                    task.task_id.clone(),
                    task.attempt_id.clone().expect("attempt id"),
                )
            })
            .expect("task must exist")
    };

    app.record_worker_event(WorkerEvent::Failed {
        task_id: task_id.clone(),
        attempt_id,
        error: ErrorDetail {
            code: ErrorCode::ToolUnavailable,
            message: "组件未解析".to_string(),
            retryable: false,
            retry_after_ms: None,
        },
    });

    let c = core(&app);
    let task = c.coordinator.tasks.get(&task_id).expect("task must exist");
    assert_eq!(task.state, TaskState::Failed);
    assert_eq!(task.error_code.as_deref(), Some("ToolUnavailable"));
    assert!(c.log_lines.iter().any(|line| line.message.contains("组件未解析")));
}

#[test]
fn default_directory_is_downloads_and_prefills_download_info() {
    let dir = default_download_directory();
    assert!(
        dir.ends_with("Downloads") || dir == "Downloads",
        "default directory should be a Downloads folder, got {}",
        dir
    );

    let mut app = RustCatchDesktopApp::default();
    assert!(app.prepare_add_url("https://youtu.be/l7sCL3geF0U"));
    assert_eq!(app.pending_directory, dir);

    app.pending_start_now = false;
    assert!(app.confirm_pending_download());
    let c = core(&app);
    let task = c.coordinator.tasks.values().next().expect("task exists");
    assert_eq!(task.output.directory_ref.as_deref(), Some(dir.as_str()));
}

#[test]
fn category_filter_splits_finished_and_unfinished_tasks() {
    let mut app = RustCatchDesktopApp::default();
    assert!(app.prepare_add_url("https://youtu.be/l7sCL3geF0U"));
    app.pending_start_now = false;
    assert!(app.confirm_pending_download());
    let id = {
        let c = core(&app);
        c.coordinator.tasks.keys().next().cloned().expect("task id")
    };

    let all: Vec<TaskRecord> = {
        let c = core(&app);
        c.coordinator.tasks.values().cloned().collect()
    };
    assert_eq!(all.iter().filter(|t| task_matches_category(t, "所有下载 (All Downloads)")).count(), 1);
    assert_eq!(all.iter().filter(|t| task_matches_category(t, "未完成 (Unfinished)")).count(), 1);
    assert_eq!(all.iter().filter(|t| task_matches_category(t, "已完成 (Finished)")).count(), 0);
    assert_eq!(all.iter().filter(|t| task_matches_category(t, "视频 (Video)")).count(), 1);
    assert_eq!(all.iter().filter(|t| task_matches_category(t, "主队列 (Main Queue)")).count(), 1);

    {
        let mut c = core(&app);
        if let Some(task) = c.coordinator.tasks.get_mut(&id) {
            task.state = TaskState::Completed;
        }
    }
    let all: Vec<TaskRecord> = {
        let c = core(&app);
        c.coordinator.tasks.values().cloned().collect()
    };
    assert_eq!(all.iter().filter(|t| task_matches_category(t, "已完成 (Finished)")).count(), 1);
    assert_eq!(all.iter().filter(|t| task_matches_category(t, "未完成 (Unfinished)")).count(), 0);
}

#[test]
fn menu_actions_open_visible_dialogs() {
    let mut app = RustCatchDesktopApp::default();

    app.apply_action(AppAction::OpenAddUrl);
    assert!(matches!(app.open_dialog, Some(UiDialog::AddUrl)));

    app.apply_action(AppAction::OpenOptions);
    assert!(matches!(app.open_dialog, Some(UiDialog::Options)));

    app.apply_action(AppAction::OpenAbout);
    assert!(matches!(app.open_dialog, Some(UiDialog::About)));

    app.apply_action(AppAction::OpenTaskLog);
    assert!(matches!(app.open_dialog, Some(UiDialog::TaskLog)));

    app.apply_action(AppAction::CloseDialog);
    assert!(app.open_dialog.is_none());
}
