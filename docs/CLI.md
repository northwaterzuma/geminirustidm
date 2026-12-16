# RustCatch 命令行手册（给 AI / 调用方看的契约）

本文件是**用户与调用方手册**：AI 只要读这一份就能指挥 RustCatch 干活。
改代码用的仓库开发规范在 `AGENTS.md`，不要混用。
机器可读版本：`rustcatch-cli schema --json`（本文件与 schema 由同一命令表生成/校验）。

## 1. 快速开始

```bash
# 桌面端没启动时，CLI 默认自动拉起 rustcatch.exe --background（隐藏窗口，单实例）
rustcatch-cli status                 # 默认 JSON
rustcatch-cli add --url "https://example.com/video.mp4" --file-name "video.mp4"
rustcatch-cli wait task-1 --timeout-secs 600
rustcatch-cli list --state Running --limit 20
rustcatch-cli settings get
rustcatch-cli shutdown
```

- **默认输出 JSON**；`--human` 给人读文本。不做 TTY 自动切换，脚本行为稳定。
- 桌面端以 GUI 兼任后台：单实例锁在 `<state_dir>/instance.lock`；再启动一次 `rustcatch.exe`
  会唤出已有窗口并退出。托盘图标（显示主窗口 / 退出）只在 Windows 下提供。
- `--headless` 无窗口模式用于 CI / 无人值守；`--state-dir <dir>` 指定状态目录。
- 退出码：`0` 成功；`2` 参数错误；`3` 桌面端不可达；`4` 权限/身份；`5` 状态/revision 冲突；`10` 执行失败/超时。

## 2. 输出信封与调用约定

成功：
```json
{"ok":true,"command":"add","task_id":"task-1","task_state":"Running","revision":3,"data":{"...":null}}
```
失败：
```json
{"ok":false,"command":"show","error":{"code":"NotFound","message":"任务不存在: task-99","retryable":false,"retry_after_ms":null}}
```

- 所有改变状态的命令走本地命名管道（Windows）/ Unix socket + 每次启动随机 token；
  与扩展、GUI 共用同一个 `TaskCoordinator`，不存在第二份状态。
- 幂等：写命令支持 `--idempotency-key <key>`（同一 key 重放返回同一任务，不重复下载）。
- URL 脱敏：`sign`、`sig`、`token` 等参数显示为 `REDACTED`；原始完整 URL 只在工作线程里使用。
- Cookie 不从 argv 传：`--cookie-file <path>` 由 CLI 读文件后经本地管道发送。
- 命令名/参数以 `rustcatch-cli schema --json` 为准；`rustcatch-cli help <command>` 看单命令说明。

## 3. 全局参数

| 参数 | 含义 |
|---|---|
| `--json` | 机器可读 JSON（默认） |
| `--human` | 人读文本输出 |
| `--state-dir <dir>` | 状态目录（默认 `%LOCALAPPDATA%\RustCatch\state`） |
| `--no-start` | 桌面端未运行时不自动拉起，直接退出 3 |
| `--timeout-secs <n>` | 连接/等待超时（默认 15 秒） |

## 4. 命令参考

### `status`
桌面端运行状态：版本、pid、uptime、任务计数与状态分布、活动任务、队列状态、设置、状态目录、桥接端点、最近持久化错误。无参数。

### `show <task_id>`
单个任务完整快照：状态、阶段、进度、错误码、文件名、保存目录、队列、创建时间、成品路径（`artifact_paths`）。签名 URL 脱敏显示。

### `list`
任务列表，按创建时间倒序。参数：
- `--state <s1,s2>`：状态过滤（如 `Queued,Running,Failed`）
- `--category <c>`：分类过滤（同 GUI 分类名）
- `--limit <n>`：每页条数，默认 50，最大 500
- `--offset <n>`：分页偏移

返回 `{items, total, limit, offset}`。

