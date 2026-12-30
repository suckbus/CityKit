//! Read-only real-environment dry-run self-check for ck-uninstall.
//!
//! SAFETY: This example NEVER deletes, moves, creates or modifies anything under the real
//! launcher/game directories. The ONLY file it writes is `review/real-uninstall-dryrun.json`
//! under the CityKit project root. It never calls `remove_junction_link_only`.

use ck_uninstall::{
    build_cleanup_plan, is_reparse_point, junction_target, plan_to_json, summarize_selected,
    CleanupItem, CleanupPlan, ItemCategory,
};
use serde_json::json;
use std::path::{Path, PathBuf};

fn norm_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn same_path(a: &Path, b: &Path) -> bool {
    norm_key(a) == norm_key(b)
}

fn is_strict_ancestor(ancestor: &Path, descendant: &Path) -> bool {
    let a = norm_key(ancestor);
    let d = norm_key(descendant);
    if a.is_empty() || d.is_empty() || a == d {
        return false;
    }
    d.starts_with(&format!("{}\\", a))
}

fn same_or_child(candidate: &Path, base: &Path) -> bool {
    let c = norm_key(candidate);
    let b = norm_key(base);
    if c.is_empty() || b.is_empty() {
        return false;
    }
    c == b || c.starts_with(&format!("{}\\", b))
}

fn item_brief(item: &CleanupItem) -> serde_json::Value {
    json!({
        "id": item.id,
        "label": item.label,
        "category": serde_json::to_value(item.category).unwrap_or(json!(null)),
        "path": item.path.to_string_lossy(),
        "size_bytes": item.size_bytes,
        "default_checked": item.default_checked,
        "shared_with": item.shared_with,
        "junction_target": item.junction_target.as_ref().map(|p| p.to_string_lossy().to_string()),
        "note": item.note,
    })
}

fn validate_plan(plan: &CleanupPlan, errors: &mut Vec<String>) {
    // 1. Junction invariant.
    for item in &plan.items {
        if item.junction_target.is_some() {
            if item.category != ItemCategory::JunctionLink {
                errors.push(format!(
                    "[{}] item {} has junction_target but category {:?}",
                    plan.instance_id, item.id, item.category
                ));
            }
            if item.default_checked {
                errors.push(format!(
                    "[{}] junction item {} must not be default_checked",
                    plan.instance_id, item.id
                ));
            }
            if item.size_bytes != 0 {
                errors.push(format!(
                    "[{}] junction item {} must have size_bytes=0, got {}",
                    plan.instance_id, item.id, item.size_bytes
                ));
            }
        }
    }
    // 2. Unique paths (case-insensitive on Windows).
    let mut seen = std::collections::HashSet::new();
    for item in &plan.items {
        if !seen.insert(norm_key(&item.path)) {
            errors.push(format!(
                "[{}] duplicate path in plan: {}",
                plan.instance_id,
                item.path.display()
            ));
        }
    }
    // 3. No ancestor/descendant overlap between any two listed items.
    for a in &plan.items {
        for b in &plan.items {
            if a.id == b.id {
                continue;
            }
            if is_strict_ancestor(&a.path, &b.path) {
                errors.push(format!(
                    "[{}] parent-child overlap: {} ({}) contains {} ({})",
                    plan.instance_id,
                    a.id,
                    a.path.display(),
                    b.id,
                    b.path.display()
                ));
            }
        }
    }
    // 4. No default-checked deletion item may contain an unchecked user-data/external/pointer item.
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
            if protected_cat
                && !protected.default_checked
                && same_or_child(&protected.path, &checked.path)
            {
                errors.push(format!(
                    "[{}] checked item {} contains unchecked protected item {}: {} inside {}",
                    plan.instance_id,
                    checked.id,
                    protected.id,
                    protected.path.display(),
                    checked.path.display()
                ));
            }
        }
    }
    // 5. Every planned path must actually exist (read-only stat).
    for item in &plan.items {
        if std::fs::symlink_metadata(&item.path).is_err() {
            errors.push(format!(
                "[{}] planned path does not exist: {}",
                plan.instance_id,
                item.path.display()
            ));
        }
    }
}

fn find_item<'a>(plan: &'a CleanupPlan, path: &Path) -> Option<&'a CleanupItem> {
    plan.items.iter().find(|i| same_path(&i.path, path))
}

