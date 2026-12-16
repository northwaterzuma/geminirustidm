//! Crash-safe persistence for task records and user settings.
//!
//! Layout under the per-user state directory:
//! - `tasks.json`      latest task snapshot (atomic replace)
//! - `tasks.json.bak`  previous good snapshot, written on state transitions only
//! - `settings.json`   low-frequency user settings
//!
//! State transitions (add / pause / resume / cancel / complete / fail / remove)
//! are flushed synchronously; byte progress is flushed on a 3-second throttle
//! by the background service so a download never rewrites the file per line.

use crate::model::TaskRecord;
use crate::task_coordinator::TaskCoordinator;
use mdm_ipc::CURRENT_SCHEMA_VERSION;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const STATE_SCHEMA_VERSION: u32 = 1;
pub const PROGRESS_FLUSH_INTERVAL: Duration = Duration::from_secs(3);

fn default_close_to_tray() -> bool {
    true
}

/// Persisted user settings (only settings that actually affect behaviour).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Default output directory for new tasks; `None` means `<exe dir>/Downloads`.
    #[serde(default)]
    pub download_dir: Option<String>,
    #[serde(default = "default_close_to_tray")]
    pub close_to_tray: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            download_dir: None,
            close_to_tray: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskByIdemEntry {
    pub caller_key: String,
    pub idempotency_key: String,
    pub task_id: String,
    pub creation_digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TombstoneEntry {
    pub caller_key: String,
    pub idempotency_key: String,
    pub deleted_at_epoch_ms: u64,
}

/// JSON document for `tasks.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedTasks {
    pub schema_version: u32,
    pub saved_at_utc: String,
    pub next_task_counter: u64,
    pub next_attempt_counter: u64,
    #[serde(default)]
    pub tasks: Vec<TaskRecord>,
    #[serde(default)]
    pub task_by_idem: Vec<TaskByIdemEntry>,
    #[serde(default)]
    pub tombstones: Vec<TombstoneEntry>,
}

impl PersistedTasks {
    pub fn from_coordinator(coordinator: &TaskCoordinator, saved_at_utc: String) -> Self {
        let task_by_idem = coordinator
            .task_by_idem
            .iter()
            .map(|((caller_key, idempotency_key), (task_id, creation_digest))| {
                TaskByIdemEntry {
                    caller_key: caller_key.clone(),
                    idempotency_key: idempotency_key.clone(),
                    task_id: task_id.clone(),
                    creation_digest: creation_digest.clone(),
                }
            })
            .collect();
        let tombstones = coordinator
            .tombstones
            .iter()
            .map(|((caller_key, idempotency_key), deleted_at)| TombstoneEntry {
                caller_key: caller_key.clone(),
                idempotency_key: idempotency_key.clone(),
                deleted_at_epoch_ms: *deleted_at,
            })
            .collect();
        Self {
            schema_version: STATE_SCHEMA_VERSION,
            saved_at_utc,
            next_task_counter: coordinator.next_task_counter(),
            next_attempt_counter: coordinator.next_attempt_counter(),
            tasks: coordinator.tasks.values().cloned().collect(),
            task_by_idem,
            tombstones,
        }
    }

    /// Restores tasks, idempotency index, tombstones and counters into a fresh coordinator.
    pub fn apply_to(self, coordinator: &mut TaskCoordinator) -> Result<(), String> {
        if self.schema_version > STATE_SCHEMA_VERSION {
            return Err(format!(
                "unsupported state schema_version {} (max {})",
                self.schema_version, STATE_SCHEMA_VERSION
            ));
        }
        coordinator.schema_version = CURRENT_SCHEMA_VERSION;
        coordinator.tasks.clear();
        coordinator.task_by_idem.clear();
        coordinator.tombstones.clear();
        let mut max_task_num = 0u64;
        for task in self.tasks {
            if let Some(num) = task
                .task_id
                .strip_prefix("task-")
                .and_then(|rest| rest.parse::<u64>().ok())
            {
                max_task_num = max_task_num.max(num);
            }
            coordinator.tasks.insert(task.task_id.clone(), task);
        }
        for entry in self.task_by_idem {
            coordinator.task_by_idem.insert(
                (entry.caller_key, entry.idempotency_key),
                (entry.task_id, entry.creation_digest),
            );
        }
        for entry in self.tombstones {
            coordinator.tombstones.insert(
                (entry.caller_key, entry.idempotency_key),
                entry.deleted_at_epoch_ms,
            );
        }
        // Never hand out an id that already exists on disk, even if the counter lagged.
        coordinator.restore_counters(
            self.next_task_counter.max(max_task_num + 1),
            self.next_attempt_counter,
        );
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct LoadedTasks {
    pub state: Option<PersistedTasks>,
    pub warnings: Vec<String>,
}

/// File-backed state store. `StateStore::memory()` keeps everything in RAM (used by tests/UI default).
#[derive(Debug, Clone)]
pub struct StateStore {
    dir: Option<PathBuf>,
}

impl StateStore {
    pub fn memory() -> Self {
        Self { dir: None }
    }

    pub fn open(dir: impl Into<PathBuf>) -> Result<Self, String> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)
            .map_err(|err| format!("创建状态目录失败 {}: {}", dir.display(), err))?;
        Ok(Self { dir: Some(dir) })
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    pub fn is_persistent(&self) -> bool {
        self.dir.is_some()
    }

    fn tasks_path(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|dir| dir.join("tasks.json"))
    }

