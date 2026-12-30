//! VODKA / Vodka Continued 官方便携与共存隔离内核。
//! 规则来源（上游 tag vodka-continued-1.1.4 源码）：
//! - launcher/src-tauri/src/main.rs:1329 portable_directory(dir):
//!   `dir/launcher-config.json` 是文件 OR `dir/vodka-portable.txt` 是文件。
//! - launcher/src-tauri/src/platform/windows/paths.rs:242 base_dir:
//!   优先便携目录（启动器所在目录），否则回退 %APPDATA%\app.skuza.vodka（AppConfigDir）。
//! 所有核心函数显式传入路径，不在内部读取真实 AppData 环境变量，保证单元测试只在临时沙盒执行。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const PORTABLE_MARKER_NAME: &str = "vodka-portable.txt";
pub const TEQUILA_MARKER_NAME: &str = "tequila-portable.txt";
pub const CONFIG_FILE_NAME: &str = "launcher-config.json";
pub const WINDOW_FILE_NAME: &str = "launcher-window.json";
pub const PLAYTIME_FILE_NAME: &str = "playtime.json";
/// 自动复制 data 目录的安全上限（超过则不自动复制，防止误搬超大缓存）。cache 永远不复制。
pub const MAX_AUTO_COPY_DATA_BYTES: u64 = 512 * 1024 * 1024;

/// 与上游 portable_directory 完全一致的判定：两个文件任一存在（必须是普通文件，目录不算）。
pub fn is_portable_dir(dir: &Path) -> bool {
    dir.join(CONFIG_FILE_NAME).is_file() || dir.join(PORTABLE_MARKER_NAME).is_file()
}

pub fn is_portable_dir_kind(dir: &Path, kind: IsolationKind) -> bool {
    if kind.is_tequila() {
        ck_uninstall::is_tequila_portable_dir(dir)
    } else {
        is_portable_dir(dir)
    }
}

pub fn normalize_path_key(path: &Path) -> String {
    let s = path.to_string_lossy().replace('/', "\\");
    let s = s.trim_end_matches('\\').to_lowercase();
    if let Some(rest) = s.strip_prefix("\\\\?\\") {
        return rest.to_string();
    }
    s
}

pub fn is_inside_path(child: &Path, parent: &Path) -> bool {
    let c = normalize_path_key(child);
    let p = normalize_path_key(parent);
    if p.is_empty() || c.is_empty() {
        return false;
    }
    c == p || c.starts_with(&format!("{}\\", p))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PathsSnapshot {
    pub game_dir: String,
    pub larp_exe: String,
    pub data_dir: String,
    pub cache_dir: String,
    pub mods_dir: String,
    pub shader_replace: String,
}

pub fn read_paths_snapshot(cfg: &Path) -> Option<PathsSnapshot> {
    let bytes = std::fs::read(cfg).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let p = v.get("paths")?.as_object()?;
    let get = |k: &str| p.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    Some(PathsSnapshot {
        game_dir: get("gameDir"),
        larp_exe: get("larpExe"),
        data_dir: get("dataDir"),
        cache_dir: get("cacheDir"),
        mods_dir: get("modsDir"),
        shader_replace: get("shaderReplace"),
    })
}

#[derive(Debug, Clone)]
pub struct PortableStatus {
    pub install_dir: PathBuf,
    pub marker_exists: bool,
    pub local_config_exists: bool,
    pub portable_active: bool,
    pub appdata_config_exists: bool,
    pub effective_base: PathBuf,
    pub paths: Option<PathsSnapshot>,
    pub expected_core: PathBuf,
    pub larp_exe_exists: bool,
    /// larpExe 非空但未指向本启动器目录内（或 VC 指向的不是 vodka-continued.exe）。
    pub larp_exe_points_elsewhere: bool,
}

pub fn inspect_portable(install_dir: &Path, is_vc: bool, roaming_appdata: &Path) -> PortableStatus {
    inspect_generic(install_dir, is_vc, false, roaming_appdata)
}

pub fn inspect_tequila_portable(install_dir: &Path, roaming_appdata: &Path) -> PortableStatus {
    inspect_generic(install_dir, false, true, roaming_appdata)
}

/// Tequila 官方非便携基线目录（main.rs:1284-1295）：若 F:\UserData 目录存在则用 F:\UserData\tequila-launcher，否则 AppData\app.tequila.launcher。
pub fn tequila_default_base(roaming_appdata: &Path) -> PathBuf {
    let legacy = Path::new("F:\\UserData");
    if legacy.is_dir() {
        legacy.join("tequila-launcher")
    } else {
        roaming_appdata.join("app.tequila.launcher")
    }
}

fn inspect_generic(install_dir: &Path, is_vc: bool, is_tequila: bool, roaming_appdata: &Path) -> PortableStatus {
    let appdata_base = if is_tequila {
        tequila_default_base(roaming_appdata)
    } else {
        roaming_appdata.join("app.skuza.vodka")
    };
    let marker_name = if is_tequila { TEQUILA_MARKER_NAME } else { PORTABLE_MARKER_NAME };
    let marker_exists = install_dir.join(marker_name).is_file();
    let local_config_exists = install_dir.join(CONFIG_FILE_NAME).is_file();
    let portable_active = if is_tequila {
        ck_uninstall::is_tequila_portable_dir(install_dir)
    } else {
        is_portable_dir(install_dir)
    };
    let shared_cfg = appdata_base.join(CONFIG_FILE_NAME);
    let appdata_config_exists = shared_cfg.is_file();
    let effective_base = if portable_active {
        install_dir.to_path_buf()
    } else {
        appdata_base
    };
    let cfg_file = effective_base.join(CONFIG_FILE_NAME);
    let paths = read_paths_snapshot(&cfg_file);
    let expected_core = install_dir.join(if is_tequila {
        "tequila.exe"
    } else if is_vc {
        "vodka-continued.exe"
    } else {
        "vodka.exe"
    });
    let larp_exe_str = paths
        .as_ref()
        .map(|p| p.larp_exe.trim().to_string())
        .unwrap_or_default();
    let larp_exe_exists = if larp_exe_str.is_empty() {
        expected_core.is_file()
    } else {
        PathBuf::from(&larp_exe_str).is_file()
    };
    let larp_exe_points_elsewhere = if larp_exe_str.is_empty() {
        false
    } else {
        let lp = PathBuf::from(&larp_exe_str);
        let outside = !is_inside_path(&lp, install_dir);
        let wrong_vc_name = is_vc
            && !lp
                .file_name()
                .map(|n| n.to_string_lossy().eq_ignore_ascii_case("vodka-continued.exe"))
                .unwrap_or(false);
        outside || wrong_vc_name
    };
    PortableStatus {
        install_dir: install_dir.to_path_buf(),
        marker_exists,
        local_config_exists,
        portable_active,
        appdata_config_exists,
        effective_base,
        paths,
        expected_core,
        larp_exe_exists,
        larp_exe_points_elsewhere,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IsolationKind {
    VcIsolateEnable,
    VcIsolateRestore,
    VodkaPortableEnable,
    VodkaPortableDisable,
    TequilaPortableEnable,
    TequilaPortableDisable,
}

impl IsolationKind {
    pub fn profile_id(self) -> &'static str {
        match self {
            IsolationKind::VcIsolateEnable | IsolationKind::VcIsolateRestore => "vodka-continued",
            IsolationKind::VodkaPortableEnable | IsolationKind::VodkaPortableDisable => "vodka",
            IsolationKind::TequilaPortableEnable | IsolationKind::TequilaPortableDisable => "tequila",
        }
    }

    pub fn is_enable(self) -> bool {
        matches!(self, IsolationKind::VcIsolateEnable | IsolationKind::VodkaPortableEnable | IsolationKind::TequilaPortableEnable)
    }

    pub fn is_tequila(self) -> bool {
        matches!(self, IsolationKind::TequilaPortableEnable | IsolationKind::TequilaPortableDisable)
    }

    pub fn title(self) -> &'static str {
        match self {
            IsolationKind::VcIsolateEnable => "Vodka Continued 共存隔离（官方便携模式）",
            IsolationKind::VcIsolateRestore => "还原 Vodka Continued 隔离（关闭便携）",
            IsolationKind::VodkaPortableEnable => "开启 VODKA 便携模式",
            IsolationKind::VodkaPortableDisable => "关闭 VODKA 便携模式",
            IsolationKind::TequilaPortableEnable => "开启 Tequila 便携模式",
            IsolationKind::TequilaPortableDisable => "关闭 Tequila 便携模式",
        }
    }

    pub fn confirm_button_text(self) -> &'static str {
        match self {
            IsolationKind::VcIsolateEnable => "确认开启隔离",
            IsolationKind::VcIsolateRestore => "确认还原并移出便携配置",
            IsolationKind::VodkaPortableEnable => "确认开启便携",
            IsolationKind::VodkaPortableDisable => "确认关闭便携并移出标记",
            IsolationKind::TequilaPortableEnable => "确认开启 Tequila 便携",
            IsolationKind::TequilaPortableDisable => "确认关闭便携并移出标记",
        }
    }
}

