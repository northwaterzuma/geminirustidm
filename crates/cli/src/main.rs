//! RustCatch CLI: a thin, machine-friendly client over the local desktop bridge.
//! Default output is JSON; `--human` prints compact text. All state changes go
//! through the `app.command` bus so the GUI, CLI and browser extension share
//! one authoritative coordinator.

use mdm_ipc::{
    BridgeEnvelope, BrowserBridgeRequest, BrowserBridgeResponse, CommandSpec, ErrorCode,
    GLOBAL_FLAGS, META_COMMANDS, PROTOCOL_VERSION_V1, ResponseStatus, TaskState, bridge_endpoint,
    bridge_token_path, find_command, read_json_frame, schema_json,
    write_json_frame,
};
use rustcatch_cli::{
    install_native_host, map_error_to_exit_code, native_host_manifest_path, uninstall_native_host,
};
use serde_json::{Map, Value, json};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

const DEFAULT_TIMEOUT_SECS: u64 = 15;

#[derive(Debug, Clone)]
struct Options {
    json: bool,
    state_dir: Option<PathBuf>,
    no_start: bool,
    timeout_secs: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            json: true,
            state_dir: None,
            no_start: false,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        }
    }
}

trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

fn open_stream(endpoint: &str) -> std::io::Result<Box<dyn ReadWrite>> {
    let mut last_err = None;
    for _ in 0..25 {
        #[cfg(windows)]
        let opened: std::io::Result<Box<dyn ReadWrite>> = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(endpoint)
            .map(|file| Box::new(file) as Box<dyn ReadWrite>);
        #[cfg(unix)]
        let opened: std::io::Result<Box<dyn ReadWrite>> =
            std::os::unix::net::UnixStream::connect(endpoint)
                .map(|stream| Box::new(stream) as Box<dyn ReadWrite>);
        match opened {
            Ok(stream) => return Ok(stream),
            Err(err) => {
                last_err = Some(err);
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("bridge endpoint unavailable")))
}

fn spawn_desktop(opts: &Options) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let dir = exe.parent().ok_or_else(|| "找不到程序目录".to_string())?;
    let name = if cfg!(windows) {
        "rustcatch.exe"
    } else {
        "rustcatch"
    };
    let app = dir.join(name);
    if !app.is_file() {
        return Err(format!("找不到桌面程序: {}", app.display()));
    }
    let mut command = std::process::Command::new(&app);
    command.arg("--background");
    if let Some(dir) = &opts.state_dir {
        command.args(["--state-dir", &dir.to_string_lossy()]);
    }
    command
        .spawn()
        .map_err(|err| format!("启动桌面程序失败: {}", err))?;
    Ok(())
}