    fn backup_path(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|dir| dir.join("tasks.json.bak"))
    }

    fn settings_path(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|dir| dir.join("settings.json"))
    }

    pub fn load_tasks(&self) -> LoadedTasks {
        let mut warnings = Vec::new();
        let Some(path) = self.tasks_path() else {
            return LoadedTasks { state: None, warnings };
        };
        let backup = self.backup_path();
        if !path.exists() && backup.as_ref().map(|p| p.exists()).unwrap_or(false) {
            // Main file missing but backup present (crash between renames).
            if let Some(state) = read_persisted(backup.as_ref().unwrap(), &mut warnings) {
                return LoadedTasks {
                    state: Some(state),
                    warnings,
                };
            }
        }
        match read_persisted(&path, &mut warnings) {
            Some(state) => LoadedTasks {
                state: Some(state),
                warnings,
            },
            None => {
                if path.exists() {
                    quarantine(&path, "corrupt", &mut warnings);
                }
                if let Some(bak) = backup.as_ref().filter(|p| p.exists()) {
                    match read_persisted(bak, &mut warnings) {
                        Some(state) => {
                            warnings.push("tasks.json 损坏，已从 tasks.json.bak 恢复".to_string());
                            return LoadedTasks {
                                state: Some(state),
                                warnings,
                            };
                        }
                        None => quarantine(bak, "corrupt", &mut warnings),
                    }
                }
                LoadedTasks { state: None, warnings }
            }
        }
    }

    /// Writes `state` atomically. `rotate_backup` keeps the previous file as `.bak`.
    pub fn save_tasks(&self, state: &PersistedTasks, rotate_backup: bool) -> Result<(), String> {
        let Some(path) = self.tasks_path() else {
            return Ok(());
        };
        let bytes = serde_json::to_vec_pretty(state)
            .map_err(|err| format!("序列化任务状态失败: {}", err))?;
        let backup = if rotate_backup {
            self.backup_path()
        } else {
            None
        };
        atomic_write(&path, &bytes, backup.as_deref())
    }

    pub fn load_settings(&self) -> (Settings, Vec<String>) {
        let mut warnings = Vec::new();
        let Some(path) = self.settings_path() else {
            return (Settings::default(), warnings);
        };
        if !path.exists() {
            return (Settings::default(), warnings);
        }
        match std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
        {
            Some(settings) => (settings, warnings),
            None => {
                quarantine(&path, "corrupt", &mut warnings);
                warnings.push("settings.json 损坏，已恢复默认设置".to_string());
                (Settings::default(), warnings)
            }
        }
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        let Some(path) = self.settings_path() else {
            return Ok(());
        };
        let bytes = serde_json::to_vec_pretty(settings)
            .map_err(|err| format!("序列化设置失败: {}", err))?;
        atomic_write(&path, &bytes, None)
    }

    /// Path of the append-only human-readable diagnostic log.
    pub fn log_path(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|dir| dir.join("rustcatch.log"))
    }

    /// Appends one line to `rustcatch.log`. Never rotates or fails the caller:
    /// logging must not break a download. Callers keep the in-memory buffer for UI.
    pub fn append_log_line(&self, line: &str) {
        let Some(path) = self.log_path() else {
            return;
        };
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{}", line);
        }
    }
}

