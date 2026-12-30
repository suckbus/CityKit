use std::path::Path;

/// Open an http/https URL with the system default browser via ShellExecuteW (no cmd string interpolation).
pub fn open_url(url: &str) {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let op: Vec<u16> = std::ffi::OsStr::new("open").encode_wide().chain(Some(0)).collect();
        let u: Vec<u16> = std::ffi::OsStr::new(url).encode_wide().chain(Some(0)).collect();
        ShellExecuteW(None, PCWSTR(op.as_ptr()), PCWSTR(u.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}

/// Open a directory in Explorer ONLY if it already exists. Never creates directories.
pub fn open_dir(path: &Path) -> Result<(), String> {
    if !path.exists() || !path.is_dir() {
        return Err(format!("目录不存在：{}", path.display()));
    }
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let op: Vec<u16> = std::ffi::OsStr::new("open").encode_wide().chain(Some(0)).collect();
        let u: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let r = ShellExecuteW(None, PCWSTR(op.as_ptr()), PCWSTR(u.as_ptr()), None, None, SW_SHOWNORMAL);
        if (r.0 as isize) > 32 {
            return Ok(());
        }
        return Err(format!("资源管理器打开失败：{}", path.display()));
    }
    #[cfg(not(windows))]
    Ok(())
}

/// Open Explorer and select a specific file (`explorer /select,"<file>"`).
pub fn open_dir_select(file_path: &Path) -> Result<(), String> {
    if !file_path.exists() {
        // Fallback to parent dir open without creating anything
        if let Some(parent) = file_path.parent() {
            return open_dir(parent);
        }
        return Err("目标文件与目录均不存在".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let arg = format!("/select,\"{}\"", file_path.display());
        std::process::Command::new("explorer.exe")
            .raw_arg(arg)
            .spawn()
            .map_err(|e| format!("打开资源管理器失败：{e}"))?;
        return Ok(());
    }
    #[cfg(not(windows))]
    Ok(())
}

/// Check if a process executable name is currently running (Toolhelp32 snapshot, read-only).
#[cfg(windows)]
pub fn is_process_running(exe_name: &str) -> bool {
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        let snap = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            Ok(h) => h,
            Err(_) => return false,
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = false;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                if name.eq_ignore_ascii_case(exe_name) {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

#[cfg(not(windows))]
pub fn is_process_running(_exe_name: &str) -> bool {
    false
}

/// Copy text to clipboard using arboard via egui ctx in UI layer; helper formats GitHub mirror URL.
pub fn mirror_url_for(github_url: &str, prefix: &str) -> Option<String> {
    let p = prefix.trim();
    if p.is_empty() || !github_url.starts_with("https://github.com/") {
        return None;
    }
    Some(format!("{}{}", p.trim_end_matches('/').to_string() + "/", github_url))
}


pub fn is_desktop_root_dir(path: &std::path::Path, desktop_dirs: &[std::path::PathBuf]) -> bool {
    let norm = |p: &std::path::Path| -> String {
        let s = p.canonicalize().unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().replace('/', "\\");
        let s = s.trim_start_matches("\\\\?\\").to_string();
        s.trim_end_matches('\\').to_lowercase()
    };
    let target = norm(path);
    if target.is_empty() { return false; }
    desktop_dirs.iter().any(|d| {
        if d.as_os_str().is_empty() { return false; }
        norm(d) == target
    })
}

pub fn desktop_dir_candidates() -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for key in ["USERPROFILE"] {
        if let Some(v) = std::env::var_os(key) {
            let p = std::path::PathBuf::from(v);
            out.push(p.join("Desktop"));
            out.push(p.join("OneDrive").join("Desktop"));
        }
    }
    for key in ["OneDrive", "OneDriveConsumer"] {
        if let Some(v) = std::env::var_os(key) {
            out.push(std::path::PathBuf::from(v).join("Desktop"));
        }
    }
    out
}

pub fn running_from_desktop_root() -> bool {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return is_desktop_root_dir(dir, &desktop_dir_candidates());
        }
    }
    false
}

#[cfg(test)]
mod desktop_path_tests {
    use super::*;
    use std::path::Path;
    #[test]
    fn desktop_root_exact_match_not_subfolder() {
        let ds = Path::new("C:\\Users\\Tester\\Desktop");
        let dirs = vec![ds.to_path_buf()];
        assert!(is_desktop_root_dir(Path::new("c:\\users\\tester\\desktop"), &dirs));
        assert!(!is_desktop_root_dir(Path::new("C:\\Users\\Tester\\Desktop\\CityKit"), &dirs));
        assert!(!is_desktop_root_dir(Path::new("D:\\GameTools"), &dirs));
    }
}
