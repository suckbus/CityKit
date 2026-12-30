use crate::theme::Palette;
use crate::widgets;
use eframe::egui;
use egui::{RichText, Ui};

pub(crate) struct NoteItem {
    pub lead: &'static str,
    pub body: &'static str,
}

pub(crate) struct NoteGroup {
    pub heading: &'static str,
    pub items: &'static [NoteItem],
}

pub(crate) const NOTE_VERSION: &str = "v1.0.0";
pub(crate) const NOTE_DATE: &str = "2026-12-30";
pub(crate) const NOTE_HEADLINE: &str = "首个正式版：多启动器运行库加速、便携共存隔离与实用工具集";

pub(crate) const GROUPS: &[NoteGroup] = &[
    NoteGroup {
        heading: "运行库镜像加速与清单管理",
        items: &[
            NoteItem { lead: "三套独立运行库清单：", body: "VODKA（10 包，MFG 1.7.3）、Vodka Continued（12 包，专属 MFG 1.8.1）、Tequila（15 包，MFG 1.8.2，基准 v1.0.0）各自哈希锁定、独立检测与安装，互不混用。" },
            NoteItem { lead: "官方落盘根目录：", body: "运行库按生效配置 paths.larpExe 所在目录解析（与官方 runtime_dir 规则一致）；开启便携或共存隔离分离核心路径后，不同启动器使用各自目录，共用目录时显示覆盖冲突提醒。" },
            NoteItem { lead: "镜像加速与安全安装：", body: "GitHub 源按主镜像、备用镜像、直连自动回退，NuGet 与非 GitHub 源直连；支持 zip 与纯 Rust 7z 流式解压，整包 pin 与成员 SHA-256 双重校验，临时文件原子替换。" },
            NoteItem { lead: "大包缓存与缺失组件修复：", body: "共用大包校验后保留本地缓存复用；「修复缺失/损坏」针对推荐异常项与已部分安装的损坏包执行，可选大包支持单包选择与本地缓存复用。" },
        ],
    },
    NoteGroup {
        heading: "启动器配置与共存隔离",
        items: &[
            NoteItem { lead: "官方便携机制开关：", body: "支持 VODKA、Vodka Continued、Tequila 官方根目录便携开关；Vodka Continued「开启隔离」底层开启其官方便携模式，并额外把核心 larpExe 指向本目录 vodka-continued.exe、数据与缓存目录独立。" },
            NoteItem { lead: "自动备份与回滚：", body: "便携隔离改动前自动备份到备份目录下的 Isolation 子目录（默认位于 CityKitData\\backups\\Isolation）；关闭便携会把便携标记与本地配置移入备份目录，多文件移出中途失败自动回滚。" },
        ],
    },
    NoteGroup {
        heading: "更新汉化提示与修改器工具",
        items: &[
            NoteItem { lead: "更新与汉化提示：", body: "启动器与汉化更新提供版本提示、官方 Release 页跳转与镜像加速链接复制；GitHub 源支持直连 API、镜像 API 与 releases.atom 回退，Gitea 源走官方接口；匹配作者名下公开汉化仓库，Tequila 识别官方内置中文。" },
            NoteItem { lead: "修改器规划与卸载工具：", body: "提供 Kerosene 中文安装规划向导（包系布局、热键冲突检测与中文菜单说明）、Menyoo 目录检测与规划导出；Kerosene 卸载提供预演清单，Menyoo 额外支持复制官方卸载命令。" },
        ],
    },
    NoteGroup {
        heading: "实例管理与界面体验",
        items: &[
            NoteItem { lead: "多实例管理：", body: "支持列表与卡片视图切换、左侧工作台上方实例下拉选择、按识别状态或手动排序、打开目录与更换识别目录，侧栏实时显示镜像线路延迟。" },
            NoteItem { lead: "三套主题配色：", body: "内置「都市」「深色」「浅色」三套主题，支持顶栏一键切换、Ctrl+T 快捷键与平滑主题过渡动画。" },
            NoteItem { lead: "Patch Notes 与错误报告：", body: "点击左上角 CityKit 图标或版本号胶囊查看当前版本功能更新说明；右下角「查看日志」旁的警示三角图标可一键复制包含错误日志与运行状态的诊断报告（自动隐藏本机用户名路径）。" },
            NoteItem { lead: "安全操作边界：", body: "卸载清理与修改器卸载界面为预演模式（导出清单报告，不直接删除文件）；运行库安装与便携隔离需确认后执行，写入前自动检测相关进程运行状态。" },
        ],
    },
];

