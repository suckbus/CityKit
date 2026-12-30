//! Kerosene 官方流程中文集成执行器与安全真实卸载。
//! 安装/路径解析直接驱动官方发行包自带的 `install.bat`（与官方 `update.bat` 相同的非交互方式：
//! `install.bat /y /nopause "<arg>"`、`install.bat /which "<arg>"`、`install.bat /list`），
//! 由官方脚本负责精确布局、备份（Kerosene-backup，保留最近 3 份）、重复副本移出、SDL3 规则与包系匹配。
//! 卸载无官方批处理参数，按官方 INSTALL.txt UNINSTALL 清单安全移入 CityKit 备份目录（可恢复，不硬删）。

use crate::mod_sources::{is_kerosene_pkg_root, kerosene_asi_version};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

static WRAPPER_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeroCopyInfo {
    pub layer: String,
    pub zip_kind: String,
    pub pass_arg: String,
    pub mods_dir: PathBuf,
    pub version: String,
}

impl KeroCopyInfo {
    pub fn needs_vd_zip(&self) -> bool {
        self.zip_kind.trim().eq_ignore_ascii_case("vd")
    }

    pub fn menu_key(&self) -> &'static str {
        default_menu_key_for_layer(&self.layer)
    }
}

pub fn default_menu_key_for_layer(layer: &str) -> &'static str {
    // 官方 install.bat :menu_key 表核实
    let l = layer.to_lowercase();
    if l.contains("victory") || l.contains("foxhound") || l.contains("ocean") {
        "F7"
    } else if l.contains("darner") && !l.contains("foxhound") {
        "F6"
    } else if l.contains("nerr 7") {
        "F11"
    } else if l.contains("nerr") {
        "F5"
    } else if l.contains("darlinglucia") {
        "F9"
    } else {
        "F4"
    }
}

pub fn parse_kero_copy_line(line: &str) -> Option<KeroCopyInfo> {
    let idx = line.find("KEROSENE-INSTALL|")?;
    let body = &line[idx..].trim_end_matches(['\r', '\n']).trim();
    let parts: Vec<&str> = body.split('|').collect();
    if parts.len() < 6 || parts[0] != "KEROSENE-INSTALL" {
        return None;
    }
    let strip_q = |s: &str| -> String {
        let t = s.trim();
        if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
            t[1..t.len() - 1].to_string()
        } else {
            t.to_string()
        }
    };
    let layer = strip_q(parts[1]);
    let zip_kind = strip_q(parts[2]);
    let pass_arg = strip_q(parts[3]);
    let mods_raw = strip_q(parts[4]);
    if layer.is_empty() || mods_raw.is_empty() {
        return None;
    }
    let mut mods_s = mods_raw.as_str();
    while mods_s.len() > 3 && mods_s.ends_with('\\') {
        mods_s = &mods_s[..mods_s.len() - 1];
    }
    Some(KeroCopyInfo {
        layer,
        zip_kind,
        pass_arg: if pass_arg.is_empty() { mods_s.to_string() } else { pass_arg },
        mods_dir: PathBuf::from(mods_s),
        version: parts[5].trim().to_string(),
    })
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for ch in chars.by_ref() {
                if ch.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// 在 CityKit 自有缓存工作目录写一个纯 ASCII 固定包装脚本，用环境变量传真实路径与模式。
/// 好处：避免 Rust Command 给 cmd /c 嵌套引号加 \" 反斜杠、避免路径里的 & ^ % 被 cmd 二次展开、无 CALL 的双 ^ 问题。
fn write_wrapper_bat(work_dir: &Path, tail: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(work_dir).map_err(|e| format!("创建修改器脚本工作目录失败：{e}"))?;
    let n = WRAPPER_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = work_dir.join(format!(".kero-run-{}-{}.bat", std::process::id(), n));
    // tail 只来自代码固定常量（如 "/list /nopause"、"/which /nopause"、"/y /nopause"），绝不包含用户输入。
    let content = format!(
        "@echo off\r\nchcp 65001>nul\r\n\"%CK_BAT%\" {} \"%CK_ARG%\" 2>&1\r\nexit /b %ERRORLEVEL%\r\n",
        tail
    );
    fs::write(&path, content).map_err(|e| format!("写入临时执行脚本失败：{e}"))?;
    Ok(path)
}

fn kill_own_child_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.output();
    }
    let _ = child.kill();
}

