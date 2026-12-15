//! Moves files to the OS recycle bin/trash instead of unlinking them.
//! Windows uses SHFileOperationW(FO_DELETE|FOF_ALLOWUNDO); unix follows the
//! freedesktop trash spec so CI on Linux can verify the behaviour too.

use std::path::Path;

#[cfg(windows)]
pub fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
    use std::mem::zeroed;
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW,
        SHFileOperationW,
    };

    let absolute = std::fs::canonicalize(path)
        .map_err(|err| format!("解析文件路径失败 {}: {}", path.display(), err))?;
    // SHFileOperationW does not accept the `\\?\` extended-path prefix that
    // canonicalize() adds on Windows.
    let display = absolute.to_string_lossy().to_string();
    let normal = display.strip_prefix(r"\\?\").unwrap_or(&display);
    let mut wide: Vec<u16> = normal.encode_utf16().collect();
    wide.push(0); // double-null-terminated path list
    wide.push(0);
    let mut op: SHFILEOPSTRUCTW = unsafe { zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = wide.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16;
    let rc = unsafe { SHFileOperationW(&mut op as *mut SHFILEOPSTRUCTW) };
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("SHFileOperationW 返回 {}", rc))
    }
}

#[cfg(not(windows))]
fn percent_encode_path(path: &str) -> String {
    let mut out = String::new();
    for byte in path.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'/' | b':' => {
                out.push(*byte as char)
            }
            other => out.push_str(&format!("%{:02X}", other)),
        }
    }
    out
}

#[cfg(not(windows))]
pub fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
    let absolute = std::fs::canonicalize(path)
        .map_err(|err| format!("解析文件路径失败 {}: {}", path.display(), err))?;
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir)
        .join("Trash");
    let files = base.join("files");
    let info = base.join("info");
    std::fs::create_dir_all(&files).map_err(|err| err.to_string())?;
    std::fs::create_dir_all(&info).map_err(|err| err.to_string())?;
    let stem = absolute
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let unique = format!(
        "{}-{}-{}",
        stem,
        std::process::id(),
        chrono::Utc::now().format("%Y%m%dT%H%M%S%f")
    );
    let target = files.join(&unique);
    std::fs::rename(&absolute, &target).map_err(|err| {
        format!(
            "移入回收站失败 {} -> {}: {}",
            absolute.display(),
            target.display(),
            err
        )
    })?;
    let trash_info = format!(
        "[Trash Info]\nPath={}\nDeletionDate={}\n",
        percent_encode_path(&absolute.to_string_lossy()),
        chrono::Local::now().format("%Y-%m-%dT%H:%M:%S")
    );
    let info_path = info.join(format!("{}.trashinfo", unique));
    if let Err(err) = std::fs::write(&info_path, trash_info) {
        // File is already in Trash/files; keep it there and report the metadata error.
        return Err(format!("写入 trashinfo 失败 {}: {}", info_path.display(), err));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_a_file_never_unlinks_it_silently() {
        let dir = std::env::temp_dir().join(format!("rc-recycle-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("artifact.mp4");
        std::fs::write(&file, b"video").unwrap();
        let result = move_to_recycle_bin(&file);
        #[cfg(windows)]
        assert!(result.is_ok(), "recycle result: {:?}", result);
        assert!(!file.exists(), "original file must leave the download directory");
        #[cfg(not(windows))]
        {
            if result.is_ok() {
                let base = std::env::var_os("XDG_DATA_HOME")
                    .map(std::path::PathBuf::from)
                    .or_else(|| {
                        std::env::var_os("HOME")
                            .map(|h| std::path::PathBuf::from(h).join(".local/share"))
                    })
                    .unwrap_or_else(std::env::temp_dir)
                    .join("Trash/files");
                let count = std::fs::read_dir(base)
                    .map(|entries| entries.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("artifact.mp4-")).count())
                    .unwrap_or(0);
                assert!(count > 0, "freedesktop trash must contain the file");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
