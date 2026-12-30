//! Launcher profiles for CityKit.
//! Public API contract — DO NOT change existing public type names, field names/types,
//! or function signatures. Adding private helpers / new extra helper fns is fine.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LauncherKind {
    Vodka,
    Tequila,
    VodkaContinued,
    LarpCity,
    LarpMoreBetter,
    Darner,
    VictoryBogdy,
    Larp,
    Suspect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuntimeMode {
    /// Uses ck-runtimes "vodka" profile (manual Runtimes page).
    VodkaManifest,
    /// Vodka Continued's own ck-runtimes "vodka-continued" manifest (MFG 1.8.1, NR packages).
    VcManifest,
    /// Uses ck-runtimes "tequila" profile (manual Runtimes page).
    TequilaManifest,
    /// Launcher manages its own runtime files (e.g. Suspect versions dir, Victory Bogdy auto-download).
    SelfManaged,
    /// Official bundle already includes DLSS/Streamline etc. (e.g. LarpCity).
    Bundled,
}

#[derive(Debug, Clone, Serialize)]
pub struct LauncherProfile {
    pub kind: LauncherKind,
    pub id: &'static str,
    pub name: &'static str,
    /// Main game/runtime engine executable names in install dir.
    pub exe_names: &'static [&'static str],
    /// Launcher UI executable names (used for official icon extraction too).
    pub launcher_exe_names: &'static [&'static str],
    pub profile_label: &'static str,
    pub runtime_mode: RuntimeMode,
    /// Official releases / downloads page URL. Must be a hardcoded whitelisted official URL.
    pub release_page_url: &'static str,
    /// True only when releases are on GitHub (mirror prefixes may apply).
    pub is_github_source: bool,
    pub source_host_note: &'static str,
    /// User-maintained zh repos mapped (otherwise None):
    /// - VODKA -> suckbus/vodka-zh
    /// - Vodka Continued -> suckbus/vodka-continued-zh
    /// - LarpMoreBetter -> suckbus/LarpMoreBetter-zh-CN
    /// - LarpCity -> suckbus/larpcity-launcher-zh
    /// - Victory Bogdy -> suckbus/Victory-Bogdy-zh-CN
    pub zh_repo: Option<&'static str>,
    /// Note for official built-in Chinese (Tequila: Settings -> Appearance -> Language -> 简体中文).
    pub zh_builtin_note: Option<&'static str>,
    /// Special update / install notes shown on Updates page (plain Chinese text).
    pub update_notice: &'static str,
}

const VODKA_PROFILE: LauncherProfile = LauncherProfile {
    kind: LauncherKind::Vodka,
    id: "vodka",
    name: "VODKA",
    exe_names: &["vodka.exe"],
    launcher_exe_names: &["vodka-launcher.exe"],
    profile_label: "VODKA 运行库（0.9.2 清单）",
    runtime_mode: RuntimeMode::VodkaManifest,
    release_page_url: "https://github.com/skuza-oss/vodka/releases",
    is_github_source: true,
    source_host_note: "GitHub（官方已停更，仓库目前可能返回 404）",
    zh_repo: Some("suckbus/vodka-zh"),
    zh_builtin_note: None,
    update_notice: "官方 VODKA 已停止更新且原 GitHub 仓库目前返回 404；上方仅保留跳转入口。如需汉化请前往你的汉化仓库（zh_repo）。注意 VODKA 与 Vodka Continued 同目录混装会互相覆盖文件。",
};

const TEQUILA_PROFILE: LauncherProfile = LauncherProfile {
    kind: LauncherKind::Tequila,
    id: "tequila",
    name: "Tequila",
    exe_names: &["tequila.exe"],
    launcher_exe_names: &["tequila-launcher.exe"],
    profile_label: "Tequila 运行库（独立清单）",
    runtime_mode: RuntimeMode::TequilaManifest,
    release_page_url: "https://github.com/recompdev/tequila/releases",
    is_github_source: true,
    source_host_note: "GitHub（镜像前缀可用于加速）",
    zh_repo: None,
    zh_builtin_note: Some("官方内置简体中文：在启动器 Settings → Appearance → Language 切换（不在汉化仓库映射内）"),
    update_notice: "Tequila 与 VODKA 运行库清单不同（Tequila 用 MFG 1.8.2，VODKA 固定 1.7.3），不可跨 profile 混装。",
};