fn call_desktop(command: &str, args: &Value, opts: &Options) -> Result<BrowserBridgeResponse, i32> {
    let deadline = std::time::Instant::now() + Duration::from_secs(opts.timeout_secs.max(1));
    let mut spawned = opts.no_start;
    let mut last_error = String::new();
    loop {
        if let Ok(token) = std::fs::read_to_string(bridge_token_path()) {
            let token = token.trim().to_string();
            if !token.is_empty() {
                match open_stream(&bridge_endpoint()) {
                    Ok(mut stream) => {
                        let envelope = BridgeEnvelope {
                            token,
                            instance_id: "cli".to_string(),
                            profile_id: "default".to_string(),
                            request: BrowserBridgeRequest {
                                version: PROTOCOL_VERSION_V1,
                                request_id: format!("cli-{}-{}", std::process::id(), command),
                                idempotency_key: args["idempotency_key"]
                                    .as_str()
                                    .unwrap_or("")
                                    .to_string(),
                                op: "app.command".to_string(),
                                payload: json!({ "command": command, "args": args }),
                            },
                        };
                        if let Err(err) = write_json_frame(&mut stream, &envelope) {
                            last_error = err.to_string();
                        } else {
                            match read_json_frame(&mut stream) {
                                Ok(Some(raw)) => {
                                    return serde_json::from_slice::<BrowserBridgeResponse>(&raw)
                                        .map_err(|_| 10);
                                }
                                Ok(None) => last_error = "桌面端关闭了连接".to_string(),
                                Err(err) => last_error = err.to_string(),
                            }
                        }
                    }
                    Err(err) => last_error = err.to_string(),
                }
            }
        } else {
            last_error = "找不到本地桥接令牌（桌面程序未运行）".to_string();
        }
        if !spawned && !opts.no_start {
            spawned = true;
            if let Err(err) = spawn_desktop(opts) {
                last_error = err;
            }
        }
        if std::time::Instant::now() >= deadline {
            eprintln!("桌面端不可达: {}", last_error);
            return Err(3);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn parse_command_args(spec: &CommandSpec, tokens: &[String], opts: &mut Options) -> Result<Value, String> {
    let mut args = Map::new();
    let mut positionals: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < tokens.len() {
        let token = &tokens[index];
        let (flag_name, inline_value) = if let Some(rest) = token.strip_prefix("--") {
            if let Some((name, value)) = rest.split_once('=') {
                (format!("--{}", name), Some(value.to_string()))
            } else {
                (format!("--{}", rest), None)
            }
        } else {
            (String::new(), None)
        };
        if !flag_name.is_empty() {
            let flag = spec
                .flags
                .iter()
                .find(|flag| flag.name == flag_name)
                .or_else(|| GLOBAL_FLAGS.iter().find(|flag| flag.name == flag_name))
                .ok_or_else(|| format!("未知参数: {}（用 rustcatch-cli help {} 查看用法）", flag_name, spec.name))?;
            let key = flag.name.trim_start_matches('-').replace('-', "_");
            if flag.value_name.is_some() {
                let value = if let Some(value) = inline_value {
                    value
                } else {
                    index += 1;
                    tokens
                        .get(index)
                        .ok_or_else(|| format!("{} 需要一个值", flag.name))?
                        .clone()
                };
                match flag.name {
                    "--state-dir" => opts.state_dir = Some(PathBuf::from(&value)),
                    "--timeout-secs" => {
                        opts.timeout_secs = value.parse().map_err(|_| "--timeout-secs 必须是整数".to_string())?
                    }
                    _ => {}
                }
                args.insert(key, json!(value));
            } else {
                match flag.name {
                    "--json" => opts.json = true,
                    "--human" => opts.json = false,
                    "--no-start" => {
                        opts.no_start = true;
                        args.insert("no_start".to_string(), json!(true));
                    }
                    _ => {
                        args.insert(key, json!(true));
                    }
                }
            }
        } else if token.starts_with('-') {
            return Err(format!("未知参数: {}", token));
        } else {
            positionals.push(token.clone());
        }
        index += 1;
    }
    for flag in spec.flags {
        if flag.required && !args.contains_key(flag.name.trim_start_matches('-').replace('-', "_").as_str()) {
            return Err(format!("缺少必填参数 {}", flag.name));
        }
    }
    if positionals.len() > spec.positionals.len() {
        return Err(format!("参数过多: {:?}", positionals));
    }
    let mut optional_count = 0usize;
    for (idx, positional) in spec.positionals.iter().enumerate() {
        if let Some(value) = positionals.get(idx) {
            args.insert(positional.name.to_string(), json!(value));
        } else if positional.required {
            return Err(format!("缺少参数 <{}>", positional.name));
        } else {
            optional_count += 1;
        }
    }
    if optional_count > 0 && positionals.len() < spec.positionals.len() {
        let _ = optional_count;
    }
    // Cookie must never appear in argv: read it from a file instead.
    if let Some(path) = args.remove("cookie_file") {
        let path = path.as_str().unwrap_or_default();
        let cookie = std::fs::read_to_string(path)
            .map_err(|err| format!("读取 --cookie-file {} 失败: {}", path, err))?;
        args.insert("cookie".to_string(), json!(cookie.trim().to_string()));
    }
    Ok(Value::Object(args))
}

fn parse_global_tokens(tokens: &[String], opts: &mut Options) -> Vec<String> {
    let mut remaining = Vec::new();
    let mut index = 0usize;
    while index < tokens.len() {
        match tokens[index].as_str() {
            "--json" => opts.json = true,
            "--human" => opts.json = false,
            "--no-start" => {
                opts.no_start = true;
                // Command-level parser still sees this flag for `add` via GLOBAL_FLAGS.
            }
            "--state-dir" => {
                if let Some(value) = tokens.get(index + 1) {
                    opts.state_dir = Some(PathBuf::from(value));
                    index += 1;
                }
            }
            "--timeout-secs" => {
                if let Some(value) = tokens.get(index + 1) {
                    if let Ok(secs) = value.parse() {
                        opts.timeout_secs = secs;
                    }
                    index += 1;
                }
            }
            other => remaining.push(other.to_string()),
        }
        index += 1;
    }
    remaining
}

fn emit(command: &str, response: &BrowserBridgeResponse, opts: &Options) -> i32 {
    if response.status == ResponseStatus::Error {
        let error = response.error.clone().unwrap_or_else(|| mdm_ipc::ErrorDetail {
            code: ErrorCode::InternalError,
            message: "unknown error".to_string(),
            retryable: false,
            retry_after_ms: None,
        });
        let code = if error.code == ErrorCode::ToolUnavailable {
            3
        } else {
            map_error_to_exit_code(error.code)
        };
        if opts.json {
            println!("{}", json!({"ok": false, "command": command, "error": error}));
        } else {
            eprintln!("{}: {:?}: {}", command, error.code, error.message);
        }
        return code;
    }
    if opts.json {
        println!(
            "{}",
            json!({
                "ok": true,
                "command": command,
                "task_id": response.task_id,
                "task_state": response.task_state,
                "revision": response.revision,
                "data": response.data
            })
        );
    } else {
        println!(
            "{}: ok{}",
            command,
            response
                .task_id
                .as_ref()
                .map(|id| format!(" task_id={}", id))
                .unwrap_or_default()
        );
        if let Some(data) = &response.data {
            println!("{}", serde_json::to_string_pretty(data).unwrap_or_default());
        }
    }
    0
}

fn emit_usage_error(message: &str) -> i32 {
    eprintln!("{}", message);
    2
}

fn doctor(opts: &Options) -> i32 {
    let exe = std::env::current_exe().ok();
    let dir = exe.as_ref().and_then(|p| p.parent());
    let lock = dir.map(|d| d.join("COMPONENT_LOCK.json"));
    let state_dir = opts
        .state_dir
        .clone()
        .unwrap_or_else(|| mdm_ipc::bridge_state_dir().join("state"));
    let summary = json!({
        "project": "RustCatch",
        "cli_version": env!("CARGO_PKG_VERSION"),
        "protocol_version": 1,
        "native_host": "com.rustcatch.bridge",
        "extension_id": mdm_ipc::RUSTCATCH_EXTENSION_ID,
        "bridge_endpoint": bridge_endpoint(),
        "bridge_token_present": bridge_token_path().is_file(),
        "state_dir": state_dir.to_string_lossy(),
        "state_dir_writable": std::fs::create_dir_all(&state_dir).is_ok(),
        "component_lock_present": lock.as_ref().map(|p| p.is_file()).unwrap_or(false),
        "component_lock_status": std::fs::read_to_string(lock.unwrap_or_default())
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value["status"].as_str().map(str::to_string))
            .unwrap_or_else(|| "unresolved_do_not_execute".to_string()),
        "secrets_redacted": true
    });
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&summary).unwrap_or_default());
    } else {
        println!("{}", summary);
    }
    0
}

