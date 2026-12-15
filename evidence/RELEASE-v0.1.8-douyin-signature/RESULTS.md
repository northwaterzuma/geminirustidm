# v0.1.8 抖音 403 / Fresh cookies 修复验证结果

- 提交：`f42c268 fix(douyin): sign aweme/detail requests via bundled yt-dlp plugin`
- 标签：`v0.1.8`
- 发布流水线：run `49538161186`，success（Windows x64 Portable & Extension Bundle）
- 主 CI：run `49538134794`，4/4 jobs success（Contract / Ubuntu / Windows 一次通过；macOS 首次因 runner 排队被 GitHub 取消，rerun 后 success）
- Release 页：https://github.com/northwaterzuma/geminirustidm/releases/tag/v0.1.8
- 资产：`rustcatch-win64-portable-unsigned-test.zip`，212,021,867 bytes，SHA-256 `6d0fc3079f7db73910a461d09372dbdf3dc24ad1eb241b40602ffb49ccf913d7`

## 用户报告与根因

用户下载 `https://www.douyin.com/video/7716620945615539497` 报：

```
yt-dlp failed: Fresh cookies (not necessarily logged in) are needed
错误码: NetworkError
```

用 yt-dlp 2026.12.12 实测复现：

- 无 Cookie：`WARNING: [Douyin] ... Failed to download web detail JSON: HTTP Error 403: Forbidden` → `ERROR: [Douyin] ... Fresh cookies (not necessarily logged in) are needed`。
- 直接按字节 `POST https://www.douyin.com/ttwid/register` + 首页 `x-tt-trace-host` + `md5(uifid_timestamp_SALT_urlencoded_query)` 生成 `x-secsdk-web-signature`（上游 PR yt-dlp/yt-dlp#17826 的算法，`aid=6383`）：HTTP 200，返回 `aweme_detail`，`bit_rate` 19 档，视频标题「别再分不清型号了！一个视频看懂 2026 珠海航展…」。
- 结论：缺的是请求签名，不是浏览器 Cookie；原错误分类兜底到 `Network` 是误报。

## 修复

1. `extras/yt-dlp-plugins/rustcatch/yt_dlp_plugins/extractor/rustcatch_douyin.py`：yt-dlp 提取器插件，继承内置 `DouyinIE`，实现自动取 `ttwid` / `passport_csrf_token` / `uifid` 并签名 `aweme/detail` 查询；失败时抛出 `aweme detail unavailable ... signature scheme` 线索文案。
2. `crates/tools/src/proc.rs`：`yt-dlp.exe` 同级存在 `plugins/` 时追加 `--plugin-dirs <绝对路径>`；无该目录时不加参数（单测覆盖两种情况）。
3. `.github/workflows/release.yml`：打包时复制 `extras/yt-dlp-plugins/*` 到 `components/yt-dlp/plugins/`。
4. `crates/tools/src/ytdlp_errors.rs`：新增 `CookiesRequired` 分类（→ `ErrorCode::AuthRequired`，不重试），`ErrorDetail.message` 附带 stderr 最后一条 `ERROR:` 摘要（≤240 字符）；`ExtractorChanged` 增加签名方案失效文案匹配。
5. `docs/YOUTUBE_ERROR_MAP.md`：同步 13 类映射。

## 验证证据

本机（Windows，`CARGO_TARGET_DIR=C:/Users/admin/rc-target`）：

- `cargo test --workspace --no-fail-fast`：全部通过，含新增 `test_fresh_cookies_is_actionable_not_network`、`test_ytdlp_command_passes_plugin_dirs_when_plugins_exist`。
- 插件加载（`--verbose`）：`Extractor Plugins: DouyinIE`、`Plugin directories: ...\components\yt-dlp\plugins\rustcatch\yt_dlp_plugins`。
- 模拟发布目录 `--simulate --print "%(title).40s | %(resolution)s | %(ext)s"` → `1920x1080 | mp4`。
- 实际下载：`19.82 MiB / 1920x1080 / h265 / mp4`，零 Cookie、零登录。
- 从官方 v0.1.8 zip 解出 `components/yt-dlp/` 后同样跑通：`1920x1080 | mp4`；zip 内插件文件 3,943 B，含 `class DouyinIE` 与 salt `A96D855A08C0A9707F8BEF0D9A527E4E`。

## 证据边界

- 插件依赖 `yt_dlp.extractor.tiktok.DouyinIE` 私有方法（`_parse_aweme_video_app` 等）与抖音当前签名算法；上游合并修复或抖音改签名后需同步更新插件。
- 桌面端 GUI 实际点击下载由打包后的 `rustcatch.exe` 走同一 `build_ytdlp_command` + 同一 yt-dlp 组件目录，未在本机跑 GUI 目测（本机无完整运行组件包），需用户用 v0.1.8 包确认。
