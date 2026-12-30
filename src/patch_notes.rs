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

pub(crate) const NOTE_VERSION: &str = "v1.1.10";
pub(crate) const NOTE_DATE: &str = "2026-12-31";
pub(crate) const NOTE_HEADLINE: &str = "运行库安装不卡顿、免重复哈希、分段并发下载与备份删除";

pub(crate) const GROUPS: &[NoteGroup] = &[
    NoteGroup {
        heading: "运行库安装体验优化",
        items: &[
            NoteItem { lead: "本地复用直接复制：", body: "本机已有可复用运行库时按目标相对路径确认后直接复制，不再逐个文件比对或回读哈希；仅 mfg/mfgunlocker.dll 因各启动器版本不同仍按清单下载，避免串用版本。" },
            NoteItem { lead: "下载安装跳过同步哈希：", body: "下载完成后直接解压或原子替换写入，不再在安装前逐个校验 SHA-256；全部运行库包安装结束后在后台统一校验并更新状态，安装任务立即完成。" },
            NoteItem { lead: "点击确认不再卡顿：", body: "运行库安装前的进程检测、本机复用文件索引扫描等准备工作移到后台线程，点击「确认下载并安装」后界面立即响应。" },
        ],
    },
    NoteGroup {
        heading: "镜像下载提速",
        items: &[
            NoteItem { lead: "大文件分段并发下载：", body: "4 MB 以上且镜像支持 Range 的文件自动拆分为 2～4 个分段并发下载，降低单连接限速影响；低速或断流仍会自动切换备用镜像并重建连接重试。" },
            NoteItem { lead: "失败后的有限重试策略：", body: "每个运行库包每条线路最多尝试 2 轮；同一线路在本批任务中连续失败 2 次后会被排到候选末尾，后续包优先使用可用线路；全部线路失败时停止切换并在错误信息中列出各线路原因；连续 2 个运行库包所有线路均失败时停止后续下载，提示检查网络或更换镜像。" },
        ],
    },
    NoteGroup {
        heading: "路径选择与输入体验",
        items: &[
            NoteItem { lead: "原生文件夹选择窗口：", body: "设置页备份目录与修改器缓存目录、启动器更换目录、首次启动扫描目录、启动器扫描根目录、修改器手动导入目录及安装/卸载目标目录等路径输入框旁新增「选择目录…」按钮，调用 Windows 原生文件夹选择窗口；仍支持手动粘贴或输入路径。" },
            NoteItem { lead: "输入框占位文字调浅：", body: "路径输入框的示例占位文字改用更淡的提示色，已输入的真实路径保持正常正文颜色。" },
            NoteItem { lead: "弹窗与对齐修整：", body: "「更换启动器安装目录」弹窗收窄并居中对齐，不再铺满全屏；路径输入框与「选择目录…」按钮统一高度并垂直对齐；顶部栏控件（含主题切换按钮）整体垂直居中，上下留白一致。" },
        ],
    },
    NoteGroup {
        heading: "便携模式",
        items: &[
            NoteItem { lead: "复制现有 data 副本：", body: "开启 VODKA / Tequila 便携模式时，可勾选把现有 data（存档与本地设置）复制到启动器目录下的 data；原 AppData 数据保持不动，缓存 cache 不复制、按需重建；目标目录已有 data 时不覆盖不合并。" },
            NoteItem { lead: "说明分层展示：", body: "便携与隔离弹窗的顶部说明精简为面向操作的一句话；版本兼容性、回滚规则、路径失效条件等长技术说明收进「查看详细说明」折叠区，默认收起，需要时可展开查看。" },
        ],
    },
    NoteGroup {
        heading: "备份管理",
        items: &[
            NoteItem { lead: "删除备份：", body: "备份列表每个条目新增「删除」按钮，点击后弹出二次确认窗口并显示完整路径与占用大小；确认后永久删除该备份，联接点与符号链接只移除链接本身不穿透目标目录。" },
            NoteItem { lead: "界面文案整理：", body: "更新与汉化页右侧卡片标题统一为「汉化补丁说明」；设置页安全规则说明同步为当前后台校验流程。" },
            NoteItem { lead: "设置页布局精简：", body: "移除外貌与存储区域中重复的便携数据目录卡片（目录打开统一使用「CityKit 软件自身更新」卡片内的「数据目录」按钮），三张主题卡片改为三列铺满展示。" },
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
                widgets::pill(ui, "功能更新", p.ok, p.ok_soft);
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
