//! eframe bindings. Immediate-mode painting of cached snapshots; all state
//! transitions still go through `AppCore` and the command bus.

use crate::fonts::heading_font;
use crate::ui::{AppAction, RustCatchDesktopApp, UiDialog, compute_toolbar_states};
use crate::ui_theme::{Theme, apply as apply_theme};
use crate::widgets::{
    card, detail_row, empty_state, primary_button, progress, section, status_badge, toolbar_button,
};
use egui_extras::{Column, TableBuilder};
use mdm_ipc::{TaskSnapshot, TaskState};
use std::sync::atomic::Ordering;
use std::time::Duration;

fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} B", bytes)
    } else {
        format!("{:.1} {}", value, UNITS[unit])
    }
}

fn short_url(url: &str, max: usize) -> String {
    if url.chars().count() <= max {
        return url.to_string();
    }
    let head: String = url.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", head)
}

impl eframe::App for RustCatchDesktopApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(started) = self.bench_start.take() {
            eprintln!("first_frame_ms: {}", started.elapsed().as_millis());
        }
        if !self.dpi_normalized {
            self.dpi_normalized = true;
            // winit sized the viewport in physical pixels, so cancel egui's
            // monitor scale; otherwise the framebuffer is 1.5x the window and
            // the detail/status panes are clipped. zoom_factor persists while
            // set_pixels_per_point gets overwritten by the native scale.
            if let Some(native) = ctx.native_pixels_per_point() {
                if native > 1.01 {
                    ctx.set_zoom_factor(1.0 / native);
                }
            }
        }
        let theme = Theme::for_mode(self.dark_mode);
        if self.last_applied_dark != Some(self.dark_mode) {
            apply_theme(ctx, theme);
            self.last_applied_dark = Some(self.dark_mode);
        }
        if self.pending_hide {
            self.pending_hide = false;
            self.hide_window(ctx);
        }

        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if close_requested {
            if self.core().settings.close_to_tray {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.hide_window(ctx);
            } else {
                self.core().shutdown_requested = true;
                if let Some(service) = &self.service {
                    service.request_shutdown();
                }
            }
        }
        let shutdown = self.core().shutdown_requested
            || self
                .service
                .as_ref()
                .map(|s| s.is_shutdown_requested())
                .unwrap_or(false);
        if shutdown {
            self.flush_and_close(ctx);
            return;
        }

        if !self.visible.load(Ordering::SeqCst) {
            let show = self
                .service
                .as_ref()
                .map(|s| s.consume_show_request())
                .unwrap_or(false);
            if show {
                self.show_window(ctx);
            }
            return;
        }
        let show = self
            .service
            .as_ref()
            .map(|s| s.consume_show_request())
            .unwrap_or(false);
        if show {
            self.show_window(ctx);
        }

        let (rows, any_running, task_count, recent_logs, queue_running) = {
            let core = self.core();
            let rows: Vec<(String, TaskSnapshot)> = core
                .coordinator
                .tasks
                .values()
                .filter(|task| crate::core::task_matches_category(task, &self.selected_category))
                .map(|task| (task.task_id.clone(), task.to_snapshot()))
                .collect();
            let any_running = core.coordinator.tasks.values().any(|task| {
                matches!(
                    task.state,
                    TaskState::Running | TaskState::Resolving | TaskState::Finishing
                )
            });
            let logs: Vec<(String, crate::core::LogLevel, String)> = core
                .log_lines
                .iter()
                .rev()
                .take(8)
                .map(|line| (line.time.clone(), line.level, line.message.clone()))
                .collect();
            (
                rows,
                any_running,
                core.coordinator.tasks.len(),
                logs,
                core.queue_running,
            )
        };
        let selected: Vec<TaskSnapshot> = self
            .selected_task_ids
            .iter()
            .filter_map(|id| rows.iter().find(|(tid, _)| tid == id).map(|(_, s)| s.clone()))
            .collect();
        let toolbar = compute_toolbar_states(&selected, any_running);
        let mut action: Option<AppAction> = None;

        egui::TopBottomPanel::top("idm_top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.menu_button("任务(T)", |ui| {
                    if ui.button("添加地址... (Ctrl+N)").clicked() {
                        action = Some(AppAction::OpenAddUrl);
                    }
                    if ui.button("下载信息...").clicked() {
                        action = Some(AppAction::OpenDownloadInfo);
                    }
                    ui.separator();
                    if ui.button("开始队列").clicked() {
                        action = Some(AppAction::StartQueue);
                    }
                    if ui.button("停止队列").clicked() {
                        action = Some(AppAction::StopQueue);
                    }
                });
                ui.menu_button("文件(F)", |ui| {
                    if ui.button("新建下载任务").clicked() {
                        action = Some(AppAction::OpenAddUrl);
                    }
                    if ui.button("移除任务记录").clicked() {
                        action = Some(AppAction::RemoveSelected);
                    }
                });
                ui.menu_button("下载(D)", |ui| {
                    if ui.button("恢复 (Resume)").clicked() {
                        action = Some(AppAction::ResumeSelected);
                    }
                    if ui.button("停止 (Stop)").clicked() {
                        action = Some(AppAction::StopSelected);
                    }
                    ui.separator();
                    if ui.button("计划任务 / 队列").clicked() {
                        action = Some(AppAction::OpenScheduler);
                    }
                    if ui.button("站点抓取").clicked() {
                        action = Some(AppAction::OpenGrabber);
                    }
                });
                ui.menu_button("查看(V)", |ui| {
                    for (label, category) in [
                        ("所有下载", "所有下载 (All Downloads)"),
                        ("未完成", "未完成 (Unfinished)"),
                        ("已完成", "已完成 (Finished)"),
                        ("视频", "视频 (Video)"),
                    ] {
                        if ui.button(label).clicked() {
                            action = Some(AppAction::SelectCategory(category.to_string()));
                        }
                    }
                    ui.separator();
                    if ui.button("任务日志").clicked() {
                        action = Some(AppAction::OpenTaskLog);
                    }
                });
                ui.menu_button("帮助(H)", |ui| {
                    if ui.button("关于 RustCatch").clicked() {
                        action = Some(AppAction::OpenAbout);
                    }
                });
                ui.separator();
                ui.label(
                    egui::RichText::new(format!(
                        "队列 {}",
                        if queue_running { "运行中" } else { "已停止" }
                    ))
                    .color(theme.muted)
                    .small(),
                );
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.add_url_input)
                        .desired_width(210.0)
                        .hint_text("输入下载直链或视频页面地址"),
                );
                if primary_button(ui, &theme, "＋ 添加地址", toolbar.can_add) {
                    let typed = self.add_url_input.trim().to_string();
                    action = Some(if typed.is_empty() {
                        AppAction::OpenAddUrl
                    } else {
                        AppAction::PrepareAddUrl(typed)
                    });
                }
                if toolbar_button(ui, &theme, "▶ 恢复", toolbar.can_resume) {
                    action = Some(AppAction::ResumeSelected);
                }
                if toolbar_button(ui, &theme, "■ 停止", toolbar.can_stop) {
                    action = Some(AppAction::StopSelected);
                }
                if toolbar_button(ui, &theme, "✕ 移除记录", toolbar.can_delete_record) {
                    action = Some(AppAction::RemoveSelected);
                }
                ui.separator();
                if toolbar_button(ui, &theme, "▶▶ 队列", toolbar.can_start_queue) {
                    action = Some(AppAction::StartQueue);
                }
                if toolbar_button(ui, &theme, "■■ 停队列", toolbar.can_stop_queue) {
                    action = Some(AppAction::StopQueue);
                }
                if toolbar_button(ui, &theme, "⌕ 抓取", toolbar.can_open_grabber) {
                    action = Some(AppAction::OpenGrabber);
                }
                if toolbar_button(ui, &theme, "≡ 日志", true) {
                    action = Some(AppAction::OpenTaskLog);
                }
            });
        });

        egui::SidePanel::left("idm_categories")
            .resizable(true)
            .default_width(156.0)
            .min_width(120.0)
            .max_width(280.0)
            .show(ctx, |ui| {
                card(&theme).show(ui, |ui| {
                    section(ui, &theme, "分类");
                    for category in [
                        "所有下载 (All Downloads)",
                        "未完成 (Unfinished)",
                        "已完成 (Finished)",
                        "视频 (Video)",
                        "音乐 (Music)",
                        "压缩包 (Compressed)",
                        "文档 (Documents)",
                        "程序 (Programs)",
                        "主队列 (Main Queue)",
                        "同步队列 (Sync Queue)",
                    ] {
                        let count = self
                            .core()
                            .coordinator
                            .tasks
                            .values()
                            .filter(|task| crate::core::task_matches_category(task, category))
                            .count();
                        let label = format!(
                            "{}  {}",
                            category.split(' ').next().unwrap_or(category),
                            count
                        );
                        if ui.selectable_label(self.selected_category == category, label).clicked() {
                            action = Some(AppAction::SelectCategory(category.to_string()));
                        }
                    }
                    ui.add_space(12.0);
                    ui.separator();
                    if toolbar_button(ui, &theme, "选项 / 主题", true) {
                        action = Some(AppAction::OpenOptions);
                    }
                });
            });

        egui::SidePanel::right("idm_details")
            .resizable(true)
            .default_width(228.0)
            .min_width(180.0)
            .max_width(380.0)
            .show(ctx, |ui| {
                card(&theme).show(ui, |ui| {
                    section(ui, &theme, "任务详情");
                    if let Some(snapshot) = selected.first() {
                        detail_row(ui, &theme, "文件", &short_url(&snapshot.display_name, 30));
                        detail_row(ui, &theme, "状态", &format!("{:?}", snapshot.state));
                        detail_row(ui, &theme, "已收", &fmt_bytes(snapshot.bytes_received.0));
                        detail_row(
                            ui,
                            &theme,
                            "总计",
                            &snapshot
                                .total_bytes
                                .map(|v| fmt_bytes(v.0))
                                .unwrap_or_else(|| "未知".to_string()),
                        );
                        if let Some(code) = &snapshot.error_code {
                            detail_row(ui, &theme, "错误", code);
                        }
                        if let Some(task) = self.core().coordinator.tasks.get(&snapshot.task_id) {
                            detail_row(
                                ui,
                                &theme,
                                "目录",
                                &short_url(
                                    &task.output.directory_ref.clone().unwrap_or_default(),
                                    26,
                                ),
                            );
                            for path in &task.owned_artifact_paths {
                                detail_row(ui, &theme, "成品", &short_url(path, 26));
                            }
                        }
                    } else {
                        ui.label(
                            egui::RichText::new("选择一个任务查看详情")
                                .color(theme.muted)
                                .small(),
                        );
                    }
                    ui.add_space(10.0);
                    section(ui, &theme, "最近日志");
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for (time, level, message) in &recent_logs {
                            let color = match level {
                                crate::core::LogLevel::Error => theme.danger,
                                crate::core::LogLevel::Progress => theme.muted,
                                crate::core::LogLevel::Info => theme.text,
                            };
                            ui.label(
                                egui::RichText::new(format!("{} {}", time, short_url(message, 38)))
                                    .color(color)
                                    .small(),
                            );
                        }
                    });
                });
            });

        egui::TopBottomPanel::bottom("idm_status")
            .exact_height(28.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(&self.status_message);
                    ui.separator();
                    ui.label(format!("任务 {} | 当前分类显示 {}", task_count, rows.len()));
                    ui.separator();
                    ui.label(
                        egui::RichText::new(format!(
                            "CLI: rustcatch-cli status | 主题 {}",
                            if self.dark_mode { "深色" } else { "浅色" }
                        ))
                        .color(theme.muted)
                        .small(),
                    );
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            card(&theme).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("任务列表")
                            .font(heading_font(17.0))
                            .color(theme.text),
                    );
                    ui.label(
                        egui::RichText::new(format!("{} 个任务", rows.len()))
                            .color(theme.muted)
                            .small(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new("单击选中 · Ctrl/Shift 多选 · 右键菜单")
                                .color(theme.muted)
                                .small(),
                        );
                    });
                });
                ui.add_space(4.0);
                if rows.is_empty() {
                    empty_state(
                        ui,
                        &theme,
                        "暂无任务",
                        "在上方输入地址，或用 rustcatch-cli add 提交一个下载任务",
                    );
                } else {
                    TableBuilder::new(ui)
                        .striped(true)
                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                        .column(Column::exact(68.0))
                        .column(Column::remainder().at_least(100.0))
                        .column(Column::exact(72.0))
                        .column(Column::exact(60.0))
                        .column(Column::exact(96.0))
                        .header(theme.header_height, |mut header| {
                            for title in ["状态", "名称", "进度", "大小", "来源"] {
                                header.col(|ui| {
                                    ui.label(
                                        egui::RichText::new(title)
                                            .color(theme.muted)
                                            .small()
                                            .strong(),
                                    );
                                });
                            }
                        })
                        .body(|mut body| {
                            for (task_id, snap) in &rows {
                                let is_selected = self.selected_task_ids.contains(task_id);
                                body.row(theme.row_height, |mut row| {
                                    row.col(|ui| status_badge(ui, &theme, snap.state));
                                    row.col(|ui| {
                                        let response =
                                            ui.selectable_label(is_selected, &snap.display_name);
                                        if response.clicked() {
                                            let modifiers = ui.input(|input| input.modifiers);
                                            if modifiers.ctrl || modifiers.shift {
                                                if let Some(pos) = self
                                                    .selected_task_ids
                                                    .iter()
                                                    .position(|id| id == task_id)
                                                {
                                                    self.selected_task_ids.remove(pos);
                                                } else {
                                                    self.selected_task_ids.push(task_id.clone());
                                                }
                                            } else {
                                                self.selected_task_ids = vec![task_id.clone()];
                                            }
                                        }
                                        if response.double_clicked() {
                                            // Double-click a finished row to reveal its file.
                                            self.selected_task_ids = vec![task_id.clone()];
                                            action = Some(AppAction::OpenFolder);
                                        }
                                        response.context_menu(|ui| {
                                            if ui.button("恢复").clicked() {
                                                action = Some(AppAction::ResumeSelected);
                                            }
                                            if ui.button("停止").clicked() {
                                                action = Some(AppAction::StopSelected);
                                            }
                                            if ui.button("打开所在文件夹").clicked() {
                                                action = Some(AppAction::OpenFolder);
                                            }
                                            if ui.button("下载信息").clicked() {
                                                action = Some(AppAction::OpenDownloadInfo);
                                            }
                                            if ui.button("日志").clicked() {
                                                action = Some(AppAction::OpenTaskLog);
                                            }
                                            if ui.button("移除记录").clicked() {
                                                action = Some(AppAction::RemoveSelected);
                                            }
                                        });
                                    });
                                    row.col(|ui| progress(ui, &theme, snap.progress_ratio, 100.0));
                                    row.col(|ui| {
                                        let size = match snap.total_bytes {
                                            Some(total) => format!(
                                                "{}/{}",
                                                fmt_bytes(snap.bytes_received.0),
                                                fmt_bytes(total.0)
                                            ),
                                            None => fmt_bytes(snap.bytes_received.0),
                                        };
                                        ui.label(
                                            egui::RichText::new(size).small().color(theme.text),
                                        );
                                    });
                                    row.col(|ui| {
                                        ui.label(
                                            egui::RichText::new(short_url(&snap.source_display, 8))
                                                .small()
                                                .color(theme.muted),
                                        );
                                    });
                                });
                            }
                        });
                }
            });
        });

        if let Some(action) = action {
            self.apply_action(action);
        }
        self.show_dialogs(ctx);
        self.toasts.show(ctx, &theme);
        // No polling: AppService wakes this context only when state actually changes.
    }
}

