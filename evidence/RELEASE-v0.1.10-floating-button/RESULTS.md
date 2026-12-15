# v0.1.10 微博短链恢复 + 网页悬浮下载按钮验证结果

- 提交：`4d5cd1c`
- 标签：`v0.1.10`
- 主 CI：run `49550274301`，4/4 jobs success（Contract / Ubuntu / Windows / macOS）
- 发布流水线：run `49550283127`，success
- Release 页：https://github.com/northwaterzuma/geminirustidm/releases/tag/v0.1.10
- 资产：`rustcatch-win64-portable-unsigned-test.zip`，212,292,919 bytes，SHA-256 `cad8e7e43a8fad81780f67984c46f7a6b2b778ce70961f31f488adc735b5a301`

## 改动

- `crates/tools/src/video.rs`：`extract_weibo_visitor_target` 支持从任意行（含 stderr 的 `ERROR: Unsupported URL: <gate>`）识别微博访客网关并解析 `url=` 真实地址。
- `crates/app/src/runner.rs`：失败恢复同时扫 stdout/stderr；输出模板改为 `<stem>.%(ext)s`，落盘带正确扩展名。
- `crates/app/src/bridge.rs` + `crates/nmhost/src/lib.rs` + `crates/app/src/ui.rs`：新增 `media.enqueue` 桥接 op，页面 URL 直接建任务并启动 worker。
- `extension/video.js`：页面有可播放 `<video>` 时右下角显示「下载视频」悬浮按钮（Shadow DOM，仅顶层 frame）。
- `extension/background.js` / `popup.js`：`rustcatch.floating_download` → `media.enqueue`，结果文案与徽标。

## 验证

- `cargo test --workspace --no-fail-fast`：全部通过（含 3 个新增测试）。
- `python tests/run_offline_verification.py`：全部 PASSED。
- `node --check extension/{background,video,popup}.js`：通过。
- 真实 worker 探针跑 `http://t.cn/AXQ4gSgp`：自动还原访客网关后下载成功，输出 `AXQ4gSgp.mp4`，65,619,886 B，音轨有。
- Playwright Chromium 加载 `extension/` 打开微博视频页：2.5s 内显示 `#rustcatch-floating-bar-host`，按钮「下载视频」，页面 `<video>` readyState=4、910×512，截图核对位于右下角。
- 发布 zip 核对：`extension/video.js` 6,103 B、`background.js` 20,157 B、`popup.js` 2,185 B、`manifest.json` 1,547 B、`rustcatch.exe` 8,824,832 B、`rustcatch-nmhost.exe` 1,136,640 B（已重编）；抖音插件仍在包内。

## 证据边界

- 悬浮按钮点击后经 Native Host → 桌面桥接 → worker 的整链在单元测试与桥接测试覆盖；真机 GUI 点击落盘需用户换 v0.1.10 包并重载 `extension/` 后确认。
- 悬浮按钮仅在顶层 frame 存在 `<video>` 时显示；视频位于跨域 iframe 的站点不会出现按钮。
