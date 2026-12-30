use ck_mods::{
    apply_kerosene_from_dir, build_kerosene_plan, ApplyOptions, KerosenePlan, KerosenePlanInput,
    PlannedFileOp,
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
            "ck-mods-apply-test-{}-{}-{}-{}",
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
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn read_file(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("read {} failed: {e}", path.display()))
}

fn make_pkg(root: &Path) {
    write_file(&root.join("bin/xinput1_4.dll"), "NEW-LOADER-v1");
    write_file(&root.join("mods/ViceHook.dll"), "NEW-VICEHOOK-v1");
    write_file(&root.join("mods/Kerosene.asi"), "NEW-KEROSENE-ASI-v1");
    write_file(
        &root.join("mods/Kerosene/locales/zh-CN.ini"),
        "# zh-CN locale\nname.test=测试\n",
    );
    write_file(&root.join("mods/Kerosene/banner.png"), "BANNER-BYTES");
}

fn larp_plan(target: &Path, chinese_menu: bool, install_bat_text: &str) -> KerosenePlan {
    let inp = KerosenePlanInput {
        launcher_profile_id: "larp".to_string(),
        kerosene_version: "0.15.0-alpha".to_string(),
        target_dir: target.to_path_buf(),
        hotkey: "F4".to_string(),
        chinese_menu,
        locale_key_name: String::new(),
    };
    build_kerosene_plan(&inp, install_bat_text)
}

fn profile_plan(profile: &str, target: &Path) -> KerosenePlan {
    let inp = KerosenePlanInput {
        launcher_profile_id: profile.to_string(),
        kerosene_version: "0.15.0-alpha".to_string(),
        target_dir: target.to_path_buf(),
        hotkey: "F4".to_string(),
        chinese_menu: false,
        locale_key_name: String::new(),
    };
    build_kerosene_plan(&inp, "")
}

fn has_temp_files(dir: &Path) -> bool {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = fs::read_dir(&cur) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with(".ck-mods-tmp-") {
                return true;
            }
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                stack.push(e.path());
            }
        }
    }
    false
}

fn is_stamp_name(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 15
        && b[8] == b'_'
        && b[..8].iter().all(|c| c.is_ascii_digit())
        && b[9..].iter().all(|c| c.is_ascii_digit())
}

