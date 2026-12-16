# RustCatch 交接文档：踩过的坑、最终方案与注意事项

> 这不是流水账。版本 commit / CI run / SHA-256 见 `HANDOFF.md` 与 `evidence/*/RESULTS.md`。
> 本文只回答三件事：**坑在哪、最终怎么解的、接手后要注意什么**。
>
> 整理时间：2026-12-16　定版：**v0.2.6**（`rustcatch/dev-v1`）

---

## 0. 当前定版速查

| 项 | 值 |
|---|---|
| 仓库 | `https://github.com/northwaterzuma/geminirustidm` |
| 分支 | `rustcatch/dev-v1` |
| 功能定版提交 | `0da1c2c`（日志移到 exe 目录） |
| tag | `v0.2.6` |
| CI / Release | `49729525099` 4/4 success / `49730418343` success |
| 发布包 | `rustcatch-win64-portable-unsigned-test.zip`，210,423,896 B |
| SHA-256 | `024b938b5d4b61e0d3cd8925157a29a744c95d82eae4e100ee3e744aeedfc109` |
| 包内 exe | `rustcatch.exe` 7,358,464 B（MSVC） |
| 组件锁 | `resolved_verified`（CI 解析真实组件并核验哈希） |
| 关键文档 | `docs/CLI.md`（命令/日志）、`docs/YOUTUBE_ERROR_MAP.md`（错误映射）、`docs/EXTENSION_INSTALL.md` |

**v0.2.4 / v0.2.5 已作废**（日志位置错误 / 脱敏 bug），只用 v0.2.6。

---

## 1. 构建与本机环境坑

| # | 坑 | 根因 | 最终解法 |
|---|---|---|---|
| 1 | `cargo: command not found` | `~/.cargo/bin` 不在 PATH | 每条 cargo 命令前 `export PATH="/c/Users/admin/.cargo/bin:/c/Users/admin/.mingw64/bin:$PATH"` |
| 2 | `NotAttempted("windres")`、build.rs 崩 | `windres.exe` 在 `~/.mingw64/bin`，不在 rustup 工具链里；Windows SDK 的 `rc.exe` 没装 | 同上 PATH；`embed-resource` v3 在 GNU target 只走 windres |
| 3 | `os error 5` / rustc 在 incremental 路径 ICE | 沙箱拦 `target/` 下构建写入 | `export CARGO_INCREMENTAL=0`；`dangerouslyDisableSandbox` 绕不开；测试加 `--no-fail-fast` |
| 4 | 含空格路径下 dlltool 失败 | 工作区路径 `WorkBuddy AI` 带空格 | `CARGO_TARGET_DIR=C:/Users/admin/rc-target`（无空格） |
| 5 | 本地 exe 体积 17MB，发布包 7.3MB，以为膨胀 | 本机 GNU target vs CI MSVC，不是同一工具链 | 同工具链对比才有意义：v0.2.1 基线 18,924,375 B → v0.2.2 16,987,001 B（-10.2%） |
| 6 | 本地跑下载必报 `ToolUnavailable` / `unresolved_do_not_execute` | 仓库根 `COMPONENT_LOCK.json` 是未解析占位符；CI 才会解析成 `resolved_verified` | **复现下载问题一律用发布包**，不能用本地 `target/release` |
| 7 | `PrintWindow` 截图缺右侧面板/状态栏，`SetForegroundWindow` 常被浏览器遮挡 | eframe/glow 是 OpenGL 窗口，PrintWindow 不可靠 | 用真实桌面会话目视复核；截图当证据边界写清楚，别当完整证据 |

---

## 2. 字体 / UI / 高 DPI 坑

