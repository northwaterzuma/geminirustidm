# v0.1.11 嗅探带签名 HLS 媒体并透传浏览器请求头验证结果

- 提交：`65c83e4`
- 标签：`v0.1.11`
- 主 CI：run `49556741298`，4/4 jobs success（Contract / Windows / Ubuntu / macOS）
- 发布流水线：run `49556753528`，success
- Release 页：https://github.com/northwaterzuma/geminirustidm/releases/tag/v0.1.11
- 资产：`rustcatch-win64-portable-unsigned-test.zip`，211,931,467 bytes，SHA-256 `34f1918bdbb6b7f9489bfc27e8286c742a8fe590a1336658b6baf7ab2c409c1b`

## 问题

用户截图：扩展/桌面端拿到的地址与 IDM 相同（小鹅通 `encrypt-k-vod.xet.tech/.../playlist_eof.m3u8`），IDM 能下，RustCatch 下载不动。

根因：

1. 桌面端只拿到「页面 URL」或截断/裸 `playlist_eof.m3u8`（缺 `?sign=&t=&us=&time=&uuid=`）→ 站点返回 `403 missing parameter t` / `t info expired`；旧错误分类把 403 归为 `Network` 可重试，界面只显示通用分类，看起来就是一直卡着。
2. 旧扩展没有媒体请求嗅探，只有 `chrome.downloads.onCreated` 直链接管和悬浮按钮（只发 `page_url`），无法把带签名完整 m3u8 及 Referer/UA/Cookie 交给桌面端。

## 改动

- `crates/tools/src/proc.rs`：新增 `RequestHeaders { referer, user_agent, origin, cookie }`；`build_ytdlp_command` 追加 `--referer`、`--user-agent`、`--add-header "Origin: …"`、`--add-header "Cookie: …"`；值清洗（拒绝空值、`-` 开头、`\r\n\0`），URL 字段仅允许 http(s)。
- `crates/tools/src/ytdlp_errors.rs`：`HTTP Error 403` / `403: Forbidden` → `AuthRejected`（不可重试），文案提示「链接可能缺少签名参数或已过期，请从浏览器重新抓取完整地址，或用扩展嗅探直接发送到 RustCatch」。
- `crates/ipc/src/validation.rs`：`redact_sensitive_url` 敏感参数新增 `sign`（界面/导出显示 `sign=REDACTED`，worker 仍用原始完整 URL）。
- `crates/app/src/bridge.rs`：`media.enqueue` 支持 `media_url` / `media_kind` / `headers`；有 `media_url` 时建 `SourceSpec::Hls`（`candidate_id = sniffed-hls`）或 `SourceSpec::CapturedFile`（`sniffed-<kind>`），无则回退 `PageUrl`；`BridgeOutcome.request_headers` 透传。
- `crates/app/src/ui.rs`：`worker_headers: HashMap<task_id, RequestHeaders>`，`drain_bridge_jobs` 记录、`start_task_worker` 塞进 `StartRequest`。
- `crates/app/src/runner.rs`：`StartRequest.request_headers`；HLS 进度行按 `百分比 × 总大小` 换算已下载字节（旧逻辑把 `75.4% of ~2.51GiB` 的总大小当已下载）；过滤 yt-dlp 的 `Deprecated Feature:` 警告行。
- `extension/manifest.json`：`host_permissions: ["http://*/*", "https://*/*"]`（嗅探与 tabs 需要）。
- `extension/background.js`：`webRequest.onSendHeaders` + `onHeadersReceived` 按 `tabId` 记录 m3u8/mpd/视频/音频（忽略 `.ts/.m4s`）与 Referer/UA/Origin/Cookie，每 tab 最多 30 条；主框架导航按 `timeStamp` 清上一文档记录（保留新文档已发出的请求）；`enqueueFloatingDownload` 自动带最佳嗅探媒体与请求头；新增 `rustcatch.sniffed_media`（活动 tab 非 http 页面时回退到最近有嗅探记录的 web tab）与 `rustcatch.download_sniffed_media`。
- `extension/popup.html` / `popup.js`：新增「页面嗅探到的媒体资源」列表（类型徽标、截断 URL、每条「下载」按钮，1.5s 刷新）。
- `docs/EXTENSION_INSTALL.md`、`docs/YOUTUBE_ERROR_MAP.md`：补嗅探/权限/403 分类说明。

## 验证

- `cargo test --workspace --no-fail-fast`：全部通过（新增 `bridge_media_enqueue_with_sniffed_hls_url_uses_media_source_and_headers`、`test_ytdlp_command_passes_browser_headers_and_sanitizes_values`、`progress_line_reports_downloaded_bytes_not_total`、`test_plain_403_is_not_retryable_network_error` 等）。
- `python tests/run_offline_verification.py`：全部 PASSED；`node --check` 四个扩展脚本通过；`manifest.json` JSON 校验通过。
- Playwright Chromium 加载 `extension/` 打开本地测试页（`<video src="/media/demo.mp4">` + `fetch('/stream/playlist_eof.m3u8?sign=…&t=…&us=…')`）：悬浮按钮「下载视频」出现；popup 显示「嗅探到 2 个媒体资源」，列出 `VIDEO 127.0.0.1:8899/media/demo.mp4` 与 `HLS 127.0.0.1:8899/stream/playlist_eof.m3u8?sign=…`（完整 URL 保存在 `title`，含全部签名参数），每条带「下载」按钮；截图核对布局正常。
- 真实签名 HLS 下载语义（发布包内 yt-dlp 2026.12.12 + 本地 HTTP 服务，playlist 校验 `sign/t` 且要求 Referer 含 `rustcatch-test.local`）：
  - 带 `--referer/--user-agent/--add-header Origin/Cookie`：下载成功，`out.mp4` 11,714 B（`FixupM3u8` 完成）。
  - 不带 Referer：`HTTP Error 403: Forbidden`（命中新 403→`AuthRejected` 分类）。
- 此前用真实 xet.tech 签名 URL（从 IDM 注册表取出）经 RustCatch worker 同参数实测：`[hlsnative] Total fragments: 943`，`Destination: playlist_eof.mp4`，25s 达 75%。
- 发布 zip 核对：`extension/background.js` 28,349 B（含 `resolveSniffedMedia` / `rustcatch.sniffed_media` / `media_url`）、`popup.js` 5,093 B（含 `download_sniffed_media`）、`popup.html` 2,448 B、`manifest.json` 1,538 B（`host_permissions`）、`rustcatch.exe` 8,859,648 B（含 `sniffed-`、`media_url`、403 文案、`Deprecated Feature:`、`CapturedFile`）、`rustcatch-nmhost.exe` 1,138,176 B；抖音签名插件 `components/yt-dlp/plugins/rustcatch/yt_dlp_plugins/extractor/rustcatch_douyin.py` 仍在包内。

## 证据边界

- 扩展嗅探 → Native Host → 桌面桥接 → worker 整链的点击落盘未在真机 GUI 点过；需用户换 v0.1.11 包、重新加载 `extension/`（会提示读取所有网站数据权限）、打开小鹅通页面播放视频后在扩展面板点 HLS 条目「下载」确认。
- 真实 xet.tech 签名 URL 有过期时间，无法在发布后重放；发布包验证用的是本地签名 HLS 服务 + 真实 yt-dlp。
- 嗅探依赖 `webRequest`，只能看到页面实际发出的媒体请求；若播放器只走 `blob:`/MSE 且未发出可下载的 m3u8/mp4 请求，列表可能为空。
