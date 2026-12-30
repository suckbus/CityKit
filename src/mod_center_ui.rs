//! 修改器原生界面：本机扫描与路径导入、官网更新提示、真实安装向导与真实卸载确认弹窗。

use crate::app::CityKitApp;
use crate::kerosene_official;
use crate::mod_center::{self, ModStage, ModToolKind};
use crate::mod_sources;
use crate::theme::Palette;
use crate::views::switch_toggle;
use crate::views_pages::modal_shell;
use crate::widgets;
use egui::{Color32, RichText, Vec2};
use std::path::{Path, PathBuf};

fn log_color(level: &str, p: &Palette) -> Color32 {
    match level {
        "bad" => p.danger,
        "warn" => p.warn,
        "ok" => p.ok,
        _ => p.sub,
    }
}

fn draw_log_box(ui: &mut egui::Ui, logs: &[String], p: &Palette, max_h: f32) {
    let w = ui.available_width().max(100.0);
    egui::Frame::new()
        .fill(p.card2)
        .stroke(egui::Stroke::new(1.0_f32, widgets::rgba_tint(p.line_soft, 110)))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(w - 24.0);
            if logs.is_empty() {
                ui.label(RichText::new("（暂无日志输出）").size(11.5).color(p.t3));
            } else {
                egui::ScrollArea::vertical()
                    .max_height(max_h)
                    .stick_to_bottom(true)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(w - 24.0);
                        let rev_tail: Vec<&String> = logs.iter().rev().take(600).collect();
                        for line in rev_tail.into_iter().rev() {
                            let c = log_color(mod_center::classify_log_level_line(line), p);
                            ui.label(RichText::new(line).size(11.5).color(c));
                            ui.add_space(1.5);
                        }
                    });
            }
        });
}

fn draw_progress_value(ui: &mut egui::Ui, prog: &Option<(u64, Option<u64>, String)>, p: &Palette) {
    if let Some((b_ref, t_ref, label)) = prog {
        let bytes = *b_ref;
        let total = *t_ref;
        let frac = total.filter(|t| *t > 0).map(|t| (bytes as f32 / t as f32).clamp(0.0, 1.0));
        let w = ui.available_width().max(80.0);
        widgets::progress_bar(ui, p, w, frac, true);
        ui.add_space(4.0);
        let size_txt = match total {
            Some(t) => format!("{:.1} MB / {:.1} MB", bytes as f64 / 1048576.0, t as f64 / 1048576.0),
            None => format!("{:.1} MB", bytes as f64 / 1048576.0),
        };
        ui.label(RichText::new(format!("{size_txt} · {label}")).size(11.5).color(p.sub));
    }
}

fn section_caption(ui: &mut egui::Ui, text: &str, p: &Palette) {
    ui.label(RichText::new(text).size(12.0).strong().color(p.sub));
    ui.add_space(4.0);
}

pub fn draw_mods_page(app: &mut CityKitApp, ui: &mut egui::Ui) {
    let p = app.pal();
    let pid = app.cur().profile_id.clone();
    let root_cur = app.cur().install_dir.clone();
    let pname = app.cur().name.clone();
    let ck = app.cur_cache_key();
    if !app.mod_rows.contains_key(&ck) && !root_cur.as_os_str().is_empty() {
        app.refresh_mod_cache(&pid, &root_cur);
    }

    if !app.mod_center.auto_scan_started && !app.scanning {
        app.mod_center.auto_scan_started = true;
        app.start_mod_scan();
    }
    if !app.mod_center.update_auto_started {
        app.mod_center.update_auto_started = true;
        app.start_mod_update_check();
    }

    ui.label(RichText::new("修改器").size(19.0).strong().color(p.text));
    ui.add_space(2.0);
    ui.label(RichText::new("左侧选择启动器即对应其修改器安装目标，也可在下方手动导入目录。更新只提示不自动覆盖，安装/重装时按所选来源下载。").size(12.0).color(p.sub));
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
        ui.label(RichText::new(format!("下载缓存目录：{}", app.settings.mod_cache_root_path().display())).size(11.0).color(p.t3));
        ui.label(RichText::new("（可在「设置 → 修改器下载与缓存目录」自定义，后续重装/更新沿用该目录）").size(11.0).color(p.t3));
    });
    if app.mod_center.op_busy {
        ui.add_space(3.0);
        ui.label(RichText::new(format!("后台任务进行中：{}", app.mod_center.busy_label)).size(11.5).color(p.warn));
    }
    ui.add_space(10.0);

    // Compact context bar bound to the left sidebar instance selector
    let mut do_scan = false;
    let mut do_open_cur = false;
    egui::Frame::new()
        .fill(p.panel)
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(14, 7))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width().max(100.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                ui.label(RichText::new("当前安装目标").size(12.5).strong().color(p.text));
                widgets::pill(ui, &pname, p.accent, p.accent_soft);
                let path_w = (ui.available_width() - 205.0).max(140.0);
                ui.allocate_ui_with_layout(Vec2::new(path_w, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(RichText::new(root_cur.display().to_string()).size(12.0).color(p.sub));
                });
                if widgets::ghost_button(ui, "打开目录", &p).clicked() {
                    do_open_cur = true;
                }
                if widgets::secondary_button(ui, if app.mod_center.scanning { "扫描中..." } else { "重新扫描本机" }, &p, !app.mod_center.scanning).clicked() {
                    do_scan = true;
                }
            });
        });
    if do_scan {
        app.start_mod_scan();
    }
    if do_open_cur && !root_cur.as_os_str().is_empty() {
        let _ = crate::actions::open_dir(&root_cur);
    }

    ui.add_space(10.0);
    draw_current_mod_cards(app, ui, &p, &root_cur, &pid, &pname);
    ui.add_space(10.0);

    egui::Frame::new()
        .fill(p.panel)
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width().max(100.0));
            draw_manual_import_row(ui, app, &p);
            let has_pkg_hint = !app.mod_center.local_pkg_candidates.is_empty()
                || !app.settings.kero_pkg_source.trim().is_empty()
                || !app.settings.menyoo_pkg_source.trim().is_empty();
            if has_pkg_hint {
                draw_local_pkg_hint_row(ui, app, ModToolKind::Kerosene, &p);
                draw_local_pkg_hint_row(ui, app, ModToolKind::Menyoo, &p);
            }
        });

    if let Some((ok, line, bdir)) = app.mod_center.last_result_banner.clone() {
        ui.add_space(12.0);
        widgets::soft_banner(
            ui,
            if ok { "最近一次修改器操作成功" } else { "最近一次修改器操作未完全成功" },
            &line,
            &p,
            if ok { p.ok } else { p.warn },
            if ok { p.ok_soft } else { p.warn_soft },
        );
        if let Some(b) = bdir {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("备份位置：{}", b.display())).size(11.5).color(p.sub));
                if widgets::ghost_button(ui, "打开备份目录", &p).clicked() {
                    if let Err(e) = crate::actions::open_dir(&b) {
                        app.toast(e, p.danger);
                    }
                }
            });
        }
    }
    ui.add_space(12.0);

    if !app.mod_center.last_op_logs.is_empty() {
        let mut copy_logs = false;
        widgets::full_card(&p, ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("修改器操作日志（最近会话）").size(13.5).strong().color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::secondary_button(ui, "复制全部修改器日志", &p, !app.mod_center.last_op_logs.is_empty()).clicked() {
                        copy_logs = true;
                    }
                });
            });
            ui.add_space(6.0);
            let tail: Vec<String> = app.mod_center.last_op_logs.iter().rev().take(12).rev().cloned().collect();
            draw_log_box(ui, &tail, &p, 180.0);
        });
        if copy_logs {
            ui.ctx().copy_text(app.mod_center.last_op_logs.join("\n"));
            app.toast("已复制修改器日志到剪贴板", p.info);
        }
        ui.add_space(12.0);
    }

    widgets::full_card(&p, ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new("入口与组件占用（已缓存）").size(13.0).strong().color(p.text));
        ui.add_space(6.0);
        if let Some(rows) = app.mod_rows.get(&ck) {
            for r in rows {
                ui.horizontal(|ui| {
                    ui.set_min_width(ui.available_width());
                    ui.add_sized([170.0, 24.0], egui::Label::new(RichText::new(&r.name).size(12.0).strong().color(p.text)).truncate());
                    if r.exists {
                        widgets::pill(ui, "已存在", p.ok, p.ok_soft);
                    } else {
                        widgets::pill(ui, "未占用", p.t3, p.card2);
                    }
                    ui.add_sized([260.0, 24.0], egui::Label::new(RichText::new(&r.rel).size(11.5).color(p.t3)).truncate());
                    ui.label(RichText::new(if r.version != "-" { format!("v{}", r.version) } else { r.role.clone() }).size(11.0).color(p.sub));
                });
                ui.add_space(3.0);
            }
        } else {
            ui.label(RichText::new("当前实例暂无占用快照数据。").size(11.5).color(p.t3));
        }
    });
}

