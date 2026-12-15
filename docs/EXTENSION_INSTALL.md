# 正式单扩展打包、安装与共存说明 (EXTENSION_INSTALL - P2-T04)

- **目录位置**：`extension/`（MV3：`manifest.json`, `background.js`, `page.js`, `video.js`, `popup.html`, `popup.js`）。
- **固定扩展 ID**：`manifest.json` 内嵌 `"key"`（RSA 公钥），解压加载到任意目录 ID 都固定为
  `kenhlkfjpkgpgkckkfakmjbiilfpjkaj`，与 `mdm_ipc::RUSTCATCH_EXTENSION_ID` 一致。
- **安装步骤**：
  1. 解压发布包（含 `rustcatch.exe`、`rustcatch-cli.exe`、`rustcatch-nmhost.exe`、`extension/`、`components/`）。
  2. 在该目录运行 `rustcatch-cli.exe register-host`：写入
     `%LOCALAPPDATA%\RustCatch\NativeMessagingHosts\com.rustcatch.bridge.json`
     （`path` 指向同目录 `rustcatch-nmhost.exe`，`allowed_origins` 仅含上述固定 ID），并写
     `HKCU\Software\Google\Chrome\NativeMessagingHosts\com.rustcatch.bridge` 与
     `HKCU\Software\Microsoft\Edge\NativeMessagingHosts\com.rustcatch.bridge`。
     撤销用 `rustcatch-cli.exe unregister-host`。
  3. Chrome / Edge 打开扩展管理页 → 打开「开发者模式」→「加载已解压的扩展程序」→ 选 `extension/` 目录。
  4. 启动 `rustcatch.exe`：桌面端启动本地桥接（Windows 命名管道 `\\.\pipe\rustcatch-bridge-v1`，
     每次启动生成随机令牌写入 `%LOCALAPPDATA%\RustCatch\bridge-token`）。
  5. 点击直链下载（`.zip/.7z/.rar/.iso/.exe/.msi/.pdf/.mp4/.mkv/.webm/.mp3/...`，完整清单见
     `background.js` 的 `KNOWN_REPLAYABLE_EXTENSIONS`）。
  6. 打开带 `<video>` 的网页（如微博视频页），右下角出现蓝色悬浮按钮「下载视频」；点击后扩展把
     **嗅探到的媒体地址**（无嗅探结果时回退为页面 URL）经 Native Host 以 `media.enqueue` 转给桌面端，
     桌面端建任务并立刻用 yt-dlp 下载。桌面端未运行或桥接不可用时按钮提示「发送失败：…」。
  7. 点扩展图标打开面板：「页面嗅探到的媒体资源」列出当前标签页嗅探到的 HLS（`.m3u8`）/DASH（`.mpd`）/
     视频/音频请求，点对应条目的「下载」即把该条**完整带签名参数的 URL** 连同 Referer / User-Agent /
     Origin / Cookie 发给桌面端（`SourceSpec::Hls` / `CapturedFile`，yt-dlp 追加 `--referer`、
     `--user-agent`、`--add-header`）。先播放视频让页面发出 m3u8/mp4 请求，列表才会出现条目；
     面板每 1.5 秒刷新一次。
- **权限说明**：`manifest.json` 使用 `host_permissions: ["http://*/*", "https://*/*"]`（`webRequest`
  嗅探与 `tabs` 需要）；Chrome/Edge 重载扩展时会提示读取所有网站数据，属预期。
- **接管流程**：`chrome.downloads.onCreated` → 暂停浏览器下载 → `handoff.prepare`（桌面端返回持久
  `HandoffPending`）→ 取消并确认浏览器下载 → `handoff.commit`（桌面端 `Queued` 后立即 `Resume` 并交给
  worker 用 yt-dlp 下载到 `Downloads/`）。
- **媒体页悬浮按钮**：`extension/video.js` 仅在顶层 frame 且页面存在可播放 `<video>`（`readyState>0` /
  有 `src` / 尺寸 ≥120×80）时注入 Shadow DOM 胶囊按钮；点击 → `chrome.runtime.sendMessage`
  `{type:"rustcatch.floating_download", pageUrl, title}` → `background.js::enqueueFloatingDownload`
  → 自动带上该标签页嗅探到的最佳媒体（优先级 HLS > DASH > video > audio）与请求头 → Native Host
  `media.enqueue` → 桌面本地桥接 `process_bridge_envelope` 建任务并启动 worker。
  文件名提示由页面标题生成（去非法字符、截 80 字符，非媒体扩展名统一补 `.mp4`）。
- **资源嗅探**：`background.js` 用 `chrome.webRequest.onSendHeaders` / `onHeadersReceived` 按 `tabId`
  记录 `.m3u8` / `.mpd` / 视频 / 音频请求（忽略 `.ts` / `.m4s` 分片），每条最多保留 30 条，保存
  Referer / User-Agent / Origin / Cookie；主框架导航提交时按时间戳清掉上一文档的记录（保留新文档
  已发出的请求），标签关闭时清空。
- **失败回退**：Native Host 未注册/桌面程序未运行/`prepare` 被拒 → 恢复浏览器下载；`commit` 被拒 →
  恢复浏览器下载；`blob:`/`data:`/POST 下载不拦截，保留在浏览器。
- **扩展面板**：点击扩展图标显示 Native Host 认证状态、桌面程序是否在线、最近一次接管结果，以及
  「页面嗅探到的媒体资源」列表（每条带类型徽标、截断的 URL 与「下载」按钮）。
- **单扩展独立运行**：不依赖外部猫抓扩展；若同时安装猫抓，可在设置中显式开启 API 桥接而不产生重复接管。
