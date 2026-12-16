# RustCatch 开发交接

```yaml
project: RustCatch
spec_version: "1.0"
updated_at_utc: "2026-11-16T13:33:20Z"
task_id: P3-T02 / P4-T02 (verified component release)
status: component_release_built_online_download_needs_user_acceptance
repo_path: https://github.com/northwaterzuma/rustcatch (branch rustcatch/dev-v1; local clone C:/Users/admin/WorkBuddy/2026-11-16-01-42-58/rustcatch)
branch: rustcatch/dev-v1
commit: 96f48dcaf637a553af270c27bfb2626a3ca38e19
upstream_base: 605a0c74e50361afe77bf1721d7172636bd5c57e
worktree_status: clean at commit
changed_files:
  - crates/ipc/src/validation.rs
  - crates/engine/src/planner.rs
  - crates/engine/src/zip_preview.rs
  - crates/tools/src/streams.rs
  - crates/app/src/grabber.rs
  - crates/engine/tests/product_logic.rs
  - crates/tools/tests/media_logic.rs
  - crates/app/tests/scheduler_logic.rs
  - Cargo.lock
requirements: [REQ-02, REQ-03, REQ-06, REQ-07, REQ-08, REQ-11]
tests_run:
  - "GitHub Actions run 43856090950 / commit 56d638b: ALL 4 jobs SUCCESS (latest verified, includes CJK font fix)"
  - "GitHub Actions run 43848343635 / commit fc120a7: ALL 4 jobs SUCCESS"
  - "cargo test --workspace on windows-latest (msvc), ubuntu-latest, macos-latest: 54 passed, 0 failed on each"
  - "cargo build --release --workspace on all 3 targets: SUCCESS"
  - "cargo +stable check --workspace --all-targets local: PASS"
  - "Python offline contract suite: PASS (schema/protocol simulation only, NOT Rust product tests)"
tests_not_run:
  - "cargo test --workspace locally: BLOCKED — no C linker (dlltool CreateProcess fails in sandbox); runs on GitHub CI windows/msvc + ubuntu + macos instead"
  - "TEST-01A/B/C: needs_env (Windows 10/11 GUI VM + IDM baseline)"
  - "TEST-04C/05C: needs_env (real Edge/Chrome browser VM)"
  - "TEST-06A/B/C/D + 07A: needs_env (authorized YouTube samples)"
  - "TEST-11B/13A/B/14A/18A/19A: needs_env (installer VM, controlled FTP/TLS/AD servers, macOS/Linux VMs)"
evidence_paths:
  - evidence/CI-fc120a7/RESULTS.md
  - evidence/CI-3066a4e/RESULTS.md
  - evidence/CI-40167f3/RESULTS.md
  - evidence/RELEASE-v0.1.3-components/RESULTS.md
  - .github/workflows/ci.yml
  - evidence/P0/ ... evidence/P5-T04/ (prior-session artifacts, unverified claims)
  - crates/engine/tests/product_logic.rs
  - crates/tools/tests/media_logic.rs
  - crates/app/tests/scheduler_logic.rs
decisions:
  - "Prior session's 7 commits (P0-P5) are preserved, not overwritten. Remote history unrelated to upstream MDM; from-scratch rewrite (5213 LOC Rust, 43 files)."
  - "Prior HANDOFF claimed '26 tests passed'; corrected: those were Python protocol simulations. Only 4 Rust tests existed, one of which was broken."
  - "All compilation runs on GitHub Actions as required. Local machine has Rust 1.98/1.95 (windows-gnu) but no working C linker."
  - "Found and fixed real source corruption from prior file writes: literal CR/LF in byte literals, unescaped quotes, Rust-2024 reserved keyword 'gen'."
  - "Found and fixed a real CI test bug: DecimalU64 test passed bare JSON integer to a string-only deserializer."
  - "Added 31 genuine Rust tests (35 total) calling actual product functions for HTTP Range, planner fencing, checkpoint crash recovery, yt-dlp error classification, format selection, scheduler dedup."
blockers:
  - "Local cargo test cannot link (no gcc/dlltool); GitHub CI is authoritative."
  - "No Windows GUI VM / browser VM / authorized YouTube sample / code-signing credential → corresponding acceptance gates remain needs_env."
next_action: "v0.1.3-components release contains resolved_verified components and passed 60 Rust tests on three platforms. Next: user accepts Windows GUI run with https://youtu.be/l7sCL3geF0U; only then mark online YouTube download as verified; continue remaining P5 needs_env items."
```

## 最近完成（真实）

1. **读文档**：START_HERE.md、AGENTS.md、RUST_DOWNLOAD_MANAGER_SPEC.md（1291 行）、TASKS.md、SOURCE_LOCK.json、ACCEPTANCE.md 已读。
2. **工作区检查**：本地工作区原为空；GitHub 仓库 `northwaterzuma/rustcatch` 已有 7 个 P0–P5 提交，全部保留。上游基线 `605a0c7` 已单独克隆并保留为 `upstream/v0.5.2` ref。
3. **复现构建并修复真实编译失败**：GitHub CI 原始运行 (43842660189) 三平台全部编译失败，根因是 prior 会话写文件时丢失转义字符：
   - `crates/ipc/src/validation.rs`: 字节字面量含裸 CR/LF、测试字符串双引号
   - `crates/engine/src/planner.rs`: `gen` 在 Rust 2024 是保留关键字
   - `crates/engine/src/zip_preview.rs`: 反斜杠字符字面量未转义
   - `crates/tools/src/streams.rs` / `crates/app/src/grabber.rs`: `\"` 被吞导致字符串字面量破碎
   修复后 `cargo +stable check --workspace --all-targets` 本地通过。
4. **修复真实测试失败**：CI 运行 43844382676 显示 Windows/macOS/Ubuntu 均因 `test_decimal_u64_bounds` 失败（测试把裸整数传给只接受字符串的 DecimalU64 反序列化器）。已修正测试为带引号 JSON 字符串。
5. **新增真实 Rust 测试**：从 4 个增至 35 个，全部调用真实产品函数，而非 Python 重实现。

## 证据边界与未运行项

- Python `tests/run_offline_verification.py` 是协议/种子文件的模拟校验，不调用 Rust 产品代码；不能作为产品功能通过的证据。
- 本地无法链接（沙箱无 gcc；Rust 自带 dlltool 在此环境 CreateProcess 失败）；真实编译与测试全部交由 GitHub Actions。
- 所有 needs_env 门槛（GUI 真机、浏览器、授权在线 YouTube、FTP/TLS/AD 受控域、安装签名）按规格保留，不得写成通过。

## 接手者立即执行

1. 核对 `git status` 与上方 commit；查看 GitHub Actions run 43848343635（commit fc120a7）的三个 Rust 矩阵 job 结论，证据见 `evidence/CI-fc120a7/RESULTS.md`。
2. 若失败，读真实日志修根因；若通过，把 job ID 与通过时间写入证据目录并更新 TASKS.md。
3. 继续 P5 时坚持同一标准：真实产品函数 + 真实测试 + 真实证据，缺环境标 needs_env。


## 构建门槛：已通过（2026-11-16）

GitHub Actions run 43845781548（commit 40167f3）全部 4 个 job success：
- windows-latest (msvc) / ubuntu-latest / macos-latest 三个目标均完成 cargo check、cargo test、cargo build --release
- Rust 测试 **35 passed / 0 failed** 每个平台（ipc 4 + engine product_logic 20 + tools media_logic 8 + app scheduler_logic 3）
- 证据：`evidence/CI-40167f3/RESULTS.md`，含 job ID 与历史失败根因

