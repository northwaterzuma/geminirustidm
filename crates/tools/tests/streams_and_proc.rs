//! Real product-code tests for HLS/DASH parsing safety and yt-dlp argv hardening.
//! Covers TEST-05B (manifest safety) and TEST-06/12A (no shell, locked paths).

use mdm_ipc::ErrorCode;
use mdm_tools::proc::build_ytdlp_command;
use mdm_tools::streams::DrmStatus;
use mdm_tools::streams::{parse_dash_manifest, parse_hls_manifest, resolve_and_validate_media_uri};
use mdm_tools::video::{extract_weibo_visitor_target, extract_youtube_identity};
use std::path::Path;

const BASE: &str = "https://cdn.example.invalid/hls/master.m3u8";

// ---------- TEST-05B: manifest URI validation (SSRF / local file) ----------

#[test]
fn test_manifest_uri_rejects_file_javascript_data_and_non_http() {
    for bad in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/plain,x",
        "ftp://host/a",
    ] {
        assert!(
            resolve_and_validate_media_uri(BASE, bad).is_err(),
            "must reject {}",
            bad
        );
    }
}

#[test]
fn test_manifest_uri_resolves_relative_segments() {
    let r = resolve_and_validate_media_uri(BASE, "seg001.ts").unwrap();
    assert_eq!(r, "https://cdn.example.invalid/hls/seg001.ts");
    let r2 = resolve_and_validate_media_uri(BASE, "/absolute/seg.ts").unwrap();
    assert_eq!(r2, "https://cdn.example.invalid/absolute/seg.ts");
}

// ---------- TEST-05B: HLS DRM classification and discontinuity ----------

#[test]
fn test_hls_aes128_is_standard_not_drm() {
    let m3u8 = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\nseg1.ts\n";
    let p = parse_hls_manifest(BASE, m3u8).unwrap();
    assert_eq!(p.drm, DrmStatus::StandardHlsAes128);
    assert_eq!(p.segments.len(), 1);
}

#[test]
fn test_hls_fairplay_and_widevine_keyformats_are_protected() {
    for key_line in [
        "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://x\",KEYFORMAT=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\"\n",
        "#EXT-X-KEY:METHOD=SAMPLE-AES,KEYFORMAT=\"com.apple.streamingkeydelivery\"\n",
    ] {
        let m3u8 = format!("#EXTM3U\n{}seg.ts\n", key_line);
        let e = parse_hls_manifest(BASE, &m3u8).unwrap_err();
        assert_eq!(e.code, ErrorCode::DrmProtected);
    }
}

#[test]
fn test_hls_discontinuity_and_byterange_identity() {
    let m3u8 = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:5\nseg0.ts\n#EXT-X-DISCONTINUITY\n#EXT-X-BYTERANGE:1024@0\nseg1.ts\n";
    let p = parse_hls_manifest(BASE, m3u8).unwrap();
    assert_eq!(p.segments[0].sequence, 5);
    assert_eq!(p.segments[0].discontinuity_seq, 0);
    assert_eq!(p.segments[1].sequence, 6);
    assert_eq!(p.segments[1].discontinuity_seq, 1);
    assert_eq!(p.segments[1].byte_range, Some((0, 1024)));
}

// ---------- TEST-05B: DASH XXE + DRM ----------

#[test]
fn test_dash_rejects_xxe_and_content_protection() {
    let xxe =
        "<?xml version=\"1.0\"?><!DOCTYPE mpd [<!ENTITY xxe SYSTEM \"file:///etc/passwd\">]><MPD/>";
    assert_eq!(
        parse_dash_manifest("https://cdn.example.invalid/a.mpd", xxe)
            .unwrap_err()
            .code,
        ErrorCode::PermissionDenied
    );
    let drm = "<MPD><Period><ContentProtection cenc:pssh=\"AAA\"/></Period></MPD>";
    assert_eq!(
        parse_dash_manifest("https://cdn.example.invalid/a.mpd", drm)
            .unwrap_err()
            .code,
        ErrorCode::DrmProtected
    );
}

// ---------- TEST-06 / TEST-12A: subprocess argv hardening ----------

