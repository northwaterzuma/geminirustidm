//! `app.command` dispatcher. Every CLI operation that changes state goes
//! through this single entry point, using the shared schema in `mdm-ipc`.

use crate::core::{AddTaskRequest, AppCore, cli_caller, error};
use crate::model::TaskRecord;
use crate::recycle::move_to_recycle_bin;
use mdm_ipc::{BridgeEnvelope, BrowserBridgeResponse, CommandRequest, ControlOp, ErrorCode, ErrorDetail, TaskState};
use serde_json::{Value, json};
use std::path::Path;

pub struct CommandExecution {
    pub data: Option<Value>,
    pub task: Option<TaskRecord>,
    pub error: Option<ErrorDetail>,
    pub changed: bool,
}

impl CommandExecution {
    fn ok(data: Value) -> Self {
        Self { data: Some(data), task: None, error: None, changed: false }
    }

    fn task(task: TaskRecord, data: Value, changed: bool) -> Self {
        Self { data: Some(data), task: Some(task), error: None, changed }
    }

    fn fail(err: ErrorDetail) -> Self {
        Self { data: None, task: None, error: Some(err), changed: false }
    }
}

fn arg_str(args: &Value, key: &str) -> Option<String> {
    args[key]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn arg_bool(args: &Value, key: &str) -> bool {
    args[key].as_bool().unwrap_or(false)
}

fn arg_u64(args: &Value, key: &str, default: u64) -> u64 {
    args[key]
        .as_u64()
        .or_else(|| args[key].as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(default)
}

fn task_detail(task: &TaskRecord) -> Value {
    let mut value = serde_json::to_value(task.to_snapshot()).unwrap_or_else(|_| json!({}));
    value["source_kind"] = json!(task.source_kind);
    value["file_name_hint"] = json!(task.output.file_name_hint);
    value["directory"] = json!(task.output.directory_ref);
    value["queue_id"] = json!(task.queue_id);
    value["category"] = json!(task.category);
    value["created_at_utc"] = json!(task.created_at_utc);
    value["artifact_paths"] = json!(task.owned_artifact_paths);
    value
}

fn parse_state(raw: &str) -> Option<TaskState> {
    let mut chars = raw.trim().chars();
    let title = chars
        .next()
        .map(|first| first.to_ascii_uppercase().to_string() + &chars.as_str().to_ascii_lowercase())?;
    serde_json::from_value::<TaskState>(Value::String(title)).ok()
}

fn add_request_from_args(args: &Value) -> AddTaskRequest {
    let mut request = AddTaskRequest {
        url: arg_str(args, "url").unwrap_or_default(),
        media_url: arg_str(args, "media_url"),
        media_kind: arg_str(args, "media_kind"),
        file_name_hint: arg_str(args, "file_name"),
        directory: arg_str(args, "dir"),
        queue_id: arg_str(args, "queue"),
        start: !arg_bool(args, "no_start"),
        idempotency_key: arg_str(args, "idempotency_key"),
        ..Default::default()
    };
    request.request_headers.referer = arg_str(args, "referer");
    request.request_headers.user_agent = arg_str(args, "user_agent");
    request.request_headers.origin = arg_str(args, "origin");
    // CLI reads --cookie-file into `cookie`; never put cookies in argv.
    request.request_headers.cookie = arg_str(args, "cookie");
    request
}

pub fn execute_command(core: &mut AppCore, command: &str, args: &Value) -> CommandExecution {
    match command {
        "status" => {
            let c = core;
            let mut by_state = serde_json::Map::new();
            for task in c.coordinator.tasks.values() {
                let key = format!("{:?}", task.state);
                let entry = by_state.entry(key).or_insert(json!(0u64));
                *entry = json!(entry.as_u64().unwrap_or(0) + 1);
            }
            let active_task = c
                .coordinator
                .tasks
                .values()
                .find(|task| {
                    matches!(
                        task.state,
                        TaskState::Running | TaskState::Resolving | TaskState::Finishing
                    )
                })
                .map(|task| task.task_id.clone());
            CommandExecution::ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "pid": std::process::id(),
                "uptime_secs": c.uptime_secs(),
                "state_dir": c.store.dir().map(|p| p.to_string_lossy().to_string()),
                "persistent": c.store.is_persistent(),
                "bridge_endpoint": c.bridge_endpoint_hint(),
                "tasks_total": c.coordinator.tasks.len(),
                "tasks_by_state": by_state,
                "active_task_id": active_task,
                "queue_running": c.queue_running,
                "settings": c.settings,
                "last_flush_error": c.last_flush_error,
            }))
        }
        "show" => {
            let task_id = arg_str(args, "task_id").unwrap_or_default();
            match core.coordinator.tasks.get(&task_id) {
                Some(task) => {
                    let task = task.clone();
                    // Populate the response's task_id/task_state/revision so the
                    // CLI `wait` poll loop can detect the terminal state.
                    let data = json!({ "task": task_detail(&task) });
                    CommandExecution::task(task, data, false)
                }
                None => CommandExecution::fail(error(ErrorCode::NotFound, format!("任务不存在: {}", task_id))),
            }
        }
        "list" => {
            let states: Vec<TaskState> = arg_str(args, "state")
                .map(|raw| raw.split(',').filter_map(parse_state).collect())
                .unwrap_or_default();
            let category = arg_str(args, "category");
            let limit = arg_u64(args, "limit", 50).clamp(1, 500) as usize;
            let offset = arg_u64(args, "offset", 0) as usize;
            let mut tasks: Vec<TaskRecord> = core
                .coordinator
                .tasks
                .values()
                .filter(|task| states.is_empty() || states.contains(&task.state))
                .filter(|task| {
                    category
                        .as_deref()
                        .map(|c| crate::core::task_matches_category(task, c))
                        .unwrap_or(true)
                })
                .cloned()
                .collect();
            tasks.sort_by(|a, b| b.created_at_utc.cmp(&a.created_at_utc));
            let total = tasks.len();
            let items: Vec<Value> = tasks
                .into_iter()
                .skip(offset)
                .take(limit)
                .map(|task| task_detail(&task))
                .collect();
            CommandExecution::ok(json!({ "items": items, "total": total, "limit": limit, "offset": offset }))
        }
        "add" => {
            let request = add_request_from_args(args);
            if arg_bool(args, "dry_run") {
                return match AppCore::dry_run_add(&request) {
                    Ok(value) => CommandExecution::ok(value),
                    Err(err) => CommandExecution::fail(err),
                };
            }
            match core.add_task(request) {
                Ok(outcome) => {
                    let mut data = json!({ "task": task_detail(&outcome.task) });
                    data["started"] = json!(outcome.started);
                    data["already_existed"] = json!(outcome.already_existed);
                    CommandExecution::task(outcome.task, data, true)
                }
                Err(err) => CommandExecution::fail(err),
            }
        }
        "wait" => CommandExecution::fail(error(
            ErrorCode::InvalidRequest,
            "wait 是客户端轮询命令，不通过 app.command 发送",
        )),
        "pause" | "resume" | "cancel" | "retry" | "remove" => {
            let task_id = arg_str(args, "task_id").unwrap_or_default();
            if command == "remove" && arg_bool(args, "dry_run") {
                return match core.coordinator.tasks.get(&task_id) {
                    Some(task) => CommandExecution::ok(json!({
                        "task_id": task.task_id,
                        "display_name": task.output.file_name_hint,
                        "state": task.state,
                        "will_remove_record": true,
                        "files_touched": []
                    })),
                    None => CommandExecution::fail(error(ErrorCode::NotFound, "任务不存在")),
                };
            }
            let op = match command {
                "pause" => ControlOp::Pause,
                "resume" => ControlOp::Resume,
                "cancel" => ControlOp::Cancel,
                "retry" => ControlOp::Retry,
                _ => ControlOp::RemoveRecord,
            };
            match core.control_task(
                &cli_caller(),
                &task_id,
                op,
                &format!("cli-{}-{}", command, uuid::Uuid::new_v4()),
            ) {
                Ok(task) => {
                    let mut data = json!({ "task": task_detail(&task) });
                    data["operation"] = json!(command);
                    if command == "remove" {
                        data["files_touched"] = json!([]);
                    }
                    CommandExecution::task(task, data, true)
                }
                Err(err) => CommandExecution::fail(err),
            }
        }
        "delete-files" => {
            let task_id = arg_str(args, "task_id").unwrap_or_default();
            let task = match core.coordinator.tasks.get(&task_id) {
                Some(task) => task.clone(),
                None => return CommandExecution::fail(error(ErrorCode::NotFound, "任务不存在")),
            };
            if matches!(
                task.state,
                TaskState::Running
                    | TaskState::Resolving
                    | TaskState::Finishing
                    | TaskState::Pausing
                    | TaskState::Cancelling
            ) {
                return CommandExecution::fail(error(
                    ErrorCode::InvalidState,
                    "活跃任务不能删除文件，请先 pause 或 cancel",
                ));
            }
            let files: Vec<Value> = task
                .owned_artifact_paths
                .iter()
                .map(|path| {
                    let exists = Path::new(path).is_file();
                    let size = std::fs::metadata(path).ok().map(|m| m.len());
                    json!({ "path": path, "exists": exists, "size": size })
                })
                .collect();
            if arg_bool(args, "dry_run") {
                return CommandExecution::ok(json!({
                    "task_id": task.task_id,
                    "action": "recycle_bin",
                    "files": files,
                    "record_removed": false
                }));
            }
            if !arg_bool(args, "yes") {
                return CommandExecution::fail(error(
                    ErrorCode::InvalidRequest,
                    "delete-files 需要 --yes 显式确认（先用 --dry-run 查看清单）",
                ));
            }
            let mut moved = Vec::new();
            let mut failed = Vec::new();
            for path in &task.owned_artifact_paths {
                if path.contains("..") || !Path::new(path).is_file() {
                    continue;
                }
                match move_to_recycle_bin(Path::new(path)) {
                    Ok(()) => moved.push(path.clone()),
                    Err(err) => failed.push(json!({ "path": path, "error": err })),
                }
            }
            if let Some(task) = core.coordinator.tasks.get_mut(&task_id) {
                task.owned_artifact_paths.clear();
                task.revision += 1;
            }
            core.persist_state_now();
            CommandExecution::ok(json!({
                "task_id": task.task_id,
                "action": "recycle_bin",
                "files": files,
                "moved": moved,
                "failed": failed,
                "record_removed": false
            }))
        }
        "logs" => {
            let count = arg_u64(args, "lines", 50).clamp(1, 500) as usize;
            let lines: Vec<Value> = core
                .log_lines
                .iter()
                .rev()
                .take(count)
                .cloned()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .map(|line| serde_json::to_value(line).unwrap_or_else(|_| json!({})))
                .collect();
            CommandExecution::ok(json!({ "lines": lines, "total": core.log_lines.len() }))
        }
        "settings" => {
            let action = arg_str(args, "action").unwrap_or_default().to_ascii_lowercase();
            match action.as_str() {
                "get" => CommandExecution::ok(json!({
                    "settings": core.settings,
                    "effective_download_dir": core.effective_download_dir(),
                    "state_dir": core.store.dir().map(|p| p.to_string_lossy().to_string())
                })),
                "set" => {
                    let key = arg_str(args, "key").unwrap_or_default();
                    let value = args["value"].as_str().unwrap_or("").to_string();
                    match core.set_setting(&key, &value) {
                        Ok(()) => {
                            let mut data = json!({ "settings": core.settings });
                            data["effective_download_dir"] = json!(core.effective_download_dir());
                            let mut exec = CommandExecution::ok(data);
                            exec.changed = true;
                            exec
                        }
                        Err(err) => CommandExecution::fail(err),
                    }
                }
                _ => CommandExecution::fail(error(
                    ErrorCode::InvalidRequest,
                    "settings 用法: settings get | settings set <key> <value>",
                )),
            }
        }
        "show-window" => {
            core.show_requested = true;
            let mut exec = CommandExecution::ok(json!({ "show_requested": true }));
            exec.changed = true;
            exec
        }
        "shutdown" => {
            core.shutdown_requested = true;
            core.shutdown_now();
            let mut exec = CommandExecution::ok(json!({ "shutting_down": true }));
            exec.changed = true;
            exec
        }
        _ => CommandExecution::fail(error(
            ErrorCode::InvalidRequest,
            format!("未知命令: {}（用 rustcatch-cli schema --json 查看支持的命令）", command),
        )),
    }
}