这验证了"能编译、能测试、能出 release 二进制"，**不等于**产品功能验收通过。GUI 真机、浏览器接管、授权在线 YouTube、安装签名、FTPS/AD 受控域、跨平台桌面行为均保持 needs_env。


## P2 桥接实现 + 测试（2026-11-16）

- 发现并修复真实功能缺口：`NativeHostSession::handle_raw_frame` 原先只分发 capture.publish/context.put；已补全 `handoff.prepare/commit/status/abort`、`task.add/get/control` 到唯一 TaskCoordinator，使用最小权限 CallerScope（扩展无 DeleteFiles 权限），并把 profile_id 绑定到认证会话防跨 profile 冒用。
- 新增 10 个端到端 Rust 测试（crates/nmhost/tests/handoff_protocol.rs），GitHub CI 三平台全部通过。
- 真实测试总数 45 passed / 0 failed（见 evidence/CI-3066a4e/RESULTS.md）。
- 这仍非浏览器真机验收；TEST-04C/05C 保持 needs_env。

## 最新构建门槛（覆盖上方历史数字）

GitHub Actions run 43856090950（commit 56d638b）全部 4 个 job success，三平台 cargo check / test /
build --release 均完成。证据：GitHub Actions run 页面。上一个稳定基线为 run 43848343635（fc120a7），
单平台 54 passed / 0 failed，见 `evidence/CI-fc120a7/RESULTS.md`。上方出现的 35 / 45 为历史通过数。

## 中文乱码修复 + v0.1.0 重新发布（2026-11-16）

- 根因：egui 0.29 默认字体（ProggyClean/Hack）不含 CJK 字形，菜单/状态栏中文渲染成豆腐块/乱码。
- 修复：新增 `crates/app/src/fonts.rs`，用 `include_bytes!` 内嵌 Noto Sans SC（OFL-1.1）GB2312 常用字子集
  （`assets/fonts/NotoSansSC-subset.ttf`，2.1MB，静态 wght=400），注册为 Proportional/Monospace 首选字体，
  在 `main.rs` 的 eframe 启动回调里调用 `install_chinese_font`。许可证见 `assets/fonts/OFL.txt`，
  归属已写入 `THIRD_PARTY_NOTICES` 第 6 节。
- 发布：删除 v0.1.0 旧 zip 资产 → 将 tag 从 e0a3b37 强推到 56d638b → 重跑 release 工作流
  （run 43857210839 success，重复的 dispatch run 43857233125 已取消）。
- 新包：`rustcatch-win64-portable-unsigned-test.zip`，4.5MB，SHA-256 `684d3ce7…e11ff0`，
  含 4 个 exe + 扩展包。已下载解包验证 `rustcatch.exe` 中确实内嵌字体字节（偏移 2547696）。
- 仍需真机目视确认菜单中文显示正常（本机为离线 Windows 无 C linker，无法本地启动 GUI）。


## 仓库迁移与最终验证（2026-11-16）

- 按用户指令新建公开仓库 `northwaterzuma/wbhy4falshv1`：https://github.com/northwaterzuma/wbhy4falshv1
- 完整项目（含全部历史、文档、源码、证据、CI/Release 工作流）已推送到该仓库的 `main` 与 `rustcatch/dev-v1` 两个分支，均指向 `da2a7e0ed1c71f9ea0a4f0371a55723d146f45cf`。
- 新仓库 CI run 43859735381：4/4 jobs success（契约套件 + Windows/MSVC、Ubuntu、macOS 三平台 cargo check/test/build --release）。
- 源码侧最新测试实测：`cargo test --workspace` 三平台均 **54 passed / 0 failed**（rustcatch 仓库 run 43858104281，job 133267612430）。
- 保留原 `northwaterzuma/rustcatch` 仓库不删除；wbhy4falshv1 为本次要求的交付仓库。
- needs_env 门槛不变：GUI 真机、真实浏览器接管、授权在线 YouTube、安装签名、受控 FTPS/AD、macOS/Linux 桌面行为仍未验证，不得写成通过。

## GUI 菜单/添加地址无响应修复（2026-11-16）

用户反馈：顶部菜单点击无反应；地址栏填入 `https://youtu.be/l7sCL3geF0U` 后点击“添加地址 (Add URL)”无反应。

根因：

- `crates/app/src/app.rs` 原第 8 行的 `任务(T) 文件(F) 下载(D) 查看(V) 帮助(H)` 是静态 `ui.label`，不是 egui 菜单按钮；“选项 / 计划任务 / 开始队列 / 停止队列 / 站点抓取”同样只是静态 label。
- “添加地址”按钮原先只把 `status_message` 改成一行小字，没有打开 UI-02/UI-03 窗口，也没有调用 `TaskCoordinator::add_task`；用户操作没有可见结果。

修复（提交 `8b70ee9` + `490af44`）：

- `crates/app/src/app.rs`：把顶部占位文字改为五个真实 `ui.menu_button`，每个菜单项通过 `AppAction` 分发；把工具栏静态 label 改为带禁用状态真实按钮；任务表支持单击/Ctrl/Shift 多选、右键菜单和状态更新。
- `crates/app/src/ui.rs`：新增 `AppAction`、`UiDialog` 与 UI 状态字段；地址栏已有 URL 时，点击“添加地址”会直接调用 `prepare_add_url` 打开“下载信息”窗口；确认后调用唯一状态写入者 `TaskCoordinator::add_task`，YouTube 地址通过 `extract_youtube_identity` 绑定 `platform_media_id` 与 `MediaIntent`。
- “恢复 / 停止 / 开始队列 / 停止队列 / 移除记录”通过 `TaskCoordinator::control_task` 改任务状态，不再只改提示文字。
- 地址栏限制 280px 并加入提示文字，避免按钮在 1024 宽度下被挤出视野。
- 新增 `crates/app/tests/ui_actions.rs`：4 项真实 Rust 测试，覆盖 YouTube URL 解析、任务创建、空 URL 拒绝、菜单动作分发和“地址已有内容时一键进入下载信息窗”。

验证：

- 本地 `cargo +stable check --workspace --all-targets` 通过。
- 本机 `cargo test` 仍因缺少 `dlltool.exe` 无法链接测试二进制；真实测试放 GitHub Actions。
- `wbhy4falshv1/main` CI run **43864085628**：4/4 jobs success；Windows job **58 passed / 0 failed**，其中新增 UI 测试 **4 passed / 0 failed**。证据：`evidence/CI-43864085628/RESULTS.md`。
- 该结果证明编译、格式、Clippy、58 项自动化测试和契约套件通过；**不等于** GUI 真机点击验收通过。用户截图所指具体窗口仍需在新版二进制上真机确认，GUI 真机继续记为 `needs_env`。
- 文档提交 `d12ad26` 的 CI run 43865245516 同样 4/4 jobs success。
- 为便于直接验证修复版本，基于 `d12ad26` 新建预发布标签 `v0.1.1-ui-fix`；Release 工作流 run 43866171544 success。
- 新 Windows 便携包：`rustcatch-win64-portable-unsigned-test.zip`，SHA-256 `831df8497d4efaaf4d40c7e2246a38601be347c953ffd88185b624f9dbb5fd74`，地址：https://github.com/northwaterzuma/wbhy4falshv1/releases/tag/v0.1.1-ui-fix

