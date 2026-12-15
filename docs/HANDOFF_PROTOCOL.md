# Native Messaging 握手与两阶段浏览器交接协议 (HANDOFF_PROTOCOL - P2-T01)

- **模块位置**：`crates/nmhost/src/lib.rs`、`crates/app/src/task_coordinator.rs`、`extension/background.js`
- **帧与结构边界**：4 字节本机字节序长度前缀 + UTF-8 JSON，双向单帧上限 `262,144` 字节（分配内存前检查），JSON 嵌套深度 `<= 16`，拒绝重复键。
- **四阶段 `hello` 握手**：`negotiate -> enroll -> challenge -> prove`，使用域分隔 `HMAC-SHA256` 常量时间校验与 60 秒一次性 `challenge_id`，未完成 `prove` 前拒绝一切非 `hello` 请求。
- **两阶段接管不变量**：
  1. `handoff.prepare`：仅接受 `GET` + `known_replayable` + 非空 `replayability_evidence_ref`；持久化为 `HandoffPending` 并返回 `durable=true`，零站点网络请求。
  2. `handoff.commit`：扩展确认浏览器原下载已取消（`browser_cancel_confirmed = true`）后提交，协调器 CAS 转为 `Queued`。已成功 commit 的重放优先返回原结果（即使租约已过期或 revision 已推进）。
  3. `handoff.abort`：浏览器取消失败或已完成时调用；仅在收到持久化 `Aborted` 响应后才恢复浏览器下载。若已 commit 则返回 `AlreadyCommitted`。
  4. 租约过期进入 `AwaitingUser(reason=handoff_reconcile)`，由本地 `RecoverHandoff` 显式恢复或放弃，普通 `Resume`/`Retry` 严禁将其直接入队。

- **桌面端本地桥接（2026-12-15 接入）**：
  - `rustcatch-nmhost` 对 `handoff.prepare / commit / abort / status` 不再用本进程 coordinator 应答，而是经
    `LocalDesktopBridge` 转发到运行中的 `rustcatch.exe`：Windows 命名管道 `\\.\pipe\rustcatch-bridge-v1`，
    Unix `$XDG_RUNTIME_DIR/rustcatch/rustcatch-bridge-v1.sock`（权限 0600）。
  - 每条请求为 `BridgeEnvelope { token, instance_id, profile_id, request }`，4 字节小端长度前缀 + UTF-8 JSON，
    单帧 ≤ 256 KiB；`token` 为桌面端每次启动生成的随机值，写在 `%LOCALAPPDATA%\RustCatch\bridge-token`，
    不匹配直接 `PermissionDenied`。`instance_id/profile_id` 来自已认证的 Native Messaging 会话。
  - 桌面端 UI 线程每帧轮询桥接队列，用唯一 `TaskCoordinator` 处理；`handoff.commit` 返回 `queued` 后立刻
    `control_task(Resume)` 并启动后台 worker（yt-dlp）执行下载。
  - 桌面程序未运行/令牌缺失时返回 `ToolUnavailable(retryable=true)`，扩展收到后恢复浏览器下载。