fn path_eq_ci(a: &str, b: &str) -> bool {
    a.trim().trim_end_matches(['\\', '/']).eq_ignore_ascii_case(b.trim().trim_end_matches(['\\', '/']))
}

fn kero_mods_candidates_for(profile_id: &str, target: &Path) -> Vec<PathBuf> {
    let mut v = vec![
        target.join("mods"),
        target.join("runtime").join("mods"),
        target.join("engine").join("mods"),
    ];
    if target.file_name().map(|s| s.to_string_lossy().eq_ignore_ascii_case("mods")).unwrap_or(false) {
        v.push(target.to_path_buf());
    }
    if let Some(lad) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let pid = profile_id.to_ascii_lowercase();
        if pid.contains("victory") {
            v.push(lad.join("victory").join("mods"));
        } else if pid == "darner" {
            v.push(lad.join("darner").join("mods"));
        } else if pid == "suspect" {
            let sus = ck_profiles::resolve_suspect_home(&lad, &|k| std::env::var_os(k).map(PathBuf::from));
            v.push(sus.join("mods"));
        }
    }
    v
}

fn cached_kero_asi_version(app: &CityKitApp, asi: &Path) -> Option<String> {
    let mtime = std::fs::metadata(asi).and_then(|m| m.modified()).ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    let key = asi.to_string_lossy().to_string();
    let cid = egui::Id::new("ck-kero-asi-ver-cache");
    if let Some(map) = app.ctx.data(|d| d.get_temp::<std::collections::HashMap<String, (u64, String)>>(cid)) {
        if let Some((mt, ver)) = map.get(&key) {
            if *mt == mtime { return Some(ver.clone()); }
        }
    }
    let ver = mod_sources::kerosene_asi_version(asi)?;
    app.ctx.data_mut(|d| {
        let mut map = d.get_temp_mut_or_default::<std::collections::HashMap<String, (u64, String)>>(cid);
        if map.len() > 256 { map.clear(); }
        map.insert(key, (mtime, ver.clone()));
    });
    Some(ver)
}

fn kero_local_install(app: &CityKitApp, profile_id: &str, target: &Path) -> Option<(String, String)> {
    let cands = kero_mods_candidates_for(profile_id, target);
    if let Some(e) = app.mod_center.scanned.iter().find(|e| {
        e.tool == ModToolKind::Kerosene
            && e.installed
            && cands.iter().any(|c| path_eq_ci(&c.to_string_lossy(), &e.mods_dir.to_string_lossy()))
    }) {
        return Some((e.version.clone(), e.detail.clone()));
    }
    for c in &cands {
        let asi = c.join("Kerosene.asi");
        if asi.is_file() {
            let v = cached_kero_asi_version(app, &asi).unwrap_or_else(|| "?".into());
            return Some((v, format!("本地目录检测到 Kerosene.asi：{}", c.display())));
        }
    }
    None
}

fn draw_manual_import_row(ui: &mut egui::Ui, app: &mut CityKitApp, p: &Palette) {
    let mut do_import = false;
    let mut reset_cur = false;
    let mut browse_dir = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("手动导入目录").size(12.5).strong().color(p.sub));
        let avail = (ui.available_width() - 285.0).max(150.0);
        let te = widgets::path_input(ui, &mut app.mod_center.target_dir_input, "粘贴或选择启动器/运行器目录", avail, p);
        if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            do_import = true;
        }
        if widgets::secondary_button(ui, "选择目录…", p, true).clicked() {
            browse_dir = true;
        }
        if widgets::secondary_button(ui, "导入目录", p, true).clicked() {
            do_import = true;
        }
        if widgets::ghost_button(ui, "当前实例目录", p).clicked() {
            reset_cur = true;
        }
    });

    if browse_dir {
        let cur = app.mod_center.target_dir_input.trim().to_string();
        let start = if cur.is_empty() { None } else { Some(Path::new(&cur)) };
        match crate::actions::pick_folder_dialog(start, "选择修改器目标目录") {
            Ok(Some(dir)) => app.mod_center.target_dir_input = dir.display().to_string(),
            Ok(None) => {}
            Err(e) => app.toast(e, p.danger),
        }
    }
    if reset_cur {
        app.mod_center.target_dir_input = app.cur().install_dir.display().to_string();
    }
    if do_import {
        let raw = app.mod_center.target_dir_input.trim().trim_matches('"').trim().to_string();
        let pb = PathBuf::from(&raw);
        if raw.is_empty() || !pb.is_dir() {
            app.toast("导入失败：该路径不存在或不是文件夹", p.warn);
        } else {
            let norm = pb.display().to_string();
            if !app.settings.mod_custom_targets.iter().any(|x| x.eq_ignore_ascii_case(&norm)) {
                app.settings.mod_custom_targets.insert(0, norm.clone());
                app.settings.mod_custom_targets.truncate(12);
                let _ = app.settings.save();
            }
            app.mod_center.target_dir_input = norm;
            app.start_mod_scan();
            app.toast("已加入目标候选（可在安装/卸载弹窗的快速选择中直接选用）", p.ok);
        }
    }

    let clean = app.mod_center.target_dir_input.trim().trim_matches('"').trim().to_string();
    if !clean.is_empty() {
        let pb = Path::new(&clean);
        let imp_pid = app.instances.iter()
            .find(|i| path_eq_ci(&i.install_dir.to_string_lossy(), &clean))
            .map(|i| i.profile_id.clone())
            .unwrap_or_default();
        let kero_opt = kero_local_install(app, &imp_pid, pb);
        let kero_ok = kero_opt.is_some();
        let kero_b = kero_opt.map(|(v, _)| format!("已安装 {v}")).unwrap_or_else(|| "未安装".into());
        let (men_b, men_ok, _) = local_status_badge(app, ModToolKind::Menyoo, &clean, &imp_pid);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
            ui.label(RichText::new("该目录识别：").size(11.5).color(p.sub));
            ui.label(RichText::new("Kerosene").size(11.5).strong().color(p.text));
            if kero_ok { widgets::pill(ui, &kero_b, p.ok, p.ok_soft); } else { widgets::pill(ui, &kero_b, p.t3, p.card2); }
            ui.label(RichText::new("Menyoo DX12").size(11.5).strong().color(p.text));
            if men_ok { widgets::pill(ui, &men_b, p.ok, p.ok_soft); } else { widgets::pill(ui, &men_b, p.t3, p.card2); }
            ui.label(RichText::new("（已入快速选择；上方双卡跟随左侧当前启动器）").size(11.0).color(p.t3));
        });
    }
}

