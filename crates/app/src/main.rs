use mdm_app::RustCatchDesktopApp;
use std::sync::Arc;

const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/icon-256.png");

/// 把打包进二进制的 PNG 解码为 egui 窗口图标（任务栏/标题栏/Alt-Tab 使用）。
fn window_icon() -> Option<Arc<egui::IconData>> {
    let image = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = image.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    }))
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("RustCatch Download Manager")
        .with_inner_size([1024.0, 640.0])
        .with_min_inner_size([720.0, 420.0]);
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
        Box::new(|cc| {
            mdm_app::fonts::install_chinese_font(&cc.egui_ctx);
            Ok(Box::new(RustCatchDesktopApp::default()))
        }),
    )
}