impl RustCatchDesktopApp {
    fn hide_window(&mut self, ctx: &egui::Context) {
        self.visible.store(false, Ordering::SeqCst);
        if let Some(service) = &self.service {
            service.set_visible(false);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        crate::tray::set_window_visible(false);
        self.status_message = "已隐藏到托盘（CLI 仍可控制下载）".to_string();
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.visible.store(true, Ordering::SeqCst);
        if let Some(service) = &self.service {
            service.set_visible(true);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        crate::tray::set_window_visible(true);
    }

    fn flush_and_close(&mut self, ctx: &egui::Context) {
        if let Some(service) = &self.service {
            service.flush_before_exit();
        } else {
            self.core().shutdown_now();
        }
        std::thread::sleep(Duration::from_millis(80));
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn show_dialogs(&mut self, ctx: &egui::Context) {
        let theme = Theme::for_mode(self.dark_mode);
        let Some(dialog) = self.open_dialog.take() else {
            return;
        };
        let reopen = dialog.clone();
        let mut keep_open = true;
        let mut next_dialog: Option<UiDialog> = None;

        match dialog {
            UiDialog::AddUrl => {
                let mut url = self.add_url_input.clone();
                let error = self.dialog_error.clone().unwrap_or_default();
                let mut submit = false;
                let mut cancel = false;
                egui::Window::new("添加地址")
                    .open(&mut keep_open)
                    .resizable(false)
                    .default_width(540.0)
                    .show(ctx, |ui| {
                        card(&theme).show(ui, |ui| {
                            ui.label("HTTP/HTTPS 直链或视频页面地址（支持 YouTube / 视频页 / 带签名 HLS）");
                            ui.text_edit_singleline(&mut url);
                            if !error.is_empty() {
                                ui.colored_label(theme.danger, &error);
                            }
                            if !self.add_url_history.is_empty() {
                                ui.separator();
                                ui.label(
                                    egui::RichText::new("最近地址")
                                        .color(theme.muted)
                                        .small(),
                                );
                                for item in self.add_url_history.iter().rev().take(5) {
                                    ui.label(egui::RichText::new(short_url(item, 64)).small());
                                }
                            }
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if primary_button(ui, &theme, "下一步", true) {
                                    submit = true;
                                }
                                if toolbar_button(ui, &theme, "取消", true) {
                                    cancel = true;
                                }
                            });
                        });
                    });
                self.add_url_input = url;
                self.dialog_error = if error.is_empty() { None } else { Some(error) };
                if submit {
                    let submitted = self.add_url_input.clone();
                    if self.prepare_add_url(&submitted) {
                        next_dialog = Some(UiDialog::DownloadInfo);
                    } else {
                        next_dialog = Some(UiDialog::AddUrl);
                    }
                } else if cancel {
                    keep_open = false;
                    self.dialog_error = None;
                    self.status_message = "已取消添加地址".to_string();
                }
            }
            UiDialog::DownloadInfo => {
                let pending_url = self.pending_url.clone();
                let error = self.dialog_error.clone().unwrap_or_default();
                let mut file_name = self.pending_file_name.clone();
                let mut directory = self.pending_directory.clone();
                let mut category = self.pending_category.clone();
                let mut queue_id = self.pending_queue_id.clone();
                let mut start_now = self.pending_start_now;
                let detail_lines = self
                    .pending_task_id
                    .as_ref()
                    .and_then(|id| self.core().coordinator.tasks.get(id).cloned())
                    .map(|task| {
                        vec![
                            format!("任务 ID: {}", task.task_id),
                            format!("状态: {:?} / 阶段: {:?}", task.state, task.phase),
                            format!("已接收: {}", fmt_bytes(task.bytes_received)),
                            format!(
                                "错误: {}",
                                task.error_code.clone().unwrap_or_else(|| "无".into())
                            ),
                        ]
                    })
                    .unwrap_or_else(|| {
                        vec!["点击确定后创建任务，随后可在右侧面板查看实时状态".to_string()]
                    });
                let mut submit = false;
                let mut cancel = false;
                egui::Window::new("下载信息")
                    .open(&mut keep_open)
                    .resizable(false)
                    .default_width(540.0)
                    .show(ctx, |ui| {
                        card(&theme).show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(short_url(&pending_url, 72))
                                    .small()
                                    .color(theme.muted),
                            );
                            ui.separator();
                            for line in &detail_lines {
                                ui.label(line);
                            }
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label("文件名");
                                ui.text_edit_singleline(&mut file_name);
                            });
                            ui.horizontal(|ui| {
                                ui.label("保存目录");
                                ui.text_edit_singleline(&mut directory);
                            });
                            egui::ComboBox::from_label("分类")
                                .selected_text(&category)
                                .show_ui(ui, |ui| {
                                    for item in [
                                        "所有下载 (All Downloads)",
                                        "未完成 (Unfinished)",
                                        "已完成 (Finished)",
                                        "视频 (Video)",
                                        "音乐 (Music)",
                                        "压缩包 (Compressed)",
                                        "文档 (Documents)",
                                        "程序 (Programs)",
                                    ] {
                                        ui.selectable_value(&mut category, item.to_string(), item);
                                    }
                                });
                            egui::ComboBox::from_label("队列")
                                .selected_text(&queue_id)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut queue_id, "main".to_string(), "main");
                                    ui.selectable_value(&mut queue_id, "sync".to_string(), "sync");
                                });
                            ui.checkbox(&mut start_now, "立即下载");
                            if !error.is_empty() {
                                ui.colored_label(theme.danger, &error);
                            }
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if primary_button(ui, &theme, "确定", true) {
                                    submit = true;
                                }
                                if toolbar_button(ui, &theme, "取消", true) {
                                    cancel = true;
                                }
                            });
                        });
                    });
                self.pending_file_name = file_name;
                self.pending_directory = directory;
                self.pending_category = category;
                self.pending_queue_id = queue_id;
                self.pending_start_now = start_now;
                self.dialog_error = if error.is_empty() { None } else { Some(error) };
                if submit {
                    if self.confirm_pending_download() {
                        keep_open = false;
                    } else {
                        next_dialog = Some(UiDialog::DownloadInfo);
                    }
                } else if cancel {
                    keep_open = false;
                    self.dialog_error = None;
                    self.status_message = "已取消下载信息确认".to_string();
                }
            }
            UiDialog::Options => {
                let (mut close_to_tray, mut download_dir) = {
                    let core = self.core();
                    (core.settings.close_to_tray, core.effective_download_dir())
                };
                let mut dark = self.dark_mode;
                let mut close = false;
                egui::Window::new("选项")
                    .open(&mut keep_open)
                    .resizable(false)
                    .default_width(480.0)
                    .show(ctx, |ui| {
                        card(&theme).show(ui, |ui| {
                            section(ui, &theme, "常规");
                            ui.checkbox(&mut close_to_tray, "关闭窗口时最小化到托盘");
                            ui.checkbox(&mut dark, "深色主题（仅影响绘制，不影响下载）");
                            ui.horizontal(|ui| {
                                ui.label("默认下载目录");
                                ui.text_edit_singleline(&mut download_dir);
                            });
                            ui.label(
                                egui::RichText::new("其它配置页未接入本期命令总线，详见 docs/CLI.md")
                                    .color(theme.muted)
                                    .small(),
                            );
                            ui.add_space(6.0);
                            if primary_button(ui, &theme, "关闭", true) {
                                close = true;
                            }
                        });
                    });
                let _ = self.core().set_setting(
                    "close_to_tray",
                    if close_to_tray { "true" } else { "false" },
                );
                let _ = self.core().set_setting("download_dir", &download_dir);
                self.dark_mode = dark;
                if close {
                    keep_open = false;
                }
            }
            UiDialog::QueueScheduler => {
                let queue_status = if self.core().queue_running {
                    "运行中"
                } else {
                    "已停止"
                };
                let rows: Vec<String> = self
                    .core()
                    .coordinator
                    .tasks
                    .values()
                    .map(|t| format!("{} | {:?} | {}", t.task_id, t.state, t.queue_id))
                    .collect();
                let mut start = false;
                let mut stop = false;
                egui::Window::new("计划任务 / 队列")
                    .open(&mut keep_open)
                    .default_width(520.0)
                    .show(ctx, |ui| {
                        card(&theme).show(ui, |ui| {
                            section(ui, &theme, "队列");
                            ui.label(format!("当前状态: {}", queue_status));
                            ui.horizontal(|ui| {
                                if toolbar_button(ui, &theme, "开始", true) {
                                    start = true;
                                }
                                if toolbar_button(ui, &theme, "停止", true) {
                                    stop = true;
                                }
                            });
                            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                                for row in rows {
                                    ui.label(row);
                                }
                            });
                        });
                    });
                if start {
                    self.apply_action(AppAction::StartQueue);
                }
                if stop {
                    self.apply_action(AppAction::StopQueue);
                }
            }
            UiDialog::SiteGrabber => {
                let mut close = false;
                egui::Window::new("站点抓取")
                    .open(&mut keep_open)
                    .resizable(false)
                    .default_width(440.0)
                    .show(ctx, |ui| {
                        card(&theme).show(ui, |ui| {
                            ui.label("站点抓取尚未接入本期命令总线，暂不可用。");
                            if toolbar_button(ui, &theme, "返回", true) {
                                close = true;
                            }
                        });
                    });
                if close {
                    keep_open = false;
                }
            }
            UiDialog::TaskLog => {
                let logs = self.core().log_lines.clone();
                let mut clear = false;
                let mut close = false;
                egui::Window::new("任务日志")
                    .open(&mut keep_open)
                    .default_width(720.0)
                    .default_height(420.0)
                    .show(ctx, |ui| {
                        card(&theme).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if toolbar_button(ui, &theme, "清空", true) {
                                    clear = true;
                                }
                                if toolbar_button(ui, &theme, "关闭", true) {
                                    close = true;
                                }
                            });
                            ui.separator();
                            egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                                if logs.is_empty() {
                                    ui.label("暂无日志");
                                }
                                for line in &logs {
                                    let color = match line.level {
                                        crate::core::LogLevel::Error => theme.danger,
                                        crate::core::LogLevel::Progress => theme.muted,
                                        crate::core::LogLevel::Info => theme.text,
                                    };
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "[{}] [{}] {}",
                                            line.time, line.task_id, line.message
                                        ))
                                        .color(color)
                                        .small(),
                                    );
                                }
                            });
                        });
                    });
                if clear {
                    self.apply_action(AppAction::ClearLog);
                }
                if close {
                    keep_open = false;
                }
            }
            UiDialog::About => {
                let mut close = false;
                egui::Window::new("关于 RustCatch")
                    .open(&mut keep_open)
                    .resizable(false)
                    .default_width(420.0)
                    .show(ctx, |ui| {
                        card(&theme).show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("RustCatch Download Manager")
                                    .font(heading_font(18.0))
                                    .color(theme.text),
                            );
                            ui.label("Rust + egui/eframe；CLI 用法见 docs/CLI.md。");
                            if primary_button(ui, &theme, "关闭", true) {
                                close = true;
                            }
                        });
                    });
                if close {
                    keep_open = false;
                }
            }
        }

        if let Some(next) = next_dialog {
            self.open_dialog = Some(next);
        } else if keep_open {
            self.open_dialog = Some(reopen);
        }
    }
}