#[test]
fn test_ytdlp_command_uses_locked_paths_and_no_shell_injection() {
    let spec = build_ytdlp_command(
        Path::new("C:/Program Files/RustCatch/components/yt-dlp.exe"),
        Path::new("C:/Program Files/RustCatch/components/ffmpeg"),
        Path::new("C:/Program Files/RustCatch/components/deno.exe"),
        "http://127.0.0.1:19876",
        "bv*+ba/b",
        "%(id)s.%(ext)s",
        "https://www.youtube.com/watch?v=abc123",
        99, // clamp to <=8
        None,
    )
    .unwrap();
    assert!(spec.executable.ends_with("yt-dlp.exe"));
    assert!(spec.args.contains(&"--ignore-config".to_string()));
    assert!(spec.args.contains(&"--js-runtimes".to_string()));
    assert!(spec.args.iter().any(|arg| arg.starts_with("deno:")));
    assert!(spec.args.contains(&"--no-exec".to_string()));
    assert!(spec.args.contains(&"--keep-video".to_string()));
    // fragment concurrency clamped
    assert!(spec.args.contains(&"8".to_string()));
    assert!(!spec.args.contains(&"99".to_string()));
    // page URL passed as a discrete argv after "--", never shell-joined
    let dash = spec.args.iter().position(|a| a == "--").unwrap();
    assert_eq!(
        spec.args[dash + 1],
        "https://www.youtube.com/watch?v=abc123"
    );
    // no shell metacharacters are introduced into a standalone "command" string
    assert!(
        !spec
            .args
            .iter()
            .any(|a| a.contains("&&") || a.contains("; "))
    );
}

#[test]
fn test_ytdlp_command_passes_plugin_dirs_when_plugins_exist() {
    let base = std::env::temp_dir().join(format!("rc-proc-plugin-test-{}", std::process::id()));
    let ytdlp_dir = base.join("components").join("yt-dlp");
    let plugins_dir = ytdlp_dir.join("plugins");
    std::fs::create_dir_all(&plugins_dir).unwrap();
    let spec = build_ytdlp_command(
        &ytdlp_dir.join("yt-dlp.exe"),
        &base.join("components").join("ffmpeg"),
        &base.join("components").join("deno").join("deno.exe"),
        "",
        "bv*+ba/b",
        "%(id)s.%(ext)s",
        "https://www.douyin.com/video/7716620945615539497",
        4,
        None,
    )
    .unwrap();
    let flag = spec
        .args
        .iter()
        .position(|arg| arg == "--plugin-dirs")
        .expect("--plugin-dirs must be passed when plugins/ exists next to yt-dlp");
    let passed = std::path::PathBuf::from(&spec.args[flag + 1]);
    assert!(passed.is_absolute(), "plugin dir must be absolute: {:?}", passed);
    assert_eq!(passed, plugins_dir);
    let dash = spec.args.iter().position(|arg| arg == "--").unwrap();
    assert!(flag < dash, "--plugin-dirs must come before --");
    let _ = std::fs::remove_dir_all(&base);

    // Without a plugins/ directory the flag must stay absent (dev/test runs).
    let spec_without = build_ytdlp_command(
        Path::new("C:/nonexistent/rustcatch/components/yt-dlp/yt-dlp.exe"),
        Path::new("C:/nonexistent/rustcatch/components/ffmpeg"),
        Path::new("C:/nonexistent/rustcatch/components/deno/deno.exe"),
        "",
        "bv*+ba/b",
        "%(id)s.%(ext)s",
        "https://www.youtube.com/watch?v=abc123",
        4,
        None,
    )
    .unwrap();
    assert!(!spec_without.args.contains(&"--plugin-dirs".to_string()));
}

#[test]
fn test_ytdlp_command_passes_browser_headers_and_sanitizes_values() {
    let headers = mdm_tools::proc::RequestHeaders {
        referer: Some("https://course.example.invalid/play".into()),
        user_agent: Some("Mozilla/5.0 Test".into()),
        origin: Some("https://course.example.invalid".into()),
        cookie: Some("uid=abc; sid=xyz".into()),
    };
    let spec = build_ytdlp_command(
        Path::new("yt-dlp.exe"),
        Path::new("ffmpeg"),
        Path::new("deno.exe"),
        "",
        "bv*+ba/b",
        "%(id)s.%(ext)s",
        "https://cdn.example.invalid/playlist.m3u8?t=1",
        4,
        Some(&headers),
    )
    .unwrap();
    let flag_value = |flag: &str| -> String {
        let idx = spec.args.iter().position(|a| a == flag).expect(flag);
        spec.args[idx + 1].clone()
    };
    assert_eq!(flag_value("--referer"), "https://course.example.invalid/play");
    assert_eq!(flag_value("--user-agent"), "Mozilla/5.0 Test");
    assert!(spec.args.contains(&"Origin: https://course.example.invalid".to_string()));
    assert!(spec.args.contains(&"Cookie: uid=abc; sid=xyz".to_string()));

    // Header injection attempts and non-http referers are dropped, not passed through.
    let bad = mdm_tools::proc::RequestHeaders {
        referer: Some("file:///etc/passwd".into()),
        user_agent: Some("UA\r\nX-Injected: 1".into()),
        origin: Some("-flag".into()),
        cookie: Some("a=b\n--exec rm".into()),
    };
    let spec_bad = build_ytdlp_command(
        Path::new("yt-dlp.exe"),
        Path::new("ffmpeg"),
        Path::new("deno.exe"),
        "",
        "bv*+ba/b",
        "%(id)s.%(ext)s",
        "https://cdn.example.invalid/playlist.m3u8",
        4,
        Some(&bad),
    )
    .unwrap();
    assert!(!spec_bad.args.iter().any(|a| a == "--referer"));
    assert!(!spec_bad.args.iter().any(|a| a == "--user-agent"));
    assert!(!spec_bad.args.iter().any(|a| a.contains("Injected") || a.contains("--exec")));
}

