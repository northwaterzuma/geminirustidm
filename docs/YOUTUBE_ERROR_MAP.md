# YouTube 管线与错误分类映射表 (YOUTUBE_ERROR_MAP - P3-T01)

- **模块位置**：`crates/tools/src/{ytdlp_errors,video,proc,components}.rs`
- **13 类规范错误码映射**：
  1. `Network` -> `ErrorCode::NetworkError`（可按预算退避重试 30/60/120s）
  2. `RateLimited` (HTTP 429) -> `ErrorCode::RateLimited`（全站 `youtube` 共享冷却，遵守 `Retry-After`）
  3. `AuthRequired` (私享/会员/年龄限制) -> `ErrorCode::AuthRequired`（转 `AwaitingUser`，不无限重试）
  4. `AuthRejected` (Cookie 失效/401、`HTTP Error 403` / `403: Forbidden`，如带签名 HLS 链接缺少 `?sign=&t=&us=` 或签名过期) -> `ErrorCode::AuthRejected`（转 `AwaitingUser` 请求更新会话，不重试；403 提示从浏览器重新抓取完整地址或用扩展嗅探直接发送）
  5. `CookiesRequired` (`Fresh cookies ... are needed` / `--cookies` 提示) -> `ErrorCode::AuthRequired`（不重试；提示先在浏览器打开站点或更新 yt-dlp，不再误报 `NetworkError`）
  6. `BotBlocked` (BotGuard / PO Token 挑战) -> `ErrorCode::BotBlocked`（停止重试，提示网络或 PO Token 配置）
  7. `IpBlocked` -> `ErrorCode::IpBlocked`（停止重试）
  8. `GeoBlocked` -> `ErrorCode::GeoBlocked`（停止重试）
  9. `FormatUnavailable` -> `ErrorCode::FormatUnavailable`（重新提取或转 `AwaitingUser(reason=selection)`）
  10. `ExtractorChanged` (nsig/签名解析失败、签名方案失效) -> `ErrorCode::ExtractorChanged`（检查已验证组件组合更新）
  11. `DrmProtected` (Widevine/PlayReady/FairPlay) -> `ErrorCode::DrmProtected`（明确拒绝，不伪装成功）
  12. `DiskFull` (`ENOSPC`) -> `ErrorCode::DiskFull`（保留已有分片，停止重试）
  13. `MergeFailed` (FFmpeg 混流异常) -> `ErrorCode::MergeFailed`（保留已下载音视频轨，仅重试本地 Merge 阶段）

`ErrorDetail.message` 会附带 yt-dlp stderr 中最后一条 `ERROR:` 摘要（最长 240 字符），UI 的“原因”字段不再只有分类名。