fn local_status_badge(app: &CityKitApp, tool: ModToolKind, target_s: &str, profile_id: &str) -> (String, bool, String) {
    let clean = target_s.trim().trim_matches('"').trim();
    if clean.is_empty() {
        return ("未选择目标".into(), false, "请在上方或左侧选择目标目录".into());
    }
    let p = Path::new(clean);
    match tool {
        ModToolKind::Kerosene => {
            if let Some((v, d)) = kero_local_install(app, profile_id, p) {
                (format!("已安装 {v}"), true, d)
            } else {
                ("未安装".into(), false, "点击「安装到此实例」可打开中文安装向导".into())
            }
        }
        ModToolKind::Menyoo => {
            for e in app.mod_center.scanned.iter().filter(|e| e.tool == tool && e.installed) {
                if e.target_root.to_string_lossy().eq_ignore_ascii_case(clean) {
                    return (format!("已安装 {}", e.version), true, e.detail.clone());
                }
            }
            if let Some(v) = ck_menyoo_version_only(p) {
                (format!("已安装 {v}"), true, "通过官方 version.txt 标记识别".into())
            } else if p.join("dxgi.dll").is_file() && !mod_sources::is_menyoo_pkg_root(p) {
                ("存在 dxgi.dll".into(), false, "目录存在 dxgi.dll（可能是其它代理插件），安装建议选 mods 注入".into())
            } else {
                ("未安装".into(), false, "点击「安装到此实例」配置模式、注入与中文菜单".into())
            }
        }
    }
}

fn ck_menyoo_version_only(p: &Path) -> Option<String> {
    for cand in [p.join("menyooStuff").join("version.txt"), p.join("mods").join("menyooStuff").join("version.txt")] {
        if let Ok(t) = std::fs::read_to_string(cand) {
            let s = t.trim();
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn draw_remote_block(ui: &mut egui::Ui, app: &mut CityKitApp, tool: ModToolKind, target_dir: &Path, pid: &str, p: &Palette) {
    let mut open_rel = false;
    let mut copy_url: Option<String> = None;
    let mut recheck = false;
    let mut open_home = false;

    let st = match tool {
        ModToolKind::Kerosene => app.mod_center.kero_remote.clone(),
        ModToolKind::Menyoo => app.mod_center.menyoo_remote.clone(),
    };
    let local_s = match tool {
        ModToolKind::Kerosene => kero_local_install(app, pid, target_dir).map(|(v, _)| v).unwrap_or_else(|| "未安装".into()),
        ModToolKind::Menyoo => ck_menyoo_version_only(target_dir).unwrap_or_else(|| "未安装".into()),
    };
    let any_checking = app.mod_center.kero_remote.checking || app.mod_center.menyoo_remote.checking;
    let asset_url_for_copy = st.tag.as_ref().map(|tag| {
        let (repo, asset_name) = match tool {
            ModToolKind::Kerosene => {
                let kind = mod_sources::KeroZipKind::Larp;
                (mod_sources::kerosene_repo(), kind.asset_name(tag))
            }
            ModToolKind::Menyoo => (mod_sources::menyoo_repo(), mod_sources::menyoo_full_asset_name(tag)),
        };
        let official = mod_sources::official_release_asset_url(repo, tag, &asset_name);
        let primary = app.settings.mirror_primary.trim().trim_end_matches('/');
        if primary.is_empty() { official } else { format!("{primary}/{official}") }
    });
    let default_release_page = match tool {
        ModToolKind::Kerosene => "https://github.com/ACDevkit/Kerosene/releases",
        ModToolKind::Menyoo => "https://github.com/joeplenty/menyoo-dx12/releases",
    };

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(7.0, 4.0);
        ui.label(RichText::new("官网").size(11.5).color(p.sub));
        if st.checking {
            widgets::pill(ui, "查询中...", p.info, p.info_soft);
        } else if let Some(tag) = &st.tag {
            let older = local_s != "未安装" && mod_sources::is_version_older(&local_s, tag);
            if older {
                widgets::pill(ui, &format!("{tag} · 有新版"), p.warn, p.warn_soft);
            } else {
                widgets::pill(ui, &tag.to_string(), p.ok, p.ok_soft);
            }
        } else if st.error.is_some() {
            widgets::pill(ui, "查询失败", p.warn, p.warn_soft);
        }
        if !any_checking && widgets::ghost_button(ui, "检查更新", p).clicked() {
            recheck = true;
        }
        if st.tag.is_some() {
            if widgets::ghost_button(ui, "官网页 ↗", p).clicked() {
                open_rel = true;
            }
            if asset_url_for_copy.is_some() && widgets::ghost_button(ui, "加速链接", p).clicked() {
                copy_url = asset_url_for_copy.clone();
            }
        } else {
            if widgets::ghost_button(ui, "官网页 ↗", p).clicked() {
                open_home = true;
            }
        }
    });

    if recheck {
        app.start_mod_update_check();
    }
    if open_rel {
        crate::actions::open_url(&st.html_url);
    }
    if open_home {
        crate::actions::open_url(default_release_page);
    }
    if let Some(u) = copy_url {
        ui.ctx().copy_text(u);
        app.toast("已复制加速下载链接到剪贴板（未自动下载）", p.info);
    }
}

fn short_ver_from_name(name: &str) -> Option<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() && i > 0 && (chars[i - 1] == 'v' || chars[i - 1] == 'V' || chars[i - 1] == '-') {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') { i += 1; }
            let s: String = chars[start..i].iter().collect();
            if s.matches('.').count() >= 1 { return Some(s); }
        } else {
            i += 1;
        }
    }
    None
}

fn draw_local_pkg_hint_row(ui: &mut egui::Ui, app: &mut CityKitApp, tool: ModToolKind, p: &Palette) {
    let cur_local = match tool {
        ModToolKind::Kerosene => app.settings.kero_pkg_source.clone(),
        ModToolKind::Menyoo => app.settings.menyoo_pkg_source.clone(),
    };
    let cands: Vec<PathBuf> = app.mod_center.local_pkg_candidates.iter()
        .filter(|(t, _)| *t == tool)
        .map(|(_, p)| p.clone())
        .take(4)
        .collect();
    if cur_local.trim().is_empty() && cands.is_empty() {
        return;
    }

    let mut clear_local = false;
    let mut set_local: Option<String> = None;
    let tool_short = match tool { ModToolKind::Kerosene => "Kerosene", ModToolKind::Menyoo => "Menyoo" };

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
        ui.label(RichText::new(format!("{tool_short} 本地包：")).size(11.0).color(p.t3));
        if !cur_local.trim().is_empty() {
            let tip_cur = format!("当前默认本地安装包：\n{cur_local}");
            ui.label(RichText::new("已选本地包").size(11.5).strong().color(p.info)).on_hover_text(tip_cur);
            if widgets::secondary_button(ui, "恢复官方在线包", p, true).clicked() {
                clear_local = true;
            }
        }
        for c in cands {
            let full = c.display().to_string();
            let is_sel = cur_local.eq_ignore_ascii_case(&full);
            let name = c.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "包".into());
            let ver = short_ver_from_name(&name);
            let label = match ver {
                Some(v) => format!("v{v}{}", if is_sel { "（当前）" } else { "" }),
                None => format!("本地候选包{}", if is_sel { "（当前）" } else { "" }),
            };
            let tip = format!("点击设为默认本地安装包（离线使用、无需下载）：\n{full}");
            if widgets::secondary_button(ui, &label, p, !is_sel).on_hover_text(tip).clicked() && !is_sel {
                set_local = Some(full);
            }
        }
    });

    if clear_local {
        match tool {
            ModToolKind::Kerosene => app.settings.kero_pkg_source.clear(),
            ModToolKind::Menyoo => app.settings.menyoo_pkg_source.clear(),
        }
        let _ = app.settings.save();
        app.toast("已恢复为官方在线包来源（镜像加速 + SHA-256 校验）", p.info);
    }
    if let Some(s) = set_local {
        match tool {
            ModToolKind::Kerosene => app.settings.kero_pkg_source = s,
            ModToolKind::Menyoo => app.settings.menyoo_pkg_source = s,
        }
        let _ = app.settings.save();
        app.toast("已记录本地安装包来源；安装时可选用它免下载安装", p.ok);
    }
}

fn draw_current_mod_cards(app: &mut CityKitApp, ui: &mut egui::Ui, p: &Palette, root_cur: &Path, pid: &str, pname: &str) {
    ui.columns(2, |cols| {
        draw_one_current_mod_card(app, &mut cols[0], p, ModToolKind::Kerosene, root_cur, pid, pname);
        draw_one_current_mod_card(app, &mut cols[1], p, ModToolKind::Menyoo, root_cur, pid, pname);
    });
}

