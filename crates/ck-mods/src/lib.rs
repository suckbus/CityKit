//! Kerosene & Menyoo DX12 rule models extracted from official Kerosene install.bat / INSTALL.txt
//! (read-only reference) and local package layout — pure offline planner (no file writes to game dirs).

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PackageVariantRule {
    pub variant_id: String,        // "larp" | "victory-darner" | "any-bogdy"
    pub zip_pattern: String,       // exact official filename pattern from release (e.g. Kerosene-0.15.0-alpha-larp.zip)
    pub applies_to_profiles: Vec<String>, // CityKit profile ids
    pub notes: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct HotkeyRule {
    pub profile_key: String,       // launcher profile id or family ("larp-family", "darner", "victory", etc.)
    pub default_key: String,       // e.g. "F4", "F7", "F6"
    pub conflicting_launcher_keys: Vec<String>,
    pub source_evidence: String,   // which file/line/section this came from
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct KerosenePlanInput {
    pub launcher_profile_id: String,
    pub kerosene_version: String,  // e.g. "0.15.0-alpha" (used to fill filename pattern)
    pub target_dir: std::path::PathBuf,
    pub hotkey: String,
    pub chinese_menu: bool,
    pub locale_key_name: String,   // exact config key name found in install.bat/INSTALL.txt (or "" if unverified)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct PlannedFileOp {
    pub rel_dest: String,
    pub action: String,            // "copy" | "backup-existing" | "write-config" | "skip-conflict"
    pub note: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct KerosenePlan {
    pub variant_id: String,
    pub zip_filename: String,
    pub hotkey: String,
    pub chinese_menu: bool,
    pub locale_key_name: String,
    pub warnings: Vec<String>,
    pub file_ops: Vec<PlannedFileOp>,
    pub backup_dir_relative_hint: String,
}

const BACKUP_DIR_HINT: &str = "Kerosene-backup";
const OFFICIAL_FALLBACK_VERSION: &str = "0.15.0-alpha";

/// Static package variant table derived from official INSTALL.txt / install.bat.
pub fn package_variants() -> Vec<PackageVariantRule> {
    vec![
        PackageVariantRule {
            variant_id: "larp".to_string(),
            zip_pattern: "Kerosene-{}-larp.zip".to_string(),
            applies_to_profiles: vec![
                "vodka".to_string(),
                "tequila".to_string(),
                "lmb".to_string(),
                "larpcity".to_string(),
                "larp".to_string(),
                "vodka-continued".to_string(),
            ],
            notes: "INSTALL.txt 第 4-6 行：本 zip 面向 larp（CNF）及其分支（GIMZZY's larp、larp-amd、larp-more-better、Nerr、Vodka、vodka-rdna、MiniXS、bandaid、SHADDER 等）；install.bat 的 :install_larp 复制 bin\\xinput1_4.dll + mods\\，:install_vodka 把包内 bin\\xinput1_4.dll 放到 exe 旁（无 bin 目录）。".to_string(),
        },
        PackageVariantRule {
            variant_id: "victory-darner".to_string(),
            zip_pattern: "Kerosene-{}-victory-darner.zip".to_string(),
            applies_to_profiles: vec!["darner".to_string()],
            notes: "INSTALL.txt 第 6 行原文：'For VIctory, foxhound or darner, download Kerosene-0.15.0-alpha-victory-darner.zip instead.'；install.bat 的 :install_darner 只把 mods\\ 内容装到 %LOCALAPPDATA%\\darner\\mods（无 xinput1_4.dll 加载器），darner 菜单键 F6。".to_string(),
        },
        PackageVariantRule {
            variant_id: "any-bogdy".to_string(),
            zip_pattern: "Kerosene-{}-larp.zip".to_string(),
            applies_to_profiles: vec!["victory".to_string()],
            notes: "INSTALL.txt 第 268 行原文：'Either Kerosene zip works for both of these.'（DarlingLucia 与 VIctory Bogdy）。即 Kerosene-{}-larp.zip 与 Kerosene-{}-victory-darner.zip 两包任选；install.bat 的 :install_bogdy 只复制 mods\\ 到 victory-amd.exe 旁的 mods 文件夹（无加载器），默认规划选用 larp 包并在 warnings 说明两包任选与建议。".to_string(),
        },
    ]
}

/// Resolve variant for a CityKit profile id ("vodka","tequila","lmb","larpcity","larp","continued"/"vodka-continued","darner","victory" etc.).
pub fn resolve_variant_for_profile(profile_id: &str) -> String {
    match canonical_profile(profile_id).as_str() {
        "darner" => "victory-darner".to_string(),
        "victory" => "any-bogdy".to_string(),
        _ => "larp".to_string(),
    }
}

/// Default menu hotkey for a CityKit launcher profile id (from official INSTALL.txt table).
pub fn default_hotkey_for_profile(profile_id: &str) -> String {
    match canonical_profile(profile_id).as_str() {
        "darner" => "F6".to_string(),
        "victory" => "F4".to_string(), // Victory Bogdy: INSTALL.txt 第 276 行 "VIctory Bogdy (menu F4 ...)"
        "nerr" => "F5".to_string(),
        "nerr7" => "F11".to_string(),
        "darlinglucia" => "F9".to_string(),
        "victory-foxhound" => "F7".to_string(),
        _ => "F4".to_string(),
    }
}

/// All known launcher hotkey rules (for UI dropdown conflict hints).
pub fn hotkey_rules() -> Vec<HotkeyRule> {
    vec![
        HotkeyRule {
            profile_key: "larp-family".to_string(),
            default_key: "F4".to_string(),
            conflicting_launcher_keys: vec![
                "F2".to_string(),
                "F5".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F9".to_string(),
                "F10".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 67-73 行：'Open the menu: F4 ... larp uses F5 (force on-foot ...), F6 (lets the mouse go), F7 (its first-person view), F8 (vehicle camera auto-center), F9 and F10 itself (GIMZZY's build also F2), so Kerosene doesn't take those (0.10.2: the menu was on F5 before ...)'；第 441 行：'The menu key under larp is F4 since Kerosene 0.10.2'。install.bat 第 862/1178/1249 行也提示 'open the menu with F4'。".to_string(),
        },
        HotkeyRule {
            profile_key: "larp".to_string(),
            default_key: "F4".to_string(),
            conflicting_launcher_keys: vec![
                "F2".to_string(),
                "F5".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F9".to_string(),
                "F10".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 67 行 'Open the menu: F4'；第 70-73 行列出 larp 自用 F5-F10（GIMZZY 构建还占用 F2），Kerosene 自 0.10.2 起避开这些键。".to_string(),
        },
        HotkeyRule {
            profile_key: "vodka".to_string(),
            default_key: "F4".to_string(),
            conflicting_launcher_keys: vec![
                "F5".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F9".to_string(),
                "F10".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 126 行 'Start the game with Play in the Vodka launcher and press F4.'；第 139-142 行：'Vodka uses F5 (force on foot), F6 (cursor lock), F7 (its first-person view), F8 (vehicle camera auto-center), F9 (performance HUD) and F10 (its settings menu) itself, so under Vodka Kerosene's keys are F4 menu ...'。".to_string(),
        },
        HotkeyRule {
            profile_key: "vodka-continued".to_string(),
            default_key: "F4".to_string(),
            conflicting_launcher_keys: vec![
                "F5".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F9".to_string(),
                "F10".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 127-128 行：'Vodka Continued (vodka-continued.exe) and Tequila (tequila.exe) are laid out the same: read their .exe where this says vodka.exe. Neither has been played with Kerosene yet.'；沿用第 139-142 行 Vodka 的 F4 菜单与 F5-F10 占用表；install.bat 第 1249 行打印 F4。".to_string(),
        },
        HotkeyRule {
            profile_key: "tequila".to_string(),
            default_key: "F4".to_string(),
            conflicting_launcher_keys: vec![
                "F5".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F9".to_string(),
                "F10".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 127-128 行说明 Tequila 布局同 Vodka（按 vodka.exe 读）；沿用第 139-142 行 Vodka 的 F4 菜单与 F5-F10 占用表；install.bat 第 1418-1420 行把 Tequila 交给 :install_vodka，第 1249 行打印 F4。".to_string(),
        },
        HotkeyRule {
            profile_key: "vodka-rdna".to_string(),
            default_key: "F4".to_string(),
            conflicting_launcher_keys: vec![
                "F5".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F9".to_string(),
                "F10".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 149-152 行：'vodka-rdna ... is laid out like Vodka ... and has Vodka's keys: everything in VODKA above applies to it.'，故菜单键 F4，Vodka 占用 F5-F10。".to_string(),
        },
        HotkeyRule {
            profile_key: "lmb".to_string(),
            default_key: "F4".to_string(),
            conflicting_launcher_keys: vec![
                "F5".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F9".to_string(),
                "F10".to_string(),
                "Ctrl+F12".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 217-221 行：'Start the game with larp-launcher.exe and press F4. larp-more-better uses larp's F5 (force on-foot), F7 (first person), F8 (vehicle camera auto-center), F9 (performance HUD), F10 (its settings panel) and Ctrl+F12 (a bug bundle) itself, so Kerosene's keys there are larp's ... menu F4 ...'；install.bat 第 1473 行打印 F4 并注明占用 F5-F10、Ctrl+F12。".to_string(),
        },
        HotkeyRule {
            profile_key: "larpcity".to_string(),
            default_key: "F4".to_string(),
            conflicting_launcher_keys: vec![
                "F5".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F9".to_string(),
                "F10".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 4-5 行把 LarpCity 列为 larp 的分支之一，第 67-73 行给出 larp 默认菜单 F4 与 F5-F10 占用；install.bat 未单列 LarpCity 分支，按 larp 通用布局 :install_larp 处理。".to_string(),
        },
        HotkeyRule {
            profile_key: "bandaid".to_string(),
            default_key: "F4".to_string(),
            conflicting_launcher_keys: vec![
                "F5".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F9".to_string(),
                "F10".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 195-198 行：'Start it with series-x.cmd (or bandaid-launcher.exe) and press F4. Kerosene runs as larp there: bandaid uses F10 (its settings, and letting the mouse go), F9 (its performance panel) and F7 (its first-person view, when it's on) itself, and Kerosene keeps off larp's F5 to F10.'；install.bat 第 1178 行打印 F4。".to_string(),
        },
        HotkeyRule {
            profile_key: "shadder".to_string(),
            default_key: "F4".to_string(),
            conflicting_launcher_keys: vec![
                "F5".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F9".to_string(),
                "F10".to_string(),
                "F11".to_string(),
                "Insert".to_string(),
                "[".to_string(),
                "]".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 249-253 行：'Start the game with Shadder.exe and press F4. SHADDER uses F5 (on-foot mode), F6 (cursor lock), F7 (first person), F8 (vehicle camera auto-center), F9 (performance HUD), F10 (its settings), F11 (borderless full screen), Insert (camera auto-center) and [ / ] (aim sensitivity) itself, so Kerosene's keys there are: menu F4 ...'；install.bat 第 1494 行打印 F4 并列出占用 F5-F11、Insert、Home、[、]。".to_string(),
        },
        HotkeyRule {
            profile_key: "minixs".to_string(),
            default_key: "F4".to_string(),
            conflicting_launcher_keys: vec![
                "F1".to_string(),
                "F3".to_string(),
                "F5".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F10".to_string(),
                "F12".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 168-171 行：'Start the game with MiniXS and press F4. MiniXS uses F1 and F10 (its menu), F3 (its panel), F5 (force on-foot), F6 (mouse), F7 (first person), F8 (camera auto-center) and F12 (screenshot) itself, so Kerosene's keys there are: menu F4 ...'；install.bat 第 1720 行打印 F4。".to_string(),
        },
        HotkeyRule {
            profile_key: "nerr".to_string(),
            default_key: "F5".to_string(),
            conflicting_launcher_keys: vec![
                "F1".to_string(),
                "F2".to_string(),
                "F3".to_string(),
                "F4".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F9".to_string(),
                "F10".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 99 行 'Press F5'；第 101-103 行：'Nerr uses F1 to F4 (settings, FPS advisor, performance panel, pipeline panel), F6 and F9 (mouse), F7 (Menyoo) and F10 (settings) itself, so Kerosene's keys there are its own: menu F5 ...'；install.bat 第 1077 行打印 F5。".to_string(),
        },
        HotkeyRule {
            profile_key: "nerr7".to_string(),
            default_key: "F11".to_string(),
            conflicting_launcher_keys: Vec::new(),
            source_evidence: "INSTALL.txt 第 87-88 行：'Press F11 for the menu. Nerr sets Kerosene's keys at every Play: menu F11, Clean Recording Page Down, Ghost Observer Page Up, Noclip End, First Person F12, Spooner Mode Delete.'；install.bat 第 1034 行：'F11 (Nerr 7 sets Kerosene's keys itself; see its Mods page)'（由 Nerr 7 每次启动时自行设置按键）。".to_string(),
        },
        HotkeyRule {
            profile_key: "darlinglucia".to_string(),
            default_key: "F9".to_string(),
            conflicting_launcher_keys: vec![
                "F1".to_string(),
                "F3".to_string(),
                "F4".to_string(),
                "F5".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F10".to_string(),
                "F12".to_string(),
                "Insert".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 272 行：'DarlingLucia (menu F9)'；install.bat 第 1561-1562 行：'It has a mod menu of its own (F4, Insert) and keeps F1, F3 to F8, F10 and F12: Kerosene's menu is F9 there.'，第 1572 行安装时打印 F9。".to_string(),
        },
        HotkeyRule {
            profile_key: "darner".to_string(),
            default_key: "F6".to_string(),
            conflicting_launcher_keys: vec!["F1".to_string(), "F7".to_string()],
            source_evidence: "install.bat 第 712 行：:install_darner 调用 :install_mods ... 'F6 (darner keeps F7 for itself)'；第 679 行注明 darner 的 F1 菜单（'the DARNER FOLDER picked in darner's F1 menu'）。INSTALL.txt 第 6 行只说明 darner 需下载 victory-darner 包，未列出 darner 菜单键，故键值、占用以官方 install.bat 为准。".to_string(),
        },
        HotkeyRule {
            profile_key: "victory-foxhound".to_string(),
            default_key: "F7".to_string(),
            conflicting_launcher_keys: Vec::new(),
            source_evidence: "install.bat 第 284 行与第 1414 行：:install_mods ... 'VIctory / foxhound / Ocean Drive' ... 'F7'；INSTALL.txt 第 6 行：'For VIctory, foxhound or darner, download Kerosene-0.15.0-alpha-victory-darner.zip instead.'（INSTALL.txt 未单列该系菜单键，键值取自官方 install.bat）。注意这不是 Victory Bogdy（Bogdy 见 victory 规则：F4）。".to_string(),
        },
        HotkeyRule {
            profile_key: "victory".to_string(),
            default_key: "F4".to_string(),
            conflicting_launcher_keys: vec![
                "F2".to_string(),
                "F5".to_string(),
                "F6".to_string(),
                "F7".to_string(),
                "F8".to_string(),
                "F9".to_string(),
                "F10".to_string(),
            ],
            source_evidence: "INSTALL.txt 第 276 行：'VIctory Bogdy (menu F4; not played with Kerosene yet)'；install.bat 第 1635 行：'F4 (Bogdy keeps F5 to F10, and F2 for its own menu)'，第 1607-1608 行：Bogdy 自有菜单 Bogdy Menu（F2），应与 Kerosene 二选一。".to_string(),
        },
    ]
}

/// Returns exact config key name & value that Kerosene uses for Simplified Chinese menu language,
/// as evidenced by official install.bat / INSTALL.txt (and locale file naming convention).
/// Return Some((section_or_path_description, key_name, value)) or None if not found in files.
pub fn detect_chinese_config_key(
    install_bat_text: &str,
    install_txt_text: &str,
) -> Option<(String, String, String)> {
    for text in [install_bat_text, install_txt_text] {
        for line in text.lines() {
            let trimmed = line.trim_start();
            if trimmed.is_empty() {
                continue;
            }
            // Skip pure comments in batch / ini / markdown-style lines that cannot be executable writes.
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("rem ")
                || lower.starts_with("@rem")
                || lower.starts_with("::")
                || trimmed.starts_with('#')
                || trimmed.starts_with(';')
            {
                continue;
            }
            let Some((key, value)) = extract_assignment(line) else {
                continue;
            };
            if !is_language_key(&key) || !is_simplified_chinese_value(&value) {
                continue;
            }
            let path = extract_config_path(line)
                .unwrap_or_else(|| "官方脚本中的配置文件写入命令行".to_string());
            return Some((path, key, value));
        }
    }
    None
}

/// Build a pure in-memory installation plan (read-only filesystem check of target_dir allowed ONLY to
/// inspect existing entry files for conflict warnings; NEVER writes into target_dir).
pub fn build_kerosene_plan(input: &KerosenePlanInput, install_bat_text: &str) -> KerosenePlan {
    let canonical = canonical_profile(&input.launcher_profile_id);
    let layout = profile_layout(&canonical);
    let variant_id = resolve_variant_for_profile(&input.launcher_profile_id);
    let version = {
        let v = input.kerosene_version.trim();
        if v.is_empty() {
            OFFICIAL_FALLBACK_VERSION
        } else {
            v
        }
    };

    let mut warnings: Vec<String> = Vec::new();
    let mut file_ops: Vec<PlannedFileOp> = Vec::new();

    let zip_filename = match variant_id.as_str() {
        "victory-darner" => format!("Kerosene-{}-victory-darner.zip", version),
        "any-bogdy" => {
            let larp_zip = format!("Kerosene-{}-larp.zip", version);
            let vd_zip = format!("Kerosene-{}-victory-darner.zip", version);
            warnings.push(format!(
                "Victory Bogdy 按官方 INSTALL.txt 第 268 行 'Either Kerosene zip works for both of these.' 两个包任选：{} 与 {} 均可安装。本规划默认选用 {}（Bogdy 现基于 Vodka 架构、只从 victory-amd.exe 旁的 mods\\ 加载，无 xinput1_4.dll 加载器）；若你已下载 {} 也可直接使用。",
                larp_zip, vd_zip, larp_zip, vd_zip
            ));
            larp_zip
        }
        _ => format!("Kerosene-{}-larp.zip", version),
    };

    // ---- build target file list in official install order: loader -> ViceHook.dll -> Kerosene.asi -> Kerosene\ ----
    let mut targets: Vec<(String, String)> = Vec::new();
    if let Some(loader) = layout.loader {
        let note = match loader {
            "bin\\xinput1_4.dll" => {
                "复制官方包 bin\\xinput1_4.dll（ViceHook 加载器：游戏启动时加载 mods\\ViceHook.dll）到 bin\\xinput1_4.dll".to_string()
            }
            "xinput1_4.dll" => format!(
                "复制官方包 bin\\xinput1_4.dll 到根目录 xinput1_4.dll（{} 从可执行文件旁加载，不放入 bin 目录）",
                layout.display_name
            ),
            other => format!("复制官方包内的加载器到 {}", other),
        };
        targets.push((loader.to_string(), note));
    }
    targets.push((
        format!("{}\\ViceHook.dll", layout.mods_root),
        "复制官方包 mods\\ViceHook.dll（ViceHook 脚本钩子）".to_string(),
    ));
    targets.push((
        format!("{}\\Kerosene.asi", layout.mods_root),
        "复制官方包 mods\\Kerosene.asi（Kerosene 主模块）".to_string(),
    ));
    targets.push((
        format!("{}\\Kerosene\\", layout.mods_root),
        "复制官方包 mods\\Kerosene\\ 整个数据目录（含 locales\\zh-CN.ini、themes\\、update.bat 等）".to_string(),
    ));

    // ---- existing target conflicts: backup-existing first, then copy ----
    for (rel_dest, copy_note) in &targets {
        let abs = resolve_rel(&input.target_dir, rel_dest);
        if abs.exists() {
            let clean_rel = rel_dest.trim_end_matches('\\');
            file_ops.push(PlannedFileOp {
                rel_dest: rel_dest.clone(),
                action: "backup-existing".to_string(),
                note: format!(
                    "目标已存在 {}：先备份到 {}\\<STAMP>\\{}（官方 install.bat 使用 Kerosene-backup\\<yyyy-MM-dd_HHmmss>），不直接覆盖",
                    clean_rel, BACKUP_DIR_HINT, clean_rel
                ),
            });
        }
        file_ops.push(PlannedFileOp {
            rel_dest: rel_dest.clone(),
            action: "copy".to_string(),
            note: copy_note.clone(),
        });
    }

    // ---- loader ownership hint (install.bat: xinput1_4.dll may belong to another mod) ----
    if let Some(loader) = layout.loader {
        let loader_abs = resolve_rel(&input.target_dir, loader);
        if loader_abs.exists() {
            let mods_root_abs = resolve_rel(&input.target_dir, layout.mods_root);
            let has_vicehook_traces = mods_root_abs.join("ViceHookLoader.log").exists()
                || mods_root_abs.join("ViceHook.dll").exists()
                || mods_root_abs.join("Kerosene.asi").exists()
                || input.target_dir.join("mods").join("ViceHookLoader.log").exists()
                || input.target_dir.join("mods").join("ViceHook.dll").exists()
                || input.target_dir.join("mods").join("Kerosene.asi").exists();
            if !has_vicehook_traces {
                warnings.push(format!(
                    "检测到已存在 {}，但未见 mods\\ViceHookLoader.log、mods\\ViceHook.dll 或 mods\\Kerosene.asi 等 ViceHook 归属迹象，它可能属于其他模组（官方 install.bat 遇到此情况会先询问再替换并备份旧文件）。本规划先将其备份再复制，请安装前人工核验归属。",
                    loader
                ));
            }
        }
    }

    // ---- larp-more-better: no loader; official installer moves an old larp loader out to backup ----
    if layout.stale_loader_without_copy {
        let stale = "bin\\xinput1_4.dll";
        let stale_abs = resolve_rel(&input.target_dir, stale);
        if stale_abs.exists() {
            warnings.push("larp-more-better 自行加载 mods\\ 插件，不需要 bin\\xinput1_4.dll 加载器；官方 install.bat 会把旧的 bin\\xinput1_4.dll 移入 Kerosene-backup。本规划仅生成备份移出操作，不复制加载器。".to_string());
            file_ops.insert(
                0,
                PlannedFileOp {
                    rel_dest: stale.to_string(),
                    action: "backup-existing".to_string(),
                    note: format!(
                        "larp-more-better 无需加载器：将旧 bin\\xinput1_4.dll 备份到 {}\\<STAMP>\\bin\\xinput1_4.dll（不复制新加载器）",
                        BACKUP_DIR_HINT
                    ),
                },
            );
        }
    }

    // ---- unrelated proxy DLLs that are not official Kerosene targets: warn, never overwrite ----
    let mut scan_dirs: Vec<(&str, PathBuf)> = vec![("", input.target_dir.clone())];
    if let Some(loader) = layout.loader {
        if let Some((parent, _)) = loader.rsplit_once('\\') {
            if parent.eq_ignore_ascii_case("bin") {
                scan_dirs.push(("bin\\", input.target_dir.join("bin")));
            }
        }
    }
    for (prefix, dir) in &scan_dirs {
        for dll in ["dxgi.dll", "version.dll", "dinput8.dll", "winmm.dll"] {
            if dir.join(dll).exists() {
                warnings.push(format!(
                    "发现 {}{} 已存在，但它不在 Kerosene 官方目标文件清单内，可能属于其他模组或代理 DLL；本规划不会覆盖或删除它，请先人工核验归属。",
                    prefix, dll
                ));
            }
        }
    }

    // ---- profile-specific factual notes from official INSTALL.txt / install.bat ----
    match canonical.as_str() {
        "darner" => {
            warnings.push("官方 INSTALL.txt 第 6 行指定 darner 使用 victory-darner 包；install.bat 的 :install_darner 把 Kerosene 安装到 %LOCALAPPDATA%\\darner\\mods（并不在 darner.exe 所在目录，需在 darner 的 F1 菜单选过 DARNER FOLDER 时也只读该目录），且不安装 xinput1_4.dll 加载器。本规划的 mods\\... 相对路径以 %LOCALAPPDATA%\\darner 为目标根目录。".to_string());
            warnings.push("官方 install.bat 第 976-1000 行提示：仅 darner v2026.12.08.01 需要在其 darner-settings.txt 写入 DARNER_MODS=1 才会加载 mods 文件夹；更新版本默认加载。".to_string());
        }
        "victory" => {
            warnings.push("Victory Bogdy 的 Kerosene 安装到 victory-amd.exe 旁的 mods\\ 文件夹，无加载器（INSTALL.txt 第 276-277 行；install.bat :install_bogdy）。Bogdy 自带菜单（Bogdy Menu，F2），请在 Bogdy 启动器里把它设为 Off，只保留 Kerosene 菜单（INSTALL.txt 第 277 行；install.bat 第 1637 行）。".to_string());
            if input.target_dir.join("mods").join("BogdyMenu.asi").exists() {
                warnings.push("检测到 mods\\BogdyMenu.asi 已存在：官方 install.bat 第 1637 行提示在 Bogdy 的启动器中把它的菜单设为 Off，避免 Bogdy Menu 与 Kerosene 同时开启。".to_string());
            }
        }
        "vodka-continued" | "tequila" => {
            warnings.push("官方 INSTALL.txt 第 127-128 行注明 Vodka Continued / Tequila 与 Vodka 布局相同，但 'Neither has been played with Kerosene yet.'（尚未实际用 Kerosene 验证），安装前请留意兼容性。".to_string());
        }
        "lmb" => {
            warnings.push("larp-more-better 自带插件加载器：只把 mods\\ 下文件放入其 mods 文件夹，不安装 xinput1_4.dll 加载器（INSTALL.txt 第 206-215 行；install.bat :install_lmb）。".to_string());
        }
        "larpcity" => {
            warnings.push("LarpCity 属 larp 分支，按官方 larp 布局处理：bin\\xinput1_4.dll 加载器 + mods\\ 文件（INSTALL.txt 第 4-5 行列出 forks of larp；install.bat 未单列 LarpCity 分支，走 :install_larp 通用逻辑）。".to_string());
        }
        "shadder" => {
            warnings.push("SHADDER 自行加载 engine\\mods，不需要加载器；如 engine\\mods\\worldsmith.dll 存在，它与 Kerosene 都占用 RB + d-pad left，请在 SHADDER 启动器 Mods 中关闭或用 Settings > Hotkeys 改组合键（INSTALL.txt 第 233-259 行）。".to_string());
        }
        "nerr7" => {
            warnings.push("Nerr 7 使用独立目录 runtime\\kerosene 并通过 runtime\\options.ini 的 trainer = kerosene 启用，无需加载器（install.bat 第 1004-1047 行）。".to_string());
        }
        "minixs" => {
            warnings.push("MiniXS 自动从 %LOCALAPPDATA%\\larp\\mods 加载 mods 文件，不需要 xinput1_4.dll 加载器（INSTALL.txt 第 158-166 行）。".to_string());
        }
        "nerr" => {
            warnings.push("Nerr（6 及以前）使用 runtime 子目录布局：runtime\\bin\\xinput1_4.dll + runtime\\mods\\（INSTALL.txt 第 91-96 行）；本规划相对路径以 Nerr 的 runtime 目录为目标根。".to_string());
        }
        _ => {}
    }

    // ---- Chinese menu config handling ----
    let mut locale_key_name = String::new();
    if input.chinese_menu {
        match detect_chinese_config_key(install_bat_text, "") {
            Some((path_desc, key, value)) => {
                locale_key_name = key.clone();
                if !input.locale_key_name.trim().is_empty()
                    && !input.locale_key_name.trim().eq_ignore_ascii_case(&key)
                {
                    warnings.push(format!(
                        "调用方传入的 locale_key_name=\"{}\" 与官方文本中检出的键名 \"{}\" 不一致，本规划以文本证据为准（{}={}）。",
                        input.locale_key_name.trim(),
                        key,
                        key,
                        value
                    ));
                }
                file_ops.push(PlannedFileOp {
                    rel_dest: path_desc.clone(),
                    action: "write-config".to_string(),
                    note: format!(
                        "简体中文菜单：在 {} 写入配置 {}={}（键名与值来自传入的官方安装脚本文本证据；写入前应备份原配置文件）",
                        path_desc, key, value
                    ),
                });
            }
            None => {
                if !input.locale_key_name.trim().is_empty() {
                    warnings.push(format!(
                        "调用方传入的 locale_key_name=\"{}\" 未能在官方安装脚本文本中核实到依据，已忽略，不生成 write-config。",
                        input.locale_key_name.trim()
                    ));
                }
                warnings.push(CN_MENU_WARNING.to_string());
            }
        }
    }

    // ---- hotkey conflict hint ----
    let hotkey = {
        let hk = input.hotkey.trim();
        if hk.is_empty() {
            default_hotkey_for_profile(&input.launcher_profile_id)
        } else {
            hk.to_string()
        }
    };
    if let Some(rule) = hotkey_rules().into_iter().find(|r| r.profile_key == canonical) {
        if rule
            .conflicting_launcher_keys
            .iter()
            .any(|k| k.eq_ignore_ascii_case(&hotkey))
        {
            warnings.push(format!(
                "所选菜单快捷键 {} 与 {} 启动器官方占用键冲突（启动器占用：{}）。官方默认菜单键为 {}；来源：{}",
                hotkey,
                layout.display_name,
                rule.conflicting_launcher_keys.join("、"),
                rule.default_key,
                rule.source_evidence
            ));
        }
    }

    KerosenePlan {
        variant_id,
        zip_filename,
        hotkey,
        chinese_menu: input.chinese_menu,
        locale_key_name,
        warnings,
        file_ops,
        backup_dir_relative_hint: BACKUP_DIR_HINT.to_string(),
    }
}

// =====================================================================================
// Private helpers
// =====================================================================================

#[derive(Debug, Clone, Copy)]
struct ProfileLayout {
    display_name: &'static str,
    loader: Option<&'static str>,
    mods_root: &'static str,
    stale_loader_without_copy: bool,
}

/// Planned loader destination relative path for a CityKit profile id (single source shared with profile_layout).
pub fn planned_loader_rel_for_profile(profile_id: &str) -> Option<&'static str> {
    profile_layout(&canonical_profile(profile_id)).loader
}

fn profile_layout(canonical: &str) -> ProfileLayout {
    let base = ProfileLayout {
        display_name: "larp",
        loader: Some("bin\\xinput1_4.dll"),
        mods_root: "mods",
        stale_loader_without_copy: false,
    };
    match canonical {
        "larp" => base,
        "larpcity" => ProfileLayout {
            display_name: "LarpCity (larp fork)",
            ..base
        },
        "vodka" => ProfileLayout {
            display_name: "Vodka",
            loader: Some("xinput1_4.dll"),
            ..base
        },
        "tequila" => ProfileLayout {
            display_name: "Tequila",
            loader: Some("xinput1_4.dll"),
            ..base
        },
        "vodka-continued" => ProfileLayout {
            display_name: "Vodka Continued",
            loader: Some("xinput1_4.dll"),
            ..base
        },
        "vodka-rdna" => ProfileLayout {
            display_name: "vodka-rdna",
            loader: Some("xinput1_4.dll"),
            ..base
        },
        "lmb" => ProfileLayout {
            display_name: "larp-more-better",
            loader: None,
            mods_root: "mods",
            stale_loader_without_copy: true,
        },
        "darner" => ProfileLayout {
            display_name: "darner",
            loader: None,
            mods_root: "mods",
            stale_loader_without_copy: false,
        },
        "victory" => ProfileLayout {
            display_name: "Victory Bogdy",
            loader: None,
            mods_root: "mods",
            stale_loader_without_copy: false,
        },
        "shadder" => ProfileLayout {
            display_name: "SHADDER",
            loader: None,
            mods_root: "engine\\mods",
            stale_loader_without_copy: false,
        },
        "minixs" => ProfileLayout {
            display_name: "MiniXS",
            loader: None,
            mods_root: "mods",
            stale_loader_without_copy: false,
        },
        "nerr" => ProfileLayout {
            display_name: "Nerr (runtime)",
            loader: Some("bin\\xinput1_4.dll"),
            mods_root: "mods",
            stale_loader_without_copy: false,
        },
        "nerr7" => ProfileLayout {
            display_name: "Nerr 7",
            loader: None,
            mods_root: "kerosene",
            stale_loader_without_copy: false,
        },
        "darlinglucia" => ProfileLayout {
            display_name: "DarlingLucia",
            loader: None,
            mods_root: "mods",
            stale_loader_without_copy: false,
        },
        "suspect" => ProfileLayout {
            display_name: "Suspect (无官方加载器写入布局)",
            loader: None,
            mods_root: "mods",
            stale_loader_without_copy: false,
        },
        _ => base,
    }
}

fn canonical_profile(profile_id: &str) -> String {
    let normalized = profile_id.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "vodka" => "vodka".to_string(),
        "tequila" => "tequila".to_string(),
        "vodka-continued" | "vodka_continued" | "vodkacontinued" | "continued" | "vc" => {
            "vodka-continued".to_string()
        }
        "vodka-rdna" | "vodkardna" | "vodka_rdna" => "vodka-rdna".to_string(),
        "lmb" | "larp-more-better" | "larp_more_better" | "larpmorebetter" => "lmb".to_string(),
        "larpcity" | "larp-city" | "larp_city" => "larpcity".to_string(),
        "larp" => "larp".to_string(),
        "darner" => "darner".to_string(),
        "victory" | "victory-bogdy" | "victory_bogdy" | "victorybogdy" | "bogdy"
        | "any-bogdy" => "victory".to_string(),
        "victory-darner" | "victory_darner" | "vd" | "victory-foxhound" | "foxhound"
        | "oceandrive" | "ocean-drive" => "victory-foxhound".to_string(),
        "shadder" => "shadder".to_string(),
        "minixs" => "minixs".to_string(),
        "nerr" => "nerr".to_string(),
        "nerr7" | "nerr-7" => "nerr7".to_string(),
        "darlinglucia" | "darling-lucia" | "lucia" => "darlinglucia".to_string(),
        other => other.to_string(),
    }
}

fn resolve_rel(root: &Path, rel: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for seg in rel.split(['\\', '/']) {
        if !seg.is_empty() {
            p.push(seg);
        }
    }
    p
}

const CN_MENU_WARNING: &str =
    "未在官方脚本中核实到配置键名，中文菜单需在 Kerosene 游戏内菜单手动选择（包内已带 locales\\zh-CN.ini）";

/// Extract `key=value` or `"key":"value"` style assignments from a single line.
fn extract_assignment(line: &str) -> Option<(String, String)> {
    if let Some(json) = extract_json_assignment(line) {
        return Some(json);
    }
    let eq = line.find('=')?;
    let left = &line[..eq];
    let key = extract_key_token(left)?;
    let right = &line[eq + 1..];
    let value = extract_value_token(right)?;
    if key.is_empty() || value.is_empty() {
        return None;
    }
    Some((key, value))
}

fn extract_json_assignment(line: &str) -> Option<(String, String)> {
    for (idx, ch) in line.char_indices() {
        if ch != ':' {
            continue;
        }
        let left = line[..idx].trim_end();
        let right = line[idx + 1..].trim_start();
        if !left.ends_with('"') || !right.starts_with('"') {
            continue;
        }
        let left_without_end = &left[..left.len() - 1];
        let Some(start) = left_without_end.rfind('"') else {
            continue;
        };
        let key = &left_without_end[start + 1..];
        let rest = &right[1..];
        let Some(end) = rest.find('"') else {
            continue;
        };
        let value = &rest[..end];
        if !key.is_empty() && !value.is_empty() {
            return Some((key.to_string(), value.to_string()));
        }
    }
    None
}

fn extract_key_token(left: &str) -> Option<String> {
    let trimmed = left.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Last whitespace-separated token, e.g. `echo language`, `set "LANGUAGE`, `Language (saved as `language`.
    let token = trimmed
        .split(|c: char| c.is_whitespace())
        .last()
        .unwrap_or(trimmed);
    let cleaned = token
        .trim_matches(|c: char| c == '"' || c == '\'' || c == '`' || c == '(' || c == ')' || c == ',');
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_string())
    }
}

fn extract_value_token(right: &str) -> Option<String> {
    let trimmed = right.trim_start();
    if trimmed.is_empty() {
        return None;
    }
    let first = trimmed.chars().next()?;
    if first == '"' || first == '\'' {
        let rest = &trimmed[first.len_utf8()..];
        let end = rest.find(first).unwrap_or(rest.len());
        let value = rest[..end].trim();
        return if value.is_empty() {
            None
        } else {
            Some(value.to_string())
        };
    }
    let end = trimmed
        .find(|c: char| {
            c.is_whitespace()
                || matches!(c, '"' | '\'' | '`' | '>' | '&' | '|' | '#' | ';' | '<')
        })
        .unwrap_or(trimmed.len());
    let value = trimmed[..end].trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

fn is_language_key(key: &str) -> bool {
    let key = key.trim();
    if key.is_empty() || key.len() > 64 || !key.is_ascii() {
        return false;
    }
    key.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|seg| {
            seg.eq_ignore_ascii_case("language")
                || seg.eq_ignore_ascii_case("locale")
                || seg.eq_ignore_ascii_case("lang")
        })
}

fn is_simplified_chinese_value(value: &str) -> bool {
    let v = value.trim().trim_matches(|c: char| c == '"' || c == '\'' || c == '`').trim();
    let lower = v.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "zh-cn"
            | "zh_cn"
            | "zhcn"
            | "zh-hans"
            | "zh_hans"
            | "zh"
            | "chinese"
            | "simplified chinese"
            | "simplified_chinese"
            | "chs"
    ) {
        return true;
    }
    v.contains("简体中文") || v.eq_ignore_ascii_case("简体") || lower.contains("zh-cn") || lower.contains("zh_cn")
}

/// Find a config file reference (`.ini` / `.json`) on the same line as the assignment.
fn extract_config_path(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    for ext in [".ini", ".json"] {
        let mut offset = 0usize;
        while let Some(rel_idx) = lower[offset..].find(ext) {
            let end = offset + rel_idx + ext.len();
            let bytes = line.as_bytes();
            let mut start = offset + rel_idx;
            while start > 0 {
                let prev = bytes[start - 1];
                let ch = prev as char;
                if ch.is_whitespace()
                    || matches!(ch, '"' | '\'' | '`' | '>' | '<' | '&' | '|' | '(' | ')' | ';')
                {
                    break;
                }
                start -= 1;
            }
            if start < end {
                let candidate = line[start..end]
                    .trim()
                    .trim_matches(|c: char| {
                        c == '"' || c == '\'' || c == '`' || c == '=' || c == '>'
                    });
                if !candidate.is_empty() {
                    return Some(candidate.to_string());
                }
            }
            offset = end;
        }
    }
    None
}

// =====================================================================================
// Apply kernel: real file execution layer (backup-then-write, atomic replace, dry-run)
// =====================================================================================

#[derive(Debug, Clone, serde::Serialize)]
pub struct ApplyOptions {
    pub dry_run: bool,
    pub write_language_zh_cn: bool,
    pub keep_backups: usize,
}

impl Default for ApplyOptions {
    fn default() -> Self {
        Self {
            dry_run: true,
            write_language_zh_cn: false,
            keep_backups: 3,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ApplyReport {
    pub dry_run: bool,
    pub backup_dir: Option<PathBuf>,
    pub applied_ops: Vec<String>,
    pub skipped_ops: Vec<String>,
    pub warnings: Vec<String>,
    pub language_file_written: bool,
}

const PROTECTED_PROXY_DLLS: [&str; 4] = ["dxgi.dll", "version.dll", "dinput8.dll", "winmm.dll"];
const TEMP_FILE_PREFIX: &str = ".ck-mods-tmp-";
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);
const LANGUAGE_KEY: &str = "language";
const LANGUAGE_VALUE: &str = "zh-CN";

/// Execute a `KerosenePlan` against `target_root` using files from an extracted official
/// Kerosene package (`extracted_pkg_dir`). All paths in `plan.file_ops.rel_dest` are relative
/// to `target_root`. Pure read-only when `options.dry_run == true`; nothing under `target_root`
/// is created, modified or deleted in that mode.
pub fn apply_kerosene_from_dir(
    target_root: &Path,
    extracted_pkg_dir: &Path,
    plan: &KerosenePlan,
    options: &ApplyOptions,
) -> Result<ApplyReport, String> {
    let prepared = prepare_apply_operations(target_root, extracted_pkg_dir, plan)?;
    let settings_rel = derive_settings_rel(plan);

    let mut report = ApplyReport {
        dry_run: options.dry_run,
        backup_dir: None,
        applied_ops: Vec::new(),
        skipped_ops: Vec::new(),
        warnings: Vec::new(),
        language_file_written: false,
    };

    let backup_root = target_root.join(sanitize_backup_hint(&plan.backup_dir_relative_hint));
    let stamp = unique_backup_stamp(&backup_root);

    if options.dry_run {
        let mut backed_up: HashSet<String> = HashSet::new();
        for op in &prepared {
            match op {
                PreparedOp::Protected { rel } => {
                    report
                        .skipped_ops
                        .push(format!("protected-proxy-dll: {}（受保护，绝不覆盖/删除）", rel));
                    report.warnings.push(format!(
                        "受保护代理 DLL 不在 Kerosene 官方目标内，已跳过且不会触碰：{}",
                        rel
                    ));
                }
                PreparedOp::BackupExisting { rel, dest, .. } => {
                    if dest.exists() {
                        report
                            .applied_ops
                            .push(format!("dry-run: backup-existing: {}", clean_rel(rel)));
                        backed_up.insert(normalize_rel_key(rel));
                    } else {
                        report.skipped_ops.push(format!(
                            "backup-existing skipped（目标不存在）: {}",
                            clean_rel(rel)
                        ));
                    }
                }
                PreparedOp::Copy { rel, dest, .. } => {
                    // Even if a stale plan omitted a backup-existing op, never overwrite an
                    // existing target without backing it up first.
                    let key = normalize_rel_key(rel);
                    if dest.exists() && !backed_up.contains(&key) {
                        report
                            .applied_ops
                            .push(format!("dry-run: backup-existing: {}", clean_rel(rel)));
                        backed_up.insert(key);
                    }
                    report.applied_ops.push(format!("dry-run: copy: {}", clean_rel(rel)));
                }
                PreparedOp::SkipConflict { rel } => {
                    report
                        .skipped_ops
                        .push(format!("skip-conflict: {}", clean_rel(rel)));
                }
                PreparedOp::WriteConfig { rel } => {
                    if options.write_language_zh_cn {
                        // A single merged write is reported below once, like the real run.
                        let _ = rel;
                    } else {
                        report.skipped_ops.push(format!(
                            "write-config skipped（write_language_zh_cn=false）: {}",
                            clean_rel(rel)
                        ));
                    }
                }
            }
        }
        if options.write_language_zh_cn {
            report.applied_ops.push(format!(
                "dry-run: write-config: {} ({}={}; 合并保留旧行)",
                clean_rel(&settings_rel),
                LANGUAGE_KEY,
                LANGUAGE_VALUE
            ));
        }
        return Ok(report);
    }

    // ---- non-dry-run: backup + write; backup dir is created lazily only when a backup is needed ----
    let mut backed_up: HashSet<String> = HashSet::new();
    for op in &prepared {
        match op {
            PreparedOp::Protected { rel } => {
                report
                    .skipped_ops
                    .push(format!("protected-proxy-dll: {}（受保护，绝不覆盖/删除）", rel));
                report.warnings.push(format!(
                    "受保护代理 DLL 不在 Kerosene 官方目标内，已跳过且不会触碰：{}",
                    rel
                ));
            }
            PreparedOp::BackupExisting {
                rel,
                dest,
                remove_after,
            } => {
                if !dest.exists() {
                    report.skipped_ops.push(format!(
                        "backup-existing skipped（目标不存在）: {}",
                        clean_rel(rel)
                    ));
                    continue;
                }
                let bdir =
                    ensure_backup_dir(&backup_root, &stamp, &mut report.backup_dir)?;
                let bdest = resolve_rel(&bdir, clean_rel(rel));
                backup_entry(dest, &bdest)
                    .map_err(|e| format!("备份 {} 失败：{}", rel, e))?;
                backed_up.insert(normalize_rel_key(rel));
                report
                    .applied_ops
                    .push(format!("backup-existing: {}", clean_rel(rel)));
                if *remove_after {
                    if dest.is_dir() {
                        fs::remove_dir_all(dest).map_err(|e| {
                            format!("备份后移除旧目录 {} 失败：{}", clean_rel(rel), e)
                        })?;
                    } else {
                        fs::remove_file(dest).map_err(|e| {
                            format!("备份后移除旧文件 {} 失败：{}", clean_rel(rel), e)
                        })?;
                    }
                    report
                        .applied_ops
                        .push(format!("remove-after-backup: {}", clean_rel(rel)));
                }
            }
            PreparedOp::Copy {
                rel,
                source,
                dest,
                is_dir,
            } => {
                // Defensive backup if the target appeared after planning (stale plan).
                let key = normalize_rel_key(rel);
                if dest.exists() && !backed_up.contains(&key) {
                    let bdir =
                        ensure_backup_dir(&backup_root, &stamp, &mut report.backup_dir)?;
                    let bdest = resolve_rel(&bdir, clean_rel(rel));
                    backup_entry(dest, &bdest)
                        .map_err(|e| format!("备份 {} 失败：{}", rel, e))?;
                    backed_up.insert(key);
                    report
                        .applied_ops
                        .push(format!("backup-existing: {}", clean_rel(rel)));
                }
                if *is_dir {
                    copy_dir_merge(source, dest).map_err(|e| {
                        format!("复制目录失败（{} -> {}）：{}", source.display(), dest.display(), e)
                    })?;
                } else {
                    let bytes = fs::read(source)
                        .map_err(|e| format!("读取源文件 {} 失败：{}", source.display(), e))?;
                    atomic_write_bytes(dest, &bytes).map_err(|e| {
                        format!("写入目标 {} 失败：{}", dest.display(), e)
                    })?;
                }
                report.applied_ops.push(format!("copy: {}", clean_rel(rel)));
            }
            PreparedOp::SkipConflict { rel } => {
                report
                    .skipped_ops
                    .push(format!("skip-conflict: {}", clean_rel(rel)));
            }
            PreparedOp::WriteConfig { rel } => {
                if !options.write_language_zh_cn {
                    report.skipped_ops.push(format!(
                        "write-config skipped（write_language_zh_cn=false）: {}",
                        clean_rel(rel)
                    ));
                }
                // When enabled, a single merged write is done once below.
            }
        }
    }

    if options.write_language_zh_cn {
        let settings_dest = resolve_rel(target_root, clean_rel(&settings_rel));
        if !is_safe_rel_dest(&settings_rel) {
            return Err(format!("非法 settings.ini 相对路径：{}", settings_rel));
        }
        if settings_dest.exists() && !settings_dest.is_file() {
            return Err(format!(
                "settings.ini 目标不是文件：{}",
                settings_dest.display()
            ));
        }
        // Backup existing settings.ini before merging (unless an earlier directory backup already
        // captured it). This happens before any write to settings.ini.
        if settings_dest.is_file() {
            let bdir = ensure_backup_dir(&backup_root, &stamp, &mut report.backup_dir)?;
            let bdest = resolve_rel(&bdir, clean_rel(&settings_rel));
            if !bdest.exists() {
                backup_entry(&settings_dest, &bdest)
                    .map_err(|e| format!("备份 {} 失败：{}", clean_rel(&settings_rel), e))?;
                report
                    .applied_ops
                    .push(format!("backup-existing: {}", clean_rel(&settings_rel)));
            }
        }
        let existing = if settings_dest.is_file() {
            fs::read_to_string(&settings_dest)
                .map_err(|e| format!("读取 {} 失败：{}", settings_dest.display(), e))?
        } else {
            String::new()
        };
        let merged = merge_language_zh_cn(&existing);
        atomic_write_bytes(&settings_dest, merged.as_bytes()).map_err(|e| {
            format!(
                "写入语言配置 {} 失败：{}",
                settings_dest.display(),
                e
            )
        })?;
        report.language_file_written = true;
        report.applied_ops.push(format!(
            "write-config: {} ({}={})",
            clean_rel(&settings_rel),
            LANGUAGE_KEY,
            LANGUAGE_VALUE
        ));
    }

    // ---- prune old timestamp backups under Kerosene-backup only (never other files/dirs) ----
    if report.backup_dir.is_some() {
        let keep = options.keep_backups.max(1);
        if let Err(e) = prune_backups(&backup_root, keep) {
            report
                .warnings
                .push(format!("清理旧备份时出现问题（已忽略，不影响安装）：{}", e));
        }
    }

    Ok(report)
}

#[derive(Debug)]
enum PreparedOp {
    Protected {
        rel: String,
    },
    BackupExisting {
        rel: String,
        dest: PathBuf,
        remove_after: bool,
    },
    Copy {
        rel: String,
        source: PathBuf,
        dest: PathBuf,
        is_dir: bool,
    },
    SkipConflict {
        rel: String,
    },
    WriteConfig {
        rel: String,
    },
}

fn prepare_apply_operations(
    target_root: &Path,
    extracted_pkg_dir: &Path,
    plan: &KerosenePlan,
) -> Result<Vec<PreparedOp>, String> {
    if !target_root.exists() || !target_root.is_dir() {
        return Err(format!(
            "目标根目录不存在或不是目录：{}",
            target_root.display()
        ));
    }
    if !extracted_pkg_dir.exists() || !extracted_pkg_dir.is_dir() {
        return Err(format!(
            "解压后的 Kerosene 包目录不存在或不是目录：{}",
            extracted_pkg_dir.display()
        ));
    }

    let mut prepared: Vec<PreparedOp> = Vec::new();
    for (idx, op) in plan.file_ops.iter().enumerate() {
        let rel = op.rel_dest.trim().to_string();
        if rel.is_empty() || !is_safe_rel_dest(&rel) {
            return Err(format!(
                "计划第 {} 项目标路径非法（必须位于目标根目录内，且不能包含 ..）：{}",
                idx + 1,
                op.rel_dest
            ));
        }
        let last = last_segment(&rel).to_ascii_lowercase();
        if PROTECTED_PROXY_DLLS.contains(&last.as_str()) {
            prepared.push(PreparedOp::Protected { rel });
            continue;
        }
        match op.action.as_str() {
            "backup-existing" => {
                let dest = resolve_rel(target_root, &rel);
                prepared.push(PreparedOp::BackupExisting {
                    rel,
                    dest,
                    remove_after: false,
                });
            }
            "skip-conflict" => {
                prepared.push(PreparedOp::SkipConflict { rel });
            }
            "write-config" => {
                prepared.push(PreparedOp::WriteConfig { rel });
            }
            "copy" => {
                let (src_rel, is_dir) = source_rel_for_dest(&rel).ok_or_else(|| {
                    format!(
                        "无法识别 copy 目标对应的官方包内源路径：{}（仅支持 xinput1_4.dll / ViceHook.dll / Kerosene.asi / Kerosene\\）",
                        rel
                    )
                })?;
                let source = resolve_rel(extracted_pkg_dir, src_rel);
                if !source.exists() {
                    return Err(format!(
                        "源包缺少必需{}：{}（计划需要复制到 {}）",
                        if is_dir { "目录" } else { "文件" },
                        source.display(),
                        rel
                    ));
                }
                if is_dir && !source.is_dir() {
                    return Err(format!(
                        "源包缺少必需目录：{}（应为目录，计划目标 {}）",
                        source.display(),
                        rel
                    ));
                }
                if !is_dir && !source.is_file() {
                    return Err(format!(
                        "源包缺少必需文件：{}（应为文件，计划目标 {}）",
                        source.display(),
                        rel
                    ));
                }
                let dest = resolve_rel(target_root, &rel);
                prepared.push(PreparedOp::Copy {
                    rel,
                    source,
                    dest,
                    is_dir,
                });
            }
            other => {
                return Err(format!(
                    "不支持的 file_ops action：{}（目标 {}）",
                    other, rel
                ));
            }
        }
    }

    // A backup-existing op not followed by a copy for the same target is a "backup then move out"
    // operation (e.g. old larp loader under larp-more-better). Mark it for removal after backup.
    for i in 0..prepared.len() {
        let remove_after = match &prepared[i] {
            PreparedOp::BackupExisting { rel, .. } => {
                let norm = normalize_rel_key(rel);
                !prepared[i + 1..].iter().any(|later| match later {
                    PreparedOp::Copy { rel: r, .. } => normalize_rel_key(r) == norm,
                    _ => false,
                })
            }
            _ => continue,
        };
        if remove_after {
            if let PreparedOp::BackupExisting {
                remove_after: flag, ..
            } = &mut prepared[i]
            {
                *flag = true;
            }
        }
    }

    Ok(prepared)
}

fn source_rel_for_dest(rel: &str) -> Option<(&'static str, bool)> {
    let norm = rel.replace('/', "\\");
    let trimmed = norm.trim_end_matches('\\');
    let last = trimmed.rsplit('\\').next().unwrap_or(trimmed);
    if last.eq_ignore_ascii_case("xinput1_4.dll") {
        Some(("bin\\xinput1_4.dll", false))
    } else if last.eq_ignore_ascii_case("ViceHook.dll") {
        Some(("mods\\ViceHook.dll", false))
    } else if last.eq_ignore_ascii_case("Kerosene.asi") {
        Some(("mods\\Kerosene.asi", false))
    } else if last.eq_ignore_ascii_case("Kerosene") {
        Some(("mods\\Kerosene", true))
    } else {
        None
    }
}

fn derive_settings_rel(plan: &KerosenePlan) -> String {
    for op in &plan.file_ops {
        if op.action != "copy" {
            continue;
        }
        let rel = op.rel_dest.trim().trim_end_matches(['\\', '/']);
        if last_segment(rel).eq_ignore_ascii_case("Kerosene") {
            return format!("{}\\settings.ini", rel.replace('/', "\\"));
        }
    }
    "mods\\Kerosene\\settings.ini".to_string()
}

fn is_safe_rel_dest(rel: &str) -> bool {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return false;
    }
    let bytes = trimmed.as_bytes();
    if bytes[0] == b'/' || bytes[0] == b'\\' || trimmed.contains(':') {
        return false;
    }
    let normalized = trimmed.replace('/', "\\");
    let normalized = normalized.trim_end_matches('\\');
    if normalized.is_empty() {
        return false;
    }
    for seg in normalized.split('\\') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return false;
        }
        // Windows drive / ADS / illegal characters guard.
        if seg.contains(':') || seg.chars().any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*')) {
            return false;
        }
    }
    true
}

fn clean_rel(rel: &str) -> &str {
    rel.trim().trim_end_matches(['\\', '/'])
}

fn normalize_rel_key(rel: &str) -> String {
    rel.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn last_segment(rel: &str) -> &str {
    let trimmed = rel.trim().trim_end_matches(['\\', '/']);
    trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed)
}

fn sanitize_backup_hint(hint: &str) -> String {
    let h = hint.trim();
    if h.is_empty() || !is_safe_rel_dest(h) {
        BACKUP_DIR_HINT.to_string()
    } else {
        h.replace('/', "\\").trim_end_matches('\\').to_string()
    }
}

fn ensure_backup_dir(
    backup_root: &Path,
    stamp: &str,
    current: &mut Option<PathBuf>,
) -> Result<PathBuf, String> {
    if let Some(dir) = current {
        if dir.exists() {
            return Ok(dir.clone());
        }
    }
    fs::create_dir_all(backup_root)
        .map_err(|e| format!("创建备份根目录 {} 失败：{}", backup_root.display(), e))?;
    let dir = backup_root.join(stamp);
    fs::create_dir_all(&dir)
        .map_err(|e| format!("创建备份目录 {} 失败：{}", dir.display(), e))?;
    *current = Some(dir.clone());
    Ok(dir)
}

fn backup_entry(src: &Path, dest: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(src)
        .map_err(|e| format!("读取待备份路径 {} 失败：{}", src.display(), e))?;
    if meta.is_dir() {
        copy_dir_recursive(src, dest)
    } else if meta.is_file() {
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("创建备份父目录 {} 失败：{}", parent.display(), e))?;
        }
        let bytes =
            fs::read(src).map_err(|e| format!("读取待备份文件 {} 失败：{}", src.display(), e))?;
        atomic_write_bytes(dest, &bytes)
    } else {
        Err(format!("不支持的待备份路径类型：{}", src.display()))
    }
}

fn copy_dir_recursive(src: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest)
        .map_err(|e| format!("创建目录 {} 失败：{}", dest.display(), e))?;
    let entries = fs::read_dir(src)
        .map_err(|e| format!("读取目录 {} 失败：{}", src.display(), e))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("枚举目录 {} 失败：{}", src.display(), e))?;
        let ft = entry
            .file_type()
            .map_err(|e| format!("读取文件类型 {} 失败：{}", entry.path().display(), e))?;
        let child_dest = dest.join(entry.file_name());
        if ft.is_dir() {
            copy_dir_recursive(&entry.path(), &child_dest)?;
        } else if ft.is_file() {
            let bytes = fs::read(entry.path())
                .map_err(|e| format!("读取 {} 失败：{}", entry.path().display(), e))?;
            atomic_write_bytes(&child_dest, &bytes)?;
        }
    }
    Ok(())
}

/// Copy a package directory over an existing target directory, replacing same-named files
/// atomically while keeping extra user files (e.g. settings.ini, bookmarks) untouched.
fn copy_dir_merge(src: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest)
        .map_err(|e| format!("创建目录 {} 失败：{}", dest.display(), e))?;
    let entries = fs::read_dir(src)
        .map_err(|e| format!("读取源目录 {} 失败：{}", src.display(), e))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("枚举源目录 {} 失败：{}", src.display(), e))?;
        let ft = entry
            .file_type()
            .map_err(|e| format!("读取源文件类型 {} 失败：{}", entry.path().display(), e))?;
        let child_dest = dest.join(entry.file_name());
        if ft.is_dir() {
            copy_dir_merge(&entry.path(), &child_dest)?;
        } else if ft.is_file() {
            let bytes = fs::read(entry.path())
                .map_err(|e| format!("读取源文件 {} 失败：{}", entry.path().display(), e))?;
            atomic_write_bytes(&child_dest, &bytes)?;
        }
    }
    Ok(())
}