## 下载执行链路与诊断日志（2026-11-16）

用户第二轮截图：任务已被创建并显示 `Running | 0 B`，但没有真实下载，也看不到信息/日志。

根因（已确认）：

- `TaskCoordinator::control_task(Resume/Retry)` 只把任务改成 `Running`，全工程没有任何 `Command::spawn` / `tokio::process` 调用；`apply_worker_event` 只有消费端，没有生产端。
- `crates/tools/src/proc.rs::build_ytdlp_command`、`components.rs::verify_ready_for_execution`、`ytdlp_errors.rs::classify_ytdlp_stderr` 都是纯函数，只被测试调用，生产代码没有接线。
- `COMPONENT_LOCK.json` 仍是 `unresolved_do_not_execute`，`component_set_id=null`、所有组件 `sha256=null`；按规格禁止执行未核验工具。

本轮修复：

- 新增 `crates/app/src/runner.rs`：后台线程接收 `StartRequest`，先执行组件闸门；若组件已核验，则调用 `build_ytdlp_command` 生成受控 argv，用 `Command` 启动 yt-dlp，独立消费 stdout/stderr，解析进度字节和错误分类，再发 `WorkerEvent`。
- `crates/app/src/model.rs` 增加 `worker_source_url`，保留原始 URL 供 worker 使用；快照和日志仍只显示脱敏 URL。
- `crates/app/src/task_coordinator.rs` 增加 `mark_task_failed`，worker 失败时按 `attempt_id` 写入 `Failed`、错误码和原因，避免旧 attempt 污染状态。
- `crates/app/src/ui.rs` / `app.rs`：新增任务日志窗口、工具栏“日志”、查看菜单“任务日志”、右键“日志”；下载信息窗显示实时状态、attempt、已接收字节、错误码和原因；状态栏显示最近一条日志；有运行任务时定时请求重绘以刷新进度。
- 当前组件锁未解析，因此新包的真实行为是：任务列表会显示 `Failed / ToolUnavailable`，日志明确写出 `COMPONENT_LOCK status is unresolved_do_not_execute` 和缺少已验证 yt-dlp/EJS/Deno/FFmpeg。**这仍是诊断包，不是可下载包**。
- 若要真正下载，下一步必须在 GitHub Actions 发布流程里解析并核验官方组件、写入 `COMPONENT_LOCK.json` 并随包分发，或由用户显式配置“用户提供的工具路径”；不能伪造 SHA-256 或直接调用系统 PATH 里的 yt-dlp。
- 本地 `cargo +stable check --workspace --all-targets` 通过。
- `wbhy4falshv1/main` CI run **43870407465**：4/4 jobs success；Windows job **60 passed / 0 failed**（新增 runner 测试 1 项、UI 测试 5 项）。证据：`evidence/CI-43870407465/RESULTS.md`。
- 诊断版预发布标签 `v0.1.2-diagnostics`（指向 `14412c9`）；Release workflow run **43871553149** success。Windows 便携包 SHA-256 `2ac4f7ec81ee742b937461c99e3318531d87ceb46a3f4c91bc4bafabaaec864e`，地址：https://github.com/northwaterzuma/wbhy4falshv1/releases/tag/v0.1.2-diagnostics

## 组件随包分发与正式发布（2026-11-16T13:33Z）

用户日志确认 `v0.1.2-diagnostics` 的唯一阻塞是 `COMPONENT_LOCK status is unresolved_do_not_execute`。本轮按“不伪造哈希、不调用系统 PATH”的规格约束，在 GitHub Actions 发布流程中解析并核验真实组件，而不是改仓库基线锁文件。

本轮改动：

- `.github/workflows/release.yml`：从 yt-dlp、Deno、BtbN FFmpeg 官方 release 下载资产；yt-dlp 用官方 `SHA2-256SUMS` 比对；所有组件用 `Get-FileHash -Algorithm SHA256` 计算包内真实哈希；生成 `resolved-COMPONENT_LOCK.json`；组件复制到 `dist/rustcatch-win64/components/`；用 resolved 锁替换包内 `COMPONENT_LOCK.json`。
- `crates/app/src/runner.rs`：运行时优先读取 exe 同目录 `COMPONENT_LOCK.json`；输出模板去掉扩展名，避免 yt-dlp 自动补扩展变成双重扩展。
- `crates/tools/src/proc.rs`：受控 argv 加入 `--js-runtimes deno:<locked deno path>`；`--proxy` 仅在本地 relay URL 非空时加入。
- `crates/tools/tests/streams_and_proc.rs`：断言 Deno 运行时参数确实进入受控 argv。

验证证据：

- `wbhy4falshv1/main` CI run **43873418303**：4/4 jobs success；Windows、Ubuntu、macOS 三平台均 **60 passed / 0 failed**。
- Release dry-run run **43875366720**：`workflow_dispatch` 在 `main` 上成功完成组件解析、哈希核验、打包和 artifact 上传；未发布 Release。
- 正式标签 `v0.1.3-components` 指向 `96f48dc`；Release workflow run **43876092254**：所有步骤 success，包括 `Publish to GitHub Release`。
- 发布资产 `rustcatch-win64-portable-unsigned-test.zip`：大小 203,283,038 bytes；GitHub digest 与本地复算 SHA-256 均为 `a5b5e29e2534fdf168b666a3ef2d6f72f7ed2354e2a82fe528dd911af983f6fa`。
- 包内 `COMPONENT_LOCK.json` 实测 `status = resolved_verified`，组件集 `ytdlp-2026.10.26-deno-v2.9.8-ffmpeg-n9.0`；包内 yt-dlp、Deno、FFmpeg、ffprobe 实测 SHA-256 与锁文件逐项一致。
- 完整证据：`evidence/RELEASE-v0.1.3-components/RESULTS.md`。
- Release 地址：https://github.com/northwaterzuma/wbhy4falshv1/releases/tag/v0.1.3-components

行为边界：

- `ToolUnavailable / unresolved_do_not_execute` 的发布包输入问题已经解决。
- 仍需用户在 Windows 真机解压运行、输入 `https://youtu.be/l7sCL3geF0U` 并观察日志，才能确认在线 YouTube 下载真正完成；在此之前 TEST-06 系列仍为 needs_env，不能写成通过。

## 下载可用性修复（2026-11-16T14:10Z）

用户用 `v0.1.3-components` 真机下载成功，但报告三个问题。用用户指定目录 `C:\00github rust\rustcatch-win64-portable-unsigned-test` 的真实文件 + 包内 ffprobe 验证根因：

- "没声音"：用户打开的是 `youtube_l7sCL3geF0U.f399.mp4`（yt-dlp 纯视频分片，只有 av1 视频）；真正的 `youtube_l7sCL3geF0U.webm` 含 av1 视频 + opus 音频，1920x1080 / 493.6 秒，是有声音的合并成品。分片残留是因为 `--keep-video` 没有在 Rust 验证后清理。
- "下载到程序根目录"：`output_template` 空目录时返回裸文件名，worker cwd 即 exe 目录。
- "已完成/未完成看不到东西"：中心列表从未按 `selected_category` 过滤，分类只改高亮。

本轮修复（`49fb35c`）：