fn draw_one_current_mod_card(app: &mut CityKitApp, ui: &mut egui::Ui, p: &Palette, tool: ModToolKind, root_cur: &Path, pid: &str, _pname: &str) {
    let target_s = root_cur.display().to_string();
    let (badge, inst_flag, detail) = local_status_badge(app, tool, &target_s, pid);
    let ver_only = badge.strip_prefix("已安装 ").unwrap_or(&badge).to_string();
    let busy = app.mod_center.op_busy;
    let mut open_install = false;
    let mut open_uninst = false;
    let mut open_dir = false;
    let mut open_planner = false;

    egui::Frame::new()
        .fill(p.panel)
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .corner_radius(egui::CornerRadius::same(11))
        .inner_margin(egui::Margin::symmetric(18, 14))
        .show(ui, |ui| {
            let inner_w = (ui.available_width() - 36.0).max(240.0);
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                let badge_txt = match tool { ModToolKind::Kerosene => "K", ModToolKind::Menyoo => "M" };
                egui::Frame::new()
                    .fill(if tool == ModToolKind::Kerosene { p.accent_soft } else { p.info_soft })
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(9, 4))
                    .show(ui, |ui| {
                        ui.label(RichText::new(badge_txt).size(15.0).strong().color(if tool == ModToolKind::Kerosene { p.accent } else { p.info }));
                    });
                ui.label(RichText::new(tool.title()).size(15.0).strong().color(p.text));
                if inst_flag {
                    widgets::pill(ui, &badge, p.ok, p.ok_soft);
                } else if badge == "存在 dxgi.dll" {
                    widgets::pill(ui, &badge, p.warn, p.warn_soft);
                } else {
                    widgets::pill(ui, &badge, p.t3, p.card2);
                }
            });
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(p.card2)
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width().max(100.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                        ui.label(RichText::new("本地").size(11.5).color(p.sub));
                        if inst_flag {
                            ui.label(RichText::new(&ver_only).size(13.5).strong().color(p.text));
                        } else {
                            ui.label(RichText::new("未安装").size(12.5).strong().color(p.t3));
                        }
                        draw_remote_block(ui, app, tool, root_cur, pid, p);
                    });
                });

            ui.add_space(8.0);
            let info_line = if inst_flag || badge == "存在 dxgi.dll" || badge == "未选择目标" {
                detail.clone()
            } else {
                match tool {
                    ModToolKind::Kerosene => "安装自动识别包系布局并预置简体中文菜单".into(),
                    ModToolKind::Menyoo => "可选运行模式、注入位置、Chaos 包与中文菜单".into(),
                }
            };
            ui.label(RichText::new(info_line).size(11.5).color(p.text));
            let ref_line = match tool {
                ModToolKind::Kerosene => {
                    let hk = ck_mods::default_hotkey_for_profile(pid);
                    format!("默认热键 {hk} · 官方 install.bat 部署与自动备份")
                }
                ModToolKind::Menyoo => "官方 install.ps1 驱动 · 预编译二进制 · 卸载前备份".into(),
            };
            ui.label(RichText::new(ref_line).size(11.0).color(p.t3));

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                let inst_label = if inst_flag { "安装 / 重装到此实例" } else { "安装到此实例" };
                if widgets::primary_button(ui, inst_label, p, !busy && !root_cur.as_os_str().is_empty()).clicked() {
                    open_install = true;
                }
                if widgets::danger_outline_button(ui, "卸载", p, !busy && inst_flag).clicked() {
                    open_uninst = true;
                }
                if widgets::ghost_button(ui, "目录", p).clicked() {
                    open_dir = true;
                }
                if tool == ModToolKind::Kerosene && widgets::ghost_button(ui, "布局规划", p).clicked() {
                    open_planner = true;
                }
            });
        });

    if open_install {
        app.open_mod_install_modal(tool, Some(root_cur.to_path_buf()));
    }
    if open_uninst && inst_flag {
        app.open_mod_uninstall_modal(tool, Some(root_cur.to_path_buf()));
    }
    if open_dir && !root_cur.as_os_str().is_empty() {
        let _ = crate::actions::open_dir(root_cur);
    }
    if open_planner {
        app.open_kero_wizard();
    }
}


// ---------------------------------------------------------------------------
// Install & Uninstall Modals
// ---------------------------------------------------------------------------

pub fn draw_mod_center_modals(ctx: &egui::Context, app: &mut CityKitApp) {
    draw_install_modal(ctx, app);
    draw_uninstall_modal(ctx, app);
}

fn draw_stage_pills(ui: &mut egui::Ui, labels: &[&str], active_idx: usize, p: &Palette) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(7.0, 4.0);
        for (i, lbl) in labels.iter().enumerate() {
            if i == active_idx {
                widgets::pill(ui, lbl, Color32::WHITE, p.accent);
            } else {
                widgets::pill(ui, lbl, p.t3, p.card2);
            }
        }
    });
    ui.add_space(10.0);
}