#[test]
fn test_ytdlp_command_rejects_unsafe_page_url() {
    for bad in [
        "-evil-flag",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "not-a-url",
    ] {
        let r = build_ytdlp_command(
            Path::new("yt-dlp.exe"),
            Path::new("ffmpeg"),
            Path::new("deno.exe"),
            "http://127.0.0.1:1",
            "bv",
            "%(id)s",
            bad,
            4,
            None,
        );
        assert!(r.is_err(), "must reject unsafe URL {}", bad);
    }
}

// ---------- TEST-07A: YouTube identity normalization ----------

#[test]
fn test_youtube_watch_shorts_and_you_be_identity() {
    assert_eq!(
        extract_youtube_identity("https://www.youtube.com/watch?v=abc123"),
        Some(("youtube".into(), "abc123".into()))
    );
    assert_eq!(
        extract_youtube_identity("https://www.youtube.com/shorts/xyz789"),
        Some(("youtube".into(), "xyz789".into()))
    );
    assert_eq!(
        extract_youtube_identity("https://youtu.be/shortid"),
        Some(("youtube".into(), "shortid".into()))
    );
    assert_eq!(
        extract_youtube_identity("https://example.invalid/watch?v=x"),
        None
    );
}

// ---------- Weibo visitor-gate redirect recovery ----------

#[test]
fn test_weibo_visitor_redirect_recovers_real_media_url() {
    let line = "[redirect] Following redirect to https://passport.weibo.com/visitor/visitor?entry=krvideo&a=enter&url=https%3A%2F%2Fweibo.com%2Ftv%2Fshow%2F1034%3A5364596685602859%3Ffrom%3Dold_pc_videoshow&domain=.weibo.com";
    assert_eq!(
        extract_weibo_visitor_target(line),
        Some("https://weibo.com/tv/show/1034:5364596685602859?from=old_pc_videoshow".into())
    );
}

#[test]
fn test_weibo_visitor_redirect_recovers_target_with_extra_query_params() {
    // Real yt-dlp output for http://t.cn/AXQ4gSgp: the gate URL has more params after `url=`.
    let line = "[redirect] Following redirect to https://passport.weibo.com/visitor/visitor?entry=krvideo&a=enter&url=https%3A%2F%2Fweibo.com%2Ftv%2Fshow%2F1034%3A5376390116081672%3Ffrom%3Dold_pc_videoshow&domain=.weibo.com&sudaref=&ua=php-sso_sdk_client-0.6.36&_rand=1797340460.986";
    assert_eq!(
        extract_weibo_visitor_target(line),
        Some("https://weibo.com/tv/show/1034:5376390116081672?from=old_pc_videoshow".into())
    );
}

#[test]
fn test_weibo_unsupported_url_error_line_recovers_target() {
    // Non-verbose yt-dlp prints the gate only in the stderr ERROR line.
    let line = "ERROR: Unsupported URL: https://passport.weibo.com/visitor/visitor?entry=krvideo&a=enter&url=https%3A%2F%2Fweibo.com%2Ftv%2Fshow%2F1034%3A5376390116081672%3Ffrom%3Dold_pc_videoshow&domain=.weibo.com&sudaref=&ua=php-sso_sdk_client-0.6.36&_rand=1797340460.986";
    assert_eq!(
        extract_weibo_visitor_target(line),
        Some("https://weibo.com/tv/show/1034:5376390116081672?from=old_pc_videoshow".into())
    );
}

#[test]
fn test_non_visitor_redirects_are_ignored() {
    assert_eq!(
        extract_weibo_visitor_target("[redirect] Following redirect to https://example.com/video"),
        None
    );
    assert_eq!(
        extract_weibo_visitor_target("[generic] unrelated line"),
        None
    );
    // Gate whose url= target is not a weibo host must be rejected.
    assert_eq!(
        extract_weibo_visitor_target(
            "[redirect] Following redirect to https://passport.weibo.com/visitor/visitor?url=https%3A%2F%2Fevil.example%2Fx"
        ),
        None
    );
}