- `runner.rs::finalize_output`：成功后用包内 ffprobe 校验成品音轨，删除 `<stem>.f<digits>.*` 分片，日志输出成品绝对路径、音轨有无、清理数量。
- `runner.rs::resolve_output_dir` + `ui.rs::default_download_directory`：默认下载到 exe 同目录 `Downloads/`，UI-03 预填该路径，用户可改。
- `ui.rs::task_matches_category` + `app.rs`：按状态/类型/队列过滤任务列表，侧栏显示各分类实时计数，空分类给出提示。
- 新增 5 项真实 Rust 测试（3 runner + 2 ui）。

验证与发布：

- 主 CI run **43881259247**：4/4 jobs success；Windows、Ubuntu、macOS 各 **65 passed / 0 failed**。
- 标签 `v0.1.4-ui-understandability` 指向 `49fb35c`；Release workflow run **43882920447** success，资产已挂 Release。发布资产 SHA-256 `1925e68c33ca961fe7d80400be3ef92c459bd028293ab5791861e92d4d7102cf`，地址：https://github.com/northwaterzuma/wbhy4falshv1/releases/tag/v0.1.4-ui-understandability
- 证据：`evidence/RELEASE-v0.1.4-ui-understandability/RESULTS.md`。

边界：v0.1.4 的 GUI 最终效果仍需用户下载新包真机确认；分片删除只删除本次任务输出目录下匹配 `<stem>.f<digits>.*` 的文件，不碰其他文件。

## 微博短链访客校验跳转修复（2026-11-16T14:43Z）

用户输入 `http://t.cn/AXTh2EWk` 报 `Unsupported URL` 并被误分类为 `NetworkError`。用打包 yt-dlp 实测：短链经 `video.weibo.com/show?fid=...` 跳到 `passport.weibo.com/visitor/visitor?...&url=<编码真实地址>`，yt-dlp 把网关页当目标用 generic 提取器失败；直接喂还原后的 `https://weibo.com/tv/show/1034:5364596685602859` 则 `[WeiboVideo]` 成功解析出带音频的 mp4。

本轮修复（`d4de8b4`）：

- `tools::video::extract_weibo_visitor_target`：纯函数解析 `Following redirect to <url>`，从 visitor 网关 `url=` 参数还原真实地址，并校验目标 host 必须是 weibo.com 或其子域（防恶意域跳转）。
- `runner::handle_request`：抽出 `run_once` 保留 stdout 行；首次失败后扫描重定向行，还原出不同地址则用同一受控 argv 构造器重试一次，日志写明还原过程。
- 新增 2 项 Rust 单测（真实日志行还原 + 非目标/恶意目标忽略）。

验证与发布：

- 主 CI run **43886518075**：4/4 jobs success；Windows、Ubuntu、macOS 各 **67 passed / 0 failed**。
- 标签 `v0.1.5-weibo-redirect` 指向 `d4de8b4`；Release workflow run **43888160976** success，资产 SHA-256 `865385b99b368ca80cfc03f941955a2d9612afa105f28404c6329e6706bd32ca`，地址：https://github.com/northwaterzuma/wbhy4falshv1/releases/tag/v0.1.5-weibo-redirect
- 证据：`evidence/RELEASE-v0.1.5-weibo-redirect/RESULTS.md`。

边界：本次只解决"访客校验网关跳转"这一已确认失败模式；其它微博反爬/登录墙场景不在范围，v0.1.5 真机端到端下载仍需用户确认。


## 浏览器接管实现（2026-12-15）

用户确认 v0.1.6 程序内下载正常，本轮接通浏览器接管：

- **扩展**（`extension/background.js`）：顶层注册 `chrome.downloads.onCreated` 与 `chrome.runtime.onMessage`；
  `NativeBridgeClient` 实现 `connectNative` + 四阶段 hello（WebCrypto HMAC-SHA256 证明）；
  可接管直链按 `KNOWN_REPLAYABLE_EXTENSIONS` 判定；流程为暂停浏览器下载 → `handoff.prepare` →
  取消并确认 → `handoff.commit`，任何一步失败都会 `handoff.abort` 并恢复浏览器下载；徽标与 popup 显示状态。
- **固定扩展 ID**：`extension/manifest.json` 写入 `"key"`，ID 固定为 `kenhlkfjpkgpgkckkfakmjbiilfpjkaj`
  （`mdm_ipc::RUSTCATCH_EXTENSION_ID`）；`rustcatch-nmhost` 只允许该 origin。
- **桌面端本地桥接**（`crates/app/src/bridge.rs`）：Windows 命名管道 / Unix socket + 每次启动随机令牌
  （`%LOCALAPPDATA%\RustCatch\bridge-token`）；`process_bridge_envelope` 把 `handoff.*` 应用到唯一
  `TaskCoordinator`；`handoff.commit` 成功后 UI 线程 `Resume` 任务并启动 worker。
- **nmhost 转发**（`crates/nmhost/src/bridge_client.rs`）：`handoff.*` 转发到桌面端，桌面未运行时返回
  `ToolUnavailable(retryable)`；`enroll` 实例 ID 改为 `inst-<pid>-<ms>`，时间戳改为真实系统时间。
- **CLI**：`rustcatch-cli register-host [--host-exe <path>]` 写清单到 `%LOCALAPPDATA%\RustCatch\NativeMessagingHosts\`
  并注册 Chrome/Edge 注册表；`unregister-host` 撤销；`doctor` 读取同目录 COMPONENT_LOCK 状态。
- **runner**：`finalize_output` 对非媒体直链文件（zip/exe/pdf 等）增加回退候选，忽略 `.part/.ytdl/.tmp/.aria2`。
- **测试**：`mdm-ipc` 6、`mdm-app` 9（含桥接协议 4 + 提交后启动 worker 1）、`rustcatch-nmhost` 12（含真实
  管道/套接字端到端 2）。本机用 `CARGO_TARGET_DIR=C:/Users/admin/rc-target` 规避路径空格导致的 dlltool 失败后
  全部通过；并用真实 `rustcatch.exe` + `rustcatch-nmhost.exe` 进程跑通握手 → prepare(prepared) → commit(queued)。

### v0.1.7 发布与验证（2026-12-15）

- 提交：`49b112d`（release.yml ffmpeg 资产动态解析）、`46e7c0a`（浏览器接管端到端）、`9f5232d`（桥接就绪等待/连接重试/Unix 类型）、`82e91e1`（macOS 套接字短路径）。
- CI run **49531677507**：4/4 jobs success；Windows / Ubuntu / macOS 三平台 `cargo check` + `cargo test` 全部通过（本机 Windows GNU 工具链在无空格 `CARGO_TARGET_DIR` 下实测 76 passed / 0 failed）。
- Release run **49532904618**（tag `v0.1.7`）success；资产 `rustcatch-win64-portable-unsigned-test.zip` 212,016,042 B，SHA-256 `454dc46d36b53db5efe237872e9445cad817d834446f2d86ce760d529aee5069`；范围请求核对包内 `extension/background.js` 17,581 B、`manifest.json` 1,278 B（含 key）、`rustcatch.exe` 8,579,072 B、`rustcatch-nmhost.exe` 1,136,128 B、`rustcatch-cli.exe` 650,240 B。
- 真机边界：扩展在 Chrome/Edge 里的实际拦截仍待用户加载 `extension/` 后目测确认（本机未自动加载扩展）。

## 抖音 403 / Fresh cookies 修复（2026-12-15）

用户下载 `https://www.douyin.com/video/7716620945615539497` 报 `yt-dlp failed: Fresh cookies (not necessarily logged in) are needed`，且被误分类为 `NetworkError`。