fn draw_install_modal(ctx: &egui::Context, app: &mut CityKitApp) {
    if app.mod_center.install_modal.is_none() {
        return;
    }
    let p = app.pal();
    let mod_cache_display = app.settings.mod_cache_root_path().display().to_string();
    let app_rc = std::cell::RefCell::new(app);

    let do_precheck = std::cell::Cell::new(false);
    let do_execute = std::cell::Cell::new(false);
    let do_cancel = std::cell::Cell::new(false);
    let back_to_config = std::cell::Cell::new(false);
    let close_modal = std::cell::Cell::new(false);
    let open_target_dir = std::cell::Cell::new(false);
    let open_backup_dir = std::cell::Cell::new(false);
    let copy_logs = std::cell::Cell::new(false);
    let dialog_err: std::cell::Cell<Option<String>> = std::cell::Cell::new(None);

    let (title, target_s) = {
        let a = app_rc.borrow();
        let m = a.mod_center.install_modal.as_ref().unwrap();
        let st = match m.stage {
            ModStage::Config => "参数与来源",
            ModStage::Prechecking => "正在预检",
            ModStage::Confirm => "确认信息",
            ModStage::Running => "执行安装中",
            ModStage::Done => "安装结果",
        };
        (format!("安装 {} · 当前步骤：{st}", m.tool.title()), m.target_input.clone())
    };

    let close_x = modal_shell(
        ctx,
        "modal-mod-center-install",
        &title,
        820.0,
        &p,
        |ui| {
            let mut a = app_rc.borrow_mut();
            // Pre-snapshot context data before mutably borrowing install_modal
            let cur_dir_s = a.cur().install_dir.display().to_string();
            let mirror_s = a.settings.mirror_primary.clone();
            let prog_snap = a.mod_center.progress.clone();
            let all_scanned = a.mod_center.scanned.clone();
            let all_local_pkgs = a.mod_center.local_pkg_candidates.clone();
            let busy_now = a.mod_center.op_busy;

            let Some(m) = a.mod_center.install_modal.as_mut() else { return; };
            let active_step = match m.stage {
                ModStage::Config | ModStage::Prechecking => 0,
                ModStage::Confirm => 1,
                ModStage::Running | ModStage::Done => 2,
            };
            draw_stage_pills(ui, &["1. 参数与安装包来源", "2. 预检结果与二次确认", "3. 执行日志与结果"], active_step, &p);

            match m.stage {
                ModStage::Config => {
                    section_caption(ui, "目标安装目录（选启动器 / 运行器所在文件夹，切勿选含 .rpf 的原始游戏数据目录）", &p);
                    ui.horizontal(|ui| {
                        let avail = (ui.available_width() - 196.0).max(160.0);
                        widgets::path_input(ui, &mut m.target_input, "粘贴或选择修改器目标目录", avail, &p);
                        if widgets::secondary_button(ui, "选择目录…", &p, true).clicked() {
                            let cur = m.target_input.trim().to_string();
                            let start = if cur.is_empty() { None } else { Some(Path::new(&cur)) };
                            match crate::actions::pick_folder_dialog(start, "选择修改器安装目标目录") {
                                Ok(Some(dir)) => m.target_input = dir.display().to_string(),
                                Ok(None) => {}
                                Err(e) => dialog_err.set(Some(e)),
                            }
                        }
                        if widgets::ghost_button(ui, "当前实例目录", &p).clicked() {
                            m.target_input = cur_dir_s.clone();
                        }
                    });
                    let quick: Vec<(String, String)> = all_scanned.iter()
                        .filter(|e| e.tool == m.tool)
                        .take(6)
                        .map(|e| (e.label.clone(), e.target_root.display().to_string()))
                        .collect();
                    if !quick.is_empty() {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                            ui.label(RichText::new("快速选择:").size(11.0).color(p.t3));
                            for (lbl, full) in &quick {
                                if widgets::ghost_button(ui, lbl, &p).on_hover_text(full).clicked() {
                                    m.target_input = full.clone();
                                }
                            }
                        });
                    }
                    ui.add_space(10.0);

                    section_caption(ui, "安装包来源", &p);
                    let mut src_idx = if m.use_local_pkg { 1 } else { 0 };
                    if widgets::segmented(ui, &["自动下载官方最新包（镜像加速）".into(), "使用本地导入包（zip 或目录）".into()], &mut src_idx, &p) {
                        m.use_local_pkg = src_idx == 1;
                    }
                    ui.add_space(6.0);
                    if m.use_local_pkg {
                        let row_w = (ui.available_width() - 96.0).max(150.0);
                        ui.horizontal(|ui| {
                            widgets::path_input(ui, &mut m.local_pkg_input, "本地官方 zip 路径，或解压后的包文件夹路径", row_w, &p);
                            if widgets::secondary_button(ui, "选择目录…", &p, true).clicked() {
                                let cur = m.local_pkg_input.trim().to_string();
                                let start = if cur.is_empty() { None } else { Some(Path::new(&cur)) };
                                match crate::actions::pick_folder_dialog(start, "选择修改器官方包目录") {
                                    Ok(Some(dir)) => m.local_pkg_input = dir.display().to_string(),
                                    Ok(None) => {}
                                    Err(e) => dialog_err.set(Some(e)),
                                }
                            }
                        });
                        let cand_pkgs: Vec<String> = all_local_pkgs.iter()
                            .filter(|(t, _)| *t == m.tool)
                            .map(|(_, p)| p.display().to_string())
                            .take(6)
                            .collect();
                        if !cand_pkgs.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                                ui.label(RichText::new("本机发现的包:").size(11.0).color(p.t3));
                                for c in cand_pkgs {
                                    let nm = Path::new(&c).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or(c.clone());
                                    if widgets::ghost_button(ui, &format!("选用 {nm}"), &p).on_hover_text(&c).clicked() {
                                        m.local_pkg_input = c.clone();
                                    }
                                }
                            });
                        }
                    } else {
                        widgets::soft_banner(
                            ui,
                            "在线下载自动校验与安全缓存",
                            &format!("走镜像 {} 加速（自动回退备用镜像或直连），强制核对官方 SHA256SUMS.txt，解压校验通过后缓存到 {}。同版本再次安装直接复用缓存。", mirror_s, mod_cache_display),
                            &p, p.info, p.info_soft,
                        );
                    }
                    ui.add_space(10.0);

                    if m.tool == ModToolKind::Menyoo {
                        section_caption(ui, "运行模式（官方 -Mode 参数）", &p);
                        widgets::segmented(ui, &["Trainer 纯单机".into(), "Online Co-Op 联机".into(), "Both 两者".into()], &mut m.mode_idx, &p);
                        ui.add_space(10.0);
                        section_caption(ui, "注入方式（官方 -ProxyName 参数）", &p);
                        widgets::segmented(ui, &["mods 目录注入".into(), "dxgi.dll 代理注入（默认）".into(), "version.dll 代理注入".into()], &mut m.proxy_idx, &p);
                        let proxy_hint = match m.proxy_idx {
                            0 => "mods 注入把 MenyooDX12.dll 放到 mods 下，不占用根目录 dxgi.dll；适合根目录已有第三方 dxgi.dll（如 OptiScaler/ReShade）的场景。",
                            2 => "version.dll 代理注入：通过根目录 version.dll 代理加载 Menyoo，不占用 dxgi.dll。",
                            _ => "官方默认注入方式：通过根目录 dxgi.dll 代理加载 Menyoo；若目录已被第三方 dxgi.dll 占用，建议改用 mods 目录注入。",
                        };
                        ui.label(RichText::new(proxy_hint).size(11.0).color(p.t3));
                        if m.proxy_idx == 0 {
                            let troot = PathBuf::from(m.target_input.trim().trim_matches('"'));
                            if troot.join("mods").join("Kerosene.asi").is_file() {
                                widgets::soft_banner(ui, "已检测到此目录装有 Kerosene", "mods 注入会与 Kerosene 的 mods 目录并存，请分别留意菜单键位避免撞键（Kerosene 默认 F4、Menyoo 默认 F7）。", &p, p.info, p.info_soft);
                            }
                        }
                        ui.add_space(8.0);
                        let mut ch = m.chaos;
                        if switch_toggle(ui, &mut ch, &p, "同时安装 Chaos 混沌附加包（Online 纯联机模式会自动跳过）") {
                            m.chaos = ch;
                        }
                        let mut lz = m.lang_zh_cn;
                        if switch_toggle(ui, &mut lz, &p, "安装后自动预置简体中文菜单（menyooConfig.ini 的 language=zh-CN）") {
                            m.lang_zh_cn = lz;
                        }
                        ui.add_space(6.0);
                        ui.label(RichText::new("菜单打开键预置（写入 settings 的 open_key，选「保持默认」则不改动现有键位）：").size(11.5).color(p.sub));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                            for idx in 0..8usize {
                                let label = mod_center::open_key_label_for_idx(idx);
                                if m.open_key_idx == idx {
                                    widgets::pill(ui, label, Color32::WHITE, p.accent);
                                } else if widgets::secondary_button(ui, label, &p, !busy_now).clicked() {
                                    m.open_key_idx = idx;
                                }
                            }
                        });
                    } else {
                        section_caption(ui, "Kerosene 中文与热键说明", &p);
                        let mut kz = m.kero_lang_zh_cn;
                        if switch_toggle(ui, &mut kz, &p, "安装完成后自动写入 language=zh-CN 到 Kerosene 的 settings.ini（先备份）") {
                            m.kero_lang_zh_cn = kz;
                        }
                        ui.add_space(4.0);
                        widgets::soft_banner(
                            ui,
                            "中文与菜单键生效说明",
                            "官方包自带 locales/zh-CN.ini，语言保存在 settings.ini 的 language=zh-CN（写入前自动备份原文件），重载 Kerosene 或重启游戏后菜单变为简体中文。\n热键按官方规则使用默认键（Vodka/larp F4、darner F6、VIctory 系 F7、Nerr F5、Nerr 7 F11、MiniXS F4），可在游戏内 Settings > Hotkeys 修改。SDL3.dll 由官方脚本按官方规则自动处理。",
                            &p, p.info, p.info_soft,
                        );
                    }

                    if let Some(err) = &m.precheck_error {
                        ui.add_space(8.0);
                        widgets::soft_banner(ui, "预检未通过（未对目标目录做任何修改）", err, &p, p.danger, p.danger_soft);
                    }
                }

                ModStage::Prechecking => {
                    widgets::soft_banner(ui, "正在准备官方安装包与解析目标...", "此阶段仅下载/校验安装包到缓存并做只读路径解析，不会向目标目录写入修改器文件。预检通过后会进入确认页等你二次确认。", &p, p.info, p.info_soft);
                    ui.add_space(8.0);
                    draw_progress_value(ui, &prog_snap, &p);
                    ui.add_space(8.0);
                    draw_log_box(ui, &m.logs, &p, 300.0);
                }

                ModStage::Confirm => {
                    let pkg_verified = m.ready_pkg.as_ref().map(|p| p.sha256_verified).unwrap_or(false);
                    widgets::soft_banner(
                        ui,
                        if pkg_verified { "预检通过 · 安装包已过官方 SHA-256 校验" } else { "预检通过 · 使用本地导入包" },
                        "请核对下方目标完整路径与安装参数，勾选确认后才会真正写入目标目录。",
                        &p, p.ok, p.ok_soft,
                    );
                    ui.add_space(10.0);

                    if let Some(pkg) = &m.ready_pkg {
                        ui.label(RichText::new(format!("安装包：{}（{}）", pkg.asset_name, pkg.source_label)).size(12.0).strong().color(p.text));
                        ui.label(RichText::new(format!("包路径：{}", pkg.root.display())).size(11.5).color(p.sub));
                    }
                    ui.add_space(6.0);

                    if m.tool == ModToolKind::Kerosene {
                        if let Some(r) = &m.resolved_kero {
                            ui.label(RichText::new(format!("官方识别类型：{} · 默认菜单键 {} · 包系 {}", r.layer, r.menu_key(), if r.needs_vd_zip() { "victory-darner" } else { &r.zip_kind })).size(12.0).color(p.text));
                            ui.label(RichText::new(format!("将写入的 mods 完整路径：{}", r.mods_dir.display())).size(12.0).strong().color(p.accent));
                        }
                    } else {
                        ui.label(RichText::new(format!("目标完整路径：{}", m.target_input)).size(12.5).strong().color(p.accent));
                        let mlabel = match m.mode_idx { 1 => "Online Co-Op 联机", 2 => "Both 两者", _ => "Trainer 纯单机" };
                        let plabel = match m.proxy_idx { 1 => "dxgi.dll 代理", 2 => "version.dll 代理", _ => "mods 目录注入" };
                        ui.label(RichText::new(format!("模式：{mlabel} · 注入：{plabel} · 中文菜单：{} · 菜单键：{} · Chaos：{}",
                            if m.lang_zh_cn { "开启" } else { "不改" }, mod_center::open_key_label_for_idx(m.open_key_idx), if m.chaos { "开启" } else { "关闭" })).size(12.0).color(p.text));
                    }

                    ui.add_space(8.0);
                    ui.label(RichText::new("预检说明与规则：").size(12.0).strong().color(p.sub));
                    for n in &m.precheck_notes {
                        ui.label(RichText::new(format!("• {n}")).size(11.5).color(p.sub));
                        ui.add_space(2.0);
                    }

                    ui.add_space(8.0);
                    let backup_txt = if m.tool == ModToolKind::Kerosene {
                        "备份说明：官方脚本替换/移动的文件统一放进目标旁的 Kerosene-backup 目录（保留最近 3 份）。"
                    } else {
                        "备份说明：调用官方 install.ps1 安装（官方脚本自带备份与代理处理），CityKit 还会预备份原 menyooConfig.ini。"
                    };
                    widgets::soft_banner(ui, "安全执行约定", &format!("{backup_txt}\n执行前会检查游戏与启动器进程：若正在运行将直接阻断并提示，绝不强杀进程。"), &p, p.warn, p.warn_soft);
                    ui.add_space(8.0);
                    ui.checkbox(&mut m.ack, RichText::new("我已核对目标完整路径与参数，确认执行真实安装").size(12.5).color(p.text));
                    if let Some(e) = &m.confirm_error {
                        ui.add_space(6.0);
                        widgets::soft_banner(ui, "操作被安全规则拦截", e, &p, p.danger, p.danger_soft);
                    }
                }

                ModStage::Running => {
                    widgets::soft_banner(ui, "正在执行真实安装（后台运行）...", "官方安装器正在写入目标目录，请保持窗口开启并不要启动游戏。若需要中止可点下方「取消任务」（只会终止本工具启动的安装进程树）。", &p, p.warn, p.warn_soft);
                    ui.add_space(8.0);
                    draw_progress_value(ui, &prog_snap, &p);
                    ui.add_space(6.0);
                    draw_log_box(ui, &m.logs, &p, 320.0);
                }

                ModStage::Done => {
                    widgets::soft_banner(
                        ui,
                        if m.result_ok { "安装成功" } else { "安装未完成 / 未全部成功" },
                        &m.summary,
                        &p,
                        if m.result_ok { p.ok } else { p.danger },
                        if m.result_ok { p.ok_soft } else { p.danger_soft },
                    );
                    ui.add_space(8.0);
                    if m.tool == ModToolKind::Kerosene {
                        ui.label(RichText::new("详细说明（含官方手动收尾步骤原文提示）：").size(11.5).strong().color(p.sub));
                        egui::Frame::new().fill(p.card2).corner_radius(egui::CornerRadius::same(10)).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
                            let fw = ui.available_width().max(100.0);
                            ui.set_min_width(fw);
                            ui.set_max_width(fw);
                            ui.label(RichText::new(&m.detail_text).size(11.5).color(p.text));
                        });
                        ui.add_space(6.0);
                    }
                    if let Some(b) = &m.backup_dir {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("相关备份目录：{}", b.display())).size(11.5).color(p.sub));
                            if widgets::ghost_button(ui, "打开备份目录", &p).clicked() {
                                open_backup_dir.set(true);
                            }
                        });
                        ui.add_space(4.0);
                    }
                    ui.label(RichText::new("最近输出日志（完整日志可在修改器页复制）：").size(11.5).color(p.t3));
                    ui.add_space(4.0);
                    let tail: Vec<String> = m.logs.iter().rev().take(30).rev().cloned().collect();
                    draw_log_box(ui, &tail, &p, 200.0);
                }
            }
        },
        |ui| {
            // Footer right_to_left: first widget added is rightmost.
            let a = app_rc.borrow();
            let Some(m) = a.mod_center.install_modal.as_ref() else { return; };
            match m.stage {
                ModStage::Config => {
                    if widgets::primary_button(ui, "下一步：预检与确认", &p, true).clicked() {
                        do_precheck.set(true);
                    }
                    if widgets::secondary_button(ui, "取消", &p, true).clicked() {
                        close_modal.set(true);
                    }
                }
                ModStage::Prechecking => {
                    ui.label(RichText::new("预检中...").size(12.0).color(p.sub));
                    if widgets::danger_outline_button(ui, "取消预检并关闭", &p, true).clicked() {
                        do_cancel.set(true);
                        close_modal.set(true);
                    }
                }
                ModStage::Confirm => {
                    if widgets::primary_button(ui, "确认真实安装", &p, m.ack).clicked() && m.ack {
                        do_execute.set(true);
                    }
                    if widgets::secondary_button(ui, "返回修改参数", &p, true).clicked() {
                        back_to_config.set(true);
                    }
                    if widgets::ghost_button(ui, "取消", &p).clicked() {
                        close_modal.set(true);
                    }
                }
                ModStage::Running => {
                    ui.label(RichText::new("执行中，暂不可关闭弹窗").size(11.5).color(p.t3));
                    if widgets::danger_outline_button(ui, "取消任务", &p, true).clicked() {
                        do_cancel.set(true);
                    }
                }
                ModStage::Done => {
                    if widgets::primary_button(ui, "完成并关闭", &p, true).clicked() {
                        close_modal.set(true);
                    }
                    if widgets::secondary_button(ui, "复制本次日志", &p, true).clicked() {
                        copy_logs.set(true);
                    }
                    if widgets::ghost_button(ui, "打开目标目录", &p).clicked() {
                        open_target_dir.set(true);
                    }
                    if widgets::secondary_button(ui, "再安装到其它目录", &p, true).clicked() {
                        back_to_config.set(true);
                    }
                }
            }
        },
    );

    if let Some(e) = dialog_err.take() {
        app_rc.borrow_mut().toast(e, p.danger);
    }
    // Snapshot close intent inside a bounded borrow scope before any borrow_mut (P0 RefCell double-borrow fix)
    let install_close_action: Option<bool> = {
        let a = app_rc.borrow();
        a.mod_center.install_modal.as_ref().and_then(|m| {
            if m.stage != ModStage::Running && (close_x || close_modal.get()) {
                Some(m.stage == ModStage::Prechecking)
            } else {
                None
            }
        })
    };
    if let Some(is_prechecking) = install_close_action {
        if is_prechecking {
            app_rc.borrow_mut().cancel_mod_op();
        }
        app_rc.borrow_mut().mod_center.install_modal = None;
    }
    if do_precheck.get() {
        app_rc.borrow_mut().start_mod_precheck();
    }
    if back_to_config.get() {
        if let Some(m) = app_rc.borrow_mut().mod_center.install_modal.as_mut() {
            if m.stage == ModStage::Confirm || m.stage == ModStage::Done {
                m.stage = ModStage::Config;
                m.ack = false;
                m.confirm_error = None;
            }
        }
    }
    if do_execute.get() {
        app_rc.borrow_mut().start_mod_install_execute();
    }
    if do_cancel.get() {
        app_rc.borrow_mut().cancel_mod_op();
    }
    if open_target_dir.get() {
        let dir = PathBuf::from(&target_s);
        let fallback = PathBuf::from(app_rc.borrow().cur().install_dir.as_os_str());
        let open_p = if dir.is_dir() { dir } else { fallback };
        let _ = crate::actions::open_dir(&open_p);
    }
    if open_backup_dir.get() {
        let b = app_rc.borrow().mod_center.install_modal.as_ref().and_then(|m| m.backup_dir.clone());
        if let Some(bp) = b {
            let _ = crate::actions::open_dir(&bp);
        }
    }
    if copy_logs.get() {
        let logs_txt = app_rc.borrow().mod_center.install_modal.as_ref().map(|m| m.logs.join("\n")).unwrap_or_default();
        app_rc.borrow().ctx.copy_text(logs_txt);
        app_rc.borrow_mut().toast("已复制本次安装日志到剪贴板", p.info);
    }
}