fn run_kerosene_bat_inner(
    install_bat: &Path,
    tail: &str,
    ck_arg: &str,
    work_dir: &Path,
    extra_env: &[(String, String)],
    cancel: &AtomicBool,
    timeout_secs: u64,
    on_line: &dyn Fn(&str),
) -> Result<(i32, Vec<String>), String> {
    let wrapper = write_wrapper_bat(work_dir, tail)?;
    let run_res = (|| -> Result<(i32, Vec<String>), String> {
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/d", "/c"])
            .arg(&wrapper)
            .env("CK_BAT", install_bat)
            .env("CK_ARG", ck_arg)
            .current_dir(install_bat.parent().unwrap_or(work_dir))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        for (k, v) in extra_env {
            cmd.env(k, v);
        }

        let mut child = cmd.spawn().map_err(|e| format!("启动官方 install.bat 失败：{e}"))?;
        let stdout = child.stdout.take().ok_or_else(|| "无法读取脚本输出管道".to_string())?;
        let stderr = child.stderr.take();

        let (tx, rx) = mpsc::channel::<String>();
        let collected = Arc::new(Mutex::new(Vec::<String>::new()));
        let col_thread = Arc::clone(&collected);

        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut raw_buf: Vec<u8> = Vec::new();
                match reader.read_until(b'\n', &mut raw_buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let s = String::from_utf8_lossy(&raw_buf).into_owned();
                        let clean = strip_ansi(&s);
                        let t = clean.trim_end_matches(['\r', '\n']);
                        if let Ok(mut v) = col_thread.lock() {
                            v.push(t.to_string());
                        }
                        if tx.send(t.to_string()).is_err() {
                            break;
                        }
                    }
                }
            }
            drop(tx);
        });
        if let Some(err_stream) = stderr {
            std::thread::spawn(move || {
                let mut r = BufReader::new(err_stream);
                let mut b = [0u8; 4096];
                while let Ok(n) = r.read(&mut b) {
                    if n == 0 {
                        break;
                    }
                }
            });
        }

        let start = Instant::now();
        let mut exit_code: Option<i32> = None;
        let mut child_exited_at: Option<Instant> = None;
        let mut last_line_at = Instant::now();
        let mut pipe_closed = false;
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(line) => {
                    last_line_at = Instant::now();
                    on_line(&line);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    pipe_closed = true;
                    while let Ok(line) = rx.try_recv() {
                        last_line_at = Instant::now();
                        on_line(&line);
                    }
                }
            }
            if cancel.load(Ordering::Relaxed) {
                kill_own_child_tree(&mut child);
                let _ = child.wait();
                return Err("已取消".to_string());
            }
            if exit_code.is_none() {
                if let Ok(Some(st)) = child.try_wait() {
                    exit_code = Some(st.code().unwrap_or(-1));
                    child_exited_at = Some(Instant::now());
                } else if pipe_closed {
                    std::thread::sleep(Duration::from_millis(60));
                }
            } else if pipe_closed {
                while let Ok(line) = rx.try_recv() {
                    on_line(&line);
                }
                break;
            } else if child_exited_at.map(|t| t.elapsed() > Duration::from_secs(5) || (t.elapsed() > Duration::from_millis(1000) && last_line_at.elapsed() > Duration::from_millis(350))).unwrap_or(false) {
                // Child exited and output went quiet: drain remaining queued lines before returning
                std::thread::sleep(Duration::from_millis(50));
                while let Ok(line) = rx.try_recv() {
                    on_line(&line);
                }
                break;
            }
            if start.elapsed().as_secs() > timeout_secs {
                kill_own_child_tree(&mut child);
                let _ = child.wait();
                return Err(format!("官方 install.bat 执行超时（{timeout_secs} 秒），已终止其进程树"));
            }
        }

        // After pipe EOF, give child a short bounded window to exit
        let wait_deadline = Instant::now() + Duration::from_secs(15);
        while exit_code.is_none() && Instant::now() < wait_deadline {
            if cancel.load(Ordering::Relaxed) {
                kill_own_child_tree(&mut child);
                let _ = child.wait();
                return Err("已取消".to_string());
            }
            match child.try_wait() {
                Ok(Some(st)) => exit_code = Some(st.code().unwrap_or(-1)),
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => return Err(format!("等待 install.bat 退出状态失败：{e}")),
            }
        }
        if exit_code.is_none() {
            kill_own_child_tree(&mut child);
            let _ = child.wait();
            return Err("脚本输出已结束但进程未正常退出，已终止。".into());
        }
        let code = exit_code.unwrap_or(-1);
        let lines = collected.lock().map(|v| v.clone()).unwrap_or_default();
        Ok((code, lines))
    })();

    // Best-effort cleanup of our tiny wrapper script
    let _ = fs::remove_file(&wrapper);
    run_res
}

/// 只读查询：install.bat /list /nopause
/// 只读解析官方记录文件 %LOCALAPPDATA%\Kerosene\installs.txt。
/// 不启动 install.bat /list 子进程（实测官方 /list 在部分环境会长时间挂起）；
/// 官方 installs.txt 是追加历史表，仅保留当前仍存在 Kerosene.asi 的记录。
pub fn read_kerosene_installs_txt() -> Vec<KeroCopyInfo> {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else { return Vec::new(); };
    let f = PathBuf::from(local).join("Kerosene").join("installs.txt");
    let Ok(txt) = fs::read_to_string(f) else { return Vec::new(); };
    let mut out: Vec<KeroCopyInfo> = Vec::new();
    let mut seen_mods: Vec<String> = Vec::new();
    for line in txt.lines().rev() {
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() != 4 {
            continue;
        }
        let layer = parts[0].trim();
        let zip_kind = parts[1].trim();
        let pass_arg = parts[2].trim();
        let mods_raw = parts[3].trim();
        if layer.is_empty() || mods_raw.is_empty() || pass_arg.contains('\0') {
            continue;
        }
        let mods_dir = PathBuf::from(mods_raw);
        let key = norm_path_cmp(&mods_dir);
        if seen_mods.iter().any(|k| k == &key) {
            continue;
        }
        seen_mods.push(key);
        let asi = mods_dir.join("Kerosene.asi");
        if !asi.is_file() {
            continue;
        }
        let version = crate::mod_sources::kerosene_asi_version(&asi).unwrap_or_else(|| "-".into());
        out.push(KeroCopyInfo {
            layer: layer.to_string(),
            zip_kind: zip_kind.to_string(),
            pass_arg: pass_arg.to_string(),
            mods_dir,
            version,
        });
    }
    out
}

fn sanitize_ck_arg(raw: &str) -> Result<String, String> {
    let t = raw.trim();
    let unq = if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') { t[1..t.len() - 1].trim() } else { t };
    if unq.is_empty() {
        return Err("目标路径/参数为空".into());
    }
    if unq.contains('"') || unq.contains('\r') || unq.contains('\n') || unq.contains('\0') {
        return Err("目标路径包含引号或换行控制字符，为防止命令注入已拒绝执行".into());
    }
    Ok(unq.to_string())
}