根因（已用 yt-dlp 2026.12.12 实测复现）：

- yt-dlp 内置 `DouyinIE` 向 `https://www.douyin.com/aweme/v1/web/aweme/detail/` 发的是**未签名**请求，抖音返回 403 / 空 `aweme_detail`，yt-dlp 统一抛出 `Fresh cookies ...`。真正缺的是 `x-secsdk-web-signature` 查询签名与 `aid=6383`（1080p 档位），不是浏览器 Cookie。上游修复 PR yt-dlp/yt-dlp#17826（viking1304，截至 2026-12-15 仍为 open）给出了完整算法：
  1. `POST https://www.douyin.com/ttwid/register`（`{"aid":6383,"service":"www.douyin.com"}`）取 `ttwid` Cookie；
  2. `passport_csrf_token` 填随机 uuid hex；
  3. `uifid` 取 Cookie，否则取 `GET https://www.douyin.com/` 响应头 `x-tt-trace-host`；
  4. `signature = md5(f"{uifid}_{timestamp}_{A96D855A08C0A9707F8BEF0D9A527E4E}_{urlencode(query)}")`，query 追加 `uifid`、`timestamp`、`x-secsdk-web-signature`。
- 用纯 Python 按该算法直连实测：200，返回 `aweme_detail`（19 档 bit_rate）；`yt-dlp.exe --plugin-dirs` 加载本仓库插件后 `-F` 列出 1080p（h265 361k），实际下载成功：`19.82 MiB / 1920x1080 / mp4`，全程零 Cookie、零登录。

本轮改动：

- `extras/yt-dlp-plugins/rustcatch/yt_dlp_plugins/extractor/rustcatch_douyin.py`（新增）：yt-dlp 提取器插件，继承内置 `DouyinIE` 覆盖 `_real_extract`，实现上述取 cookie + 签名；失败时抛出明确 `ExtractorChanged` 线索文案。
- `crates/tools/src/proc.rs::build_ytdlp_command`：当 `yt-dlp.exe` 同级的 `plugins/` 目录存在时追加 `--plugin-dirs <绝对路径>`；目录不存在时行为不变（开发/测试环境无影响）。新增单测 `test_ytdlp_command_passes_plugin_dirs_when_plugins_exist`。
- `.github/workflows/release.yml`：打包时把 `extras/yt-dlp-plugins/*` 复制到 `components/yt-dlp/plugins/`（插件实际路径 `components/yt-dlp/plugins/rustcatch/yt_dlp_plugins/extractor/rustcatch_douyin.py`；注意当前 yt-dlp 的 `--plugin-dirs` 需要“父目录”，其子目录再含 `yt_dlp_plugins/extractor`）。
- `crates/tools/src/ytdlp_errors.rs`：新增 `CookiesRequired` 分类（→ `ErrorCode::AuthRequired`，不可重试），匹配 `fresh cookies` / `cookies are needed` / `--cookies` / `cookies-from-browser` / `login required`；`ExtractorChanged` 增加 `aweme detail unavailable` / `signature scheme`；`ErrorDetail.message` 附带 stderr 最后一条 `ERROR:` 摘要（≤240 字符）。新增单测 `test_fresh_cookies_is_actionable_not_network`。
- `docs/YOUTUBE_ERROR_MAP.md`：同步 13 类错误映射。

本机验证：

- `CARGO_TARGET_DIR=C:/Users/admin/rc-target cargo test --workspace --no-fail-fast`：全部通过（含新增 2 项）。
- 模拟发布目录 `components/yt-dlp/plugins/rustcatch/yt_dlp_plugins/extractor/` + `--plugin-dirs`：`--simulate --print` 输出 `1920x1080 | mp4`；完整下载 19.82 MiB 成功。

边界：插件依赖 `yt_dlp.extractor.tiktok.DouyinIE` 的私有方法（`_parse_aweme_video_app` 等）与抖音当前签名算法；上游合并修复或抖音改签名后需同步更新插件。CI/发布验证结果见下方 v0.1.8 记录。

### v0.1.8 发布与验证（2026-12-15）

- 提交：`f42c268`（抖音签名插件 + 错误分类 + 发布打包）。
- 主 CI run **49538134794**：4/4 jobs success（Contract / Ubuntu / Windows 一次通过；macOS 首次排队超时被取消，`gh run rerun --failed` 后 success）。
- Release run **49538161186**（tag `v0.1.8`）success；资产 `rustcatch-win64-portable-unsigned-test.zip` 212,021,867 B，SHA-256 `6d0fc3079f7db73910a461d09372dbdf3dc24ad1eb241b40602ffb49ccf913d7`；已下载核对 zip 内 `components/yt-dlp/plugins/rustcatch/yt_dlp_plugins/extractor/rustcatch_douyin.py`（3,943 B，含 `class DouyinIE` 与 salt），并从该 zip 解出 yt-dlp 组件实测 `--simulate --print` → `1920x1080 | mp4`。
- 证据：`evidence/RELEASE-v0.1.8-douyin-signature/RESULTS.md`。
- 真机边界：v0.1.8 桌面端 GUI 实际点击下载需用户换新包确认；插件依赖内置 `DouyinIE` 私有方法与抖音当前签名算法，上游合并 PR #17826 或抖音改签名后需更新。

## 应用图标接入（2026-12-15）

用户提供 `video_downloader_icons.zip`（透明底圆角矩形图标，分扩展/桌面两套），本轮接入：

- **扩展**：`extension/icon-{16,32,48,128}.png`；`extension/manifest.json` 增加 `icons` 与 `action.default_icon` 四个尺寸；`extension/popup.html` 标题前显示 `icon-32.png`。扩展 ID 不变（`key` 未改）。
- **桌面端**：
  - `assets/icons/{icon-64,icon-256,icon-512,icon-1024}.png`、`app.ico`（7 档：16/24/32/48/64/128/256，PNG 压缩条目）、`app.icns`（1,526,060 B，供将来 macOS 打包）。
  - `crates/app/build.rs`（新增）：Windows 下生成含 `1 ICON "<绝对路径>\\app.ico"` 的 .rc 并用 `embed-resource = "3"`（仅 `cfg(windows)` build-dependency）嵌入 exe；非 Windows 平台跳过。本机 windows-gnu 需要 `~/.mingw64/bin` 在 PATH（windres）；CI windows-latest（MSVC）走 rc.exe。
  - `crates/app/src/main.rs`：`include_bytes!("../../../assets/icons/icon-256.png")` 经 `image`（png-only，已在 Cargo.lock）解码为 `egui::IconData`，`ViewportBuilder::with_icon` 设置窗口/任务栏图标。
- **验证**：本机 `cargo build -p mdm-app` 通过；解析 `rustcatch.exe` PE `.rsrc` 段确认资源类型 `[3, 14]`（RT_ICON / RT_GROUP_ICON），含 7 个 PNG 图标条目；`cargo test --workspace` 全部通过。

### v0.1.9 发布与验证（2026-12-15）