fn snapshot_tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, cur: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let mut entries: Vec<_> = fs::read_dir(cur)
            .unwrap()
            .map(|e| e.unwrap())
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            let rel = p
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if e.file_type().unwrap().is_dir() {
                walk(base, &p, out);
            } else {
                out.push((rel, fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out
}

#[test]
fn dry_run_performs_zero_writes_even_with_language_enabled() {
    let tmp = TempDir::new("dry-run");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    write_file(&target.join("bin/xinput1_4.dll"), "OLD-LOADER");
    write_file(&target.join("dxgi.dll"), "FOREIGN-DXGI");
    write_file(&target.join("version.dll"), "FOREIGN-VERSION");
    let before = snapshot_tree(&target);

    let plan = larp_plan(&target, false, "");
    let opts = ApplyOptions {
        dry_run: true,
        write_language_zh_cn: true,
        ..ApplyOptions::default()
    };
    let report = apply_kerosene_from_dir(&target, &pkg, &plan, &opts).unwrap();

    assert!(report.dry_run);
    assert!(report.backup_dir.is_none());
    assert!(!report.language_file_written);
    assert!(report
        .applied_ops
        .iter()
        .any(|s| s.contains("dry-run: backup-existing: bin\\xinput1_4.dll")));
    assert!(report
        .applied_ops
        .iter()
        .any(|s| s == "dry-run: copy: mods\\Kerosene.asi"));
    assert!(report
        .applied_ops
        .iter()
        .any(|s| s.contains("dry-run: write-config: mods\\Kerosene\\settings.ini")));
    // Nothing changed under target_root at all (no files, no dirs, no backups, no temp files).
    assert_eq!(snapshot_tree(&target), before);
    assert!(!target.join("mods").exists());
    assert!(!target.join("Kerosene-backup").exists());
    assert!(!target.join("mods/Kerosene/settings.ini").exists());
    assert!(!has_temp_files(&target));
}

#[test]
fn fresh_apply_larp_copies_all_files_atomically_without_leftover_temps() {
    let tmp = TempDir::new("fresh-larp");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    fs::create_dir_all(&target).unwrap();

    let plan = larp_plan(&target, false, "");
    let report = apply_kerosene_from_dir(&target, &pkg, &plan, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: false,
        keep_backups: 3,
    })
    .unwrap();

    assert!(!report.dry_run);
    assert!(report.backup_dir.is_none(), "no existing files -> no backup dir");
    assert!(!report.language_file_written);
    assert_eq!(read_file(&target.join("bin/xinput1_4.dll")), "NEW-LOADER-v1");
    assert_eq!(read_file(&target.join("mods/ViceHook.dll")), "NEW-VICEHOOK-v1");
    assert_eq!(read_file(&target.join("mods/Kerosene.asi")), "NEW-KEROSENE-ASI-v1");
    assert_eq!(
        read_file(&target.join("mods/Kerosene/locales/zh-CN.ini")),
        "# zh-CN locale\nname.test=测试\n"
    );
    assert_eq!(read_file(&target.join("mods/Kerosene/banner.png")), "BANNER-BYTES");
    assert!(!target.join("mods/Kerosene/settings.ini").exists());
    assert!(!target.join("Kerosene-backup").exists());
    assert!(!has_temp_files(&target));
    for rel in [
        "bin\\xinput1_4.dll",
        "mods\\ViceHook.dll",
        "mods\\Kerosene.asi",
        "mods\\Kerosene",
    ] {
        assert!(
            report.applied_ops.iter().any(|s| s == &format!("copy: {rel}")),
            "missing copy op for {rel}: {:?}",
            report.applied_ops
        );
    }
}

#[test]
fn darner_plan_writes_mods_only_and_no_loader() {
    let tmp = TempDir::new("darner");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    fs::create_dir_all(&target).unwrap();

    let plan = profile_plan("darner", &target);
    let report = apply_kerosene_from_dir(&target, &pkg, &plan, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: false,
        keep_backups: 3,
    })
    .unwrap();

    assert!(report.applied_ops.iter().any(|s| s == "copy: mods\\Kerosene.asi"));
    assert_eq!(read_file(&target.join("mods/Kerosene.asi")), "NEW-KEROSENE-ASI-v1");
    assert!(!target.join("xinput1_4.dll").exists());
    assert!(!target.join("bin/xinput1_4.dll").exists());
    assert!(!target.join("bin").exists());
}