fn help(command: Option<&str>, opts: &Options) -> i32 {
    if let Some(name) = command {
        if let Some(spec) = find_command(name) {
            let mut text = format!("{}: {}\n", spec.name, spec.summary);
            for positional in spec.positionals {
                text.push_str(&format!(
                    "  <{}>{} {}\n",
                    positional.name,
                    if positional.required { "" } else { "?" },
                    positional.description
                ));
            }
            for flag in spec.flags {
                text.push_str(&format!(
                    "  {}{} {}\n",
                    flag.name,
                    flag.value_name.map(|v| format!(" {}", v)).unwrap_or_default(),
                    flag.description
                ));
            }
            if opts.json {
                println!("{}", serde_json::to_string_pretty(spec).unwrap_or_default());
            } else {
                print!("{}", text);
            }
            return 0;
        }
        return emit_usage_error(&format!("未知命令: {}", name));
    }
    let mut text = String::from("用法: rustcatch-cli <command> [args]\n\n命令:\n");
    for spec in mdm_ipc::COMMANDS {
        text.push_str(&format!("  {:<14} {}\n", spec.name, spec.summary));
    }
    text.push_str("\n元命令: ");
    text.push_str(&META_COMMANDS.join(", "));
    text.push_str("\n全局参数: ");
    text.push_str(
        &GLOBAL_FLAGS
            .iter()
            .map(|flag| flag.name)
            .collect::<Vec<_>>()
            .join(", "),
    );
    text.push_str("\n完整机器可读 schema: rustcatch-cli schema --json\n");
    if opts.json {
        println!("{}", schema_json());
    } else {
        print!("{}", text);
    }
    0
}

