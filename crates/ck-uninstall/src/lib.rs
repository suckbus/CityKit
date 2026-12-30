//! Read-only launcher size scanner, reparse-point safe guards and dry-run cleanup planner.
//! Public API contract — DO NOT change existing public type names, field names/types,
//! or function signatures. Adding private helpers / new extra helper fns is fine.
//!
//! SAFETY RULES (hard requirements, tested by unit tests):
//! 1. NEVER follow junctions / symbolic links / reparse points when summing sizes or planning deletions.
//! 2. `remove_junction_link_only` must REFUSE ordinary real directories and files; only remove directory
//!    reparse points (junction or dir symlink), removing ONLY the link node via std::fs::remove_dir (never
//!    remove_dir_all). Unit tests MUST create a temp junction via `cmd /c mklink /J link target` on Windows
//!    and assert target files survive after link removal. Use unique temp subdir under std::env::temp_dir().
//! 3. All other functions in this crate are READ-ONLY (no file deletion outside remove_junction_link_only).

use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct SizeBreakdown {
    pub program_bytes: u64,
    pub cache_bytes: u64,
    pub user_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ItemCategory {
    Program,
    Cache,
    UserData,
    External,
    JunctionLink,
    PointerFile,
}

#[derive(Debug, Clone, Serialize)]
pub struct CleanupItem {
    pub id: String,
    pub label: String,
    pub category: ItemCategory,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub default_checked: bool,
    /// Other launcher instance ids that also reference this path (non-empty means shared -> default_checked=false).
    pub shared_with: Vec<String>,
    /// Some(target) when path itself is a junction/symlink reparse point; size_bytes then counts link node only (0) and target is never deleted.
    pub junction_target: Option<PathBuf>,
    pub note: String,
    pub requires_uac: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CleanupPlan {
    pub instance_id: String,
    pub instance_name: String,
    pub items: Vec<CleanupItem>,
}

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const JUNCTION_NOTE: &str =
    "目录联接：绝不穿透删除目标目录，仅可移除链接节点本身（默认不勾选）";
const NVIDIA_DRIVER_NOTE: &str =
    "NVIDIA 驱动 profile \"Suspect (shader heap)\" 需在驱动面板手动清理，CityKit 不改驱动。";

#[cfg(windows)]
fn metadata_is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn metadata_is_reparse(_meta: &std::fs::Metadata) -> bool {
    false
}

/// True if `path` itself (symlink_metadata, NOT metadata) has FILE_ATTRIBUTE_REPARSE_POINT.
pub fn is_reparse_point(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => metadata_is_reparse(&meta),
        Err(_) => false,
    }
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

/// Returns resolved target path (via std::fs::read_link) if path is a junction or dir symlink.
pub fn junction_target(path: &Path) -> Option<PathBuf> {
    if !is_reparse_point(path) {
        return None;
    }
    let target = std::fs::read_link(path).ok()?;
    Some(strip_verbatim_prefix(target))
}

/// Recursive byte sum of regular files under `path` WITHOUT descending into reparse points/junctions.
/// If `path` itself is a reparse point or does not exist, returns 0.
pub fn dir_size_no_follow(path: &Path) -> u64 {
    if is_reparse_point(path) {
        return 0;
    }
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return 0,
    };
    if meta.is_dir() {
        let mut total = 0u64;
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                let child = entry.path();
                let child_meta = match std::fs::symlink_metadata(&child) {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                if metadata_is_reparse(&child_meta) {
                    // Never descend into or count junction / symlink targets.
                    continue;
                }
                if child_meta.is_dir() {
                    total = total.saturating_add(dir_size_no_follow(&child));
                } else if child_meta.is_file() {
                    total = total.saturating_add(child_meta.len());
                }
            }
        }
        total
    } else if meta.is_file() {
        meta.len()
    } else {
        0
    }
}

/// Removes ONLY a junction / directory-symlink link node via std::fs::remove_dir.
/// Refuses if path is NOT a reparse point (plain dir/file) with a clear Chinese error string.
pub fn remove_junction_link_only(path: &Path) -> Result<(), String> {
    if !is_reparse_point(path) || junction_target(path).is_none() {
        return Err("拒绝删除：目标不是目录联接（Junction/符号链接），已保护真实目录".to_string());
    }
    std::fs::remove_dir(path).map_err(|e| format!("移除目录联接失败：{}（{}）", path.display(), e))
}

/// PE FileVersion string like "0.9.2" (first 3 segments of dwFileVersionMS/dwFileVersionLS if StringFileInfo FileVersion empty).
pub fn read_pe_version(exe: &Path) -> Option<String> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
        };

        let wide_name: Vec<u16> = exe
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut handle: u32 = 0;
        let size = unsafe { GetFileVersionInfoSizeW(wide_name.as_ptr(), &mut handle) };
        if size == 0 {
            return None;
        }
        let mut buffer = vec![0u8; size as usize];
        let ok = unsafe {
            GetFileVersionInfoW(
                wide_name.as_ptr(),
                0,
                size,
                buffer.as_mut_ptr() as *mut c_void,
            )
        };
        if ok == 0 {
            return None;
        }
        let root: Vec<u16> = "\\".encode_utf16().chain(std::iter::once(0)).collect();
        let mut value_ptr: *mut c_void = std::ptr::null_mut();
        let mut value_len: u32 = 0;
        let ok = unsafe {
            VerQueryValueW(
                buffer.as_ptr() as *const c_void,
                root.as_ptr(),
                &mut value_ptr,
                &mut value_len,
            )
        };
        if ok == 0 || value_ptr.is_null() || value_len < 52 {
            return None;
        }
        // Copy raw bytes to avoid any unaligned u32 dereference.
        let bytes = unsafe { std::slice::from_raw_parts(value_ptr as *const u8, 52) };
        let mut fields = [0u32; 13];
        for (i, slot) in fields.iter_mut().enumerate() {
            let off = i * 4;
            *slot = u32::from_le_bytes([
                bytes[off],
                bytes[off + 1],
                bytes[off + 2],
                bytes[off + 3],
            ]);
        }
        // dwSignature must be VS_FFI_SIGNATURE (0xFEEF04BD).
        if fields[0] != 0xFEEF_04BD {
            return None;
        }
        let ms = fields[2];
        let ls = fields[3];
        Some(format!("{}.{}.{}", ms >> 16, ms & 0xFFFF, ls >> 16))
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        None
    }
}

// ---------------------------------------------------------------------------
// Cleanup plan helpers
// ---------------------------------------------------------------------------

fn normalize_path_key(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    let trimmed = text.trim_end_matches('\\');
    trimmed.to_lowercase()
}

fn same_or_child_path(candidate: &Path, base: &Path) -> bool {
    let c = normalize_path_key(candidate);
    let b = normalize_path_key(base);
    if c.is_empty() || b.is_empty() {
        return false;
    }
    if c == b {
        return true;
    }
    c.starts_with(&format!("{}\\", b))
}

fn stable_path_hash(path: &Path) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let key = normalize_path_key(path);
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

/// True if `ancestor` is a strict parent/grandparent path of `descendant`.
fn is_strict_ancestor(ancestor: &Path, descendant: &Path) -> bool {
    let a = normalize_path_key(ancestor);
    let d = normalize_path_key(descendant);
    if a.is_empty() || d.is_empty() || a == d {
        return false;
    }
    d.starts_with(&format!("{}\\", a))
}

fn is_protected_category(category: ItemCategory) -> bool {
    matches!(
        category,
        ItemCategory::UserData
            | ItemCategory::External
            | ItemCategory::PointerFile
            | ItemCategory::JunctionLink
    )
}

fn push_unique(items: &mut Vec<CleanupItem>, item: CleanupItem) {
    let key = normalize_path_key(&item.path);
    if let Some(existing) = items
        .iter_mut()
        .find(|existing| normalize_path_key(&existing.path) == key)
    {
        let existing_protected = is_protected_category(existing.category);
        let new_protected = is_protected_category(item.category);
        if new_protected && !existing_protected {
            // Protected classifications (UserData/External/PointerFile/JunctionLink) always win.
            *existing = item;
        } else {
            for id in item.shared_with {
                if !existing.shared_with.iter().any(|existing_id| existing_id == &id) {
                    existing.shared_with.push(id);
                }
            }
            if !existing.shared_with.is_empty() || new_protected {
                existing.default_checked = false;
            }
        }
        return;
    }
    items.push(item);
}

fn is_portable_config_json_name(lower: &str) -> bool {
    lower == "launcher-config.json"
        || (lower.starts_with("launcher-config.json.bak"))
}

/// Tequila 官方根目录便携触发文件集合（上游 main.rs:1125 portable_directory）：
/// 三者任一普通文件存在即视为便携（目录不算、.bak 不算）。
pub const TEQUILA_PORTABLE_TRIGGERS: [&str; 3] = ["tequila-portable.txt", "vodka-portable.txt", "launcher-config.json"];

pub fn is_tequila_portable_dir(dir: &Path) -> bool {
    TEQUILA_PORTABLE_TRIGGERS.iter().any(|n| dir.join(n).is_file())
}

fn local_portable_is_active(install_dir: &Path) -> bool {
    install_dir.join("launcher-config.json").is_file()
        || install_dir.join("vodka-portable.txt").is_file()
}

fn classify_entry_name(name: &str) -> (ItemCategory, bool, &'static str, &'static str) {
    let lower = name.to_lowercase();
    // 便携模式落在程序目录里的配置/状态/标记/WebView 缓存，按语义分类，绝不当作普通 Program 默认勾选删除。
    if is_portable_config_json_name(&lower) {
        return (
            ItemCategory::UserData,
            false,
            "portable-config",
            "便携模式启动器配置（launcher-config.json）：含语言/主题/路径与配置档，默认保留不自动勾选；勾选时会联动便携标记",
        );
    }
    if lower == "launcher-window.json" || lower == "playtime.json" {
        return (
            ItemCategory::UserData,
            false,
            "portable-state",
            "便携模式窗口状态或游戏时长记录，默认保留不自动勾选",
        );
    }
    if lower == "vodka-portable.txt" || lower == "tequila-portable.txt" {
        return (
            ItemCategory::PointerFile,
            false,
            "portable-marker",
            "官方便携标记文件：注意只要同目录 launcher-config.json 仍在，仅删标记仍会保持便携；默认保留",
        );
    }
    if lower == "webview" || lower == "webview-recovery" {
        return (
            ItemCategory::Cache,
            true,
            "webview-cache",
            "便携模式 WebView2 浏览器缓存目录（webview），可清理并自动重建（默认勾选）",
        );
    }
    let user_data_like = matches!(
        lower.as_str(),
        "data" | "saves" | "save" | "userdata" | "logs" | "config" | "profiles"
    ) || ["backup", "mods", "scripts", "settings", "packs"]
        .iter()
        .any(|keyword| lower.contains(keyword))
        || lower == "options.ini"
        || lower.ends_with(".toml")
        || lower.contains(".toml.")
        || lower.starts_with("user");
    let mod_loader_like = matches!(
        lower.as_str(),
        "xinput1_4.dll" | "dxgi.dll" | "version.dll" | "winmm.dll" | "dinput8.dll"
            | "uninstall-menyoo.cmd" | "update-menyoo.cmd" | "install-menyoo.cmd" | "menyoostuff"
    );
    if mod_loader_like {
        (
            ItemCategory::UserData,
            false,
            "mod-loader",
            "修改器加载器入口或 MOD 管理脚本，默认保留避免误伤修改器/ReShade/OptiScaler（确认不需要可手动勾选）",
        )
    } else if user_data_like {
        (
            ItemCategory::UserData,
            false,
            "userdata",
            "用户数据/存档/配置/备份/mods，默认保留，勾选才会清理",
        )
    } else if lower.contains("cache") {
        (
            ItemCategory::Cache,
            true,
            "cache",
            "缓存文件，可安全清理并自动重建（默认勾选）",
        )
    } else {
        (
            ItemCategory::Program,
            true,
            "program",
            "程序文件，可重新安装/下载恢复（默认勾选）",
        )
    }
}