pub fn handle_app_command(
    core: &mut AppCore,
    envelope: &BridgeEnvelope,
    _os_user: &str,
) -> (BrowserBridgeResponse, bool) {
    let request: CommandRequest = match serde_json::from_value(envelope.request.payload.clone()) {
        Ok(request) => request,
        Err(err) => {
            return (
                BrowserBridgeResponse::error(
                    &envelope.request.request_id,
                    ErrorCode::InvalidRequest,
                    format!("invalid app.command payload: {}", err),
                    false,
                    None,
                ),
                false,
            );
        }
    };
    let execution = execute_command(core, &request.command, &request.args);
    if let Some(err) = execution.error {
        return (
            BrowserBridgeResponse::error(
                &envelope.request.request_id,
                err.code,
                err.message,
                err.retryable,
                err.retry_after_ms,
            ),
            false,
        );
    }
    let response = BrowserBridgeResponse {
        version: mdm_ipc::PROTOCOL_VERSION_V1,
        request_id: envelope.request.request_id.clone(),
        status: mdm_ipc::ResponseStatus::Ok,
        task_id: execution.task.as_ref().map(|task| task.task_id.clone()),
        task_state: execution.task.as_ref().map(|task| task.state),
        revision: execution.task.as_ref().map(|task| mdm_ipc::DecimalU64(task.revision)),
        durable: Some(true),
        handoff_token: None,
        expires_at: None,
        data: execution.data,
        error: None,
    };
    (response, execution.changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::spawn_worker;
    use crate::store::StateStore;

    fn core() -> AppCore {
        let dir = std::env::temp_dir().join(format!("rc-cmd-{}", uuid::Uuid::new_v4()));
        let (worker, _events) = spawn_worker();
        AppCore::new(StateStore::open(dir).unwrap(), worker)
    }

    fn add(core: &mut AppCore) -> String {
        let execution = execute_command(
            core,
            "add",
            &json!({"url": "https://example.com/a.mp4", "no_start": true, "idempotency_key": "cmd-test"}),
        );
        assert!(execution.error.is_none(), "err={:?}", execution.error);
        execution.task.unwrap().task_id
    }

    #[test]
    fn status_list_show_and_settings_work() {
        let mut core = core();
        let task_id = add(&mut core);
        let status = execute_command(&mut core, "status", &json!({}));
        assert_eq!(status.data.unwrap()["tasks_total"], 1);
        let list = execute_command(&mut core, "list", &json!({"limit": 10}));
        assert_eq!(list.data.unwrap()["total"], 1);
        let show = execute_command(&mut core, "show", &json!({"task_id": task_id}));
        assert_eq!(show.data.unwrap()["task"]["task_id"], task_id);
        let get = execute_command(&mut core, "settings", &json!({"action": "get"}));
        assert!(get.data.unwrap()["settings"].is_object());
        let set = execute_command(
            &mut core,
            "settings",
            &json!({"action": "set", "key": "close_to_tray", "value": "false"}),
        );
        assert!(set.error.is_none());
        assert!(!core.settings.close_to_tray);
    }

    #[test]
    fn delete_files_dry_run_reports_paths_and_requires_yes() {
        let mut core = core();
        let task_id = add(&mut core);
        {
            let task = core.coordinator.tasks.get_mut(&task_id).unwrap();
            task.owned_artifact_paths = vec!["C:/tmp/movie.mp4".into()];
        }
        let dry = execute_command(
            &mut core,
            "delete-files",
            &json!({"task_id": task_id, "dry_run": true}),
        );
        assert_eq!(dry.data.unwrap()["files"][0]["path"], "C:/tmp/movie.mp4");
        assert!(core.coordinator.tasks.get(&task_id).unwrap().owned_artifact_paths.len() == 1);
        let no_yes = execute_command(&mut core, "delete-files", &json!({"task_id": task_id}));
        assert_eq!(no_yes.error.unwrap().code, ErrorCode::InvalidRequest);
    }

    #[test]
    fn remove_does_not_touch_files_and_show_window_sets_flag() {
        let mut core = core();
        let task_id = add(&mut core);
        let removed = execute_command(&mut core, "remove", &json!({"task_id": task_id}));
        assert!(removed.error.is_none());
        assert!(core.coordinator.tasks.is_empty());
        let show = execute_command(&mut core, "show-window", &json!({}));
        assert!(show.changed);
        assert!(core.show_requested);
    }

    #[test]
    fn show_response_carries_task_state_for_wait_polling() {
        let mut core = core();
        let task_id = add(&mut core);
        let envelope = BridgeEnvelope {
            token: "test".into(),
            instance_id: "cli".into(),
            profile_id: "default".into(),
            request: mdm_ipc::BrowserBridgeRequest {
                version: mdm_ipc::PROTOCOL_VERSION_V1,
                request_id: "show-1".into(),
                idempotency_key: String::new(),
                op: "app.command".into(),
                payload: json!({"command": "show", "args": {"task_id": task_id}}),
            },
        };
        let (response, _) = handle_app_command(&mut core, &envelope, "tester");
        assert_eq!(response.status, mdm_ipc::ResponseStatus::Ok);
        assert_eq!(response.task_id.as_deref(), Some(task_id.as_str()));
        assert_eq!(response.task_state, Some(TaskState::Queued));
    }

    #[test]
    fn unknown_command_is_rejected() {
        let mut core = core();
        let result = execute_command(&mut core, "scheduler", &json!({}));
        assert_eq!(result.error.unwrap().code, ErrorCode::InvalidRequest);
    }
}