- 提交：`8f8a881`（图标接入：exe 资源、窗口图标、扩展图标/manifest/popup）、`dee5fb0`（release.yml：BtbN autobuild 被标为非 prerelease 导致 `/releases/latest` 拿到 autobuild、资产名无 `-latest-` → 改取 `/releases/tags/latest`，并加最近 10 个发布的正则回退）。
- 首次 tag `v0.1.9`（8f8a881）Release run **49543884926** 在 ffmpeg 资产解析失败（`ffmpeg win64 gpl asset not found`，与代码无关）；修复后删除远端 tag 并重新指向 `dee5fb0`。
- 主 CI run **49546097042**：4/4 jobs success（Contract / Ubuntu / Windows / macOS）。
- Release run **49546135718**（tag `v0.1.9`）success；资产 `rustcatch-win64-portable-unsigned-test.zip` 212,288,971 B，SHA-256 `2863e792307f6878c7af660ae163ce5fcad1d0a17e77c5ead9d144ab94b345ee`。
- 已下载核对 zip：`extension/icon-{16,32,48,128}.png` 齐全；`manifest.json` 含 `icons` 与 `action.default_icon`；`rustcatch.exe` PE `.rsrc` 资源类型 `[3, 14]`（RT_ICON / RT_GROUP_ICON）含 7 个 PNG 图标条目；抖音签名插件仍在包内。
- 证据：`evidence/RELEASE-v0.1.9-icons/RESULTS.md`。
- 真机边界：窗口/任务栏图标与扩展图标需用户换 v0.1.9 包后目测确认；`assets/icons/app.icns` 已入库但当前 CI 不构建 macOS .app 包，暂未生效。

## 微博短链恢复与网页悬浮下载按钮（2026-12-15）

用户报 `http://t.cn/AXQ4gSgp` 下载不了、微博页也没有下载浮动按钮。

根因：

- `t.cn` 短链落到 `passport.weibo.com/visitor/visitor?...&url=<编码后的 weibo.com 地址>` 访客网关；yt-dlp 内置 `WeiboVideo` 能直接解 `weibo.com/tv/show/...`，吃网关 URL 则 `Unsupported URL`。非 verbose 时该行只出现在 stderr：`ERROR: Unsupported URL: <gate>`；旧恢复逻辑只扫 stdout 的 `[redirect] Following redirect to ...`。
- `runner.rs::output_template` 没带 `%(ext)s`，yt-dlp 落盘成无扩展名文件（如 `AXQ4gSgp`），Windows 双击打不开。
- 旧 `extension/video.js` 只在 video 元素上打 `dataset.rustcatchBound` 标记，根本没有浮动按钮 UI。

改动：

- `crates/tools/src/video.rs`：`extract_weibo_visitor_target` 增加 `extract_gate_url_from_line`，从任意日志行里找 4 种微博网关前缀并解析 `url=` 参数，仍校验目标 host 为 `weibo.com` 或其子域。
- `crates/app/src/runner.rs`：失败恢复改为同时扫 stdout 与 stderr；输出模板改为 `<out_dir>/<stem>.%(ext)s`（`finalize_output` 按 stem 扫目录选成品，无需改动）。
- `crates/app/src/bridge.rs`：新增桥接 op `media.enqueue`（校验 http(s)、`file_name_hint` 缺省 `rustcatch-video.mp4`、建 `SourceSpec::PageUrl` 任务、成功返回 `start_task_id` 让 UI 线程 Resume 并启动 worker）；新增单测 `bridge_media_enqueue_creates_page_url_task_and_returns_start_id`。
- `crates/nmhost/src/lib.rs`：`media.enqueue` 加入转发到桌面本地桥接的 op 集合。
- `crates/app/src/ui.rs`：状态文案改为「浏览器任务已开始下载: {}」。
- `extension/video.js`：重写为 Shadow DOM 悬浮胶囊按钮（右下角 `right:24px; bottom:96px`，仅顶层 frame，页面出现可播放 `<video>` 时显示、消失时隐藏），点击发 `{type:"rustcatch.floating_download", pageUrl, title}`。
- `extension/background.js`：`fileNameHintForPage`（标题清洗 + 仅真实媒体扩展名保留，否则补 `.mp4`）、`enqueueFloatingDownload`、`rustcatch.floating_download` 消息处理、徽标 `floating_enqueued`/`floating_failed`。
- `extension/popup.js`：新增两条 `OUTCOME_TEXT`。
- `docs/EXTENSION_INSTALL.md`：补安装第 6 步与悬浮按钮流程说明。

本机验证：

- `cargo test --workspace --no-fail-fast` 全部通过（新增 `bridge_media_enqueue_creates_page_url_task_and_returns_start_id`、`test_weibo_visitor_redirect_recovers_target_with_extra_query_params`、`test_weibo_unsupported_url_error_line_recovers_target`）；`python tests/run_offline_verification.py` 全部 PASSED；`node --check` 三个扩展脚本通过。
- 真实 worker 探针（`spawn_worker` + v0.1.9 组件）跑 `http://t.cn/AXQ4gSgp`：自动还原真实地址后下载成功，`AXQ4gSgp.mp4`，65,619,886 B，音轨有。
- Playwright Chromium 加载 `extension/` 打开 `https://weibo.com/tv/show/1034:5376390116081672?from=old_pc_videoshow`：2.5s 内出现 `#rustcatch-floating-bar-host`，按钮文本「下载视频」，页面 `<video>` readyState=4、910×512；截图人工核对位于右下角、不遮挡控件。

### v0.1.10 发布与验证（2026-12-15）

- 提交：`4d5cd1c`。
- 主 CI run **49550274301**：4/4 jobs success（Contract / Ubuntu / Windows / macOS）。
- Release run **49550283127**（tag `v0.1.10`）success；资产 `rustcatch-win64-portable-unsigned-test.zip` 212,292,919 B，SHA-256 `cad8e7e43a8fad81780f67984c46f7a6b2b778ce70961f31f488adc735b5a301`。
- 已下载核对 zip：`extension/video.js` 6,103 B（含 `rustcatch-floating-bar-host` 与「下载视频」）、`extension/background.js` 20,157 B（含 `media.enqueue` 与 `rustcatch.floating_download`）、`popup.js` 2,185 B、`manifest.json` 1,547 B、`rustcatch.exe` 8,824,832 B（含 `media.enqueue`）、`rustcatch-nmhost.exe` 1,136,640 B（v0.1.9 为 1,136,128 B，已重编）；抖音签名插件仍在包内。
- 证据：`evidence/RELEASE-v0.1.10-floating-button/RESULTS.md`。
- 真机边界：悬浮按钮点击 → 桌面端实际落盘需用户换 v0.1.10 包、重载 `extension/` 后实测；按钮仅在顶层 frame 存在 `<video>` 时显示，视频在跨域 iframe 里的站点不会出现。

## 嗅探带签名 HLS 媒体并透传浏览器请求头（2026-12-15）

用户报小鹅通（xet.tech）视频页「地址嗅探到了，和 IDM 地址一样，但 IDM 能下，RustCatch 下载不动」。

根因：

- 桌面端拿到的是页面 URL 或裸 `playlist_eof.m3u8`（缺 `?sign=&t=&us=&time=&uuid=`）→ 站点 `403 missing parameter t` / `t info expired`；旧错误分类把 403 当 `Network` 可重试，界面只显示通用分类，表现为一直下载不动。
- 旧扩展无媒体请求嗅探，只有直链接管 + 悬浮按钮（只发 `page_url`），无法把带签名完整 m3u8 与 Referer/UA/Cookie 交给桌面端。