fn push_junction_link(
    items: &mut Vec<CleanupItem>,
    id: &str,
    label: &str,
    path: &Path,
    note: &str,
) {
    if std::fs::symlink_metadata(path).is_err() || !is_reparse_point(path) {
        return;
    }
    push_unique(
        items,
        CleanupItem {
            id: id.to_string(),
            label: label.to_string(),
            category: ItemCategory::JunctionLink,
            path: path.to_path_buf(),
            size_bytes: 0,
            default_checked: false,
            shared_with: Vec::new(),
            junction_target: junction_target(path),
            note: note.to_string(),
            requires_uac: false,
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn push_existing_full(
    items: &mut Vec<CleanupItem>,
    id: &str,
    label: &str,
    category: ItemCategory,
    path: &Path,
    default_checked: bool,
    shared_with: Vec<String>,
    note: &str,
) {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return,
    };
    if metadata_is_reparse(&meta) && category != ItemCategory::PointerFile {
        // Never plan deletion through a junction/symlink: represent link node only.
        push_junction_link(items, id, label, path, JUNCTION_NOTE);
        return;
    }
    let size_bytes = if category == ItemCategory::PointerFile || !meta.is_dir() {
        meta.len()
    } else {
        dir_size_no_follow(path)
    };
    let effective_checked = if shared_with.is_empty() {
        default_checked
    } else {
        false
    };
    push_unique(
        items,
        CleanupItem {
            id: id.to_string(),
            label: label.to_string(),
            category,
            path: path.to_path_buf(),
            size_bytes,
            default_checked: effective_checked,
            shared_with,
            junction_target: None,
            note: note.to_string(),
            requires_uac: false,
        },
    );
}

fn push_existing(
    items: &mut Vec<CleanupItem>,
    id: &str,
    label: &str,
    category: ItemCategory,
    path: &Path,
    default_checked: bool,
    note: &str,
) {
    push_existing_full(
        items,
        id,
        label,
        category,
        path,
        default_checked,
        Vec::new(),
        note,
    );
}

fn shared_instance_ids_for(
    path: &Path,
    self_id: &str,
    all_install_dirs: &[(String, PathBuf)],
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (id, dir) in all_install_dirs {
        if id.eq_ignore_ascii_case(self_id) {
            continue;
        }
        if same_or_child_path(path, dir) && !out.iter().any(|existing| existing == id) {
            out.push(id.clone());
        }
    }
    out
}

fn is_larp_family_id(id: &str) -> bool {
    matches!(
        id.trim().to_ascii_lowercase().as_str(),
        "lmb" | "larp" | "larpcity"
    )
}

fn larp_family_shared_ids(self_id: &str, all_install_dirs: &[(String, PathBuf)]) -> Vec<String> {
    let self_lower = self_id.trim().to_ascii_lowercase();
    let mut family: Vec<String> = Vec::new();
    for (id, _dir) in all_install_dirs {
        if is_larp_family_id(id) && !family.iter().any(|existing| existing == id) {
            family.push(id.clone());
        }
    }
    if family.len() > 1 {
        family
            .into_iter()
            .filter(|id| !id.eq_ignore_ascii_case(&self_lower))
            .collect()
    } else {
        Vec::new()
    }
}

fn apply_generic_shared(
    items: &mut [CleanupItem],
    self_id: &str,
    all_install_dirs: &[(String, PathBuf)],
) {
    for item in items.iter_mut() {
        if item.category == ItemCategory::JunctionLink {
            continue;
        }
        let shared = shared_instance_ids_for(&item.path, self_id, all_install_dirs);
        if !shared.is_empty() {
            for id in shared {
                if !item.shared_with.iter().any(|existing| existing == &id) {
                    item.shared_with.push(id);
                }
            }
            item.default_checked = false;
        }
    }
}

fn env_dir(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn add_larp_shared_cache(
    items: &mut Vec<CleanupItem>,
    self_id: &str,
    local_app_data: &Path,
    all_install_dirs: &[(String, PathBuf)],
) {
    let cache = local_app_data.join("larp").join("cache");
    let shared = larp_family_shared_ids(self_id, all_install_dirs);
    push_existing_full(
        items,
        "larp-cache",
        "Larp 家族共享缓存（%LOCALAPPDATA%\\larp\\cache）",
        ItemCategory::Cache,
        &cache,
        true,
        shared,
        "Larp 家族共享缓存（cache），多个 Larp 系启动器共用；data/saves 等存档数据默认保留，不随缓存清理",
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathRelation {
    None,
    Exact,
    /// `path` strictly contains at least one already-listed item.
    AncestorOfExisting,
    /// `path` is strictly inside at least one already-listed item.
    DescendantOfExisting,
}

fn relation_to_items(items: &[CleanupItem], path: &Path) -> PathRelation {
    let key = normalize_path_key(path);
    if items
        .iter()
        .any(|item| normalize_path_key(&item.path) == key)
    {
        return PathRelation::Exact;
    }
    if items
        .iter()
        .any(|item| is_strict_ancestor(path, &item.path))
    {
        return PathRelation::AncestorOfExisting;
    }
    if items
        .iter()
        .any(|item| is_strict_ancestor(&item.path, path))
    {
        return PathRelation::DescendantOfExisting;
    }
    PathRelation::None
}

fn scan_install_entries_no_overlap(items: &mut Vec<CleanupItem>, dir: &Path, depth: usize) {
    if depth > 32 {
        return;
    }
    let dir_meta = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(_) => return,
    };
    if metadata_is_reparse(&dir_meta) || !dir_meta.is_dir() {
        return;
    }
    let mut children: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            children.push(entry.path());
        }
    }
    children.sort_by_key(|p| {
        p.file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });
    for child in children {
        let meta = match std::fs::symlink_metadata(&child) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let name = child
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        match relation_to_items(items, &child) {
            PathRelation::Exact | PathRelation::DescendantOfExisting => continue,
            PathRelation::AncestorOfExisting => {
                // Protected/global item exists underneath this container: never list the
                // container as one whole deletable item. Expand into its direct children
                // instead, skipping anything already covered.
                if !metadata_is_reparse(&meta) && meta.is_dir() {
                    scan_install_entries_no_overlap(items, &child, depth + 1);
                }
                continue;
            }
            PathRelation::None => {}
        }
        let hash = stable_path_hash(&child);
        if metadata_is_reparse(&meta) {
            push_junction_link(
                items,
                &format!("inst-link-{:016x}", hash),
                &name,
                &child,
                JUNCTION_NOTE,
            );
            continue;
        }
        let (category, default_checked, kind_tag, note) = classify_entry_name(&name);
        let size_bytes = if meta.is_dir() {
            dir_size_no_follow(&child)
        } else {
            meta.len()
        };
        push_unique(
            items,
            CleanupItem {
                id: format!("inst-{}-{:016x}", kind_tag, hash),
                label: name,
                category,
                path: child.clone(),
                size_bytes,
                default_checked,
                shared_with: Vec::new(),
                junction_target: None,
                note: note.to_string(),
                requires_uac: false,
            },
        );
    }
}

/// Guarantees no item path is an ancestor/descendant of another item path:
/// protected parents (UserData/External/PointerFile/JunctionLink) absorb nested children,
/// while generic container items are dropped in favor of their granular children.
fn enforce_no_overlap(items: &mut Vec<CleanupItem>) {
    loop {
        let mut remove_idx: Option<usize> = None;
        'search: for i in 0..items.len() {
            for j in 0..items.len() {
                if i == j {
                    continue;
                }
                if is_strict_ancestor(&items[i].path, &items[j].path) {
                    if is_protected_category(items[i].category) {
                        remove_idx = Some(j);
                    } else {
                        remove_idx = Some(i);
                    }
                    break 'search;
                }
            }
        }
        match remove_idx {
            Some(idx) => {
                items.remove(idx);
            }
            None => break,
        }
    }
}

fn build_cleanup_plan_internal(
    instance_id: &str,
    instance_name: &str,
    install_dir: &Path,
    all_install_dirs: &[(String, PathBuf)],
    appdata: Option<&Path>,
    local_app_data: Option<&Path>,
    env_lookup: &dyn Fn(&str) -> Option<PathBuf>,
) -> CleanupPlan {
    let id_lower = instance_id.trim().to_ascii_lowercase();
    let mut items: Vec<CleanupItem> = Vec::new();

    // ---- 1. Instance-specific global / protected / shared locations FIRST ----
    // Protected items (UserData/External/PointerFile/JunctionLink) must be registered
    // before generic install_dir scanning so exact-path collisions (e.g. Suspect backup)
    // and ancestor containers can never override them with default_checked=true.
    match id_lower.as_str() {
        "vodka" | "vodka-continued" => {
            let self_portable = local_portable_is_active(install_dir);
            let family_ids = |dirs: &[(String, PathBuf)]| -> Vec<String> {
                dirs.iter()
                    .filter(|(id, _)| matches!(id.trim().to_ascii_lowercase().as_str(), "vodka" | "vodka-continued"))
                    .map(|(id, _)| id.clone())
                    .collect()
            };
            let other_family = family_ids(all_install_dirs)
                .into_iter()
                .filter(|id| !id.eq_ignore_ascii_case(&id_lower))
                .collect::<Vec<_>>();
            // 其他仍处于非便携状态的同族实例仍在使用公共 AppData。
            let other_using_appdata: Vec<String> = all_install_dirs
                .iter()
                .filter(|(id, d)| {
                    let l = id.trim().to_ascii_lowercase();
                    matches!(l.as_str(), "vodka" | "vodka-continued")
                        && !id.eq_ignore_ascii_case(&id_lower)
                        && !local_portable_is_active(d)
                })
                .map(|(id, _)| id.clone())
                .collect();
            let roaming_shared: Vec<String> = if self_portable {
                other_family.clone()
            } else {
                other_using_appdata.clone()
            };
            if let Some(roaming) = appdata {
                let path = roaming.join("app.skuza.vodka");
                let note = if self_portable {
                    "当前实例已开启便携模式（读写程序目录），不再使用此公共 AppData；但它仍可能被其他非便携 VODKA/VC 使用，已默认保护".to_string()
                } else if !other_using_appdata.is_empty() {
                    format!("当前实例使用此公共配置目录，并与 {} 共用（launcher-config.json 等互相覆盖来源）；卸载一方不建议清理", other_using_appdata.join(", "))
                } else {
                    "VODKA 设置与缓存目录（Roaming app.skuza.vodka），当前实例非便携状态下使用；默认保留不清理".to_string()
                };
                push_existing_full(
                    &mut items,
                    "vodka-roaming",
                    "VODKA 系公共配置目录（Roaming app.skuza.vodka）",
                    ItemCategory::UserData,
                    &path,
                    false,
                    roaming_shared,
                    &note,
                );
            }
            if let Some(local) = local_app_data {
                let path = local.join("app.skuza.vodka");
                let shared_local = if self_portable { Vec::new() } else { other_family.clone() };
                push_existing_full(
                    &mut items,
                    "vodka-local",
                    "VODKA 本地实例/锁数据目录（Local app.skuza.vodka）",
                    ItemCategory::UserData,
                    &path,
                    false,
                    shared_local,
                    "含共享 instance 锁目录与本地运行状态（%LOCALAPPDATA%\\app.skuza.vodka），默认保留不清理",
                );
            }
        }
        "tequila" => {
            if let Some(roaming) = appdata {
                let path = roaming.join("app.tequila.launcher");
                let tp_active = is_tequila_portable_dir(install_dir);
                let tq_note = if tp_active {
                    "Tequila 当前已开启根目录便携（配置主要读写程序旁目录）；此 AppData 目录为遗留副本，默认保留不清理"
                } else {
                    "Tequila 当前配置与缓存读写此 AppData 目录，默认保留不清理"
                };
                push_existing(
                    &mut items,
                    "tequila-roaming",
                    "Tequila 配置与缓存目录（Roaming app.tequila.launcher）",
                    ItemCategory::UserData,
                    &path,
                    false,
                    tq_note,
                );
            }
        }
        "darner" => {
            if let Some(local) = local_app_data {
                let base = local.join("darner");
                let victory_j = local.join("victory");
                let darner_note = if is_reparse_point(&victory_j)
                    && junction_target(&victory_j)
                        .map(|t| normalize_path_key(&t) == normalize_path_key(&base))
                        .unwrap_or(false)
                {
                    "Darner cache-next 缓存（注意：%LOCALAPPDATA%\\victory 是指向 darner 的 Junction，两者实为同一份数据，清理会同时影响经 victory 路径访问它的程序；默认勾选）"
                } else {
                    "Darner cache-next 缓存，可安全清理（默认勾选）"
                };
                push_existing(
                    &mut items,
                    "darner-cache-next",
                    "Darner 缓存（darner\\cache-next）",
                    ItemCategory::Cache,
                    &base.join("cache-next"),
                    true,
                    darner_note,
                );
                push_existing(
                    &mut items,
                    "darner-nvidia-sdk",
                    "Darner NVIDIA SDK（darner\\nvidia-sdk）",
                    ItemCategory::Cache,
                    &base.join("nvidia-sdk"),
                    true,
                    "Darner nvidia-sdk 缓存，可安全清理（默认勾选）",
                );
                push_existing(
                    &mut items,
                    "darner-data",
                    "Darner 用户数据（darner\\data）",
                    ItemCategory::UserData,
                    &base.join("data"),
                    false,
                    "Darner 用户数据，默认保留",
                );
                push_existing(
                    &mut items,
                    "darner-logs",
                    "Darner 日志（darner\\logs）",
                    ItemCategory::UserData,
                    &base.join("logs"),
                    false,
                    "Darner 日志，默认保留",
                );
                let victory_link = local.join("victory");
                push_junction_link(
                    &mut items,
                    "darner-victory-link",
                    "Victory 关联目录联接（%LOCALAPPDATA%\\victory）",
                    &victory_link,
                    "常见 Darner 关联目录联接：仅可移除链接节点本身，绝不穿透删除目标目录",
                );
            }
        }
        "victory" => {
            if let Some(local) = local_app_data {
                let link = local.join("VIctoryBogdy");
                push_junction_link(
                    &mut items,
                    "victory-bogdy-link",
                    "VIctoryBogdy 目录联接（%LOCALAPPDATA%\\VIctoryBogdy）",
                    &link,
                    "用户自建目录联接（常见指向 E 盘）：仅可移除链接节点本身，绝不穿透删除指向盘的数据",
                );
                let nvidia_dir = local.join("VIctoryBogdy-NVIDIA");
                if is_reparse_point(&nvidia_dir) {
                    push_junction_link(
                        &mut items,
                        "victory-nvidia",
                        "Victory Bogdy NVIDIA 目录联接（Junction，VIctoryBogdy-NVIDIA）",
                        &nvidia_dir,
                        JUNCTION_NOTE,
                    );
                } else {
                    push_existing(
                        &mut items,
                        "victory-nvidia",
                        "Victory Bogdy NVIDIA 数据（VIctoryBogdy-NVIDIA）",
                        ItemCategory::UserData,
                        &nvidia_dir,
                        false,
                        "Victory Bogdy 的 NVIDIA 相关用户数据，默认保留",
                    );
                }
                let ebwebview = local
                    .join("com.bybogdy.victory.launcher")
                    .join("EBWebView");
                push_existing(
                    &mut items,
                    "victory-ebwebview",
                    "Victory Bogdy 启动器 WebView2 缓存",
                    ItemCategory::Cache,
                    &ebwebview,
                    true,
                    "Edge WebView2 缓存，可安全清理并自动重建（默认勾选）",
                );
            }
        }
        "lmb" => {
            if let Some(local) = local_app_data {
                let launcher_dir = local.join("LarpLauncher");
                push_existing(
                    &mut items,
                    "lmb-larplauncher",
                    "LarpLauncher 数据目录（%LOCALAPPDATA%\\LarpLauncher）",
                    ItemCategory::UserData,
                    &launcher_dir,
                    false,
                    "LarpLauncher 用户数据/配置，默认保留",
                );
                add_larp_shared_cache(&mut items, &id_lower, local, all_install_dirs);
            }
        }
        "larpcity" => {
            if let Some(local) = local_app_data {
                let launcher_dir = local.join("LarpCity Launcher");
                push_existing(
                    &mut items,
                    "larpcity-launcher",
                    "LarpCity Launcher 数据目录（%LOCALAPPDATA%\\LarpCity Launcher）",
                    ItemCategory::UserData,
                    &launcher_dir,
                    false,
                    "LarpCity Launcher 用户数据/配置，默认保留",
                );
                add_larp_shared_cache(&mut items, &id_lower, local, all_install_dirs);
            }
        }
        "larp" => {
            if let Some(local) = local_app_data {
                add_larp_shared_cache(&mut items, &id_lower, local, all_install_dirs);
            }
        }
        "suspect" => {
            if let Some(local) = local_app_data {
                let resolved = ck_profiles::resolve_suspect_home(local, env_lookup);
                let data_dir = if resolved.as_os_str().is_empty() {
                    local.join("Suspect")
                } else {
                    resolved
                };
                if is_reparse_point(&data_dir) {
                    // Safety: data_dir itself is a junction/symlink; never descend through it.
                    push_junction_link(
                        &mut items,
                        "suspect-data",
                        "Suspect 存档与设置数据",
                        &data_dir,
                        JUNCTION_NOTE,
                    );
                } else {
                    let data_dir_exists = std::fs::symlink_metadata(&data_dir)
                        .map(|m| m.is_dir())
                        .unwrap_or(false);
                    if data_dir_exists {
                        push_existing(
                            &mut items,
                            "suspect-versions",
                            "Suspect 引擎版本（versions）",
                            ItemCategory::Program,
                            &data_dir.join("versions"),
                            true,
                            "引擎版本可从启动器 Library → Versions 重新安装/导入（默认勾选）",
                        );
                        push_existing(
                            &mut items,
                            "suspect-native",
                            "Suspect Native 引擎（native）",
                            ItemCategory::Program,
                            &data_dir.join("native"),
                            true,
                            "Native 引擎可从启动器 Library → Versions 重新下载（默认勾选）",
                        );
                        push_existing(
                            &mut items,
                            "suspect-downloads",
                            "Suspect 下载缓存（downloads）",
                            ItemCategory::Cache,
                            &data_dir.join("downloads"),
                            true,
                            "下载缓存可重新获取（默认勾选）",
                        );
                        push_existing(
                            &mut items,
                            "suspect-logs",
                            "Suspect 日志（logs）",
                            ItemCategory::Cache,
                            &data_dir.join("logs"),
                            true,
                            "日志文件可安全清理（默认勾选）",
                        );
                        push_existing(
                            &mut items,
                            "suspect-launcher",
                            "Suspect 启动器配置与备份记录（launcher）",
                            ItemCategory::UserData,
                            &data_dir.join("launcher"),
                            false,
                            "启动器配置/存档备份记录（含 config.json、锁文件），默认保留",
                        );
                    }
                    let data_sub = data_dir.join("data");
                    let data_item_path = if std::fs::symlink_metadata(&data_sub).is_ok() {
                        Some(data_sub)
                    } else if data_dir_exists {
                        Some(data_dir.clone())
                    } else {
                        None
                    };
                    if let Some(path) = data_item_path {
                        push_existing(
                            &mut items,
                            "suspect-data",
                            "Suspect 存档与设置数据",
                            ItemCategory::UserData,
                            &path,
                            false,
                            &format!(
                                "含游戏存档，默认保留；删除前建议先备份。{}",
                                NVIDIA_DRIVER_NOTE
                            ),
                        );
                    }
                    if let Some(backups) = ck_profiles::suspect_backups_dir(&data_dir) {
                        if !backups.as_os_str().is_empty() {
                            push_existing(
                                &mut items,
                                "suspect-backups",
                                "Suspect 外部存档备份目录（backups_dir）",
                                ItemCategory::External,
                                &backups,
                                false,
                                "launcher/config.json 中的外部存档备份目录（backups_dir），卸载默认保留不动",
                            );
                        }
                    }
                }

                let ebwebview = local
                    .join("com.suspect.victory.launcher")
                    .join("EBWebView");
                push_existing(
                    &mut items,
                    "suspect-ebwebview",
                    "Suspect 启动器 WebView2 缓存",
                    ItemCategory::Cache,
                    &ebwebview,
                    true,
                    "Edge WebView2 缓存，可安全清理并自动重建（默认勾选）",
                );

                let home_txt = local.join("Suspect").join("home.txt");
                if let Ok(meta) = std::fs::symlink_metadata(&home_txt) {
                    push_unique(
                        &mut items,
                        CleanupItem {
                            id: "suspect-home-txt".to_string(),
                            label: "Suspect 数据目录指针文件（home.txt）".to_string(),
                            category: ItemCategory::PointerFile,
                            path: home_txt,
                            size_bytes: meta.len(),
                            default_checked: false,
                            shared_with: Vec::new(),
                            junction_target: None,
                            note: "数据目录指针文件：删除仅恢复默认路径不删数据；勾选删除数据目录时可一并清理"
                                .to_string(),
                            requires_uac: false,
                        },
                    );
                }

                // Make sure the manual-only NVIDIA driver hint is always surfaced when we have items.
                if !items.iter().any(|item| item.note.contains("NVIDIA")) {
                    if let Some(first) = items.first_mut() {
                        if !first.note.is_empty() {
                            first.note.push('；');
                        }
                        first.note.push_str(NVIDIA_DRIVER_NOTE);
                    }
                }
            }
        }
        _ => {}
    }

    // ---- 2. Direct entries inside install_dir (never follow reparse points) ----
    // Runs AFTER protected/global items. Entries equal to, inside, or containing an
    // already-listed protected item are skipped or expanded, never merged wholesale.
    let install_meta = std::fs::symlink_metadata(install_dir).ok();
    let install_is_dir = install_meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
    let install_is_link = install_meta
        .as_ref()
        .map(metadata_is_reparse)
        .unwrap_or(false);
    if install_is_dir && !install_is_link {
        scan_install_entries_no_overlap(&mut items, install_dir, 0);
    }

    // ---- 3. Guarantee zero ancestor/descendant overlap & protected-child safety ----
    enforce_no_overlap(&mut items);

    // ---- 4. Generic shared-directory detection for every remaining item ----
    apply_generic_shared(&mut items, &id_lower, all_install_dirs);

    CleanupPlan {
        instance_id: instance_id.to_string(),
        instance_name: instance_name.to_string(),
        items,
    }
}

/// Category classification inside an install dir for a directory entry name (case-insensitive):
/// cache: name contains "cache" (and "backups" is NOT cache), shader/cache-like;
/// user data: data / saves / userdata / logs / config;
/// otherwise Program.
/// Build cleanup plan for an instance rooted at `install_dir` (may or may not currently exist; items only
/// include existing paths, except pointer files whose content points elsewhere still listed if file exists).
/// Rules:
/// - Program/cache/user data items inside install_dir get classified with dir_size_no_follow; junction entries
///   inside install_dir become separate ItemCategory::JunctionLink entries (default_checked=false, size_bytes=0,
///   junction_target=Some(target)) — never merge them into ordinary dirs!
/// - Shared cache across launchers: e.g. `<LOCALAPPDATA>/larp` (cache subfolder etc.) when multiple Larp-family
///   install dirs appear in `all_install_dirs` (ids of matching entries) — mark `shared_with` and default_checked=false.
/// - VODKA and Tequila also have Roaming config dirs (`app.skuza.vodka`, `app.tequila.launcher` in APPDATA) and
///   Local webview dirs if known; include them as UserData items if they exist on this machine, marked with clear labels.
/// - Suspect special handling:
///   - `data_dir` is resolved via `ck_profiles::resolve_suspect_home` (default from std::env::var_os("LOCALAPPDATA"))
///   - include data subdirs (versions, native, data, launcher, downloads, logs) classified; `launcher` contains saves
///     backups — mark user data default_checked=false with note explaining saves/lock files;
///   - external backups dir from `ck_profiles::suspect_backups_dir(&data_dir)` -> ItemCategory::External, default_checked=false;
///   - `%LOCALAPPDATA%\com.suspect.victory.launcher\EBWebView` cache if exists -> Cache item default_checked=true;
///   - `<LOCALAPPDATA>\Suspect\home.txt` pointer file if exists -> ItemCategory::PointerFile, id "suspect-home-txt", default_checked=false,
///     and linkage with data-dir deletion via `apply_home_txt_linkage` below;
///   - NVIDIA driver profile note in plan/note (only manual hint via DDU/NVIDIA Profile Inspector, never auto-delete driver).
/// - `all_install_dirs` is list of (instance_id, install_dir) for all currently scanned launcher instances (for shared detection).
pub fn build_cleanup_plan(
    instance_id: &str,
    instance_name: &str,
    install_dir: &Path,
    all_install_dirs: &[(String, PathBuf)],
) -> CleanupPlan {
    let appdata = env_dir("APPDATA");
    let local_app_data = env_dir("LOCALAPPDATA");
    let lookup = |key: &str| -> Option<PathBuf> { std::env::var_os(key).map(PathBuf::from) };
    build_cleanup_plan_internal(
        instance_id,
        instance_name,
        install_dir,
        all_install_dirs,
        appdata.as_deref(),
        local_app_data.as_deref(),
        &lookup,
    )
}

/// Linkage rule (Suspect official docs): deleting/unchecking the data directory item ("suspect-data" id for the
/// resolved Suspect data dir item) toggles home.txt ("suspect-home-txt") checkbox together with it,
/// UNLESS home.txt item is already gone or user has explicitly overridden it in UI (UI handles manual override flag;
/// function simply sets home-txt default_checked = data_item_checked when both items exist).
pub fn apply_home_txt_linkage(plan: &mut CleanupPlan, data_item_checked: bool) {
    for item in plan.items.iter_mut() {
        if item.id == "suspect-home-txt" {
            item.default_checked = data_item_checked;
        }
    }
}

/// Serialize a cleanup plan as pretty JSON (for dry-run previews / audit snapshots).
pub fn plan_to_json(plan: &CleanupPlan) -> String {
    serde_json::to_string_pretty(plan).unwrap_or_else(|_| "{}".to_string())
}

/// Returns (number of checked items, effective bytes of checked items).
/// JunctionLink / junction_target items always contribute 0 bytes (target directories are never deleted).
pub fn summarize_selected(plan: &CleanupPlan, is_checked: &dyn Fn(&str) -> bool) -> (usize, u64) {
    let mut count = 0usize;
    let mut bytes = 0u64;
    for item in &plan.items {
        if !is_checked(&item.id) {
            continue;
        }
        count += 1;
        if item.junction_target.is_some() || item.category == ItemCategory::JunctionLink {
            continue;
        }
        bytes = bytes.saturating_add(item.size_bytes);
    }
    (count, bytes)
}

// ---------------------------------------------------------------------------
// Safe cleanup execution kernel (GUI still uses dry-run; real execution is
// intended for disposable/test machines only).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct ExecuteOptions {
    pub dry_run: bool,
}