| # | 坑 | 根因 | 最终解法 |
|---|---|---|---|
| 8 | 中文全是方框 □□ | ① egui 默认字体 ProggyClean 无 CJK；② `fonts.rs` 写了 `install_chinese_font` 但 `main.rs` 从未调用 | Windows 运行时加载系统 `msyh.ttc`/`msyhbd.ttc`；**首帧前实际调用**安装函数；删掉 2.1MB 内嵌 Noto（体积 -10.2%） |
| 9 | 150% 缩放下右侧详情/底部状态栏被裁、工具栏溢出 | 进程 DPI-unaware：winit 把 viewport 当物理像素，egui 仍按 ppu=1.5 放大 framebuffer | `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)` + 首帧 `ctx.set_zoom_factor(1.0/native_ppu)`。**只设 `set_pixels_per_point(1.0)` 会被 eframe 每帧覆盖，无效**；`with_clamp_size_to_monitor_size` 也不解决 |
| 10 | DPI-unaware 时 `GetDeviceCaps(LOGPIXELSX)` / `GetSystemMetrics` 返回 96 / 1280 | 系统给未感知进程的是虚拟化值 | 从 `ctx.native_pixels_per_point()` 拿真实缩放，别用 Win32 推算 |
| 11 | 分隔栏拖不动 | `SidePanel::exact_width` = min/max 锁死 | 改 `resizable(true)` + `default_width/min_width/max_width`（左 156/120/280，右 228/180/380） |
| 12 | 表格右侧被挤出窗口 | 5 列最小宽合计 646pt，中央区只有 338pt | 压缩到 396pt；工具栏改 `horizontal_wrapped` |
| 13 | 齐哥嫌窗口太大 | 1024×640 对标 IDM 偏大 | 改 900×560（min 680×400），实测外框 915×597 |

---

## 3. 下载链路坑

| # | 坑 | 根因 | 最终解法 |
|---|---|---|---|
| 14 | 任务 `Running | 0 B` 但永不下载 | 命令总线只有消费端 `apply_worker_event`，全工程无 `Command::spawn`；`build_ytdlp_command` 等纯函数只被测试调用 | 新增 `runner.rs` 后台 worker：组件闸门 → 受控 argv → 启动 yt-dlp → 独立消费 stdout/stderr → 发 `WorkerEvent` |
| 15 | 输出文件无扩展名，Windows 双击打不开 | `output_template` 没带 `%(ext)s` | 模板改 `<out_dir>/<stem>.%(ext)s`；`finalize_output` 按 stem 扫目录选成品 |
| 16 | 用户说「没声音」 | 打开的是 `*.f399.mp4` 纯视频分片；真正合并成品 `.webm` 含 av1+opus；`--keep-video` 让分片残留 | `finalize_output` 用包内 ffprobe 校验音轨，删 `<stem>.f<digits>.*` 分片，日志输出成品绝对路径 |
| 17 | 默认下载到 exe 根目录 | 空 `output_dir` 时模板返回裸文件名，worker cwd 就是 exe 目录 | `resolve_output_dir` 默认 `<exe>/Downloads/`，UI 预填 |
| 18 | 微博短链 `Unsupported URL`，被误分类 `NetworkError` | `t.cn` → `passport.weibo.com/visitor/visitor?...&url=<真实地址>` 网关；yt-dlp 吃网关页失败；恢复逻辑只扫 stdout | 从任意日志行（含 stderr `ERROR: Unsupported URL:`）解析 `url=` 还原真实地址，校验 host 必须是 weibo.com 及子域，同 argv 重试一次 |
| 19 | 抖音报 `Fresh cookies (not necessarily logged in)` | 不是缺 Cookie，是缺 `x-secsdk-web-signature` 签名 + `aid=6383`。yt-dlp 内置 `DouyinIE` 发未签名请求 | 自写提取器插件 `extras/yt-dlp-plugins/.../rustcatch_douyin.py`，release 时复制到 `components/yt-dlp/plugins/`，受控 argv 加 `--plugin-dirs <绝对路径>`；实测零 Cookie 下载 19.82MiB/1080p 成功 |
| 20 | 小鹅通「IDM 能下、RustCatch 不动」 | 拿到的是裸 m3u8（缺 `?sign=&t=&us=...`）→ 403；403 被误分类 `NetworkError` 可重试，界面表现为卡住 | 扩展用 `webRequest` 嗅探完整签名 URL + Referer/UA/Origin/Cookie，`media.enqueue` 透传；403 → `AuthRejected` 不可重试 |
| 21 | YouTube Shorts 403，`Requested format is not available`，只剩 storyboard | ① `--js-runtimes deno:<path>` 必须是 **Windows 原生绝对路径**，否则静默报「No supported JavaScript runtime」；② 玩家 API 对该出口返回 403；③ 浏览器能播靠浏览器内会话+PO token，yt-dlp 不共享 | 绝对路径已修；**站点 403 无程序侧解**。交付研判日志，不承诺 YouTube 一定能下 |
| 22 | 浏览器能播、程序 403，怀疑同一身份 | worker 用 `env_clear()` 启动 yt-dlp，且 relay proxy 传空串 → **程序直连**；浏览器走 clash-verge `127.0.0.1:7897` | 不是同一身份。日志 `meta.network` 记录 `direct_connection=true`、`child_env_cleared=true`、系统代理与环境变量代理，一眼可判 |