### `add`
新建任务。参数：
- `--url <url>`（必填）：页面地址或直链（http/https）
- `--media-url <url>`：嗅探到的真实媒体地址（含全部 `?sign=&t=&us=` 签名参数）
- `--media-kind <hls|dash|video|audio>`：媒体类型，默认 `hls`
- `--file-name <name>`：文件名提示
- `--dir <dir>`：保存目录（默认取 `settings` 的 `download_dir`）
- `--queue <id>`：队列 id，默认 `main`
- `--referer <url>`、`--user-agent <str>`、`--origin <url>`：浏览器请求头
- `--cookie-file <path>`：Cookie 请求头所在文件
- `--no-start`：只建任务不启动
- `--idempotency-key <key>`：幂等键
- `--dry-run`：只返回将要创建的任务参数（含脱敏地址），不建任务

示例（小鹅通带签名 HLS）：
```bash
rustcatch-cli add \
  --url "https://abc.h5.xeknow.com/sl/xxxx" \
  --media-url "https://encrypt-k-vod.xet.tech/.../playlist_eof.m3u8?sign=...&t=...&us=..." \
  --media-kind hls \
  --referer "https://abc.h5.xeknow.com/sl/xxxx" \
  --cookie-file "C:/tmp/xet-cookie.txt" \
  --file-name "聊聊跨年行情.mp4"
```

### `wait <task_id>`
客户端轮询到终态。参数 `--timeout-secs <n>`（默认 3600）、`--interval-ms <n>`（默认 300）。
`Completed` 退出 0，`Failed`/`Cancelled`/超时退出 10。

### `pause <task_id>`
终止 yt-dlp 进程树（Windows `taskkill /T /F`），状态 `Paused`，可续下。

### `resume <task_id>`
仅 `Paused`/`Queued` 可用，创建新 attempt 并重启 worker（yt-dlp 续传未完成分片）。

### `cancel <task_id>`
终止进程，状态 `Cancelled`（终态）。

### `retry <task_id>`
仅 `Failed`/`Cancelled` 可用。

以上命令状态不符时返回错误码 `InvalidState`（退出 5）。

### `remove <task_id>`
**只移除任务记录**，绝不碰下载文件；活跃任务需先 `pause`/`cancel`。
`--dry-run` 返回将被移除的 `{task_id, display_name, state, will_remove_record, files_touched}`。

### `delete-files <task_id>`
**只处理该任务记录的成品文件**（`artifact_paths`），与 `remove` 严格区分，优先移入系统回收站：
  Windows `SHFileOperationW(FOF_ALLOWUNDO)`，Unix freedesktop Trash。
  - `--dry-run`：必须返回受影响对象清单：`{task_id, action, files:[{path, exists, size}], record_removed}`。
  - `--yes`：显式确认才执行；没有它返回 `InvalidRequest`（退出 2）。
  - 执行后返回 `{moved, failed, files, record_removed}`，**任务记录仍保留**。

### `logs`
最近任务日志（内存环，最多 500 行）。参数 `--lines <n>`（默认 50）。

### `settings`
- `settings get`：返回 `{settings, effective_download_dir, state_dir}`。
- `settings set <key> <value>`：本期仅 `download_dir`、`close_to_tray`（true/false）；立即原子落盘。

**未实现的功能**：`scheduler`、`grabber`、代理/限速等其它 Options 页面项不在本期 schema 和本文档中。

### `show-window`
唤出后台/托盘中的主窗口。第二实例启动时内部也使用此命令。

### `shutdown`
落盘并优雅退出桌面端；CLI 返回后进程随即停止。

## 5. 元命令

`help [command]`、`schema --json`、`version`、`doctor`、`register-host [--host-exe <path>]`、`unregister-host`。
`doctor` 检查 exe 目录、COMPONENT_LOCK、状态目录可写、桥接令牌、扩展 ID，不修改任何状态。

## 6. 持久化与写入节流