const VODKA_CONTINUED_PROFILE: LauncherProfile = LauncherProfile {
    kind: LauncherKind::VodkaContinued,
    id: "vodka-continued",
    name: "Vodka Continued",
    exe_names: &["vodka-continued.exe"],
    launcher_exe_names: &["vodka-continued-launcher.exe"],
    profile_label: "VODKA 系衍生版（专属 MFG 1.8.1 运行库清单）",
    runtime_mode: RuntimeMode::VcManifest,
    release_page_url: "https://git.gtahub.st/ClemEsBot1/vodka-continued/releases",
    is_github_source: false,
    source_host_note: "GTA Hub 官方源（非 GitHub，gh-proxy 镜像前缀不适用）",
    zh_repo: Some("suckbus/vodka-continued-zh"),
    zh_builtin_note: None,
    update_notice: "官方仅托管于 git.gtahub.st 与 codefloe.com，gh-proxy 镜像站不适用。警告：vodkacontinued.com 是盗号木马假站，不要访问。它会自动把 MFG 换为 1.8.1，与原版 VODKA（1.7.3）或 Tequila（1.8.2）混装会冲突。",
};

const LARP_MORE_BETTER_PROFILE: LauncherProfile = LauncherProfile {
    kind: LauncherKind::LarpMoreBetter,
    id: "lmb",
    name: "LarpMoreBetter",
    exe_names: &["larp-launcher.exe"],
    launcher_exe_names: &["larp-launcher.exe"],
    profile_label: "LMB 自管运行库（Native Setup）",
    runtime_mode: RuntimeMode::SelfManaged,
    release_page_url: "https://github.com/larp-more-better/larp-more-better/releases",
    is_github_source: true,
    source_host_note: "GitHub",
    zh_repo: Some("suckbus/LarpMoreBetter-zh-CN"),
    zh_builtin_note: None,
    update_notice: "运行库由 Native Setup 自管，本工具不向其目录写入运行库 DLL。",
};

const LARP_CITY_PROFILE: LauncherProfile = LauncherProfile {
    kind: LauncherKind::LarpCity,
    id: "larpcity",
    name: "LarpCity",
    exe_names: &["larpcity-launcher.exe"],
    launcher_exe_names: &["larpcity-launcher.exe"],
    profile_label: "官方自带 DLSS/Streamline",
    runtime_mode: RuntimeMode::Bundled,
    release_page_url: "https://git.larpcity.xyz/larpcity/larp/releases",
    is_github_source: false,
    source_host_note: "官方自建 git.larpcity.xyz（非 GitHub 直连源，镜像站不适用）",
    zh_repo: Some("suckbus/larpcity-launcher-zh"),
    zh_builtin_note: None,
    update_notice: "官方包已自带 DLSS 与 Streamline，仅可选装 OptiScaler 等扩展。官方自建源不走 GitHub 镜像前缀。",
};

const DARNER_PROFILE: LauncherProfile = LauncherProfile {
    kind: LauncherKind::Darner,
    id: "darner",
    name: "Darner",
    exe_names: &["darner.exe"],
    launcher_exe_names: &["darner.exe"],
    profile_label: "仅需系统 VC++ 运行库",
    runtime_mode: RuntimeMode::SelfManaged,
    release_page_url: "",
    is_github_source: false,
    source_host_note: "未核实官方自动更新源（暂不自动检查）",
    zh_repo: None,
    zh_builtin_note: None,
    update_notice: "仅需 Windows VC++ 2015-2022 x64 运行库，无独立运行库页；官方发布页未核实，暂不提供更新跳转。",
};

const VICTORY_BOGDY_PROFILE: LauncherProfile = LauncherProfile {
    kind: LauncherKind::VictoryBogdy,
    id: "victory",
    name: "Victory Bogdy",
    exe_names: &["VIctory-Bogdy-Launcher.exe", "victory-bogdy-launcher.exe"],
    launcher_exe_names: &["VIctory-Bogdy-Launcher.exe"],
    profile_label: "启动器自动下载并校验",
    runtime_mode: RuntimeMode::SelfManaged,
    release_page_url: "https://git.victorybogdy.com/victory-bogdy/victory-bogdy/releases",
    is_github_source: false,
    source_host_note: "官方自建源已删除（上游停更）",
    zh_repo: Some("suckbus/Victory-Bogdy-zh-CN"),
    zh_builtin_note: None,
    update_notice: "Victory Bogdy 上游仓库已删除，项目已停更；CityKit 不再查询其版本，已安装版本仍可正常使用。",
};

