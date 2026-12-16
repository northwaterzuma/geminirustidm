# v0.2.4 — 独立站点对话日志目录

## 需求

齐哥：设一个单独的日志目录，把所有与网站对话产生的日志放进去，便于 AI 排查。

## 实现

- 新增 `crates/app/src/site_log.rs`：
  - `<state_dir>/logs/` 目录，每次下载一个 `session-<task>-<attempt>.jsonl`，另有 `index.jsonl` 摘要和 `README.txt` 说明。
  - 记录四类行：`meta`（URL、完整 argv、组件集、代理上下文）、`stdout`（yt-dlp 每行原始输出）、`stderr`（每行原始错误）、`result`（成功/取消/失败与错误分类）。
  - `SiteLogOutcome` Drop guard 保证所有退出路径（取消、组件闸门拒绝、spawn 失败、成功）都写 `result`。
  - 脱敏：Cookie / Set-Cookie / Authorization 头值，URL 里 token/sig/key/password 等参数。
  - `network_context()` 记录进程环境变量代理、Windows 系统代理（注册表）、实际 `--proxy` 参数、`child_env_cleared`、`direct_connection`。
- `runner.rs`：`spawn_worker_with_log_dir()` 把 state_dir 传入 worker；在 spec 构造后写 meta，stdout/stderr 逐行写，guard 写 result。
- `service.rs`：生产路径用带日志目录的 worker；测试仍用无日志的 `spawn_worker()`。
- `docs/CLI.md`：新增「站点对话日志」章节。
- `crates/app/Cargo.toml`：windows-sys 增加 `Win32_System_Registry` feature 读取系统代理。

## 验证

- workspace 全量测试全绿（含新增 `site_log_is_written_with_meta_and_result`、`redacts_cookie_header_and_query_token`）。
- 真机（v0.2.3 发布包组件 + 新 exe，headless 提交真实 Shorts `110LKKEXajs`）：
  - 生成 `<state_dir>/logs/{README.txt,index.jsonl,session-task-1-att-1.jsonl}`。
  - session 内容：meta×1、stdout×6、stderr×4、result×1。
  - result 带真实错误：`Media pipeline classified error as AuthRejected: ... Requested format is not available`。
  - meta.network：`child_env_cleared=true`、`direct_connection=true`、`process_env.HTTPS_PROXY=http://127.0.0.1:51182`、`system_proxy.enabled=false/server=127.0.0.1:4546`、`yt_dlp_proxy_arg=null`。一眼可判「浏览器走代理、程序直连」。

## 边界

- 只记录下载 worker 与站点的交互；GUI 应用事件仍写 `state/rustcatch.log`。
- 文件只追加不轮转，需自行清理。
- 脱敏覆盖常见密钥形式；非常规自定义 header 名不做保证。

## CI 修正与改版发布（v0.2.5）

- v0.2.4 首次 CI run `49721100827` 3 个平台测试失败：新增的两个测试在 Linux/macOS/Windows CI 上暴露了本地 GNU target 没暴露的问题——
  1. `redacts_cookie_header` 只脱敏到第一个空格，`Cookie: session=abc123` 的值残留在日志里（**真 bug，影响日志脱敏**）；
  2. `site_log_is_written` 断言组件闸门失败路径也有 `meta` 行，但 meta 在 yt-dlp spec 构造后才写，闸门拒绝时只有 `result`。
- 修复（`0e6b281`）：header 值脱敏吞到下一个 argv flag 或行尾；测试只断言闸门路径的 `result` 行。CI run `49727076243` 4/4 success。
- v0.2.4 release（run `49721115511`）虽 success，但构建自 `a4174a6`，含脱敏 bug。已打 `v0.2.5` 重发修复版，release run `49728097436`。
- **结论：以 v0.2.5 为准，v0.2.4 的 zip 不要再用。**

## v0.2.5 定版验证（2026-12-16）

- CI run `49727076243` 4/4 success；Release run `49728097436` success，发布 `v0.2.5`。
- zip 210,424,179 B，SHA-256 `5969056496bbb4c8980167ab74710e93b87a0d8afd73f5a1658828f6900bcf78`，包内 exe 7,358,464 B。
- 发布包真机：headless 提交真实 Shorts，生成 `state/logs/{README.txt,index.jsonl,session-task-1-att-1.jsonl}`；session 为 meta×1 / stdout×6 / stderr×4 / result×1；result 错误码 `AuthRejected`；meta.network `direct_connection=true`、`child_env_cleared=true`、`system_proxy.enabled=false/server=127.0.0.1:4546`。
- 最终以 v0.2.5 为准。

## v0.2.6 — 日志移到程序目录（2026-12-16）

齐哥澄清：日志要像下载文件一样放在程序自身目录下，不要放 %LOCALAPPDATA%。

- `runner.rs` 的 `install_root()` 改为 pub；`service.rs` 传 exe 目录给 worker 而非 state_dir。日志落在 `<exe 目录>/logs/`，`SiteLog::open` 仍在其下建 `logs/` 子目录逻辑不变。
- 文档同步：CLI.md 明确 `<程序目录>/logs/`，README.txt 写明「Location: next to rustcatch.exe」。
- 真机验证（v0.2.5 组件 + 新 exe，headless 真实 Shorts）：
  - `<exe 目录>/logs/{README.txt,index.jsonl,session-task-1-att-1.jsonl}` 正常生成。
  - `<state_dir>/logs/` 不存在——确认不再写 %LOCALAPPDATA%。
- workspace 测试全绿。以 v0.2.6 为准。

### v0.2.6 正式包核验（2026-12-16）

- CI run `49729525099` 4/4 success；Release run `49730418343` success。
- zip 210,423,896 B，SHA-256 `024b938b5d4b61e0d3cd8925157a29a744c95d82eae4e100ee3e744aeedfc109`，exe 7,358,464 B。
- 正式包真机：exe 同级 `logs/` 生成三文件，`<state_dir>/logs/` 不存在；session 为 meta×1/stdout×7/stderr×6/result×1；result 错误码 `AuthRejected`。