impl Default for ExecuteOptions {
    fn default() -> Self {
        Self { dry_run: true }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ExecutedItem {
    pub id: String,
    pub path: PathBuf,
    pub action: String,
    pub freed_bytes: u64,
    pub ok: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CleanupExecutionReport {
    pub dry_run: bool,
    pub executed: Vec<ExecutedItem>,
    pub total_freed_bytes: u64,
}

fn lexical_normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

fn lexical_key(path: &Path) -> String {
    normalize_path_key(&lexical_normalize(path))
}

fn lexical_contains(parent: &Path, child: &Path) -> bool {
    let p = lexical_key(parent);
    let c = lexical_key(child);
    if p.is_empty() || c.is_empty() {
        return false;
    }
    c == p || c.starts_with(&format!("{}\\", p))
}

struct ExecutionSafetyContext {
    install_dirs: Vec<PathBuf>,
    exact_roots: Vec<PathBuf>,
    system_subtrees: Vec<PathBuf>,
    allowed_roots: Vec<PathBuf>,
}

impl ExecutionSafetyContext {
    fn new(plan: &CleanupPlan) -> Self {
        let mut install_dirs: Vec<PathBuf> = Vec::new();
        for item in &plan.items {
            if item.id.starts_with("inst-") {
                if let Some(parent) = item.path.parent() {
                    let norm = lexical_normalize(parent);
                    if !install_dirs
                        .iter()
                        .any(|dir| lexical_key(dir) == lexical_key(&norm))
                    {
                        install_dirs.push(norm);
                    }
                }
            }
        }

        let local_app_data = env_dir("LOCALAPPDATA").map(|p| lexical_normalize(&p));
        let app_data = env_dir("APPDATA").map(|p| lexical_normalize(&p));
        let user_profile = env_dir("USERPROFILE").map(|p| lexical_normalize(&p));
        let system_root = std::env::var_os("SystemRoot")
            .or_else(|| std::env::var_os("WINDIR"))
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .map(|p| lexical_normalize(&p));
        let program_files = env_dir("ProgramFiles").map(|p| lexical_normalize(&p));
        let program_files_x86 = env_dir("ProgramFiles(x86)").map(|p| lexical_normalize(&p));
        let program_data = env_dir("ProgramData").map(|p| lexical_normalize(&p));
        let temp_dir = lexical_normalize(&std::env::temp_dir());

        let mut exact_roots: Vec<PathBuf> = Vec::new();
        for root in [
            &user_profile,
            &local_app_data,
            &app_data,
            &system_root,
            &program_files,
            &program_files_x86,
            &program_data,
        ]
        .into_iter()
        .flatten()
        {
            exact_roots.push(root.clone());
        }
        exact_roots.push(temp_dir.clone());

        let mut system_subtrees: Vec<PathBuf> = Vec::new();
        for root in [&system_root, &program_files, &program_files_x86, &program_data]
            .into_iter()
            .flatten()
        {
            system_subtrees.push(root.clone());
        }

        let mut allowed_roots: Vec<PathBuf> = vec![temp_dir];
        if let Some(root) = &local_app_data {
            allowed_roots.push(root.clone());
        }
        if let Some(root) = &app_data {
            allowed_roots.push(root.clone());
        }
        allowed_roots.extend(install_dirs.iter().cloned());

        Self {
            install_dirs,
            exact_roots,
            system_subtrees,
            allowed_roots,
        }
    }

    fn validate_target(&self, path: &Path) -> Result<PathBuf, String> {
        let norm = lexical_normalize(path);
        if norm.parent().is_none() {
            return Err(format!(
                "拒绝删除盘符或文件系统根目录：{}",
                norm.display()
            ));
        }
        for root in &self.exact_roots {
            let same = lexical_key(&norm) == lexical_key(root);
            let is_ancestor = is_strict_ancestor(&norm, root);
            if same || is_ancestor {
                return Err(format!(
                    "拒绝删除系统/用户关键目录或其祖先目录：{}",
                    norm.display()
                ));
            }
        }
        for subtree in &self.system_subtrees {
            if lexical_contains(subtree, &norm) {
                return Err(format!("拒绝删除系统关键路径：{}", norm.display()));
            }
        }
        for install_dir in &self.install_dirs {
            let same = lexical_key(&norm) == lexical_key(install_dir);
            let is_ancestor = is_strict_ancestor(&norm, install_dir);
            if same || is_ancestor {
                return Err(format!(
                    "拒绝删除安装根目录或包含启动器安装目录的祖先目录：{}",
                    norm.display()
                ));
            }
        }
        let allowed = self
            .allowed_roots
            .iter()
            .any(|root| is_strict_ancestor(root, &norm));
        if !allowed {
            return Err(format!(
                "拒绝删除不在 install_dir / AppData / Temp 允许范围内的路径：{}",
                norm.display()
            ));
        }
        Ok(norm)
    }
}

/// Executes the checked cleanup items.
///
/// Safety guarantees:
/// - `dry_run=true` performs no filesystem mutation at all (only action descriptions).
/// - Real mode revalidates every checked item before touching anything: reparse points
///   (detected live with `symlink_metadata`) are only removed as link nodes via
///   `remove_junction_link_only`; drive roots / Windows / Program Files / user profile /
///   LocalAppData themselves or ancestors, and ancestors of inferred install dirs are refused;
///   checked items containing any other (especially unchecked) plan item are refused as a whole;
///   PointerFile items only delete the file itself.
pub fn execute_cleanup_selection(
    plan: &CleanupPlan,
    is_checked: &dyn Fn(&str) -> bool,
    options: &ExecuteOptions,
) -> Result<CleanupExecutionReport, String> {
    let safety = ExecutionSafetyContext::new(plan);
    let checked_ids: std::collections::HashSet<&str> = plan
        .items
        .iter()
        .filter(|item| is_checked(&item.id))
        .map(|item| item.id.as_str())
        .collect();

    // Pre-compute containment conflicts: a checked item containing any other listed item
    // must never be removed wholesale (would delete unchecked user data or overlap stats).
    let mut conflict_reasons: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut preflight_errors: Vec<String> = Vec::new();
    for item in &plan.items {
        if !is_checked(&item.id) {
            continue;
        }
        if let Err(err) = safety.validate_target(&item.path) {
            preflight_errors.push(format!("[{}] {}", item.id, err));
        }
        for other in &plan.items {
            if other.id == item.id {
                continue;
            }
            if lexical_contains(&item.path, &other.path) {
                let other_checked = checked_ids.contains(other.id.as_str());
                let reason = if other_checked {
                    format!(
                        "选中项 [{}] 与另一选中项 [{}] 父子路径重叠，拒绝整单执行",
                        item.id, other.id
                    )
                } else {
                    format!(
                        "存在未勾选子项冲突：勾选项 [{}] 路径 {} 包含未勾选项 [{}] 路径 {}，拒绝整单执行",
                        item.id,
                        item.path.display(),
                        other.id,
                        other.path.display()
                    )
                };
                preflight_errors.push(reason.clone());
                conflict_reasons.entry(item.id.clone()).or_insert(reason);
            }
        }
    }

    if !options.dry_run && !preflight_errors.is_empty() {
        return Err(format!(
            "清理执行前安全校验失败，未删除任何文件：\n{}",
            preflight_errors.join("\n")
        ));
    }

    let mut executed: Vec<ExecutedItem> = Vec::new();
    let mut total_freed_bytes: u64 = 0;

    for item in &plan.items {
        if !is_checked(&item.id) {
            continue;
        }

        let norm_path = lexical_normalize(&item.path);

        if options.dry_run {
            if let Some(reason) = conflict_reasons.get(&item.id) {
                executed.push(ExecutedItem {
                    id: item.id.clone(),
                    path: item.path.clone(),
                    action: "will-skip-protected".to_string(),
                    freed_bytes: 0,
                    ok: false,
                    error: Some(reason.clone()),
                });
                continue;
            }
            if let Err(err) = safety.validate_target(&item.path) {
                executed.push(ExecutedItem {
                    id: item.id.clone(),
                    path: item.path.clone(),
                    action: "will-skip-protected".to_string(),
                    freed_bytes: 0,
                    ok: false,
                    error: Some(err),
                });
                continue;
            }
            match std::fs::symlink_metadata(&norm_path) {
                Err(err) => {
                    executed.push(ExecutedItem {
                        id: item.id.clone(),
                        path: item.path.clone(),
                        action: "will-skip-missing".to_string(),
                        freed_bytes: 0,
                        ok: false,
                        error: Some(format!("路径不存在或无法访问：{}", err)),
                    });
                }
                Ok(meta) => {
                    let live_reparse = metadata_is_reparse(&meta);
                    let plan_was_junction = item.category == ItemCategory::JunctionLink
                        || item.junction_target.is_some();
                    let (action, ok, error) = if live_reparse {
                        ("will-remove-junction-only", true, None)
                    } else if plan_was_junction {
                        (
                            "will-skip-protected",
                            false,
                            Some(
                                "计划标记为 JunctionLink 但实时检测不是重解析点，拒绝删除".to_string(),
                            ),
                        )
                    } else if item.category == ItemCategory::PointerFile {
                        if meta.is_file() {
                            ("will-remove-pointer-file", true, None)
                        } else {
                            (
                                "will-skip-protected",
                                false,
                                Some("PointerFile 项不是普通文件，拒绝删除".to_string()),
                            )
                        }
                    } else if meta.is_dir() {
                        ("will-remove-dir", true, None)
                    } else if meta.is_file() {
                        ("will-remove-file", true, None)
                    } else {
                        (
                            "will-skip-protected",
                            false,
                            Some("不支持的路径类型，拒绝删除".to_string()),
                        )
                    };
                    executed.push(ExecutedItem {
                        id: item.id.clone(),
                        path: item.path.clone(),
                        action: action.to_string(),
                        freed_bytes: 0,
                        ok,
                        error,
                    });
                }
            }
            continue;
        }

        // Real execution: revalidate target path right before touching filesystem.
        let norm_path = match safety.validate_target(&item.path) {
            Ok(p) => p,
            Err(err) => {
                executed.push(ExecutedItem {
                    id: item.id.clone(),
                    path: item.path.clone(),
                    action: "skipped-protected".to_string(),
                    freed_bytes: 0,
                    ok: false,
                    error: Some(err),
                });
                continue;
            }
        };

        let meta = match std::fs::symlink_metadata(&norm_path) {
            Ok(m) => m,
            Err(err) => {
                executed.push(ExecutedItem {
                    id: item.id.clone(),
                    path: item.path.clone(),
                    action: "skipped-missing".to_string(),
                    freed_bytes: 0,
                    ok: false,
                    error: Some(format!("路径不存在或无法访问：{}", err)),
                });
                continue;
            }
        };

        let live_reparse = metadata_is_reparse(&meta);
        let plan_was_junction = item.category == ItemCategory::JunctionLink
            || item.junction_target.is_some();

        // 1. Live reparse point: only remove the link node itself, never recurse.
        if live_reparse {
            match remove_junction_link_only(&norm_path) {
                Ok(()) => executed.push(ExecutedItem {
                    id: item.id.clone(),
                    path: item.path.clone(),
                    action: "removed-junction-only".to_string(),
                    freed_bytes: 0,
                    ok: true,
                    error: None,
                }),
                Err(err) => executed.push(ExecutedItem {
                    id: item.id.clone(),
                    path: item.path.clone(),
                    action: "failed-remove-junction-only".to_string(),
                    freed_bytes: 0,
                    ok: false,
                    error: Some(err),
                }),
            }
            continue;
        }

        // 2. Plan claimed junction but live path is no longer one: refuse.
        if plan_was_junction {
            executed.push(ExecutedItem {
                id: item.id.clone(),
                path: item.path.clone(),
                action: "skipped-protected".to_string(),
                freed_bytes: 0,
                ok: false,
                error: Some("计划标记为 JunctionLink 但实时检测不是重解析点，拒绝删除".to_string()),
            });
            continue;
        }

        // 3. Pointer file: delete the file itself only.
        if item.category == ItemCategory::PointerFile {
            if !meta.is_file() {
                executed.push(ExecutedItem {
                    id: item.id.clone(),
                    path: item.path.clone(),
                    action: "skipped-protected".to_string(),
                    freed_bytes: 0,
                    ok: false,
                    error: Some("PointerFile 项不是普通文件，拒绝删除".to_string()),
                });
                continue;
            }
            let size = dir_size_no_follow(&norm_path);
            match std::fs::remove_file(&norm_path) {
                Ok(()) => {
                    total_freed_bytes = total_freed_bytes.saturating_add(size);
                    executed.push(ExecutedItem {
                        id: item.id.clone(),
                        path: item.path.clone(),
                        action: "removed-pointer-file".to_string(),
                        freed_bytes: size,
                        ok: true,
                        error: None,
                    });
                }
                Err(err) => executed.push(ExecutedItem {
                    id: item.id.clone(),
                    path: item.path.clone(),
                    action: "failed-remove-pointer-file".to_string(),
                    freed_bytes: 0,
                    ok: false,
                    error: Some(err.to_string()),
                }),
            }
            continue;
        }

        // 4. Ordinary directory: re-check non-reparse right before recursive deletion.
        if meta.is_dir() {
            if is_reparse_point(&norm_path) {
                match remove_junction_link_only(&norm_path) {
                    Ok(()) => executed.push(ExecutedItem {
                        id: item.id.clone(),
                        path: item.path.clone(),
                        action: "removed-junction-only".to_string(),
                        freed_bytes: 0,
                        ok: true,
                        error: None,
                    }),
                    Err(err) => executed.push(ExecutedItem {
                        id: item.id.clone(),
                        path: item.path.clone(),
                        action: "failed-remove-junction-only".to_string(),
                        freed_bytes: 0,
                        ok: false,
                        error: Some(err),
                    }),
                }
                continue;
            }
            let size = dir_size_no_follow(&norm_path);
            match std::fs::remove_dir_all(&norm_path) {
                Ok(()) => {
                    total_freed_bytes = total_freed_bytes.saturating_add(size);
                    executed.push(ExecutedItem {
                        id: item.id.clone(),
                        path: item.path.clone(),
                        action: "removed-dir".to_string(),
                        freed_bytes: size,
                        ok: true,
                        error: None,
                    });
                }
                Err(err) => executed.push(ExecutedItem {
                    id: item.id.clone(),
                    path: item.path.clone(),
                    action: "failed-remove-dir".to_string(),
                    freed_bytes: 0,
                    ok: false,
                    error: Some(err.to_string()),
                }),
            }
            continue;
        }

        // 5. Ordinary file.
        if meta.is_file() {
            let size = dir_size_no_follow(&norm_path);
            match std::fs::remove_file(&norm_path) {
                Ok(()) => {
                    total_freed_bytes = total_freed_bytes.saturating_add(size);
                    executed.push(ExecutedItem {
                        id: item.id.clone(),
                        path: item.path.clone(),
                        action: "removed-file".to_string(),
                        freed_bytes: size,
                        ok: true,
                        error: None,
                    });
                }
                Err(err) => executed.push(ExecutedItem {
                    id: item.id.clone(),
                    path: item.path.clone(),
                    action: "failed-remove-file".to_string(),
                    freed_bytes: 0,
                    ok: false,
                    error: Some(err.to_string()),
                }),
            }
            continue;
        }

        executed.push(ExecutedItem {
            id: item.id.clone(),
            path: item.path.clone(),
            action: "skipped-protected".to_string(),
            freed_bytes: 0,
            ok: false,
            error: Some("不支持的路径类型，拒绝删除".to_string()),
        });
    }

    Ok(CleanupExecutionReport {
        dry_run: options.dry_run,
        executed,
        total_freed_bytes,
    })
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
                "ck_uninstall_test_{}_{}_{}_{}",
                tag, pid, nanos, seq
            ));
            std::fs::create_dir_all(&path).expect("create temp dir");
            TempDir { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // Safety: only ever deletes this test-created temp dir; removes reparse link nodes
            // themselves (remove_dir on a reparse point never touches the target).
            remove_tree_no_follow(&self.path);
        }
    }

