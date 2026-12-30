use ck_mods::{build_kerosene_plan, planned_loader_rel_for_profile, KerosenePlanInput};

fn make_input(pid: &str, target: &std::path::Path) -> KerosenePlanInput {
    KerosenePlanInput {
        launcher_profile_id: pid.to_string(),
        kerosene_version: "0.15.0-alpha".into(),
        target_dir: target.to_path_buf(),
        hotkey: "F4".into(),
        chinese_menu: true,
        locale_key_name: String::new(),
    }
}

#[test]
fn ui_loader_helper_matches_plan_layout_for_all_profiles() {
    let tmp = std::env::temp_dir().join(format!("ck-loader-align-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    for pid in ["vodka", "tequila", "vodka-continued", "larp", "larpcity", "lmb", "darner", "victory", "suspect"] {
        let ui_rel = planned_loader_rel_for_profile(pid);
        let plan = build_kerosene_plan(&make_input(pid, &tmp), "");
        let copy_dest: Option<&str> = plan.file_ops.iter()
            .find(|op| op.action == "copy" && op.rel_dest.ends_with("xinput1_4.dll"))
            .map(|op| op.rel_dest.as_str());
        assert_eq!(copy_dest, ui_rel, "loader mismatch for {pid}: plan={copy_dest:?} helper={ui_rel:?}");
    }
    assert_eq!(planned_loader_rel_for_profile("suspect"), None);
    assert_eq!(planned_loader_rel_for_profile("vodka"), Some("xinput1_4.dll"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn plan_conflict_check_uses_real_target_root_not_cwd() {
    let tmp = std::env::temp_dir().join(format!("ck-target-root-test-{}", std::process::id()));
    std::fs::create_dir_all(tmp.join("mods")).unwrap();
    std::fs::write(tmp.join("xinput1_4.dll"), b"existing").unwrap();
    let plan = build_kerosene_plan(&make_input("vodka", &tmp), "");
    assert!(plan.file_ops.iter().any(|op| op.rel_dest == "xinput1_4.dll" && (op.action.contains("backup") || op.note.to_lowercase().contains("backup") || plan.warnings.iter().any(|w| w.contains("xinput1_4")))),
        "expected existing target root file to trigger backup or warning, got ops={:?} warnings={:?}", plan.file_ops.len(), plan.warnings);
    let _ = std::fs::remove_dir_all(&tmp);
}
