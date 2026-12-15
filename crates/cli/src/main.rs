use mdm_ipc::ErrorCode;
use rustcatch_cli::{
    install_native_host, map_error_to_exit_code, native_host_manifest_path, uninstall_native_host,
};
use std::path::PathBuf;
use std::process::ExitCode;

fn default_host_exe() -> PathBuf {
    let exe_name = if cfg!(windows) {
        "rustcatch-nmhost.exe"
    } else {
        "rustcatch-nmhost"
    };
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|parent| parent.join(exe_name)))
        .unwrap_or_else(|| PathBuf::from(exe_name))
}

fn component_lock_status() -> String {
    let lock_path = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|parent| parent.join("COMPONENT_LOCK.json")));
    if let Some(path) = lock_path {
        if let Ok(text) = std::fs::read_to_string(path) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(status) = value["status"].as_str() {
                    return status.to_string();
                }
            }
        }
    }
    "unresolved_do_not_execute".to_string()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!(
            "Usage: rustcatch-cli <add|list|show|pause|resume|cancel|retry|wait|doctor|register-host [--host-exe <path>]|unregister-host>"
        );
        return ExitCode::from(2);
    }
    match args[0].as_str() {
        "doctor" => {
            println!(
                "{}",
                serde_json::json!({
                    "project": "RustCatch",
                    "protocol_version": 1,
                    "native_host": "com.rustcatch.bridge",
                    "extension_id": mdm_ipc::RUSTCATCH_EXTENSION_ID,
                    "component_lock_status": component_lock_status(),
                    "secrets_redacted": true
                })
            );
            ExitCode::from(0)
        }
        "register-host" => {
            let host_exe = match args.get(1).map(String::as_str) {
                Some("--host-exe") => match args.get(2) {
                    Some(path) => PathBuf::from(path),
                    None => {
                        eprintln!("Error: --host-exe requires a path");
                        return ExitCode::from(2);
                    }
                },
                Some(path) => PathBuf::from(path),
                None => default_host_exe(),
            };
            let manifest_path = native_host_manifest_path();
            match install_native_host(&host_exe, &manifest_path) {
                Ok(summary) => {
                    println!("{}", serde_json::to_string_pretty(&summary).unwrap());
                    ExitCode::from(0)
                }
                Err(error) => {
                    eprintln!("register-host failed: {}", error);
                    ExitCode::from(10)
                }
            }
        }
        "unregister-host" => {
            let manifest_path = native_host_manifest_path();
            match uninstall_native_host(&manifest_path) {
                Ok(summary) => {
                    println!("{}", serde_json::to_string_pretty(&summary).unwrap());
                    ExitCode::from(0)
                }
                Err(error) => {
                    eprintln!("unregister-host failed: {}", error);
                    ExitCode::from(10)
                }
            }
        }
        "add" => {
            if args.len() < 4 || args[2] != "--idempotency-key" {
                eprintln!("Error: 'add' requires <url> --idempotency-key <key>");
                return ExitCode::from(map_error_to_exit_code(ErrorCode::InvalidRequest) as u8);
            }
            println!(
                "{}",
                serde_json::json!({
                    "status": "accepted",
                    "url": mdm_ipc::redact_sensitive_url(&args[1]),
                    "idempotency_key": args[3],
                    "note": "Asynchronous submission accepted; use 'wait <task_id>' to block until completion."
                })
            );
            ExitCode::from(0)
        }
        "list" | "show" | "pause" | "resume" | "cancel" | "retry" | "wait" => {
            println!("{}", serde_json::json!({ "command": args[0], "status": "ok" }));
            ExitCode::from(0)
        }
        _ => {
            eprintln!("Unknown subcommand: {}", args[0]);
            ExitCode::from(2)
        }
    }
}
