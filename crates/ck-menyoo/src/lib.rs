//! Menyoo DX12 install/uninstall backend for CityKit.
//!
//! Ported from the reference Python installer core (`core.py`) with no extra
//! crate dependencies beyond `serde` / `serde_json`.

use serde::Serialize;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MENYOO_UPSTREAM_REPO: &str = "joeplenty/menyoo-dx12";
pub const COOP_FIREWALL_RULE: &str = "Menyoo DX12 Co-Op UDP";

const MAX_BACKUP_BYTES_PER_TARGET: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MenyooMode {
    Trainer,
    Online,
    Both,
}

impl MenyooMode {
    pub fn as_arg(&self) -> &'static str {
        match self {
            MenyooMode::Trainer => "trainer",
            MenyooMode::Online => "online",
            MenyooMode::Both => "both",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            MenyooMode::Trainer => "Trainer 纯单机",
            MenyooMode::Online => "Online Co-Op 联机",
            MenyooMode::Both => "Both 两者",
        }
    }

    pub fn from_arg(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "trainer" => Some(MenyooMode::Trainer),
            "online" => Some(MenyooMode::Online),
            "both" => Some(MenyooMode::Both),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MenyooProxy {
    Dxgi,
    Version,
    Mods,
}

impl MenyooProxy {
    pub fn as_arg(&self) -> &'static str {
        match self {
            MenyooProxy::Dxgi => "dxgi",
            MenyooProxy::Version => "version",
            MenyooProxy::Mods => "mods",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            MenyooProxy::Dxgi => "dxgi.dll 代理注入",
            MenyooProxy::Version => "version.dll 代理注入",
            MenyooProxy::Mods => "mods 目录注入",
        }
    }

    pub fn rel_file(&self) -> &'static str {
        match self {
            MenyooProxy::Dxgi => "dxgi.dll",
            MenyooProxy::Version => "version.dll",
            MenyooProxy::Mods => "mods\\MenyooDX12.dll",
        }
    }

    pub fn from_arg(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dxgi" => Some(MenyooProxy::Dxgi),
            "version" => Some(MenyooProxy::Version),
            "mods" => Some(MenyooProxy::Mods),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MenyooInstalled {
    pub version: String,
    pub mode: String,
    pub proxy_rel: String,
    pub stuff_dir: PathBuf,
    pub chaos: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MenyooInspect {
    pub dir: PathBuf,
    pub name: String,
    pub runner_exe: Option<String>,
    pub game_exe: Option<String>,
    pub is_package: bool,
    pub third_party_dxgi: bool,
    pub installed: Option<MenyooInstalled>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PathValidation {
    pub ok: bool,
    pub kind: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MenyooOverrides {
    pub lang: Option<String>,
    pub open_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstallRequest {
    pub package_dir: PathBuf,
    pub target_dir: PathBuf,
    pub mode: MenyooMode,
    pub proxy: MenyooProxy,
    pub chaos: bool,
    pub lang_zh_cn: bool,
    pub open_key: Option<String>,
}

fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix("\\\\?\\UNC\\") {
        return PathBuf::from(format!("\\\\{}", rest));
    }
    if let Some(rest) = text.strip_prefix("\\\\?\\") {
        return PathBuf::from(rest.to_string());
    }
    path
}

fn resolve_display_path(path: &Path) -> PathBuf {
    match fs::canonicalize(path) {
        Ok(canon) => strip_verbatim_prefix(canon),
        Err(_) => path.to_path_buf(),
    }
}

/// True when `p` looks like an extracted Menyoo release package root:
/// contains both `scripts/install.ps1` and `dxgi.dll`.
pub fn is_package_dir(p: &Path) -> bool {
    p.join("scripts").join("install.ps1").is_file() && p.join("dxgi.dll").is_file()
}

fn resolve_package_root(dir: &Path) -> Option<PathBuf> {
    if is_package_dir(dir) {
        return Some(dir.to_path_buf());
    }
    let rd = fs::read_dir(dir).ok()?;
    let mut children: Vec<PathBuf> = Vec::new();
    for entry in rd.flatten() {
        let ft = match entry.file_type() {
            Ok(ft) => ft,
            Err(_) => continue,
        };
        if ft.is_dir() && !ft.is_symlink() {
            children.push(entry.path());
        }
    }
    children.sort();
    children.into_iter().find(|child| is_package_dir(child))
}

/// Case-insensitive equivalent of
/// `^(vodka|larp|larpcity|gimzzy[^\\/]*|larp-amd|darner|mandy|victory|revictory|vesper)\.exe$`.
pub fn is_runner_exe_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    let stem = match lower.strip_suffix(".exe") {
        Some(stem) => stem,
        None => return false,
    };
    matches!(
        stem,
        "vodka"
            | "larp"
            | "larpcity"
            | "larp-amd"
            | "darner"
            | "mandy"
            | "victory"
            | "revictory"
            | "vesper"
    ) || (stem.starts_with("gimzzy") && !stem.contains('\\') && !stem.contains('/'))
}

/// Windows virtual-key code for a configured open key label; falls back to F7 (118).
pub fn open_key_vk(key: &str) -> u32 {
    let trimmed = key.trim();
    match trimmed.to_ascii_uppercase().as_str() {
        "F4" => 115,
        "F5" => 116,
        "F6" => 117,
        "F7" => 118,
        "F8" => 119,
        "F10" => 121,
        "INSERT" => 45,
        _ => trimmed.parse::<u32>().unwrap_or(118),
    }
}

/// PowerShell single-quoted literal escaping (`'` -> `''`).
pub fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn read_text_lossy(path: &Path) -> String {
    match fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).to_string(),
        Err(_) => String::new(),
    }
}

fn read_trimmed(path: &Path) -> String {
    read_text_lossy(path).trim().to_string()
}

fn exe_label(runner_exe: Option<&str>, dir: &Path) -> String {
    if let Some(exe) = runner_exe {
        let lower = exe.to_lowercase();
        let mapped = match lower.as_str() {
            "vodka.exe" => Some("Vodka"),
            "larp.exe" => Some("LARP / LarpCity"),
            "larpcity.exe" => Some("LarpCity"),
            "larp-amd.exe" => Some("larp-amd"),
            "darner.exe" => Some("Darner"),
            "mandy.exe" => Some("Mandy"),
            "victory.exe" => Some("VIctory"),
            "revictory.exe" => Some("ReVIctory"),
            "vesper.exe" => Some("Vesper"),
            _ => None,
        };
        if let Some(label) = mapped {
            return label.to_string();
        }
        return Path::new(exe)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| exe.to_string());
    }
    dir.file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Inspect a candidate launcher/game directory (read-only).
pub fn inspect_dir(path: &Path) -> Option<MenyooInspect> {
    if path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase() == "mods")
        .unwrap_or(false)
    {
        if let Some(parent) = path.parent() {
            if let Ok(rd) = fs::read_dir(parent) {
                for entry in rd.flatten() {
                    if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if is_runner_exe_name(&name) {
                            return None;
                        }
                    }
                }
            }
        }
    }

    let entries = fs::read_dir(path).ok()?;
    let mut files: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            files.push(entry.file_name().to_string_lossy().to_string());
        }
    }
    files.sort_by_key(|name| (name.to_lowercase(), name.clone()));
    let lower: Vec<String> = files.iter().map(|n| n.to_lowercase()).collect();

    let runner_exe = files.iter().find(|n| is_runner_exe_name(n)).cloned();
    let game_exe = files
        .iter()
        .find(|n| n.to_lowercase() == "game_scarlett_master.exe")
        .cloned();

    let mut stuff: Option<(PathBuf, bool)> = None;
    let markers = [
        "version.txt",
        "menyooConfig.ini",
        ".menyoo_dxgi_installed",
        ".menyoo_version_installed",
        ".menyoo_mods_installed",
    ];
    for (sp, is_mods) in [
        (path.join("menyooStuff"), false),
        (path.join("mods").join("menyooStuff"), true),
    ] {
        if markers.iter().any(|m| sp.join(m).exists()) {
            stuff = Some((sp, is_mods));
            break;
        }
    }

    let is_pkg = is_package_dir(path);
    let mut installed: Option<MenyooInstalled> = None;
    if !is_pkg {
        if let Some((stuff_dir, mods_flag)) = &stuff {
            let version_raw = read_trimmed(&stuff_dir.join("version.txt"));
            let version = if version_raw.is_empty() {
                "未知".to_string()
            } else {
                version_raw
            };
            let mode_raw = read_trimmed(&stuff_dir.join("install_mode.txt")).to_lowercase();
            let mode = if matches!(mode_raw.as_str(), "trainer" | "online" | "both") {
                mode_raw
            } else {
                "both".to_string()
            };
            let proxy_rel = if *mods_flag || stuff_dir.join(".menyoo_mods_installed").exists() {
                MenyooProxy::Mods.rel_file().to_string()
            } else if stuff_dir.join(".menyoo_version_installed").exists() {
                MenyooProxy::Version.rel_file().to_string()
            } else {
                MenyooProxy::Dxgi.rel_file().to_string()
            };
            let plugins = stuff_dir.join("plugins");
            let chaos = plugins.join("menyoo_chaos_pack.exe").exists()
                || plugins.join("menyoo_chaos_pack.dll").exists();
            installed = Some(MenyooInstalled {
                version,
                mode,
                proxy_rel,
                stuff_dir: stuff_dir.clone(),
                chaos,
            });
        }
    }

    if runner_exe.is_none() && installed.is_none() && game_exe.is_none() && !is_pkg {
        return None;
    }

    let third_party_dxgi = !is_pkg && installed.is_none() && lower.iter().any(|n| n == "dxgi.dll");
    let name = exe_label(runner_exe.as_deref(), path);

    Some(MenyooInspect {
        dir: resolve_display_path(path),
        name,
        runner_exe,
        game_exe,
        is_package: is_pkg,
        third_party_dxgi,
        installed,
    })
}

