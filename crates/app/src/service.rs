//! Background service: owns the worker event loop, progress flush timer and the
//! local bridge server. Neither the bridge nor the worker depend on egui frames.

use crate::bridge::{BridgeHandler, BridgeRuntime, start_bridge_server_with_handler};
use crate::core::AppCore;
use crate::runner::spawn_worker;
use crate::store::StateStore;
use mdm_ipc::BrowserBridgeResponse;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use std::thread;

fn current_os_user() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "local-user".to_string())
}

fn lock(core: &Arc<Mutex<AppCore>>) -> MutexGuard<'_, AppCore> {
    core.lock().unwrap_or_else(|err| err.into_inner())
}

pub struct AppService {
    pub core: Arc<Mutex<AppCore>>,
    pub bridge: Option<BridgeRuntime>,
    pub bridge_error: Option<String>,
    pub state_dir: PathBuf,
    pub shutdown: Arc<AtomicBool>,
    pub visible: Arc<AtomicBool>,
}

impl AppService {
    /// Starts all background loops. `wake` is called on state changes so the UI
    /// repaints only when something actually changed.
    pub fn start(
        state_dir: PathBuf,
        wake: Arc<dyn Fn() + Send + Sync>,
        visible: Arc<AtomicBool>,
    ) -> Self {
        let (worker, events) = spawn_worker();
        let (store, load_warning) = match StateStore::open(&state_dir) {
            Ok(store) => (store, None),
            Err(err) => (
                StateStore::memory(),
                Some(format!("状态目录不可用，本次运行在内存模式: {}", err)),
            ),
        };
        let mut core = AppCore::new(store, worker);
        if let Some(warning) = load_warning {
            core.push_log(crate::core::LogLevel::Error, "startup", warning);
        }
        let core = Arc::new(Mutex::new(core));
        let shutdown = Arc::new(AtomicBool::new(false));

        // Worker events and the throttled progress flush share one dedicated thread.
        let events_core = Arc::clone(&core);
        let events_wake = Arc::clone(&wake);
        thread::Builder::new()
            .name("rustcatch-core-events".to_string())
            .spawn(move || loop {
                match events.recv_timeout(Duration::from_millis(200)) {
                    Ok(event) => {
                        let changed = lock(&events_core).handle_worker_event(event);
                        if changed {
                            events_wake();
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        let wrote = lock(&events_core).flush_progress_if_due(Instant::now());
                        if wrote {
                            events_wake();
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            })
            .expect("spawn core events thread");

        // Bridge requests execute on a blocking pool thread, never on the egui thread.
        let bridge_core = Arc::clone(&core);
        let shutdown_for_handler = Arc::clone(&shutdown);
        let bridge_wake = Arc::clone(&wake);
        let handler: BridgeHandler = Arc::new(move |envelope| {
            let mut core = lock(&bridge_core);
            let (response, changed) = core.handle_bridge_envelope(&envelope, &current_os_user());
            let is_shutdown = core.shutdown_requested;
            let is_show = core.show_requested;
            if is_show {
                core.show_requested = false;
            }
            drop(core);
            if changed || is_show {
                bridge_wake();
            }
            if is_shutdown {
                shutdown_for_handler.store(true, Ordering::SeqCst);
            }
            response
        });

        let (bridge, bridge_error) = match start_bridge_server_with_handler(handler) {
            Ok(runtime) => (Some(runtime), None),
            Err(err) => (None, Some(err)),
        };

        Self {
            core,
            bridge,
            bridge_error,
            state_dir,
            shutdown,
            visible,
        }
    }

    pub fn core(&self) -> MutexGuard<'_, AppCore> {
        lock(&self.core)
    }

    pub fn shows_window(&self) -> bool {
        self.visible.load(Ordering::SeqCst)
    }

    pub fn set_visible(&self, visible: bool) {
        self.visible.store(visible, Ordering::SeqCst);
    }

    pub fn request_shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.core().shutdown_requested = true;
    }

    pub fn flush_before_exit(&self) {
        self.core().shutdown_now();
    }

    /// Last bridge error, surfaced once in the log by the UI.
    pub fn take_bridge_error(&self) -> Option<String> {
        self.core().last_flush_error.clone().or_else(|| self.bridge_error.clone())
    }

    /// Responds to an internal `show` request without touching the paint path.
    pub fn consume_show_request(&self) -> bool {
        let mut core = self.core();
        let show = core.show_requested;
        if show {
            core.show_requested = false;
        }
        show
    }

    pub fn is_shutdown_requested(&self) -> bool {
        self.shutdown.load(Ordering::SeqCst)
    }
}

/// Bridge response used when no desktop service is available (headless self-test).
pub fn unavailable_response(request_id: &str, message: impl Into<String>) -> BrowserBridgeResponse {
    BrowserBridgeResponse::error(
        request_id,
        mdm_ipc::ErrorCode::ToolUnavailable,
        message,
        true,
        None,
    )
}