fn draw_uninstall_modal(ctx: &egui::Context, app: &mut CityKitApp) {
    if app.mod_center.uninstall_modal.is_none() {
        return;
    }
    let p = app.pal();
    let app_rc = std::cell::RefCell::new(app);
    let do_exec = std::cell::Cell::new(false);
    let do_cancel = std::cell::Cell::new(false);
    let close_modal = std::cell::Cell::new(false);
    let do_add_target = std::cell::Cell::new(false);
    let do_rebuild_kero = std::cell::Cell::new(false);
    let open_backup = std::cell::Cell::new(false);
    let copy_logs = std::cell::Cell::new(false);
    let dialog_err: std::cell::Cell<Option<String>> = std::cell::Cell::new(None);

    let title = {
        let a = app_rc.borrow();
        let u = a.mod_center.uninstall_modal.as_ref().unwrap();
        format!("卸载 {}（真实执行 · 二次确认）", u.tool.title())
    };

    let close_x = modal_shell(
        ctx,
        "modal-mod-center-uninstall",
        &title,
        820.0,
        &p,
        |ui| {
            let mut a = app_rc.borrow_mut();
            let prog_snap = a.mod_center.progress.clone();
            let Some(u) = a.mod_center.uninstall_modal.as_mut() else { return; };

            if !u.running && !u.done {
                let mut ack_dirty = false;
                widgets::soft_banner(
                    ui,
                    "真实卸载：先自动备份，再执行移除",
                    if u.tool == ModToolKind::Menyoo {
                        "调用官方 install.ps1 -Uninstall 卸载所选目录。CityKit 只对仍检测到官方安装标记的目录执行，并在运行前额外备份配置与脚本；卸载后会保留 runner 自身文件、空 mods 目录与官方 Menyoo-Backup-* 备份（可稍后手动清理）。防火墙规则未提权不自动删除。"
                    } else {
                        "官方 Kerosene 无卸载批处理参数，CityKit 按官方 INSTALL.txt 卸载清单把 Kerosene 核心文件与确认归属的加载器【移入备份目录】而非硬删（Kerosene 目录内的设置/截图/音乐随目录完整保留在备份中、可取回），绝不触碰其它 MOD。SDL3.dll 默认保留以免影响手柄。"
                    },
                    &p, p.warn, p.warn_soft,
                );
                ui.add_space(10.0);

                if u.tool == ModToolKind::Menyoo {
                    section_caption(ui, "勾选要卸载的 Menyoo 目录（可多选）", &p);
                    if u.selected.is_empty() {
                        ui.label(RichText::new("列表暂无目录：可在下方手动输入目录导入，或先关闭弹窗在修改器页点「重新扫描本机」。").size(11.5).color(p.t3));
                    }
                    for item in u.selected.iter_mut() {
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut item.1, "").changed() {
                                ack_dirty = true;
                            }
                            ui.vertical(|ui| {
                                ui.label(RichText::new(item.2.clone()).size(11.5).color(p.text));
                                ui.label(RichText::new(item.0.display().to_string()).size(11.5).color(p.accent));
                            });
                        });
                        ui.add_space(3.0);
                    }
                    ui.horizontal(|ui| {
                        let w = (ui.available_width() - 196.0).max(150.0);
                        widgets::path_input(ui, &mut u.add_target_input, "粘贴或选择要卸载的 Menyoo 目标目录", w, &p);
                        if widgets::secondary_button(ui, "选择目录…", &p, true).clicked() {
                            let cur = u.add_target_input.trim().to_string();
                            let start = if cur.is_empty() { None } else { Some(Path::new(&cur)) };
                            match crate::actions::pick_folder_dialog(start, "选择要卸载的 Menyoo 目录") {
                                Ok(Some(dir)) => u.add_target_input = dir.display().to_string(),
                                Ok(None) => {}
                                Err(e) => dialog_err.set(Some(e)),
                            }
                        }
                        if widgets::secondary_button(ui, "添加目录", &p, true).clicked() {
                            do_add_target.set(true);
                        }
                    });
                    ui.add_space(10.0);

                    section_caption(ui, "官方卸载脚本来源", &p);
                    let mut src_idx = if u.use_local_pkg { 1 } else { 0 };
                    if widgets::segmented(ui, &["自动获取官方最新包（仅提取脚本执行卸载）".into(), "使用本地安装包（推荐，秒执行）".into()], &mut src_idx, &p) {
                        u.use_local_pkg = src_idx == 1;
                        ack_dirty = true;
                    }
                    ui.add_space(4.0);
                    if u.use_local_pkg {
                        let w = (ui.available_width() - 96.0).max(150.0);
                        ui.horizontal(|ui| {
                            if widgets::path_input(ui, &mut u.local_pkg_input, "本地 Menyoo 官方包目录（例如官方解压目录）或 zip 路径", w, &p).changed() {
                                ack_dirty = true;
                            }
                            if widgets::secondary_button(ui, "选择目录…", &p, true).clicked() {
                                let cur = u.local_pkg_input.trim().to_string();
                                let start = if cur.is_empty() { None } else { Some(Path::new(&cur)) };
                                match crate::actions::pick_folder_dialog(start, "选择 Menyoo 官方包目录") {
                                    Ok(Some(dir)) => {
                                        u.local_pkg_input = dir.display().to_string();
                                        ack_dirty = true;
                                    }
                                    Ok(None) => {}
                                    Err(e) => dialog_err.set(Some(e)),
                                }
                            }
                        });
                    } else {
                        ui.label(RichText::new("将优先使用已缓存的官方包；未缓存则从镜像下载官方 zip 并通过 SHA256SUMS 校验后再调用其中的 scripts/install.ps1 -Uninstall。").size(11.0).color(p.t3));
                    }
                } else {
                    section_caption(ui, "要卸载的 Kerosene mods 目录", &p);
                    ui.horizontal(|ui| {
                        let w = (ui.available_width() - 200.0).max(150.0);
                        if widgets::path_input(ui, &mut u.kero_path_input, "粘贴或选择 Kerosene mods 目录", w, &p).changed() {
                            ack_dirty = true;
                            u.force_unknown_loader = false;
                        }
                        if widgets::secondary_button(ui, "选择目录…", &p, true).clicked() {
                            let cur = u.kero_path_input.trim().to_string();
                            let start = if cur.is_empty() { None } else { Some(Path::new(&cur)) };
                            match crate::actions::pick_folder_dialog(start, "选择 Kerosene mods 目录") {
                                Ok(Some(dir)) => {
                                    u.kero_path_input = dir.display().to_string();
                                    ack_dirty = true;
                                    u.force_unknown_loader = false;
                                }
                                Ok(None) => {}
                                Err(e) => dialog_err.set(Some(e)),
                            }
                        }
                        if widgets::secondary_button(ui, "更新预览", &p, true).clicked() {
                            do_rebuild_kero.set(true);
                        }
                    });
                    ui.add_space(4.0);
                    if mod_center::kero_uninstall_input_dirty(u) {
                        ui.label(RichText::new("目录已修改但未更新预览：请先点击「更新预览」核对新目录方案，确认卸载暂不可用。").size(11.5).strong().color(p.warn));
                        ui.add_space(4.0);
                    }
                    ui.add_space(2.0);

                    if let Some(pl) = &u.plan {
                        ui.label(RichText::new("将移入备份的项目（仅实际存在的项会执行移动）：").size(12.0).strong().color(p.text));
                        let existing_n = pl.remove.iter().filter(|it| it.exists).count();
                        if existing_n == 0 {
                            ui.label(RichText::new("该目录下未检测到 Kerosene.asi / ViceHook.dll / Kerosene 目录。").size(11.5).color(p.t3));
                        }
                        for it in pl.remove.iter().filter(|it| it.exists) {
                            ui.label(RichText::new(format!("• {}：{}", it.label, it.path.display())).size(11.5).color(p.text));
                            ui.add_space(2.0);
                        }

                        if !pl.unverified_loaders.is_empty() {
                            ui.add_space(8.0);
                            widgets::soft_banner(
                                ui,
                                "检测到未确认归属的 xinput1_4.dll（默认保留不动）",
                                &pl.unverified_loaders.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"),
                                &p, p.warn, p.warn_soft,
                            );
                            ui.add_space(4.0);
                            if ui.checkbox(&mut u.force_unknown_loader, RichText::new("确认这些加载器属于 Kerosene，一并移入备份目录（不勾选则默认保护不删）").size(11.5).color(p.text)).changed() {
                                ack_dirty = true;
                            }
                        }

                        ui.add_space(8.0);
                        if !pl.preserved_items.is_empty() {
                            ui.label(RichText::new(format!("将保留不动的 mods 内容（共 {} 项）：{} {}", pl.preserved_items.len(), pl.preserved_items.iter().take(8).cloned().collect::<Vec<_>>().join(", "), if pl.preserved_items.len() > 8 { "等" } else { "" })).size(11.5).color(p.ok));
                        }
                        for n in &pl.notes {
                            ui.label(RichText::new(format!("• {n}")).size(11.0).color(p.t3));
                            ui.add_space(1.5);
                        }
                    }
                }

                ui.add_space(10.0);
                if ack_dirty {
                    u.ack = false;
                }
                ui.checkbox(&mut u.ack, RichText::new("我已逐项核对上述卸载路径，确认执行真实卸载（会先备份并检测运行进程）").size(12.5).strong().color(p.text));
                if let Some(err) = &u.error {
                    ui.add_space(8.0);
                    widgets::soft_banner(ui, "无法开始卸载 / 卸载受阻", err, &p, p.danger, p.danger_soft);
                }
            } else if u.running {
                widgets::soft_banner(ui, "正在执行真实卸载...", "官方脚本正在处理文件（如提示下载安装包阶段请先等待包就绪），可点下方取消中止后续步骤。", &p, p.warn, p.warn_soft);
                ui.add_space(8.0);
                draw_progress_value(ui, &prog_snap, &p);
                ui.add_space(6.0);
                draw_log_box(ui, &u.logs, &p, 320.0);
            } else {
                widgets::soft_banner(
                    ui,
                    if u.result_ok { "卸载完成" } else { "卸载未完成" },
                    &u.summary,
                    &p,
                    if u.result_ok { p.ok } else { p.danger },
                    if u.result_ok { p.ok_soft } else { p.danger_soft },
                );
                ui.add_space(8.0);
                if let Some(b) = &u.backup_dir {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("备份目录：{}", b.display())).size(11.5).color(p.text));
                        if widgets::ghost_button(ui, "打开备份目录", &p).clicked() {
                            open_backup.set(true);
                        }
                    });
                    ui.add_space(6.0);
                }
                ui.label(RichText::new("执行日志：").size(11.5).color(p.t3));
                ui.add_space(4.0);
                draw_log_box(ui, &u.logs, &p, 240.0);
            }
        },
        |ui| {
            let a = app_rc.borrow();
            let Some(u) = a.mod_center.uninstall_modal.as_ref() else { return; };
            let kero_dirty = mod_center::kero_uninstall_input_dirty(u);
            if !u.running && !u.done {
                if widgets::danger_outline_button(ui, "确认卸载（真实执行）", &p, u.ack && !kero_dirty).clicked() && u.ack && !kero_dirty {
                    do_exec.set(true);
                }
                if widgets::secondary_button(ui, "取消", &p, true).clicked() {
                    close_modal.set(true);
                }
            } else if u.running {
                if widgets::danger_outline_button(ui, "取消卸载任务", &p, true).clicked() {
                    do_cancel.set(true);
                }
            } else {
                if widgets::primary_button(ui, "完成并关闭", &p, true).clicked() {
                    close_modal.set(true);
                }
                if widgets::secondary_button(ui, "复制卸载日志", &p, true).clicked() {
                    copy_logs.set(true);
                }
            }
        },
    );

    if let Some(e) = dialog_err.take() {
        app_rc.borrow_mut().toast(e, p.danger);
    }
    let uninstall_close = {
        let a = app_rc.borrow();
        a.mod_center.uninstall_modal.as_ref().map(|u| !u.running && (close_x || close_modal.get())).unwrap_or(false)
    };
    if uninstall_close {
        app_rc.borrow_mut().mod_center.uninstall_modal = None;
    }

    if do_add_target.get() {
        if let Some(u) = app_rc.borrow_mut().mod_center.uninstall_modal.as_mut() {
            let s = u.add_target_input.trim().trim_matches('"').trim().to_string();
            let pb = PathBuf::from(&s);
            if !s.is_empty() && pb.is_dir() {
                if !u.selected.iter().any(|(x, _, _)| x.to_string_lossy().eq_ignore_ascii_case(&s)) {
                    let info = ck_menyoo::inspect_dir(&pb)
                        .and_then(|m| m.installed.map(|inst| format!("手动导入 · 版本 {} · {}", inst.version, inst.proxy_rel)))
                        .unwrap_or_else(|| "手动导入（未检测到安装标记，执行时会自动跳过）".into());
                    u.selected.push((pb, false, info));
                }
                u.add_target_input.clear();
                u.ack = false;
                u.error = None;
            } else {
                u.error = Some(format!("添加失败：目录不存在 {s}"));
            }
        }
    }

    if do_rebuild_kero.get() {
        if let Some(u) = app_rc.borrow_mut().mod_center.uninstall_modal.as_mut() {
            let raw = u.kero_path_input.trim().trim_matches('"').trim();
            if !raw.is_empty() {
                let pb = PathBuf::from(raw);
                let mods = if pb.file_name().map(|s| s.to_string_lossy().eq_ignore_ascii_case("mods")).unwrap_or(false) { pb } else { pb.join("mods") };
                let pass_root = mods.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| mods.clone());
                u.kero_target_mods = mods.clone();
                u.kero_pass_arg = pass_root.clone();
                u.plan = Some(kerosene_official::build_kerosene_real_uninstall_plan(&mods, Some(&pass_root), &u.kero_layer, u.kero_pkg_root.as_deref()));
                u.force_unknown_loader = false;
                u.ack = false;
                u.error = None;
            }
        }
    }

    if do_exec.get() {
        app_rc.borrow_mut().start_mod_uninstall_execute();
    }
    if do_cancel.get() {
        app_rc.borrow_mut().cancel_mod_op();
    }
    if open_backup.get() {
        let b = app_rc.borrow().mod_center.uninstall_modal.as_ref().and_then(|u| u.backup_dir.clone());
        if let Some(bp) = b {
            let _ = crate::actions::open_dir(&bp);
        }
    }
    if copy_logs.get() {
        let txt = app_rc.borrow().mod_center.uninstall_modal.as_ref().map(|u| u.logs.join("\n")).unwrap_or_default();
        app_rc.borrow().ctx.copy_text(txt);
        app_rc.borrow_mut().toast("已复制卸载日志到剪贴板", p.info);
    }
}