fn strip_wrapping_quotes(input: &str) -> &str {
    let mut s = input.trim();
    loop {
        let bytes = s.as_bytes();
        if bytes.len() >= 2
            && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
                || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
        {
            s = s[1..s.len() - 1].trim();
        } else {
            break;
        }
    }
    s
}

/// Validate a user-selected target directory (read-only).
pub fn validate_target_path(raw: &str) -> PathValidation {
    let s = strip_wrapping_quotes(raw);
    if s.is_empty() {
        return PathValidation {
            ok: false,
            kind: "empty".to_string(),
            message: "请输入或选择运行器目录。".to_string(),
        };
    }
    let raw_path = PathBuf::from(s);
    if !raw_path.exists() || !raw_path.is_dir() {
        let shown = resolve_display_path(&raw_path);
        return PathValidation {
            ok: false,
            kind: "missing".to_string(),
            message: format!("目录不存在：{}", shown.display()),
        };
    }
    let p = resolve_display_path(&raw_path);
    let rd = match fs::read_dir(&p) {
        Ok(rd) => rd,
        Err(_) => {
            return PathValidation {
                ok: false,
                kind: "invalid".to_string(),
                message: format!("无法读取目录：{}", p.display()),
            }
        }
    };
    let lower: Vec<String> = rd
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .collect();
    if lower
        .iter()
        .any(|n| n.ends_with(".rpf") || n == "microsoftgame.config")
    {
        return PathValidation {
            ok: false,
            kind: "game-data".to_string(),
            message: "这是原始游戏数据目录（含 *.rpf / MicrosoftGame.Config），为避免破坏游戏文件拒绝写入；请改选启动器/运行器所在目录（含 vodka.exe / larp.exe）或使用 mods\\ 注入方式。".to_string(),
        };
    }
    if is_package_dir(&p) {
        return PathValidation {
            ok: false,
            kind: "package".to_string(),
            message: "这是 Menyoo 安装包源目录，不是运行器目录。请选择 Vodka、Larp\\bin 等运行器所在目录。".to_string(),
        };
    }
    if let Some(info) = inspect_dir(&p) {
        if info.runner_exe.is_some() || info.installed.is_some() {
            return PathValidation {
                ok: true,
                kind: "ok_runner".to_string(),
                message: format!("已识别运行器目录：{}", info.name),
            };
        }
    }
    if lower.iter().any(|n| {
        n == "dxgi.dll" || n == "d3d12core.dll" || n.ends_with(".exe")
    }) {
        return PathValidation {
            ok: true,
            kind: "ok_possible".to_string(),
            message: "目录可读，但未识别到已知运行器特征；仍允许用户确认后继续安装，将由安装脚本再次校验。".to_string(),
        };
    }
    PathValidation {
        ok: false,
        kind: "invalid".to_string(),
        message: "该目录里没有可识别的运行器 .exe 或 Menyoo 特征文件，请确认是否选对了文件夹。".to_string(),
    }
}

fn parse_ini_section(line: &str) -> Option<String> {
    let t = line.trim();
    if t.len() >= 2 && t.starts_with('[') && t.ends_with(']') {
        let inner = &t[1..t.len() - 1];
        if !inner.contains('[') && !inner.contains(']') && !inner.trim().is_empty() {
            return Some(inner.trim().to_string());
        }
    }
    None
}

fn ini_line_matches_key(line: &str, key: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with(';') || t.starts_with('#') || t.starts_with('[') {
        return false;
    }
    match t.find('=') {
        Some(eq) => {
            let left = t[..eq].trim();
            left.to_lowercase() == key.trim().to_lowercase()
        }
        None => false,
    }
}

/// Set an INI key inside a section, case-insensitively, deduplicating duplicate keys.
pub fn set_ini_value(lines: &mut Vec<String>, sec: &str, key: &str, val: &str) {
    let target_sec = sec.trim().to_lowercase();
    let mut start: Option<usize> = None;
    let mut end: usize = lines.len();
    for (i, line) in lines.iter().enumerate() {
        if let Some(name) = parse_ini_section(line) {
            if start.is_some() {
                end = i;
                break;
            }
            if name.to_lowercase() == target_sec {
                start = Some(i);
            }
        }
    }
    let start = match start {
        Some(idx) => idx,
        None => {
            lines.push(String::new());
            lines.push(format!("[{}]", sec));
            lines.push(format!("{} = {}", key, val));
            return;
        }
    };

    let mut first_found = false;
    let mut i = start + 1;
    while i < end {
        if ini_line_matches_key(&lines[i], key) {
            if !first_found {
                lines[i] = format!("{} = {}", key, val);
                first_found = true;
                i += 1;
            } else {
                lines.remove(i);
                end -= 1;
            }
        } else {
            i += 1;
        }
    }
    if !first_found {
        lines.insert(end, format!("{} = {}", key, val));
    }
}

fn timestamp_token() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}-{:09}", dur.as_secs(), dur.subsec_nanos())
}

fn unique_backup_path(cfg: &Path) -> PathBuf {
    let file_name = cfg
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "menyooConfig.ini".to_string());
    let dir = cfg.parent().unwrap_or_else(|| Path::new("."));
    let mut candidate = dir.join(format!(
        "{}.installer-backup-{}",
        file_name,
        timestamp_token()
    ));
    let mut suffix = 1u32;
    while candidate.exists() {
        candidate = dir.join(format!(
            "{}.installer-backup-{}-{}",
            file_name,
            timestamp_token(),
            suffix
        ));
        suffix += 1;
    }
    candidate
}

/// Apply language / open-key overrides to `menyooStuff/menyooConfig.ini`.
pub fn apply_overrides(stuff_dir: &Path, ov: &MenyooOverrides) -> Result<usize, String> {
    if ov.lang.is_none() && ov.open_key.is_none() {
        return Ok(0);
    }
    let cfg = stuff_dir.join("menyooConfig.ini");
    if !cfg.is_file() {
        return Err(format!("未找到配置文件：{}", cfg.display()));
    }
    let backup = unique_backup_path(&cfg);
    fs::copy(&cfg, &backup)
        .map_err(|e| format!("备份 menyooConfig.ini 失败：{}（{}）", backup.display(), e))?;

    let text = read_text_lossy(&cfg);
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let mut updates = 0usize;
    if let Some(lang) = &ov.lang {
        set_ini_value(&mut lines, "ui", "language", lang);
        updates += 1;
    }
    if let Some(open_key) = &ov.open_key {
        let vk = open_key_vk(open_key).to_string();
        set_ini_value(&mut lines, "settings", "open_key", &vk);
        updates += 1;
    }
    let content = lines.join("\r\n");
    let file_name = cfg
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "menyooConfig.ini".to_string());
    let tmp = cfg.with_file_name(format!("{}.tmp-{}", file_name, std::process::id()));
    fs::write(&tmp, content.as_bytes())
        .map_err(|e| format!("写入临时配置失败：{}（{}）", tmp.display(), e))?;
    if let Err(e) = fs::rename(&tmp, &cfg) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("替换配置文件失败：{}（{}）", cfg.display(), e));
    }
    Ok(updates)
}

/// Snapshot existing `menyooConfig.ini` files before install.
pub fn snapshot_configs(target_dir: &Path) -> Vec<PathBuf> {
    let mut backups = Vec::new();
    for sp in [
        target_dir.join("menyooStuff"),
        target_dir.join("mods").join("menyooStuff"),
    ] {
        let cfg = sp.join("menyooConfig.ini");
        if cfg.is_file() {
            let bak = unique_backup_path(&cfg);
            if fs::copy(&cfg, &bak).is_ok() {
                backups.push(bak);
            }
        }
    }
    backups
}

/// Arguments passed to `scripts/install.ps1` for installation.
pub fn script_args_for_install(
    target: &Path,
    mode: MenyooMode,
    proxy: MenyooProxy,
    chaos: bool,
) -> Vec<String> {
    let mut args = vec![
        format!("-GameDir {}", ps_quote(&target.to_string_lossy())),
        "-Mode".to_string(),
        mode.as_arg().to_string(),
        "-ProxyName".to_string(),
        proxy.as_arg().to_string(),
    ];
    if chaos {
        args.push("-WithChaosPack".to_string());
    }
    args
}