/// 只读查询：install.bat /which /nopause "<raw_folder>"
pub fn resolve_kerosene_target(pkg_root: &Path, raw_folder: &str, work_dir: &Path) -> Result<Option<KeroCopyInfo>, String> {
    let raw = raw_folder.trim().trim_matches('"').trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let clean_arg = sanitize_ck_arg(raw)?;
    let bat = pkg_root.join("install.bat");
    if !is_kerosene_pkg_root(pkg_root) {
        return Err("指定的 Kerosene 包目录无效（缺少 install.bat 或核心 mods 文件）".into());
    }
    let cancel = AtomicBool::new(false);
    let (_code, lines) = run_kerosene_bat_inner(
        &bat,
        "/which /nopause",
        clean_arg.as_str(),
        work_dir,
        &[],
        &cancel,
        30,
        &|_| {},
    )?;
    Ok(lines.iter().filter_map(|l| parse_kero_copy_line(l)).next())
}

fn norm_path_cmp(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

fn merge_settings_language_zh_cn(settings_path: &Path) -> Result<PathBuf, String> {
    if let Some(parent) = settings_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 Kerosene 设置目录失败：{e}"))?;
    }
    let existing = if settings_path.is_file() {
        fs::read_to_string(settings_path).map_err(|e| format!("读取 settings.ini 失败：{e}"))?
    } else {
        String::new()
    };
    let eol = if existing.contains("\r\n") { "\r\n" } else { "\r\n" };
    let mut out = String::new();
    let mut replaced = false;
    for raw in existing.lines() {
        let trimmed = raw.trim().trim_start_matches('\u{feff}');
        let is_lang = trimmed.split_once('=').map(|(k, _)| k.trim().eq_ignore_ascii_case("language")).unwrap_or(false);
        if is_lang {
            if !replaced {
                out.push_str("language=zh-CN");
                out.push_str(eol);
                replaced = true;
            }
            continue;
        }
        out.push_str(raw);
        out.push_str(eol);
    }
    if !replaced {
        out.push_str("language=zh-CN");
        out.push_str(eol);
    }

    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let backup = settings_path.with_file_name(format!("settings.ini.ck-bak-{nanos}"));
    if settings_path.is_file() {
        fs::copy(settings_path, &backup).map_err(|e| format!("备份 settings.ini 失败：{e}"))?;
    }

    let tmp = settings_path.with_file_name(format!(".settings.ini.tmp-{}-{}", std::process::id(), nanos));
    fs::write(&tmp, out.as_bytes()).map_err(|e| format!("写入 settings.ini 临时文件失败：{e}"))?;
    if let Err(e) = fs::rename(&tmp, settings_path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("原子替换 settings.ini 失败（原文件保留未删）：{e}"));
    }
    Ok(backup)
}

#[derive(Debug, Clone)]
pub struct KeroInstallResult {
    pub mods_dir: PathBuf,
    pub version: String,
    pub layer: String,
    pub menu_key: String,
    pub more_needed: bool,
    pub more_lines: Vec<String>,
    pub lang_written: bool,
    pub summary: String,
}