fn exit(code: i32) -> ExitCode {
    ExitCode::from(code.clamp(0, 255) as u8)
}

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = Options::default();
    let mut tokens = parse_global_tokens(&raw, &mut opts);
    if tokens.is_empty() {
        return exit(help(None, &opts));
    }
    let name = tokens.remove(0);
    let code = match name.as_str() {
        "help" => help(tokens.first().map(String::as_str), &opts),
        "schema" => {
            println!("{}", schema_json());
            0
        }
        "version" => {
            if opts.json {
                println!("{}", json!({"version": env!("CARGO_PKG_VERSION"), "schema": 1}));
            } else {
                println!("rustcatch-cli {}", env!("CARGO_PKG_VERSION"));
            }
            0
        }
        "doctor" => doctor(&opts),
        "register-host" | "unregister-host" => {
            let host_exe = tokens
                .iter()
                .position(|arg| arg == "--host-exe")
                .and_then(|pos| tokens.get(pos + 1))
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    let exe = std::env::current_exe().unwrap_or_default();
                    let dir = exe.parent().unwrap_or(std::path::Path::new("."));
                    if cfg!(windows) {
                        dir.join("rustcatch-nmhost.exe")
                    } else {
                        dir.join("rustcatch-nmhost")
                    }
                });
            let result = if name == "register-host" {
                install_native_host(&host_exe, &native_host_manifest_path())
            } else {
                uninstall_native_host(&native_host_manifest_path())
            };
            match result {
                Ok(summary) => {
                    println!("{}", serde_json::to_string_pretty(&summary).unwrap_or_default());
                    0
                }
                Err(err) => {
                    eprintln!("{} failed: {}", name, err);
                    10
                }
            }
        }
        "wait" => {
            let spec = find_command("wait").expect("wait spec");
            let args = match parse_command_args(spec, &tokens, &mut opts) {
                Ok(args) => args,
                Err(err) => return exit(emit_usage_error(&err)),
            };
            let task_id = args["task_id"].as_str().unwrap_or_default().to_string();
            let timeout = opts.timeout_secs;
            let interval = args["interval_ms"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(300);
            let deadline = std::time::Instant::now() + Duration::from_secs(timeout);
            let response = loop {
                match call_desktop("show", &json!({"task_id": task_id}), &opts) {
                    Ok(response) => {
                        let terminal = matches!(
                            response.task_state,
                            Some(TaskState::Completed | TaskState::Failed | TaskState::Cancelled)
                        );
                        if terminal {
                            break response;
                        }
                    }
                    Err(code) => return exit(code),
                }
                if std::time::Instant::now() >= deadline {
                    eprintln!("wait 超时（{} 秒）", timeout);
                    return exit(10);
                }
                std::thread::sleep(Duration::from_millis(interval));
            };
            let code = match response.task_state {
                Some(TaskState::Completed) => 0,
                _ => 10,
            };
            emit("wait", &response, &opts);
            code
        }
        other => {
            let Some(spec) = find_command(other) else {
                return exit(emit_usage_error(&format!(
                    "未知命令: {}（用 rustcatch-cli help 查看）",
                    other
                )));
            };
            let mut args = match parse_command_args(spec, &tokens, &mut opts) {
                Ok(args) => args,
                Err(err) => return exit(emit_usage_error(&err)),
            };
            // A global --no-start placed before the command still applies to `add`.
            if opts.no_start {
                args.as_object_mut()
                    .expect("command args object")
                    .entry("no_start".to_string())
                    .or_insert(json!(true));
            }
            match call_desktop(other, &args, &opts) {
                Ok(response) => emit(other, &response, &opts),
                Err(code) => code,
            }
        }
    };
    exit(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> &'static CommandSpec {
        find_command("add").unwrap()
    }

    #[test]
    fn parses_required_flags_and_cookie_file() {
        let path = std::env::temp_dir().join(format!("rc-cli-cookie-{}", std::process::id()));
        std::fs::write(&path, "sid=abc\n").unwrap();
        let tokens = vec![
            "--url".to_string(),
            "https://example.com/a.mp4".to_string(),
            "--media-kind".to_string(),
            "hls".to_string(),
            "--cookie-file".to_string(),
            path.to_string_lossy().to_string(),
            "--no-start".to_string(),
        ];
        let mut opts = Options::default();
        let args = parse_command_args(spec(), &tokens, &mut opts).unwrap();
        assert_eq!(args["url"], "https://example.com/a.mp4");
        assert_eq!(args["media_kind"], "hls");
        assert_eq!(args["cookie"], "sid=abc");
        assert_eq!(args["no_start"], true);
        assert!(opts.no_start);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rejects_unknown_flags_and_missing_values() {
        let mut opts = Options::default();
        assert!(parse_command_args(spec(), &["--bogus".to_string()], &mut opts).is_err());
        assert!(parse_command_args(spec(), &["--url".to_string()], &mut opts).is_err());
        let wait_spec = find_command("wait").unwrap();
        assert!(parse_command_args(wait_spec, &[], &mut opts).is_err());
    }

    #[test]
    fn global_tokens_are_removed_before_command_parsing() {
        let mut opts = Options::default();
        let left = parse_global_tokens(
            &[
                "--human".to_string(),
                "--timeout-secs".to_string(),
                "5".to_string(),
                "list".to_string(),
                "--limit".to_string(),
                "3".to_string(),
            ],
            &mut opts,
        );
        assert!(!opts.json);
        assert_eq!(opts.timeout_secs, 5);
        assert_eq!(left, vec!["list", "--limit", "3"]);
    }

    #[test]
    fn schema_lists_all_but_unimplemented_commands() {
        let schema = schema_json();
        let text = schema.to_string();
        assert!(text.contains("\"delete-files\""));
        assert!(text.contains("\"show-window\""));
        assert!(!text.contains("\"scheduler\""));
        assert!(!text.contains("\"grabber\""));
    }
}