/// Arguments passed to `scripts/install.ps1` for uninstallation.
/// Intentionally never adds `-RemoveCoopFirewall` (would require UAC elevation).
pub fn script_args_for_uninstall(target: &Path) -> Vec<String> {
    vec![
        "-Uninstall".to_string(),
        format!("-GameDir {}", ps_quote(&target.to_string_lossy())),
    ]
}

/// Classify a script output line into `"bad"`, `"ok"`, `"warn"` or `"info"`.
pub fn classify_level(line: &str) -> &'static str {
    let lower = line.to_lowercase();
    const BAD: &[&str] = &[
        "error",
        "failed",
        "exception",
        "throw",
        "refus",
        "denied",
        "cannot",
        "not found",
        "abort",
        "cancel",
        "失败",
        "错误",
        "异常",
        "拒绝",
        "无法",
        "取消",
        "中止",
        "未找到",
        "找不到",
        "未完成",
    ];
    if BAD.iter().any(|kw| lower.contains(kw)) {
        return "bad";
    }
    const OK: &[&str] = &[
        "success",
        "installed",
        "complete",
        "verified",
        "added",
        "allowed",
        "removed",
        "already",
        "updated",
        "[ok]",
        "成功",
        "已安装",
        "安装完成",
        "完成",
        "已验证",
        "已添加",
        "已允许",
        "已移除",
        "已卸载",
        "已更新",
        "已存在",
    ];
    if OK.iter().any(|kw| lower.contains(kw)) {
        return "ok";
    }
    const WARN: &[&str] = &[
        "warn",
        "skip",
        "note",
        "not elevated",
        "uac",
        "fallback",
        "警告",
        "跳过",
        "注意",
        "未提权",
        "需要管理员",
        "回退",
        "提示",
    ];
    if WARN.iter().any(|kw| lower.contains(kw)) {
        return "warn";
    }
    "info"
}

fn strip_ansi(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '\x1b' && i + 1 < chars.len() && chars[i + 1] == '[' {
            i += 2;
            while i < chars.len() {
                let c = chars[i];
                i += 1;
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn build_wrapped_command(script: &Path, args: &[String]) -> String {
    let script_quoted = ps_quote(&script.to_string_lossy());
    let arg_line = args.join(" ");
    format!(
        "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[System.Text.Encoding]::UTF8; $OutputEncoding=[System.Text.Encoding]::UTF8; $env:MENYOO_NO_PAUSE='1'; & {} {} 2>&1",
        script_quoted, arg_line
    )
}

#[cfg(windows)]
fn kill_process_tree(pid: u32) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

#[cfg(not(windows))]
fn kill_process_tree(_pid: u32) {}

#[cfg(windows)]
fn apply_no_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn apply_no_window(_cmd: &mut Command) {}

/// Run `pkg_dir/scripts/install.ps1` with the given arguments, streaming lines to `on_line`.
/// Returns the process exit code, `-1` on missing script/spawn error, or `-2` when cancelled.
pub fn run_install_script(
    pkg_dir: &Path,
    args: &[String],
    cancel: &AtomicBool,
    on_line: &dyn Fn(&str),
) -> i32 {
    let script = pkg_dir.join("scripts").join("install.ps1");
    if !script.is_file() {
        on_line(&format!("[错误] 未找到安装脚本：{}", script.display()));
        return -1;
    }
    let wrapped = build_wrapped_command(&script, args);
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &wrapped,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .current_dir(pkg_dir)
    .env("MENYOO_NO_PAUSE", "1");
    apply_no_window(&mut cmd);

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            on_line(&format!("[错误] 启动 PowerShell 失败：{}", err));
            return -1;
        }
    };

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel::<String>();
    let out_handle = std::thread::spawn(move || {
        if let Some(out) = stdout {
            let mut reader = BufReader::new(out);
            let mut buf: Vec<u8> = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf) {
                    Ok(0) => break,
                    Ok(_) => {
                        let raw = String::from_utf8_lossy(&buf);
                        let trimmed = raw.trim_end_matches(['\r', '\n']);
                        let clean = strip_ansi(trimmed);
                        if !clean.is_empty() {
                            let _ = tx.send(clean);
                        }
                    }
                    Err(_) => break,
                }
            }
        }
    });
    let err_handle = std::thread::spawn(move || {
        if let Some(err) = stderr {
            let mut reader = BufReader::new(err);
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(_) => continue,
                    Err(_) => break,
                }
            }
        }
    });

    let mut cancelled = false;
    let mut timed_out = false;
    let start_wait = std::time::Instant::now();
    let mut child_exited_at: Option<std::time::Instant> = None;
    let mut exit_code: Option<i32> = None;
    let mut pipe_closed = false;
    loop {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        if start_wait.elapsed().as_secs() > 900 {
            timed_out = true;
            break;
        }
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(line) => on_line(&line),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                pipe_closed = true;
                while let Ok(line) = rx.try_recv() {
                    on_line(&line);
                }
            }
        }
        if child_exited_at.is_none() {
            match child.try_wait() {
                Ok(Some(st)) => {
                    exit_code = Some(st.code().unwrap_or(-1));
                    child_exited_at = Some(std::time::Instant::now());
                }
                Ok(None) => {}
                Err(_) => {
                    child_exited_at = Some(std::time::Instant::now());
                }
            }
        }
        if child_exited_at.is_some() {
            let quiet_elapsed = child_exited_at.map(|t| t.elapsed() >= Duration::from_secs(5)).unwrap_or(false);
            if pipe_closed || quiet_elapsed {
                break;
            }
        } else if pipe_closed {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    if cancelled || timed_out {
        let pid = child.id();
        kill_process_tree(pid);
        let _ = child.kill();
        let _ = child.wait();
        on_line(&format!("[错误] {}", if timed_out { "官方 PowerShell 执行超时（900 秒），已终止其进程树" } else { "操作已取消，已终止本次脚本进程树" }));
        let j_end = std::time::Instant::now() + Duration::from_secs(3);
        while !out_handle.is_finished() && std::time::Instant::now() < j_end {
            std::thread::sleep(Duration::from_millis(50));
        }
        if out_handle.is_finished() { let _ = out_handle.join(); }
        if err_handle.is_finished() { let _ = err_handle.join(); }
        return -2;
    }

    let code = match exit_code {
        Some(c) => c,
        None => child.wait().ok().and_then(|s| s.code()).unwrap_or(-1),
    };
    while let Ok(line) = rx.try_recv() {
        on_line(&line);
    }
    if child_exited_at.map(|t| t.elapsed() < Duration::from_secs(5)).unwrap_or(true) {
        let _ = out_handle.join();
        let _ = err_handle.join();
    }
    if cancel.load(Ordering::Relaxed) {
        return -2;
    }
    code
}

/// Install Menyoo using the official `scripts/install.ps1` script.
/// Never passes `-AllowCoopFirewall` / `-RemoveCoopFirewall` (no UAC prompts).
pub fn execute_install(
    req: &InstallRequest,
    cancel: &AtomicBool,
    on_line: &dyn Fn(&str),
) -> Result<String, String> {
    let package_root = resolve_package_root(&req.package_dir).ok_or_else(|| {
        "所选 Menyoo 安装包目录无效（缺少 scripts/install.ps1 或 dxgi.dll）".to_string()
    })?;
    let validation = validate_target_path(&req.target_dir.to_string_lossy());
    if !validation.ok {
        return Err(validation.message);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消".to_string());
    }
    let backups = snapshot_configs(&req.target_dir);
    on_line(&format!("[备份] 已备份 {} 份现有配置", backups.len()));
    for bak in &backups {
        on_line(&format!("[备份] 配置备份：{}", bak.display()));
    }

    let args = script_args_for_install(&req.target_dir, req.mode, req.proxy, req.chaos);
    let code = run_install_script(&package_root, &args, cancel, on_line);
    if code == -2 {
        return Err("已取消（已备份原配置）".to_string());
    }
    if code != 0 {
        return Err(format!("官方安装脚本执行失败，退出码 {code}"));
    }
    let fresh = inspect_dir(&req.target_dir).ok_or_else(|| {
        "安装脚本返回成功，但未在目标目录检测到 Menyoo 安装标记，请检查日志与安全软件拦截记录"
            .to_string()
    })?;
    let installed = fresh.installed.as_ref().ok_or_else(|| {
        "安装脚本返回成功，但未在目标目录检测到 Menyoo 安装标记，请检查日志与安全软件拦截记录"
            .to_string()
    })?;

    if req.lang_zh_cn || req.open_key.is_some() {
        let ov = MenyooOverrides {
            lang: if req.lang_zh_cn {
                Some("zh-CN".to_string())
            } else {
                None
            },
            open_key: req.open_key.clone(),
        };
        match apply_overrides(&installed.stuff_dir, &ov) {
            Ok(count) => on_line(&format!("[配置] 已写入 {} 项预置参数", count)),
            Err(err) => on_line(&format!("[配置] 警告：写入预置参数失败（安装已成功）：{err}")),
        }
    }

    let summary = serde_json::json!({
        "version": installed.version,
        "proxy_rel": installed.proxy_rel,
        "target_dir": req.target_dir.to_string_lossy(),
        "mode": req.mode.as_arg(),
        "stuff_dir": installed.stuff_dir.to_string_lossy(),
    });
    Ok(summary.to_string())
}

fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

fn copy_file_with_budget(
    src: &Path,
    dst: &Path,
    budget: u64,
    copied_bytes: &mut u64,
    on_line: &dyn Fn(&str),
) -> Result<bool, String> {
    let meta = fs::symlink_metadata(src)
        .map_err(|e| format!("读取备份源失败：{}（{}）", src.display(), e))?;
    let len = meta.len();
    if len > budget.saturating_sub(*copied_bytes) {
        on_line(&format!(
            "[备份] 跳过超出单目标备份上限（{} MB）的文件：{}",
            budget / (1024 * 1024),
            src.display()
        ));
        return Ok(false);
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建备份目录失败：{}（{}）", parent.display(), e))?;
    }
    fs::copy(src, dst)
        .map_err(|e| format!("备份文件失败：{} -> {}（{}）", src.display(), dst.display(), e))?;
    *copied_bytes += len;
    Ok(true)
}

fn copy_dir_backup_recursive(
    src_dir: &Path,
    root_stuff: &Path,
    dst_dir: &Path,
    budget: u64,
    copied_bytes: &mut u64,
    count: &mut usize,
    on_line: &dyn Fn(&str),
) -> Result<(), String> {
    let rd = match fs::read_dir(src_dir) {
        Ok(rd) => rd,
        Err(_) => return Ok(()),
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for src in entries {
        let meta = match fs::symlink_metadata(&src) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if is_reparse_or_symlink(&meta) {
            on_line(&format!(
                "[备份] 跳过符号链接/目录联接：{}",
                src.display()
            ));
            continue;
        }
        let name = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let lower = name.to_lowercase();
        if lower.starts_with(".menyoo_")
            || lower.ends_with(".log")
            || lower.contains(".installer-backup-")
        {
            continue;
        }
        if meta.is_dir() {
            copy_dir_backup_recursive(
                &src,
                root_stuff,
                dst_dir,
                budget,
                copied_bytes,
                count,
                on_line,
            )?;
        } else if meta.is_file() {
            let rel = src.strip_prefix(root_stuff).unwrap_or(&src);
            let parent_rel = rel.parent().unwrap_or_else(|| Path::new(""));
            let dst = dst_dir.join(parent_rel).join(&name);
            if copy_file_with_budget(&src, &dst, budget, copied_bytes, on_line)? {
                *count += 1;
                on_line(&format!("[备份] {} -> {}", src.display(), dst.display()));
            }
        }
    }
    Ok(())
}

fn backup_user_data_with_budget(
    stuff_dir: &Path,
    target_backup_dir: &Path,
    budget: u64,
    on_line: &dyn Fn(&str),
) -> Result<usize, String> {
    if !stuff_dir.is_dir() {
        return Ok(0);
    }
    fs::create_dir_all(target_backup_dir)
        .map_err(|e| format!("创建备份目录失败：{}（{}）", target_backup_dir.display(), e))?;
    on_line(&format!(
        "[备份] 用户数据备份目录：{}",
        target_backup_dir.display()
    ));
    let mut copied_bytes = 0u64;
    let mut count = 0usize;
    let user_files = [
        "menyooconfig.ini",
        "favourites.ini",
        "menufavourites.tsv",
        "teleports.json",
        "saved_outfits.json",
        "keybinds.ini",
        "startup_preset.ini",
    ];
    let user_dirs = [
        "saves",
        "wardrobe",
        "vehicles",
        "outfits",
        "loadouts",
        "spooner",
        "maps",
        "scripts",
        "headers",
    ];
    let rd = fs::read_dir(stuff_dir)
        .map_err(|e| format!("读取用户数据目录失败：{}（{}）", stuff_dir.display(), e))?;
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for src in entries {
        let meta = match fs::symlink_metadata(&src) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if is_reparse_or_symlink(&meta) {
            on_line(&format!(
                "[备份] 跳过符号链接/目录联接：{}",
                src.display()
            ));
            continue;
        }
        let name = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let lower = name.to_lowercase();
        if meta.is_file() {
            if lower.contains(".installer-backup-")
                || lower.starts_with(".menyoo_")
                || lower.ends_with(".log")
            {
                continue;
            }
            if user_files.contains(&lower.as_str()) {
                let dst = target_backup_dir.join(&name);
                if copy_file_with_budget(&src, &dst, budget, &mut copied_bytes, on_line)? {
                    count += 1;
                    on_line(&format!("[备份] {} -> {}", src.display(), dst.display()));
                }
            }
        } else if meta.is_dir() && user_dirs.contains(&lower.as_str()) {
            // Skip bundled scripts/Headers resources that are not user content.
            let is_scripts = lower == "scripts";
            let is_headers = lower == "headers";
            let mut sub = Vec::new();
            if let Ok(srd) = fs::read_dir(&src) {
                for e in srd.flatten() {
                    sub.push(e.path());
                }
            }
            sub.sort();
            for child in sub {
                let cm = match fs::symlink_metadata(&child) {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                if is_reparse_or_symlink(&cm) {
                    on_line(&format!(
                        "[备份] 跳过符号链接/目录联接：{}",
                        child.display()
                    ));
                    continue;
                }
                let cname = child
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let clower = cname.to_lowercase();
                if (is_scripts && matches!(clower.as_str(), "readme.txt" | "demo_stunt_boost.ms"))
                    || (is_headers && clower == "readme.txt")
                {
                    continue;
                }
                if cm.is_dir() {
                    copy_dir_backup_recursive(
                        &child,
                        stuff_dir,
                        target_backup_dir,
                        budget,
                        &mut copied_bytes,
                        &mut count,
                        on_line,
                    )?;
                } else if cm.is_file() {
                    if clower.starts_with(".menyoo_")
                        || clower.ends_with(".log")
                        || clower.contains(".installer-backup-")
                    {
                        continue;
                    }
                    let rel = child.strip_prefix(stuff_dir).unwrap_or(&child);
                    let dst = target_backup_dir.join(rel);
                    if copy_file_with_budget(
                        &child,
                        &dst,
                        budget,
                        &mut copied_bytes,
                        on_line,
                    )? {
                        count += 1;
                        on_line(&format!("[备份] {} -> {}", child.display(), dst.display()));
                    }
                }
            }
        }
    }
    Ok(count)
}

fn bytes_contain_ascii(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn bytes_contain_utf16le(haystack: &[u8], needle: &str) -> bool {
    let pat: Vec<u8> = needle
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    if pat.is_empty() || haystack.len() < pat.len() {
        return false;
    }
    let even_len = haystack.len() - (haystack.len() % 2);
    haystack[..even_len].windows(pat.len()).any(|w| w == pat)
}

/// Mirrors official `Test-IsMenyooProxyDll` binary signature checks.
fn test_is_menyoo_proxy_dll(path: &Path) -> bool {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return false,
    };
    if !meta.is_file() {
        return false;
    }
    let len = meta.len();
    if len < 16 || len > 32 * 1024 * 1024 {
        return false;
    }
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(_) => return false,
    };
    bytes_contain_ascii(&bytes, b"MenyooDX12ProxyMarker")
        || bytes_contain_ascii(&bytes, b"menyoo_proxy.log")
        || bytes_contain_ascii(&bytes, b"menyoo_dx12_proxy")
        || bytes_contain_utf16le(&bytes, "Menyoo DX12")
        || bytes_contain_utf16le(&bytes, "menyoo_dx12_proxy")
}

fn is_dll_or_asi(path: &Path) -> bool {
    path.extension()
        .map(|ext| {
            let e = ext.to_string_lossy().to_lowercase();
            e == "dll" || e == "asi"
        })
        .unwrap_or(false)
}

fn collect_proxy_dll_candidates(dir: &Path) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for rel in [
        "dxgi.dll",
        "version.dll",
        "dxgi_chain.dll",
        "dinput8.dll",
        "winmm.dll",
        "dxgi-original.dll",
        "MenyooDX12.dll",
        "MenyooDX12.asi",
        "mods\\MenyooDX12.dll",
        "mods\\MenyooDX12.asi",
        "mods\\menyoo.dll",
        "plugins\\dxgi.dll",
        "plugins\\MenyooDX12.dll",
        "plugins\\MenyooDX12.asi",
    ] {
        candidates.push(dir.join(rel));
    }
    let mods_dir = dir.join("mods");
    if mods_dir.is_dir() {
        if let Ok(rd) = fs::read_dir(&mods_dir) {
            let mut files: Vec<PathBuf> = Vec::new();
            let mut subdirs: Vec<PathBuf> = Vec::new();
            for entry in rd.flatten() {
                let p = entry.path();
                let ft = match entry.file_type() {
                    Ok(ft) => ft,
                    Err(_) => continue,
                };
                if ft.is_file() && is_dll_or_asi(&p) {
                    files.push(p);
                } else if ft.is_dir()
                    && !entry
                        .file_name()
                        .to_string_lossy()
                        .eq_ignore_ascii_case("menyooStuff")
                {
                    subdirs.push(p);
                }
            }
            files.sort();
            candidates.extend(files);
            subdirs.sort();
            for sub in subdirs.into_iter().take(12) {
                if let Ok(srd) = fs::read_dir(&sub) {
                    let mut sub_files: Vec<PathBuf> = srd
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| p.is_file() && is_dll_or_asi(p))
                        .collect();
                    sub_files.sort();
                    candidates.extend(sub_files);
                }
            }
        }
    }
    let plugins_dir = dir.join("plugins");
    if plugins_dir.is_dir() {
        if let Ok(rd) = fs::read_dir(&plugins_dir) {
            let mut files: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && is_dll_or_asi(p))
                .collect();
            files.sort();
            candidates.extend(files);
        }
    }
    candidates
}

