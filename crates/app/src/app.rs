//! eframe bindings. The UI thread only paints snapshots and forwards user actions
//! to `AppCore`; all background work happens in `AppService`.

use crate::core::{LogLevel, task_matches_category};
use crate::ui::{
    AppAction, RustCatchDesktopApp, UiDialog, compute_toolbar_states,
};
use mdm_ipc::TaskSnapshot;
use std::sync::atomic::Ordering;
use std::time::Duration;

impl eframe::App for RustCatchDesktopApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.pending_hide {
            self.pending_hide = false;
            // eframe reveals the viewport after its first frame; re-hide it here.
            self.hide_window(ctx);
        }
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if close_requested {
            if crate::core::lock_core(&self.core).settings.close_to_tray {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.hide_window(ctx);
            } else {
                crate::core::lock_core(&self.core).shutdown_requested = true;
                if let Some(service) = &self.service {
                    service.request_shutdown();
                }
            }
        }
        let shutdown = crate::core::lock_core(&self.core).shutdown_requested
            || self
                .service
                .as_ref()
                .map(|s| s.is_shutdown_requested())
                .unwrap_or(false);
        if shutdown {
            self.flush_and_close(ctx);
            return;
        }

        // Hidden windows do no painting at all: the service keeps downloading
        // and wakes only to process a show/shutdown request.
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

        let (rows, any_running, task_count, log_count, queue_running) = {
            let core = crate::core::lock_core(&self.core);
            let rows: Vec<(String, TaskSnapshot)> = core
                .coordinator
                .tasks
                .values()
                .filter(|task| task_matches_category(task, &self.selected_category))
                .map(|task| (task.task_id.clone(), task.to_snapshot()))
                .collect();
            let any_running = core.coordinator.tasks.values().any(|task| {
                matches!(
                    task.state,
                    mdm_ipc::TaskState::Running
                        | mdm_ipc::TaskState::Resolving
                        | mdm_ipc::TaskState::Finishing
                )
            });
            (
                rows,
                any_running,
                core.coordinator.tasks.len(),
                core.log_lines.len(),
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

        egui::TopBottomPanel::top("idm_menu_and_toolbar").show(ctx, |ui| {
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
                    if ui.button("打开下载信息").clicked() {
                        action = Some(AppAction::OpenDownloadInfo);
                    }
                    ui.separator();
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
                ui.label(format!("队列: {}", if queue_running { "运行中" } else { "已停止" }));
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.add_url_input)
                        .desired_width(280.0)
                        .hint_text("输入下载直链或视频页面地址"),
                );
                if ui.add_enabled(toolbar.can_add, egui::Button::new("添加地址 (Add URL)")).clicked() {
                    let typed = self.add_url_input.trim().to_string();
                    action = Some(if typed.is_empty() {
                        AppAction::OpenAddUrl
                    } else {
                        AppAction::PrepareAddUrl(typed)
                    });
                }
                if ui.add_enabled(toolbar.can_resume, egui::Button::new("恢复 (Resume)")).clicked() {
                    action = Some(AppAction::ResumeSelected);
                }
                if ui.add_enabled(toolbar.can_stop, egui::Button::new("停止 (Stop)")).clicked() {
                    action = Some(AppAction::StopSelected);
                }
                if ui.add_enabled(toolbar.can_delete_record, egui::Button::new("删除记录 (Delete)")).clicked() {
                    action = Some(AppAction::RemoveSelected);
                }
                ui.separator();
                if ui.add_enabled(toolbar.can_start_queue, egui::Button::new("开始队列")).clicked() {
                    action = Some(AppAction::StartQueue);
                }
                if ui.add_enabled(toolbar.can_stop_queue, egui::Button::new("停止队列")).clicked() {
                    action = Some(AppAction::StopQueue);
                }
                if ui.add_enabled(toolbar.can_open_grabber, egui::Button::new("站点抓取")).clicked() {
                    action = Some(AppAction::OpenGrabber);
                }
                if ui.button("日志").clicked() {
                    action = Some(AppAction::OpenTaskLog);
                }
            });
        });

        egui::SidePanel::left("idm_category_tree")
            .exact_width(180.0)
            .show(ctx, |ui| {
                ui.heading("分类 (Categories)");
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
                        .filter(|task| task_matches_category(task, category))
                        .count();
                    let label = format!("{} ({})", category, count);
                    if ui.selectable_label(self.selected_category == category, label).clicked() {
                        action = Some(AppAction::SelectCategory(category.to_string()));
                    }
                }
            });

        egui::TopBottomPanel::bottom("idm_status_bar")
            .exact_height(24.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(&self.status_message);
                    ui.separator();
                    ui.label(format!("任务总数: {}", task_count));
                    ui.separator();
                    ui.label(format!("日志: {} 行（CLI: rustcatch-cli logs tail）", log_count));
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("任务列表 (紧凑视图 24px 行高)");
            ui.label("提示：单击选中，Ctrl/Shift 多选；右键打开任务菜单");
            ui.label(format!(
                "当前分类: {} | 显示 {} / {} 个任务",
                self.selected_category,
                rows.len(),
                task_count
            ));
            egui::ScrollArea::vertical().show(ui, |ui| {
                if rows.is_empty() {
                    ui.label("该分类下暂无任务。");
                }
                for (task_id, snap) in rows {
                    let is_selected = self.selected_task_ids.contains(&task_id);
                    let response = ui.selectable_label(
                        is_selected,
                        format!(
                            "{} | {:?} | {} B | {}",
                            snap.display_name, snap.state, snap.bytes_received.0, snap.source_display
                        ),
                    );
                    if response.clicked() {
                        let modifiers = ui.input(|input| input.modifiers);
                        if modifiers.ctrl || modifiers.shift {
                            if let Some(pos) = self.selected_task_ids.iter().position(|id| id == &task_id) {
                                self.selected_task_ids.remove(pos);
                            } else {
                                self.selected_task_ids.push(task_id.clone());
                            }
                        } else {
                            self.selected_task_ids = vec![task_id.clone()];
                        }
                    }
                    response.context_menu(|ui| {
                        if ui.button("恢复").clicked() {
                            action = Some(AppAction::ResumeSelected);
                        }
                        if ui.button("停止").clicked() {
                            action = Some(AppAction::StopSelected);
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
                }
            });
        });

        if let Some(action) = action {
            self.apply_action(action);
        }
        self.show_dialogs(ctx);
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
            crate::core::lock_core(&self.core).shutdown_now();
        }
        // Give the bridge reply writer a moment before the process exits.
        std::thread::sleep(Duration::from_millis(80));
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn show_dialogs(&mut self, ctx: &egui::Context) {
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
                egui::Window::new("添加地址 (Add URL)")
                    .open(&mut keep_open)
                    .resizable(false)
                    .default_width(560.0)
                    .show(ctx, |ui| {
                        ui.label("输入 HTTP/HTTPS 直链或视频页面地址（支持 YouTube watch / shorts / youtu.be）");
                        ui.text_edit_singleline(&mut url);
                        if !error.is_empty() {
                            ui.colored_label(egui::Color32::from_rgb(200, 40, 40), &error);
                        }
                        if !self.add_url_history.is_empty() {
                            ui.separator();
                            ui.label("历史地址：");
                            for item in self.add_url_history.iter().rev().take(5) {
                                ui.label(item);
                            }
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("下一步 (Next)").clicked() {
                                submit = true;
                            }
                            if ui.button("取消").clicked() {
                                cancel = true;
                            }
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
                let pending_error = self.dialog_error.clone().unwrap_or_default();
                let mut file_name = self.pending_file_name.clone();
                let mut directory = self.pending_directory.clone();
                let mut category = self.pending_category.clone();
                let mut queue_id = self.pending_queue_id.clone();
                let mut start_now = self.pending_start_now;
                let detail_lines = self
                    .pending_task_id
                    .as_ref()
                    .and_then(|id| crate::core::lock_core(&self.core).coordinator.tasks.get(id).cloned())
                    .map(|task| {
                        vec![
                            format!("任务 ID: {}", task.task_id),
                            format!("状态: {:?} / 阶段: {:?}", task.state, task.phase),
                            format!("已接收字节: {} B", task.bytes_received),
                            format!("attempt: {}", task.attempt_id.clone().unwrap_or_else(|| "无".into())),
                            format!("错误码: {}", task.error_code.clone().unwrap_or_else(|| "无".into())),
                            format!("原因: {}", task.reason.clone().unwrap_or_else(|| "无".into())),
                        ]
                    })
                    .unwrap_or_else(|| vec!["任务尚未创建；点击“确定”后会显示实时状态。".to_string()]);
                let categories = [
                    "所有下载 (All Downloads)",
                    "未完成 (Unfinished)",
                    "已完成 (Finished)",
                    "视频 (Video)",
                    "音乐 (Music)",
                    "压缩包 (Compressed)",
                    "文档 (Documents)",
                    "程序 (Programs)",
                ];
                let mut submit = false;
                let mut cancel = false;
                egui::Window::new("下载信息 (Download Info)")
                    .open(&mut keep_open)
                    .resizable(false)
                    .default_width(560.0)
                    .show(ctx, |ui| {
                        ui.label("地址");
                        ui.label(&pending_url);
                        ui.separator();
                        ui.label("当前状态");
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
                        egui::ComboBox::from_label("分类").selected_text(&category).show_ui(ui, |ui| {
                            for item in categories {
                                ui.selectable_value(&mut category, item.to_string(), item);
                            }
                        });
                        egui::ComboBox::from_label("队列").selected_text(&queue_id).show_ui(ui, |ui| {
                            ui.selectable_value(&mut queue_id, "main".to_string(), "main");
                            ui.selectable_value(&mut queue_id, "sync".to_string(), "sync");
                        });
                        ui.checkbox(&mut start_now, "立即下载");
                        if !pending_error.is_empty() {
                            ui.colored_label(egui::Color32::from_rgb(200, 40, 40), &pending_error);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("确定 (OK)").clicked() {
                                submit = true;
                            }
                            if ui.button("取消").clicked() {
                                cancel = true;
                            }
                        });
                    });
                self.pending_file_name = file_name;
                self.pending_directory = directory;
                self.pending_category = category;
                self.pending_queue_id = queue_id;
                self.pending_start_now = start_now;
                self.dialog_error = if pending_error.is_empty() { None } else { Some(pending_error) };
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
                    let core = crate::core::lock_core(&self.core);
                    (core.settings.close_to_tray, core.effective_download_dir())
                };
                let mut close = false;
                egui::Window::new("选项 (Options)")
                    .open(&mut keep_open)
                    .resizable(false)
                    .default_width(460.0)
                    .show(ctx, |ui| {
                        ui.checkbox(&mut close_to_tray, "关闭窗口时最小化到托盘");
                        ui.horizontal(|ui| {
                            ui.label("默认下载目录");
                            ui.text_edit_singleline(&mut download_dir);
                        });
                        ui.label("其它配置页：本期 CLI 仅暴露 download_dir / close_to_tray，详见 docs/CLI.md");
                        if ui.button("关闭").clicked() {
                            close = true;
                        }
                    });
                let _ = crate::core::lock_core(&self.core).set_setting("close_to_tray", if close_to_tray { "true" } else { "false" });
                let _ = crate::core::lock_core(&self.core).set_setting("download_dir", &download_dir);
                if close {
                    keep_open = false;
                }
            }
            UiDialog::QueueScheduler => {
                let queue_status = if crate::core::lock_core(&self.core).queue_running { "运行中" } else { "已停止" };
                let task_rows: Vec<String> = self
                    .core()
                    .coordinator
                    .tasks
                    .values()
                    .map(|task| {
                        format!(
                            "{} | {:?} | {}",
                            task.task_id,
                            task.state,
                            task.output.queue_id.clone().unwrap_or_else(|| "main".to_string())
                        )
                    })
                    .collect();
                let mut start = false;
                let mut stop = false;
                egui::Window::new("计划任务 / 队列")
                    .open(&mut keep_open)
                    .default_width(520.0)
                    .show(ctx, |ui| {
                        ui.label(format!("当前队列状态: {}", queue_status));
                        ui.horizontal(|ui| {
                            if ui.button("开始队列").clicked() {
                                start = true;
                            }
                            if ui.button("停止队列").clicked() {
                                stop = true;
                            }
                        });
                        ui.separator();
                        egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                            for row in task_rows {
                                ui.label(row);
                            }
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
                egui::Window::new("站点抓取 (Site Grabber)")
                    .open(&mut keep_open)
                    .resizable(false)
                    .default_width(460.0)
                    .show(ctx, |ui| {
                        ui.label("站点抓取向导：本期未接入命令总线，暂不可用。");
                        if ui.button("返回").clicked() {
                            close = true;
                        }
                    });
                if close {
                    keep_open = false;
                }
            }
            UiDialog::TaskLog => {
                let logs = crate::core::lock_core(&self.core).log_lines.clone();
                let mut clear = false;
                let mut close = false;
                egui::Window::new("任务日志 (Task Log)")
                    .open(&mut keep_open)
                    .default_width(720.0)
                    .default_height(420.0)
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            if ui.button("清空日志").clicked() {
                                clear = true;
                            }
                            if ui.button("关闭").clicked() {
                                close = true;
                            }
                        });
                        ui.separator();
                        egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                            if logs.is_empty() {
                                ui.label("暂无日志。创建任务或点击恢复后，这里会显示 worker 执行过程。");
                            }
                            for line in logs {
                                let color = match line.level {
                                    LogLevel::Info => egui::Color32::from_rgb(40, 90, 160),
                                    LogLevel::Progress => egui::Color32::from_rgb(60, 120, 60),
                                    LogLevel::Error => egui::Color32::from_rgb(190, 40, 40),
                                };
                                ui.colored_label(
                                    color,
                                    format!("[{}] [{:?}] [{}] {}", line.time, line.level, line.task_id, line.message),
                                );
                            }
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
                        ui.heading("RustCatch Download Manager");
                        ui.label("Rust + egui/eframe 下载管理器；CLI 用法见 docs/CLI.md。");
                        if ui.button("关闭").clicked() {
                            close = true;
                        }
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