/// Write `bytes` to a uniquely named temp file in the destination's own directory, then
/// rename it over `dest` (atomic replace on the same volume). Temp is removed on failure.
fn atomic_write_bytes(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = dest
        .parent()
        .ok_or_else(|| format!("目标路径没有父目录：{}", dest.display()))?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("创建目标目录 {} 失败：{}", parent.display(), e))?;
    let file_name = dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let mut attempts = 0u64;
    loop {
        let seq = TEMP_FILE_COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = parent.join(format!(
            "{}{}-{}-{}-{}",
            TEMP_FILE_PREFIX,
            std::process::id(),
            seq,
            attempts,
            file_name
        ));
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(mut f) => {
                let write_res = f.write_all(bytes).and_then(|_| f.flush());
                drop(f);
                if let Err(e) = write_res {
                    let _ = fs::remove_file(&tmp);
                    return Err(format!("写入临时文件 {} 失败：{}", tmp.display(), e));
                }
                if let Err(e) = fs::rename(&tmp, dest) {
                    let _ = fs::remove_file(&tmp);
                    return Err(format!(
                        "原子替换 {} -> {} 失败：{}",
                        tmp.display(),
                        dest.display(),
                        e
                    ));
                }
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                attempts += 1;
                if attempts > 1000 {
                    return Err(format!("无法在 {} 创建唯一临时文件", parent.display()));
                }
            }
            Err(e) => {
                return Err(format!("创建临时文件 {} 失败：{}", tmp.display(), e));
            }
        }
    }
}