#[test]
fn existing_files_are_backed_up_before_overwrite_and_user_files_kept() {
    let tmp = TempDir::new("backup-copy");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    write_file(&target.join("bin/xinput1_4.dll"), "OLD-LOADER");
    write_file(&target.join("mods/Kerosene.asi"), "OLD-ASI");
    write_file(
        &target.join("mods/Kerosene/settings.ini"),
        "language=en-US\nkeep=1\n",
    );
    write_file(&target.join("mods/Kerosene/custom_user.txt"), "USER-DATA");
    for (name, content) in [
        ("dxgi.dll", "DXGI-ORIG"),
        ("version.dll", "VERSION-ORIG"),
        ("dinput8.dll", "DINPUT8-ORIG"),
        ("winmm.dll", "WINMM-ORIG"),
    ] {
        write_file(&target.join(name), content);
    }

    let plan = larp_plan(&target, false, "");
    let report = apply_kerosene_from_dir(&target, &pkg, &plan, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: false,
        keep_backups: 3,
    })
    .unwrap();

    let bdir = report
        .backup_dir
        .clone()
        .expect("existing files should create a backup dir");
    assert_eq!(bdir.parent().unwrap(), target.join("Kerosene-backup"));
    let stamp = bdir.file_name().unwrap().to_str().unwrap();
    assert!(is_stamp_name(stamp), "bad stamp format: {stamp}");

    // Originals are in the timestamped backup.
    assert_eq!(read_file(&bdir.join("bin/xinput1_4.dll")), "OLD-LOADER");
    assert_eq!(read_file(&bdir.join("mods/Kerosene.asi")), "OLD-ASI");
    assert_eq!(
        read_file(&bdir.join("mods/Kerosene/settings.ini")),
        "language=en-US\nkeep=1\n"
    );
    assert_eq!(
        read_file(&bdir.join("mods/Kerosene/custom_user.txt")),
        "USER-DATA"
    );

    // Targets are overwritten with new files; user settings/custom files survive dir merge.
    assert_eq!(read_file(&target.join("bin/xinput1_4.dll")), "NEW-LOADER-v1");
    assert_eq!(read_file(&target.join("mods/Kerosene.asi")), "NEW-KEROSENE-ASI-v1");
    assert_eq!(read_file(&target.join("mods/ViceHook.dll")), "NEW-VICEHOOK-v1");
    assert_eq!(
        read_file(&target.join("mods/Kerosene/settings.ini")),
        "language=en-US\nkeep=1\n",
        "write_language_zh_cn=false must not touch settings.ini"
    );
    assert_eq!(
        read_file(&target.join("mods/Kerosene/custom_user.txt")),
        "USER-DATA"
    );

    // Backup-before-copy ordering is recorded in applied_ops.
    let backup_idx = report
        .applied_ops
        .iter()
        .position(|s| s == "backup-existing: bin\\xinput1_4.dll")
        .unwrap();
    let copy_idx = report
        .applied_ops
        .iter()
        .position(|s| s == "copy: bin\\xinput1_4.dll")
        .unwrap();
    assert!(backup_idx < copy_idx);

    // Foreign proxy DLLs untouched and absent from ops.
    assert_eq!(read_file(&target.join("dxgi.dll")), "DXGI-ORIG");
    assert_eq!(read_file(&target.join("version.dll")), "VERSION-ORIG");
    assert_eq!(read_file(&target.join("dinput8.dll")), "DINPUT8-ORIG");
    assert_eq!(read_file(&target.join("winmm.dll")), "WINMM-ORIG");
    for protected in ["dxgi.dll", "version.dll", "dinput8.dll", "winmm.dll"] {
        assert!(
            report.applied_ops.iter().all(|s| !s.contains(protected)),
            "protected dll mentioned in applied_ops: {protected}"
        );
    }
    assert!(!has_temp_files(&target));
}

#[test]
fn write_language_false_never_writes_even_when_plan_has_write_config() {
    let tmp = TempDir::new("lang-false");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    write_file(
        &target.join("mods/Kerosene/settings.ini"),
        "language=en-US\nfoo=bar\n",
    );
    // Synthetic install.bat evidence makes the planner emit a write-config op.
    let bat = "echo language=zh-CN>>\"%R%\\mods\\Kerosene\\settings.ini\"\r\n";
    let plan = larp_plan(&target, true, bat);
    assert!(plan.file_ops.iter().any(|op| op.action == "write-config"));

    let report = apply_kerosene_from_dir(&target, &pkg, &plan, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: false,
        keep_backups: 3,
    })
    .unwrap();

    assert!(!report.language_file_written);
    assert_eq!(
        read_file(&target.join("mods/Kerosene/settings.ini")),
        "language=en-US\nfoo=bar\n"
    );
    assert!(report
        .skipped_ops
        .iter()
        .any(|s| s.contains("write-config skipped") && s.contains("write_language_zh_cn=false")));
    // Installed payload is still copied.
    assert_eq!(read_file(&target.join("mods/Kerosene.asi")), "NEW-KEROSENE-ASI-v1");
}

