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

pub(crate) const NOTE_VERSION: &str = "v1.1.0";
pub(crate) const NOTE_DATE: &str = "2026-12-30";
pub(crate) const NOTE_HEADLINE: &str = "修改器中心升级：Menyoo DX12 与 Kerosene 真实安装、卸载与中文配置";

pub(crate) const GROUPS: &[NoteGroup] = &[
    NoteGroup {
        heading: "Menyoo DX12 真实安装与卸载",
        items: &[
            NoteItem { lead: "扫描目录与导入路径：", body: "自动扫描已识别启动器目录的 Menyoo 安装标记、运行模式、注入位置与版本，支持手动导入任意启动器或游戏根目录；同时支持导入本地完整 zip 包或已解压的官方包目录。" },
            NoteItem { lead: "镜像加速下载与官方哈希校验：", body: "按上游官方 Release 拉取完整安装包并核对官方 SHA256SUMS.txt（清单优先直连 GitHub，镜像仅作回退），下载走配置的镜像加速与本地归档缓存复用；可在弹窗内自行勾选极速完整包（Chaos Pack）。" },
            NoteItem { lead: "沿用官方安装器与中文预置：", body: "写入流程驱动包内官方 scripts/install.ps1（隐藏窗口、不提权、不触发防火墙 UAC），优先使用包内预编译二进制；可选预置菜单简体中文（language=zh-CN）与菜单键（默认保持原键位不改动，可在安装向导中选择），写入前自动备份原配置。" },
            NoteItem { lead: "安全卸载与残留说明：", body: "卸载前检测相关进程是否运行、二次确认并把配置与脚本移入 CityKit 预备份目录；内核层二次校验官方安装标记，未安装目录一律跳过绝不调用脚本。卸载保留 runner 自身文件、空 mods 目录与官方 Menyoo-Backup-* 备份并明确告知路径，防火墙规则未提权不自动删除。" },
        ],
    },
    NoteGroup {
        heading: "Kerosene 汉化安装与可恢复卸载",
        items: &[
            NoteItem { lead: "包系识别与官方便捷参数：", body: "自动区分 Larp 系与 Victory/Darner 系官方压缩包，按官方 install.bat 包系映射核对目标目录；支持手动导入包目录或本地 zip，解压目录会逐项核对关键文件缓存哈希。" },
            NoteItem { lead: "汉化安装向导与语言自动写入：", body: "中文界面驱动官方 install.bat /y /nopause（自动处理包系、多层目录布局、重复副本迁移与 SDL3），安装后按官方规则逐字节比对 Kerosene.asi 确认落盘，并自动写入 settings.ini 的 language=zh-CN 开启中文菜单（原 ini 自动备份）。" },
            NoteItem { lead: "加载器保护与可恢复卸载：", body: "官方无卸载参数，CityKit 按官方卸载清单将 Kerosene 文件（含其目录内设置/截图/音乐）与确认归属的加载器移入 CityKitData\\backups 下的时间戳目录而非硬删，不触碰其它 MOD；无法确认归属的 xinput 加载器列入待确认列表由你勾选。目标目录为联接时拒绝穿透执行。" },
            NoteItem { lead: "更新只提示到官网：", body: "Menyoo DX12（稳定版）与 Kerosene（含预发布通道）自动查询上游最新 Release，与已安装版本对比给出提示，一键打开官方 Release 页面，不自动覆盖更新。" },
        ],
    },
    NoteGroup {
        heading: "运行库镜像与共存隔离",
        items: &[
            NoteItem { lead: "三套独立运行库清单：", body: "VODKA（10 包，MFG 1.7.3）、Vodka Continued（12 包，专属 MFG 1.8.1）、Tequila（15 包，MFG 1.8.2）各自哈希锁定、独立检测与安装；支持大包缓存复用与缺失损坏修复。" },
            NoteItem { lead: "官方便携与共存隔离：", body: "支持 VODKA、Vodka Continued、Tequila 官方便携开关及 Vodka Continued 隔离模式；改动前自动备份配置到 CityKitData\\backups\\Isolation，失败自动回滚。" },
        ],
    },
    NoteGroup {
        heading: "使用边界与操作说明",
        items: &[
            NoteItem { lead: "更新与汉化只提示：", body: "启动器与汉化更新只提供版本提示、官方 Release 页跳转与镜像链接复制，不自动下载替换；启动器卸载清理界面保持预演清单导出模式，修改器安装与卸载在修改器页独立确认执行。" },
            NoteItem { lead: "进程检测与不提权原则：", body: "安装与卸载前若检测到目标启动器或相关运行进程，会阻断并提示先手动退出；全程不申请管理员权限、不强杀任何进程，第三方修改器压缩包与脚本运行时才从上游或本地导入获取，不随本软件打包分发。" },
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