/// Strip the Windows user folder (e.g. C:\Users\<name> and C:/Users/<name>) to %USERPROFILE%.
pub fn sanitize_user_profile(text: &str, userprofile: &str) -> String {
    let mut out = text.to_string();
    let up = userprofile.trim().trim_end_matches(['\\', '/']);
    if !up.is_empty() {
        out = out.replace(up, "%USERPROFILE%");
        out = out.replace(&up.replace('\\', "/"), "%USERPROFILE%");
    }
    out
}

fn group_title(ui: &mut Ui, text: &str, p: &Palette) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (r, _) = ui.allocate_exact_size(egui::vec2(3.0, 15.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 1.5, p.accent);
        ui.label(RichText::new(text).size(13.5).strong().color(p.text));
    });
    ui.add_space(4.0);
}

pub fn draw_patch_notes_modal(ctx: &egui::Context, app: &mut crate::app::CityKitApp) {
    if !app.patch_notes_open { return; }
    let p = app.pal();
    let mut close_btn = false;
    let mut open_release = false;

    let close = crate::views_pages::modal_shell(
        ctx,
        "modal-citykit-patch-notes",
        &format!("Patch Notes · CityKit {NOTE_VERSION}"),
        760.0,
        &p,
        |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                widgets::pill(ui, NOTE_VERSION, p.accent, p.accent_soft);
                widgets::pill(ui, NOTE_DATE, p.info, p.info_soft);
                widgets::pill(ui, "首个正式版", p.ok, p.ok_soft);
            });
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(NOTE_HEADLINE).size(12.5).strong().color(p.sub)).wrap());
            for g in GROUPS {
                group_title(ui, g.heading, &p);
                for it in g.items {
                    let mut job = egui::text::LayoutJob::default();
                    let lead_fmt = egui::TextFormat {
                        font_id: egui::FontId::proportional(12.2),
                        color: p.text,
                        extra_letter_spacing: 0.0,
                        line_height: Some(18.0),
                        ..Default::default()
                    };
                    let body_fmt = egui::TextFormat {
                        font_id: egui::FontId::proportional(12.2),
                        color: p.sub,
                        extra_letter_spacing: 0.0,
                        line_height: Some(18.0),
                        ..Default::default()
                    };
                    job.append("▪", 0.0, egui::TextFormat { color: p.accent, ..lead_fmt.clone() });
                    job.append(it.lead, 5.0, lead_fmt);
                    job.append(it.body, 4.0, body_fmt);
                    ui.label(job);
                    ui.add_space(5.0);
                }
            }
        },
        |ui| {
            if widgets::primary_button(ui, "关闭", &p, true).clicked() { close_btn = true; }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if widgets::ghost_button(ui, "在 GitHub 上查看 Release ↗", &p).clicked() { open_release = true; }
            });
        },
    );

    if open_release { crate::actions::open_url("https://github.com/suckbus/CityKit/releases"); }
    if close || close_btn {
        app.patch_notes_open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_nonempty_and_version_labelled() {
        assert_eq!(NOTE_VERSION, format!("v{}", env!("CARGO_PKG_VERSION")));
        assert!(!GROUPS.is_empty());
        for g in GROUPS { assert!(!g.items.is_empty()); }
    }

    #[test]
    fn userprofile_sanitization_handles_slashes_and_empty() {
        let s = r"目录 C:\Users\Alice\Tools 和 C:/Users/Alice/CityKit 以及无关路径 E:\Games\Vodka";
        let out = sanitize_user_profile(s, r"C:\Users\Alice\");
        assert_eq!(out, "目录 %USERPROFILE%\\Tools 和 %USERPROFILE%/CityKit 以及无关路径 E:\\Games\\Vodka");
        let untouched = sanitize_user_profile("plain path D:\\Tools", "");
        assert_eq!(untouched, "plain path D:\\Tools");
    }
}