    fn remove_tree_no_follow(path: &Path) {
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(_) => return,
        };
        if metadata_is_reparse(&meta) {
            let _ = std::fs::remove_dir(path);
            return;
        }
        if meta.is_dir() {
            if let Ok(rd) = std::fs::read_dir(path) {
                for entry in rd.flatten() {
                    remove_tree_no_follow(&entry.path());
                }
            }
            let _ = std::fs::remove_dir(path);
        } else {
            let _ = std::fs::remove_file(path);
        }
    }

    fn write_file(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(path, content).expect("write file");
    }

    #[cfg(windows)]
    fn make_junction(link: &Path, target: &Path) {
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStrExt;

        type Handle = *mut c_void;
        const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
        const FILE_SHARE_READ: u32 = 0x1;
        const FILE_SHARE_WRITE: u32 = 0x2;
        const FILE_SHARE_DELETE: u32 = 0x4;
        const OPEN_EXISTING: u32 = 3;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
        const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;

        #[link(name = "kernel32")]
        extern "system" {
            fn CreateFileW(
                lpfilename: *const u16,
                dwdesiredaccess: u32,
                dwsharemode: u32,
                lpsecurityattributes: *const c_void,
                dwcreationdisposition: u32,
                dwflagsandattributes: u32,
                htemplatefile: Handle,
            ) -> Handle;
            fn DeviceIoControl(
                hdevice: Handle,
                dwiocontrolcode: u32,
                lpinbuffer: *const c_void,
                ninbuffersize: u32,
                lpoutbuffer: *mut c_void,
                noutbuffersize: u32,
                lpbytesreturned: *mut u32,
                lpoverlapped: *mut c_void,
            ) -> i32;
            fn CloseHandle(hobject: Handle) -> i32;
        }

        if link.parent().is_some() {
            std::fs::create_dir_all(link).expect("create junction link placeholder dir");
        }
        assert!(target.is_dir(), "junction target must exist: {:?}", target);
        let target_abs = if target.is_absolute() {
            target.to_path_buf()
        } else {
            std::env::current_dir().unwrap().join(target)
        };
        let target_str = target_abs
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_string();
        let substitute = format!("\\??\\{}", target_str);
        let print_name = target_str;
        let sub_w: Vec<u16> = substitute.encode_utf16().collect();
        let print_w: Vec<u16> = print_name.encode_utf16().collect();
        let sub_bytes = sub_w.len() * 2;
        let print_bytes = print_w.len() * 2;
        let print_offset = sub_bytes + 2;
        let path_buffer_len = sub_bytes + 2 + print_bytes + 2;
        let data_len = 8 + path_buffer_len;
        let total = 8 + data_len;
        let mut buf = vec![0u8; total];
        buf[0..4].copy_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
        buf[4..6].copy_from_slice(&(data_len as u16).to_le_bytes());
        buf[8..10].copy_from_slice(&0u16.to_le_bytes());
        buf[10..12].copy_from_slice(&(sub_bytes as u16).to_le_bytes());
        buf[12..14].copy_from_slice(&(print_offset as u16).to_le_bytes());
        buf[14..16].copy_from_slice(&(print_bytes as u16).to_le_bytes());
        let mut pos = 16usize;
        for w in &sub_w {
            buf[pos..pos + 2].copy_from_slice(&w.to_le_bytes());
            pos += 2;
        }
        pos += 2; // NUL terminator for substitute name (already zero)
        for w in &print_w {
            buf[pos..pos + 2].copy_from_slice(&w.to_le_bytes());
            pos += 2;
        }

        let wide_link: Vec<u16> = link
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe {
            CreateFileW(
                wide_link.as_ptr(),
                FILE_WRITE_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        assert!(
            handle != INVALID_HANDLE_VALUE,
            "CreateFileW failed for junction placeholder {:?}: {}",
            link,
            std::io::Error::last_os_error()
        );
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_SET_REPARSE_POINT,
                buf.as_ptr() as *const c_void,
                buf.len() as u32,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        let last_err = if ok == 0 {
            Some(std::io::Error::last_os_error())
        } else {
            None
        };
        unsafe {
            CloseHandle(handle);
        }
        assert!(
            ok != 0,
            "DeviceIoControl FSCTL_SET_REPARSE_POINT failed for {:?}: {:?}",
            link,
            last_err
        );
        assert!(
            is_reparse_point(link),
            "junction not detected as reparse point"
        );
        assert_eq!(
            junction_target(link).map(|p| normalize_path_key(&p)),
            Some(normalize_path_key(&target_abs)),
            "junction target mismatch"
        );
    }

    #[cfg(windows)]
    #[test]
    fn plain_dir_and_junction_reparse_detection() {
        let tmp = TempDir::new("detect");
        let target = tmp.path.join("target");
        let plain = tmp.path.join("plain");
        let link = tmp.path.join("link");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::create_dir_all(&plain).unwrap();

        assert!(!is_reparse_point(&plain));
        assert!(junction_target(&plain).is_none());
        assert!(!is_reparse_point(&tmp.path.join("does_not_exist")));

        make_junction(&link, &target);
        assert!(is_reparse_point(&link));
        let resolved = junction_target(&link).expect("junction target");
        assert_eq!(normalize_path_key(&resolved), normalize_path_key(&target));
        assert!(!resolved.to_string_lossy().starts_with("\\\\?\\"));

        remove_junction_link_only(&link).expect("remove junction");
        assert!(std::fs::symlink_metadata(&link).is_err());
        assert!(target.is_dir());
    }

    #[cfg(windows)]
    #[test]
    fn dir_size_no_follow_ignores_junction_target_bytes() {
        let tmp = TempDir::new("size");
        let outside = tmp.path.join("outside");
        let scanned = tmp.path.join("scanned");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&scanned).unwrap();
        write_file(&outside.join("huge.bin"), &vec![7u8; 1024 * 1024]);
        write_file(&scanned.join("real.txt"), b"0123456789");

        let link = scanned.join("linked_outside");
        make_junction(&link, &outside);

        let size = dir_size_no_follow(&scanned);
        assert_eq!(size, 10, "must count only real files, not junction target");
        assert_eq!(dir_size_no_follow(&link), 0, "reparse root itself returns 0");

        remove_junction_link_only(&link).unwrap();
        assert!(outside.join("huge.bin").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn remove_junction_link_only_removes_link_keeps_target_intact() {
        let tmp = TempDir::new("rmlink");
        let target = tmp.path.join("target");
        let link = tmp.path.join("link with space");
        std::fs::create_dir_all(&target).unwrap();
        let precious = target.join("save.dat");
        write_file(&precious, b"precious-save-data");

        make_junction(&link, &target);
        remove_junction_link_only(&link).expect("should remove junction link");
        assert!(
            std::fs::symlink_metadata(&link).is_err(),
            "link node must be gone"
        );
        assert!(target.is_dir(), "target dir must survive");
        assert_eq!(
            std::fs::read(&precious).expect("target file must exist"),
            b"precious-save-data"
        );
    }

    #[test]
    fn remove_junction_link_only_refuses_plain_directory() {
        let tmp = TempDir::new("refuse");
        let real_dir = tmp.path.join("real_dir");
        std::fs::create_dir_all(&real_dir).unwrap();
        let file = real_dir.join("keep.txt");
        write_file(&file, b"keep");

        let err = remove_junction_link_only(&real_dir).expect_err("must refuse real dir");
        assert!(err.contains("拒绝删除"), "error should be clear Chinese: {}", err);
        assert!(real_dir.is_dir());
        assert!(file.is_file());

        let plain_file = tmp.path.join("plain.txt");
        write_file(&plain_file, b"x");
        let err_file = remove_junction_link_only(&plain_file).expect_err("must refuse plain file");
        assert!(err_file.contains("拒绝删除"));
        assert!(plain_file.is_file());
    }

    #[test]
    fn read_pe_version_kernel32_and_missing() {
        let version = read_pe_version(Path::new(r"C:\Windows\System32\kernel32.dll"));
        let version = version.expect("kernel32.dll should expose PE version");
        assert!(version.contains('.'), "unexpected version format: {}", version);

        let tmp = TempDir::new("pe_missing");
        let missing = tmp.path.join("not_a_real_file.exe");
        assert!(read_pe_version(&missing).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn build_cleanup_plan_vodka_temp_classification() {
        let tmp = TempDir::new("vodka_plan");
        let install = tmp.path.join("VODKA");
        let outside = tmp.path.join("outside_target");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        write_file(&outside.join("secret.bin"), &vec![1u8; 5000]);

        std::fs::create_dir_all(install.join("cache")).unwrap();
        write_file(&install.join("cache").join("shader.bin"), &vec![2u8; 300]);
        std::fs::create_dir_all(install.join("data")).unwrap();
        write_file(&install.join("data").join("save.sav"), b"save");
        write_file(&install.join("vodka.exe"), b"MZ-stub");
        let link = install.join("linked_mods");
        make_junction(&link, &outside);

        let plan = build_cleanup_plan("vodka", "VODKA", &install, &[]);
        assert_eq!(plan.instance_id, "vodka");
        assert_eq!(plan.instance_name, "VODKA");

        let cache = plan
            .items
            .iter()
            .find(|i| i.path == install.join("cache"))
            .expect("cache item");
        assert_eq!(cache.category, ItemCategory::Cache);
        assert!(cache.default_checked);
        assert_eq!(cache.size_bytes, 300);
        assert!(cache.junction_target.is_none());

        let data = plan
            .items
            .iter()
            .find(|i| i.path == install.join("data"))
            .expect("data item");
        assert_eq!(data.category, ItemCategory::UserData);
        assert!(!data.default_checked);

        let exe = plan
            .items
            .iter()
            .find(|i| i.path == install.join("vodka.exe"))
            .expect("exe item");
        assert_eq!(exe.category, ItemCategory::Program);
        assert!(exe.default_checked);
        assert_eq!(exe.size_bytes, b"MZ-stub".len() as u64);

        let link_item = plan
            .items
            .iter()
            .find(|i| i.path == link)
            .expect("junction item");
        assert_eq!(link_item.category, ItemCategory::JunctionLink);
        assert_eq!(link_item.size_bytes, 0);
        assert!(!link_item.default_checked);
        assert_eq!(
            normalize_path_key(link_item.junction_target.as_ref().expect("target")),
            normalize_path_key(&outside)
        );

        // Nothing may point inside the junction target.
        for item in &plan.items {
            assert!(
                !same_or_child_path(&item.path, &outside),
                "plan must never include junction target contents: {:?}",
                item.path
            );
        }

        remove_junction_link_only(&link).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn cleanup_plan_paths_are_unique() {
        let tmp = TempDir::new("dedupe");
        let local = tmp.path.join("Local");
        let data_dir = tmp.path.join("SuspectData");
        let install = tmp.path.join("SuspectInstall");
        std::fs::create_dir_all(local.join("Suspect")).unwrap();
        std::fs::create_dir_all(data_dir.join("versions")).unwrap();
        std::fs::create_dir_all(data_dir.join("data")).unwrap();
        std::fs::create_dir_all(data_dir.join("launcher")).unwrap();
        std::fs::create_dir_all(&install).unwrap();
        write_file(&local.join("Suspect").join("home.txt"), &data_dir.to_string_lossy().as_bytes());

        // backups_dir deliberately points at the already-listed data subdir to test dedupe.
        let cfg = serde_json::json!({ "backups_dir": data_dir.join("data").to_string_lossy() });
        write_file(
            &data_dir.join("launcher").join("config.json"),
            cfg.to_string().as_bytes(),
        );

        let lookup = |key: &str| -> Option<PathBuf> {
            if key == "SUSPECT_HOME" {
                Some(data_dir.clone())
            } else {
                None
            }
        };
        let plan = build_cleanup_plan_internal(
            "suspect",
            "Suspect",
            &install,
            &[],
            None,
            Some(&local),
            &lookup,
        );
        assert!(!plan.items.is_empty());

        let mut seen = std::collections::HashSet::new();
        for item in &plan.items {
            assert!(
                seen.insert(normalize_path_key(&item.path)),
                "duplicate path in plan: {:?}",
                item.path
            );
        }
        // backups_dir equal to data dir must not be listed twice; only external if distinct.
        let duplicate_backups = plan
            .items
            .iter()
            .filter(|i| i.path == data_dir.join("data"))
            .count();
        assert_eq!(duplicate_backups, 1);
    }

    #[cfg(windows)]
    #[test]
    fn shared_larp_family_cache_detection() {
        let tmp = TempDir::new("shared");
        let local = tmp.path.join("Local");
        let cache = local.join("larp").join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        write_file(&cache.join("shaders.bin"), &vec![3u8; 123]);
        std::fs::create_dir_all(local.join("LarpLauncher")).unwrap();

        let self_dir = tmp.path.join("lmb_install");
        let other_dir = tmp.path.join("larp_install");
        std::fs::create_dir_all(&self_dir).unwrap();
        std::fs::create_dir_all(&other_dir).unwrap();
        let all = vec![
            ("lmb".to_string(), self_dir.clone()),
            ("larp".to_string(), other_dir.clone()),
        ];
        let lookup = |_k: &str| -> Option<PathBuf> { None };
        let plan = build_cleanup_plan_internal(
            "lmb",
            "LarpMoreBetter",
            &self_dir,
            &all,
            None,
            Some(&local),
            &lookup,
        );
        let cache_item = plan
            .items
            .iter()
            .find(|i| i.path == cache)
            .expect("shared larp cache item");
        assert_eq!(cache_item.category, ItemCategory::Cache);
        assert!(!cache_item.default_checked, "shared cache must default unchecked");
        assert!(
            cache_item.shared_with.iter().any(|id| id == "larp"),
            "shared_with should contain larp: {:?}",
            cache_item.shared_with
        );
        assert_eq!(cache_item.size_bytes, 123);

        // Single instance: not shared, default checked.
        let alone = vec![("lmb".to_string(), self_dir.clone())];
        let plan_single = build_cleanup_plan_internal(
            "lmb",
            "LarpMoreBetter",
            &self_dir,
            &alone,
            None,
            Some(&local),
            &lookup,
        );
        let single_cache = plan_single
            .items
            .iter()
            .find(|i| i.path == cache)
            .expect("cache item");
        assert!(single_cache.shared_with.is_empty());
        assert!(single_cache.default_checked);

        // Generic nested/equal install dir sharing helper.
        let shared_ids = shared_instance_ids_for(&other_dir.join("sub"), "lmb", &all);
        assert_eq!(shared_ids, vec!["larp".to_string()]);
    }

    #[test]
    fn apply_home_txt_linkage_toggles_pointer_item() {
        let mut plan = CleanupPlan {
            instance_id: "suspect".to_string(),
            instance_name: "Suspect".to_string(),
            items: vec![
                CleanupItem {
                    id: "suspect-data".to_string(),
                    label: "Suspect 存档与设置数据".to_string(),
                    category: ItemCategory::UserData,
                    path: PathBuf::from(r"C:\Temp\Suspect\data"),
                    size_bytes: 10,
                    default_checked: false,
                    shared_with: Vec::new(),
                    junction_target: None,
                    note: String::new(),
                    requires_uac: false,
                },
                CleanupItem {
                    id: "suspect-home-txt".to_string(),
                    label: "home.txt".to_string(),
                    category: ItemCategory::PointerFile,
                    path: PathBuf::from(r"C:\Temp\Suspect\home.txt"),
                    size_bytes: 4,
                    default_checked: false,
                    shared_with: Vec::new(),
                    junction_target: None,
                    note: String::new(),
                    requires_uac: false,
                },
            ],
        };

        apply_home_txt_linkage(&mut plan, true);
        let home = plan
            .items
            .iter()
            .find(|i| i.id == "suspect-home-txt")
            .unwrap();
        assert!(home.default_checked);
        let data = plan
            .items
            .iter()
            .find(|i| i.id == "suspect-data")
            .unwrap();
        assert!(!data.default_checked);

        apply_home_txt_linkage(&mut plan, false);
        let home2 = plan
            .items
            .iter()
            .find(|i| i.id == "suspect-home-txt")
            .unwrap();
        assert!(!home2.default_checked);

        // No home-txt item: must not panic.
        plan.items.retain(|i| i.id != "suspect-home-txt");
        apply_home_txt_linkage(&mut plan, true);
        assert_eq!(plan.items.len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn junction_invariant_on_manual_and_scanned_plans() {
        // Manual plan sanity check.
        let manual = CleanupPlan {
            instance_id: "x".to_string(),
            instance_name: "X".to_string(),
            items: vec![CleanupItem {
                id: "j".to_string(),
                label: "junction".to_string(),
                category: ItemCategory::JunctionLink,
                path: PathBuf::from(r"C:\Temp\x\link"),
                size_bytes: 0,
                default_checked: false,
                shared_with: Vec::new(),
                junction_target: Some(PathBuf::from(r"D:\Target")),
                note: JUNCTION_NOTE.to_string(),
                requires_uac: false,
            }],
        };
        assert_junction_invariant(&manual);

        // Real scan plan with a junction.
        let tmp = TempDir::new("invariant");
        let install = tmp.path.join("install");
        let outside = tmp.path.join("outside");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        write_file(&outside.join("f.bin"), &vec![0u8; 2048]);
        let link = install.join("cache_link");
        make_junction(&link, &outside);

        let plan = build_cleanup_plan("vodka", "VODKA", &install, &[]);
        assert_junction_invariant(&plan);
        let junction_count = plan
            .items
            .iter()
            .filter(|i| i.junction_target.is_some())
            .count();
        assert!(junction_count >= 1);

        remove_junction_link_only(&link).unwrap();
    }

    fn assert_junction_invariant(plan: &CleanupPlan) {
        for item in &plan.items {
            if item.junction_target.is_some() {
                assert_eq!(
                    item.category,
                    ItemCategory::JunctionLink,
                    "junction_target item must be JunctionLink: {:?}",
                    item
                );
                assert!(!item.default_checked);
                assert_eq!(item.size_bytes, 0);
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn suspect_plan_internal_with_temp_localappdata() {
        let tmp = TempDir::new("suspect");
        let local = tmp.path.join("Local");
        let data_dir = tmp.path.join("SuspectData");
        let backups = tmp.path.join("ExternalBackups");
        let install = tmp.path.join("SuspectInstall");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(data_dir.join("versions")).unwrap();
        std::fs::create_dir_all(data_dir.join("native")).unwrap();
        std::fs::create_dir_all(data_dir.join("downloads")).unwrap();
        std::fs::create_dir_all(data_dir.join("logs")).unwrap();
        std::fs::create_dir_all(data_dir.join("data")).unwrap();
        std::fs::create_dir_all(data_dir.join("launcher")).unwrap();
        std::fs::create_dir_all(&backups).unwrap();
        write_file(&data_dir.join("data").join("slot1.sav"), b"save-data");
        write_file(
            &data_dir.join("versions").join("engine.bin"),
            &vec![5u8; 64],
        );
        write_file(&backups.join("old.sav"), b"old-save");

        let cfg = serde_json::json!({ "backups_dir": backups.to_string_lossy() });
        write_file(
            &data_dir.join("launcher").join("config.json"),
            cfg.to_string().as_bytes(),
        );
        let home_txt = local.join("Suspect").join("home.txt");
        write_file(&home_txt, data_dir.to_string_lossy().as_bytes());
        std::fs::create_dir_all(local.join("com.suspect.victory.launcher").join("EBWebView"))
            .unwrap();
        write_file(
            &local
                .join("com.suspect.victory.launcher")
                .join("EBWebView")
                .join("blob.bin"),
            &vec![9u8; 77],
        );

        let lookup = |key: &str| -> Option<PathBuf> {
            if key == "SUSPECT_HOME" {
                Some(data_dir.clone())
            } else {
                None
            }
        };
        let mut plan = build_cleanup_plan_internal(
            "suspect",
            "Suspect",
            &install,
            &[],
            None,
            Some(&local),
            &lookup,
        );

        let find = |id: &str| plan.items.iter().find(|i| i.id == id).cloned();
        let data_item = find("suspect-data").expect("suspect-data item");
        assert_eq!(data_item.category, ItemCategory::UserData);
        assert!(!data_item.default_checked);
        assert_eq!(data_item.path, data_dir.join("data"));
        assert!(data_item.note.contains("备份"));
        assert!(data_item.note.contains("NVIDIA"));

        let versions = find("suspect-versions").expect("versions");
        assert_eq!(versions.category, ItemCategory::Program);
        assert!(versions.default_checked);
        assert_eq!(versions.size_bytes, 64);

        let downloads = find("suspect-downloads").expect("downloads");
        assert_eq!(downloads.category, ItemCategory::Cache);
        assert!(downloads.default_checked);

        let backups_item = find("suspect-backups").expect("backups item");
        assert_eq!(backups_item.category, ItemCategory::External);
        assert!(!backups_item.default_checked);
        assert_eq!(backups_item.path, backups);

        let webview = find("suspect-ebwebview").expect("ebwebview");
        assert_eq!(webview.category, ItemCategory::Cache);
        assert!(webview.default_checked);
        assert_eq!(webview.size_bytes, 77);

        let home_item = find("suspect-home-txt").expect("home.txt item");
        assert_eq!(home_item.category, ItemCategory::PointerFile);
        assert!(!home_item.default_checked);
        assert_eq!(home_item.path, home_txt);
        assert_eq!(home_item.size_bytes, data_dir.to_string_lossy().len() as u64);

        // Linkage works on the real plan.
        apply_home_txt_linkage(&mut plan, true);
        assert!(plan
            .items
            .iter()
            .find(|i| i.id == "suspect-home-txt")
            .unwrap()
            .default_checked);
        assert_junction_invariant(&plan);

        // Every listed path actually exists (no phantom items).
        for item in &plan.items {
            assert!(
                std::fs::symlink_metadata(&item.path).is_ok(),
                "plan item path must exist: {:?}",
                item.path
            );
        }
    }

    #[test]
    fn plan_to_json_and_summarize_selected() {
        let plan = CleanupPlan {
            instance_id: "mock".to_string(),
            instance_name: "Mock".to_string(),
            items: vec![
                CleanupItem {
                    id: "prog".to_string(),
                    label: "Program".to_string(),
                    category: ItemCategory::Program,
                    path: PathBuf::from(r"C:\Temp\prog.bin"),
                    size_bytes: 1000,
                    default_checked: true,
                    shared_with: Vec::new(),
                    junction_target: None,
                    note: String::new(),
                    requires_uac: false,
                },
                CleanupItem {
                    id: "cache".to_string(),
                    label: "Cache".to_string(),
                    category: ItemCategory::Cache,
                    path: PathBuf::from(r"C:\Temp\cache"),
                    size_bytes: 250,
                    default_checked: false,
                    shared_with: Vec::new(),
                    junction_target: None,
                    note: String::new(),
                    requires_uac: false,
                },
                CleanupItem {
                    id: "link".to_string(),
                    label: "Junction".to_string(),
                    category: ItemCategory::JunctionLink,
                    path: PathBuf::from(r"C:\Temp\link"),
                    size_bytes: 9999,
                    default_checked: true,
                    shared_with: Vec::new(),
                    junction_target: Some(PathBuf::from(r"D:\Huge")),
                    note: String::new(),
                    requires_uac: false,
                },
            ],
        };

        let json = plan_to_json(&plan);
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(parsed["instance_id"], "mock");
        assert_eq!(parsed["items"].as_array().unwrap().len(), 3);
        assert_eq!(parsed["items"][2]["category"], "JunctionLink");

        // Only prog checked: 1 item, 1000 bytes.
        let (count, bytes) = summarize_selected(&plan, &|id| id == "prog");
        assert_eq!((count, bytes), (1, 1000));

        // Only cache checked.
        let (count, bytes) = summarize_selected(&plan, &|id| id == "cache");
        assert_eq!((count, bytes), (1, 250));

        // Junction checked: counted as 1 item but contributes 0 bytes.
        let (count, bytes) = summarize_selected(&plan, &|id| id == "link");
        assert_eq!((count, bytes), (1, 0));

        // All checked: 3 items, 1250 bytes (junction target size ignored).
        let (count, bytes) = summarize_selected(&plan, &|_| true);
        assert_eq!((count, bytes), (3, 1250));

        // None checked.
        let (count, bytes) = summarize_selected(&plan, &|_| false);
        assert_eq!((count, bytes), (0, 0));
    }

    #[test]
    fn classify_entry_name_protects_user_assets() {
        for name in [
            "backup",
            "Backups",
            "zh_backup",
            "settings-backup",
            "Menyoo-Backup-20261222-234918",
            "mods",
            "Mods",
            "scripts",
            "packs",
            "lmb.toml",
            "lmb.toml.bak",
            "options.ini",
            "Options.INI",
            "user.example.env",
            "user.example.ps1",
            "userdata",
            "data",
            "saves",
            "logs",
            "config",
            "profiles",
            "backup-cache",
        ] {
            let (category, checked, _, _) = classify_entry_name(name);
            assert_eq!(
                category,
                ItemCategory::UserData,
                "{} should be UserData",
                name
            );
            assert!(!checked, "{} must not be default checked", name);
        }

        for name in ["cache", "Cache", "shadercache", "cache-v07"] {
            let (category, checked, _, _) = classify_entry_name(name);
            assert_eq!(category, ItemCategory::Cache, "{} should be Cache", name);
            assert!(checked);
        }

        for name in ["vodka.exe", "README.md", "SDL3.dll", "licenses", "xess"] {
            let (category, checked, _, _) = classify_entry_name(name);
            assert_eq!(category, ItemCategory::Program, "{} should be Program", name);
            assert!(checked);
        }
    }

    #[test]
    fn enforce_no_overlap_removes_generic_parent_and_keeps_protected_parent() {
        let mk = |id: &str, category: ItemCategory, path: &str, checked: bool| CleanupItem {
            id: id.to_string(),
            label: id.to_string(),
            category,
            path: PathBuf::from(path),
            size_bytes: if checked { 10 } else { 0 },
            default_checked: checked,
            shared_with: Vec::new(),
            junction_target: None,
            note: String::new(),
            requires_uac: false,
        };

        // Generic Program parent containing UserData child -> parent dropped, child kept.
        let mut items = vec![
            mk("parent", ItemCategory::Program, r"C:\A", true),
            mk("child", ItemCategory::UserData, r"C:\A\data", false),
        ];
        enforce_no_overlap(&mut items);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "child");

        // Protected UserData parent containing Program child -> parent kept, child dropped.
        let mut items2 = vec![
            mk("parent", ItemCategory::UserData, r"C:\A", false),
            mk("child", ItemCategory::Program, r"C:\A\versions", true),
        ];
        enforce_no_overlap(&mut items2);
        assert_eq!(items2.len(), 1);
        assert_eq!(items2[0].id, "parent");
    }

    #[test]
    fn stable_hash_ids_and_path_normalization() {
        assert_eq!(
            stable_path_hash(Path::new(r"C:\Games\Vodka\Cache")),
            stable_path_hash(Path::new(r"c:/games/vodka/cache/"))
        );

        let tmp = TempDir::new("stable_ids");
        let install = tmp.path.join("VODKA");
        std::fs::create_dir_all(install.join("cache")).unwrap();
        write_file(&install.join("cache").join("shader.bin"), &[1u8; 32]);
        write_file(&install.join("vodka.exe"), b"MZ");
        let lookup = |_k: &str| -> Option<PathBuf> { None };

        let plan1 =
            build_cleanup_plan_internal("vodka", "VODKA", &install, &[], None, None, &lookup);
        let plan2 =
            build_cleanup_plan_internal("vodka", "VODKA", &install, &[], None, None, &lookup);
        assert!(!plan1.items.is_empty());
        assert_eq!(plan1.items.len(), plan2.items.len());
        for (a, b) in plan1.items.iter().zip(plan2.items.iter()) {
            assert_eq!(normalize_path_key(&a.path), normalize_path_key(&b.path));
            assert_eq!(a.id, b.id, "ids must be stable across runs");
            assert!(a.id.starts_with("inst-"), "unexpected id {}", a.id);
            let suffix = a.id.rsplit('-').next().unwrap();
            assert_eq!(suffix.len(), 16, "hash suffix should be 16 hex chars");
            assert!(suffix.chars().all(|c| c.is_ascii_hexdigit()));
        }
    }

    #[cfg(windows)]
    #[test]
    fn suspect_backup_priority_and_no_parent_child_overlap() {
        let tmp = TempDir::new("suspect_protect");
        let install = tmp.path.join("Suspect");
        let data_dir = install.join("Suspect");
        let backups = install.join("Suspect backup");
        let local = tmp.path.join("Local");

        std::fs::create_dir_all(data_dir.join("versions")).unwrap();
        std::fs::create_dir_all(data_dir.join("native")).unwrap();
        std::fs::create_dir_all(data_dir.join("downloads")).unwrap();
        std::fs::create_dir_all(data_dir.join("logs")).unwrap();
        std::fs::create_dir_all(data_dir.join("data")).unwrap();
        std::fs::create_dir_all(data_dir.join("launcher")).unwrap();
        std::fs::create_dir_all(&backups).unwrap();
        std::fs::create_dir_all(local.join("Suspect")).unwrap();

        write_file(&data_dir.join("versions").join("engine.bin"), &[1u8; 64]);
        write_file(&data_dir.join("native").join("native.dll"), &[2u8; 32]);
        write_file(&data_dir.join("downloads").join("a.tmp"), &[3u8; 8]);
        write_file(&data_dir.join("logs").join("x.log"), b"log!");
        write_file(&data_dir.join("data").join("slot.sav"), b"save-data");
        write_file(&backups.join("old.sav"), b"backup-file");
        write_file(&install.join("Suspect-Launcher.exe"), b"MZ");
        write_file(&local.join("Suspect").join("home.txt"), data_dir.to_string_lossy().as_bytes());
        let cfg = serde_json::json!({ "backups_dir": backups.to_string_lossy() });
        write_file(
            &data_dir.join("launcher").join("config.json"),
            cfg.to_string().as_bytes(),
        );

        let lookup = |key: &str| -> Option<PathBuf> {
            if key == "SUSPECT_HOME" {
                Some(data_dir.clone())
            } else {
                None
            }
        };
        let plan = build_cleanup_plan_internal(
            "suspect",
            "Suspect",
            &install,
            &[],
            None,
            Some(&local),
            &lookup,
        );

        // 1. backups_dir must be External default_checked=false (not stolen by generic scan).
        let backups_item = plan
            .items
            .iter()
            .find(|i| i.path == backups)
            .expect("backups item");
        assert_eq!(backups_item.id, "suspect-backups");
        assert_eq!(backups_item.category, ItemCategory::External);
        assert!(!backups_item.default_checked);
        assert_eq!(backups_item.size_bytes, b"backup-file".len() as u64);

        // 2. data dir item + launcher user data + parent container not listed as Program.
        let data_item = plan
            .items
            .iter()
            .find(|i| i.id == "suspect-data")
            .expect("suspect-data");
        assert_eq!(data_item.category, ItemCategory::UserData);
        assert!(!data_item.default_checked);
        assert_eq!(data_item.path, data_dir.join("data"));
        assert!(
            !plan.items.iter().any(|i| i.path == data_dir),
            "data_dir container must not be listed wholesale as Program"
        );
        let launcher = plan
            .items
            .iter()
            .find(|i| i.id == "suspect-launcher")
            .expect("suspect-launcher");
        assert_eq!(launcher.category, ItemCategory::UserData);
        assert!(!launcher.default_checked);

        // 3. No ancestor/descendant pair at all.
        for a in &plan.items {
            for b in &plan.items {
                if a.id == b.id {
                    continue;
                }
                assert!(
                    !is_strict_ancestor(&a.path, &b.path),
                    "parent-child overlap: {} ({}) contains {} ({})",
                    a.id,
                    a.path.display(),
                    b.id,
                    b.path.display()
                );
            }
        }

        // 4. No default-checked deletion item contains an unchecked protected item.
        for checked in &plan.items {
            if !checked.default_checked
                || checked.category == ItemCategory::JunctionLink
                || checked.junction_target.is_some()
            {
                continue;
            }
            for protected in &plan.items {
                if protected.id == checked.id {
                    continue;
                }
                let protected_cat = matches!(
                    protected.category,
                    ItemCategory::UserData | ItemCategory::External | ItemCategory::PointerFile
                );
                if protected_cat && !protected.default_checked {
                    assert!(
                        !same_or_child_path(&protected.path, &checked.path),
                        "checked item {} contains unchecked protected item {}",
                        checked.id,
                        protected.id
                    );
                }
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn victory_and_vodka_global_paths_and_junction_label() {
        let tmp = TempDir::new("globals");
        let local = tmp.path.join("Local");
        let roaming = tmp.path.join("Roaming");
        let nvidia_target = tmp.path.join("nvidia_target");
        let victory_install = tmp.path.join("VictoryInstall");
        let vodka_install = tmp.path.join("VodkaInstall");

        std::fs::create_dir_all(local.join("com.bybogdy.victory.launcher").join("EBWebView"))
            .unwrap();
        write_file(
            &local
                .join("com.bybogdy.victory.launcher")
                .join("EBWebView")
                .join("blob.bin"),
            &[7u8; 50],
        );
        std::fs::create_dir_all(&nvidia_target).unwrap();
        write_file(&nvidia_target.join("nv.dat"), &[8u8; 16]);
        std::fs::create_dir_all(&local).unwrap();
        make_junction(&local.join("VIctoryBogdy-NVIDIA"), &nvidia_target);

        // VODKA Local + Roaming directories.
        std::fs::create_dir_all(local.join("app.skuza.vodka")).unwrap();
        std::fs::create_dir_all(roaming.join("app.skuza.vodka")).unwrap();
        write_file(
            &roaming.join("app.skuza.vodka").join("launcher-config.json"),
            b"{\"a\":1}",
        );
        std::fs::create_dir_all(&victory_install).unwrap();
        std::fs::create_dir_all(&vodka_install).unwrap();

        let lookup = |_k: &str| -> Option<PathBuf> { None };
        let vplan = build_cleanup_plan_internal(
            "victory",
            "Victory Bogdy",
            &victory_install,
            &[],
            None,
            Some(&local),
            &lookup,
        );
        let eb = vplan
            .items
            .iter()
            .find(|i| i.id == "victory-ebwebview")
            .expect("victory ebwebview item");
        assert_eq!(eb.category, ItemCategory::Cache);
        assert!(eb.default_checked);
        assert_eq!(eb.size_bytes, 50);

        let nv = vplan
            .items
            .iter()
            .find(|i| i.id == "victory-nvidia")
            .expect("victory nvidia item");
        assert_eq!(nv.category, ItemCategory::JunctionLink);
        assert!(!nv.default_checked);
        assert_eq!(nv.size_bytes, 0);
        assert!(nv.label.contains("Junction"), "label={}", nv.label);
        assert_eq!(
            normalize_path_key(nv.junction_target.as_ref().expect("target")),
            normalize_path_key(&nvidia_target)
        );

        let vod = build_cleanup_plan_internal(
            "vodka",
            "VODKA",
            &vodka_install,
            &[],
            Some(&roaming),
            Some(&local),
            &lookup,
        );
        let local_item = vod
            .items
            .iter()
            .find(|i| i.id == "vodka-local")
            .expect("vodka local item");
        assert_eq!(local_item.category, ItemCategory::UserData);
        assert!(!local_item.default_checked);
        assert_eq!(local_item.path, local.join("app.skuza.vodka"));
        let roam_item = vod
            .items
            .iter()
            .find(|i| i.id == "vodka-roaming")
            .expect("vodka roaming item");
        assert_eq!(roam_item.category, ItemCategory::UserData);
        assert!(!roam_item.default_checked);
        assert_eq!(roam_item.size_bytes, b"{\"a\":1}".len() as u64);

        remove_junction_link_only(&local.join("VIctoryBogdy-NVIDIA")).unwrap();
        assert!(nvidia_target.join("nv.dat").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn junction_named_mods_stays_junction_link() {
        let tmp = TempDir::new("junction_name_priority");
        let install = tmp.path.join("Install");
        let target = tmp.path.join("TargetMods");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        write_file(&target.join("big.pak"), &[4u8; 4096]);
        let link = install.join("mods");
        make_junction(&link, &target);

        let lookup = |_k: &str| -> Option<PathBuf> { None };
        let plan =
            build_cleanup_plan_internal("vodka", "VODKA", &install, &[], None, None, &lookup);
        let item = plan.items.iter().find(|i| i.path == link).expect("mods item");
        assert_eq!(item.category, ItemCategory::JunctionLink);
        assert!(!item.default_checked);
        assert_eq!(item.size_bytes, 0);
        assert_eq!(
            normalize_path_key(item.junction_target.as_ref().expect("target")),
            normalize_path_key(&target)
        );
        for it in &plan.items {
            assert!(!same_or_child_path(&it.path, &target));
        }

        remove_junction_link_only(&link).unwrap();
        assert!(target.join("big.pak").is_file());
    }

    fn mk_cleanup_item(
        id: &str,
        category: ItemCategory,
        path: PathBuf,
        default_checked: bool,
    ) -> CleanupItem {
        CleanupItem {
            id: id.to_string(),
            label: id.to_string(),
            category,
            path,
            size_bytes: 0,
            default_checked,
            shared_with: Vec::new(),
            junction_target: None,
            note: String::new(),
            requires_uac: false,
        }
    }

    fn mk_plan(items: Vec<CleanupItem>) -> CleanupPlan {
        CleanupPlan {
            instance_id: "test".to_string(),
            instance_name: "Test".to_string(),
            items,
        }
    }

    #[test]
    fn execute_dry_run_never_deletes_and_reports_actions() {
        let tmp = TempDir::new("exec_dry");
        let cache = tmp.path.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let data = cache.join("shader.bin");
        write_file(&data, &[1u8; 128]);

        let plan = mk_plan(vec![mk_cleanup_item(
            "cache-1",
            ItemCategory::Cache,
            cache.clone(),
            true,
        )]);
        assert!(ExecuteOptions::default().dry_run);
        let report = execute_cleanup_selection(
            &plan,
            &|id| id == "cache-1",
            &ExecuteOptions::default(),
        )
        .expect("dry run ok");
        assert!(report.dry_run);
        assert_eq!(report.executed.len(), 1);
        assert_eq!(report.executed[0].action, "will-remove-dir");
        assert!(report.executed[0].ok);
        assert_eq!(report.executed[0].freed_bytes, 0);
        assert_eq!(report.total_freed_bytes, 0);
        assert!(cache.is_dir(), "dry_run must not delete directory");
        assert!(data.is_file(), "dry_run must not delete files");

        // Dry-run on a protected system path reports will-skip-protected, no deletion.
        let system_root = std::env::var_os("SystemRoot")
            .or_else(|| std::env::var_os("WINDIR"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let protected_path = system_root.join("System32").join("ck_uninstall_dryrun_guard_probe");
        let protected_plan = mk_plan(vec![mk_cleanup_item(
            "sys",
            ItemCategory::Program,
            protected_path,
            true,
        )]);
        let protected_report = execute_cleanup_selection(
            &protected_plan,
            &|_| true,
            &ExecuteOptions::default(),
        )
        .expect("dry run never deletes");
        assert_eq!(protected_report.executed.len(), 1);
        assert_eq!(protected_report.executed[0].action, "will-skip-protected");
        assert!(!protected_report.executed[0].ok);
    }

    #[test]
    fn execute_real_removes_regular_cache_dir_and_file() {
        let tmp = TempDir::new("exec_real");
        let cache = tmp.path.join("cache_dir");
        std::fs::create_dir_all(cache.join("nested")).unwrap();
        write_file(&cache.join("a.bin"), &[2u8; 100]);
        write_file(&cache.join("nested").join("b.bin"), &[3u8; 40]);
        let loose_file = tmp.path.join("stale.log");
        write_file(&loose_file, b"logdata");

        let plan = mk_plan(vec![
            mk_cleanup_item("cache", ItemCategory::Cache, cache.clone(), true),
            mk_cleanup_item("file", ItemCategory::Program, loose_file.clone(), true),
            mk_cleanup_item("unchecked", ItemCategory::UserData, tmp.path.join("keep"), false),
        ]);
        let report = execute_cleanup_selection(
            &plan,
            &|id| id == "cache" || id == "file",
            &ExecuteOptions { dry_run: false },
        )
        .expect("real execution ok");
        assert!(!report.dry_run);
        assert_eq!(report.executed.len(), 2);
        let cache_item = report.executed.iter().find(|i| i.id == "cache").unwrap();
        assert!(cache_item.ok, "cache delete failed: {:?}", cache_item.error);
        assert_eq!(cache_item.action, "removed-dir");
        assert_eq!(cache_item.freed_bytes, 140);
        let file_item = report.executed.iter().find(|i| i.id == "file").unwrap();
        assert!(file_item.ok);
        assert_eq!(file_item.action, "removed-file");
        assert_eq!(file_item.freed_bytes, 7);
        assert_eq!(report.total_freed_bytes, 147);
        assert!(!cache.exists(), "cache directory should be deleted");
        assert!(!loose_file.exists(), "plain file should be deleted");
    }

    #[cfg(windows)]
    #[test]
    fn execute_junction_only_removes_link_and_keeps_target_intact() {
        let tmp = TempDir::new("exec_junction");
        let install = tmp.path.join("install");
        let target = tmp.path.join("outside_target");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(target.join("nested")).unwrap();
        let precious = target.join("nested").join("save.dat");
        write_file(&precious, &[9u8; 300]);
        let link = install.join("mods_link");
        make_junction(&link, &target);

        // Plan deliberately mislabels the item as a regular Program dir (live detection must win).
        let plan = mk_plan(vec![mk_cleanup_item(
            "mislabeled",
            ItemCategory::Program,
            link.clone(),
            true,
        )]);

        let dry = execute_cleanup_selection(
            &plan,
            &|_| true,
            &ExecuteOptions { dry_run: true },
        )
        .expect("dry run junction");
        assert_eq!(dry.executed.len(), 1);
        assert_eq!(dry.executed[0].action, "will-remove-junction-only");
        assert!(is_reparse_point(&link), "dry run must keep junction");

        let report = execute_cleanup_selection(
            &plan,
            &|_| true,
            &ExecuteOptions { dry_run: false },
        )
        .expect("real junction remove ok");
        assert_eq!(report.executed.len(), 1);
        assert!(
            report.executed[0].ok,
            "junction remove failed: {:?}",
            report.executed[0].error
        );
        assert_eq!(report.executed[0].action, "removed-junction-only");
        assert_eq!(report.executed[0].freed_bytes, 0);
        assert_eq!(report.total_freed_bytes, 0);
        assert!(
            std::fs::symlink_metadata(&link).is_err(),
            "junction link node must be gone"
        );
        assert!(target.is_dir(), "junction target directory must survive");
        assert_eq!(
            std::fs::read(&precious).expect("target file must still exist"),
            vec![9u8; 300]
        );
    }

    #[test]
    fn execute_refuses_checked_parent_containing_unchecked_child() {
        let tmp = TempDir::new("exec_overlap");
        let parent = tmp.path.join("parent_dir");
        let child = parent.join("child_userdata");
        std::fs::create_dir_all(&child).unwrap();
        let keep_file = child.join("save.sav");
        write_file(&keep_file, b"precious-save");
        write_file(&parent.join("program.bin"), b"prog");

        let plan = mk_plan(vec![
            mk_cleanup_item("parent", ItemCategory::Program, parent.clone(), true),
            mk_cleanup_item("child", ItemCategory::UserData, child.clone(), false),
        ]);
        let result = execute_cleanup_selection(
            &plan,
            &|id| id == "parent",
            &ExecuteOptions { dry_run: false },
        );
        let err = result.expect_err("must reject parent containing unchecked child");
        assert!(
            err.contains("未勾选子项冲突") || err.contains("未勾选"),
            "error should explain unchecked child conflict: {}",
            err
        );
        assert!(parent.is_dir());
        assert!(child.is_dir());
        assert_eq!(std::fs::read(&keep_file).unwrap(), b"precious-save");
    }

    #[test]
    fn execute_pointer_file_only_deletes_itself() {
        let tmp = TempDir::new("exec_pointer");
        let suspect_local = tmp.path.join("Local").join("Suspect");
        std::fs::create_dir_all(&suspect_local).unwrap();
        let home_txt = suspect_local.join("home.txt");
        write_file(&home_txt, br"D:\Tools\LauncherSample");
        let sibling = suspect_local.join("launcher-cache.json");
        write_file(&sibling, b"{}");
        let expected_len = std::fs::metadata(&home_txt).unwrap().len();

        let plan = mk_plan(vec![
            mk_cleanup_item(
                "suspect-home-txt",
                ItemCategory::PointerFile,
                home_txt.clone(),
                true,
            ),
            mk_cleanup_item(
                "other",
                ItemCategory::Cache,
                sibling.clone(),
                false,
            ),
        ]);
        let report = execute_cleanup_selection(
            &plan,
            &|id| id == "suspect-home-txt",
            &ExecuteOptions { dry_run: false },
        )
        .expect("pointer delete ok");
        assert_eq!(report.executed.len(), 1);
        assert!(report.executed[0].ok);
        assert_eq!(report.executed[0].action, "removed-pointer-file");
        assert_eq!(report.executed[0].freed_bytes, expected_len);
        assert_eq!(report.total_freed_bytes, expected_len);
        assert!(!home_txt.exists(), "home.txt should be gone");
        assert!(suspect_local.is_dir(), "containing directory must stay");
        assert!(sibling.is_file(), "unchecked sibling must stay");
    }

    #[test]
    fn execute_rejects_protected_roots_and_install_ancestor() {
        let local_app_data = env_dir("LOCALAPPDATA").map(PathBuf::from);
        let user_profile = env_dir("USERPROFILE").map(PathBuf::from);
        let system_root = std::env::var_os("SystemRoot")
            .or_else(|| std::env::var_os("WINDIR"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));

        let mut protected_items = vec![mk_cleanup_item(
            "sys-sub",
            ItemCategory::Program,
            system_root.join("System32").join("kernel32.dll"),
            true,
        )];
        if let Some(p) = &local_app_data {
            protected_items.push(mk_cleanup_item(
                "local-root",
                ItemCategory::Program,
                p.clone(),
                true,
            ));
        }
        if let Some(p) = &user_profile {
            protected_items.push(mk_cleanup_item(
                "user-root",
                ItemCategory::Program,
                p.clone(),
                true,
            ));
        }
        let plan = mk_plan(protected_items);
        let err = execute_cleanup_selection(&plan, &|_| true, &ExecuteOptions { dry_run: false })
            .expect_err("protected paths must be rejected");
        assert!(err.contains("拒绝"), "unexpected error: {}", err);
        // Nothing was touched: directories still exist.
        assert!(system_root.is_dir());
        if let Some(p) = &local_app_data {
            assert!(p.is_dir());
        }

        // Ancestor containing inferred install_dir must be rejected.
        let tmp = TempDir::new("exec_ancestor");
        let sandbox = tmp.path.join("sandbox");
        let install = sandbox.join("Vodka");
        let cache = install.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let keep = cache.join("keep.bin");
        write_file(&keep, &[5u8; 16]);
        let plan2 = mk_plan(vec![
            mk_cleanup_item(
                "inst-cache-0123456789abcdef",
                ItemCategory::Cache,
                cache.clone(),
                false,
            ),
            mk_cleanup_item(
                "ancestor",
                ItemCategory::Program,
                sandbox.clone(),
                true,
            ),
        ]);
        let err2 = execute_cleanup_selection(
            &plan2,
            &|id| id == "ancestor",
            &ExecuteOptions { dry_run: false },
        )
        .expect_err("ancestor of install dir must be rejected");
        assert!(err2.contains("拒绝"), "unexpected error: {}", err2);
        assert!(sandbox.is_dir());
        assert!(keep.is_file());
    }

    #[test]
    fn execute_refuses_plan_marked_junction_that_is_now_real_dir() {
        let tmp = TempDir::new("exec_fake_junction");
        let real_dir = tmp.path.join("was_junction_now_dir");
        std::fs::create_dir_all(&real_dir).unwrap();
        let file = real_dir.join("keep.txt");
        write_file(&file, b"keep");

        let mut item = mk_cleanup_item("link", ItemCategory::JunctionLink, real_dir.clone(), true);
        item.junction_target = Some(tmp.path.join("somewhere"));
        let plan = mk_plan(vec![item]);
        let report = execute_cleanup_selection(
            &plan,
            &|_| true,
            &ExecuteOptions { dry_run: false },
        )
        .expect("returns report");
        assert_eq!(report.executed.len(), 1);
        assert!(!report.executed[0].ok);
        assert_eq!(report.executed[0].action, "skipped-protected");
        assert!(real_dir.is_dir());
        assert!(file.is_file());
    }

    #[test]
    fn public_build_cleanup_plan_wrapper_smoke() {
        let tmp = TempDir::new("public_smoke");
        let install = tmp.path.join("VODKA");
        std::fs::create_dir_all(&install).unwrap();
        write_file(&install.join("vodka.exe"), b"MZ");
        let plan = build_cleanup_plan("vodka", "VODKA", &install, &[]);
        assert_eq!(plan.instance_id, "vodka");
        assert_eq!(plan.instance_name, "VODKA");
        assert!(plan
            .items
            .iter()
            .any(|i| i.path == install.join("vodka.exe")));
        let mut seen = std::collections::HashSet::new();
        for item in &plan.items {
            assert!(seen.insert(normalize_path_key(&item.path)));
        }
        assert_junction_invariant(&plan);
    }
}


#[cfg(test)]
mod portable_cleanup_tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "ck-port-uninst-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn portable_install_dir_classifies_configs_and_saves_safely() {
        let root = temp_root("cls");
        let inst = root.join("VC");
        std::fs::create_dir_all(inst.join("webview")).unwrap();
        std::fs::create_dir_all(inst.join("data").join("7952987A")).unwrap();
        std::fs::write(inst.join("launcher-config.json"), b"{\"paths\":{}}").unwrap();
        std::fs::write(inst.join("launcher-window.json"), b"{}").unwrap();
        std::fs::write(inst.join("playtime.json"), b"{}").unwrap();
        std::fs::write(inst.join("vodka-portable.txt"), b"").unwrap();
        std::fs::write(inst.join("webview").join("c.bin"), b"12345").unwrap();
        std::fs::write(inst.join("data").join("7952987A").join("save.dat"), b"save").unwrap();

        let plan = build_cleanup_plan_internal("vodka-continued", "VC", &inst, &[], None, None, &|_: &str| None);
        let find = |prefix: &str| plan.items.iter().find(|i| i.id.starts_with(prefix)).unwrap_or_else(|| panic!("missing item prefix {}", prefix));

        let cfg = find("inst-portable-config-");
        assert_eq!(cfg.category, ItemCategory::UserData);
        assert!(!cfg.default_checked, "便携 launcher-config.json 默认不勾选清理");

        let marker = find("inst-portable-marker-");
        assert_eq!(marker.category, ItemCategory::PointerFile);
        assert!(!marker.default_checked, "便携标记默认不勾选清理");

        let wv = find("inst-webview-cache-");
        assert_eq!(wv.category, ItemCategory::Cache);
        assert!(wv.default_checked, "便携 webview 缓存可安全清理默认勾选");

        let data_item = find("inst-userdata-");
        assert_eq!(data_item.category, ItemCategory::UserData);
        assert!(!data_item.default_checked, "data 存档目录默认保留不勾选");

        // 选中便携配置时走 execute_cleanup_selection 不得与未选子项冲突报错
        let _ = find("inst-portable-state-");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn shared_appdata_tracks_nonportable_family_instances() {
        let root = temp_root("shared");
        let roaming = root.join("Roaming");
        let local = root.join("Local");
        std::fs::create_dir_all(roaming.join("app.skuza.vodka")).unwrap();
        std::fs::write(roaming.join("app.skuza.vodka").join("launcher-config.json"), b"{}").unwrap();
        let vdir = root.join("Vodka");
        let vc_dir = root.join("VC");
        std::fs::create_dir_all(&vdir).unwrap();
        std::fs::create_dir_all(&vc_dir).unwrap();

        let dirs_both_np = vec![
            ("vodka".to_string(), vdir.clone()),
            ("vodka-continued".to_string(), vc_dir.clone()),
        ];
        let p_v = build_cleanup_plan_internal("vodka", "VODKA", &vdir, &dirs_both_np, Some(&roaming), Some(&local), &|_: &str| None);
        let r_v = p_v.items.iter().find(|i| i.id == "vodka-roaming").unwrap();
        assert!(r_v.shared_with.iter().any(|s| s == "vodka-continued"), "VC 非便携时 VODKA 的 AppData 必须标记与 VC 共享");

        // VC 变成便携后：VC 的 AppData 项共享方只剩 VODKA；VODKA 的 AppData 项不再把 VC 列为使用方
        std::fs::write(vc_dir.join("vodka-portable.txt"), b"").unwrap();
        std::fs::write(vc_dir.join("launcher-config.json"), b"{}").unwrap();
        let p_v_after = build_cleanup_plan_internal("vodka", "VODKA", &vdir, &dirs_both_np, Some(&roaming), Some(&local), &|_: &str| None);
        let r_v_after = p_v_after.items.iter().find(|i| i.id == "vodka-roaming").unwrap();
        assert!(!r_v_after.shared_with.iter().any(|s| s == "vodka-continued"), "VC 便携后不再写 AppData，VODKA 清理页不应再把 VC 列为 AppData 共享方");

        let p_vc = build_cleanup_plan_internal("vodka-continued", "VC", &vc_dir, &dirs_both_np, Some(&roaming), Some(&local), &|_: &str| None);
        let r_vc = p_vc.items.iter().find(|i| i.id == "vodka-roaming").unwrap();
        assert!(r_vc.shared_with.iter().any(|s| s == "vodka"), "VC 虽便携但 AppData 仍被 VODKA 使用，对 VC 卸载仍须标共享防误删");
        assert!(!r_vc.default_checked);
        // VC 安装目录内的本地 launcher-config.json 默认不勾选
        assert!(p_vc.items.iter().all(|i| !i.path.ends_with("launcher-config.json") || !i.default_checked));

        std::fs::remove_dir_all(&root).unwrap();
    }
}
