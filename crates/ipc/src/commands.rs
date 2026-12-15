//! Stable command schema shared by the CLI parser, dispatcher, help output and
//! the documentation synchronization test. One table, no drift.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FlagSpec {
    /// e.g. `--url`
    pub name: &'static str,
    /// `Some("<url>")` when the flag consumes a value; `None` for boolean flags.
    pub value_name: Option<&'static str>,
    pub required: bool,
    pub description: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PositionalSpec {
    pub name: &'static str,
    pub required: bool,
    pub description: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CommandSpec {
    pub name: &'static str,
    pub summary: &'static str,
    pub positionals: &'static [PositionalSpec],
    pub flags: &'static [FlagSpec],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandRequest {
    pub command: String,
    #[serde(default)]
    pub args: serde_json::Value,
}

pub const GLOBAL_FLAGS: &[FlagSpec] = &[
    FlagSpec { name: "--json", value_name: None, required: false, description: "机器可读 JSON 输出（默认）" },
    FlagSpec { name: "--human", value_name: None, required: false, description: "人读文本输出" },
    FlagSpec { name: "--state-dir", value_name: Some("<dir>"), required: false, description: "状态目录（默认 %LOCALAPPDATA%\\RustCatch\\state）" },
    FlagSpec { name: "--no-start", value_name: None, required: false, description: "桌面端未运行时不自动拉起" },
    FlagSpec { name: "--timeout-secs", value_name: Some("<n>"), required: false, description: "连接/等待超时秒数" },
];

pub const META_COMMANDS: &[&str] = &[
    "help", "schema", "version", "doctor", "register-host", "unregister-host",
];

const TASK_ID: &[PositionalSpec] = &[PositionalSpec {
    name: "task_id",
    required: true,
    description: "任务 ID（如 task-1）",
}];

pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "status",
        summary: "桌面端运行状态、任务计数、状态目录、桥接端点与设置",
        positionals: &[],
        flags: &[],
    },
    CommandSpec {
        name: "show",
        summary: "查看单个任务的完整快照与产物路径",
        positionals: TASK_ID,
        flags: &[],
    },
    CommandSpec {
        name: "list",
        summary: "按状态/分类列任务，支持分页；输出脱敏 URL",
        positionals: &[],
        flags: &[
            FlagSpec { name: "--state", value_name: Some("<s1,s2>"), required: false, description: "状态过滤（逗号分隔）" },
            FlagSpec { name: "--category", value_name: Some("<c>"), required: false, description: "分类过滤" },
            FlagSpec { name: "--limit", value_name: Some("<n>"), required: false, description: "每页条数（默认 50）" },
            FlagSpec { name: "--offset", value_name: Some("<n>"), required: false, description: "偏移量" },
        ],
    },
    CommandSpec {
        name: "add",
        summary: "新建下载任务；可带签名媒体地址与浏览器请求头，默认立即启动",
        positionals: &[],
        flags: &[
            FlagSpec { name: "--url", value_name: Some("<url>"), required: true, description: "页面或直链地址（http/https）" },
            FlagSpec { name: "--media-url", value_name: Some("<url>"), required: false, description: "嗅探到的真实媒体地址（含全部签名参数）" },
            FlagSpec { name: "--media-kind", value_name: Some("<hls|dash|video|audio>"), required: false, description: "媒体类型，默认 hls" },
            FlagSpec { name: "--file-name", value_name: Some("<name>"), required: false, description: "文件名提示" },
            FlagSpec { name: "--dir", value_name: Some("<dir>"), required: false, description: "保存目录" },
            FlagSpec { name: "--queue", value_name: Some("<id>"), required: false, description: "队列 id，默认 main" },
            FlagSpec { name: "--referer", value_name: Some("<url>"), required: false, description: "浏览器 Referer" },
            FlagSpec { name: "--user-agent", value_name: Some("<str>"), required: false, description: "浏览器 User-Agent" },
            FlagSpec { name: "--origin", value_name: Some("<url>"), required: false, description: "浏览器 Origin" },
            FlagSpec { name: "--cookie-file", value_name: Some("<path>"), required: false, description: "存放 Cookie 请求头的文件（避免进入 argv）" },
            FlagSpec { name: "--no-start", value_name: None, required: false, description: "只建任务不启动（同全局参数）" },
            FlagSpec { name: "--idempotency-key", value_name: Some("<key>"), required: false, description: "幂等键；重复提交返回同一任务" },
            FlagSpec { name: "--dry-run", value_name: None, required: false, description: "只返回将要创建的任务参数" },
        ],
    },
    CommandSpec {
        name: "wait",
        summary: "客户端轮询直到任务终态；完成退出 0，失败/取消/超时退出 10",
        positionals: TASK_ID,
        flags: &[
            FlagSpec { name: "--timeout-secs", value_name: Some("<n>"), required: false, description: "等待超时（默认 3600）" },
            FlagSpec { name: "--interval-ms", value_name: Some("<n>"), required: false, description: "轮询间隔（默认 300）" },
        ],
    },
    CommandSpec {
        name: "pause",
        summary: "暂停任务并终止 yt-dlp 进程树；状态变为 Paused",
        positionals: TASK_ID,
        flags: &[],
    },
    CommandSpec {
        name: "resume",
        summary: "恢复 Paused/Queued 任务并启动 worker",
        positionals: TASK_ID,
        flags: &[],
    },
    CommandSpec {
        name: "cancel",
        summary: "取消任务并终止进程；状态变为 Cancelled（终态）",
        positionals: TASK_ID,
        flags: &[],
    },
    CommandSpec {
        name: "retry",
        summary: "对 Failed/Cancelled 任务创建新 attempt 重新下载",
        positionals: TASK_ID,
        flags: &[],
    },
    CommandSpec {
        name: "remove",
        summary: "只移除任务记录，绝不删除下载文件",
        positionals: TASK_ID,
        flags: &[FlagSpec { name: "--dry-run", value_name: None, required: false, description: "返回将被移除的任务信息，不执行" }],
    },
    CommandSpec {
        name: "delete-files",
        summary: "将任务记录的成品文件移入系统回收站；与 remove 严格区分",
        positionals: TASK_ID,
        flags: &[
            FlagSpec { name: "--dry-run", value_name: None, required: false, description: "返回受影响任务 ID 与路径清单" },
            FlagSpec { name: "--yes", value_name: None, required: false, description: "确认执行（必须显式给出）" },
        ],
    },
    CommandSpec {
        name: "logs",
        summary: "查看最近任务日志（内存环，最多 500 行）",
        positionals: &[],
        flags: &[FlagSpec { name: "--lines", value_name: Some("<n>"), required: false, description: "返回行数（默认 50）" }],
    },
    CommandSpec {
        name: "settings",
        summary: "读取或修改基础设置（download_dir / close_to_tray）",
        positionals: &[
            PositionalSpec { name: "action", required: true, description: "get 或 set" },
            PositionalSpec { name: "key", required: false, description: "设置键（set 时必填）" },
            PositionalSpec { name: "value", required: false, description: "设置值（set 时必填）" },
        ],
        flags: &[],
    },
    CommandSpec {
        name: "show-window",
        summary: "唤出后台/托盘中的主窗口（第二实例启动时也用此命令）",
        positionals: &[],
        flags: &[],
    },
    CommandSpec {
        name: "shutdown",
        summary: "落盘并优雅退出桌面端",
        positionals: &[],
        flags: &[],
    },
];

