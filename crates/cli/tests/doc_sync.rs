//! Keeps docs/CLI.md in sync with the single command schema in mdm-ipc.

use mdm_ipc::{COMMANDS, GLOBAL_FLAGS, META_COMMANDS};
use std::path::Path;

fn cli_doc() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/CLI.md");
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {}", path.display(), err))
}

#[test]
fn every_command_and_flag_is_documented() {
    let doc = cli_doc();
    for command in COMMANDS {
        assert!(
            doc.contains(&format!("### `{}", command.name)),
            "docs/CLI.md missing section for command `{}`",
            command.name
        );
        for flag in command.flags {
            assert!(
                doc.contains(flag.name),
                "docs/CLI.md missing flag {} of command {}",
                flag.name,
                command.name
            );
        }
        for positional in command.positionals {
            assert!(
                doc.contains(positional.name),
                "docs/CLI.md missing positional <{}> of command {}",
                positional.name,
                command.name
            );
        }
    }
    for meta in META_COMMANDS {
        assert!(doc.contains(meta), "docs/CLI.md missing meta command `{}`", meta);
    }
    for flag in GLOBAL_FLAGS {
        assert!(doc.contains(flag.name), "docs/CLI.md missing global flag {}", flag.name);
    }
}

#[test]
fn doc_does_not_advertise_out_of_scope_commands() {
    let doc = cli_doc();
    assert!(!doc.contains("### `scheduler`"));
    assert!(!doc.contains("### `grabber`"));
    assert!(doc.contains("未实现的功能"));
}