#[test]
fn write_language_true_replaces_existing_language_line_and_preserves_other_lines() {
    let tmp = TempDir::new("lang-merge");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    let old_settings = "# top comment\nlanguage=en-US\nfoo = bar\n; footer comment\n\n";
    write_file(&target.join("mods/Kerosene/settings.ini"), old_settings);

    let plan = larp_plan(&target, false, "");
    let report = apply_kerosene_from_dir(&target, &pkg, &plan, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: true,
        keep_backups: 3,
    })
    .unwrap();

    assert!(report.language_file_written);
    let merged = read_file(&target.join("mods/Kerosene/settings.ini"));
    assert!(merged.contains("# top comment\n"));
    assert!(merged.contains("foo = bar\n"));
    assert!(merged.contains("; footer comment\n"));
    assert!(merged.contains("language=zh-CN\n"));
    assert!(!merged.contains("language=en-US"));
    assert_eq!(merged.matches("language=").count(), 1);
    assert!(read_file(&target.join("mods/Kerosene/locales/zh-CN.ini")).contains("测试"));

    // Backup still holds the pre-write settings.ini.
    let bdir = report.backup_dir.clone().expect("backup dir");
    assert_eq!(
        read_file(&bdir.join("mods/Kerosene/settings.ini")),
        old_settings
    );
    assert!(report
        .applied_ops
        .iter()
        .any(|s| s.contains("write-config: mods\\Kerosene\\settings.ini")));
}

#[test]
fn write_language_true_appends_line_when_missing_and_creates_when_absent() {
    // Case 1: existing settings.ini without any language line -> append.
    let tmp = TempDir::new("lang-append");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    write_file(
        &target.join("mods/Kerosene/settings.ini"),
        "foo=bar\n# keep me\n",
    );
    let plan = larp_plan(&target, false, "");
    let report = apply_kerosene_from_dir(&target, &pkg, &plan, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: true,
        keep_backups: 3,
    })
    .unwrap();
    assert!(report.language_file_written);
    let merged = read_file(&target.join("mods/Kerosene/settings.ini"));
    assert_eq!(merged.lines().filter(|l| *l == "foo=bar").count(), 1);
    assert!(merged.contains("# keep me\n"));
    assert!(merged.contains("language=zh-CN\n"));

    // Case 2: no Kerosene dir/settings.ini yet -> create after package copy.
    let tmp2 = TempDir::new("lang-create");
    let pkg2 = tmp2.path().join("pkg");
    let target2 = tmp2.path().join("target");
    make_pkg(&pkg2);
    fs::create_dir_all(&target2).unwrap();
    let plan2 = larp_plan(&target2, false, "");
    let report2 = apply_kerosene_from_dir(&target2, &pkg2, &plan2, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: true,
        keep_backups: 3,
    })
    .unwrap();
    assert!(report2.language_file_written);
    assert_eq!(
        read_file(&target2.join("mods/Kerosene/settings.ini")),
        "language=zh-CN\n"
    );
}

#[test]
fn backup_retention_keeps_only_newest_three_timestamp_dirs_and_never_touches_others() {
    let tmp = TempDir::new("prune");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    write_file(&target.join("bin/xinput1_4.dll"), "OLD-LOADER");
    let broot = target.join("Kerosene-backup");
    for old in [
        "20000101_000001",
        "20000102_000001",
        "20000103_000001",
        "20000104_000001",
    ] {
        write_file(&broot.join(old).join("marker.txt"), old);
    }
    write_file(&broot.join("notes/keep.txt"), "KEEP-UNRELATED");
    write_file(&broot.join("2000-01-05_backup/keep.txt"), "KEEP-WRONG-FORMAT");
    write_file(&broot.join("20000105_000001.txt"), "KEEP-FILE");

    let plan = larp_plan(&target, false, "");
    let report = apply_kerosene_from_dir(&target, &pkg, &plan, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: false,
        keep_backups: 3,
    })
    .unwrap();

    let new_backup = report.backup_dir.unwrap();
    let new_stamp = new_backup.file_name().unwrap().to_str().unwrap().to_string();
    assert!(is_stamp_name(&new_stamp));
    assert_eq!(
        read_file(&new_backup.join("bin/xinput1_4.dll")),
        "OLD-LOADER"
    );

    let mut stamp_dirs: Vec<String> = fs::read_dir(&broot)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if is_stamp_name(&name) {
                Some(name)
            } else {
                None
            }
        })
        .collect();
    stamp_dirs.sort();
    assert_eq!(stamp_dirs.len(), 3, "stamps: {stamp_dirs:?}");
    assert!(stamp_dirs.contains(&new_stamp));
    assert!(stamp_dirs.contains(&"20000104_000001".to_string()));
    assert!(stamp_dirs.contains(&"20000103_000001".to_string()));
    assert!(!broot.join("20000101_000001").exists());
    assert!(!broot.join("20000102_000001").exists());

    // Non-matching directories/files are untouched.
    assert_eq!(read_file(&broot.join("notes/keep.txt")), "KEEP-UNRELATED");
    assert_eq!(
        read_file(&broot.join("2000-01-05_backup/keep.txt")),
        "KEEP-WRONG-FORMAT"
    );
    assert_eq!(
        read_file(&broot.join("20000105_000001.txt")),
        "KEEP-FILE"
    );
}