fn is_language_config_line(line: &str) -> bool {
    let no_bom = line.trim_start_matches('\u{feff}');
    let trimmed = no_bom.trim_start();
    if trimmed.starts_with('#') || trimmed.starts_with(';') {
        return false;
    }
    if let Some(eq) = no_bom.find('=') {
        no_bom[..eq]
            .trim()
            .trim_start_matches('\u{feff}')
            .eq_ignore_ascii_case(LANGUAGE_KEY)
    } else {
        false
    }
}

/// Merge `language=zh-CN` into existing settings.ini text, keeping all other lines/comments
/// intact; replace an existing `language=...` line (dedupe duplicates) or append if absent.
fn merge_language_zh_cn(existing: &str) -> String {
    let eol = if existing.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::new();
    let mut found = false;
    for raw in existing.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if is_language_config_line(line) {
            if !found {
                out.push_str(LANGUAGE_KEY);
                out.push('=');
                out.push_str(LANGUAGE_VALUE);
                out.push_str(eol);
                found = true;
            }
            continue;
        }
        out.push_str(line);
        out.push_str(eol);
    }
    if !found {
        if !existing.is_empty() && !out.is_empty() && !out.ends_with(eol) {
            out.push_str(eol);
        }
        out.push_str(LANGUAGE_KEY);
        out.push('=');
        out.push_str(LANGUAGE_VALUE);
        out.push_str(eol);
    }
    out
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `yyyyMMdd_HHmmss` (UTC, 15 ASCII chars) chosen so it does not collide with existing backups.
fn unique_backup_stamp(backup_root: &Path) -> String {
    let mut secs = current_unix_secs();
    for _ in 0..86_400 {
        let stamp = format_backup_stamp(secs);
        if !backup_root.join(&stamp).exists() {
            return stamp;
        }
        secs = secs.wrapping_add(1);
    }
    format_backup_stamp(secs)
}