---

## 4. 日志坑（最近一批）

| # | 坑 | 根因 | 最终解法 |
|---|---|---|---|
| 23 | 日志只在 500 行内存环，重启清空 | UI 便利设施，不落盘 | 双轨：`state/rustcatch.log` 记应用事件；`SiteLog` 记站点对话 |
| 24 | AI 无法研判失败点 | yt-dlp 原始 stdout/stderr 未完整落盘 | `site_log.rs`：每次下载一个 JSONL 会话文件，四类行 `meta/stdout/stderr/result`，`SiteLogOutcome` Drop guard 保证所有退出路径写 result |
| 25 | 日志目录放错位置 | 误解为 `<state_dir>/logs/` | 齐哥要的是**像下载文件一样放程序目录** → `<exe 目录>/logs/`。`service.rs` 传 `install_root()` 给 worker |
| 26 | 路径变成 `logs/logs/` | `spawn_worker_with_log_dir` 传了 `state_dir/logs`，`SiteLog::open` 内部又 join 一次 `LOG_DIR_NAME` | 传根目录（`install_root()`），由 `SiteLog::open` 统一追加 `logs` |
| 27 | Cookie 值泄露进日志（**安全问题**） | `redact_header` 只吞到第一个空格，`Cookie: session=abc123 --url ...` 留下 `abc123` | 吞到下一个 argv flag（` --`）或行尾；v0.2.4 包带此 bug 已作废 |
| 28 | CI 红着就发了 release | v0.2.4 先打 tag 后等 CI，结果三平台测试失败 | **必须 CI 4/4 全绿再打 tag**；v0.2.5/v0.2.6 都按此流程 |

---

## 5. 发布流程坑

| # | 坑 | 解法 |
|---|---|---|
| 29 | FFmpeg 资产解析拿到 autobuild 而非正式包 | 改从 `/releases/tags/latest` 取，并加最近 10 个发布的正则回退 |
| 30 | macOS runner 排队超时导致 CI 假红 | `gh run rerun --failed`，别当成代码问题 |
| 31 | 早期用强推 tag 重发版本 | 现在用递增 tag（v0.2.4→v0.2.5→v0.2.6），不 force push |
| 32 | 本地 GNU 数字当发布包数字汇报 | MSVC 资产以 CI / 下载后实测为准 |

---

## 6. 最终架构（v0.2.6）

```
浏览器扩展 ──connectNative──> rustcatch-nmhost ──命名管道──> AppService(后台线程)
                                                              │
GUI(egui) ───────────────────────────────────────────────────>│
CLI ──────────────────────────────────────────────────────────>│
                                                        AppCore（唯一写入者）
                                                              │
                        StateStore(tasks.json/.bak/settings.json)  ← state 目录
                        WorkerHandle → runner 线程 → yt-dlp（受控 argv）
                                                              │
                        SiteLog → <exe>/logs/*.jsonl               ← 程序目录
```

**受控 yt-dlp 调用**（`crates/tools/src/proc.rs::build_ytdlp_command`）目前带：
`--ignore-config --no-playlist --newline --no-exec --keep-video --concurrent-fragments 4
 --ffmpeg-location <dir> [--plugin-dirs <abs>] [--proxy <relay>] [--referer/--user-agent/--add-header Origin/Cookie]
 --js-runtimes deno:<abs> -f <format> -o <template> -- <url>`
子进程 `env_clear()`，只保留 `SystemRoot/TEMP/TMP/DENO_INSTALL_ROOT/NO_COLOR`。

**两套日志，别混：**

| 位置 | 内容 | 谁写 |
|---|---|---|
| `<state_dir>/rustcatch.log` | 应用事件、进度、错误分类（JSON 行） | `AppCore::push_log` |
| `<exe 目录>/logs/session-*.jsonl` | 与网站对话全量：meta/stdout/stderr/result | `SiteLog`（worker 线程直写） |
| `<exe 目录>/logs/index.jsonl` | 每次会话 meta+result 摘要 | `SiteLog` |
| `<exe 目录>/logs/README.txt` | 目录说明 | `SiteLog` |

**meta.network 关键字段**：`process_env.HTTP(S)_PROXY/ALL_PROXY`、`system_proxy.enabled/server`、`yt_dlp_proxy_arg`、`child_env_cleared`、`direct_connection`。

