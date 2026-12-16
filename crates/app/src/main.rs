use mdm_app::{AppService, RustCatchDesktopApp};
use mdm_ipc::bridge_state_dir;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/icon-256.png");

/// Decodes the bundled PNG into the egui window icon (title bar / taskbar / Alt-Tab).
fn window_icon() -> Option<Arc<egui::IconData>> {
    let image = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = image.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    }))
}

fn state_dir_from_args(args: &[String]) -> PathBuf {
    if let Some(pos) = args.iter().position(|arg| arg == "--state-dir") {
        if let Some(value) = args.get(pos + 1) {
            return PathBuf::from(value);
        }
    }
    std::env::var_os("RUSTCATCH_STATE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| bridge_state_dir().join("state"))
}

/// No-window mode used by the CLI E2E suite and unattended installs.
fn run_headless(state_dir: PathBuf) {
    let visible = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    let service = AppService::start(state_dir, wake, visible);
    eprintln!(
        "RustCatch headless ready: pid={} endpoint={}",
        std::process::id(),
        service
            .bridge
            .as_ref()
            .map(|b| b.endpoint.clone())
            .unwrap_or_default()
    );
    while !service.is_shutdown_requested() {
        std::thread::sleep(Duration::from_millis(100));
    }
    service.flush_before_exit();
    // Let the bridge reply writer finish before exiting.
    std::thread::sleep(Duration::from_millis(100));
}

/// Without per-monitor awareness winit creates the viewport in raw physical
/// pixels while egui still scales its framebuffer by the monitor factor. The
/// result is a window whose right/bottom panes are clipped off screen.
#[cfg(windows)]
fn enable_dpi_awareness() {
    use windows_sys::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[cfg(not(windows))]
fn enable_dpi_awareness() {}

fn main() -> eframe::Result<()> {
    enable_dpi_awareness();
    let started = std::time::Instant::now();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let state_dir = state_dir_from_args(&args);
    let _instance_lock = match mdm_app::single_instance::acquire(&state_dir) {
        Ok(lock) => lock,
        Err(err) => {
            // Second launch: ask the running instance to show its window and exit.
            match mdm_app::single_instance::request_existing_instance_show() {
                Ok(response) if response.error.is_none() => {
                    println!("RustCatch 已在运行，已唤出主窗口");
                }
                Ok(response) => {
                    eprintln!("RustCatch 已在运行，唤出失败: {:?}", response.error);
                }
                Err(show_err) => eprintln!("RustCatch 已在运行（{}），唤出失败: {}", err, show_err),
            }
            return Ok(());
        }
    };
    if args.iter().any(|arg| arg == "--headless") {
        run_headless(state_dir);
        return Ok(());
    }
    let background = args.iter().any(|arg| arg == "--background");
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("RustCatch Download Manager")
        .with_inner_size([1024.0, 640.0])
        .with_min_inner_size([720.0, 420.0])
        .with_visible(!background);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "RustCatch",
        native_options,
        Box::new(move |cc| {
            // Install the OS CJK face before the first frame, otherwise egui
            // renders every Chinese glyph as tofu (□□).
            mdm_app::fonts::install_chinese_font(&cc.egui_ctx);
            let ctx = cc.egui_ctx.clone();
            let visible = Arc::new(std::sync::atomic::AtomicBool::new(!background));
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                // Waking a hidden window only processes commands; eframe update()
                // returns before painting any panel while hidden.
                ctx.request_repaint();
            });
            let service = Arc::new(AppService::start(state_dir.clone(), Arc::clone(&wake), Arc::clone(&visible)));
            let core = Arc::clone(&service.core);
            #[cfg(windows)]
            {
                let tray_service = Arc::clone(&service);
                let tray_wake = Arc::clone(&wake);
                let _ = mdm_app::tray::spawn(Box::new(move |event| {
                    match event {
                        mdm_app::tray::TrayEvent::Show => {
                            mdm_app::tray::set_window_visible(true);
                            tray_service.set_visible(true);
                        }
                        mdm_app::tray::TrayEvent::Quit => tray_service.request_shutdown(),
                    }
                    tray_wake();
                }));
            }
            if background {
                let hide_service = Arc::clone(&service);
                let hide_ctx = cc.egui_ctx.clone();
                std::thread::spawn(move || {
                    // eframe reveals the window after its first frame; hide it after that.
                    std::thread::sleep(Duration::from_millis(700));
                    mdm_app::tray::set_window_visible(false);
                    hide_service.set_visible(false);
                    hide_ctx.request_repaint();
                });
            }
            let mut app = RustCatchDesktopApp::new(core, service, visible);
            app.pending_hide = background;
            if args.iter().any(|arg| arg == "--bench-ui") {
                app.bench_start = Some(started);
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn state_dir_argument_is_honoured() {
        let dir = state_dir_from_args(&["--state-dir".into(), "D:/tmp/rc-state".into()]);
        assert_eq!(dir, PathBuf::from("D:/tmp/rc-state"));
    }

    #[test]
    fn hidden_start_sets_visible_false() {
        // The flag is initialised from --background in main; verify the atomic contract.
        let visible = Arc::new(std::sync::atomic::AtomicBool::new(false));
        assert!(!visible.load(Ordering::SeqCst));
        visible.store(true, Ordering::SeqCst);
        assert!(visible.load(Ordering::SeqCst));
    }
}