#[derive(Debug, Clone)]
pub struct IsolationOptions {
    /// 仅 VC 隔离使用：把原 data（存档/本地设置）复制一份到 VC\data。
    pub copy_data_to_vc: bool,
    /// 仅 VC 隔离使用：true=独立 MOD 目录（VC\mods），false=共用当前 MOD 目录。
    pub independent_mods: bool,
    /// 仅 VODKA 便携开启使用：把配置里的 dataDir/cacheDir 指向 VODKA 自身目录下的 data/cache。
    pub point_cache_to_self: bool,
}

impl Default for IsolationOptions {
    fn default() -> Self {
        Self {
            copy_data_to_vc: true,
            independent_mods: true,
            point_cache_to_self: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PathDiffLine {
    pub field_label: String,
    pub old_value: String,
    pub new_value: String,
}

#[derive(Debug, Clone)]
pub struct IsolationPreview {
    pub kind: IsolationKind,
    pub target_dir: PathBuf,
    pub options: IsolationOptions,
    pub backup_parent: PathBuf,
    pub steps: Vec<String>,
    pub path_diffs: Vec<PathDiffLine>,
    pub warnings: Vec<String>,
    /// 面向排障与兼容性核对的详细说明（默认折叠展示，不干扰主流程确认）
    pub detailed_notes: Vec<String>,
    pub blockers: Vec<String>,
    pub running_processes: Vec<String>,
    pub copy_data_bytes: u64,
    pub src_data_dir: Option<PathBuf>,
    pub should_copy_data: bool,
    pub should_set_mods: Option<String>,
    /// 开启时要写入的配置 JSON 内容（执行时按磁盘最新内容重新合并生成，避免覆盖用户期间改动）。
    pub config_to_write: Option<serde_json::Value>,
    pub marker_preexisted: bool,
    pub local_config_preexisted: bool,
    pub data_preexisted: bool,
}

impl IsolationPreview {
    /// 后台计算完成前使用的占位预演：只含基本信息，界面显示加载中。
    pub fn placeholder(kind: IsolationKind, target_dir: &Path, options: IsolationOptions, backup_root: &Path) -> Self {
        Self {
            kind,
            target_dir: target_dir.to_path_buf(),
            options,
            backup_parent: backup_root.join("Isolation"),
            steps: Vec::new(),
            path_diffs: Vec::new(),
            warnings: Vec::new(),
            detailed_notes: Vec::new(),
            blockers: Vec::new(),
            running_processes: Vec::new(),
            copy_data_bytes: 0,
            src_data_dir: None,
            should_copy_data: false,
            should_set_mods: None,
            config_to_write: None,
            marker_preexisted: false,
            local_config_preexisted: false,
            data_preexisted: false,
        }
    }
}

pub const WATCHED_PROCESSES: &[&str] = &[
    "vodka.exe",
    "vodka-launcher.exe",
    "vodka-continued.exe",
    "vodka-continued-launcher.exe",
    "game_scarlett_master.exe",
];

pub const TEQUILA_WATCHED_PROCESSES: &[&str] = &[
    "tequila.exe",
    "tequila-launcher.exe",
    "game_scarlett_master.exe",
];

fn watched_for_kind(kind: IsolationKind) -> &'static [&'static str] {
    if kind.is_tequila() { TEQUILA_WATCHED_PROCESSES } else { WATCHED_PROCESSES }
}

fn detect_running_for(kind: IsolationKind, check: &dyn Fn(&str) -> bool) -> Vec<String> {
    watched_for_kind(kind)
        .iter()
        .filter(|n| check(n))
        .map(|s| s.to_string())
        .collect()
}

pub fn detect_running_processes(check: &dyn Fn(&str) -> bool) -> Vec<String> {
    WATCHED_PROCESSES
        .iter()
        .filter(|n| check(n))
        .map(|s| s.to_string())
        .collect()
}

fn parse_base_json_bytes(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice::<serde_json::Value>(bytes)
        .ok()
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}))
}

fn set_json_str(obj: &mut serde_json::Value, key: &str, val: &str) {
    if !obj.is_object() {
        *obj = serde_json::json!({});
    }
    obj[key] = serde_json::Value::String(val.to_string());
}

fn apply_paths_updates(
    root: &mut serde_json::Value,
    larp_exe: &str,
    data_dir: &Path,
    cache_dir: &Path,
    mods_override: Option<&str>,
) {
    if !root.is_object() {
        *root = serde_json::json!({});
    }
    if !root.get("paths").map(|p| p.is_object()).unwrap_or(false) {
        root["paths"] = serde_json::json!({});
    }
    if let Some(paths) = root.get_mut("paths").and_then(|p| p.as_object_mut()) {
        set_json_str_in_map(paths, "larpExe", larp_exe);
        set_json_str_in_map(paths, "dataDir", &data_dir.to_string_lossy());
        set_json_str_in_map(paths, "cacheDir", &cache_dir.to_string_lossy());
        if let Some(m) = mods_override {
            set_json_str_in_map(paths, "modsDir", m);
        }
    }
    // 若存在命名配置档 profiles（对象形式），同步修正其中嵌套 paths 指向外部核心的字段。
    if let (Some(profiles), Some(defaults)) = (
        root.get_mut("profiles").and_then(|p| p.as_object_mut()),
        Some((larp_exe, data_dir, cache_dir, mods_override)),
    ) {
        for (_, prof) in profiles.iter_mut() {
            if let Some(pmap) = prof.get_mut("paths").and_then(|p| p.as_object_mut()) {
                set_json_str_in_map(pmap, "larpExe", defaults.0);
                set_json_str_in_map(pmap, "dataDir", &defaults.1.to_string_lossy());
                set_json_str_in_map(pmap, "cacheDir", &defaults.2.to_string_lossy());
                if let Some(m) = defaults.3 {
                    set_json_str_in_map(pmap, "modsDir", m);
                }
            }
        }
    }
}

fn set_json_str_in_map(map: &mut serde_json::Map<String, serde_json::Value>, key: &str, val: &str) {
    map.insert(key.to_string(), serde_json::Value::String(val.to_string()));
}