/// Official `Test-HasMenyooInstall` equivalent: checks the official marker files
/// and Menyoo proxy DLL signatures (so directories without official markers, e.g.
/// only containing `menyooStuff/menyooConfig.ini` or `dxgi.dll.bak`, are NOT treated as installed).
pub fn has_official_menyoo_marker(target: &Path) -> bool {
    let meta = match fs::symlink_metadata(target) {
        Ok(m) => m,
        Err(_) => return false,
    };
    if !meta.is_dir() {
        return false;
    }
    // Official script refuses to treat its own release package root as installed.
    if is_package_dir(target) {
        return false;
    }
    for rel in [
        "menyooStuff\\.menyoo_dxgi_installed",
        "menyooStuff\\.menyoo_version_installed",
        "menyooStuff\\.menyoo_mods_installed",
        "mods\\menyooStuff\\.menyoo_mods_installed",
        "menyooStuff\\version.txt",
        "menyooStuff\\menyoo_proxy.log",
        "mods\\menyooStuff\\version.txt",
        "mods\\menyooStuff\\menyoo_proxy.log",
    ] {
        if target.join(rel).is_file() {
            return true;
        }
    }
    for cand in collect_proxy_dll_candidates(target) {
        if cand.is_file() && test_is_menyoo_proxy_dll(&cand) {
            return true;
        }
    }
    false
}

