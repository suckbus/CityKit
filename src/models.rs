use crate::theme::ThemeKind;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub theme: ThemeKind,
    pub mirror_primary: String,
    pub mirror_fallbacks: String, // comma/newline separated
    pub scan_roots: Vec<String>,
    pub custom_paths: HashMap<String, String>, // profile_id -> install dir override
    pub tool_mirror_url: String,
    #[serde(default)]
    pub backups_dir: String,
    #[serde(default)]
    pub manual_sort: bool,
    #[serde(default)]
    pub instance_order: Vec<String>,
    #[serde(default)]
    pub allow_desktop_launch: bool,
    #[serde(default)]
    pub last_patch_notes_version: String,
    #[serde(default)]
    pub mod_custom_targets: Vec<String>,
    #[serde(default)]
    pub kero_pkg_source: String,
    #[serde(default)]
    pub menyoo_pkg_source: String,
    /// 修改器官方包下载/解压缓存目录（留空使用默认 CityKitData\mod-cache）
    #[serde(default)]
    pub mod_cache_dir: String,
    /// 首次启动引导（选择/自动扫描启动器目录）是否已完成或跳过
    #[serde(default)]
    pub first_run_prompted: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeKind::City,
            mirror_primary: "https://gh-proxy.com/".into(),
            mirror_fallbacks: "https://ghfast.top/".into(),
            scan_roots: Vec::new(),
            custom_paths: HashMap::new(),
            tool_mirror_url: "https://gh-proxy.com/".into(),
            backups_dir: String::new(),
            manual_sort: false,
            instance_order: Vec::new(),
            allow_desktop_launch: false,
            last_patch_notes_version: String::new(),
            mod_custom_targets: Vec::new(),
            kero_pkg_source: String::new(),
            menyoo_pkg_source: String::new(),
            mod_cache_dir: String::new(),
            first_run_prompted: false,
        }
    }
}

impl AppSettings {
    pub fn fallbacks_vec(&self) -> Vec<String> {
        self.mirror_fallbacks
            .split([',', '\n', ';'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn data_root() -> PathBuf {
        static CACHE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        CACHE.get_or_init(|| {
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|p| p.to_path_buf()))
                .unwrap_or_else(|| std::env::temp_dir());
            let candidate = exe_dir.join("CityKitData");
            if std::fs::create_dir_all(&candidate).is_ok() {
                candidate
            } else {
                let fb = std::env::var_os("LOCALAPPDATA")
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir)
                    .join("CityKit");
                let _ = std::fs::create_dir_all(&fb);
                fb
            }
        }).clone()
    }

    pub fn config_path() -> PathBuf {
        Self::data_root().join("config.json")
    }

    /// 修改器下载/解压缓存目录（自定义为空时回退到 CityKitData\mod-cache）。
    pub fn mod_cache_root_path(&self) -> PathBuf {
        let t = self.mod_cache_dir.trim();
        if t.is_empty() {
            Self::data_root().join("mod-cache")
        } else {
            PathBuf::from(t)
        }
    }

    pub fn load() -> Self {
        let p = Self::config_path();
        if let Ok(s) = std::fs::read_to_string(p) {
            if let Ok(mut v) = serde_json::from_str::<AppSettings>(&s) {
                // 旧版独立的 larp 档位已合并进 LarpCity：迁移旧自定义路径与手动排序记录
                if let Some(old_path) = v.custom_paths.remove("larp") {
                    v.custom_paths.entry("larpcity".to_string()).or_insert(old_path);
                }
                v.instance_order.retain(|id| id != "larp");
                return v;
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<(), String> {
        let p = Self::config_path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let txt = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(p, txt).map_err(|e| e.to_string())?;
        set_mod_cache_root(self.mod_cache_root_path());
        Ok(())
    }
}

static MOD_CACHE_ROOT_CACHE: std::sync::OnceLock<Mutex<PathBuf>> = std::sync::OnceLock::new();

/// 更新全局生效的修改器缓存根目录（App 启动与设置保存时调用）。
pub fn set_mod_cache_root(p: PathBuf) {
    let cell = MOD_CACHE_ROOT_CACHE.get_or_init(|| Mutex::new(PathBuf::new()));
    if let Ok(mut guard) = cell.lock() {
        *guard = p;
    }
}

/// 供后台线程/静态函数读取当前生效的修改器缓存根目录。
pub fn mod_cache_root_cached() -> PathBuf {
    let cell = MOD_CACHE_ROOT_CACHE.get_or_init(|| Mutex::new(PathBuf::new()));
    if let Ok(guard) = cell.lock() {
        if !guard.as_os_str().is_empty() {
            return guard.clone();
        }
    }
    AppSettings::default().mod_cache_root_path()
}

#[derive(Debug, Clone)]
pub struct InstanceInfo {
    pub profile_id: String,
    pub name: String,
    pub install_dir: PathBuf,
    pub engine_exe: Option<PathBuf>,
    pub launcher_exe: Option<PathBuf>,
    pub version: Option<String>,
    pub installed: bool,
    pub icon_exe: Option<PathBuf>,
    pub fallback_icon_id: String,
}

#[derive(Debug, Clone)]
pub struct BgTask {
    pub id: u64,
    pub title: String,
    pub status: String,
    pub done: bool,
    pub ok: bool,
    pub cancel: Option<Arc<AtomicBool>>,
}

#[derive(Debug, Clone)]
pub struct LogLine {
    pub time: String,
    pub level: String,
    pub text: String,
}

pub type SharedLogs = Arc<Mutex<Vec<LogLine>>>;

pub fn push_log(logs: &SharedLogs, level: &str, text: impl Into<String>) {
    let t = chrono_now_hms();
    if let Ok(mut v) = logs.lock() {
        v.push(LogLine {
            time: t,
            level: level.to_string(),
            text: text.into(),
        });
        if v.len() > 500 {
            let drain = v.len() - 500;
            v.drain(0..drain);
        }
    }
}

pub fn chrono_now_hms() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
        + 8 * 3600; // UTC+8 display
    let h = (secs / 3600) % 24;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}