/// 只读构建预演方案，不写任何文件。
pub fn build_isolation_preview(
    kind: IsolationKind,
    target_dir: &Path,
    roaming_appdata: &Path,
    backup_root: &Path,
    options: IsolationOptions,
    running_check: &dyn Fn(&str) -> bool,
) -> IsolationPreview {
    let mut steps = Vec::new();
    let mut warnings = Vec::new();
    let mut detailed_notes = Vec::new();
    let mut blockers = Vec::new();
    let mut path_diffs = Vec::new();

    let is_tq = kind.is_tequila();
    let appdata_name = if is_tq { "app.tequila.launcher" } else { "app.skuza.vodka" };
    let backup_parent = backup_root.join("Isolation");
    let running_processes = detect_running_for(kind, running_check);
    if !running_processes.is_empty() {
        blockers.push(format!(
            "检测到以下进程正在运行：{}。请先正常退出启动器与游戏后再执行，CityKit 不会强制结束它们。",
            running_processes.join("、")
        ));
    }
    if !target_dir.is_dir() {
        blockers.push(format!("目标安装目录不存在：{}", target_dir.display()));
    }

    let marker_path = target_dir.join(if is_tq { TEQUILA_MARKER_NAME } else { PORTABLE_MARKER_NAME });
    let local_cfg_path = target_dir.join(CONFIG_FILE_NAME);
    let marker_preexisted = marker_path.is_file();
    let local_config_preexisted = local_cfg_path.is_file();
    let data_dir_target = target_dir.join("data");
    let cache_dir_target = target_dir.join("cache");
    let data_preexisted = data_dir_target.exists();

    if kind.is_enable() {
        // 源配置优先级：程序旁已有 launcher-config.json（用户最新配置） > 当前 AppData 配置。
        let local_cfg_bytes = std::fs::read(&local_cfg_path).ok();
        let shared_cfg_path = if is_tq {
            tequila_default_base(roaming_appdata).join(CONFIG_FILE_NAME)
        } else {
            roaming_appdata.join(appdata_name).join(CONFIG_FILE_NAME)
        };
        let shared_cfg_bytes = std::fs::read(&shared_cfg_path).ok();
        let src_bytes = if let Some(b) = &local_cfg_bytes {
            b.clone()
        } else if let Some(b) = &shared_cfg_bytes {
            b.clone()
        } else {
            warnings.push("未找到现有 launcher-config.json，将生成仅含修正路径的初始配置（其余偏好由启动器首次启动时补全）。".to_string());
            b"{}".to_vec()
        };
        if (local_cfg_bytes.is_some() || shared_cfg_bytes.is_some())
            && serde_json::from_slice::<serde_json::Value>(&src_bytes).map(|v| v.is_object()).unwrap_or(false) == false
        {
            warnings.push("检测到原 launcher-config.json 内容不是合法 JSON 对象：原文件会先完整备份到备份目录，随后基于空配置重建路径字段（其余原有偏好设置需从备份找回或到设置页重设）。".to_string());
        }
        let mut config_json = parse_base_json_bytes(&src_bytes);
        let old_snap = read_paths_snapshot_bytes(&src_bytes);

        let expected_core_name = if kind == IsolationKind::VcIsolateEnable {
            "vodka-continued.exe"
        } else if is_tq {
            "tequila.exe"
        } else {
            "vodka.exe"
        };
        let expected_core = target_dir.join(expected_core_name);
        if !expected_core.is_file() {
            blockers.push(format!(
                "未在目标目录找到核心文件 {}，拒绝指向不存在的核心。",
                expected_core.display()
            ));
        }

        let new_larp_exe = if kind == IsolationKind::VcIsolateEnable {
            expected_core.to_string_lossy().to_string()
        } else {
            // VODKA 便携：若配置里 larpExe 为空或已在本目录内则保持/设为自身；若指向外部则不强行改写，只提示。
            let cur = old_snap.as_ref().map(|p| p.larp_exe.trim()).unwrap_or("");
            if cur.is_empty() {
                expected_core.to_string_lossy().to_string()
            } else {
                cur.to_string()
            }
        };

        let mut new_data_dir = data_dir_target.clone();
        let mut new_cache_dir = cache_dir_target.clone();
        if matches!(kind, IsolationKind::VodkaPortableEnable | IsolationKind::TequilaPortableEnable) && !options.point_cache_to_self {
            // 不勾选重定向 data/cache 时，保留当前配置里已有的 dataDir/cacheDir。
            if let Some(s) = &old_snap {
                if !s.data_dir.trim().is_empty() {
                    new_data_dir = PathBuf::from(&s.data_dir);
                }
                if !s.cache_dir.trim().is_empty() {
                    new_cache_dir = PathBuf::from(&s.cache_dir);
                }
            }
        }

        let mut mods_override: Option<String> = None;
        let mut should_set_mods: Option<String> = None;
        if kind == IsolationKind::VcIsolateEnable {
            if options.independent_mods {
                let m = target_dir.join("mods");
                mods_override = Some(m.to_string_lossy().to_string());
                should_set_mods = mods_override.clone();
            } else {
                should_set_mods = None;
                let cur_mods = old_snap.as_ref().map(|p| p.mods_dir.as_str()).unwrap_or("");
                warnings.push(if cur_mods.trim().is_empty() {
                    "MOD 目录未显式指定（保持默认）：两边若都往默认游戏 MOD 目录写文件，改 MOD 配置仍可能互相影响。".to_string()
                } else {
                    format!("MOD 目录保持共用（{}）：两边读取同一份 MOD，调整 MOD 开关仍会互相影响。", cur_mods)
                });
            }
        }

        apply_paths_updates(
            &mut config_json,
            &new_larp_exe,
            &new_data_dir,
            &new_cache_dir,
            mods_override.as_deref(),
        );

        let mut push_diff = |field_label: &str, old: Option<String>, new: &str| {
            let o = old.unwrap_or_default();
            if !o.eq_ignore_ascii_case(new) {
                path_diffs.push(PathDiffLine {
                    field_label: field_label.to_string(),
                    old_value: if o.is_empty() { "（未设置/默认）".to_string() } else { o },
                    new_value: new.to_string(),
                });
            }
        };
        if let Some(os) = &old_snap {
            push_diff("核心程序 (paths.larpExe)", Some(os.larp_exe.clone()), &new_larp_exe);
            push_diff("数据/存档目录 (paths.dataDir)", Some(os.data_dir.clone()), &new_data_dir.to_string_lossy());
            push_diff("缓存目录 (paths.cacheDir)", Some(os.cache_dir.clone()), &new_cache_dir.to_string_lossy());
            if let Some(m) = &mods_override {
                push_diff("MOD 目录 (paths.modsDir)", Some(os.mods_dir.clone()), m);
            }
        } else {
            path_diffs.push(PathDiffLine {
                field_label: "初始 paths".to_string(),
                old_value: "（无既有配置）".to_string(),
                new_value: format!("larpExe={}", new_larp_exe),
            });
        }

        steps.push(format!(
            "创建空标记文件：{}（官方原生支持的便携开关）",
            marker_path.display()
        ));
        if local_config_preexisted {
            steps.push(format!(
                "程序旁已存在 {}：先把该本地文件备份到备份目录，再在其最新内容基础上更新路径（保留语言/主题等未知字段）",
                local_cfg_path.display()
            ));
        } else {
            let src_desc = if shared_cfg_bytes.is_some() {
                format!("以公共 AppData 当前配置为底本（{}）复制并生成", shared_cfg_path.display())
            } else {
                "生成初始配置".to_string()
            };
            steps.push(format!(
                "在程序旁生成 {}（{}），原公共 AppData 配置文件只读不动",
                local_cfg_path.display(),
                src_desc
            ));
        }

        let mut should_copy_data = false;
        let mut src_data_dir: Option<PathBuf> = None;
        let mut copy_data_bytes = 0u64;
        if kind == IsolationKind::VcIsolateEnable {
            let old_data = old_snap
                .as_ref()
                .map(|s| s.data_dir.trim())
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| roaming_appdata.join("app.skuza.vodka").join("data"));
            src_data_dir = Some(old_data.clone());
            let old_cache = old_snap
                .as_ref()
                .map(|s| s.cache_dir.trim())
                .filter(|s| !s.is_empty())
                .map(PathBuf::from);
            let cache_sz = old_cache
                .as_deref()
                .filter(|p| p.is_dir())
                .map(ck_uninstall::dir_size_no_follow)
                .unwrap_or(0);
            warnings.push(format!(
                "缓存目录（当前约 {}）不复制，改由 VC 在新缓存目录按需重建。",
                fmt_mb(cache_sz)
            ));
            if data_preexisted {
                steps.push(format!(
                    "VC 目录下已有 data 文件夹：不覆盖不合并（避免混入旧文件），dataDir 直接指向 {}",
                    data_dir_target.display()
                ));
                if options.copy_data_to_vc {
                    warnings.push("已存在 VC\\data，本次忽略“复制 data 副本”选项，避免覆盖 VC 已有文件。".to_string());
                }
            } else if old_data.is_dir() && !same_path(&old_data, &data_dir_target) {
                copy_data_bytes = ck_uninstall::dir_size_no_follow(&old_data);
                if options.copy_data_to_vc {
                    if copy_data_bytes > MAX_AUTO_COPY_DATA_BYTES {
                        blockers.push(format!(
                            "源 data 目录体积 {} 超过 512 MB 安全上限，已阻止自动复制；请取消勾选迁移或手动处理。",
                            fmt_mb(copy_data_bytes)
                        ));
                    } else {
                        should_copy_data = true;
                        steps.push(format!(
                            "把现有数据/存档目录 {} 复制一份到 {}（约 {}，原目录不动）",
                            old_data.display(),
                            data_dir_target.display(),
                            fmt_mb(copy_data_bytes)
                        ));
                        warnings.push(
                            "dataDir 分开后，两边之后新产生的存档与本地设置互不同步（已有存档已为你复制一份副本到 VC）。"
                                .to_string(),
                        );
                    }
                } else {
                    steps.push(format!("dataDir 改为指向新的空目录 {}（按你的选择不复制原存档）", data_dir_target.display()));
                    warnings.push(format!(
                        "原 data（{}）不复制：VC 首次打开将看不到原目录里的存档，后续可通过 VC 设置页的 Folders / 存档导入功能自行导入。",
                        old_data.display()
                    ));
                }
            }
            warnings.push(
                "两个启动器仍共享 %LOCALAPPDATA%\\app.skuza.vodka\\instance 锁目录，且使用同一游戏目录：隔离是为了防止配置与核心版本互相覆盖，请不要同时打开两家启动器或同时运行游戏。"
                    .to_string(),
            );
            detailed_notes.push(
                "回滚注意：官方判定规则是“标记或本地 launcher-config.json 任一存在即为便携”。以后还原时必须同时移出这两个文件（CityKit 的「还原隔离」已自动处理，不会只删标记留配置）。"
                    .to_string(),
            );
        } else if matches!(kind, IsolationKind::VodkaPortableEnable | IsolationKind::TequilaPortableEnable) {
            let disp_name = if is_tq { "Tequila" } else { "VODKA" };
            let marker_display = if is_tq { "tequila-portable.txt" } else { "vodka-portable.txt" };
            warnings.push(format!(
                "开启后 {disp_name} 将不再读取公共 %APPDATA%\\{appdata_name} 里的配置，而在自身目录生成/读写本地配置；原 AppData 文件保持不动。"
            ));
            let default_data = if is_tq {
                tequila_default_base(roaming_appdata).join("data")
            } else {
                roaming_appdata.join(appdata_name).join("data")
            };
            let old_data = old_snap
                .as_ref()
                .map(|s| s.data_dir.trim())
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or(default_data);
            src_data_dir = Some(old_data.clone());
            if old_data.is_dir() && !same_path(&old_data, &data_dir_target) {
                copy_data_bytes = ck_uninstall::dir_size_no_follow(&old_data);
            }
            if options.point_cache_to_self {
                steps.push(format!(
                    "数据与缓存路径指向本目录（dataDir={}，cacheDir={}）",
                    new_data_dir.display(),
                    new_cache_dir.display()
                ));
                if same_path(&old_data, &data_dir_target) {
                    // 原 data 已在启动器便携目录内，无需复制
                } else if data_preexisted {
                    if options.copy_data_to_vc {
                        warnings.push(format!(
                            "{} 目录下已有 data 文件夹：不覆盖不合并，本次忽略“复制 data 副本”选项，dataDir 直接指向该目录。",
                            disp_name
                        ));
                    }
                    steps.push(format!("dataDir 直接指向已有目录 {}", data_dir_target.display()));
                } else if old_data.is_dir() {
                    if options.copy_data_to_vc {
                        if copy_data_bytes > MAX_AUTO_COPY_DATA_BYTES {
                            blockers.push(format!(
                                "源 data 目录体积 {} 超过 512 MB 安全上限，已阻止自动复制；请取消勾选复制或手动处理。",
                                fmt_mb(copy_data_bytes)
                            ));
                        } else {
                            should_copy_data = true;
                            steps.push(format!(
                                "把现有 data（存档与本地设置）{} 复制一份到 {}（约 {}，原目录不动）",
                                old_data.display(),
                                data_dir_target.display(),
                                fmt_mb(copy_data_bytes)
                            ));
                            warnings.push(
                                "data 复制完成后两边已有存档与本地设置一致、之后各自独立；原 data 目录保持不动。"
                                    .to_string(),
                            );
                        }
                    } else {
                        steps.push(format!(
                            "dataDir 改为指向新的空目录 {}（按你的选择不复制原 data）",
                            data_dir_target.display()
                        ));
                        warnings.push(format!(
                            "原 data（{}）不复制：便携模式首次打开将看不到原目录里的存档与本地设置，可稍后手动复制。",
                            old_data.display()
                        ));
                    }
                }
                warnings.push("缓存目录（cache）不复制，改由启动器在便携目录按需重建。".to_string());
            } else {
                warnings.push("未勾选重定向 data/cache：便携开关只改变配置文件读写位置；若配置里已存绝对路径（如仍指向 AppData 下的 cache），缓存/数据仍会写到该外部绝对路径。".to_string());
            }
            if is_portable_dir_kind(target_dir, kind) {
                warnings.push(format!("{disp_name} 当前已处于便携状态：本次将刷新本地配置路径并保留原文件备份。"));
            }
            if is_tq {
                detailed_notes.push(format!(
                    "更新后路径会不会失效（已对照 Tequila 1.0.0 config.rs 源码核实）：① cacheDir：启动时只有检测到路径的某一级目录名等于 app.skuza.vodka（不区分大小写）才会被 migrate_vk_cache_dir 自动改为 base 目录下的 cache（便携时即 Tequila 目录\\cache）；指向你自己的独立目录不会改。② larpExe（核心路径）：若文件名是旧名 larp.exe/vodka.exe 且同目录有 tequila.exe、或原文件已不存在、或启动器旁的 tequila.exe 构建 ID 与当前启动器一致但所保存的核心构建 ID 不同或不存在（例如新解压一份 Tequila 到新文件夹运行），启动时 follow_matching_engine 会自动把核心路径改为启动器旁的 tequila.exe——所以手动指向另一份不同版本的外部 tequila.exe 可能被改回自带核心。③ 经验推断（上游更新器细节未逐行核实）：正常启动器内更新一般只替换程序文件、不删标记与本地配置；清空文件夹重新解压会删掉旁边的标记与配置（CityKit 备份可找回）；回滚旧版本时上游二进制含配置修复逻辑，可能重写 paths。"
                ));
            } else {
                detailed_notes.push(format!(
                    "更新后路径会不会失效：启动器内正常更新只替换程序文件，一般不会删程序旁的 {marker_display} 或本地 launcher-config.json，有效绝对路径的 dataDir/cacheDir 通常持续有效（larpExe 若指向旧名 vodka.exe/larp.exe 可能被上游 migrate_core_exe 迁到同目录新名核心）。可能失效或被改写的四种情况：① 未开便携隔离时与其他实例共用 AppData 配置互相覆盖；② 回滚旧版本触发上游配置兼容重写；③ 手动清空文件夹后重新解压安装会删掉旁边的标记与本地配置（可在 CityKit 备份目录找回）；④ 首启无本地配置时环境变量 LARP_CACHE_DIR / LARP_DATA_DIR 会参与默认值推导（已有本地配置后则以 JSON 配置为准）。"
                ));
            }
            if is_tq {
                detailed_notes.push("Tequila 说明：paths 使用 dataDir/cacheDir（源码无 modsDir 字段），本操作不新增也不改写 MOD 路径字段；Tequila 的 MFG 1.8.2 等运行库清单与 VODKA 不通用，便携开关只改配置存放位置，不动运行库清单。".to_string());
            }
        }

        for env_k in ["LARP_CACHE_DIR", "LARP_DATA_DIR"] {
            if std::env::var_os(env_k).map(|v| !v.is_empty()).unwrap_or(false) {
                detailed_notes.push(format!(
                    "检测到环境变量 {env_k} 当前已设置：上游源码仅在没有本地 launcher-config.json 的首次初始化（Config::initial）时读取它作为默认 {}；生成/保留本地配置后不再覆盖 JSON 里的值（以后若删掉本地配置回到首启初始化才会再参与默认值）。",
                    if env_k == "LARP_CACHE_DIR" { "cacheDir" } else { "dataDir" }
                ));
            }
        }

        IsolationPreview {
            kind,
            target_dir: target_dir.to_path_buf(),
            options,
            backup_parent,
            steps,
            path_diffs,
            warnings,
            detailed_notes,
            blockers,
            running_processes,
            copy_data_bytes,
            src_data_dir,
            should_copy_data,
            should_set_mods,
            config_to_write: Some(config_json),
            marker_preexisted,
            local_config_preexisted,
            data_preexisted,
        }
    } else {
        // 关闭便携 / 还原隔离：必须让该启动器所有官方判定文件都不再是普通文件。
        let triggers: Vec<&str> = if is_tq {
            vec![CONFIG_FILE_NAME, "tequila-portable.txt", "vodka-portable.txt"]
        } else {
            vec![CONFIG_FILE_NAME, PORTABLE_MARKER_NAME]
        };
        if !is_portable_dir_kind(target_dir, kind) {
            warnings.push("当前目录未检测到便携状态（判定文件均不存在），无需关闭。".to_string());
        }
        for tname in &triggers {
            let tp = target_dir.join(tname);
            if tp.is_file() {
                let role = if *tname == CONFIG_FILE_NAME { "当前本地配置" } else { "便携触发标记" };
                steps.push(format!("把{}移到备份目录（不是永久删除）：{}", role, tp.display()));
            }
        }
        if is_tq {
            detailed_notes.push("官方判定规则（Tequila main.rs:1125）：tequila-portable.txt、vodka-portable.txt、launcher-config.json 三个普通文件任一存在即为便携。因此关闭便携必须把这三个里存在的文件全部移出目录（包括可能被手动放过的 vodka-portable.txt），只删 tequila-portable.txt 是无效的。".to_string());
        } else {
            detailed_notes.push("官方判定规则是“launcher-config.json 或 vodka-portable.txt 任一存在即为便携”。因此关闭/还原必须把两个文件一并移出目录，只删标记是无效的。".to_string());
        }
        warnings.push(format!(
            "关闭后启动器将恢复读取公共目录 {}\\launcher-config.json（本操作不写回该公共文件，避免新版字段影响原版旧配置）。",
            if is_tq { tequila_default_base(roaming_appdata).to_string_lossy().to_string() } else { format!("{}\\{}", roaming_appdata.display(), appdata_name) }
        ));
        if is_tq && (target_dir.join("vodka.exe").is_file() || target_dir.join("vodka-continued.exe").is_file()) {
            warnings.push("注意：该目录里同时存在 vodka.exe 或 vodka-continued.exe（与 VODKA / VC 同目录共装）。关闭 Tequila 便携按官方规则也会移走这里的 vodka-portable.txt，若 VODKA 仅靠该标记触发便携也会被一并取消（文件已备份，可找回或重新开启 VODKA 便携）。".to_string());
        }
        warnings.push(
            "目录内后续生成的 data、cache、logs、webview、launcher-window.json、playtime.json 全部原样保留不动（既不触发便携，也不丢存档）。".to_string(),
        );

        IsolationPreview {
            kind,
            target_dir: target_dir.to_path_buf(),
            options,
            backup_parent,
            steps,
            path_diffs,
            warnings,
            detailed_notes,
            blockers,
            running_processes,
            copy_data_bytes: 0,
            src_data_dir: None,
            should_copy_data: false,
            should_set_mods: None,
            config_to_write: None,
            marker_preexisted,
            local_config_preexisted,
            data_preexisted,
        }
    }
}

