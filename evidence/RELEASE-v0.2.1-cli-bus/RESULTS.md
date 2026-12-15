# v0.2.1 命令总线 / CLI / 持久化验收结果

- 标签：`v0.2.1`（最终修复版），`v0.2.0` 为首个发布（其中 `wait` 终态检测有缺陷，见下）
- 主 CI：run `49666179321`（commit `d3145c7`）首次 macOS job 被 runner 取消，`--failed` 重跑后 4/4 success；run `49672551174`（commit `62cacd7`，v0.2.1）4/4 success
- 发布流水线：run `49671591912`（v0.2.0）success；run `49672575924`（v0.2.1）success
- 资产：`rustcatch-win64-portable-unsigned-test.zip`，v0.2.1 为 210,372,817 bytes，SHA-256 `3a29985857bfc2525f45277d730d26a0c2a813d0dd9918cad39c2c179d97c95e`
- Release 页：https://github.com/northwaterzuma/geminirustidm/releases/tag/v0.2.1

## 落地内容

- `mdm-ipc::commands`：15 条总线命令 + 6 条元命令的单一命令表；`schema --json`、CLI 解析、dispatcher 校验、文档同步测试同源。
- `AppCore`：GUI / CLI / 扩展桥接共用的唯一状态写入者；`AppService` 后台线程处理 worker 事件、节流刷盘与命名管道请求，删掉 150ms 轮询。
- 持久化：`tasks.json` + `.bak` + `settings.json` 原子写；状态变更立即落盘、字节进度 3 秒节流；启动恢复 `Running→Paused`、`HandoffPending→Failed`；计数器与幂等索引不丢失。
- worker：`WorkerHandle::cancel` 终止 yt-dlp 进程树；`Completed` 带回成品路径写入 `owned_artifact_paths`。
- 安全：`delete-files --dry-run` 返回 `{task_id, files:[{path, exists, size}], action}`，`--yes` 才执行，优先移入系统回收站；`remove` 只删记录。
- 运行形态：单实例锁、`--background` 隐藏窗口（Win32 直接隐藏，避免 eframe 首帧复显）、托盘显示/退出、第二实例唤出、`--headless`。
- 删除 `crates/mcp` 假实现，发布包不再含 `rustcatch-mcp.exe`；发布包根目录新增 `CLI.md`。

## 验证

- `cargo test --workspace --no-fail-fast` 全绿（mdm-app lib 33 passed，CLI 4 + headless E2E 1 + doc-sync 2，其余 crate 通过）。
- headless 进程 E2E（真实管道 + 真进程）：`status / settings get,set / add / add --dry-run / 幂等重放 / list / show / cancel / remove --dry-run / remove / logs / shutdown`，重启后任务与设置保留、计数器不复用；随后注入成品路径验证 `delete-files --dry-run` → 无 `--yes` 拒绝（退出 2）→ `--yes` 文件进回收站且任务记录保留。
- 真机下载（发布包 + 限速本地 HTTP 服务）：8MiB 与 12MiB 文件下载完成，成品落盘；观测 `tasks.json` mtime 在 14:37:24 与 14:37:27 变更、对应 `bytes_received` 从 1,572,864 增至 3,133,145，确认 **3 秒节流生效**；`pause task-2` 后任务为 `Paused`、`attempt_id` 清空、`tasklist` 无残留 `yt-dlp.exe`。
- 后台窗口：枚举 Win32 窗口确认 `RustCatch Download Manager` 主窗口在 `--background` 下 `IsWindowVisible=False`，CLI `status` 在隐藏状态下正常；再次启动 `rustcatch.exe --background` 输出“已在运行，已唤出主窗口”并退出 0，主窗口变为可见。
- 发布包核对：根目录含 `CLI.md`（8,734 B）、`COMPONENT_LOCK.json`、`rustcatch.exe`、`rustcatch-cli.exe`、`rustcatch-nmhost.exe`、`extension/`、`components/`；无 `rustcatch-mcp.exe`。
- v0.2.1 发布包实测：`status.version=0.2.0`（workspace 版本号；CLI 版本与包标签不同属正常，Cargo.toml 包版本为 0.2.0），`add → wait task-1 --timeout-secs 30` **4 秒退出 0**（v0.2.0 中该命令会误超时，已在 v0.2.1 修复），`show` 返回 `Completed / 1,048,576 B`，`delete-files --dry-run` 与 `--yes` 正常，`shutdown` 成功。

## 证据边界

- 托盘右键菜单的“显示/退出”未逐项人工点击；已验证同一入口的第二实例 `show-window` 命令路径与主窗口显隐。
- 下载源用本地 HTTP 服务（真实组件 yt-dlp/ffmpeg 走完整流程）；未重放已过期的 xet.tech 签名 URL。
- 改动二（egui 视觉重排、系统微软雅黑字体策略）尚未开始，本期未做 UI 样式改动。
- v0.2.0 的 `wait` 缺陷与 `--background` 首帧复显缺陷均在 v0.2.1 修复；以 v0.2.1 为准。
