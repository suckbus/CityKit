use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ModUninstallKind {
    Kerosene,
    MenyooDx12,
}

impl ModUninstallKind {
    pub fn label(&self) -> &'static str {
        match self {
            ModUninstallKind::Kerosene => "Kerosene",
            ModUninstallKind::MenyooDx12 => "Menyoo DX12",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ModUninstallMethod {
    /// 精确文件集合卸载（仅勾选清单内且校验位于目标目录内的路径）
    FileSet,
    /// 官方脚本卸载（Menyoo install.ps1 -Uninstall，含代理 DLL 指纹校验与第三方链式加载器备份恢复）
    OfficialPowerShell,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModUninstallItem {
    pub label: String,
    pub rel: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub is_dir: bool,
    pub default_checked: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModUninstallPlan {
    pub kind: ModUninstallKind,
    pub root: PathBuf,
    pub method: ModUninstallMethod,
    pub items: Vec<ModUninstallItem>,
    pub cmd_path: Option<PathBuf>,
    pub script_path: Option<PathBuf>,
    pub warnings: Vec<String>,
}

impl ModUninstallPlan {
    pub fn official_command(&self) -> Option<String> {
        if let Some(c) = &self.cmd_path {
            // MENYOO_NO_PAUSE=1 跳过自带卸载器末尾的 pause，防止非交互窗口卡住
            return Some(format!("cmd.exe /c set MENYOO_NO_PAUSE=1 && \"{}\"", c.display()));
        }
        let s = self.script_path.as_ref()?;
        Some(format!(
            "powershell -NoProfile -ExecutionPolicy Bypass -File {} -Uninstall -GameDir {}",
            ps_quote(s),
            ps_quote(&self.root)
        ))
    }

    pub fn active_uninstaller_path(&self) -> Option<&PathBuf> {
        self.cmd_path.as_ref().or(self.script_path.as_ref())
    }

    pub fn firewall_admin_command(&self) -> Option<String> {
        let s = self.script_path.as_ref()?;
        Some(format!(
            "powershell -NoProfile -ExecutionPolicy Bypass -File {} -RemoveCoopFirewall",
            ps_quote(s)
        ))
    }
}

#[derive(Debug, Clone, Default)]
pub struct ModPresence {
    pub labels: Vec<String>,
    pub has_kerosene: bool,
    pub has_menyoo: bool,
    pub bin_has_xinput: bool,
}

fn ps_quote(p: &Path) -> String {
    let s = p.display().to_string().replace('`', "``").replace('$', "`$").replace('"', "`\"");
    format!("\"{}\"", s)
}

pub fn loader_rel_for_profile(profile_id: &str) -> Option<&'static str> {
    match profile_id {
        "vodka" | "tequila" | "vodka-continued" => Some("xinput1_4.dll"),
        "larp" | "larpcity" => Some("bin\\xinput1_4.dll"),
        _ => None,
    }
}

/// Menyoo 官方 Test-HasMenyooInstall 使用的核心标记（menyooStuff 或 mods\menyooStuff）
pub fn is_menyoo_installed(root: &Path) -> bool {
    if root.as_os_str().is_empty() || !root.exists() { return false; }
    const MARKERS: [&str; 10] = [
        "menyooStuff\\.menyoo_dxgi_installed",
        "menyooStuff\\.menyoo_version_installed",
        "menyooStuff\\.menyoo_mods_installed",
        "mods\\menyooStuff\\.menyoo_mods_installed",
        "menyooStuff\\version.txt",
        "menyooStuff\\menyoo_proxy.log",
        "mods\\menyooStuff\\version.txt",
        "mods\\menyooStuff\\menyoo_proxy.log",
        "menyooStuff\\menyooConfig.ini",
        "mods\\menyooStuff\\menyooConfig.ini",
    ];
    MARKERS.iter().any(|m| root.join(m).is_file())
        || ((root.join("menyooStuff").is_dir() || root.join("mods\\menyooStuff").is_dir())
            && (root.join("mods\\MenyooDX12.dll").is_file() || root.join("MenyooDX12.dll").is_file()))
}

pub fn find_menyoo_cmd(root: &Path) -> Option<PathBuf> {
    let p = root.join("Uninstall-Menyoo.cmd");
    if p.is_file() { Some(p) } else { None }
}

pub fn find_menyoo_script(root: &Path) -> Option<PathBuf> {
    for rel in ["mods\\menyooStuff\\install.ps1", "menyooStuff\\install.ps1"] {
        let p = root.join(rel);
        if p.is_file() { return Some(p); }
    }
    None
}

fn is_reparse(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return true; }
    }
    meta.file_type().is_symlink()
}

fn size_of(p: &Path) -> (u64, bool) {
    match std::fs::symlink_metadata(p) {
        Ok(m) if !is_reparse(&m) => {
            if m.is_dir() { (ck_uninstall::dir_size_no_follow(p), true) } else { (m.len(), false) }
        }
        _ => (0, false),
    }
}

fn push_item(items: &mut Vec<ModUninstallItem>, root: &Path, rel: &str, label: &str, default_checked: bool, note: &str) {
    let p = root.join(rel);
    let Ok(m) = std::fs::symlink_metadata(&p) else { return; };
    if is_reparse(&m) {
        items.push(ModUninstallItem { label: label.into(), rel: rel.into(), path: p, size_bytes: 0, is_dir: false, default_checked: false, note: "符号链接/联接点：仅断链不触碰目标目录".into() });
        return;
    }
    let (size_bytes, is_dir) = size_of(&p);
    items.push(ModUninstallItem { label: label.into(), rel: rel.into(), path: p, size_bytes, is_dir, default_checked, note: note.into() });
}

pub fn detect_mod_presence(profile_id: &str, root: &Path) -> ModPresence {
    let mut out = ModPresence::default();
    if root.as_os_str().is_empty() || !root.exists() { return out; }
    let kero_main = root.join("mods\\Kerosene").exists() || root.join("mods\\Kerosene.asi").exists();
    if kero_main { out.has_kerosene = true; out.labels.push("Kerosene 修改器（mods\\Kerosene）".into()); }
    if root.join("mods\\ViceHook.dll").exists() { out.labels.push("ViceHook.dll（可能被 Kerosene 或其他 MOD 使用）".into()); }
    if let Some(ldr) = loader_rel_for_profile(profile_id) {
        if root.join(ldr).is_file() {
            if ldr.starts_with("bin\\") { out.bin_has_xinput = true; }
            out.labels.push(format!("加载器入口 {ldr}（删除所在目录会一并移除）"));
        }
    }
    let mny = is_menyoo_installed(root);
    if mny { out.has_menyoo = true; out.labels.push("Menyoo DX12（menyooStuff 与代理 DLL）".into()); }
    for proxy in ["dxgi.dll", "version.dll", "winmm.dll"] {
        if root.join(proxy).is_file() {
            out.labels.push(format!("根目录 {proxy}（可能是修改器 / ReShade / OptiScaler 代理）"));
        }
    }
    out
}

pub fn build_kerosene_uninstall_plan(profile_id: &str, root: &Path) -> ModUninstallPlan {
    let mut items: Vec<ModUninstallItem> = Vec::new();
    let confirmed = root.join("mods\\Kerosene").exists() || root.join("mods\\Kerosene.asi").exists();

    push_item(&mut items, root, "mods\\Kerosene", "Kerosene 程序与配置目录", true, "仅删除 mods\\Kerosene 子目录，不触碰 mods 下的 Menyoo 或其他 MOD");
    push_item(&mut items, root, "mods\\Kerosene.asi", "Kerosene ASI 插件主体", true, "Kerosene 官方插件入口之一");
    push_item(&mut items, root, "mods\\ViceHook.dll", "ViceHook.dll 核心库", false, "可能被其他 MOD 或工具共用，默认保留；确认仅 Kerosene 使用后再手动勾选");
    push_item(&mut items, root, "mods\\ViceHook.ini", "ViceHook.ini 配置", false, "随 ViceHook 保留，避免误删其他工具配置");

    if let Some(ldr) = loader_rel_for_profile(profile_id) {
        let note = if confirmed {
            "Kerosene 代理加载入口；若其他工具也依赖此入口注入，删除后它们将无法加载"
        } else {
            "未检测到 mods\\Kerosene 主体，此入口 DLL 可能属于启动器自带组件或其他加载器，默认不勾选"
        };
        push_item(&mut items, root, ldr, "Kerosene 加载器入口（xinput1_4.dll）", confirmed, note);
    }

    push_item(&mut items, root, "Kerosene-backup", "Kerosene 历史备份目录", false, "官方安装脚本移入的旧副本与备份，默认保留以便回滚，可按需勾选");

    let mut warnings: Vec<String> = Vec::new();
    if is_menyoo_installed(root) {
        warnings.push("检测到同一目录装有 Menyoo DX12：本次卸载不会删除 Menyoo 文件，但若 Menyoo 依赖 xinput1_4 加载入口，入口移除后需重新确认 Menyoo 注入方式。".into());
    }
    if root.join("mods\\menyooStuff").exists() || root.join("mods\\MenyooDX12.dll").exists() {
        warnings.push("目录内检测到 Menyoo 文件（mods\\menyooStuff 等），卸载计划已严格限定在 Kerosene 相关路径，不包含任何 Menyoo 文件。".into());
    }

    ModUninstallPlan {
        kind: ModUninstallKind::Kerosene,
        root: root.to_path_buf(),
        method: ModUninstallMethod::FileSet,
        items,
        cmd_path: None,
        script_path: None,
        warnings,
    }
}

pub fn build_menyoo_uninstall_plan(root: &Path) -> ModUninstallPlan {
    let mut items: Vec<ModUninstallItem> = Vec::new();
    let stuff_rel = if root.join("mods\\menyooStuff").is_dir() { "mods\\menyooStuff" } else { "menyooStuff" };
    push_item(&mut items, root, stuff_rel, "menyooStuff 配置与脚本目录", true, "官方卸载脚本会先备份用户配置（Backup-MenyooUserData）再移除该目录");
    for rel in ["mods\\MenyooDX12.dll", "mods\\MenyooDX12.asi", "dxgi.dll", "version.dll", "dinput8.dll", "winmm.dll"] {
        push_item(&mut items, root, rel, "代理/插件入口候选（官方脚本按指纹筛选）", true, "官方脚本通过 Test-IsMenyooProxyDll 校验确认为 Menyoo 代理才删除，第三方 dxgi.dll/version.dll 自动跳过");
    }
    push_item(&mut items, root, "Update-Menyoo.cmd", "Update-Menyoo.cmd 更新脚本", true, "官方卸载脚本在完成清理后移除该脚本");
    push_item(&mut items, root, "Uninstall-Menyoo.cmd", "Uninstall-Menyoo.cmd 卸载脚本", true, "官方卸载脚本在完成清理后移除该脚本");
    for bak in ["dxgi.dll.bak", "dxgi.dll.menyoo_backup", "version.dll.menyoo_backup", "dxgi_chain.dll", "OptiScaler.dll", "ultrawide\\dxgi.dll.disabled"] {
        push_item(&mut items, root, bak, "第三方加载器/原代理备份（官方脚本会恢复而非删除）", false, "官方卸载脚本检测到对应链式标记时会将它恢复为原加载器/原 dxgi.dll");
    }

    let cmd_path = find_menyoo_cmd(root);
    let script_path = find_menyoo_script(root);
    let mut warnings = Vec::new();
    warnings.push("Menyoo 的卸载与备份恢复逻辑复杂，执行时优先调用目标目录自带的 Uninstall-Menyoo.cmd（官方内置卸载器，自带配置备份、第三方 DLL 恢复与完成后自删除），找不到时回退 install.ps1 -Uninstall。".into());
    warnings.push("非管理员运行时若无法删除联机防火墙规则，官方脚本会在输出中给出提示；可勾选附带管理员防火墙清理命令。".into());
    if cmd_path.is_none() && script_path.is_none() {
        warnings.push("未在目标目录找到 Uninstall-Menyoo.cmd 或官方 install.ps1，暂时只导出检测位置与手动卸载指引，无法生成一键官方卸载命令。".into());
    }

    ModUninstallPlan {
        kind: ModUninstallKind::MenyooDx12,
        root: root.to_path_buf(),
        method: ModUninstallMethod::OfficialPowerShell,
        items,
        cmd_path,
        script_path,
        warnings,
    }
}

fn normalize_lexical(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => { out.pop(); }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn copy_no_reparse(src: &Path, dst: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(src).map_err(|e| format!("读取 {} 失败：{e}", src.display()))?;
    if is_reparse(&meta) { return Ok(()); }
    if meta.is_dir() {
        std::fs::create_dir_all(dst).map_err(|e| format!("创建备份目录失败：{e}"))?;
        for entry in std::fs::read_dir(src).map_err(|e| format!("遍历目录失败：{e}"))? {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_no_reparse(&entry.path(), &dst.join(entry.file_name()))?;
        }
    } else {
        if let Some(parent) = dst.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
        std::fs::copy(src, dst).map_err(|e| format!("备份 {} 失败：{e}", src.display()))?;
    }
    Ok(())
}

/// Kerosene 文件集卸载内核：先备份到隔离目录再移除；dry_run=true 时不触碰磁盘。
pub fn execute_kerosene_file_uninstall(
    plan: &ModUninstallPlan,
    selected_paths: &[PathBuf],
    dry_run: bool,
    backup_dir: &Path,
) -> Result<usize, String> {
    if plan.method != ModUninstallMethod::FileSet {
        return Err("非文件集卸载计划，不能用此接口执行".into());
    }
    let allowed: BTreeSet<PathBuf> = plan.items.iter().map(|it| normalize_lexical(&it.path)).collect();
    let root_norm = normalize_lexical(&plan.root);
    let mods_root = normalize_lexical(&root_norm.join("mods"));
    let bin_root = normalize_lexical(&root_norm.join("bin"));
    let mut clean_targets: Vec<PathBuf> = Vec::new();
    for sel in selected_paths {
        if sel.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(format!("路径包含非法 .. 跳转：{}", sel.display()));
        }
        let n = normalize_lexical(sel);
        if n == root_norm || n == mods_root || n == bin_root || !n.starts_with(&root_norm) || !allowed.contains(&n) {
            return Err(format!("路径未通过卸载范围校验，已整单拒绝：{}", sel.display()));
        }
        clean_targets.push(n);
    }
    if dry_run { return Ok(0); }

    // 先全部备份成功再移除，避免中途失败留下备份不全的状态
    let mut backed: Vec<PathBuf> = Vec::new();
    for (idx, t) in clean_targets.iter().enumerate() {
        if std::fs::symlink_metadata(t).is_err() { continue; }
        let b = backup_dir.join(format!("{idx:02}_{}", t.file_name().unwrap_or_default().to_string_lossy()));
        copy_no_reparse(t, &b)?;
        backed.push(t.clone());
    }
    let mut removed = 0usize;
    for t in &backed {
        let meta = std::fs::symlink_metadata(t).map_err(|e| e.to_string())?;
        if is_reparse(&meta) {
            if meta.is_dir() { std::fs::remove_dir(t).map_err(|e| format!("移除目录链接 {} 失败：{e}", t.display()))?; }
            else { std::fs::remove_file(t).map_err(|e| format!("移除文件链接 {} 失败：{e}", t.display()))?; }
        } else if meta.is_dir() {
            std::fs::remove_dir_all(t).map_err(|e| format!("删除目录 {} 失败：{e}", t.display()))?;
        } else {
            std::fs::remove_file(t).map_err(|e| format!("删除文件 {} 失败：{e}", t.display()))?;
        }
        removed += 1;
    }
    Ok(removed)
}

/// Menyoo 官方脚本卸载调用：dry_run=true 时绝不启动进程。
pub fn run_menyoo_official_uninstall(plan: &ModUninstallPlan, dry_run: bool) -> Result<Option<String>, String> {
    if dry_run { return Ok(None); }
    if let Some(cmd_file) = &plan.cmd_path {
        if cmd_file.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()) != Some("uninstall-menyoo.cmd".into()) {
            return Err("脚本文件名不是 Uninstall-Menyoo.cmd，拒绝执行".into());
        }
        if !cmd_file.is_file() { return Err("Uninstall-Menyoo.cmd 已不存在".into()); }
        let out = std::process::Command::new("cmd.exe")
            .arg("/c")
            .arg(cmd_file)
            .env("MENYOO_NO_PAUSE", "1")
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("启动 Uninstall-Menyoo.cmd 失败：{e}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        if !out.status.success() {
            return Err(format!("官方卸载器返回错误码 {:?}", out.status.code()));
        }
        return Ok(Some(format!("{stdout}
{stderr}").trim().to_string()));
    }
    let script = plan.script_path.as_ref().ok_or_else(|| "未找到官方卸载脚本（Uninstall-Menyoo.cmd 或 install.ps1），已拒绝执行".to_string())?;
    if script.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()) != Some("install.ps1".into()) {
        return Err("脚本文件名不是 install.ps1，拒绝执行".into());
    }
    if !plan.root.is_dir() { return Err("目标目录不存在".into()); }
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(script)
        .arg("-Uninstall")
        .arg("-GameDir")
        .arg(&plan.root)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("启动官方卸载脚本失败：{e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        return Err(format!("官方卸载脚本返回错误码 {:?}：{}", out.status.code(), stderr.trim()));
    }
    Ok(Some(format!("{stdout}\n{stderr}").trim().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_dir(tag: &str) -> PathBuf {
        let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis();
        let p = std::env::temp_dir().join(format!("ck-mu-{tag}-{}-{ts}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn setup_fake_install(root: &Path) {
        std::fs::create_dir_all(root.join("mods\\Kerosene\\locales")).unwrap();
        std::fs::write(root.join("mods\\Kerosene\\locales\\zh-CN.ini"), b"zh=1").unwrap();
        std::fs::write(root.join("xinput1_4.dll"), b"kero-loader").unwrap();
        std::fs::write(root.join("mods\\ViceHook.dll"), b"vicehook").unwrap();
        std::fs::create_dir_all(root.join("mods\\menyooStuff")).unwrap();
        std::fs::write(root.join("mods\\menyooStuff\\version.txt"), b"1.2.3").unwrap();
        std::fs::write(root.join("mods\\MenyooDX12.dll"), b"menyoo-proxy").unwrap();
        std::fs::write(root.join("mods\\OtherMod.asi"), b"other").unwrap();
    }

    #[test]
    fn kero_dry_run_keeps_all_files() {
        let base = tmp_dir("dry");
        let root = base.join("Vodka");
        std::fs::create_dir_all(&root).unwrap();
        setup_fake_install(&root);
        let plan = build_kerosene_uninstall_plan("vodka", &root);
        let sel: Vec<PathBuf> = plan.items.iter().filter(|i| i.default_checked).map(|i| i.path.clone()).collect();
        assert!(!sel.is_empty());
        let n = execute_kerosene_file_uninstall(&plan, &sel, true, &base.join("bak")).unwrap();
        assert_eq!(n, 0);
        assert!(root.join("mods\\Kerosene\\locales\\zh-CN.ini").exists());
        assert!(root.join("xinput1_4.dll").exists());
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn kero_real_run_on_temp_backs_up_and_never_touches_menyoo_or_vicehook() {
        let base = tmp_dir("real");
        let root = base.join("Vodka");
        std::fs::create_dir_all(&root).unwrap();
        setup_fake_install(&root);
        let plan = build_kerosene_uninstall_plan("vodka", &root);
        let sel: Vec<PathBuf> = plan.items.iter().filter(|i| i.default_checked).map(|i| i.path.clone()).collect();
        let bak = base.join("isolated-backup");
        let n = execute_kerosene_file_uninstall(&plan, &sel, false, &bak).unwrap();
        assert!(n >= 2);
        assert!(!root.join("mods\\Kerosene").exists());
        assert!(!root.join("xinput1_4.dll").exists());
        assert!(bak.exists());
        assert!(root.join("mods\\menyooStuff\\version.txt").exists());
        assert!(root.join("mods\\MenyooDX12.dll").exists());
        assert!(root.join("mods\\OtherMod.asi").exists());
        assert!(root.join("mods\\ViceHook.dll").exists());
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn rejects_parent_escape_and_mods_root() {
        let base = tmp_dir("guard");
        let root = base.join("App");
        std::fs::create_dir_all(root.join("mods")).unwrap();
        let outside = base.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("important.txt"), b"keep").unwrap();
        let plan = build_kerosene_uninstall_plan("vodka", &root);
        assert!(execute_kerosene_file_uninstall(&plan, &[root.join("..\\outside")], false, &base.join("bak")).is_err());
        assert!(execute_kerosene_file_uninstall(&plan, &[root.join("mods")], false, &base.join("bak")).is_err());
        assert!(outside.join("important.txt").exists());
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn menyoo_plan_uses_official_script_and_dryrun_spawns_nothing() {
        let base = tmp_dir("menyoo");
        let root = base.join("Vodka");
        std::fs::create_dir_all(root.join("mods\\menyooStuff")).unwrap();
        std::fs::write(root.join("mods\\menyooStuff\\version.txt"), b"1.0").unwrap();
        std::fs::write(root.join("mods\\menyooStuff\\install.ps1"), b"throw 'must not run in dry-run'").unwrap();
        let mut plan = build_menyoo_uninstall_plan(&root);
        assert_eq!(plan.method, ModUninstallMethod::OfficialPowerShell);
        assert!(plan.cmd_path.is_none());
        assert!(plan.official_command().unwrap().contains("-Uninstall -GameDir"));
        std::fs::write(root.join("Uninstall-Menyoo.cmd"), b"echo MUST_NOT_RUN_IN_DRY_RUN > dummy").unwrap();
        plan = build_menyoo_uninstall_plan(&root);
        let cmd = plan.official_command().unwrap();
        assert!(cmd.contains("Uninstall-Menyoo.cmd") && cmd.contains("MENYOO_NO_PAUSE=1"));
        assert_eq!(run_menyoo_official_uninstall(&plan, true).unwrap(), None);
        assert!(!root.join("dummy").exists(), "dry-run must never execute cmd wrapper");
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn loader_rel_matches_official_layouts() {
        assert_eq!(loader_rel_for_profile("vodka"), Some("xinput1_4.dll"));
        assert_eq!(loader_rel_for_profile("larpcity"), Some("bin\\xinput1_4.dll"));
        assert_eq!(loader_rel_for_profile("lmb"), None, "LMB 自带加载器不能当 Kerosene 入口删除");
    }
}