const SUSPECT_PROFILE: LauncherProfile = LauncherProfile {
    kind: LauncherKind::Suspect,
    id: "suspect",
    name: "Suspect",
    exe_names: &["suspect-classic.exe", "suspect-native.exe"],
    launcher_exe_names: &["Suspect-Launcher.exe", "VIctory-Suspect-Launcher.exe"],
    profile_label: "双引擎自管（Classic/Native）",
    runtime_mode: RuntimeMode::SelfManaged,
    release_page_url: "https://github.com/DKSus17/Suspect/releases",
    is_github_source: true,
    source_host_note: "GitHub（镜像前缀可加速下载发布页附件，CityKit 只做提示）",
    zh_repo: None,
    zh_builtin_note: None,
    update_notice: "更新顺序：先更新启动器，再到启动器 Library → Versions 更新 Native 引擎（新启动器与旧 Native 版本绑定）。Classic 大包无需解压，放启动器旁后在 Library → Versions 点 Add local ZIP 导入。运行库由启动器 Graphics → DLSS and FSR files 页自管。",
};

/// Returns all 8 active profiles in a stable order: Vodka, Tequila, VodkaContinued,
/// LarpMoreBetter, LarpCity, Darner, VictoryBogdy, Suspect.
/// 旧版独立的 `larp` 档位已移除（`Larp` 文件夹实际是 LarpCity 的安装目录）。
/// `is_discontinued` 标记上游已删库/停更的启动器，不再做更新查询。
pub fn all_profiles() -> Vec<LauncherProfile> {
    vec![
        VODKA_PROFILE,
        TEQUILA_PROFILE,
        VODKA_CONTINUED_PROFILE,
        LARP_MORE_BETTER_PROFILE,
        LARP_CITY_PROFILE,
        DARNER_PROFILE,
        VICTORY_BOGDY_PROFILE,
        SUSPECT_PROFILE,
    ]
}

/// 上游仓库已删除或明确停更的启动器：不进行网络版本查询，界面显示「停更」。
pub fn is_discontinued(profile_id: &str) -> bool {
    matches!(profile_id.trim().to_ascii_lowercase().as_str(), "vodka" | "victory")
}

pub fn profile_by_id(id: &str) -> Option<LauncherProfile> {
    let normalized = id.trim().to_ascii_lowercase();
    let canonical = match normalized.as_str() {
        "vodka" => "vodka",
        "tequila" => "tequila",
        "vodka-continued" | "vodka_continued" | "vodkacontinued" | "continued" => {
            "vodka-continued"
        }
        "lmb" | "larp-more-better" | "larp_more_better" | "larpmorebetter" => "lmb",
        "larpcity" | "larp-city" | "larp_city" => "larpcity",
        "darner" => "darner",
        "victory" | "victory-bogdy" | "victory_bogdy" | "victorybogdy" => "victory",
        // 旧版独立的 larp 档位已合并进 LarpCity（Larp 文件夹是 LarpCity 的目录）
        "larp" => "larpcity",
        "suspect" => "suspect",
        _ => return None,
    };
    all_profiles().into_iter().find(|p| p.id == canonical)
}

/// Execution-name priority order used by `detect_profile_in_dir`.
const DETECT_ORDER: &[LauncherKind] = &[
    LauncherKind::VodkaContinued,
    LauncherKind::Tequila,
    LauncherKind::Suspect,
    LauncherKind::Vodka,
    LauncherKind::LarpMoreBetter,
    LauncherKind::LarpCity,
    LauncherKind::VictoryBogdy,
    LauncherKind::Darner,
];

/// Detects which launcher lives in `dir` by checking known executable names on disk
/// (case-insensitive file name match inside that single directory).
/// Priority if multiple markers exist: VodkaContinued > Tequila > Suspect > Vodka >
/// LarpMoreBetter > LarpCity > VictoryBogdy > Darner > Larp.
pub fn detect_profile_in_dir(dir: &Path) -> Option<LauncherProfile> {
    if !dir.is_dir() {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    let mut names: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            names.push(name.to_lowercase());
        }
    }
    let matches = |profile: &LauncherProfile| -> bool {
        profile
            .exe_names
            .iter()
            .chain(profile.launcher_exe_names.iter())
            .any(|exe| names.iter().any(|n| n == exe.to_lowercase().as_str()))
    };
    let profiles = all_profiles();
    for kind in DETECT_ORDER {
        if let Some(profile) = profiles.iter().find(|p| p.kind == *kind) {
            if matches(profile) {
                return Some(profile.clone());
            }
        }
    }
    None
}