状态目录文件：
```
state/instance.lock    单实例文件锁（std File::try_lock）
state/tasks.json       任务快照：tasks / task_by_idem / tombstones / 计数器
state/tasks.json.bak   上一次状态变更快照（损坏回退）
state/settings.json    download_dir / close_to_tray
state/rustcatch.log    追加式应用日志（每行一个 JSON：time/level/task_id/message）
```
- 站点对话日志**不在状态目录**，而在 rustcatch.exe 同级的 `logs/` 目录（见下）。
- 写入方式：临时文件 → fsync → rename 覆盖；任务状态变更与设置**立即同步落盘**。
- 字节进度只会标脏，由后台线程每 **3 秒**节流落盘；完成/失败/暂停/取消/退出立即落盘。
- 启动恢复：`Running/Resolving/Finishing/Pausing` → `Paused(reason=interrupted_by_exit)`，
  `HandoffPending` → `Failed(HandoffInterrupted)`，都可通过 `resume`/`retry` 继续。
- 损坏处理：`tasks.json` 解析失败读 `.bak`；两者皆坏则改名保留为 `*.corrupt-<ts>` 后空库启动。
- 高级环境变量：`RUSTCATCH_STATE_DIR`、`RUSTCATCH_BRIDGE_DIR`（令牌/socket 目录）、
  `RUSTCATCH_BRIDGE_ENDPOINT`（命名管道名，测试隔离用）。

## 7. GUI / 扩展协同

- 扩展嗅探到的带签名 HLS 走 `media.enqueue` → 同一个 `AppCore`，与 CLI `add --media-url` 完全同一路径。
- GUI 的添加/暂停/恢复/删除记录等按钮也调用同一个 `AppCore`；CLI 不是旁支状态机。
- 后台窗口隐藏时不重绘：worker 事件与桥接请求由 `AppService` 后台线程处理，
  状态变化时才 `request_repaint()`；没有 150ms 轮询。

## 8. 已知限制

- worker 当前串行执行：同时提交多个任务按提交顺序依次下载。
- GUI 内存日志是 500 行环，重启后清空；但每次 `push_log` 同时追加一行 JSON 到
  `<state_dir>/rustcatch.log`，含 yt-dlp 原始 stdout/stderr 与错误分类，可跨重启研判。
  该文件只追加不轮转，长期运行需自行清理。日志写入失败不影响下载。

### 站点对话日志（供 AI 排查，v0.2.4 起；v0.2.6 起移到程序目录）

每次下载在 **rustcatch.exe 同级**的 `logs/` 目录下留下独立记录（不在 `%LOCALAPPDATA%`），
与 500 行内存环无关、完整不截断：

```
<程序目录>/logs/README.txt                      目录说明
<程序目录>/logs/index.jsonl                     每次会话一行摘要（meta/result）
<程序目录>/logs/session-<task>-<attempt>.jsonl  单次会话全量记录
```

- 每个 session 文件按时间顺序记录：`meta`（URL、完整 argv、组件集、代理上下文）、
  `stdout`（yt-dlp 每一行原始输出）、`stderr`（每一行原始错误）、`result`（成功/取消/失败与错误分类）。
- `meta.network` 直接给出研判关键：进程环境变量 HTTP(S)_PROXY/ALL_PROXY、Windows 系统代理开关与地址、
  实际传给 yt-dlp 的 `--proxy` 值、`child_env_cleared` 与 `direct_connection`。
  受控子进程以 `env_clear()` 启动，默认无代理直连——浏览器能播而程序 403 时先看这里。
- Cookie / Authorization 头、URL 中的 token/sig/key 等敏感值在落盘前脱敏为 `<redacted>`。
- 文件只追加不轮转，长期运行需自行清理；写日志失败不影响下载。
- `delete-files` 只处理任务记录中的成品路径，不扫描目录猜测文件。
- `wait` 是客户端轮询，不占用桌面端命令处理线程。