fn read_persisted(path: &Path, warnings: &mut Vec<String>) -> Option<PersistedTasks> {
    let bytes = std::fs::read(path).ok()?;
    match serde_json::from_slice::<PersistedTasks>(&bytes) {
        Ok(state) => Some(state),
        Err(err) => {
            warnings.push(format!("解析 {} 失败: {}", path.display(), err));
            None
        }
    }
}

fn quarantine(path: &Path, suffix: &str, warnings: &mut Vec<String>) {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "state.json".to_string());
    let target = path.with_file_name(format!("{}.{}-{}", file_name, suffix, ts));
    match std::fs::rename(path, &target) {
        Ok(()) => warnings.push(format!(
            "已将损坏文件改名保留: {}",
            target.display()
        )),
        Err(err) => warnings.push(format!("无法隔离损坏文件 {}: {}", path.display(), err)),
    }
}

/// tmp -> fsync -> optional backup copy -> rename over target -> (unix) fsync dir.
pub fn atomic_write(path: &Path, bytes: &[u8], backup: Option<&Path>) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("状态文件缺少父目录: {}", path.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|err| format!("创建目录失败 {}: {}", parent.display(), err))?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "state.json".to_string());
    let tmp = parent.join(format!("{}.tmp", file_name));
    {
        let mut file = File::create(&tmp)
            .map_err(|err| format!("创建临时文件失败 {}: {}", tmp.display(), err))?;
        file.write_all(bytes)
            .map_err(|err| format!("写入临时文件失败 {}: {}", tmp.display(), err))?;
        file.sync_all()
            .map_err(|err| format!("同步临时文件失败 {}: {}", tmp.display(), err))?;
    }
    if let Some(bak) = backup {
        if path.exists() {
            // Best effort: a failed backup copy must not block the state save.
            let _ = std::fs::copy(path, bak);
        }
    }
    std::fs::rename(&tmp, path).map_err(|err| {
        let _ = std::fs::remove_file(&tmp);
        format!("替换状态文件失败 {}: {}", path.display(), err)
    })?;
    #[cfg(unix)]
    {
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

/// Applies startup recovery rules to a freshly loaded coordinator and returns the number changed.
pub fn recover_on_startup(coordinator: &mut TaskCoordinator) -> usize {
    coordinator.recover_interrupted_tasks()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdm_ipc::{
        TaskState, CallerOriginKind, CallerScope, CapabilityScope, CollisionPolicy, DirectoryPolicy,
        OutputPolicy, SourceSpec,
    };

    fn temp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("rustcatch-store-{}-{}", tag, uuid::Uuid::new_v4()))
    }

    fn caller() -> CallerScope {
        CallerScope {
            os_user: "tester".to_string(),
            origin_kind: CallerOriginKind::LocalCli,
            instance_id: "cli".to_string(),
            profile_id: "default".to_string(),
            capabilities: vec![CapabilityScope::Read, CapabilityScope::Add, CapabilityScope::Control],
        }
    }

    fn add_sample(coordinator: &mut TaskCoordinator, url: &str, idem: &str) -> String {
        let source = SourceSpec::PageUrl {
            url: url.to_string(),
            page_url: Some(url.to_string()),
            platform_media_id: None,
        };
        let output = OutputPolicy {
            directory_policy: DirectoryPolicy::CategoryDefault,
            file_name_hint: "sample.mp4".to_string(),
            directory_ref: None,
            queue_id: Some("main".to_string()),
            collision: CollisionPolicy::Rename,
        };
        let resp = coordinator.add_task(&caller(), "req", idem, &source, output, None, "default".into(), None);
        resp.task_id.expect("task id")
    }

    #[test]
    fn tasks_round_trip_and_counters_never_collide_after_restart() {
        let dir = temp_dir("roundtrip");
        let store = StateStore::open(&dir).unwrap();
        let mut coordinator = TaskCoordinator::new();
        let t1 = add_sample(&mut coordinator, "https://example.com/a.zip", "idem-a");
        let t2 = add_sample(&mut coordinator, "https://example.com/b.zip", "idem-b");
        assert_eq!(t1, "task-1");
        assert_eq!(t2, "task-2");
        // Bump revision so we can check it survives.
        coordinator.tasks.get_mut(&t1).unwrap().revision = 7;
        let state = PersistedTasks::from_coordinator(&coordinator, "now".to_string());
        store.save_tasks(&state, true).unwrap();

        let mut restored = TaskCoordinator::new();
        let loaded = store.load_tasks();
        assert!(loaded.warnings.is_empty(), "warnings={:?}", loaded.warnings);
        loaded.state.expect("state").apply_to(&mut restored).unwrap();
        assert_eq!(restored.tasks.len(), 2);
        assert_eq!(restored.tasks.get(&t1).unwrap().revision, 7);
        // Idempotent replay after restart returns the same task.
        let replay = add_sample(&mut restored, "https://example.com/a.zip", "idem-a");
        assert_eq!(replay, t1);
        // New task gets a fresh id.
        let t3 = add_sample(&mut restored, "https://example.com/c.zip", "idem-c");
        assert_eq!(t3, "task-3");

        // settings round trip
        let settings = Settings {
            download_dir: Some("D:/dl".to_string()),
            close_to_tray: false,
        };
        store.save_settings(&settings).unwrap();
        assert_eq!(store.load_settings().0, settings);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_tasks_json_falls_back_to_backup() {
        let dir = temp_dir("corrupt");
        let store = StateStore::open(&dir).unwrap();
        let mut coordinator = TaskCoordinator::new();
        add_sample(&mut coordinator, "https://example.com/a.zip", "idem-a");
        store
            .save_tasks(&PersistedTasks::from_coordinator(&coordinator, "t1".into()), true)
            .unwrap();
        add_sample(&mut coordinator, "https://example.com/b.zip", "idem-b");
        store
            .save_tasks(&PersistedTasks::from_coordinator(&coordinator, "t2".into()), true)
            .unwrap();
        // Corrupt the primary file; backup holds the t1 snapshot (1 task).
        std::fs::write(dir.join("tasks.json"), b"{ not json").unwrap();
        let loaded = store.load_tasks();
        let state = loaded.state.expect("backup recovered");
        assert_eq!(state.tasks.len(), 1);
        assert!(loaded.warnings.iter().any(|w| w.contains("tasks.json.bak")), "{:?}", loaded.warnings);
        // Corrupt file was quarantined, not deleted silently.
        let quarantined = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains("tasks.json.corrupt-"));
        assert!(quarantined);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn both_files_corrupt_starts_empty_without_panicking() {
        let dir = temp_dir("bothbad");
        let store = StateStore::open(&dir).unwrap();
        std::fs::write(dir.join("tasks.json"), b"bad").unwrap();
        std::fs::write(dir.join("tasks.json.bak"), b"bad").unwrap();
        let loaded = store.load_tasks();
        assert!(loaded.state.is_none());
        assert!(!loaded.warnings.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_recovery_marks_active_tasks_resumable() {
        let mut coordinator = TaskCoordinator::new();
        let running = add_sample(&mut coordinator, "https://example.com/a.zip", "idem-a");
        let handoff = add_sample(&mut coordinator, "https://example.com/b.zip", "idem-b");
        let queued = add_sample(&mut coordinator, "https://example.com/c.zip", "idem-c");
        {
            let t = coordinator.tasks.get_mut(&running).unwrap();
            t.state = TaskState::Running;
            t.attempt_id = Some("att-1".into());
        }
        {
            let t = coordinator.tasks.get_mut(&handoff).unwrap();
            t.state = TaskState::HandoffPending;
        }
        assert_eq!(recover_on_startup(&mut coordinator), 2);
        let running = coordinator.tasks.get(&running).unwrap();
        assert_eq!(running.state, TaskState::Paused);
        assert_eq!(running.reason.as_deref(), Some("interrupted_by_exit"));
        assert!(running.attempt_id.is_none());
        let handoff = coordinator.tasks.get(&handoff).unwrap();
        assert_eq!(handoff.state, TaskState::Failed);
        assert_eq!(handoff.error_code.as_deref(), Some("HandoffInterrupted"));
        assert_eq!(coordinator.tasks.get(&queued).unwrap().state, TaskState::Queued);
        // Recovery itself is idempotent.
        assert_eq!(recover_on_startup(&mut coordinator), 0);
    }

    #[test]
    fn memory_store_is_noop() {
        let store = StateStore::memory();
        let state = PersistedTasks {
            schema_version: STATE_SCHEMA_VERSION,
            saved_at_utc: "x".into(),
            next_task_counter: 1,
            next_attempt_counter: 1,
            tasks: vec![],
            task_by_idem: vec![],
            tombstones: vec![],
        };
        store.save_tasks(&state, true).unwrap();
        assert!(store.load_tasks().state.is_none());
        assert_eq!(store.load_settings().0, Settings::default());
    }
}