fn format_backup_stamp(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        year, month, day, hour, minute, second
    )
}

/// Howard Hinnant's civil_from_days algorithm (days since 1970-01-01 -> y/m/d).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

fn is_backup_stamp(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 15
        && b[8] == b'_'
        && b[..8].iter().all(|c| c.is_ascii_digit())
        && b[9..].iter().all(|c| c.is_ascii_digit())
}

/// Delete only old timestamp-named subdirectories directly under `backup_root`, keeping the
/// newest `keep` of them. Non-matching files/folders are never touched.
fn prune_backups(backup_root: &Path, keep: usize) -> Result<(), String> {
    let entries = fs::read_dir(backup_root)
        .map_err(|e| format!("读取备份目录 {} 失败：{}", backup_root.display(), e))?;
    let mut stamps: Vec<String> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("枚举备份目录失败：{}", e))?;
        let ft = entry
            .file_type()
            .map_err(|e| format!("读取备份项类型失败：{}", e))?;
        if !ft.is_dir() {
            continue;
        }
        if let Some(name) = entry.file_name().to_str() {
            if is_backup_stamp(name) {
                stamps.push(name.to_string());
            }
        }
    }
    stamps.sort();
    stamps.reverse(); // newest first (timestamp format sorts chronologically)
    for old in stamps.into_iter().skip(keep) {
        let path = backup_root.join(&old);
        fs::remove_dir_all(&path)
            .map_err(|e| format!("删除旧备份 {} 失败：{}", path.display(), e))?;
    }
    Ok(())
}