pub fn find_command(name: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|command| command.name == name)
}

/// Machine-readable schema emitted by `rustcatch-cli schema --json`.
pub fn schema_json() -> serde_json::Value {
    serde_json::json!({
        "version": 1,
        "protocol": "app.command over local bridge",
        "global_flags": GLOBAL_FLAGS,
        "meta_commands": META_COMMANDS,
        "commands": COMMANDS,
        "exit_codes": {
            "0": "成功",
            "2": "参数或用法错误",
            "3": "桌面端不可达",
            "4": "权限/身份错误",
            "5": "状态或 revision 冲突",
            "10": "执行失败/超时"
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_names_are_unique_and_resolvable() {
        let mut seen = std::collections::BTreeSet::new();
        for command in COMMANDS {
            assert!(seen.insert(command.name), "duplicate command {}", command.name);
            assert_eq!(find_command(command.name).unwrap().name, command.name);
        }
        assert_eq!(find_command("scheduler"), None);
        assert_eq!(find_command("grabber"), None);
    }

    #[test]
    fn schema_contains_every_command_and_flag() {
        let schema = schema_json();
        let commands = schema["commands"].as_array().expect("commands array");
        assert_eq!(commands.len(), COMMANDS.len());
        for command in COMMANDS {
            assert!(schema.to_string().contains(command.name));
            for flag in command.flags {
                assert!(schema.to_string().contains(flag.name));
            }
        }
    }
}