fn non_empty_trimmed(path: PathBuf) -> Option<PathBuf> {
    let text = path.to_string_lossy();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

/// Official Suspect data dir resolution priority (never creates directories):
/// 1. env SUSPECT_HOME (non-empty, trimmed)
/// 2. env VICTORY_SUSPECT_HOME (non-empty, trimmed)
/// 3. `<local_app_data>/Suspect/home.txt` file content (trimmed non-empty text; file may not exist)
/// 4. `<local_app_data>/Suspect` default
/// `env_lookup` supplies env vars in tests (never touch process env directly in tests).
pub fn resolve_suspect_home(
    local_app_data: &Path,
    env_lookup: &dyn Fn(&str) -> Option<PathBuf>,
) -> PathBuf {
    if let Some(value) = env_lookup("SUSPECT_HOME") {
        if let Some(path) = non_empty_trimmed(value) {
            return path;
        }
    }
    if let Some(value) = env_lookup("VICTORY_SUSPECT_HOME") {
        if let Some(path) = non_empty_trimmed(value) {
            return path;
        }
    }
    let suspect_dir = local_app_data.join("Suspect");
    let home_txt = suspect_dir.join("home.txt");
    if let Ok(text) = std::fs::read_to_string(&home_txt) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    suspect_dir
}

/// Extra candidate legacy data dir for diagnostics/cleanup: `<local_app_data>/VIctorySuspect`.
pub fn suspect_legacy_home(local_app_data: &Path) -> PathBuf {
    local_app_data.join("VIctorySuspect")
}

/// Extract a JSON string value for a top-level/object string field from raw JSON text.
/// Intentionally minimal parser; returns None if key missing or value isn't a valid string.
fn extract_json_string_field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let mut search_from = 0usize;
    while let Some(rel) = json[search_from..].find(&needle) {
        let key_end = search_from + rel + needle.len();
        let bytes = json.as_bytes();
        let mut i = key_end;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b':' {
            search_from = key_end;
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'"' {
            return None;
        }
        i += 1;
        let mut out = String::new();
        let chars: Vec<char> = json[i..].chars().collect();
        let mut ci = 0usize;
        while ci < chars.len() {
            let c = chars[ci];
            match c {
                '"' => return Some(out),
                '\\' => {
                    ci += 1;
                    if ci >= chars.len() {
                        return None;
                    }
                    match chars[ci] {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{0008}'),
                        'f' => out.push('\u{000C}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            if ci + 4 >= chars.len() {
                                return None;
                            }
                            let hex: String = chars[ci + 1..ci + 5].iter().collect();
                            let code = u32::from_str_radix(&hex, 16).ok()?;
                            out.push(char::from_u32(code)?);
                            ci += 4;
                        }
                        _ => return None,
                    }
                }
                other => out.push(other),
            }
            ci += 1;
        }
        return None;
    }
    None
}