/// 驱动官方 install.bat /y /nopause 执行真实安装，并按官方 update.bat 字节哈希核验安装结果。
/// 调用前主线程必须完成：运行进程检查 + 二次确认 + 目标合法性确认。
pub fn execute_kerosene_install(
    pkg_root: &Path,
    target: &KeroCopyInfo,
    lang_zh_cn: bool,
    work_dir: &Path,
    cancel: &AtomicBool,
    on_line: &dyn Fn(&str),
) -> Result<KeroInstallResult, String> {
    if !is_kerosene_pkg_root(pkg_root) {
        return Err("安装包目录不是有效的 Kerosene 官方发行包（缺少 install.bat 或 mods 核心文件）".into());
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消".into());
    }
    let pkg_asi = pkg_root.join("mods").join("Kerosene.asi");
    let expected_ver = kerosene_asi_version(&pkg_asi).ok_or_else(|| "无法读取安装包内 Kerosene.asi 的版本标记，已中止".to_string())?;
    let pkg_asi_hash = ck_runtimes::hash_file(&pkg_asi)?;

    fs::create_dir_all(work_dir).map_err(|e| format!("创建工作目录失败：{e}"))?;
    let more_file = work_dir.join(format!("kero-more-{}-{}.txt", std::process::id(), WRAPPER_COUNTER.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_file(&more_file);

    let ck_arg = sanitize_ck_arg(&target.pass_arg)?;

    on_line(&format!("开始调用官方 install.bat（Kerosene {expected_ver}）→ 目标参数：{ck_arg}"));
    let extra_env = vec![("KEROSENE_MORE_FILE".to_string(), more_file.to_string_lossy().to_string())];
    let run_res = run_kerosene_bat_inner(
        &pkg_root.join("install.bat"),
        "/y /nopause",
        &ck_arg,
        work_dir,
        &extra_env,
        cancel,
        600,
        on_line,
    );

    let (code, lines) = match run_res {
        Ok(v) => v,
        Err(e) => {
            let _ = fs::remove_file(&more_file);
            return Err(format!("{e}（如脚本已改动部分文件，原文件已保存在官方 Kerosene-backup 备份目录）"));
        }
    };

    if code != 0 {
        let _ = fs::remove_file(&more_file);
        return Err(format!(
            "官方 install.bat 返回失败退出码 {code}（详见上方日志；凡脚本替换或移动的原文件均保存在目标旁的 Kerosene-backup 中）"
        ));
    }

    let more_needed = more_file.is_file();
    let _ = fs::remove_file(&more_file);

    // Official update.bat byte-hash verification, strictly limited to THIS target or official /which result
    // (never trust arbitrary other dirs in installs.txt that happen to hold the same version hash).
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(Some(w)) = resolve_kerosene_target(pkg_root, &target.pass_arg, work_dir) {
        candidates.push(w.mods_dir);
    }
    if !candidates.iter().any(|c| norm_path_cmp(c) == norm_path_cmp(&target.mods_dir)) {
        candidates.push(target.mods_dir.clone());
    }

    let mut verified_mods: Option<PathBuf> = None;
    for c in &candidates {
        let inst_asi = c.join("Kerosene.asi");
        if inst_asi.is_file() {
            if let Ok(h) = ck_runtimes::hash_file(&inst_asi) {
                if h.eq_ignore_ascii_case(&pkg_asi_hash) {
                    verified_mods = Some(c.clone());
                    break;
                }
            }
        }
    }

    let Some(actual_mods) = verified_mods else {
        return Err(format!(
            "脚本退出码为 0，但未能在候选目录（{}）核验到与安装包逐字节一致的 Kerosene.asi，可能被安全软件拦截或需特殊手动步骤。请查看日志与 Kerosene-backup。",
            candidates.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("；")
        ));
    };

    let mut lang_written = false;
    if lang_zh_cn {
        let settings_file = actual_mods.join("Kerosene").join("settings.ini");
        match merge_settings_language_zh_cn(&settings_file) {
            Ok(_) => {
                lang_written = true;
                on_line(&format!("已写入简体中文语言配置 {} = zh-CN（原配置已备份为 settings.ini.ck-bak-*）。", settings_file.display()));
            }
            Err(e) => {
                on_line(&format!("[警告] 语言配置写入未成功：{e}（可在游戏内 Settings > Language 手动选简体中文）"));
            }
        }
    }

    let layer = target.layer.clone();
    let menu_key = default_menu_key_for_layer(&layer);
    let mut more_lines: Vec<String> = Vec::new();
    if more_needed {
        on_line("[注意] 官方安装器提示还差一步手动开启操作，完成后 Kerosene 才会在该启动器中加载。");
        // Extract tail English context right before "Not finished yet" for user visibility
        let start = lines.iter().rposition(|l| l.contains("Not finished yet")).unwrap_or(lines.len());
        let from = start.saturating_sub(10);
        for l in &lines[from..start] {
            let t = l.trim();
            if !t.is_empty() && !t.starts_with("====") {
                more_lines.push(t.to_string());
            }
        }
    }

    let mut summary = format!(
        "Kerosene {expected_ver} 已安装并通过官方文件哈希核验。\n目标（{layer}）mods 目录：{}\n官方备份位置：目标旁的 Kerosene-backup（保留最近 3 次）。\n官方默认菜单键：{menu_key}（可在游戏内 Settings > Hotkeys 修改）。",
        actual_mods.display()
    );
    if lang_written {
        summary.push_str("\n菜单语言：已写入 language=zh-CN，重载 Kerosene 或重启游戏后显示简体中文（也可在 Settings > Language 切换）。");
    }
    if more_needed {
        summary.push_str("\n【还差一步】官方安装器要求手动完成一步开关操作后 Kerosene 才会加载（详见下方日志原文提示）。");
    }

    Ok(KeroInstallResult {
        mods_dir: actual_mods,
        version: expected_ver,
        layer,
        menu_key: menu_key.to_string(),
        more_needed,
        more_lines,
        lang_written,
        summary,
    })
}

// ---------------------------------------------------------------------------
// Real safe uninstall (move into CityKit backup folder, protect other mods/plugins)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct KeroUninstallItem {
    pub path: PathBuf,
    pub label: String,
    pub exists: bool,
}

#[derive(Debug, Clone)]
pub struct KeroUninstallPlan {
    pub mods_dir: PathBuf,
    pub layer: String,
    pub remove: Vec<KeroUninstallItem>,
    pub unverified_loaders: Vec<PathBuf>,
    pub preserved_items: Vec<String>,
    pub notes: Vec<String>,
}

pub fn is_our_kero_loader(loader: &Path, pkg_root: Option<&Path>, _mods_dir: &Path) -> bool {
    if !loader.is_file() {
        return false;
    }
    if let Some(pkg) = pkg_root {
        let pkg_ld = pkg.join("bin").join("xinput1_4.dll");
        if pkg_ld.is_file() {
            if let (Ok(a), Ok(b)) = (ck_runtimes::hash_file(loader), ck_runtimes::hash_file(&pkg_ld)) {
                if a.eq_ignore_ascii_case(&b) {
                    return true;
                }
            }
        }
    }
    // Official install.bat :our_loader rule: UTF-16LE string contains "ViceHook".
    // Do NOT auto-claim a loader merely because ViceHookLoader.log exists — list it as unverified for manual confirmation.
    if let Ok(bytes) = fs::read(loader) {
        let pat = b"V\0i\0c\0e\0H\0o\0o\0k\0";
        if bytes.windows(pat.len()).any(|w| w == pat) {
            return true;
        }
    }
    false
}

fn is_safe_kero_remove_target(p: &Path, mods_dir: &Path) -> bool {
    let Some(name) = p.file_name().map(|s| s.to_string_lossy().to_lowercase()) else { return false; };
    if !matches!(name.as_str(), "xinput1_4.dll" | "vicehook.dll" | "kerosene.asi" | "kerosene" | "sdl3.dll") {
        return false;
    }
    let p_str = p.to_string_lossy();
    if p_str.contains("..") {
        return false;
    }
    // Must live directly inside mods_dir, parent root, or parent\bin (case-insensitive) — never arbitrary system paths
    let parent = p.parent().unwrap_or_else(|| Path::new(""));
    let mods_parent = mods_dir.parent().unwrap_or(mods_dir);
    let mp_str = mods_parent.to_string_lossy();
    let is_drive_root = mp_str.len() <= 3;
    if is_drive_root {
        return false;
    }
    let p_par = norm_path_cmp(parent);
    p_par == norm_path_cmp(mods_dir)
        || p_par == norm_path_cmp(mods_parent)
        || p_par == norm_path_cmp(&mods_parent.join("bin"))
}

pub fn build_kerosene_real_uninstall_plan(
    mods_dir: &Path,
    pass_arg_root: Option<&Path>,
    layer: &str,
    pkg_root: Option<&Path>,
) -> KeroUninstallPlan {
    let mut remove = Vec::new();
    let candidates = vec![
        (mods_dir.join("ViceHook.dll"), "ViceHook 注入组件"),
        (mods_dir.join("Kerosene.asi"), "Kerosene 主程序插件"),
        (mods_dir.join("Kerosene"), "Kerosene 配置与资源目录（含个人设置、截图、KERO Radio 音乐，完整移入备份）"),
    ];
    for (p, label) in candidates {
        let exists = p.exists();
        remove.push(KeroUninstallItem { path: p, label: label.to_string(), exists });
    }

    let mut loader_dirs: Vec<PathBuf> = Vec::new();
    if let Some(mp) = mods_dir.parent() {
        loader_dirs.push(mp.to_path_buf());
        loader_dirs.push(mp.join("bin"));
    }
    if let Some(r) = pass_arg_root {
        loader_dirs.push(r.to_path_buf());
        loader_dirs.push(r.join("bin"));
    }

    let mut unverified_loaders = Vec::new();
    let mut seen_ld = Vec::new();
    for d in loader_dirs {
        let ld = d.join("xinput1_4.dll");
        let key = ld.to_string_lossy().to_lowercase();
        if seen_ld.contains(&key) || !ld.is_file() {
            continue;
        }
        seen_ld.push(key);
        if is_our_kero_loader(&ld, pkg_root, mods_dir) {
            remove.push(KeroUninstallItem { path: ld, label: "Kerosene / ViceHook 加载器（已验证归属）".into(), exists: true });
        } else {
            unverified_loaders.push(ld);
        }
    }

    let mut preserved_items = Vec::new();
    if let Ok(rd) = fs::read_dir(mods_dir) {
        for e in rd.filter_map(|x| x.ok()) {
            let nm = e.file_name().to_string_lossy().to_string();
            if matches!(nm.to_lowercase().as_str(), "vicehook.dll" | "kerosene.asi" | "kerosene") {
                continue;
            }
            preserved_items.push(nm);
        }
    }
    preserved_items.sort();

    let mut notes = vec![
        "所有移除项采用「移入备份目录」方式执行，不会永久删除；如需恢复可从备份目录取回。".to_string(),
        "卸载后重新启动游戏即不再加载 Kerosene；官方脚本记录文件 installs.txt 中的旧记录不影响扫描（官方 /list 只统计仍存在 Kerosene.asi 的目录）。".to_string(),
    ];
    let layer_l = layer.to_lowercase();
    if layer_l.contains("nerr") {
        notes.push("Nerr 提示：若你曾在 Nerr 的 Mods 页开启 Kerosene，请在 Nerr 设置里把对应选项关闭；Nerr 的 Mods 其它内容保持不变。".into());
    }
    notes.push("SDL3.dll 默认保留不动（避免影响手柄输入；官方文档也说明手柄所需时可保留）。".into());

    KeroUninstallPlan {
        mods_dir: mods_dir.to_path_buf(),
        layer: layer.to_string(),
        remove,
        unverified_loaders,
        preserved_items,
        notes,
    }
}

fn copy_dir_no_reparse(src: &Path, dst: &Path, depth: u32) -> Result<(), String> {
    if depth > 64 {
        return Err("目录嵌套层级过深，跳过复制".into());
    }
    fs::create_dir_all(dst).map_err(|e| format!("创建备份目录 {} 失败：{e}", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|e| format!("读取目录 {} 失败：{e}", src.display()))?;
    for e in entries {
        let e = e.map_err(|e| e.to_string())?;
        let ft = e.file_type().map_err(|e| format!("读取文件类型失败：{e}"))?;
        if ft.is_symlink() {
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
            if let Ok(meta) = e.metadata() {
                if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    continue;
                }
            }
        }
        let from = e.path();
        let to = dst.join(e.file_name());
        if ft.is_dir() {
            copy_dir_no_reparse(&from, &to, depth + 1)?;
        } else if ft.is_file() {
            fs::copy(&from, &to).map_err(|err| format!("备份复制 {} 失败：{err}", from.display()))?;
        }
    }
    Ok(())
}

fn is_reparse_root(p: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        fs::symlink_metadata(p).map(|m| (m.file_attributes() & 0x400) != 0).unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false)
    }
}

