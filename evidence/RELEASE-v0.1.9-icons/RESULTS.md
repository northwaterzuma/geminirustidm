# v0.1.9 图标接入验证结果

- 提交：`8f8a881`（图标）、`dee5fb0`（release.yml ffmpeg 资产解析修复）
- 标签：`v0.1.9`
- 主 CI：run `49546097042`，4/4 jobs success（Contract / Ubuntu / Windows / macOS）
- 发布流水线：run `49546135718`，success
- Release 页：https://github.com/northwaterzuma/geminirustidm/releases/tag/v0.1.9
- 资产：`rustcatch-win64-portable-unsigned-test.zip`，212,288,971 bytes，SHA-256 `2863e792307f6878c7af660ae163ce5fcad1d0a17e77c5ead9d144ab94b345ee`

## 改动

- 扩展：`extension/icon-{16,32,48,128}.png`；`manifest.json` 增加 `icons` + `action.default_icon`；`popup.html` 标题显示 32px 图标。
- 桌面：`assets/icons/{icon-64,256,512,1024}.png`、`app.ico`（16/24/32/48/64/128/256 七档）、`app.icns`。
- `crates/app/build.rs`：Windows 下用 `embed-resource = "3"` 嵌入 `app.ico`（本机 gnu 走 windres，CI MSVC 走 rc.exe）。
- `crates/app/src/main.rs`：`image` 解码 `icon-256.png` 经 `ViewportBuilder::with_icon` 设置窗口/任务栏图标。

## 验证

- 本机 `cargo build -p mdm-app --bin rustcatch` 通过；PE `.rsrc` 资源类型 `[3, 14]`，7 个 PNG 图标条目。
- 本机 `cargo test --workspace --no-fail-fast`：全部通过。
- 发布 zip 核对：扩展 4 个图标 + manifest `icons`/`action.default_icon` 正确；`rustcatch.exe` 资源类型 `[3, 14]`、7 个 PNG；抖音插件仍在包内。

## 附带修复

首次 v0.1.9 发布失败：BtbN/FFmpeg-Builds 将每日 autobuild 也标为非 prerelease，`/releases/latest` 返回 autobuild（资产名 `ffmpeg-n9.1-36-g6a99270c64-win64-gpl-9.1.zip`，不匹配 `-latest-` 正则）。改为固定请求 `/releases/tags/latest`，并保留最近 10 个发布的正则回退。

## 证据边界

- 窗口/任务栏图标、扩展工具栏图标实际显示需用户用 v0.1.9 包目测确认。
- `assets/icons/app.icns` 已入库，但 CI 只产出 Windows portable zip，未构建 macOS `.app`，icns 暂未打包。
