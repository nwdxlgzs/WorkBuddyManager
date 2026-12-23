// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! Offline software notices, also available before the store is opened.
use super::*;
use cpui::Key;

pub(super) const NOTICES: &str = include_str!("../../THIRD_PARTY_NOTICES.txt");

#[derive(Default)]
pub(super) struct Viewer {
    copied: bool,
    third_party: bool,
    page: usize,
}

impl Viewer {
    /// Returns true when the user requests the previous screen.
    pub(super) fn show(&mut self, ui: &mut Ui) -> bool {
        let mut back = ui.key_pressed(Key::Escape);
        let mut reset = false;
        let pad = if ui.window_size().0 < 1100. { 24 } else { 38 };
        ui.column().fill().children(|ui| {
            ui.row()
                .w_fill()
                .h(66)
                .px(pad)
                .gap(12)
                .items_center()
                .children(|ui| {
                    glyph(ui, I::ShieldCheck, 24, TEAL);
                    ui.title("关于与许可")
                        .text_size(21)
                        .font_bold()
                        .text_color(c(INK));
                    chip(ui, env!("CARGO_PKG_LICENSE"), TEAL, MINT);
                    ui.spacer();
                    if ui
                        .button(if self.third_party {
                            "返回 AGPL"
                        } else {
                            "第三方声明"
                        })
                        .outline()
                        .clicked()
                    {
                        self.third_party = !self.third_party;
                        self.copied = false;
                        self.page = 0;
                        reset = true;
                    }
                    if ui
                        .button(if self.copied {
                            "已复制全文"
                        } else if self.third_party {
                            "复制声明全文"
                        } else {
                            "复制许可证全文"
                        })
                        .outline()
                        .clicked()
                    {
                        ui.copy_text(if self.third_party {
                            NOTICES
                        } else {
                            crate::LICENSE
                        });
                        self.copied = true;
                    }
                    back |= ui.button("返回").primary().clicked();
                });
            line(ui);
            ui.column()
                .w_fill()
                .px(pad)
                .py(15)
                .gap(5)
                .bg(c(FOCUS))
                .children(|ui| {
                    ui.text(concat!(
                        "WorkBuddy 任务管理器  ",
                        env!("CARGO_PKG_VERSION"),
                        "     © 2026 ",
                        env!("CARGO_PKG_AUTHORS")
                    ))
                    .font_bold()
                    .text_size(19)
                    .text_color(c(0x075c55))
                    .w_fill()
                    .selectable();
                    ui.text("可按 GNU AGPL 第 3 版修改和再分发。软件按现状提供，不附担保。")
                        .text_size(15)
                        .text_color(c(INK))
                        .w_fill();
                });
            let mut content = crate::LICENSE;
            if self.third_party {
                // Render only the current page. Copy always includes the entire notice.
                let pages = notice_pages();
                ui.row()
                    .w_fill()
                    .h(44)
                    .px(pad)
                    .gap(10)
                    .items_center()
                    .children(|ui| {
                        ui.text("第三方组件及字体声明")
                            .font_semibold()
                            .text_color(c(TEAL));
                        ui.spacer();
                        if ui
                            .button("上一页")
                            .small()
                            .outline()
                            .disabled(self.page == 0)
                            .clicked()
                        {
                            self.page -= 1;
                            reset = true;
                        }
                        ui.text(format!("{} / {}", self.page + 1, pages.len()));
                        if ui
                            .button("下一页")
                            .small()
                            .outline()
                            .disabled(self.page + 1 == pages.len())
                            .clicked()
                        {
                            self.page += 1;
                            reset = true;
                        }
                    });
                content = pages[self.page];
            }
            let (_, area) = ui
                .scroll()
                .fill()
                .scrollbar_gutter()
                .px(pad)
                .py(18)
                .gap(11)
                .children_with_response(|ui| {
                    for paragraph in content.trim().split("\n\n") {
                        let text = paragraph.trim();
                        let heading = text.starts_with(|ch: char| ch.is_ascii_digit())
                            || text.starts_with("GNU AFFERO")
                            || matches!(
                                text,
                                "Preamble"
                                    | "TERMS AND CONDITIONS"
                                    | "END OF TERMS AND CONDITIONS"
                                    | "How to Apply These Terms to Your New Programs"
                            );
                        if heading {
                            ui.heading(text)
                                .text_color(c(TEAL))
                                .text_size(17)
                                .w_fill()
                                .selectable();
                        } else {
                            ui.text(text)
                                .text_size(15)
                                .text_color(c(INK))
                                .w_fill()
                                .selectable();
                        }
                    }
                });
            let offset = ui.scroll_offset(&area);
            if reset || ui.key_pressed(Key::Home) {
                ui.set_scroll_offset(&area, 0.);
            } else if ui.key_pressed(Key::End) {
                ui.scroll_to_end(&area);
            } else if ui.key_pressed(Key::PageDown) {
                ui.set_scroll_offset(&area, offset + area.rect().h * 0.85);
            } else if ui.key_pressed(Key::PageUp) {
                ui.set_scroll_offset(&area, (offset - area.rect().h * 0.85).max(0.));
            }
        });
        if back || reset {
            ui.request_repaint();
        }
        back
    }
}

fn notice_pages() -> &'static [&'static str] {
    static PAGES: std::sync::OnceLock<Vec<&str>> = std::sync::OnceLock::new();
    PAGES.get_or_init(|| {
        let mut pages = Vec::new();
        let mut start = 0;
        let mut end = 0;
        for line in NOTICES.split_inclusive('\n') {
            end += line.len();
            if end - start >= 16 * 1024 {
                pages.push(&NOTICES[start..end]);
                start = end;
            }
        }
        if start < end {
            pages.push(&NOTICES[start..]);
        }
        pages
    })
}

#[test]
fn attribution_pages_preserve_all_original_credits() {
    assert!(notice_pages().len() > 1);
    assert_eq!(notice_pages().concat(), NOTICES);
    assert!(NOTICES.contains("WenQuanYi") && NOTICES.contains("cpui v"));
}