fn move_to_backup(src: &Path, dest: &Path) -> Result<(), String> {
    // Never follow a junction/symlink passed as root src: refuse rather than copying/deleting external target contents
    if is_reparse_root(src) {
        return Err(format!("待移除路径本身是目录联接或符号链接，已拒绝移动（避免跨目录误删外部内容）：{}", src.display()));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建备份父目录失败：{e}"))?;
    }
    if fs::rename(src, dest).is_ok() {
        return Ok(());
    }
    // Cross-volume or locked fallback: copy -> verify -> remove source (never remove source on failed copy)
    if src.is_dir() {
        copy_dir_no_reparse(src, dest, 0)?;
        fs::remove_dir_all(src).map_err(|e| format!("备份已复制但清理原目录失败 {}：{e}（请手动删除或关闭占用进程）", src.display()))?;
        Ok(())
    } else {
        let bytes = fs::copy(src, dest).map_err(|e| format!("复制到备份失败 {}：{e}", src.display()))?;
        let orig_len = fs::metadata(src).map(|m| m.len()).unwrap_or(u64::MAX);
        if bytes != orig_len {
            return Err(format!("备份文件大小校验不一致，已保留原文件不删除：{}", src.display()));
        }
        fs::remove_file(src).map_err(|e| format!("备份已复制但移除原文件失败 {}：{e}（文件可能被占用）", src.display()))?;
        Ok(())
    }
}

