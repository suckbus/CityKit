use ck_mods::{
    build_kerosene_plan, default_hotkey_for_profile, detect_chinese_config_key, hotkey_rules,
    package_variants, resolve_variant_for_profile, KerosenePlanInput,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = NEXT_ID.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "ck-mods-test-{}-{}-{}-{}",
            tag,
            std::process::id(),
            nanos,
            seq
        ));
        fs::create_dir_all(&path).expect("create unique temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.path.join(rel.replace('\\', "/"));
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn input(profile: &str, dir: &Path) -> KerosenePlanInput {
    KerosenePlanInput {
        launcher_profile_id: profile.to_string(),
        kerosene_version: "0.15.0-alpha".to_string(),
        target_dir: dir.to_path_buf(),
        hotkey: String::new(),
        chinese_menu: false,
        locale_key_name: String::new(),
    }
}

fn op_index(plan: &ck_mods::KerosenePlan, rel: &str, action: &str) -> Option<usize> {
    plan.file_ops
        .iter()
        .position(|op| op.rel_dest == rel && op.action == action)
}

#[test]
fn variant_mapping_covers_larp_darner_victory_and_aliases() {
    for id in [
        "vodka",
        "tequila",
        "lmb",
        "larpcity",
        "larp",
        "vodka-continued",
        "continued",
        "VODKA-CONTINUED",
    ] {
        assert_eq!(resolve_variant_for_profile(id), "larp", "profile {id}");
    }
    assert_eq!(resolve_variant_for_profile("darner"), "victory-darner");
    for id in ["victory", "victory-bogdy", "VictoryBogdy", "victory_bogdy"] {
        assert_eq!(resolve_variant_for_profile(id), "any-bogdy", "profile {id}");
    }

    let variants = package_variants();
    let ids: Vec<&str> = variants.iter().map(|v| v.variant_id.as_str()).collect();
    assert_eq!(ids, vec!["larp", "victory-darner", "any-bogdy"]);
    let larp = variants.iter().find(|v| v.variant_id == "larp").unwrap();
    assert_eq!(larp.zip_pattern, "Kerosene-{}-larp.zip");
    let expected_profiles = ["vodka", "tequila", "lmb", "larpcity", "larp", "vodka-continued"];
    for p in expected_profiles {
        assert!(larp.applies_to_profiles.iter().any(|x| x == p), "missing {p}");
    }
    let vd = variants.iter().find(|v| v.variant_id == "victory-darner").unwrap();
    assert_eq!(vd.zip_pattern, "Kerosene-{}-victory-darner.zip");
    assert_eq!(vd.applies_to_profiles, vec!["darner".to_string()]);
    let bogdy = variants.iter().find(|v| v.variant_id == "any-bogdy").unwrap();
    assert_eq!(bogdy.applies_to_profiles, vec!["victory".to_string()]);
    assert!(bogdy.notes.contains("Either Kerosene zip works"));
}

#[test]
fn plan_zip_filenames_follow_official_patterns() {
    let tmp = TempDir::new("zip");
    let larp = build_kerosene_plan(&input("larp", tmp.path()), "");
    assert_eq!(larp.zip_filename, "Kerosene-0.15.0-alpha-larp.zip");
    assert_eq!(larp.variant_id, "larp");

    let darner = build_kerosene_plan(&input("darner", tmp.path()), "");
    assert_eq!(darner.variant_id, "victory-darner");
    assert_eq!(
        darner.zip_filename,
        "Kerosene-0.15.0-alpha-victory-darner.zip"
    );

    let vodka = build_kerosene_plan(&input("vodka", tmp.path()), "");
    assert_eq!(vodka.zip_filename, "Kerosene-0.15.0-alpha-larp.zip");
}

#[test]
fn victory_bogdy_is_any_variant_with_both_zips_and_advice_in_warnings() {
    let tmp = TempDir::new("bogdy");
    let mut inp = input("victory", tmp.path());
    inp.hotkey = "F4".to_string();
    let plan = build_kerosene_plan(&inp, "");
    assert_eq!(plan.variant_id, "any-bogdy");
    let joined = plan.warnings.join("\n");
    assert!(joined.contains("Kerosene-0.15.0-alpha-larp.zip"));
    assert!(joined.contains("Kerosene-0.15.0-alpha-victory-darner.zip"));
    assert!(joined.contains("任选"), "warnings: {joined}");
    assert!(joined.contains("BogdyMenu.asi") || joined.contains("Bogdy"));
    // Bogdy only loads mods\ beside victory-amd.exe; there is no loader copy op.
    assert!(op_index(&plan, "mods\\ViceHook.dll", "copy").is_some());
    assert!(op_index(&plan, "mods\\Kerosene.asi", "copy").is_some());
    assert!(op_index(&plan, "mods\\Kerosene\\", "copy").is_some());
    assert!(!plan
        .file_ops
        .iter()
        .any(|op| op.rel_dest.contains("xinput1_4.dll")));
}

#[test]
fn default_hotkeys_match_official_tables_and_rules_have_evidence() {
    for id in ["larp", "vodka", "tequila", "lmb", "larpcity", "vodka-continued"] {
        assert_eq!(default_hotkey_for_profile(id), "F4", "profile {id}");
    }
    assert_eq!(default_hotkey_for_profile("darner"), "F6");
    assert_eq!(default_hotkey_for_profile("victory"), "F4");

    let rules = hotkey_rules();
    assert!(rules.len() >= 10);
    for rule in &rules {
        assert!(!rule.default_key.is_empty(), "empty key for {}", rule.profile_key);
        assert!(
            rule.source_evidence.contains("INSTALL.txt") || rule.source_evidence.contains("install.bat"),
            "missing source for {}",
            rule.profile_key
        );
        assert!(
            rule.source_evidence.contains(&rule.default_key),
            "source evidence for {} should mention {}",
            rule.profile_key,
            rule.default_key
        );
    }
    let larp = rules.iter().find(|r| r.profile_key == "larp-family").unwrap();
    assert_eq!(larp.default_key, "F4");
    for k in ["F5", "F6", "F7", "F8", "F9", "F10"] {
        assert!(larp.conflicting_launcher_keys.iter().any(|x| x == k));
    }
    let darner = rules.iter().find(|r| r.profile_key == "darner").unwrap();
    assert_eq!(darner.default_key, "F6");
    assert!(darner.conflicting_launcher_keys.iter().any(|x| x == "F7"));
    let victory = rules.iter().find(|r| r.profile_key == "victory").unwrap();
    assert_eq!(victory.default_key, "F4");
    let nerr7 = rules.iter().find(|r| r.profile_key == "nerr7").unwrap();
    assert_eq!(nerr7.default_key, "F11");
    let lucia = rules.iter().find(|r| r.profile_key == "darlinglucia").unwrap();
    assert_eq!(lucia.default_key, "F9");
}

#[test]
fn detect_chinese_returns_none_for_prose_and_non_config_text() {
    // Representative official INSTALL.txt line (in-game Settings > Language, no config key assignment).
    let txt = "   Other languages: Settings > Language (简体中文, 한국어, Français, Deutsch, Italiano, Polski,\n   Español (Latinoamérica), Português (Brasil), Русский, Türkçe), then restart the game (English is the default).";
    // Representative official install.bat fragment: no language write command.
    let bat = "@echo off\r\nrem any language, with a vendor id\r\necho  In game, open the menu with F4 (%KIND% keeps F5 to F10 as larp does).\r\necho  Kerosene is installed.\r\n";
    assert_eq!(detect_chinese_config_key(bat, txt), None);
}

#[test]
fn detect_chinese_finds_real_bat_assignment_and_path() {
    let bat = "@echo off\r\nif not exist \"%T%\\Kerosene\" mkdir \"%T%\\Kerosene\"\r\necho language=zh-CN>>\"%R%\\mods\\Kerosene\\settings.ini\"\r\n";
    let found = detect_chinese_config_key(bat, "");
    let (path, key, value) = found.expect("should detect real language=zh-CN write command");
    assert!(path.contains("settings.ini"), "path was {path}");
    assert_eq!(key, "language");
    assert_eq!(value, "zh-CN");
}

#[test]
fn detect_chinese_finds_documented_assignment_without_hardcoding_key() {
    // A different key name proves the parser returns what the text actually says, not a constant.
    let custom = "set MENU_LOCALE = zh-CN >> \"%R%\\mods\\Kerosene\\custom.ini\"\r\n";
    let (path, key, value) = detect_chinese_config_key(custom, "").expect("parse custom key");
    assert!(path.contains("custom.ini"));
    assert_eq!(key, "MENU_LOCALE");
    assert_eq!(value, "zh-CN");

    // JSON style config evidence.
    let json = "write \"language\": \"zh-CN\" into launcher-settings.json";
    let (path, key, value) = detect_chinese_config_key("", json).expect("parse json assignment");
    assert!(path.contains("launcher-settings.json"));
    assert_eq!(key, "language");
    assert_eq!(value, "zh-CN");
}

#[test]
fn detect_chinese_parses_changelog_style_sentence() {
    // Real sentence from local Kerosene CHANGELOG.md (not part of install.bat/INSTALL.txt).
    let line = "  Language (saved as `language=zh-CN` in settings.ini; reload Kerosene to apply). Menus, descriptions,";
    let (path, key, value) = detect_chinese_config_key("", line).expect("detect documented key");
    assert_eq!(path, "settings.ini");
    assert_eq!(key, "language");
    assert_eq!(value, "zh-CN");
}

#[test]
fn larp_layout_uses_bin_loader_and_mods_and_never_writes_target() {
    let tmp = TempDir::new("larp-layout");
    let inp = input("larp", tmp.path());
    let plan = build_kerosene_plan(&inp, "");
    assert_eq!(plan.backup_dir_relative_hint, "Kerosene-backup");
    let copies: Vec<&str> = plan
        .file_ops
        .iter()
        .filter(|op| op.action == "copy")
        .map(|op| op.rel_dest.as_str())
        .collect();
    assert_eq!(
        copies,
        vec![
            "bin\\xinput1_4.dll",
            "mods\\ViceHook.dll",
            "mods\\Kerosene.asi",
            "mods\\Kerosene\\"
        ]
    );
    assert!(plan.warnings.iter().all(|w| !w.contains("backup")));
    // Pure planner: target dir must still be completely empty.
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn vodka_and_lmb_layouts_differ_from_larp_loader_placement() {
    let tmp_v = TempDir::new("vodka-layout");
    let vodka = build_kerosene_plan(&input("vodka", tmp_v.path()), "");
    let vodka_dests: Vec<&str> = vodka.file_ops.iter().map(|op| op.rel_dest.as_str()).collect();
    assert_eq!(
        vodka_dests,
        vec![
            "xinput1_4.dll",
            "mods\\ViceHook.dll",
            "mods\\Kerosene.asi",
            "mods\\Kerosene\\"
        ]
    );
    assert!(!vodka_dests.iter().any(|d| d.starts_with("bin\\")));

    for id in ["vodka-continued", "tequila"] {
        let plan = build_kerosene_plan(&input(id, tmp_v.path()), "");
        assert!(op_index(&plan, "xinput1_4.dll", "copy").is_some());
        assert!(plan.warnings.iter().any(|w| w.contains("尚未实际用 Kerosene 验证")));
    }

    let tmp_l = TempDir::new("lmb-layout");
    let lmb = build_kerosene_plan(&input("lmb", tmp_l.path()), "");
    let lmb_dests: Vec<&str> = lmb.file_ops.iter().map(|op| op.rel_dest.as_str()).collect();
    assert_eq!(
        lmb_dests,
        vec!["mods\\ViceHook.dll", "mods\\Kerosene.asi", "mods\\Kerosene\\"]
    );
    assert!(lmb.warnings.iter().any(|w| w.contains("自带插件加载器")));
}

#[test]
fn darner_layout_has_no_loader_and_warns_official_localappdata_mods_path() {
    let tmp = TempDir::new("darner-layout");
    let plan = build_kerosene_plan(&input("darner", tmp.path()), "");
    let dests: Vec<&str> = plan.file_ops.iter().map(|op| op.rel_dest.as_str()).collect();
    assert_eq!(
        dests,
        vec!["mods\\ViceHook.dll", "mods\\Kerosene.asi", "mods\\Kerosene\\"]
    );
    assert!(!dests.iter().any(|d| d.contains("xinput1_4.dll")));
    let joined = plan.warnings.join("\n");
    assert!(joined.contains("%LOCALAPPDATA%\\darner\\mods"));
    assert!(joined.contains("victory-darner"));
    assert!(joined.contains("DARNER_MODS=1"));
}

#[test]
fn existing_target_files_get_backup_existing_before_copy_in_order() {
    let tmp = TempDir::new("existing");
    tmp.write("bin\\xinput1_4.dll", "old-loader");
    tmp.write("mods\\Kerosene.asi", "old-asi");
    tmp.write("mods\\Kerosene\\locales\\zh-CN.ini", "old-locale");
    // ViceHook.log/loader log signals make the existing loader clearly ViceHook's.
    tmp.write("mods\\ViceHookLoader.log", "loader ran");

    let plan = build_kerosene_plan(&input("larp", tmp.path()), "");

    for rel in ["bin\\xinput1_4.dll", "mods\\Kerosene.asi", "mods\\Kerosene\\"] {
        let backup = op_index(&plan, rel, "backup-existing")
            .unwrap_or_else(|| panic!("missing backup-existing for {rel}"));
        let copy = op_index(&plan, rel, "copy")
            .unwrap_or_else(|| panic!("missing copy for {rel}"));
        assert!(backup < copy, "backup must precede copy for {rel}");
        assert!(plan.file_ops[backup].note.contains("Kerosene-backup"));
    }
    // mods\ViceHook.dll did not exist, so it is copy-only.
    assert!(op_index(&plan, "mods\\ViceHook.dll", "backup-existing").is_none());
    assert!(op_index(&plan, "mods\\ViceHook.dll", "copy").is_some());

    // Read-only guarantee: originals untouched and no new files created.
    assert_eq!(fs::read_to_string(tmp.path().join("bin/xinput1_4.dll")).unwrap(), "old-loader");
    assert_eq!(fs::read_to_string(tmp.path().join("mods/Kerosene.asi")).unwrap(), "old-asi");
    assert_eq!(
        fs::read_to_string(tmp.path().join("mods/Kerosene/locales/zh-CN.ini")).unwrap(),
        "old-locale"
    );
    assert!(!tmp.path().join("bin/Kerosene.asi").exists());
}

#[test]
fn existing_loader_without_vicehook_traces_warns_about_foreign_ownership() {
    let tmp = TempDir::new("foreign-loader");
    tmp.write("bin\\xinput1_4.dll", "some other mod loader");
    let plan = build_kerosene_plan(&input("larp", tmp.path()), "");
    let joined = plan.warnings.join("\n");
    assert!(joined.contains("bin\\xinput1_4.dll"));
    assert!(joined.contains("归属"));
    assert!(op_index(&plan, "bin\\xinput1_4.dll", "backup-existing").is_some());
}

#[test]
fn unrelated_proxy_dlls_are_warned_about_and_never_overwritten() {
    let tmp = TempDir::new("proxy-dll");
    tmp.write("dxgi.dll", "foreign dxgi");
    tmp.write("version.dll", "foreign version");
    tmp.write("bin\\dxgi.dll", "foreign bin dxgi");
    let plan = build_kerosene_plan(&input("larp", tmp.path()), "");
    let joined = plan.warnings.join("\n");
    assert!(joined.contains("dxgi.dll"));
    assert!(joined.contains("version.dll"));
    assert!(joined.contains("bin\\dxgi.dll"));
    assert!(joined.contains("不会覆盖"));
    assert!(!plan
        .file_ops
        .iter()
        .any(|op| op.rel_dest.contains("dxgi.dll") || op.rel_dest.contains("version.dll")));
    assert_eq!(fs::read_to_string(tmp.path().join("dxgi.dll")).unwrap(), "foreign dxgi");
    assert_eq!(fs::read_to_string(tmp.path().join("version.dll")).unwrap(), "foreign version");
}

#[test]
fn chinese_menu_without_verified_key_warns_ingame_menu_and_never_fabricates_write_config() {
    let tmp = TempDir::new("cn-unknown");
    let mut inp = input("larp", tmp.path());
    inp.chinese_menu = true;
    // Even if caller passes a guessed key, with no textual evidence the planner must not write config.
    inp.locale_key_name = "language".to_string();
    let bat = "@echo off\r\necho installing Kerosene\r\n";
    let plan = build_kerosene_plan(&inp, bat);
    assert!(plan.chinese_menu);
    assert_eq!(plan.locale_key_name, "");
    assert!(!plan.file_ops.iter().any(|op| op.action == "write-config"));
    let expected = "未在官方脚本中核实到配置键名，中文菜单需在 Kerosene 游戏内菜单手动选择（包内已带 locales\\zh-CN.ini）";
    assert!(
        plan.warnings.iter().any(|w| w == expected),
        "warnings were: {:?}",
        plan.warnings
    );
    assert!(plan
        .warnings
        .iter()
        .any(|w| w.contains("locale_key_name") && w.contains("忽略")));
}

#[test]
fn chinese_menu_with_verified_text_evidence_adds_write_config_op() {
    let tmp = TempDir::new("cn-verified");
    let mut inp = input("vodka", tmp.path());
    inp.chinese_menu = true;
    inp.locale_key_name = "language".to_string();
    // Synthetic install.bat that really writes the key; plan must follow the text evidence.
    let bat = "@echo off\r\nif exist \"%T%\\Kerosene\\settings.ini\" copy /y \"%T%\\Kerosene\\settings.ini\" \"%BK%\\settings.ini\"\r\necho language=zh-CN>>\"%T%\\Kerosene\\settings.ini\"\r\n";
    let plan = build_kerosene_plan(&inp, bat);
    assert_eq!(plan.locale_key_name, "language");
    let idx = op_index(&plan, "%T%\\Kerosene\\settings.ini", "write-config")
        .expect("should add write-config op for detected config file");
    let note = &plan.file_ops[idx].note;
    assert!(note.contains("language=zh-CN"), "note was {note}");
    assert!(note.contains("简体中文"));
    assert!(!plan
        .warnings
        .iter()
        .any(|w| w.contains("未在官方脚本中核实到配置键名")));
}

#[test]
fn hotkey_conflict_warning_uses_official_rules_and_default_hotkey_fills_in() {
    let tmp = TempDir::new("hotkey");
    let mut inp = input("larp", tmp.path());
    inp.hotkey = "F5".to_string();
    let plan = build_kerosene_plan(&inp, "");
    assert_eq!(plan.hotkey, "F5");
    let joined = plan.warnings.join("\n");
    assert!(joined.contains("F5"));
    assert!(joined.contains("冲突"));
    assert!(joined.contains("INSTALL.txt"));

    // Empty hotkey falls back to official default F4 and produces no conflict warning.
    let default_plan = build_kerosene_plan(&input("larp", tmp.path()), "");
    assert_eq!(default_plan.hotkey, "F4");
    assert!(!default_plan.warnings.iter().any(|w| w.contains("冲突")));
}

#[test]
fn bogdy_menu_asi_presence_triggers_set_off_warning() {
    let tmp = TempDir::new("bogdy-menu");
    tmp.write("mods\\BogdyMenu.asi", "bogdy own menu");
    let plan = build_kerosene_plan(&input("victory", tmp.path()), "");
    let joined = plan.warnings.join("\n");
    assert!(joined.contains("mods\\BogdyMenu.asi"));
    assert!(joined.contains("Off"));
}

#[test]
fn lmb_existing_bin_loader_is_backed_up_without_copying_new_loader() {
    let tmp = TempDir::new("lmb-loader");
    tmp.write("bin\\xinput1_4.dll", "old larp loader");
    let plan = build_kerosene_plan(&input("lmb", tmp.path()), "");
    let backup = op_index(&plan, "bin\\xinput1_4.dll", "backup-existing")
        .expect("old loader should be planned for backup");
    assert!(plan.file_ops[backup].note.contains("不复制新加载器"));
    assert!(op_index(&plan, "bin\\xinput1_4.dll", "copy").is_none());
    assert_eq!(
        fs::read_to_string(tmp.path().join("bin/xinput1_4.dll")).unwrap(),
        "old larp loader"
    );
}

#[test]
#[ignore = "live read-only check; set CK_KEROSENE_REF_DIR to a local Kerosene reference folder"]
fn live_detect_chinese_official_files_returns_none() {
    let base = std::env::var("CK_KEROSENE_REF_DIR").expect("set CK_KEROSENE_REF_DIR to run this live check");
    let base = base.as_str();
    let bat_bytes = fs::read(format!("{base}/install.bat")).expect("read install.bat");
    let txt_bytes = fs::read(format!("{base}/INSTALL.txt")).expect("read INSTALL.txt");
    let bat = String::from_utf8_lossy(&bat_bytes);
    let txt = String::from_utf8_lossy(&txt_bytes);
    assert!(txt.contains("Settings > Language"));
    assert!(txt.contains("简体中文"));
    let detected = detect_chinese_config_key(&bat, &txt);
    assert_eq!(
        detected, None,
        "official install.bat / INSTALL.txt should contain no language config write command"
    );
}