改动：

- `crates/tools/src/proc.rs`：`RequestHeaders { referer, user_agent, origin, cookie }`；`build_ytdlp_command` 追加 `--referer` / `--user-agent` / `--add-header "Origin: …"` / `--add-header "Cookie: …"`，值清洗（空值/`-` 开头/`\r\n\0` 丢弃，URL 仅 http(s)）。
- `crates/tools/src/ytdlp_errors.rs`：`HTTP Error 403` / `403: Forbidden` → `AuthRejected`（不重试），文案提示从浏览器重新抓取完整地址或用扩展嗅探。
- `crates/ipc/src/validation.rs`：`redact_sensitive_url` 增加 `sign`（显示 `sign=REDACTED`，worker 仍用原始 URL）。
- `crates/app/src/bridge.rs`：`media.enqueue` 支持 `media_url` / `media_kind` / `headers`，有 `media_url` 建 `SourceSpec::Hls`（`sniffed-hls`）或 `CapturedFile`（`sniffed-<kind>`），否则回退 `PageUrl`；`BridgeOutcome.request_headers` 透传。
- `crates/app/src/ui.rs`：`worker_headers` 按任务暂存并在 `start_task_worker` 塞进 `StartRequest`。
- `crates/app/src/runner.rs`：`StartRequest.request_headers`；HLS 进度按 `百分比 × 总大小` 换算已下载字节；过滤 yt-dlp `Deprecated Feature:` 警告行。
- `extension/manifest.json`：`host_permissions: ["http://*/*", "https://*/*"]`。
- `extension/background.js`：`webRequest.onSendHeaders` / `onHeadersReceived` 按 tabId 记录 m3u8/mpd/视频/音频（忽略 `.ts/.m4s`）与 Referer/UA/Origin/Cookie，每 tab 30 条；主框架导航按 `timeStamp` 清旧文档记录（保留新文档已发出的请求）；`enqueueFloatingDownload` 自动带最佳嗅探媒体与请求头；`rustcatch.sniffed_media`（活动 tab 非 http 页面时回退最近有嗅探的 web tab）与 `rustcatch.download_sniffed_media`。
- `extension/popup.html` / `popup.js`：新增「页面嗅探到的媒体资源」列表（徽标 + 截断 URL + 每条「下载」，1.5s 刷新）。
- `docs/EXTENSION_INSTALL.md`、`docs/YOUTUBE_ERROR_MAP.md`：补嗅探/权限/403 说明。

本机验证：

- `cargo test --workspace --no-fail-fast` 全绿；`python tests/run_offline_verification.py` 全 PASSED；`node --check` 四个扩展脚本与 manifest JSON 校验通过。
- Playwright Chromium 加载 `extension/` 打开本地测试页（video + fetch 带签名 m3u8）：悬浮按钮出现；popup 显示「嗅探到 2 个媒体资源」，列出 VIDEO 与 HLS（完整签名 URL 在 `title`），每条带「下载」按钮，截图核对正常。
- 发布包内 yt-dlp 对本地签名 HLS 服务（校验 sign/t 且要求 Referer）：带 `--referer/--user-agent/--add-header Origin/Cookie` 下载成功（`out.mp4` 11,714 B）；不带 Referer 返回 `HTTP Error 403: Forbidden`。
- 真实 xet.tech 签名 URL 此前已用 worker 同参数实测：943 分片，`playlist_eof.mp4`，25s 达 75%。

### v0.1.11 发布与验证（2026-12-15）

- 提交：`65c83e4`。
- 主 CI run **49556741298**：4/4 jobs success（Contract / Windows / Ubuntu / macOS）。
- Release run **49556753528**（tag `v0.1.11`）success；资产 `rustcatch-win64-portable-unsigned-test.zip` 211,931,467 B，SHA-256 `34f1918bdbb6b7f9489bfc27e8286c742a8fe590a1336658b6baf7ab2c409c1b`。
- 已下载核对 zip：`extension/background.js` 28,349 B（`resolveSniffedMedia` / `rustcatch.sniffed_media` / `media_url`）、`popup.js` 5,093 B、`popup.html` 2,448 B、`manifest.json` 1,538 B（`host_permissions`）、`rustcatch.exe` 8,859,648 B（含 `sniffed-`、`media_url`、403 文案、`CapturedFile`）、`rustcatch-nmhost.exe` 1,138,176 B；抖音插件仍在包内。
- 证据：`evidence/RELEASE-v0.1.11-sniffed-hls/RESULTS.md`。
- 真机边界：扩展点击「下载」→ 桌面端落盘需用户换 v0.1.11 包、重载 `extension/`（会提示读取所有网站数据权限）、打开小鹅通页面播放视频后在面板点 HLS 条目确认；真实签名 URL 有时效，发布后无法重放。

## 改动一：命令总线 + CLI + 持久化（2026-12-15，v0.2.0）

用户决定：本期只做「改动一」，egui 视觉重排（改动二）验收通过后再开。

- 新增 `mdm-ipc::commands` 单一命令表（15 条总线命令 + 6 条元命令），CLI 解析、`schema --json`、dispatcher 校验、`docs/CLI.md` 同步测试全部从同一表生成。
- `crates/app/src/core.rs`：`AppCore` 成为任务/设置/日志/请求头的唯一写入者；GUI、CLI、扩展桥接共用。
- `crates/app/src/store.rs`：原子 JSON（`tasks.json` + `.bak` + `settings.json`），状态变更立即落盘、字节进度 3 秒节流、启动恢复 `Running→Paused`、`HandoffPending→Failed`。
- `crates/app/src/service.rs`：worker 事件与命名管道跑在后台线程，删除 150ms 轮询，状态变化才 `request_repaint()`；隐藏窗口时零重绘。
- `crates/app/src/runner.rs`：`WorkerHandle::cancel` 终止 yt-dlp 进程树；`Completed` 事件带成品路径写入 `owned_artifact_paths`。
- `crates/app/src/recycle.rs`：`delete-files --yes` 优先移入系统回收站（Windows `SHFileOperationW(FOF_ALLOWUNDO)`；Unix freedesktop Trash）；`--dry-run` 返回任务 ID 与路径清单。
- `crates/app/src/single_instance.rs` + `tray.rs`：单实例锁、第二实例唤出、Windows 最小托盘、`--background` 隐藏窗口、`--headless` 无窗口模式。
- 删除 `crates/mcp` 假实现（进程内另起 `TaskCoordinator`，无法控制真实桌面端），MCP 冻结待命令总线稳定后以薄代理回归。
- 文档：`docs/CLI.md`、仓库根 `AGENTS.md` 两行指路；发布 zip 根目录复制 `CLI.md`。

本机验证：`cargo test --workspace` 全绿；新增 headless 进程 E2E（status / add / list / show / settings / cancel / remove / delete-files dry-run+yes / shutdown、重启持久化、回收站）通过；文档同步测试通过；回收站与 worker 取消均有真进程测试。

证据边界：本期先在 v0.2.0 发布包上做真实组件下载与后台隐藏窗口真机验证，随后补 `evidence/RELEASE-v0.2.0-cli-bus/RESULTS.md`。改动二（egui 视觉重排、字体策略）尚未开始。

### v0.2.0 / v0.2.1 发布与验证（2026-12-15）