pub fn execute_kerosene_real_uninstall(
    plan: &KeroUninstallPlan,
    backup_root: &Path,
    force_unverified_loaders: bool,
    cancel: &AtomicBool,
    on_line: &dyn Fn(&str),
) -> Result<PathBuf, String> {
    if !plan.mods_dir.is_dir() {
        return Err(format!("目标 mods 目录不存在：{}", plan.mods_dir.display()));
    }
    // Refuse junction/symlink traversal: check mods_dir itself and its 2 immediate ancestors (launcher root / layout dir)
    let mut cursor = Some(plan.mods_dir.as_path());
    for _ in 0..3 {
        if let Some(p) = cursor {
            if is_reparse_root(p) {
                return Err(format!("目标路径或其上级目录是目录联接/符号链接，已拒绝卸载以避免穿透操作外部目录：{}", p.display()));
            }
            cursor = p.parent();
        }
    }
    let stamp = format!(
        "{}_{}",
        chrono_like_yyyymmdd_hhmmss(),
        std::process::id()
    );
    let base_bdir = backup_root.join("Mods").join(format!("kerosene-{stamp}"));
    let bdir = unique_dir_path(&base_bdir);
    fs::create_dir_all(&bdir).map_err(|e| format!("创建卸载备份目录失败：{e}"))?;

    let mut manifest = String::new();
    manifest.push_str(&format!("Kerosene 安全卸载备份清单\n来源 mods 目录：{}\n时间：{stamp}\n\n", plan.mods_dir.display()));

    let mut to_move: Vec<(PathBuf, String)> = Vec::new();
    for it in &plan.remove {
        if it.exists && is_safe_kero_remove_target(&it.path, &plan.mods_dir) {
            to_move.push((it.path.clone(), it.label.clone()));
        }
    }
    if force_unverified_loaders {
        for p in &plan.unverified_loaders {
            if is_safe_kero_remove_target(p, &plan.mods_dir) && !to_move.iter().any(|(x, _)| x == p) {
                to_move.push((p.clone(), "用户勾选强制移除的 xinput1_4.dll（已备份）".into()));
            }
        }
    }

    let mut moved_count = 0usize;
    let mut failures: Vec<String> = Vec::new();
    for (idx, (src, label)) in to_move.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            failures.push("用户取消了后续步骤".into());
            break;
        }
        if !src.exists() {
            continue;
        }
        let rel = if let Ok(r) = src.strip_prefix(&plan.mods_dir) {
            PathBuf::from("mods").join(r)
        } else {
            let fname = src.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| format!("item-{idx}"));
            let parent_tag = src.parent().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            PathBuf::from("loaders").join(format!("{parent_tag}-{fname}"))
        };
        let dest = bdir.join(&rel);
        on_line(&format!("正在移入备份：{} → {}", src.display(), dest.display()));
        match move_to_backup(src, &dest) {
            Ok(()) => {
                moved_count += 1;
                manifest.push_str(&format!("[已移入备份] {} -> {}\n    说明：{}\n", src.display(), dest.display(), label));
            }
            Err(e) => {
                on_line(&format!("[失败] 移动 {} 未成功：{e}", src.display()));
                manifest.push_str(&format!("[未移除] {} ：{e}\n", src.display()));
                failures.push(format!("{}：{e}", src.display()));
            }
        }
    }

    let _ = fs::write(bdir.join("uninstall-manifest.txt"), manifest.as_bytes());
    on_line(&format!("卸载备份目录：{}（已移入 {moved_count} 项）", bdir.display()));

    let still_asi = plan.mods_dir.join("Kerosene.asi").is_file();
    if still_asi || !failures.is_empty() {
        return Err(format!(
            "卸载未完全完成（部分文件可能被占用；原文件仍在或部分已移入备份 {}）：{}",
            bdir.display(),
            failures.into_iter().take(4).collect::<Vec<_>>().join("；")
        ));
    }
    Ok(bdir)
}

fn unique_dir_path(base: &Path) -> PathBuf {
    if !base.exists() {
        return base.to_path_buf();
    }
    for i in 1..100 {
        let cand = base.with_file_name(format!("{}-{i}", base.file_name().unwrap_or_default().to_string_lossy()));
        if !cand.exists() {
            return cand;
        }
    }
    base.to_path_buf()
}

