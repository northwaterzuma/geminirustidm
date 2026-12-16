# v0.2.3 图标 / 面板 / 日志 / 打开文件夹验收

## 用户诉求与落地

1. **换图标**：`video_downloader_icons_v3.zip`（蓝紫渐变双箭头）已替换 `assets/icons/`（app.ico / icns / 24/64/256/512/1024 PNG）与 `extension/icon-16/32/48/128.png`。桌面窗口标题栏截图确认新图标生效。
2. **面板拖不过来 / 显示不全**：左右 `SidePanel` 原用 `exact_width`（min=max 锁死，无法拖动）。改为 `resizable(true)` + `default/min/max_width`：左 156/120/280，右 228/180/380。
3. **窗口太大**：`with_inner_size` 1024×640 → 900×560，`with_min_inner_size` 720×420 → 680×400。实测窗口外框 915×597。
4. **谷歌地址下载失败 / 研判日志**：新增追加式 `<state_dir>/rustcatch.log`，每行 JSON（`time/level/task_id/message`）；yt-dlp 原始 stdout/stderr 与错误分类全部落盘，跨重启可查。CLI.md 同步说明。
5. **下载完成打开文件夹**：右键菜单新增「打开所在文件夹」；任务行双击也触发。Windows `explorer /select,<成品>`，macOS `open -R`，Linux `xdg-open` 目录；无成品时打开任务输出目录。
6. **yt-dlp JS runtime 路径**：`--js-runtimes deno:<path>` 改为绝对路径，避免 yt-dlp 静默判定「No supported JavaScript runtime」。

## 验证

- `cargo test --workspace --no-fail-fast` 全绿，新增 `push_log_appends_json_line_to_disk` 通过。
- 本地构建 headless 实例提交 YouTube 地址，`rustcatch.log` 完整记录失败链：任务提交 → worker 启动 → 组件闸门拒绝（本地未解析 COMPONENT_LOCK）→ 错误码，验证研判可用。
- 发布包 yt-dlp（2026.12.12）实测 YouTube `dQw4w9WgXcQ`：带 Windows 原生绝对路径 `--js-runtimes deno:C:\...\deno.exe` 后，「No supported JavaScript runtime」警告消失，deno 被识别；但玩家 API 仍 `HTTP Error 403`，只剩 storyboard 格式。
- 新 GUI 截图 `ui_v023.png`：窗口 915×597，新图标、中文、9 个工具栏按钮、分类栏、任务区均正常。

## 证据边界

- YouTube 403 是站点侧反爬，未承诺本版能下载；本版交付的是可研判日志 + 正确的 deno 路径。用户可查看 `%LOCALAPPDATA%\RustCatch\state\rustcatch.log` 定位具体失败点。
- 「打开所在文件夹」通过代码路径与跨平台实现验证，未做 GUI 自动点击（explorer 属外部进程）；路径含逗号时拒绝选中并提示。
- 面板可拖动基于 egui `resizable` API 与 width_range 设置，未做人工拖拽录制；本机 `PrintWindow` 对右侧/底部面板捕获不完整，齐哥已目视确认实际存在。

## CI 与发布（v0.2.3）

- 提交 `58de48d`，tag `v0.2.3`。CI run `49688433399` 4/4 success；Release run `49688458358` success。
- zip `rustcatch-win64-portable-unsigned-test.zip` 210,404,874 B，SHA-256 `a81056a9227b9e08623ea1d9fb5543293f49c71bfa69991cc849e4dc1485741b`。
- 包内核对：扩展图标与新 v3 文件字节数一致（16=805 / 32=2407 / 48=4462 / 128=23534）；`rustcatch.exe` 7,304,192 B；`COMPONENT_LOCK.status=resolved_verified`。
- 发布包真机截图 `rel_ui.png`：窗口 915×597，标题栏新图标为蓝紫渐变双箭头，中文与 9 个工具栏按钮正常。

## 真实 Shorts 地址实测（2026-12-16）

- 地址：`https://www.youtube.com/shorts/110LKKEXajs?feature=share`（齐哥提供）。
- 环境：v0.2.3 发布包 headless，`COMPONENT_LOCK.status=resolved_verified`，输出到 `C:/Users/admin/rc-test/shorts-test/out`。
- **接收成功**：`add --url ... --human` 返回 `ok task_id=task-1`、`started=true`、`source_kind=page_url`，URL 原样（含 `?feature=share`）落进任务记录。
- **下载失败**：`wait task-1` 终态 `Failed`、`error_code=AuthRejected`、`bytes_received=0`、`artifact_paths=[]`，输出目录空。
- 失败链（全部落盘 `rustcatch.log`）：组件校验通过 → yt-dlp 启动 → 解析 Shorts URL → `Downloading tv samsung player API JSON` / `visionos player API JSON` → `HTTP Error 403: Forbidden` → `Requested format is not available`。
- 对照实验：同一发布包 yt-dlp 直跑 `--js-runtimes deno:<绝对路径> --list-formats`，同样只有 `sb0/sb1/sb2` storyboard 图片格式，无音视频格式。确认是 YouTube 对本机出口 IP 的 403 反爬，不是程序或参数问题。
- 结论：程序链路（接收、任务创建、组件校验、受控调用、日志、错误分类）全部正常；YouTube 视频流因站点侧 403 拿不到。需要浏览器 Cookie / PO token 或换可用出口才可能下载，本版不承诺。

## 更正：Shorts 403 根因（2026-12-16）

先前「出口 IP 被限」的判断错误，实测推翻：

- 当前 shell 继承 `HTTP_PROXY=http://127.0.0.1:63773`（WorkBuddy 内部注入），用户浏览器走 `127.0.0.1:7897`（clash-verge）。两者出口不同，但把 yt-dlp 显式指向 `7897` 后仍 `HTTP 403`，只剩 sb0/sb1/sb2 storyboard。代理不是根因。
- 逐个切 `player_client=web / mweb / tv_embedded / android`：web 无 403 但仍只有 storyboard；其余三种全部 403。浏览器同款 web 客户端也拿不到视频流。
- `--cookies-from-browser edge/chrome` 失败：`Could not copy Chrome cookie database`（浏览器运行中锁库，且 Chrome 新版加密）。
- 结论：浏览器已登录网页能播，靠的是浏览器内的会话凭证 + JS 挑战/PO token；yt-dlp 拿不到这套东西就不是「同一身份」。这不是程序 bug，也不是本机出口 IP 单独被封，是 yt-dlp 与 YouTube 当前的对抗状态。要突破必须提供导出的 Netscape 格式 Cookie 文件（浏览器扩展导出），并确认该浏览器里 Shorts 能正常播放。