fn read_paths_snapshot_bytes(bytes: &[u8]) -> Option<PathsSnapshot> {
    let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let p = v.get("paths")?.as_object()?;
    let get = |k: &str| p.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    Some(PathsSnapshot {
        game_dir: get("gameDir"),
        larp_exe: get("larpExe"),
        data_dir: get("dataDir"),
        cache_dir: get("cacheDir"),
        mods_dir: get("modsDir"),
        shader_replace: get("shaderReplace"),
    })
}

fn same_path(a: &Path, b: &Path) -> bool {
    normalize_path_key(a) == normalize_path_key(b)
}

pub fn fmt_mb(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn move_file_into_backup(src: &Path, dst_dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dst_dir).map_err(|e| format!("创建备份目录失败：{e}"))?;
    let fname = src.file_name().ok_or_else(|| "无效文件名".to_string())?;
    let dst = dst_dir.join(fname);
    // 若备份目录已有同名，加序号避免覆盖。
    let dst = if dst.exists() {
        let stem = fname.to_string_lossy().to_string();
        (1..1000)
            .map(|i| dst_dir.join(format!("{}.{}", stem, i)))
            .find(|p| !p.exists())
            .ok_or_else(|| "备份同名文件过多".to_string())?
    } else {
        dst
    };
    match std::fs::rename(src, &dst) {
        Ok(()) => Ok(dst),
        Err(_) => {
            // 跨盘移动：复制 -> 逐字节内容校验（不只比长度）-> 删除源文件。
            std::fs::copy(src, &dst).map_err(|e| {
                let _ = std::fs::remove_file(&dst);
                format!("备份复制失败 {}：{e}（已清理可能不完整的副本并保留源文件）", src.display())
            })?;
            let s_bytes = std::fs::read(src);
            let d_bytes = std::fs::read(&dst);
            let byte_ok = match (s_bytes, d_bytes) { (Ok(a), Ok(b)) => a == b, _ => false };
            if !byte_ok {
                let _ = std::fs::remove_file(&dst);
                return Err(format!("备份校验失败（字节内容不一致，已清除半截副本并保留源文件）：{}", src.display()));
            }
            std::fs::remove_file(src).map_err(|e| format!("备份已复制但移出源文件失败 {}：{e}", src.display()))?;
            Ok(dst)
        }
    }
}