- 提交序列：`f86e915`（砍 MCP）、`e0a637d`（存储）、`2687827`（worker 取消/成品路径）、`4e7ce23`（后台核心服务）、`bfc2904`（单实例/托盘/后台）、`ca67042`（命令总线）、`4248198`（CLI）、`e4bf3c1`（docs/CLI.md）、`2a632c5`（E2E）、`d128115`（v0.2.0）、`4072c90`（进度节流修复）、`d3145c7`（后台窗口显隐修复）、`62cacd7`（wait 终态修复）。
- v0.2.0：CI run `49666179321` 首次 macOS 被 runner 取消、重跑 4/4 绿；Release run `49671591912` 成功，zip 210,375,494 B，SHA-256 `824d3028fc61a5fe8a3dd3664a95ad329b435f33b44870424d5825204cff6f95e`。真机验证发现两个缺陷：`wait` 只看顶层 `task_state` 导致误超时；`--background` 会被 eframe 首帧复显。
- v0.2.1：CI run `49672551174` 4/4 绿；Release run `49672575924` 成功，zip 210,372,817 B，SHA-256 `3a29985857bfc2525f45277d730d26a0c2a813d0dd9918cad39c2c179d97c95e`。发布包实测 `add → wait` 4 秒退出 0；后台窗口隐藏/第二实例唤出均通过 Win32 窗口枚举核对。
- 证据：`evidence/RELEASE-v0.2.1-cli-bus/RESULTS.md`。
- 下一步：改动二（egui 视觉重排 + Windows 系统微软雅黑字体，控制 exe 体积）待用户确认后启动。

## 改动二：egui 视觉重排（2026-12-16，v0.2.2）

用户决定：改动一验收通过后启动，不新增内嵌中文字体，不内嵌浏览器内核。

- `ui_theme.rs`：主题 token 驱动颜色/间距/行高/字号，浅色与深色两套；`widgets.rs` 自绘卡片、徽标、进度条、Toast、空状态与按钮；`app.rs` 用 `egui_extras::TableBuilder` 虚拟化任务表并重排三栏布局。
- `fonts.rs` 删除 2.1MB 内嵌字体子集，Windows 运行时加载系统微软雅黑 Regular/Bold；`main.rs` 首帧前实际调用 `install_chinese_font`（此前漏调用导致中文全为方框）。
- 1280x720 / 150% 缩放下修正窗口与 framebuffer 比例：启用 per-monitor DPI awareness，首帧按 `native_pixels_per_point` 设置 egui `zoom_factor`；工具栏改自动换行，表格最小宽度从 646pt 压缩到 396pt。
- 同工具链体积对比（GNU target）：v0.2.1 基线 18,924,375 B → 本版 16,987,001 B（-1,937,374 B / -10.2%）；`--bench-ui` 首帧 154ms；workspace 测试全绿。
- 证据：`evidence/RELEASE-v0.2.2-egui-ui/RESULTS.md`。边界：本机 `PrintWindow` 捕获未显示右侧详情面板与底部状态栏，需在有桌面会话环境人工目视复核；MSVC release 资产以 CI 结果为准。

### v0.2.2 CI 与发布（2026-12-16）

- 提交 `f327e0d`，tag `v0.2.2` 已推送。CI run `49679982403` 4/4 success；Release run `49679994914` success。
- zip 210,427,368 B，SHA-256 `1f339ef0731972b95b99e3bf42fd8879bc6fad51441f56f9b558fc2a1ead888c`；包内 `rustcatch.exe` 7,307,264 B（MSVC），含系统微软雅黑加载代码、无内嵌 Noto、无 MCP、`CLI.md` 在根目录。
- 发布包真机截图 `release_ui.png` 中文正常，9 个工具栏按钮完整可见；`first_frame_ms: 268`。

## 用户反馈批次（2026-12-16，v0.2.3）

- v3 图标包（蓝紫双箭头）替换桌面 app.ico/icns/各尺寸 PNG 与扩展四档图标；截图确认窗口标题栏生效。
- 面板拖不动：左右 SidePanel 从 `exact_width` 改为 `resizable + default/min/max_width`（左 156/120/280，右 228/180/380）。
- 窗口缩小：1024×640 → 900×560（min 680×400），实测外框 915×597。
- 新增追加式诊断日志 `<state_dir>/rustcatch.log`（JSON 行，含 yt-dlp 原始输出与错误分类），CLI.md 同步；GUI 内存环仍 500 行。
- 右键菜单与双击任务行新增「打开所在文件夹」，Windows `explorer /select,`、macOS `open -R`、Linux `xdg-open`。
- 谷歌地址排查结论：`--js-runtimes deno:` 改绝对路径后 JS runtime 被识别，但 YouTube 玩家 API 仍返回 403，只剩 storyboard；属站点反爬，本版交付研判日志而非承诺可下载。
- 证据：`evidence/RELEASE-v0.2.3-icons-panels-logs/RESULTS.md`。

### v0.2.3 CI 与发布（2026-12-16）

- CI run `49688433399` 4/4 success；Release run `49688458358` success。
- zip 210,404,874 B，SHA-256 `a81056a9227b9e08623ea1d9fb5543293f49c71bfa69991cc849e4dc1485741b`；包内 exe 7,304,192 B，扩展图标为 v3，组件锁 `resolved_verified`。
- 发布包真机截图 `rel_ui.png`：新蓝紫图标、窗口 915×597、中文与工具栏正常。

## 独立站点对话日志目录（2026-12-16，v0.2.4）

齐哥要求把与网站对话的日志单独成目录便于 AI 排查。

- 新增 `site_log.rs`：`<state_dir>/logs/` 下每次下载一个 JSONL 会话文件（meta/stdout/stderr/result）+ index.jsonl + README.txt。
- `SiteLogOutcome` Drop guard 保证所有退出路径都写结果；Cookie/Authorization/URL token 落盘前脱敏。
- meta.network 记录进程代理环境变量、Windows 系统代理、yt-dlp `--proxy`、`direct_connection`——「浏览器能播、程序 403」一眼可判是直连。
- `runner.rs` 新增 `spawn_worker_with_log_dir`，`service.rs` 生产路径接入；CLI.md 补章节；workspace 测试全绿。
- 真机验证：真实 Shorts 地址生成完整日志，result 带 AuthRejected 真实错误，meta 显示 direct_connection=true。
- 证据：`evidence/RELEASE-v0.2.4-site-logs/RESULTS.md`。

### v0.2.4 → v0.2.5 修正（2026-12-16）

- v0.2.4 CI 失败暴露真 bug：`redact_header` 遇带空格的 Cookie 值只脱敏第一段，Cookie 内容残留在站点日志里。修复为吞到下一个 argv flag 或行尾。
- 另一处是测试断言错误（组件闸门失败路径不应断言 meta）。修复后 CI run `49727076243` 4/4 success。
- v0.2.4 release 包构建自旧提交，含脱敏 bug，已作废；改打 `v0.2.5` 重发。
- 定版提交 `0e6b281`，tag `v0.2.5`。后续以 v0.2.5 为准。

### v0.2.6 日志位置修正（2026-12-16）

- 齐哥要求日志放程序目录，不要 %LOCALAPPDATA%。`service.rs` 改为把 `install_root()`（exe 所在目录）传给 worker，日志落在 `<exe>/logs/`。
- 真机验证：exe 旁 logs/ 生成三文件，state 目录无 logs。CLI.md/README.txt 同步。
- 定版 tag `v0.2.6`。