/// Suspect `<data_dir>/launcher/config.json` -> `"backups_dir"` string if present and non-empty.
/// Returns None on missing file or invalid JSON (must not panic).
pub fn suspect_backups_dir(data_dir: &Path) -> Option<PathBuf> {
    let config_path = data_dir.join("launcher").join("config.json");
    let text = std::fs::read_to_string(config_path).ok()?;
    let value = extract_json_string_field(&text, "backups_dir")?;
    if value.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let pid = std::process::id();
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let seq = COUNTER.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!(
                "ck_profiles_test_{}_{}_{}_{}",
                tag, pid, nanos, seq
            ));
            std::fs::create_dir_all(&path).expect("create temp dir");
            TempDir { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn write_file(path: PathBuf, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(path, content).expect("write file");
    }

    #[test]
    fn profiles_count_and_order() {
        let profiles = all_profiles();
        assert_eq!(profiles.len(), 8);
        let ids: Vec<&str> = profiles.iter().map(|p| p.id).collect();
        assert_eq!(
            ids,
            vec![
                "vodka",
                "tequila",
                "vodka-continued",
                "lmb",
                "larpcity",
                "darner",
                "victory",
                "suspect",
            ]
        );
        let kinds: Vec<LauncherKind> = profiles.iter().map(|p| p.kind).collect();
        assert_eq!(
            kinds,
            vec![
                LauncherKind::Vodka,
                LauncherKind::Tequila,
                LauncherKind::VodkaContinued,
                LauncherKind::LarpMoreBetter,
                LauncherKind::LarpCity,
                LauncherKind::Darner,
                LauncherKind::VictoryBogdy,
                LauncherKind::Suspect,
            ]
        );
        // 旧版独立 Larp 档位不再出现在列表中
        assert!(profiles.iter().all(|p| p.id != "larp" && p.name != "Larp"));
    }

    #[test]
    fn discontinued_flags() {
        assert!(is_discontinued("vodka"));
        assert!(is_discontinued("victory"));
        assert!(!is_discontinued("vodka-continued"));
        assert!(!is_discontinued("larpcity"));
    }

    #[test]
    fn zh_repo_mapping_exact() {
        let profiles = all_profiles();
        let expected = [
            ("vodka", Some("suckbus/vodka-zh")),
            ("tequila", None),
            ("vodka-continued", Some("suckbus/vodka-continued-zh")),
            ("lmb", Some("suckbus/LarpMoreBetter-zh-CN")),
            ("larpcity", Some("suckbus/larpcity-launcher-zh")),
            ("darner", None),
            ("victory", Some("suckbus/Victory-Bogdy-zh-CN")),
            ("suspect", None),
        ];
        for (profile, (id, repo)) in profiles.iter().zip(expected.iter()) {
            assert_eq!(profile.id, *id);
            assert_eq!(profile.zh_repo, *repo);
        }
        let some_count = profiles.iter().filter(|p| p.zh_repo.is_some()).count();
        assert_eq!(some_count, 5);
    }

    #[test]
    fn github_source_flags() {
        let continued = profile_by_id("vodka-continued").unwrap();
        assert!(!continued.is_github_source);
        let tequila = profile_by_id("tequila").unwrap();
        assert!(tequila.is_github_source);
        let vodka = profile_by_id("vodka").unwrap();
        assert!(vodka.is_github_source);
        let larpcity = profile_by_id("larpcity").unwrap();
        assert!(!larpcity.is_github_source);
        let suspect = profile_by_id("suspect").unwrap();
        assert!(suspect.is_github_source);
    }

    #[test]
    fn mfg_conflict_notices() {
        let tequila = profile_by_id("tequila").unwrap();
        assert!(tequila.update_notice.contains("1.7.3"));
        assert!(tequila.update_notice.contains("1.8.2"));
        let continued = profile_by_id("vodka-continued").unwrap();
        assert!(continued.update_notice.contains("1.7.3"));
        assert!(continued.update_notice.contains("1.8.2"));
        assert!(continued.update_notice.contains("1.8.1"));
    }

    #[test]
    fn profile_by_id_aliases() {
        assert_eq!(profile_by_id("vodka").unwrap().kind, LauncherKind::Vodka);
        assert_eq!(profile_by_id("lmb").unwrap().kind, LauncherKind::LarpMoreBetter);
        assert_eq!(
            profile_by_id("larp-more-better").unwrap().kind,
            LauncherKind::LarpMoreBetter
        );
        assert_eq!(
            profile_by_id("vodka-continued").unwrap().kind,
            LauncherKind::VodkaContinued
        );
        assert_eq!(
            profile_by_id("vodka_continued").unwrap().kind,
            LauncherKind::VodkaContinued
        );
        assert_eq!(
            profile_by_id("victorybogdy").unwrap().kind,
            LauncherKind::VictoryBogdy
        );
        assert_eq!(profile_by_id("victory").unwrap().kind, LauncherKind::VictoryBogdy);
        assert_eq!(profile_by_id("larpcity").unwrap().kind, LauncherKind::LarpCity);
        // 旧别名 larp 归一为 LarpCity
        assert_eq!(profile_by_id("larp").unwrap().id, "larpcity");
        assert_eq!(profile_by_id("suspect").unwrap().kind, LauncherKind::Suspect);
        assert!(profile_by_id("unknown").is_none());
    }

    #[test]
    fn detect_missing_dir_returns_none() {
        let tmp = TempDir::new("missing");
        let missing = tmp.path.join("does_not_exist");
        assert!(detect_profile_in_dir(&missing).is_none());
    }

    #[test]
    fn detect_case_insensitive() {
        let tmp = TempDir::new("case");
        write_file(tmp.path.join("VODKA-LAUNCHER.EXE"), "");
        let found = detect_profile_in_dir(&tmp.path).unwrap();
        assert_eq!(found.kind, LauncherKind::Vodka);

        let tmp2 = TempDir::new("case2");
        write_file(tmp2.path.join("sUsPeCt-ClAsSiC.eXe"), "");
        let found2 = detect_profile_in_dir(&tmp2.path).unwrap();
        assert_eq!(found2.kind, LauncherKind::Suspect);
    }

    #[test]
    fn detect_priority_continued_over_vodka() {
        let tmp = TempDir::new("priority");
        write_file(tmp.path.join("vodka.exe"), "");
        write_file(tmp.path.join("vodka-launcher.exe"), "");
        write_file(tmp.path.join("vodka-continued-launcher.exe"), "");
        let found = detect_profile_in_dir(&tmp.path).unwrap();
        assert_eq!(found.kind, LauncherKind::VodkaContinued);
    }

    #[test]
    fn detect_does_not_recurse_subdirs() {
        let tmp = TempDir::new("norecurse");
        write_file(tmp.path.join("nested").join("vodka.exe"), "");
        assert!(detect_profile_in_dir(&tmp.path).is_none());
    }

    #[test]
    fn resolve_home_env_suspect_takes_precedence() {
        let tmp = TempDir::new("env1");
        let env_path = tmp.path.join("env_home");
        write_file(tmp.path.join("Suspect").join("home.txt"), "C:\\from\\file\n");
        let lookup = |key: &str| -> Option<PathBuf> {
            match key {
                "SUSPECT_HOME" => Some(env_path.clone()),
                "VICTORY_SUSPECT_HOME" => Some(tmp.path.join("ignored")),
                _ => None,
            }
        };
        let result = resolve_suspect_home(&tmp.path, &lookup);
        assert_eq!(result, env_path);
    }

    #[test]
    fn resolve_home_env_victory_fallback() {
        let tmp = TempDir::new("env2");
        let env_path = tmp.path.join("victory_env");
        write_file(tmp.path.join("Suspect").join("home.txt"), "C:\\from\\file\n");
        let lookup = |key: &str| -> Option<PathBuf> {
            match key {
                "SUSPECT_HOME" => Some(PathBuf::from("   ")),
                "VICTORY_SUSPECT_HOME" => Some(env_path.clone()),
                _ => None,
            }
        };
        let result = resolve_suspect_home(&tmp.path, &lookup);
        assert_eq!(result, env_path);
    }

    #[test]
    fn resolve_home_home_txt_then_default() {
        let tmp = TempDir::new("home_txt");
        let lookup = |_key: &str| -> Option<PathBuf> { None };
        let default_dir = tmp.path.join("Suspect");
        assert_eq!(resolve_suspect_home(&tmp.path, &lookup), default_dir);

        write_file(
            tmp.path.join("Suspect").join("home.txt"),
            "  C:\\Custom\\SuspectHome  \n",
        );
        assert_eq!(
            resolve_suspect_home(&tmp.path, &lookup),
            PathBuf::from("C:\\Custom\\SuspectHome")
        );

        write_file(tmp.path.join("Suspect").join("home.txt"), "  \n\t ");
        assert_eq!(resolve_suspect_home(&tmp.path, &lookup), default_dir);
    }

    #[test]
    fn legacy_home_path() {
        let base = PathBuf::from("C:\\Users\\test\\AppData\\Local");
        assert_eq!(
            suspect_legacy_home(&base),
            base.join("VIctorySuspect")
        );
    }

    #[test]
    fn backups_dir_escaped_json_parsing() {
        let tmp = TempDir::new("backups");
        let json = "{\n  \"backups_dir\": \"C:\\\\Users\\\\test\\\\Suspect Backups\",\n  \"other\": 1\n}";
        write_file(tmp.path.join("launcher").join("config.json"), json);
        let result = suspect_backups_dir(&tmp.path).unwrap();
        assert_eq!(
            result,
            PathBuf::from("C:\\Users\\test\\Suspect Backups")
        );
    }

    #[test]
    fn backups_dir_missing_empty_invalid() {
        let tmp = TempDir::new("backups_bad");
        assert!(suspect_backups_dir(&tmp.path).is_none());

        let tmp2 = TempDir::new("backups_empty");
        write_file(
            tmp2.path.join("launcher").join("config.json"),
            r#"{"backups_dir": ""}"#,
        );
        assert!(suspect_backups_dir(&tmp2.path).is_none());

        let tmp3 = TempDir::new("backups_invalid");
        write_file(
            tmp3.path.join("launcher").join("config.json"),
            r#"{"backups_dir": "unterminated"#,
        );
        assert!(suspect_backups_dir(&tmp3.path).is_none());
    }
}