fn copy_file_to_backup(src: &Path, dst_dir: &Path) -> Result<PathBuf, String> {
    if !src.is_file() {
        return Err(format!("源文件不存在：{}", src.display()));
    }
    std::fs::create_dir_all(dst_dir).map_err(|e| format!("创建备份目录失败：{e}"))?;
    let fname = src.file_name().ok_or_else(|| "无效文件名".to_string())?;
    let dst = dst_dir.join(fname);
    std::fs::copy(src, &dst).map_err(|e| format!("备份 {} 失败：{e}", src.display()))?;
    Ok(dst)
}

fn write_file_atomicish(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = target.parent().ok_or_else(|| "目标无父目录".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败 {}：{e}", parent.display()))?;
    let tmp = parent.join(format!(".ck-write-{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| format!("写临时文件失败：{e}"))?;
    // 校验回读一致后再替换正式文件。
    let back = std::fs::read(&tmp).map_err(|e| format!("回读临时文件失败：{e}"))?;
    if back != bytes {
        let _ = std::fs::remove_file(&tmp);
        return Err("临时文件回读校验不一致，已取消写入".to_string());
    }
    if target.exists() {
        std::fs::copy(&tmp, target).map_err(|e| format!("更新 {} 失败：{e}", target.display()))?;
        let _ = std::fs::remove_file(&tmp);
    } else {
        match std::fs::rename(&tmp, target) {
            Ok(()) => {}
            Err(_) => {
                std::fs::copy(&tmp, target).map_err(|e| format!("写入 {} 失败：{e}", target.display()))?;
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
    Ok(())
}

fn copy_dir_no_follow_inner(src: &Path, dst: &Path, budget: &mut u64) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(src).map_err(|e| format!("读取目录失败 {}：{e}", src.display()))?;
    if ck_uninstall::is_reparse_point(src) {
        return Ok(()); // 绝不穿透目录链接
    }
    if meta.is_file() {
        let len = meta.len();
        if len > *budget {
            return Err("复制过程中超过体积上限，已中止".to_string());
        }
        *budget -= len;
        if let Some(p) = dst.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("创建目录失败：{e}"))?;
        }
        std::fs::copy(src, dst).map_err(|e| format!("复制文件失败 {}：{e}", src.display()))?;
        return Ok(());
    }
    std::fs::create_dir_all(dst).map_err(|e| format!("创建目录失败 {}：{e}", dst.display()))?;
    for entry in std::fs::read_dir(src).map_err(|e| format!("读取目录失败：{e}"))? {
        let entry = entry.map_err(|e| format!("遍历目录失败：{e}"))?;
        let child = entry.path();
        let cmeta = std::fs::symlink_metadata(&child).map_err(|e| format!("读取属性失败：{e}"))?;
        if ck_uninstall::is_reparse_point(&child) {
            continue;
        }
        copy_dir_no_follow_inner(&child, &dst.join(entry.file_name()), budget)?;
    }
    Ok(())
}

#[derive(Debug, Serialize, Deserialize)]
struct IsolationManifest {
    kind: IsolationKind,
    target_dir: PathBuf,
    created_at_hms: String,
    note: String,
}

/// 执行已确认的方案。执行前重新检查进程状态并重新读取源配置，写前先完整备份。
pub fn execute_isolation(
    preview: &IsolationPreview,
    roaming_appdata: &Path,
    running_check: &dyn Fn(&str) -> bool,
) -> Result<PathBuf, String> {
    let running = detect_running_for(preview.kind, running_check);
    if !running.is_empty() {
        return Err(format!("执行前检测到仍在运行的进程：{}，已取消，未写入任何文件。", running.join("、")));
    }
    if !preview.blockers.is_empty() && preview.kind.is_enable() {
        // 非进程类 blockers（例如磁盘上核心丢失）也阻断。
        let non_proc: Vec<String> = preview.blockers.iter().filter(|b| !b.contains("检测到以下进程")).cloned().collect();
        if !non_proc.is_empty() {
            return Err(format!("存在未解除的阻断项，未执行：{}", non_proc.join("；")));
        }
    }
    if !preview.target_dir.is_dir() {
        return Err(format!("目标目录不存在：{}", preview.target_dir.display()));
    }

    let stamp = format!("{}-{:03}", chrono_hms_compact(), chrono_millis_mod());
    let backup_dir = preview.backup_parent.join(format!(
        "{}-{}-{}",
        if preview.kind.is_enable() { "enable" } else { "disable" },
        preview.kind.profile_id(),
        stamp
    ));
    std::fs::create_dir_all(&backup_dir).map_err(|e| format!("创建备份目录失败 {}：{e}", backup_dir.display()))?;

    let is_tq = preview.kind.is_tequila();
    let appdata_name = if is_tq { "app.tequila.launcher" } else { "app.skuza.vodka" };
    let marker = preview.target_dir.join(if is_tq { TEQUILA_MARKER_NAME } else { PORTABLE_MARKER_NAME });
    let local_cfg = preview.target_dir.join(CONFIG_FILE_NAME);
    let shared_cfg = if is_tq {
        tequila_default_base(roaming_appdata).join(CONFIG_FILE_NAME)
    } else {
        roaming_appdata.join(appdata_name).join(CONFIG_FILE_NAME)
    };
    let manifest = IsolationManifest {
        kind: preview.kind,
        target_dir: preview.target_dir.clone(),
        created_at_hms: crate::models::chrono_now_hms(),
        note: "所有被移出的本地文件均保存在本目录 moved-from-target/ 中，可手动放回恢复。".to_string(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;

    if preview.kind.is_enable() {
        // 1. 备份：公共 AppData 配置留档 + VC/VODKA 本地已有同名文件备份。
        if shared_cfg.is_file() {
            copy_file_to_backup(&shared_cfg, &backup_dir.join("appdata-original"))?;
        }
        if local_cfg.is_file() {
            copy_file_to_backup(&local_cfg, &backup_dir.join("target-preexisting"))?;
        }
        // 2. 重新以执行瞬间磁盘上的最新本地/共享配置为底本合并（防覆盖用户刚保存的设置）。
        let base_bytes = std::fs::read(&local_cfg)
            .ok()
            .or_else(|| std::fs::read(&shared_cfg).ok())
            .unwrap_or_else(|| b"{}".to_vec());
        let mut json = parse_base_json_bytes(&base_bytes);

        if preview.kind == IsolationKind::VcIsolateEnable {
            let new_core = preview.target_dir.join("vodka-continued.exe");
            if !new_core.is_file() {
                return Err(format!("核心文件不存在，未写入：{}", new_core.display()));
            }
            let data_dir = preview.target_dir.join("data");
            let cache_dir = preview.target_dir.join("cache");
            // 先复制 data（在写 marker/config 之前；若复制失败，目录尚无本地 config/marker，不进入便携）。
            if preview.options.copy_data_to_vc && !data_dir.exists() {
                if let Some(src_data) = &preview.src_data_dir {
                    if src_data.is_dir() && !same_path(src_data, &data_dir) {
                        let total = ck_uninstall::dir_size_no_follow(src_data);
                        if total > MAX_AUTO_COPY_DATA_BYTES {
                            return Err(format!("源 data 体积 {} 超过安全上限，未执行复制，也未写入配置。", fmt_mb(total)));
                        }
                        let mut budget = MAX_AUTO_COPY_DATA_BYTES;
                        if let Err(e) = copy_dir_no_follow_inner(src_data, &data_dir, &mut budget) {
                            return Err(format!("复制 data 副本到 VC 失败（配置尚未写入，已中止）：{e}"));
                        }
                    }
                }
            }
            let mods_target = preview.target_dir.join("mods");
            let mods_override = if preview.options.independent_mods {
                Some(mods_target.to_string_lossy().to_string())
            } else {
                None
            };
            apply_paths_updates(
                &mut json,
                &new_core.to_string_lossy(),
                &data_dir,
                &cache_dir,
                mods_override.as_deref(),
            );
        } else {
            // VODKA 便携：核心路径为空或已指向外部时保留原值，空则补自身；data/cache 视选项指向自身。
            let old = read_paths_snapshot_bytes(&base_bytes);
            let larp_exe = old
                .as_ref()
                .map(|p| p.larp_exe.trim())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| preview.target_dir.join(if is_tq { "tequila.exe" } else { "vodka.exe" }).to_string_lossy().to_string());
            let (dd, cd) = if preview.options.point_cache_to_self {
                (preview.target_dir.join("data"), preview.target_dir.join("cache"))
            } else {
                let d = old
                    .as_ref()
                    .map(|p| p.data_dir.trim())
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| preview.target_dir.join("data"));
                let c = old
                    .as_ref()
                    .map(|p| p.cache_dir.trim())
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| preview.target_dir.join("cache"));
                (d, c)
            };
            if preview.options.point_cache_to_self && preview.options.copy_data_to_vc && preview.should_copy_data && !dd.exists() {
                if let Some(src_data) = &preview.src_data_dir {
                    if src_data.is_dir() && !same_path(src_data, &dd) {
                        let total = ck_uninstall::dir_size_no_follow(src_data);
                        if total > MAX_AUTO_COPY_DATA_BYTES {
                            return Err(format!(
                                "源 data 体积 {} 超过安全上限，未执行复制，也未写入配置。",
                                fmt_mb(total)
                            ));
                        }
                        let mut budget = MAX_AUTO_COPY_DATA_BYTES;
                        if let Err(e) = copy_dir_no_follow_inner(src_data, &dd, &mut budget) {
                            return Err(format!(
                                "复制 data 副本到便携目录失败（配置尚未写入，已中止）：{e}"
                            ));
                        }
                    }
                }
            }
            apply_paths_updates(&mut json, &larp_exe, &dd, &cd, None);
        }

        let out_bytes = serde_json::to_vec_pretty(&json).map_err(|e| format!("序列化配置失败：{e}"))?;
        if serde_json::from_slice::<serde_json::Value>(&out_bytes).is_err() {
            return Err("生成的配置未通过 JSON 校验，已中止".to_string());
        }
        if let Err(e) = write_file_atomicish(&local_cfg, &out_bytes) {
            return Err(format!("写入本地配置失败（原 AppData 未改动）：{e}"));
        }
        // 3. 创建空便携标记（官方规则：标记或配置任一存在即便携，显式建标记最明确）。
        if let Err(e) = write_file_atomicish(&marker, b"") {
            return Err(format!("配置已写入但创建便携标记失败（本地配置本身已触发便携）：{e}"));
        }
        write_file_atomicish(&backup_dir.join("manifest.json"), &manifest_bytes)?;
        Ok(backup_dir)
    } else {
        // 关闭便携/还原：先把两个便携判定文件移到备份目录（跨盘复制校验后删源），绝不硬删。
        let moved_dir = backup_dir.join("moved-from-target");
        std::fs::create_dir_all(&moved_dir).map_err(|e| format!("创建移出备份目录失败：{e}"))?;
        if local_cfg.is_file() {
            copy_file_to_backup(&local_cfg, &backup_dir.join("pre-move-copy"))?;
        }
        let move_triggers: Vec<&str> = if is_tq {
            vec![CONFIG_FILE_NAME, "tequila-portable.txt", "vodka-portable.txt"]
        } else {
            vec![CONFIG_FILE_NAME, PORTABLE_MARKER_NAME]
        };
        let mut moved_pairs: Vec<(PathBuf, PathBuf)> = Vec::new();
        for tn in move_triggers {
            let tp = preview.target_dir.join(tn);
            if tp.is_file() {
                match move_file_into_backup(&tp, &moved_dir) {
                    Ok(moved_to) => moved_pairs.push((tp, moved_to)),
                    Err(e) => {
                        // 回滚本次已移走的文件，避免目录停在“半关闭”不一致状态
                        let mut rolled_back = 0;
                        for (orig, backup_copy) in moved_pairs.iter().rev() {
                            if std::fs::rename(backup_copy, orig).is_ok() || std::fs::copy(backup_copy, orig).is_ok() {
                                let _ = std::fs::remove_file(backup_copy);
                                rolled_back += 1;
                            }
                        }
                        return Err(format!(
                            "移出便携文件中途失败：{}。已将前 {} 个已移文件中的 {} 个放回原位（其余完整保留在备份目录 {}）",
                            e, moved_pairs.len(), rolled_back, moved_dir.display()
                        ));
                    }
                }
            }
        }
        if is_portable_dir_kind(&preview.target_dir, preview.kind) {
            return Err(format!(
                "文件已移出到 {}，但目录仍检测到便携状态（请检查同名路径是否为异常文件）：{}",
                moved_dir.display(),
                preview.target_dir.display()
            ));
        }
        write_file_atomicish(&backup_dir.join("manifest.json"), &manifest_bytes)?;
        Ok(backup_dir)
    }
}

fn chrono_hms_compact() -> String {
    crate::models::chrono_now_hms().replace(':', "")
}

fn chrono_millis_mod() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() % 1000)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn unique_temp(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "ck-iso-test-{}-{}-{}",
            label,
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn make_fake_env() -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        let root = unique_temp("sandbox");
        let roaming = root.join("Roaming");
        let shared_dir = roaming.join("app.skuza.vodka");
        fs::create_dir_all(&shared_dir).unwrap();
        let vodka = root.join("Vodka");
        let vc = root.join("Vodka Continued");
        fs::create_dir_all(vodka.join("data").join("7952987A")).unwrap();
        fs::create_dir_all(vodka.join("cache")).unwrap();
        fs::create_dir_all(&vc).unwrap();
        fs::write(vodka.join("vodka.exe"), b"fake-vodka-core").unwrap();
        fs::write(vc.join("vodka-continued.exe"), b"fake-vc-core").unwrap();
        fs::write(vodka.join("data").join("7952987A").join("save1.dat"), b"SAVE-DATA-123").unwrap();
        fs::write(vodka.join("cache").join("big.bin"), vec![1u8; 4096]).unwrap();
        let cfg = serde_json::json!({
            "language": "zh-CN",
            "theme": "Dark",
            "customKeep": 12345,
            "paths": {
                "gameDir": "F:\\FakeGame",
                "larpExe": vodka.join("vodka.exe").to_string_lossy(),
                "dataDir": vodka.join("data").to_string_lossy(),
                "cacheDir": vodka.join("cache").to_string_lossy(),
                "modsDir": vodka.join("mods").to_string_lossy()
            }
        });
        fs::write(shared_dir.join("launcher-config.json"), serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();
        (root, roaming, vodka, vc)
    }

    #[test]
    fn portable_rule_accepts_marker_or_config_but_not_dirs() {
        let d = unique_temp("rule");
        assert!(!is_portable_dir(&d));
        fs::create_dir(d.join(PORTABLE_MARKER_NAME)).unwrap();
        assert!(!is_portable_dir(&d), "目录不算标记文件");
        fs::remove_dir(d.join(PORTABLE_MARKER_NAME)).unwrap();
        fs::write(d.join(PORTABLE_MARKER_NAME), b"").unwrap();
        assert!(is_portable_dir(&d), "仅 marker 即便携");
        fs::remove_file(d.join(PORTABLE_MARKER_NAME)).unwrap();
        fs::write(d.join(CONFIG_FILE_NAME), b"{}").unwrap();
        assert!(is_portable_dir(&d), "仅本地 config 即便携（上游源码关键规则）");
        fs::remove_file(d.join(CONFIG_FILE_NAME)).unwrap();
        assert!(!is_portable_dir(&d));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn vc_isolate_full_lifecycle_never_touches_vodka_or_appdata_and_rollback_is_real() {
        let (root, roaming, vodka, vc) = make_fake_env();
        let backup_root = root.join("CityKitBackups");
        let shared_cfg = roaming.join("app.skuza.vodka").join(CONFIG_FILE_NAME);
        let before_shared = fs::read(&shared_cfg).unwrap();
        let running_false = |_: &str| false;

        // 未隔离前检查：识别 larpExe 指向原版核心
        let st0 = inspect_portable(&vc, true, &roaming);
        assert!(!st0.portable_active);
        assert!(st0.larp_exe_points_elsewhere, "共享配置指向 Vodka\\vodka.exe 应被标为指向别处");

        // 开启 VC 隔离
        let opts = IsolationOptions { copy_data_to_vc: true, independent_mods: true, point_cache_to_self: true };
        let pv = build_isolation_preview(IsolationKind::VcIsolateEnable, &vc, &roaming, &backup_root, opts, &running_false);
        assert!(pv.blockers.is_empty(), "blockers: {:?}", pv.blockers);
        let bdir = execute_isolation(&pv, &roaming, &running_false).unwrap();
        assert!(bdir.join("manifest.json").is_file());

        assert!(vc.join(PORTABLE_MARKER_NAME).is_file());
        assert!(is_portable_dir(&vc));
        let vc_cfg = read_paths_snapshot(&vc.join(CONFIG_FILE_NAME)).unwrap();
        assert_eq!(PathBuf::from(&vc_cfg.larp_exe), vc.join("vodka-continued.exe"));
        assert_eq!(PathBuf::from(&vc_cfg.data_dir), vc.join("data"));
        assert_eq!(PathBuf::from(&vc_cfg.cache_dir), vc.join("cache"));
        assert_eq!(PathBuf::from(&vc_cfg.mods_dir), vc.join("mods"));
        let raw_v: serde_json::Value = serde_json::from_slice(&fs::read(vc.join(CONFIG_FILE_NAME)).unwrap()).unwrap();
        assert_eq!(raw_v["language"], "zh-CN");
        assert_eq!(raw_v["customKeep"], 12345, "未知字段必须保留");

        // data 存档已复制副本到 VC，原 VODKA data 和 AppData 原封未动
        assert_eq!(fs::read(vc.join("data").join("7952987A").join("save1.dat")).unwrap(), b"SAVE-DATA-123");
        assert_eq!(fs::read(vodka.join("data").join("7952987A").join("save1.dat")).unwrap(), b"SAVE-DATA-123");
        assert!(!vodka.join(PORTABLE_MARKER_NAME).exists());
        assert!(!vodka.join(CONFIG_FILE_NAME).exists());
        assert_eq!(fs::read(&shared_cfg).unwrap(), before_shared, "公共 AppData 原文件字节必须一字不变");

        let st1 = inspect_portable(&vc, true, &roaming);
        assert!(st1.portable_active && !st1.larp_exe_points_elsewhere);

        // 还原隔离：marker 和本地 config 都移出，VC 回到非便携，原文件全部可在备份找回
        let pv_off = build_isolation_preview(IsolationKind::VcIsolateRestore, &vc, &roaming, &backup_root, IsolationOptions::default(), &running_false);
        let off_bdir = execute_isolation(&pv_off, &roaming, &running_false).unwrap();
        assert!(!is_portable_dir(&vc), "回滚后必须真正退出便携");
        assert!(!vc.join(CONFIG_FILE_NAME).exists());
        assert!(!vc.join(PORTABLE_MARKER_NAME).exists());
        assert!(off_bdir.join("moved-from-target").join(CONFIG_FILE_NAME).is_file(), "移出的配置必须在备份中可找回");
        assert!(off_bdir.join("moved-from-target").join(PORTABLE_MARKER_NAME).is_file());
        assert!(vc.join("data").join("7952987A").join("save1.dat").is_file(), "存档目录必须原样保留不删");
        assert_eq!(fs::read(&shared_cfg).unwrap(), before_shared);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn vc_shared_mods_and_process_blocker_and_missing_core_blocker() {
        let (root, roaming, vodka, vc) = make_fake_env();
        let opts = IsolationOptions { copy_data_to_vc: false, independent_mods: false, point_cache_to_self: true };
        let pv = build_isolation_preview(IsolationKind::VcIsolateEnable, &vc, &roaming, &root.join("bk"), opts, &|_: &str| false);
        assert!(pv.blockers.is_empty());
        let _ = execute_isolation(&pv, &roaming, &|_: &str| false).unwrap();
        let snap = read_paths_snapshot(&vc.join(CONFIG_FILE_NAME)).unwrap();
        assert_eq!(PathBuf::from(&snap.mods_dir), vodka.join("mods"), "共享 MOD 时 modsDir 必须保持原值");
        assert_eq!(PathBuf::from(&snap.data_dir), vc.join("data"));
        assert!(!vc.join("data").exists(), "未勾选复制时不得自动创建带内容的 data");

        // 进程运行时阻断且不写 marker
        let vc2 = root.join("VC2");
        fs::create_dir_all(&vc2).unwrap();
        fs::write(vc2.join("vodka-continued.exe"), b"core").unwrap();
        let pv_run = build_isolation_preview(IsolationKind::VcIsolateEnable, &vc2, &roaming, &root.join("bk"), IsolationOptions::default(), &|n: &str| n == "vodka-continued.exe");
        assert!(!pv_run.blockers.is_empty());
        assert!(execute_isolation(&pv_run, &roaming, &|n: &str| n == "vodka-continued.exe").is_err());
        assert!(!vc2.join(PORTABLE_MARKER_NAME).exists());

        // 缺核心阻断
        let vc3 = root.join("VC3-no-core");
        fs::create_dir_all(&vc3).unwrap();
        let pv_nc = build_isolation_preview(IsolationKind::VcIsolateEnable, &vc3, &roaming, &root.join("bk"), IsolationOptions::default(), &|_: &str| false);
        assert!(!pv_nc.blockers.is_empty(), "缺 vodka-continued.exe 必须阻断");
        assert!(execute_isolation(&pv_nc, &roaming, &|_: &str| false).is_err());
        assert!(!vc3.join(CONFIG_FILE_NAME).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn vodka_portable_enable_and_disable_roundtrip() {
        let (root, roaming, vodka, _vc) = make_fake_env();
        let bk = root.join("bk");
        let pv = build_isolation_preview(IsolationKind::VodkaPortableEnable, &vodka, &roaming, &bk, IsolationOptions::default(), &|_: &str| false);
        assert!(pv.blockers.is_empty());
        execute_isolation(&pv, &roaming, &|_: &str| false).unwrap();
        assert!(is_portable_dir(&vodka));
        let snap = read_paths_snapshot(&vodka.join(CONFIG_FILE_NAME)).unwrap();
        assert_eq!(PathBuf::from(&snap.larp_exe), vodka.join("vodka.exe"));
        assert_eq!(PathBuf::from(&snap.cache_dir), vodka.join("cache"));

        let pv_off = build_isolation_preview(IsolationKind::VodkaPortableDisable, &vodka, &roaming, &bk, IsolationOptions::default(), &|_: &str| false);
        execute_isolation(&pv_off, &roaming, &|_: &str| false).unwrap();
        assert!(!is_portable_dir(&vodka));
        assert!(vodka.join("cache").join("big.bin").is_file(), "VODKA 缓存文件不能被删");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn existing_local_config_not_overwritten_by_stale_appdata_and_profiles_updated() {
        let (root, roaming, _vodka, vc) = make_fake_env();
        // VC 目录已有本地新配置（不同 language 与 theme），隔离时应以本地这份为底本保留
        let local_json = serde_json::json!({
            "language": "en-US",
            "localNewKey": "keep-me",
            "profiles": {
                "Profile 2": { "paths": { "larpExe": "E:\\Old\\vodka.exe", "dataDir": "D:\\d", "cacheDir": "D:\\c" } }
            },
            "paths": {
                "larpExe": vc.join("vodka-continued.exe").to_string_lossy(),
                "dataDir": "E:\\CustomData",
                "cacheDir": "E:\\CustomCache",
                "modsDir": "E:\\CustomMods"
            }
        });
        fs::write(vc.join(CONFIG_FILE_NAME), serde_json::to_vec_pretty(&local_json).unwrap()).unwrap();
        let opts = IsolationOptions { copy_data_to_vc: true, independent_mods: false, point_cache_to_self: true };
        let pv = build_isolation_preview(IsolationKind::VcIsolateEnable, &vc, &roaming, &root.join("bk"), opts, &|_: &str| false);
        execute_isolation(&pv, &roaming, &|_: &str| false).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&fs::read(vc.join(CONFIG_FILE_NAME)).unwrap()).unwrap();
        assert_eq!(v["language"], "en-US", "本地已有配置不得被旧 AppData 覆盖");
        assert_eq!(v["localNewKey"], "keep-me");
        assert_eq!(v["profiles"]["Profile 2"]["paths"]["larpExe"], vc.join("vodka-continued.exe").to_string_lossy().as_ref());
        let _ = fs::remove_dir_all(&root);
    }
}


#[cfg(test)]
mod tequila_iso_tests {
    use super::*;
    use std::fs;

    fn unique_temp(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "ck-tq-iso-{}-{}-{}",
            label,
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn tequila_portable_lifecycle_three_triggers_and_no_modsdir() {
        let root = unique_temp("tequila");
        let roaming = root.join("Roaming");
        let tq_app = roaming.join("app.tequila.launcher");
        fs::create_dir_all(tq_app.join("data")).unwrap();
        fs::create_dir_all(tq_app.join("cache")).unwrap();
        fs::write(tq_app.join("data").join("save1.dat"), b"TQ-SAVE-123").unwrap();
        let tq = root.join("Tequila");
        fs::create_dir_all(&tq).unwrap();
        fs::write(tq.join("tequila.exe"), b"fake-tequila-core").unwrap();
        let shared_cfg = tq_app.join(CONFIG_FILE_NAME);
        let cfg = serde_json::json!({
            "theme": "Dark",
            "paths": {
                "gameDir": "F:\\FakeGame",
                "larpExe": tq.join("tequila.exe").to_string_lossy(),
                "dataDir": tq_app.join("data").to_string_lossy(),
                "cacheDir": tq_app.join("cache").to_string_lossy()
            }
        });
        fs::write(&shared_cfg, serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();
        let before_shared = fs::read(&shared_cfg).unwrap();
        let backup_root = root.join("CityKitBackups");
        let rf = |_: &str| false;

        let pv = build_isolation_preview(IsolationKind::TequilaPortableEnable, &tq, &roaming, &backup_root, IsolationOptions::default(), &rf);
        assert!(pv.blockers.is_empty(), "blockers: {:?}", pv.blockers);
        assert!(pv.detailed_notes.iter().any(|w| w.contains("更新后路径会不会失效")), "详细说明必须保留更新后路径有效性提示");
        assert!(!pv.warnings.iter().any(|w| w.contains("更新后路径会不会失效")), "长技术说明应折叠到详细说明，不占主确认界面");
        execute_isolation(&pv, &roaming, &rf).unwrap();

        assert!(tq.join("tequila-portable.txt").is_file());
        assert!(ck_uninstall::is_tequila_portable_dir(&tq));
        assert!(is_portable_dir_kind(&tq, IsolationKind::TequilaPortableEnable));
        let st = inspect_tequila_portable(&tq, &roaming);
        assert!(st.portable_active && !st.larp_exe_points_elsewhere);
        assert_eq!(st.effective_base, tq);
        let raw_local: serde_json::Value = serde_json::from_slice(&fs::read(tq.join(CONFIG_FILE_NAME)).unwrap()).unwrap();
        assert_eq!(raw_local["paths"]["dataDir"], serde_json::Value::String(tq.join("data").to_string_lossy().to_string()));
        assert_eq!(raw_local["paths"]["cacheDir"], serde_json::Value::String(tq.join("cache").to_string_lossy().to_string()));
        assert!(raw_local["paths"].get("modsDir").is_none(), "Tequila 配置绝不能新增 modsDir 字段");
        assert_eq!(raw_local["theme"], "Dark");
        assert_eq!(fs::read(&shared_cfg).unwrap(), before_shared, "Tequila AppData 原配置必须一字不变");
        assert_eq!(fs::read(tq.join("data").join("save1.dat")).unwrap(), b"TQ-SAVE-123", "勾选复制时应把 AppData data 副本复制到 Tequila 便携目录");
        assert!(tq_app.join("data").join("save1.dat").is_file(), "原 AppData data 必须保留不动");

        // Stray vodka-portable.txt also triggers Tequila portable
        fs::write(tq.join("vodka-portable.txt"), b"").unwrap();
        assert!(ck_uninstall::is_tequila_portable_dir(&tq));

        let pv_off = build_isolation_preview(IsolationKind::TequilaPortableDisable, &tq, &roaming, &backup_root, IsolationOptions::default(), &rf);
        assert_eq!(pv_off.steps.len(), 3, "关闭预演应列出三个待移出的触发文件");
        let off_bdir = execute_isolation(&pv_off, &roaming, &rf).unwrap();
        assert!(!ck_uninstall::is_tequila_portable_dir(&tq), "三个触发文件任一残留都不能算关闭成功");
        for tn in ["tequila-portable.txt", "vodka-portable.txt", CONFIG_FILE_NAME] {
            assert!(!tq.join(tn).exists(), "{tn} 不应残留在 Tequila 目录");
            assert!(off_bdir.join("moved-from-target").join(tn).is_file(), "{tn} 必须在备份目录找回");
        }
        assert!(tq.join("tequila.exe").is_file(), "核心程序不受影响");
        assert_eq!(fs::read(&shared_cfg).unwrap(), before_shared);
        let _ = fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod review_fix_tests {
    use super::*;
    use std::fs;

    fn tdir(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "ck-review-{}-{}-{}",
            label, std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn fresh_config_without_existing_json_writes_real_paths_for_all_kinds() {
        let rf = |_: &str| false;
        for (kind, core) in [
            (IsolationKind::TequilaPortableEnable, "tequila.exe"),
            (IsolationKind::VodkaPortableEnable, "vodka.exe"),
            (IsolationKind::VcIsolateEnable, "vodka-continued.exe"),
        ] {
            let root = tdir("fresh");
            let roaming = root.join("RoamingEmpty");
            fs::create_dir_all(&roaming).unwrap();
            let target = root.join("L");
            fs::create_dir_all(&target).unwrap();
            fs::write(target.join(core), b"core").unwrap();
            let pv = build_isolation_preview(kind, &target, &roaming, &root.join("bk"), IsolationOptions::default(), &rf);
            assert!(pv.blockers.is_empty(), "unexpected blockers: {:?}", pv.blockers);
            execute_isolation(&pv, &roaming, &rf).unwrap();
            let raw: serde_json::Value = serde_json::from_slice(&fs::read(target.join(CONFIG_FILE_NAME)).unwrap()).unwrap();
            let paths = raw.get("paths").and_then(|p| p.as_object()).expect("无既有配置时也必须创建 paths 对象");
            assert_eq!(paths.get("larpExe").and_then(|v| v.as_str()).unwrap(), target.join(core).to_string_lossy());
            assert_eq!(paths.get("dataDir").and_then(|v| v.as_str()).unwrap(), target.join("data").to_string_lossy());
            assert_eq!(paths.get("cacheDir").and_then(|v| v.as_str()).unwrap(), target.join("cache").to_string_lossy());
            // diff 与落盘一致：larpExe 差异行出现的新值等于落盘值
            if let Some(ld) = pv.path_diffs.iter().find(|d| d.field_label.contains("larpExe")) {
                assert_eq!(ld.new_value, target.join(core).to_string_lossy());
            }
            let _ = fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn corrupted_local_json_warns_and_backs_up_before_rebuild() {
        let root = tdir("badjson");
        let roaming = root.join("Roaming");
        fs::create_dir_all(&roaming).unwrap();
        let target = root.join("Vodka");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("vodka.exe"), b"core").unwrap();
        let local_cfg = target.join(CONFIG_FILE_NAME);
        fs::write(&local_cfg, b"{ broken json !!!").unwrap();
        let pv = build_isolation_preview(IsolationKind::VodkaPortableEnable, &target, &roaming, &root.join("bk"), IsolationOptions::default(), &|_: &str| false);
        assert!(pv.warnings.iter().any(|w| w.contains("不是合法 JSON")), "必须给出损坏 JSON 警告");
        let bdir = execute_isolation(&pv, &roaming, &|_: &str| false).unwrap();
        assert_eq!(fs::read(bdir.join("target-preexisting").join(CONFIG_FILE_NAME)).unwrap(), b"{ broken json !!!");
        let rebuilt: serde_json::Value = serde_json::from_slice(&fs::read(&local_cfg).unwrap()).unwrap();
        assert!(rebuilt["paths"]["larpExe"].as_str().unwrap().ends_with("vodka.exe"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn tequila_default_base_matches_legacy_userdata_rule() {
        let base = tequila_default_base(Path::new("C:\\TestRoaming"));
        if Path::new("F:\\UserData").is_dir() {
            assert_eq!(base, PathBuf::from("F:\\UserData\\tequila-launcher"));
        } else {
            assert_eq!(base, PathBuf::from("C:\\TestRoaming\\app.tequila.launcher"));
        }
    }
}