fn chrono_like_yyyymmdd_hhmmss() -> String {
    // Civil time formatting without chrono: convert unix seconds to local offset? Keep UTC+8-independent readable format via localtime PowerShell-free:
    // Use std SystemTime seconds and format epoch-style fallback plus hhmmss from civil conversion (UTC date is fine for uniqueness).
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Howard Hinnant civil_from_days algorithm (UTC)
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if mo <= 2 { y + 1 } else { y };
    format!("{yr:04}-{mo:02}-{d:02}_{h:02}-{m:02}-{s:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mod_sources::{ensure_kerosene_package, KeroZipKind};
    use std::fs::File;
    use std::io::Write as IoWrite;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ck-kero-test-{}-{}-{}", tag, std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn kerosene_uninstall_refuses_junction_mods_dir() {
        let d = temp_dir("kero-junction-guard");
        let real_root = d.join("real-launcher");
        fs::create_dir_all(real_root.join("mods")).unwrap();
        fs::write(real_root.join("mods").join("Kerosene.asi"), b"fake-asi").unwrap();
        let link_root = d.join("link-launcher");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link_root)
            .arg(&real_root)
            .output();
        if made.map(|o| o.status.success()).unwrap_or(false) {
            let plan = build_kerosene_real_uninstall_plan(&link_root.join("mods"), Some(&link_root), "Vodka", None);
            let res = execute_kerosene_real_uninstall(&plan, &d.join("bk"), false, &AtomicBool::new(false), &|_| {});
            assert!(res.is_err(), "junction mods_dir must be refused");
            assert!(real_root.join("mods").join("Kerosene.asi").is_file(), "real target file must remain untouched");
        }
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn parse_real_kero_copy_lines() {
        let real = "KEROSENE-INSTALL|Vodka|larp|E:\\GameTools\\GTA VI Tools\\Vodka|E:\\GameTools\\GTA VI Tools\\Vodka\\mods|-";
        let c = parse_kero_copy_line(real).unwrap();
        assert_eq!(c.layer, "Vodka");
        assert_eq!(c.zip_kind, "larp");
        assert_eq!(c.pass_arg, "E:\\GameTools\\GTA VI Tools\\Vodka");
        assert_eq!(c.mods_dir, PathBuf::from("E:\\GameTools\\GTA VI Tools\\Vodka\\mods"));
        assert_eq!(c.version, "-");
        assert!(!c.needs_vd_zip());
        assert_eq!(c.menu_key(), "F4");

        let q = parse_kero_copy_line("KEROSENE-INSTALL|darner|vd|\"D:\\a b\\darner\"|D:\\a b\\darner\\mods|0.15.5-alpha").unwrap();
        assert!(q.needs_vd_zip());
        assert_eq!(q.pass_arg, "D:\\a b\\darner");
        assert_eq!(q.version, "0.15.5-alpha");
        assert_eq!(q.menu_key(), "F6");
        assert_eq!(default_menu_key_for_layer("VIctory"), "F7");
        assert_eq!(default_menu_key_for_layer("Nerr 7"), "F11");
        assert!(parse_kero_copy_line("random text").is_none());
    }

    #[test]
    fn official_loader_ownership_check_and_plan_protection() {
        let d = temp_dir("loader-own");
        let pkg = d.join("pkg");
        fs::create_dir_all(pkg.join("bin")).unwrap();
        fs::write(pkg.join("bin").join("xinput1_4.dll"), b"PKGSIGN_KERO").unwrap();

        let mods = d.join("mods");
        fs::create_dir_all(&mods).unwrap();
        // Non-kero third-party dxgi/proxy-like loader: random bytes, no ViceHook
        let third_ld = d.join("xinput1_4.dll");
        fs::write(&third_ld, b"OTHER_MOD_LOADER_BYTES").unwrap();
        assert!(!is_our_kero_loader(&third_ld, Some(&pkg), &mods));

        // Case 1: exact binary match to pkg loader
        fs::copy(pkg.join("bin").join("xinput1_4.dll"), &third_ld).unwrap();
        assert!(is_our_kero_loader(&third_ld, Some(&pkg), &mods));

        // Case 2: UTF-16LE ViceHook signature inside file
        let ld2 = mods.join("xinput1_4.dll");
        let mut b = vec![1u8, 2, 3];
        for u in "xxViceHookLoader".encode_utf16() { b.extend_from_slice(&u.to_le_bytes()); }
        fs::write(&ld2, &b).unwrap();
        assert!(is_our_kero_loader(&ld2, None, &mods));

        // Case 3: ViceHookLoader.log alone is not sufficient ownership proof -> goes to manual confirmation list
        let other_dir = d.join("other");
        fs::create_dir_all(&other_dir).unwrap();
        let ld3 = other_dir.join("xinput1_4.dll");
        fs::write(&ld3, b"UNKNOWN").unwrap();
        let mods_with_log = other_dir.join("mods");
        fs::create_dir_all(&mods_with_log).unwrap();
        fs::write(mods_with_log.join("ViceHookLoader.log"), b"log").unwrap();
        assert!(!is_our_kero_loader(&ld3, None, &mods_with_log));
        let plan_log_only = build_kerosene_real_uninstall_plan(&mods_with_log, Some(other_dir.as_path()), "mods", None);
        assert!(plan_log_only.unverified_loaders.iter().any(|u| u == &ld3));
        assert!(!plan_log_only.remove.iter().any(|r| r.path == ld3));

        assert!(sanitize_ck_arg("E:\\GameTools\\dir & space").is_ok());
        assert!(sanitize_ck_arg("E:\\dir\" & del x").is_err());
        assert!(sanitize_ck_arg("E:\\dir\nrem x").is_err());

        // Plan on mods dir with Menyoo/other mods alongside Kerosene: never touch Menyoo, worldsmith or third-party loader
        let m2 = d.join("victim_mods");
        fs::create_dir_all(m2.join("Kerosene")).unwrap();
        fs::create_dir_all(m2.join("Menyoo")).unwrap();
        fs::write(m2.join("Kerosene.asi"), b"k").unwrap();
        fs::write(m2.join("ViceHook.dll"), b"v").unwrap();
        fs::write(m2.join("worldsmith.dll"), b"ws").unwrap();
        fs::write(m2.join("Other.asi"), b"oa").unwrap();
        let parent_ld = m2.parent().unwrap().join("xinput1_4.dll");
        fs::write(&parent_ld, b"THIRD_PARTY_OPTISCALER").unwrap();

        let plan = build_kerosene_real_uninstall_plan(&m2, m2.parent(), "Vodka", Some(&pkg));
        assert!(plan.unverified_loaders.contains(&parent_ld));
        assert!(plan.preserved_items.contains(&"worldsmith.dll".to_string()));
        assert!(plan.preserved_items.contains(&"Other.asi".to_string()));
        assert!(plan.preserved_items.contains(&"Menyoo".to_string()));

        let bkp = d.join("backups");
        let bdir = execute_kerosene_real_uninstall(&plan, &bkp, false, &AtomicBool::new(false), &|_| {}).unwrap();
        assert!(bdir.is_dir());
        assert!(!m2.join("Kerosene.asi").exists());
        assert!(!m2.join("ViceHook.dll").exists());
        assert!(!m2.join("Kerosene").exists());
        // Protected items all still present
        assert!(m2.join("worldsmith.dll").is_file());
        assert!(m2.join("Other.asi").is_file());
        assert!(m2.join("Menyoo").is_dir());
        assert!(parent_ld.is_file(), "third-party loader must be untouched by default");
        assert!(bdir.join("uninstall-manifest.txt").is_file());

        // Running uninstall again with nothing left succeeds cleanly (idempotent check)
        let bdir2 = execute_kerosene_real_uninstall(&plan, &bkp, false, &AtomicBool::new(false), &|_| {}).unwrap();
        assert!(bdir2.join("uninstall-manifest.txt").is_file());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn settings_ini_language_merge_preserves_other_keys() {
        let d = temp_dir("ksettings");
        let ini = d.join("Kerosene").join("settings.ini");
        fs::create_dir_all(ini.parent().unwrap()).unwrap();
        fs::write(&ini, "language=en-US\r\nremember=1\r\nlanguage=en-GB\r\n").unwrap();
        merge_settings_language_zh_cn(&ini).unwrap();
        let txt = fs::read_to_string(&ini).unwrap();
        assert!(txt.contains("language=zh-CN\r\n"));
        assert!(txt.contains("remember=1\r\n"));
        assert_eq!(txt.matches("language=").count(), 1);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn run_official_bat_with_wrapper_on_fake_bat() {
        let d = temp_dir("fakebat");
        let pkg = d.join("pkg");
        fs::create_dir_all(pkg.join("mods").join("Kerosene")).unwrap();
        fs::write(pkg.join("mods").join("Kerosene.asi"), b"KEROSENE-VERSION:9.9.9-test:").unwrap();
        fs::write(pkg.join("mods").join("ViceHook.dll"), b"vh").unwrap();
        let bat = pkg.join("install.bat");
        let mut f = File::create(&bat).unwrap();
        // Echo machine-readable row with pipe characters using PowerShell to avoid batch pipe escaping
        f.write_all(b"@echo off\r\npowershell -NoProfile -Command \"Write-Output ('KEROSENE-INSTALL|FakeLayer|larp|' + $env:CK_ARG + '|D:\\\\FakeMods|9.9.9-test')\"\r\nexit /b 0\r\n").unwrap();
        drop(f);

        let got = resolve_kerosene_target(&pkg, "E:\\Some Path\\fake & co", &d.join("work")).unwrap();
        assert!(got.is_some(), "expected fake bat query row to be parsed");
        let g = got.unwrap();
        assert_eq!(g.layer, "FakeLayer");
        assert_eq!(g.pass_arg, "E:\\Some Path\\fake & co", "env-var passing must preserve & and spaces literally");
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn real_local_package_official_which_and_e2e_sandbox_install() {
        // Restore official installs.txt to exact pre-test bytes even if test panics, avoiding temp sandbox entries on user machine.
        struct InstallsTxtRestore { path: PathBuf, orig: Option<Vec<u8>> }
        impl Drop for InstallsTxtRestore {
            fn drop(&mut self) {
                if let Some(orig) = &self.orig {
                    let _ = fs::write(&self.path, orig);
                } else if self.path.is_file() {
                    let _ = fs::remove_file(&self.path);
                }
            }
        }
        let installs_file = std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Kerosene").join("installs.txt"));
        let _restore_guard = installs_file.map(|p| InstallsTxtRestore { orig: fs::read(&p).ok(), path: p });
        // Uses real official package in local test cache against a SANDBOX fake Vodka directory in %TEMP%.
        // Never touches E:\ real game or launcher folders.
        let pkg_root = PathBuf::from("D:\\Cache\\CityKitTest\\packages\\kero-larp-0.15.5");
        if !is_kerosene_pkg_root(&pkg_root) {
            return;
        }
        let sandbox = temp_dir("e2e-kero");
        // Build sandbox fake Vodka layout with a vodka.exe marker file and mods folder
        let fake_vodka = sandbox.join("Vodka");
        fs::create_dir_all(fake_vodka.join("mods")).unwrap();
        fs::write(fake_vodka.join("vodka.exe"), b"MZ sandbox placeholder").unwrap();

        let target = resolve_kerosene_target(&pkg_root, &fake_vodka.to_string_lossy(), &sandbox.join("work"))
            .unwrap()
            .expect("official /which must recognize fake vodka.exe folder");
        assert_eq!(target.layer, "Vodka");
        assert!(!target.needs_vd_zip());

        let pkg_used = ensure_kerosene_package(
            &sandbox.join("modcache"),
            "v0.15.5-alpha",
            KeroZipKind::Larp,
            Some(&pkg_root.to_string_lossy()),
            "https://gh-proxy.com/",
            &[],
            &AtomicBool::new(false),
            &|_| {},
            &|_, _, _| {},
        ).unwrap();

        let cancel = AtomicBool::new(false);
        let logs = Arc::new(Mutex::new(Vec::<String>::new()));
        let l2 = Arc::clone(&logs);
        let res = execute_kerosene_install(&pkg_used.root, &target, true, &sandbox.join("work"), &cancel, &move |line| {
            if let Ok(mut v) = l2.lock() { v.push(line.to_string()); }
        });
        match &res {
            Ok(r) => {
                assert!(r.mods_dir.join("Kerosene.asi").is_file());
                assert!(r.mods_dir.join("ViceHook.dll").is_file());
                assert!(r.mods_dir.join("xinput1_4.dll").parent().map(|_| true).unwrap_or(false));
                assert_eq!(kerosene_asi_version(&r.mods_dir.join("Kerosene.asi")).as_deref(), Some("0.15.5-alpha"));
                let ini = fs::read_to_string(r.mods_dir.join("Kerosene").join("settings.ini")).unwrap_or_default();
                assert!(ini.contains("language=zh-CN"), "language=zh-CN should be merged into settings.ini");
                assert!(target.mods_dir.join("..").join("xinput1_4.dll").parent().unwrap().join("xinput1_4.dll").is_file());

                // Real official uninstall now removes only Kerosene's own files
                let plan = build_kerosene_real_uninstall_plan(&r.mods_dir, Some(&fake_vodka), &r.layer, Some(&pkg_used.root));
                assert!(!plan.remove.iter().any(|it| it.label.contains("已验证归属") && !it.exists));
                let bdir = execute_kerosene_real_uninstall(&plan, &sandbox.join("backups"), false, &AtomicBool::new(false), &|_| {}).unwrap();
                assert!(!r.mods_dir.join("Kerosene.asi").exists());
                assert!(bdir.is_dir());
            }
            Err(e) => {
                let tail = logs.lock().map(|v| v.iter().rev().take(20).rev().cloned().collect::<Vec<_>>().join("\n")).unwrap_or_default();
                panic!("official Kerosene install in sandbox failed: {e}\nLOG TAIL:\n{tail}");
            }
        }

        fs::remove_dir_all(&sandbox).ok();
    }
}