---

## 7. 注意事项清单

### 必做

1. **构建三件套**：`export PATH="...cargo/bin:...mingw64/bin:$PATH"` + `export CARGO_INCREMENTAL=0` + `CARGO_TARGET_DIR=C:/Users/admin/rc-target`。
2. **测试**：`cargo test --workspace --no-fail-fast`；本机只能 GNU target，CI 才是 MSVC 准绳。
3. **复现下载/日志问题**：下载**发布包**，解压到无空格路径，起 `--headless --state-dir <临时目录>`，用 `rustcatch-cli` 加相同环境变量（`RUSTCATCH_BRIDGE_DIR` / `RUSTCATCH_BRIDGE_ENDPOINT` / `RUSTCATCH_STATE_DIR`）提交任务。
4. **发布顺序**：本地测试全绿 → push → **CI 4/4 绿** → 打递增 tag → 等 Release → 下载包核对 SHA-256 与包内文件 → 真机跑一次。
5. **AI 排查要日志**：给用户说 `<程序目录>/logs/` 整个文件夹，不要只截界面。

### 禁止 / 别踩

- ❌ 别拿本地 `target/release` 复现站点下载（组件闸门拦，必失败）。
- ❌ 别用 `set_pixels_per_point(1.0)` 修 DPI（被 eframe 覆盖）；别用 `GetDeviceCaps` 推算逻辑尺寸。
- ❌ 别把 `deno:` 路径写成 `/c/Users/...` 或相对路径，必须 `C:\...` 绝对路径。
- ❌ 别把 403 说成「程序 bug」或承诺能修好；站点反爬只能给研判能力。
- ❌ 别把 Cookie/Authorization 原值写进任何日志；新加日志字段先过 `redact()`。
- ❌ 别在 CI 红时打 release tag。
- ❌ 别把 Python `tests/run_offline_verification.py` 当产品测试证据（它只模拟协议，不调 Rust）。
- ❌ 别把 needs_env 门槛写成通过（GUI 真机、浏览器扩展实际拦截、YouTube 授权样本、安装签名、FTPS/AD 受控域、macOS/Linux 桌面行为）。

### 已知边界 / 待确认

- YouTube 视频流 403（站点侧）；`--cookies-from-browser` 在浏览器运行时锁库失败，需用户用扩展导出 Netscape Cookie 文件走 `--cookie-file` 才能进一步判断。
- 抖音插件依赖 `yt_dlp.extractor.tiktok.DouyinIE` 私有方法与当前签名算法；上游合并 PR #17826 或抖音改签名后需同步更新。
- 扩展悬浮按钮只在顶层 frame 有 `<video>` 时出现；跨域 iframe 里的视频不会显示。
- `PrintWindow` 抓不到 OpenGL 窗口完整布局；右侧详情/底部状态栏通过齐哥目视确认「在但显示不全」，已改可拖动面板解决。
- `assets/icons/app.icns` 已入库但当前 CI 不构建 macOS `.app` 包，暂未生效。
- 日志只追加不轮转，长期运行需手动清理 `<exe>/logs/`。

---

## 8. 版本演进一句话索引

| 版本 | 一句话 |
|---|---|
| v0.1.3 | 组件随包分发，CI 解析真实哈希，`resolved_verified`，解 `ToolUnavailable` |
| v0.1.4 | 音轨校验+删分片、默认 `Downloads/`、分类过滤 |
| v0.1.5 | 微博访客网关跳转还原 |
| v0.1.7 | 浏览器接管（扩展 + native host + 本地桥接） |
| v0.1.8 | 抖音签名插件，零 Cookie 下载 |
| v0.1.9 | 应用图标接入 exe/窗口/扩展 |
| v0.1.10 | 微博悬浮下载按钮 |
| v0.1.11 | 嗅探带签名 HLS + 透传浏览器请求头 |
| v0.2.0/0.2.1 | 命令总线 + CLI + 持久化 + 单实例/托盘/headless |
| v0.2.2 | egui 视觉重排、系统字体、DPI/布局修复，体积 -10.2% |
| v0.2.3 | v3 图标、可拖面板、小窗口、应用日志落盘、打开所在文件夹 |
| v0.2.4→0.2.5 | 站点对话日志目录；脱敏 bug 修复重发 |
| **v0.2.6** | **日志移到 exe 目录（当前定版）** |