fn main() {
    let root = std::env::args_os().nth(1)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("CK_DRYRUN_ROOT").map(PathBuf::from))
        .filter(|p| !p.as_os_str().is_empty())
        .expect("Usage: real_dryrun <launcher_parent_dir> (or set CK_DRYRUN_ROOT). Read-only dry-run example.");
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);

    let candidates: [(&str, &str); 7] = [
        ("vodka", "Vodka"),
        ("tequila", "Tequila"),
        ("suspect", "Suspect"),
        ("victory", "VIctoryBogdy"),
        ("lmb", "LarpMoreBetter"),
        ("larp", "Larp"),
        // Darner may have no install dir under the root folder on some machines, but its
        // %LOCALAPPDATA% directories and the %LOCALAPPDATA%\victory junction still exist.
        ("darner", "Darner"),
    ];

    let mut all_install_dirs: Vec<(String, PathBuf)> = Vec::new();
    for (id, dir_name) in candidates {
        let dir = root.join(dir_name);
        if std::fs::symlink_metadata(&dir)
            .map(|m| m.is_dir())
            .unwrap_or(false)
        {
            all_install_dirs.push((id.to_string(), dir));
        }
    }

    if all_install_dirs.is_empty() {
        eprintln!("No real launcher install directories found under {}", root.display());
        std::process::exit(1);
    }

    println!("Read-only dry-run over candidates ({} install dirs exist on disk):", all_install_dirs.len());
    let mut errors: Vec<String> = Vec::new();
    let mut instances_json = Vec::new();
    let mut plans_by_id: Vec<(String, CleanupPlan, PathBuf)> = Vec::new();

    for (id, dir_name) in candidates {
        let dir = root.join(dir_name);
        let install_dir_exists = std::fs::symlink_metadata(&dir)
            .map(|m| m.is_dir())
            .unwrap_or(false);
        let profile_name = ck_profiles::profile_by_id(id)
            .map(|p| p.name.to_string())
            .unwrap_or_else(|| id.to_string());
        let plan = build_cleanup_plan(id, &profile_name, &dir, &all_install_dirs);
        validate_plan(&plan, &mut errors);

        let default_checked_count = plan
            .items
            .iter()
            .filter(|i| i.default_checked)
            .count();
        let (selected_count, selected_bytes) = summarize_selected(&plan, &|item_id| {
            plan.items
                .iter()
                .find(|i| i.id == item_id)
                .map(|i| i.default_checked)
                .unwrap_or(false)
        });
        let total_bytes: u64 = plan
            .items
            .iter()
            .filter(|i| i.junction_target.is_none() && i.category != ItemCategory::JunctionLink)
            .fold(0u64, |acc, i| acc.saturating_add(i.size_bytes));
        let junctions: Vec<serde_json::Value> = plan
            .items
            .iter()
            .filter(|i| i.junction_target.is_some() || i.category == ItemCategory::JunctionLink)
            .map(|i| {
                json!({
                    "id": i.id,
                    "path": i.path.to_string_lossy(),
                    "target": i.junction_target.as_ref().map(|p| p.to_string_lossy().to_string()),
                    "category": serde_json::to_value(i.category).unwrap_or(json!(null)),
                    "size_bytes": i.size_bytes,
                    "default_checked": i.default_checked,
                })
            })
            .collect();

        println!(
            "- {:<9} items={:<3} checked={:<3} selected_bytes={:<12} total_bytes={:<12} junctions={}",
            id,
            plan.items.len(),
            default_checked_count,
            selected_bytes,
            total_bytes,
            junctions.len()
        );
        for j in &junctions {
            println!(
                "    junction {} -> {}",
                j["path"].as_str().unwrap_or(""),
                j["target"].as_str().unwrap_or("<none>")
            );
        }

        let plan_value: serde_json::Value =
            serde_json::from_str(&plan_to_json(&plan)).unwrap_or(json!(null));
        instances_json.push(json!({
            "instance_id": id,
            "instance_name": profile_name,
            "install_dir": dir.to_string_lossy(),
            "install_dir_exists": install_dir_exists,
            "item_count": plan.items.len(),
            "default_checked_count": default_checked_count,
            "default_checked_selected_count": selected_count,
            "default_checked_bytes": selected_bytes,
            "total_non_junction_bytes": total_bytes,
            "junctions": junctions,
            "plan": plan_value,
        }));
        plans_by_id.push((id.to_string(), plan, dir.clone()));
    }

    // ---- Suspect special checks (read-only) ----
    let local = local_app_data.clone().unwrap_or_default();
    let lookup = |key: &str| -> Option<PathBuf> { std::env::var_os(key).map(PathBuf::from) };
    let resolve_input = if local.as_os_str().is_empty() {
        PathBuf::new()
    } else {
        local.clone()
    };
    let resolved_data_dir = ck_profiles::resolve_suspect_home(&resolve_input, &lookup);
    let expected_data_dir = root.join("Suspect").join("Suspect");
    let home_txt_path = local.join("Suspect").join("home.txt");
    let home_txt_content = std::fs::read_to_string(&home_txt_path)
        .ok()
        .map(|s| s.trim().to_string());
    let backups_dir = ck_profiles::suspect_backups_dir(&resolved_data_dir);

    let suspect_plan = plans_by_id
        .iter()
        .find(|(id, _, _)| id == "suspect")
        .map(|(_, p, _)| p);
    let mut suspect_findings = json!({});
    if let Some(plan) = suspect_plan {
        let home_items: Vec<&CleanupItem> = plan
            .items
            .iter()
            .filter(|i| same_path(&i.path, &home_txt_path))
            .collect();
        if std::fs::symlink_metadata(&home_txt_path).is_ok() {
            if home_items.is_empty() {
                errors.push("[suspect] home.txt exists but no plan item for it".to_string());
            }
            for item in &home_items {
                if item.id != "suspect-home-txt" {
                    errors.push(format!(
                        "[suspect] home.txt item has id {} (expected suspect-home-txt)",
                        item.id
                    ));
                }
            }
        } else if !home_items.is_empty() {
            errors.push("[suspect] home.txt item listed but file does not exist".to_string());
        }
        let home_item = home_items
            .iter()
            .find(|i| same_path(&i.path, &home_txt_path))
            .map(|i| item_brief(i));

        let data_item = plan
            .items
            .iter()
            .find(|i| i.id == "suspect-data")
            .map(item_brief);
        let backups_item = backups_dir
            .as_ref()
            .and_then(|p| find_item(plan, p))
            .map(item_brief);
        if let Some(backups_path) = backups_dir.as_ref() {
            if std::fs::symlink_metadata(backups_path).is_ok() {
                match find_item(plan, backups_path) {
                    Some(item) => {
                        if item.category != ItemCategory::External || item.default_checked {
                            errors.push(format!(
                                "[suspect] backups_dir {} must be External/default_checked=false, got {:?}/{}",
                                backups_path.display(),
                                item.category,
                                item.default_checked
                            ));
                        }
                    }
                    None => errors.push(format!(
                        "[suspect] backups_dir {} exists but is missing from plan",
                        backups_path.display()
                    )),
                }
            }
        }

        // Diagnostic: parent-child overlap where a default-checked Program dir contains
        // a default-unchecked user data item (important audit finding).
        let mut overlaps: Vec<serde_json::Value> = Vec::new();
        for parent in &plan.items {
            for child in &plan.items {
                if parent.id == child.id {
                    continue;
                }
                let p = norm_key(&parent.path);
                let c = norm_key(&child.path);
                if c.starts_with(&format!("{}\\", p))
                    && parent.default_checked
                    && !child.default_checked
                {
                    overlaps.push(json!({
                        "parent_id": parent.id,
                        "parent_path": parent.path.to_string_lossy(),
                        "parent_category": serde_json::to_value(parent.category).unwrap_or(json!(null)),
                        "parent_default_checked": parent.default_checked,
                        "child_id": child.id,
                        "child_path": child.path.to_string_lossy(),
                        "child_category": serde_json::to_value(child.category).unwrap_or(json!(null)),
                        "child_default_checked": child.default_checked,
                    }));
                }
            }
        }

        let matches_expected = same_path(&resolved_data_dir, &expected_data_dir)
            && home_txt_content
                .as_ref()
                .map(|c| same_path(Path::new(c), &expected_data_dir))
                .unwrap_or(false);
        if !matches_expected {
            errors.push(format!(
                "[suspect] resolved data dir {:?} / home.txt {:?} does not match expected {}",
                resolved_data_dir,
                home_txt_content,
                expected_data_dir.display()
            ));
        }

        suspect_findings = json!({
            "local_app_data": local.to_string_lossy(),
            "home_txt_path": home_txt_path.to_string_lossy(),
            "home_txt_exists": home_txt_path.exists(),
            "home_txt_content": home_txt_content,
            "resolved_data_dir": resolved_data_dir.to_string_lossy(),
            "expected_data_dir": expected_data_dir.to_string_lossy(),
            "resolved_matches_expected": matches_expected,
            "plan_home_txt_item": home_item,
            "plan_data_item": data_item,
            "plan_backups_dir": backups_dir.as_ref().map(|p| p.to_string_lossy().to_string()),
            "plan_backups_item": backups_item,
            "default_checked_parent_overlaps": overlaps,
        });
    }

    // ---- Specific LOCALAPPDATA junction observations ----
    let observe_local_junction = |path: PathBuf, plan_id: &str| -> serde_json::Value {
        let exists = std::fs::symlink_metadata(&path).is_ok();
        let is_link = is_reparse_point(&path);
        let target = junction_target(&path);
        let plan_item = plans_by_id
            .iter()
            .find(|(id, _, _)| id == plan_id)
            .and_then(|(_, plan, _)| find_item(plan, &path))
            .map(item_brief);
        let in_expected_plan = plan_item
            .as_ref()
            .map(|v| {
                v["category"] == json!("JunctionLink")
                    && v["default_checked"] == json!(false)
                    && v["size_bytes"] == json!(0)
            })
            .unwrap_or(false);
        json!({
            "path": path.to_string_lossy(),
            "exists": exists,
            "is_reparse_point": is_link,
            "junction_target": target.as_ref().map(|p| p.to_string_lossy().to_string()),
            "expected_plan_instance": plan_id,
            "plan_item": plan_item,
            "recognized_as_junction_link_in_plan": in_expected_plan,
        })
    };

    let mut junction_observations = serde_json::Map::new();
    if !local.as_os_str().is_empty() {
        let bogdy = local.join("VIctoryBogdy");
        let bogdy_obs = observe_local_junction(bogdy.clone(), "victory");
        if bogdy.exists() && bogdy_obs["recognized_as_junction_link_in_plan"] != json!(true) {
            errors.push(format!(
                "[victory] {} must be recognized as JunctionLink in victory plan",
                bogdy.display()
            ));
        }
        junction_observations.insert("LOCALAPPDATA_VIctoryBogdy".to_string(), bogdy_obs);

        let bogdy_nvidia = local.join("VIctoryBogdy-NVIDIA");
        junction_observations.insert(
            "LOCALAPPDATA_VIctoryBogdy-NVIDIA".to_string(),
            observe_local_junction(bogdy_nvidia, "victory"),
        );

        let victory = local.join("victory");
        let victory_obs = observe_local_junction(victory.clone(), "darner");
        if victory.exists() && victory_obs["recognized_as_junction_link_in_plan"] != json!(true) {
            errors.push(format!(
                "[darner] {} must be recognized as JunctionLink in darner plan",
                victory.display()
            ));
        }
        junction_observations.insert("LOCALAPPDATA_victory".to_string(), victory_obs);
    }

    let invariant_errors: Vec<String> = errors.clone();
    let report = json!({
        "read_only": true,
        "note": "Generated by crates/ck-uninstall/examples/real_dryrun.rs. Read-only inspection; only this JSON file was written.",
        "root": root.to_string_lossy(),
        "all_install_dirs": all_install_dirs.iter().map(|(id, p)| json!({"instance_id": id, "install_dir": p.to_string_lossy()})).collect::<Vec<_>>(),
        "instances": instances_json,
        "suspect": suspect_findings,
        "junction_observations": serde_json::Value::Object(junction_observations),
        "invariants": {
            "ok": invariant_errors.is_empty(),
            "errors": invariant_errors,
        },
    });
    if report["invariants"]["ok"] == json!(false) {
        eprintln!("Invariant failures: {:#?}", errors);
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let project_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .unwrap_or(&manifest_dir);
    let review_dir = project_root.join("review");
    if let Err(e) = std::fs::create_dir_all(&review_dir) {
        eprintln!("Failed to create review dir {}: {}", review_dir.display(), e);
        std::process::exit(1);
    }
    let out_path = review_dir.join("real-uninstall-dryrun.json");
    let text = serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string());
    if let Err(e) = std::fs::write(&out_path, text) {
        eprintln!("Failed to write {}: {}", out_path.display(), e);
        std::process::exit(1);
    }
    println!("Wrote {}", out_path.display());
    println!("Invariant check ok={}", errors.is_empty());

    if !errors.is_empty() {
        // Keep exit code 0 only if the JSON was written; still surface failures loudly.
        std::process::exit(2);
    }
}
