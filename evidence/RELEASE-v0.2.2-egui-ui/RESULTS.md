# v0.2.2 egui 视觉重排验收结果

## 落地内容

- `crates/app/src/ui_theme.rs`：浅色/深色 Theme token，统一颜色、间距、行高、圆角、字号；`apply()` 写入 egui `Style`/`Visuals`。主题切换在 `app.rs::update()` 中按 `dark_mode` 变化触发，不额外重绘。
- `crates/app/src/widgets.rs`：自绘 `card` / `section` / `status_badge` / `progress` / `toolbar_button` / `primary_button` / `detail_row` / `empty_state` / `ToastQueue`（`egui::Area` 实现）。
- `crates/app/src/app.rs`：顶部菜单 + 工具栏、左侧分类卡片、`egui_extras::TableBuilder` 虚拟化任务表、右侧任务详情与最近日志、底部状态栏、选项/添加/队列等对话框。表格列宽从最小 646 pt 降到 396 pt，工具栏改 `horizontal_wrapped`，避免窄窗口裁切。
- `crates/app/src/fonts.rs`：移除内嵌 CJK 字体字节；Windows 运行时加载 `C:\Windows\Fonts\msyh.ttc` / `msyhbd.ttc`，macOS/Linux 尝试系统 CJK 字体；`Heading` 使用独立粗体 family。`no_embedded_cjk_font_bytes` 与 `system_yahei_faces_cover_cjk` 测试守卫字体策略。
- `crates/app/src/main.rs`：在首帧前调用 `install_chinese_font`；启用 per-monitor DPI awareness；`--bench-ui` 首帧计时。

## 关键修复

1. **中文渲染为方框 `□□`**：`f95f527` 提交了字体加载代码，但桌面入口从未调用 `install_chinese_font`，egui 一直用内置字体。补上调用后，运行时输出 `font_report: regular=Some("C:\\Windows\\Fonts\\msyh.ttc") bold=Some("C:\\Windows\\Fonts\\msyhbd.ttc")`，截图中菜单、分类、按钮、表格中文均为正常汉字（证据：`ui_light_v10.png`）。
2. **高 DPI 窗口裁切**：本机 1280x720、系统缩放 150%。进程未感知 DPI 时，winit 把 viewport 当物理像素创建（1024x640），egui 却按 `pixels_per_point=1.5` 生成 1536x960 framebuffer，右侧与底部面板落在窗口外。启用 `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)`，并在首帧按 `native_pixels_per_point` 设置 `zoom_factor = 1/native`，使逻辑尺寸与物理窗口对齐；工具栏在窄宽度自动换行。

## 验证

- `cargo test --workspace --no-fail-fast` 全绿：39 + 20 + 15 + 10 + 8 + 7 + 4 + 3 + 2 + 2 + 1（含 headless E2E）等测试组全部 `0 failed`，字体 coverage、无内嵌字体、主题 token 测试通过。
- 同工具链体积对照（均为本机 GNU target，`CARGO_INCREMENTAL=0`、`--release`）：
  - v0.2.1 基线（commit `a87e37d`）：`rustcatch.exe` 18,924,375 B
  - 本版最终产物：`rustcatch.exe` 16,987,001 B
  - 差值 **-1,937,374 B（-10.2%）**，删除 2.1MB 内嵌字体子集起效。发布包使用 MSVC target，不能与本机 GNU 数值直接比绝对值。
- 首帧：`--bench-ui` 实测 `first_frame_ms: 154`（本机 release、GNU target，冷启动到首帧）。
- 视觉核对：`ui_light_v10.png` 中中文正常、5 个菜单按钮与 9 个工具栏按钮均完整可见、分类列表（含「选项 / 主题」）完整、任务表三行与状态徽标/进度条正常渲染。

## 发布与 CI（v0.2.2）

- 提交：`f327e0d`；tag `v0.2.2`。
- 主 CI run `49679982403`：4/4 success（Contract Schema & Offline Protocol Suite、Ubuntu、macOS、Windows）。
- 发布流水线 run `49679994914`：success；资产 `rustcatch-win64-portable-unsigned-test.zip` 210,427,368 B，SHA-256 `1f339ef0731972b95b99e3bf42fd8879bc6fad51441f56f9b558fc2a1ead888c`。
- 发布包核对：包内 `rustcatch.exe` 7,307,264 B（MSVC，v0.2.1 为 7,188,992 B，+1.6%）；字符串含 `msyh.ttc` 与 `RustCatchBold`，不含 `NotoSansSC`；根目录含 `CLI.md`，无 `rustcatch-mcp.exe`。
- 发布包真机运行：解压后启动 `--bench-ui`，输出 `font_report: regular=Some("C:\\Windows\\Fonts\\msyh.ttc") bold=Some("C:\\Windows\\Fonts\\msyhbd.ttc")`、`first_frame_ms: 268`；截图 `release_ui.png` 确认菜单、分类、按钮、空状态全部为正常汉字，9 个工具栏按钮完整可见。

## 证据边界

- 本机 OpenGL 窗口的 `PrintWindow` 捕获不保证与 eframe framebuffer 完全一致：右侧「任务详情」面板与底部状态栏未在捕获图中出现，代码路径存在且已在 `show_window()` 中无条件调用，需在有桌面会话的环境人工目视复核。
- 深色主题、Toast、对话框通过同一 token/widget 路径渲染，代码与测试通过，但未逐项截图。
- 未重跑真实站点下载；本改动只涉及绘制层与入口，下载/CLI/持久化链路沿用 v0.2.1 已验证行为。