/// Uninstall Menyoo from each target directory using the official `-Uninstall` script,
/// backing up user data under `backup_root/menyoo-<timestamp>/<target-name>` first.
/// Never passes `-RemoveCoopFirewall` (no UAC prompts).
/// Targets without official Menyoo markers are skipped before any backup/script call.
pub fn execute_uninstall(
    package_dir: &Path,
    targets: &[PathBuf],
    backup_root: &Path,
    cancel: &AtomicBool,
    on_line: &dyn Fn(&str),
) -> Result<Vec<PathBuf>, String> {
    let package_root = resolve_package_root(package_dir).ok_or_else(|| {
        "所选 Menyoo 安装包目录无效（缺少 scripts/install.ps1 或 dxgi.dll）".to_string()
    })?;
    if targets.is_empty() {
        return Err("未指定要卸载的目录".to_string());
    }

    let stamp = timestamp_token();
    let backup_base = backup_root.join(format!("menyoo-{}", stamp));
    let mut removed: Vec<PathBuf> = Vec::new();
    let mut skipped = 0usize;

    for (idx, target) in targets.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(format!(
                "卸载已取消（已完成 {} 个目录）",
                removed.len()
            ));
        }
        if !has_official_menyoo_marker(target) {
            on_line(&format!(
                "[跳过] 未检测到 Menyoo 官方安装标记，不执行卸载：{}",
                target.display()
            ));
            skipped += 1;
            continue;
        }
        let stuff_dir = inspect_dir(target).and_then(|info| info.installed.map(|i| i.stuff_dir));
        if let Some(stuff) = stuff_dir {
            let target_name = target
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("target-{}", idx));
            let mut target_backup = backup_base.join(&target_name);
            if target_backup.exists() {
                target_backup = backup_base.join(format!("{}-{}", target_name, idx));
            }
            backup_user_data_with_budget(
                &stuff,
                &target_backup,
                MAX_BACKUP_BYTES_PER_TARGET,
                on_line,
            )?;
        } else {
            on_line(&format!(
                "[备份] 未检测到 Menyoo 数据目录，跳过备份：{}",
                target.display()
            ));
        }

        on_line(&format!("[卸载] {}", target.display()));
        let args = script_args_for_uninstall(target);
        let code = run_install_script(&package_root, &args, cancel, on_line);
        if code == -2 {
            return Err(format!(
                "卸载已取消（已完成 {} 个目录）",
                removed.len()
            ));
        }
        if code != 0 {
            return Err(format!(
                "卸载失败：已成功卸载 {} 个目录；失败目录：{}（退出码 {}）",
                removed.len(),
                target.display(),
                code
            ));
        }
        removed.push(target.clone());
    }

    if removed.is_empty() && skipped == targets.len() {
        return Err("没有任何所选目录安装了 Menyoo，未执行卸载（未改动任何文件）".to_string());
    }
    if skipped > 0 {
        on_line(&format!("[跳过] 共跳过 {} 个未安装 Menyoo 的目录", skipped));
    }

    let mut not_clean: Vec<String> = Vec::new();
    for target in &removed {
        if has_official_menyoo_marker(target) {
            not_clean.push(target.display().to_string());
        }
    }
    if !not_clean.is_empty() {
        return Err(format!(
            "卸载后仍检测到 Menyoo 安装标记：{}",
            not_clean.join("；")
        ));
    }

    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let pid = std::process::id();
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let seq = COUNTER.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!(
                "ck_menyoo_test_{}_{}_{}_{}",
                tag, pid, nanos, seq
            ));
            fs::create_dir_all(&path).expect("create temp dir");
            TempDir { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, bytes).expect("write file");
    }

    fn make_package(root: &Path) {
        write_file(&root.join("scripts").join("install.ps1"), b"# stub\n");
        write_file(&root.join("dxgi.dll"), b"stub-dll");
    }

    #[test]
    fn is_package_dir_positive_and_negative() {
        let tmp = TempDir::new("pkg");
        assert!(!is_package_dir(&tmp.path));
        fs::create_dir_all(tmp.path.join("scripts")).unwrap();
        write_file(&tmp.path.join("scripts").join("install.ps1"), b"x");
        assert!(!is_package_dir(&tmp.path));
        write_file(&tmp.path.join("dxgi.dll"), b"x");
        assert!(is_package_dir(&tmp.path));
        fs::remove_file(tmp.path.join("dxgi.dll")).unwrap();
        assert!(!is_package_dir(&tmp.path));
        assert!(!is_package_dir(&tmp.path.join("does-not-exist")));
    }

    #[test]
    fn runner_exe_name_boundaries() {
        for name in [
            "vodka.exe",
            "VODKA.EXE",
            "larp.exe",
            "larpcity.exe",
            "LarpCity.EXE",
            "gimzzy.exe",
            "gimzzy-cn.exe",
            "GIMZZY_v2.exe",
            "larp-amd.exe",
            "darner.exe",
            "mandy.exe",
            "victory.exe",
            "revictory.exe",
            "vesper.exe",
        ] {
            assert!(is_runner_exe_name(name), "should match: {name}");
        }
        for name in [
            "myvodka2.exe",
            "fakevodka.exe",
            "vodka2.exe",
            "vodka.exe.bak",
            "gimzzy/a.exe",
            "gimzzy\\b.exe",
            "vodka.exe.exe",
            "game_scarlett_master.exe",
            "",
        ] {
            assert!(!is_runner_exe_name(name), "should not match: {name}");
        }
    }

    #[test]
    fn ps_quote_escapes_single_quotes() {
        assert_eq!(ps_quote("C:\\a'b"), "'C:\\a''b'");
        assert_eq!(ps_quote("it's 'quoted'"), "'it''s ''quoted'''");
        assert_eq!(ps_quote("plain"), "'plain'");
        assert_eq!(ps_quote(""), "''");
    }

    #[test]
    fn open_key_mapping_and_fallback() {
        assert_eq!(open_key_vk("F4"), 115);
        assert_eq!(open_key_vk("F5"), 116);
        assert_eq!(open_key_vk("F6"), 117);
        assert_eq!(open_key_vk("F7"), 118);
        assert_eq!(open_key_vk("F8"), 119);
        assert_eq!(open_key_vk("F10"), 121);
        assert_eq!(open_key_vk("Insert"), 45);
        assert_eq!(open_key_vk("f7"), 118);
        assert_eq!(open_key_vk(" 120 "), 120);
        assert_eq!(open_key_vk("not-a-key"), 118);
        assert_eq!(open_key_vk(""), 118);
    }

    #[test]
    fn mode_and_proxy_helpers() {
        assert_eq!(MenyooMode::Trainer.as_arg(), "trainer");
        assert_eq!(MenyooMode::Online.as_arg(), "online");
        assert_eq!(MenyooMode::Both.as_arg(), "both");
        assert_eq!(MenyooMode::from_arg("Trainer"), Some(MenyooMode::Trainer));
        assert_eq!(MenyooMode::from_arg(" ONLINE "), Some(MenyooMode::Online));
        assert_eq!(MenyooMode::from_arg("nope"), None);
        assert!(MenyooMode::Trainer.label().contains("Trainer"));

        assert_eq!(MenyooProxy::Dxgi.as_arg(), "dxgi");
        assert_eq!(MenyooProxy::Version.as_arg(), "version");
        assert_eq!(MenyooProxy::Mods.as_arg(), "mods");
        assert_eq!(MenyooProxy::Dxgi.rel_file(), "dxgi.dll");
        assert_eq!(MenyooProxy::Version.rel_file(), "version.dll");
        assert_eq!(MenyooProxy::Mods.rel_file(), "mods\\MenyooDX12.dll");
        assert_eq!(MenyooProxy::from_arg("MODS"), Some(MenyooProxy::Mods));
        assert_eq!(MenyooProxy::from_arg("x"), None);
        assert!(MenyooProxy::Mods.label().contains("mods"));
    }

    #[test]
    fn inspect_dir_proxy_priority_mode_version_chaos() {
        let tmp = TempDir::new("inspect");
        let root = tmp.path.join("Vodka");
        write_file(&root.join("vodka.exe"), b"MZ");
        write_file(&root.join("menyooStuff").join("version.txt"), b" 4.3.2 \r\n");
        write_file(&root.join("menyooStuff").join("install_mode.txt"), b"online\r\n");
        let info = inspect_dir(&root).expect("inspect root");
        assert_eq!(info.name, "Vodka");
        assert_eq!(info.runner_exe.as_deref(), Some("vodka.exe"));
        assert!(info.game_exe.is_none());
        assert!(!info.is_package);
        assert!(!info.third_party_dxgi);
        let inst = info.installed.as_ref().expect("installed");
        assert_eq!(inst.version, "4.3.2");
        assert_eq!(inst.mode, "online");
        assert_eq!(inst.proxy_rel, "dxgi.dll");
        assert!(!inst.chaos);
        assert_eq!(inst.stuff_dir, root.join("menyooStuff"));

        write_file(&root.join("menyooStuff").join(".menyoo_version_installed"), b"1");
        let info2 = inspect_dir(&root).unwrap();
        assert_eq!(info2.installed.as_ref().unwrap().proxy_rel, "version.dll");

        write_file(&root.join("menyooStuff").join(".menyoo_mods_installed"), b"1");
        let info3 = inspect_dir(&root).unwrap();
        assert_eq!(
            info3.installed.as_ref().unwrap().proxy_rel,
            "mods\\MenyooDX12.dll"
        );

        write_file(&root.join("menyooStuff").join("install_mode.txt"), b"bogus");
        let info4 = inspect_dir(&root).unwrap();
        assert_eq!(info4.installed.as_ref().unwrap().mode, "both");

        fs::remove_file(root.join("menyooStuff").join("version.txt")).unwrap();
        let info5 = inspect_dir(&root).unwrap();
        assert_eq!(info5.installed.as_ref().unwrap().version, "未知");

        write_file(
            &root.join("menyooStuff").join("plugins").join("menyoo_chaos_pack.dll"),
            b"chaos",
        );
        let info6 = inspect_dir(&root).unwrap();
        assert!(info6.installed.as_ref().unwrap().chaos);
    }

    #[test]
    fn inspect_dir_mods_subdir_with_parent_runner_returns_none() {
        let tmp = TempDir::new("mods_skip");
        let root = tmp.path.join("Runner");
        write_file(&root.join("vodka.exe"), b"MZ");
        write_file(
            &root.join("mods").join("menyooStuff").join("version.txt"),
            b"4.0.0",
        );
        assert!(inspect_dir(&root.join("mods")).is_none());

        // Without a runner exe in parent, mods is still inspectable.
        let other = tmp.path.join("Other");
        write_file(
            &other.join("mods").join("menyooStuff").join("version.txt"),
            b"4.0.0",
        );
        let info = inspect_dir(&other).expect("root with mods inspect");
        assert_eq!(
            info.installed.as_ref().unwrap().proxy_rel,
            "mods\\MenyooDX12.dll"
        );
        assert_eq!(
            info.installed.as_ref().unwrap().stuff_dir,
            other.join("mods").join("menyooStuff")
        );
    }

    #[test]
    fn inspect_dir_package_third_party_and_empty() {
        let tmp = TempDir::new("inspect_misc");
        let pkg = tmp.path.join("Package");
        make_package(&pkg);
        let pkg_info = inspect_dir(&pkg).expect("package inspect");
        assert!(pkg_info.is_package);
        assert!(pkg_info.installed.is_none());
        assert!(!pkg_info.third_party_dxgi);

        let runner = tmp.path.join("RunnerDir");
        write_file(&runner.join("larpcity.exe"), b"MZ");
        write_file(&runner.join("dxgi.dll"), b"third-party");
        let third = inspect_dir(&runner).expect("runner inspect");
        assert!(third.third_party_dxgi);
        assert_eq!(third.name, "LarpCity");

        let empty = tmp.path.join("Empty");
        fs::create_dir_all(&empty).unwrap();
        assert!(inspect_dir(&empty).is_none());
    }

    #[test]
    fn inspect_dir_game_exe_and_gimzzy_label() {
        let tmp = TempDir::new("game_exe");
        let dir = tmp.path.join("SomeGame");
        write_file(&dir.join("game_scarlett_master.exe"), b"MZ");
        write_file(&dir.join("gimzzy-cn.exe"), b"MZ");
        let info = inspect_dir(&dir).expect("game dir");
        assert_eq!(info.game_exe.as_deref(), Some("game_scarlett_master.exe"));
        assert_eq!(info.runner_exe.as_deref(), Some("gimzzy-cn.exe"));
        assert_eq!(info.name, "gimzzy-cn");
    }

    #[test]
    fn validate_target_path_empty_missing_invalid() {
        let empty = validate_target_path("   ");
        assert!(!empty.ok);
        assert_eq!(empty.kind, "empty");

        let tmp = TempDir::new("validate_basic");
        let missing = validate_target_path(&tmp.path.join("nope").to_string_lossy());
        assert!(!missing.ok);
        assert_eq!(missing.kind, "missing");

        let invalid = validate_target_path(&tmp.path.to_string_lossy());
        assert!(!invalid.ok);
        assert_eq!(invalid.kind, "invalid");
    }

    #[test]
    fn validate_target_path_game_data_and_package() {
        let tmp = TempDir::new("validate_guard");
        let game = tmp.path.join("GameData");
        write_file(&game.join("common.RPF"), b"rpf");
        let v1 = validate_target_path(&game.to_string_lossy());
        assert!(!v1.ok);
        assert_eq!(v1.kind, "game-data");
        assert!(v1.message.contains("原始游戏数据"));
        assert!(v1.message.contains("拒绝"));

        let game2 = tmp.path.join("GameData2");
        write_file(&game2.join("MicrosoftGame.Config"), b"cfg");
        let v2 = validate_target_path(&format!(" \"{}\" ", game2.display()));
        assert!(!v2.ok);
        assert_eq!(v2.kind, "game-data");

        let pkg = tmp.path.join("Pkg");
        make_package(&pkg);
        let v3 = validate_target_path(&pkg.to_string_lossy());
        assert!(!v3.ok);
        assert_eq!(v3.kind, "package");
        assert!(v3.message.contains("安装包"));
    }

    #[test]
    fn validate_target_path_runner_and_possible() {
        let tmp = TempDir::new("validate_ok");
        let runner = tmp.path.join("Vodka");
        write_file(&runner.join("vodka.exe"), b"MZ");
        let v1 = validate_target_path(&runner.to_string_lossy());
        assert!(v1.ok);
        assert_eq!(v1.kind, "ok_runner");

        let possible = tmp.path.join("Possible");
        write_file(&possible.join("dxgi.dll"), b"dll");
        let v2 = validate_target_path(&possible.to_string_lossy());
        assert!(v2.ok);
        assert_eq!(v2.kind, "ok_possible");
        assert!(v2.message.contains("未识别到"));

        let possible2 = tmp.path.join("Possible2");
        write_file(&possible2.join("something.exe"), b"MZ");
        let v3 = validate_target_path(&possible2.to_string_lossy());
        assert!(v3.ok);
        assert_eq!(v3.kind, "ok_possible");
    }

    #[test]
    fn set_ini_value_replaces_first_and_dedupes_duplicates() {
        let mut lines: Vec<String> = vec![
            "[ui]".to_string(),
            "language = en".to_string(),
            "language = de".to_string(),
            "theme = dark".to_string(),
            "[settings]".to_string(),
            "language = fr".to_string(),
        ];
        set_ini_value(&mut lines, "ui", "language", "zh-CN");
        assert_eq!(lines[1], "language = zh-CN");
        assert_eq!(
            lines
                .iter()
                .filter(|l| l.to_lowercase().contains("language"))
                .count(),
            2
        );
        let settings_idx = lines.iter().position(|l| l == "[settings]").unwrap();
        assert_eq!(lines[settings_idx + 1], "language = fr");
        assert_eq!(
            lines.iter().filter(|l| *l == "language = zh-CN").count(),
            1
        );
    }

    #[test]
    fn set_ini_value_case_insensitive_section_and_key() {
        let mut lines: Vec<String> = vec![
            "[UI]".to_string(),
            "  Language = en".to_string(),
            "[Settings]".to_string(),
            "OPEN_KEY = 119".to_string(),
        ];
        set_ini_value(&mut lines, "ui", "language", "zh-CN");
        set_ini_value(&mut lines, "settings", "open_key", "118");
        assert_eq!(lines[1], "language = zh-CN");
        assert_eq!(lines[3], "open_key = 118");
    }

    #[test]
    fn set_ini_value_inserts_and_appends_section() {
        let mut lines: Vec<String> = vec![
            "[ui]".to_string(),
            "theme = dark".to_string(),
            "[other]".to_string(),
            "x = 1".to_string(),
        ];
        set_ini_value(&mut lines, "ui", "language", "zh-CN");
        assert_eq!(lines[2], "language = zh-CN");
        assert_eq!(lines[3], "[other]");

        let mut empty: Vec<String> = Vec::new();
        set_ini_value(&mut empty, "settings", "open_key", "118");
        assert_eq!(
            empty,
            vec![
                String::new(),
                "[settings]".to_string(),
                "open_key = 118".to_string()
            ]
        );

        let mut lines2: Vec<String> = vec!["[ui]".to_string(), "theme = dark".to_string()];
        set_ini_value(&mut lines2, "ui", "language", "zh-CN");
        assert_eq!(lines2.last().unwrap(), "language = zh-CN");
    }

    #[test]
    fn apply_overrides_backup_crlf_and_values() {
        let tmp = TempDir::new("overrides");
        let stuff = tmp.path.join("menyooStuff");
        let cfg = stuff.join("menyooConfig.ini");
        let original = "[ui]\r\nlanguage = en\r\n[settings]\r\nopen_key = 119\r\n";
        write_file(&cfg, original.as_bytes());

        let ov = MenyooOverrides {
            lang: Some("zh-CN".to_string()),
            open_key: Some("F7".to_string()),
        };
        let count = apply_overrides(&stuff, &ov).expect("apply overrides");
        assert_eq!(count, 2);
        let backups: Vec<PathBuf> = fs::read_dir(&stuff)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().contains(".installer-backup-"))
                    .unwrap_or(false)
            })
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read_to_string(&backups[0]).unwrap(), original);

        let bytes = fs::read(&cfg).unwrap();
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert!(bytes.windows(2).any(|w| w == b"\r\n"));
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("language = zh-CN"));
        assert!(text.contains("open_key = 118"));

        let none = MenyooOverrides {
            lang: None,
            open_key: None,
        };
        let backup_count_before = fs::read_dir(&stuff).unwrap().count();
        assert_eq!(apply_overrides(&stuff, &none).unwrap(), 0);
        assert_eq!(fs::read_dir(&stuff).unwrap().count(), backup_count_before);

        let missing = apply_overrides(
            &tmp.path.join("missingStuff"),
            &MenyooOverrides {
                lang: Some("zh-CN".to_string()),
                open_key: None,
            },
        );
        assert!(missing.is_err());
    }

    #[test]
    fn snapshot_configs_both_locations() {
        let tmp = TempDir::new("snapshot");
        let target = tmp.path.join("Runner");
        write_file(
            &target.join("menyooStuff").join("menyooConfig.ini"),
            b"[ui]\nlanguage = en\n",
        );
        write_file(
            &target
                .join("mods")
                .join("menyooStuff")
                .join("menyooConfig.ini"),
            b"[ui]\nlanguage = de\n",
        );
        let backups = snapshot_configs(&target);
        assert_eq!(backups.len(), 2);
        for b in &backups {
            assert!(b.is_file());
            assert!(b
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains(".installer-backup-"));
        }
        assert_eq!(snapshot_configs(&tmp.path.join("NoConfigs")).len(), 0);
    }

    #[test]
    fn script_args_install_and_uninstall_strings() {
        let target = Path::new(r"C:\Games\My'Runner");
        let args = script_args_for_install(target, MenyooMode::Online, MenyooProxy::Version, false);
        assert_eq!(
            args,
            vec![
                "-GameDir 'C:\\Games\\My''Runner'".to_string(),
                "-Mode".to_string(),
                "online".to_string(),
                "-ProxyName".to_string(),
                "version".to_string(),
            ]
        );
        let args_chaos = script_args_for_install(target, MenyooMode::Both, MenyooProxy::Mods, true);
        assert_eq!(args_chaos.last().unwrap(), "-WithChaosPack");
        assert_eq!(args_chaos[2], "both");
        assert_eq!(args_chaos[4], "mods");

        let un = script_args_for_uninstall(target);
        assert_eq!(
            un,
            vec![
                "-Uninstall".to_string(),
                "-GameDir 'C:\\Games\\My''Runner'".to_string()
            ]
        );
        assert!(!un.iter().any(|a| a.contains("Firewall")));
        assert!(!args.iter().any(|a| a.contains("Firewall")));
    }

    #[test]
    fn classify_level_common_lines() {
        assert_eq!(classify_level("ERROR: access denied"), "bad");
        assert_eq!(classify_level("[Uninstall] failed to remove file"), "bad");
        assert_eq!(classify_level("Installed successfully"), "ok");
        assert_eq!(classify_level("[OK] added firewall rule"), "ok");
        assert_eq!(classify_level("Warning: skipped optional step"), "warn");
        assert_eq!(classify_level("Note: not elevated"), "warn");
        assert_eq!(classify_level("plain progress line"), "info");
        assert_eq!(classify_level("安装失败：无法写入文件"), "bad");
        assert_eq!(classify_level("安装成功，已验证"), "ok");
        assert_eq!(classify_level("警告：需要管理员权限"), "warn");
    }

    #[test]
    fn strip_ansi_sequences() {
        assert_eq!(strip_ansi("\x1b[31mERROR\x1b[0m text"), "ERROR text");
        assert_eq!(strip_ansi("\x1b[1;32m[OK]\x1b[0m"), "[OK]");
        assert_eq!(strip_ansi("no codes here"), "no codes here");
        assert_eq!(strip_ansi("a\x1b[38;5;196mb\x1b[0mc"), "abc");
    }

    #[test]
    fn wrapped_command_and_missing_script() {
        let script = Path::new(r"C:\Pkg Dir\scripts\install.ps1");
        let args = vec!["-Mode".to_string(), "trainer".to_string()];
        let wrapped = build_wrapped_command(script, &args);
        assert!(wrapped.starts_with(
            "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[System.Text.Encoding]::UTF8; $OutputEncoding=[System.Text.Encoding]::UTF8; $env:MENYOO_NO_PAUSE='1'; "
        ));
        assert!(wrapped.contains("& 'C:\\Pkg Dir\\scripts\\install.ps1' -Mode trainer 2>&1"));

        let tmp = TempDir::new("missing_script");
        let lines = std::cell::RefCell::new(Vec::<String>::new());
        let cancel = AtomicBool::new(false);
        let code = run_install_script(&tmp.path, &[], &cancel, &|line| {
            lines.borrow_mut().push(line.to_string());
        });
        assert_eq!(code, -1);
        assert!(lines.borrow().iter().any(|l| l.contains("未找到安装脚本")));
    }

    #[test]
    fn execute_install_validation_errors_without_spawning() {
        let tmp = TempDir::new("exec_install_errors");
        let cancel = AtomicBool::new(false);
        let bad_pkg = tmp.path.join("NotPkg");
        fs::create_dir_all(&bad_pkg).unwrap();
        let target = tmp.path.join("Runner");
        write_file(&target.join("vodka.exe"), b"MZ");
        let req_bad = InstallRequest {
            package_dir: bad_pkg,
            target_dir: target.clone(),
            mode: MenyooMode::Trainer,
            proxy: MenyooProxy::Dxgi,
            chaos: false,
            lang_zh_cn: false,
            open_key: None,
        };
        let err = execute_install(&req_bad, &cancel, &|_| {}).unwrap_err();
        assert!(err.contains("所选 Menyoo 安装包目录无效"));

        let pkg = tmp.path.join("Pkg");
        make_package(&pkg);
        let game_data = tmp.path.join("GameData");
        write_file(&game_data.join("common.rpf"), b"x");
        let req_game = InstallRequest {
            package_dir: pkg.clone(),
            target_dir: game_data,
            mode: MenyooMode::Trainer,
            proxy: MenyooProxy::Dxgi,
            chaos: false,
            lang_zh_cn: false,
            open_key: None,
        };
        let err2 = execute_install(&req_game, &cancel, &|_| {}).unwrap_err();
        assert!(err2.contains("原始游戏数据"));

        let cancel_true = AtomicBool::new(true);
        let req_cancel = InstallRequest {
            package_dir: pkg,
            target_dir: target,
            mode: MenyooMode::Trainer,
            proxy: MenyooProxy::Dxgi,
            chaos: false,
            lang_zh_cn: false,
            open_key: None,
        };
        let err3 = execute_install(&req_cancel, &cancel_true, &|_| {}).unwrap_err();
        assert_eq!(err3, "已取消");
    }

    #[test]
    fn execute_uninstall_validation_errors_without_spawning() {
        let tmp = TempDir::new("exec_uninstall_errors");
        let cancel = AtomicBool::new(false);
        let bad_pkg = tmp.path.join("BadPkg");
        fs::create_dir_all(&bad_pkg).unwrap();
        let target = tmp.path.join("Runner");
        write_file(&target.join("vodka.exe"), b"MZ");
        let backup_root = tmp.path.join("Backups");

        let err = execute_uninstall(&bad_pkg, &[target.clone()], &backup_root, &cancel, &|_| {})
            .unwrap_err();
        assert!(err.contains("所选 Menyoo 安装包目录无效"));

        let pkg = tmp.path.join("Pkg");
        make_package(&pkg);
        let err2 = execute_uninstall(&pkg, &[], &backup_root, &cancel, &|_| {}).unwrap_err();
        assert_eq!(err2, "未指定要卸载的目录");

        let cancel_true = AtomicBool::new(true);
        let err3 = execute_uninstall(&pkg, &[target], &backup_root, &cancel_true, &|_| {})
            .unwrap_err();
        assert!(err3.contains("卸载已取消（已完成 0 个目录）"));
    }

    #[test]
    fn backup_user_data_selection_skips_and_budget() {
        let tmp = TempDir::new("backup_user");
        let stuff = tmp.path.join("Runner").join("menyooStuff");
        write_file(&stuff.join("menyooConfig.ini"), b"[ui]\nlanguage = zh-CN\n");
        write_file(&stuff.join("saves").join("slot1.sav"), b"save");
        write_file(&stuff.join("Outfits").join("o1.json"), b"outfit");
        write_file(&stuff.join("scripts").join("custom.ms"), b"script");
        write_file(&stuff.join("scripts").join("README.txt"), b"bundled");
        write_file(&stuff.join("scripts").join("demo_stunt_boost.ms"), b"bundled");
        write_file(&stuff.join("wardrobe").join("w1.txt"), b"w");
        write_file(
            &stuff.join("menyooConfig.ini.installer-backup-old"),
            b"old-backup",
        );
        write_file(&stuff.join(".menyoo_hidden"), b"hidden");
        write_file(&stuff.join("debug.log"), b"log");
        write_file(&stuff.join("Fonts").join("big.ttf"), &vec![0u8; 100]);

        let backup_dir = tmp.path.join("backup_target");
        let lines = std::cell::RefCell::new(Vec::<String>::new());
        let count = backup_user_data_with_budget(
            &stuff,
            &backup_dir,
            MAX_BACKUP_BYTES_PER_TARGET,
            &|line| lines.borrow_mut().push(line.to_string()),
        )
        .expect("backup ok");
        assert_eq!(count, 5);
        assert!(backup_dir.join("menyooConfig.ini").is_file());
        assert!(backup_dir.join("saves").join("slot1.sav").is_file());
        assert!(backup_dir.join("Outfits").join("o1.json").is_file());
        assert!(backup_dir.join("scripts").join("custom.ms").is_file());
        assert!(backup_dir.join("wardrobe").join("w1.txt").is_file());
        assert!(!backup_dir.join("scripts").join("README.txt").exists());
        assert!(!backup_dir
            .join("scripts")
            .join("demo_stunt_boost.ms")
            .exists());
        assert!(!backup_dir
            .join("menyooConfig.ini.installer-backup-old")
            .exists());
        assert!(!backup_dir.join(".menyoo_hidden").exists());
        assert!(!backup_dir.join("debug.log").exists());
        assert!(!backup_dir.join("Fonts").exists());
        assert!(lines.borrow().iter().any(|l| l.contains("用户数据备份目录")));

        // Budget enforcement: a 10-byte file with 4-byte budget is skipped and logged.
        let budget_dir = tmp.path.join("backup_budget");
        let lines2 = std::cell::RefCell::new(Vec::<String>::new());
        let small_stuff = tmp.path.join("SmallStuff");
        write_file(&small_stuff.join("saves").join("big.sav"), b"0123456789");
        let count2 = backup_user_data_with_budget(&small_stuff, &budget_dir, 4, &|line| {
            lines2.borrow_mut().push(line.to_string())
        })
        .expect("budget backup ok");
        assert_eq!(count2, 0);
        assert!(!budget_dir.join("saves").join("big.sav").exists());
        assert!(lines2.borrow().iter().any(|l| l.contains("跳过")));
    }

    #[test]
    fn execute_uninstall_skips_uninstalled_target_and_preserves_files() {
        let tmp = TempDir::new("uninstall_guard");
        let pkg = tmp.path.join("Pkg");
        make_package(&pkg);
        let target = tmp.path.join("Runner");
        let cfg = target.join("menyooStuff").join("menyooConfig.ini");
        write_file(&cfg, b"[ui]\nlanguage = en\n");
        let dxgi_bak = target.join("dxgi.dll.bak");
        write_file(&dxgi_bak, b"fake-dxgi-backup");
        write_file(&target.join("vodka.exe"), b"MZ-runner");

        let backup_root = tmp.path.join("Backups");
        let cancel = AtomicBool::new(false);
        let lines = std::cell::RefCell::new(Vec::<String>::new());
        let err = execute_uninstall(
            &pkg,
            &[target.clone()],
            &backup_root,
            &cancel,
            &|line| lines.borrow_mut().push(line.to_string()),
        )
        .expect_err("uninstalled target must be skipped and rejected");
        assert_eq!(
            err,
            "没有任何所选目录安装了 Menyoo，未执行卸载（未改动任何文件）"
        );
        assert!(cfg.is_file(), "menyooStuff/menyooConfig.ini must remain intact");
        assert_eq!(fs::read(&cfg).unwrap(), b"[ui]\nlanguage = en\n");
        assert!(dxgi_bak.is_file(), "dxgi.dll.bak must remain intact");
        assert_eq!(fs::read(&dxgi_bak).unwrap(), b"fake-dxgi-backup");
        assert!(
            !target.join("dxgi.dll").exists(),
            "dxgi.dll.bak must not be renamed/restored"
        );
        assert!(!backup_root.exists(), "skipped target must not be backed up");
        assert!(lines
            .borrow()
            .iter()
            .any(|l| l.contains("[跳过] 未检测到 Menyoo 官方安装标记，不执行卸载")));
    }

    #[test]
    fn apply_overrides_two_calls_keep_distinct_backups_and_latest_value() {
        let tmp = TempDir::new("override_collision");
        let stuff = tmp.path.join("menyooStuff");
        let cfg = stuff.join("menyooConfig.ini");
        write_file(
            &cfg,
            b"[ui]\r\nlanguage = en-US\r\n[settings]\r\nopen_key = 119\r\n",
        );

        let ov1 = MenyooOverrides {
            lang: Some("zh-CN".to_string()),
            open_key: None,
        };
        let ov2 = MenyooOverrides {
            lang: Some("de-DE".to_string()),
            open_key: None,
        };
        assert_eq!(apply_overrides(&stuff, &ov1).unwrap(), 1);
        assert_eq!(apply_overrides(&stuff, &ov2).unwrap(), 1);

        let mut backups: Vec<PathBuf> = fs::read_dir(&stuff)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().contains(".installer-backup-"))
                    .unwrap_or(false)
            })
            .collect();
        backups.sort();
        assert_eq!(backups.len(), 2, "two writes must create two distinct backups");
        assert_ne!(backups[0], backups[1]);
        let backup_contents: Vec<String> = backups
            .iter()
            .map(|p| fs::read_to_string(p).unwrap())
            .collect();
        assert!(backup_contents.iter().any(|t| t.contains("language = en-US")));
        assert!(backup_contents.iter().any(|t| t.contains("language = zh-CN")));

        let latest = fs::read_to_string(&cfg).unwrap();
        assert!(latest.contains("language = de-DE"));
        assert!(!latest.contains("language = zh-CN"));
        assert!(latest.contains("open_key = 119"));
    }
}
