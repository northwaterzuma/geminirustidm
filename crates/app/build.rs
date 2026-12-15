//! 把 `assets/icons/app.ico` 作为 Windows 可执行文件资源嵌入 `rustcatch.exe`，
//! 使资源管理器/任务栏/快捷方式显示 RustCatch 图标。非 Windows 平台直接跳过。

use std::path::{Component, PathBuf};

fn normalize(path: PathBuf) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon_path = normalize(manifest_dir.join("../../assets/icons/app.ico"));
    println!("cargo:rerun-if-changed={}", icon_path.display());

    #[cfg(target_os = "windows")]
    {
        let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
        let rc_path = out_dir.join("rustcatch_icon.rc");
        // .rc 引号字符串里反斜杠需转义；图标 ID 1 会被 Windows 当作主图标。
        let escaped = icon_path.to_string_lossy().replace('\\', "\\\\");
        std::fs::write(&rc_path, format!("1 ICON \"{}\"\n", escaped))
            .expect("write generated icon .rc");
        embed_resource::compile(&rc_path, embed_resource::NONE)
            .manifest_optional()
            .expect("embed app.ico into rustcatch.exe");
    }
}