#[test]
fn backup_retention_honors_custom_limit() {
    let tmp = TempDir::new("prune-custom");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    write_file(&target.join("bin/xinput1_4.dll"), "OLD-LOADER");
    let broot = target.join("Kerosene-backup");
    for old in ["20000101_000001", "20000102_000001"] {
        write_file(&broot.join(old).join("marker.txt"), old);
    }
    let plan = larp_plan(&target, false, "");
    let report = apply_kerosene_from_dir(&target, &pkg, &plan, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: false,
        keep_backups: 1,
    })
    .unwrap();
    let new_stamp = report
        .backup_dir
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let remaining: Vec<String> = fs::read_dir(&broot)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if is_stamp_name(&name) {
                Some(name)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(remaining, vec![new_stamp]);
}

#[test]
fn missing_source_returns_chinese_error_without_partial_state() {
    // Missing required mods\Kerosene.asi.
    let tmp = TempDir::new("missing-asi");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    write_file(&target.join("bin/xinput1_4.dll"), "OLD-LOADER");
    fs::remove_file(pkg.join("mods/Kerosene.asi")).unwrap();
    let plan = larp_plan(&target, false, "");
    let err = apply_kerosene_from_dir(&target, &pkg, &plan, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: false,
        keep_backups: 3,
    })
    .unwrap_err();
    assert!(err.contains("源包缺少必需文件"), "err was: {err}");
    assert!(err.contains("Kerosene.asi"), "err was: {err}");
    // No writes happened before validation: old loader intact, no new mods, no backup dir.
    assert_eq!(read_file(&target.join("bin/xinput1_4.dll")), "OLD-LOADER");
    assert!(!target.join("mods").exists());
    assert!(!target.join("Kerosene-backup").exists());
    assert!(!has_temp_files(&target));

    // Missing required bin\xinput1_4.dll for larp.
    let tmp2 = TempDir::new("missing-loader");
    let pkg2 = tmp2.path().join("pkg");
    let target2 = tmp2.path().join("target");
    make_pkg(&pkg2);
    fs::create_dir_all(&target2).unwrap();
    fs::remove_file(pkg2.join("bin/xinput1_4.dll")).unwrap();
    let plan2 = larp_plan(&target2, false, "");
    let err2 = apply_kerosene_from_dir(&target2, &pkg2, &plan2, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: false,
        keep_backups: 3,
    })
    .unwrap_err();
    assert!(err2.contains("源包缺少必需文件"), "err2 was: {err2}");
    assert!(err2.contains("xinput1_4.dll"), "err2 was: {err2}");
    assert_eq!(fs::read_dir(&target2).unwrap().count(), 0);

    // Missing required Kerosene directory.
    let tmp3 = TempDir::new("missing-dir");
    let pkg3 = tmp3.path().join("pkg");
    let target3 = tmp3.path().join("target");
    make_pkg(&pkg3);
    fs::create_dir_all(&target3).unwrap();
    fs::remove_dir_all(pkg3.join("mods/Kerosene")).unwrap();
    let plan3 = larp_plan(&target3, false, "");
    let err3 = apply_kerosene_from_dir(&target3, &pkg3, &plan3, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: false,
        keep_backups: 3,
    })
    .unwrap_err();
    assert!(err3.contains("源包缺少必需目录"), "err3 was: {err3}");
    assert_eq!(fs::read_dir(&target3).unwrap().count(), 0);
}

#[test]
fn protected_proxy_dlls_are_skipped_even_if_a_plan_mentions_them() {
    let tmp = TempDir::new("protected");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    for (name, content) in [
        ("dxgi.dll", "DXGI-ORIG"),
        ("version.dll", "VERSION-ORIG"),
        ("dinput8.dll", "DINPUT8-ORIG"),
        ("winmm.dll", "WINMM-ORIG"),
    ] {
        write_file(&target.join(name), content);
    }
    let mut plan = larp_plan(&target, false, "");
    plan.file_ops.push(PlannedFileOp {
        rel_dest: "dxgi.dll".to_string(),
        action: "copy".to_string(),
        note: "malicious/injected op".to_string(),
    });
    plan.file_ops.push(PlannedFileOp {
        rel_dest: "version.dll".to_string(),
        action: "backup-existing".to_string(),
        note: "malicious/injected op".to_string(),
    });

    let report = apply_kerosene_from_dir(&target, &pkg, &plan, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: false,
        keep_backups: 3,
    })
    .unwrap();

    assert_eq!(read_file(&target.join("dxgi.dll")), "DXGI-ORIG");
    assert_eq!(read_file(&target.join("version.dll")), "VERSION-ORIG");
    assert_eq!(read_file(&target.join("dinput8.dll")), "DINPUT8-ORIG");
    assert_eq!(read_file(&target.join("winmm.dll")), "WINMM-ORIG");
    for protected in ["dxgi.dll", "version.dll"] {
        assert!(report
            .skipped_ops
            .iter()
            .any(|s| s.contains("protected-proxy-dll") && s.contains(protected)));
        assert!(report
            .warnings
            .iter()
            .any(|s| s.contains("受保护代理 DLL") && s.contains(protected)));
        assert!(report.applied_ops.iter().all(|s| !s.contains(protected)));
    }
    // Actual install still ran.
    assert_eq!(read_file(&target.join("mods/Kerosene.asi")), "NEW-KEROSENE-ASI-v1");
}

#[test]
fn stale_plan_still_backs_up_target_that_appeared_before_apply() {
    let tmp = TempDir::new("stale-plan");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    fs::create_dir_all(&target).unwrap();
    // Plan is built while target is empty -> copy-only ops, no backup-existing.
    let plan = larp_plan(&target, false, "");
    assert!(!plan.file_ops.iter().any(|op| op.action == "backup-existing"));
    // A loader file appears after planning (stale plan scenario).
    write_file(&target.join("bin/xinput1_4.dll"), "APPEARED-AFTER-PLAN");

    let report = apply_kerosene_from_dir(&target, &pkg, &plan, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: false,
        keep_backups: 3,
    })
    .unwrap();

    let bdir = report
        .backup_dir
        .expect("kernel must defensively back up existing target");
    assert_eq!(
        read_file(&bdir.join("bin/xinput1_4.dll")),
        "APPEARED-AFTER-PLAN"
    );
    assert_eq!(read_file(&target.join("bin/xinput1_4.dll")), "NEW-LOADER-v1");
    let backup_idx = report
        .applied_ops
        .iter()
        .position(|s| s == "backup-existing: bin\\xinput1_4.dll")
        .unwrap();
    let copy_idx = report
        .applied_ops
        .iter()
        .position(|s| s == "copy: bin\\xinput1_4.dll")
        .unwrap();
    assert!(backup_idx < copy_idx);
}

#[test]
fn plan_path_traversal_is_rejected_before_any_write() {
    let tmp = TempDir::new("traversal");
    let pkg = tmp.path().join("pkg");
    let target = tmp.path().join("target");
    make_pkg(&pkg);
    fs::create_dir_all(&target).unwrap();
    let mut plan = larp_plan(&target, false, "");
    plan.file_ops.push(PlannedFileOp {
        rel_dest: "..\\escaped.dll".to_string(),
        action: "copy".to_string(),
        note: "escape attempt".to_string(),
    });
    let err = apply_kerosene_from_dir(&target, &pkg, &plan, &ApplyOptions {
        dry_run: false,
        write_language_zh_cn: false,
        keep_backups: 3,
    })
    .unwrap_err();
    assert!(err.contains("非法"), "err was: {err}");
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    assert!(!tmp.path().join("escaped.dll").exists());
    assert!(!target.join("mods").exists());
}
