// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! Read-only conversation viewer. The originating form stays alive underneath it.
mod history_view;
use super::*;
use crate::exchange::{Chat, Message, Role};
use history_view::HistoryView;
use std::{fmt::Write, ops::Range};

pub(super) fn button(ui: &mut Ui, available: bool, compact: bool) -> bool {
    let b = ui.button("预览").small().ghost().disabled(!available);
    let b = if compact {
        b.w(46)
    } else {
        b.icon(I::Eye).w(68)
    };
    b.tooltip(if available {
        "只读查看会话内容"
    } else {
        "没有可读取的本地会话文件"
    })
    .clicked()
}

pub(super) enum Origin {
    Main(String),
    Port(usize),
    Review,
}
impl Desk {
    pub(super) fn preview_position(&mut self, ui: &mut Ui, list: &cpui::Response) {
        if self.reader.is_some() || self.job.is_some() {
            self.return_offset = Some(ui.scroll_offset(list));
        } else if let Some(offset) = self.return_offset.take() {
            ui.set_scroll_offset(list, offset);
        }
    }
    pub(super) fn read_local(&mut self, task: Task, origin: Origin) {
        let source = self.caption(&task.user);
        self.start(true, move |store, _| {
            let (chat, activity) = store.preview_chat(&task)?;
            let mut reader = Reader::new(chat, origin, source, task.status());
            reader.history.activity = activity;
            Ok(Outcome::Conversation(Box::new(reader)))
        });
        self.progress = "正在读取会话…".into();
    }
    pub(super) fn read_package(&mut self, chat: &Chat, origin: Origin) {
        self.reader = Some(Box::new(Reader::new(
            chat.clone(),
            origin,
            "WBE 对话包".into(),
            if chat.completed {
                "已完成"
            } else {
                "未完成"
            },
        )));
    }
}

// Bound work per frame, including a transcript consisting of one enormous reply.
// All ranges index the original text so selection and copying never lose a byte.
struct Part {
    index: usize,
    span: Range<usize>,
}
fn pages(chat: &Chat) -> Vec<Vec<Part>> {
    let mut pages = vec![Vec::new()];
    let mut size = 0;
    for (index, m) in chat.messages.iter().enumerate() {
        let mut start = 0;
        while start < m.text.len() {
            let mut end = (start + 12288).min(m.text.len());
            if end < m.text.len() {
                while !m.text.is_char_boundary(end) {
                    end -= 1;
                }
                if let Some(n) = m.text[start..end].rfind('\n').filter(|&n| n >= 6144) {
                    end = start + n + 1;
                }
            }
            if pages.last().unwrap().len() >= 20 || size + end - start > 24576 {
                pages.push(Vec::new());
                size = 0;
            }
            pages.last_mut().unwrap().push(Part {
                index,
                span: start..end,
            });
            size += end - start;
            start = end;
        }
    }
    pages
}
fn role(r: Role) -> &'static str {
    if r == Role::User {
        "用户"
    } else {
        "WorkBuddy 助手"
    }
}
fn transcript(chat: &Chat) -> String {
    let mut out = chat.title.clone();
    for m in &chat.messages {
        write!(
            out,
            "\n\n{}  {}\n{}",
            role(m.role),
            date(m.at, "%Y-%m-%d %H:%M:%S"),
            m.text
        )
        .unwrap();
    }
    out
}

pub(super) struct Reader {
    chat: Chat,
    history: HistoryView,
    source: String,
    status: String,
    origin: Origin,
    pages: Vec<Vec<Part>>,
    page: usize,
    active: usize,
    jump: Option<usize>,
    end: bool,
    query: String,
    pattern: Option<regex::Regex>,
    // One entry per message, with the first matching byte for the excerpt and jump.
    results: Vec<(usize, usize)>,
    copied: Option<(&'static str, Instant)>,
}
impl Reader {
    pub(super) fn new(chat: Chat, origin: Origin, source: String, status: &str) -> Self {
        let results = (0..chat.messages.len()).map(|i| (i, 0)).collect();
        Self {
            pages: pages(&chat),
            history: HistoryView::default(),
            chat,
            origin,
            source,
            status: status.into(),
            page: 0,
            active: 0,
            jump: None,
            end: false,
            query: String::new(),
            pattern: None,
            results,
            copied: None,
        }
    }
    fn select_result(&mut self, row: usize) {
        let (msg, byte) = self.results[row];
        let page = self.pages.partition_point(|p| {
            p.last().is_some_and(|part| {
                part.index < msg || (part.index == msg && part.span.end <= byte)
            })
        });
        if let Some(parts) = self.pages.get(page) {
            self.page = page;
            self.active = msg;
            self.jump = parts
                .iter()
                .position(|p| p.index == msg && p.span.contains(&byte));
            self.end = false;
        }
    }
    fn search(&mut self) {
        let key = self.query.trim();
        if key.is_empty() {
            self.pattern = None;
            self.results = (0..self.chat.messages.len()).map(|i| (i, 0)).collect();
            return;
        }
        self.pattern = regex::RegexBuilder::new(&regex::escape(key))
            .case_insensitive(true)
            .build()
            .ok();
        self.results = self
            .chat
            .messages
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                let at = match &self.pattern {
                    Some(re) => re.find(&m.text)?.start(),
                    None => m.text.find(key)?,
                };
                Some((i, at))
            })
            .collect();
        if !self.results.is_empty() {
            self.select_result(0);
        }
    }
    fn go(&mut self, page: usize, end: bool) {
        self.page = page;
        let parts = &self.pages[page];
        if let Some(part) = if end { parts.last() } else { parts.first() } {
            self.active = part.index;
        }
        self.end = end;
        self.jump = (!end).then_some(0);
    }
    fn header(&mut self, d: &mut Desk, ui: &mut Ui) -> bool {
        let mut keep = !ui.key_pressed(cpui::Key::Escape);
        ui.row()
            .h(74)
            .w_fill()
            .items_center()
            .px(21)
            .gap(14)
            .children(|ui| {
                if ui
                    .button("返回")
                    .icon(I::ArrowLeft)
                    .ghost()
                    .tooltip("返回原页面  Esc")
                    .clicked()
                {
                    keep = false;
                }
                ui.column().w(1).h(34).bg(c(LINE)).children(|_| {});
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(&self.chat.title)
                        .font_bold()
                        .text_size(19)
                        .w_fill()
                        .truncate()
                        .tooltip(&self.chat.title);
                    ui.row().w_fill().gap(7).items_center().children(|ui| {
                        glyph(ui, I::Folder, 14, MUTED);
                        ui.text(&self.chat.cwd)
                            .text_size(12)
                            .w_fill()
                            .text_color(c(MUTED))
                            .truncate()
                            .tooltip(&self.chat.cwd)
                            .selectable();
                    });
                });
                if ui
                    .button("复制全文")
                    .outline()
                    .icon(I::Copy)
                    .tooltip("仅复制会话的文字和代码")
                    .disabled(self.chat.messages.is_empty())
                    .clicked()
                {
                    ui.copy_text(transcript(&self.chat));
                    self.copied = Some(("已复制会话全文", Instant::now()));
                }
                let selected = match &self.origin {
                    Origin::Main(id) => Some(d.selection.contains(id)),
                    Origin::Port(i) => d.port.as_ref().map(|p| p.chosen.contains(i)),
                    Origin::Review => None,
                };
                if selected == Some(true) {
                    chip(ui, "已勾选", TEAL, MINT);
                } else if selected == Some(false)
                    && ui.button("勾选并返回").primary().icon(I::Check).clicked()
                {
                    match &self.origin {
                        Origin::Main(id) => d.select(id, true),
                        Origin::Port(i) => {
                            if let Some(p) = d.port.as_mut() {
                                p.chosen.insert(*i);
                            }
                        }
                        Origin::Review => {}
                    }
                    keep = false;
                }
            });
        line(ui);
        keep
    }
    fn index(&mut self, ui: &mut Ui) {
        let width = if ui.window_size().0 < 1100. { 252 } else { 292 };
        ui.column().w(width).h_fill().bg(c(PAPER)).children(|ui| {
            ui.column().w_fill().p(17).gap(12).children(|ui| {
                ui.row().w_fill().items_center().gap(7).children(|ui| {
                    glyph(ui, I::MessageSquare, 17, TEAL);
                    ui.text("会话预览").font_bold().text_size(17);
                    ui.spacer();
                    chip(ui, "只读", TEAL, MINT);
                });
                ui.text(&self.source)
                    .w_fill()
                    .truncate()
                    .font_medium()
                    .text_size(13)
                    .text_color(c(MUTED))
                    .tooltip(&self.source);
                ui.row().w_fill().gap(4).items_center().children(|ui| {
                    let changed = ui
                        .text_input(&mut self.query)
                        .icon(I::Search)
                        .placeholder("搜索消息或代码")
                        .w_fill()
                        .changed();
                    let clear = !self.query.is_empty()
                        && ui
                            .button("清空搜索")
                            .icon(I::Close)
                            .icon_only()
                            .small()
                            .ghost()
                            .clicked();
                    if clear {
                        self.query.clear();
                    }
                    if changed || clear {
                        self.search();
                    }
                });
                ui.row().w_fill().items_center().children(|ui| {
                    ui.text(if self.query.trim().is_empty() {
                        "消息目录"
                    } else {
                        "匹配的消息"
                    })
                    .text_size(13)
                    .font_semibold();
                    ui.spacer();
                    ui.text(format!("{} 条", self.results.len()))
                        .text_size(12)
                        .text_color(c(MUTED));
                });
            });
            line(ui);
            if self.results.is_empty() {
                ui.column().fill().pt(26).items_center().children(|ui| {
                    ui.text(if self.chat.messages.is_empty() {
                        "没有文字消息"
                    } else {
                        "未找到匹配消息"
                    })
                    .text_color(c(MUTED))
                    .text_size(13);
                });
                return;
            }
            let mut pick = None;
            ui.key(("reader-index", self.query.clone()), |ui| {
                let list = ui
                    .list(self.results.len())
                    .row_height(68)
                    .scrollbar_gutter()
                    .fill()
                    .show(|ui, row| {
                        let (idx, byte) = self.results[row];
                        let m = &self.chat.messages[idx];
                        let selected = self.active == idx;
                        let excerpt: String = m.text[byte..]
                            .chars()
                            .take(85)
                            .map(|ch| if ch.is_whitespace() { ' ' } else { ch })
                            .collect();
                        let (_, area) = ui
                            .row()
                            .fill()
                            .items_center()
                            .bg(c(if selected { MINT } else { PAPER }))
                            .hover(|s| s.bg(c(FOCUS)))
                            .children_with_response(|ui| {
                                ui.column()
                                    .w(3)
                                    .h_fill()
                                    .bg(c(if selected { TEAL } else { PAPER }))
                                    .children(|_| {});
                                ui.column().w_fill().px(14).gap(6).children(|ui| {
                                    ui.row().w_fill().items_center().gap(7).children(|ui| {
                                        ui.text(format!("{:02}", idx + 1))
                                            .text_size(12)
                                            .tabular_nums(true)
                                            .text_color(c(MUTED));
                                        ui.text(role(m.role))
                                            .text_size(12)
                                            .font_semibold()
                                            .text_color(c(if m.role == Role::User {
                                                TEAL
                                            } else {
                                                MUTED
                                            }));
                                        ui.spacer();
                                        ui.text(date(m.at, "%H:%M"))
                                            .text_color(c(MUTED))
                                            .text_size(12);
                                    });
                                    ui.text(excerpt.trim())
                                        .w_fill()
                                        .truncate()
                                        .text_size(13)
                                        .text_color(c(if selected { TEAL } else { INK }));
                                });
                            });
                        if area.hovered() {
                            ui.set_cursor(CursorIcon::Pointer);
                        }
                        if area.clicked() {
                            pick = Some(row);
                        }
                    });
                if (self.jump.is_some() || self.end)
                    && let Ok(pos) = self.results.binary_search_by_key(&self.active, |p| p.0)
                {
                    ui.scroll_to_row(&list, pos);
                }
            });
            if let Some(row) = pick {
                self.select_result(row);
            }
        });
    }
    fn messages(&mut self, ui: &mut Ui) {
        let total = self.chat.messages.len();
        let last = self.pages.len() - 1;
        let empty = total == 0 && self.history.activity.groups.is_empty();
        ui.row()
            .w_fill()
            .h(59)
            .px(22)
            .gap(10)
            .items_center()
            .children(|ui| {
                ui.text(format!("文字消息  ·  {total} 条"))
                    .font_semibold()
                    .text_size(16);
                if self
                    .chat
                    .messages
                    .last()
                    .is_some_and(|m| m.role == Role::User)
                {
                    chip(ui, "最后一问未回复", ORANGE, 0xfff1dc);
                } else {
                    chip(ui, &self.status, MUTED, PAPER);
                }
                ui.spacer();
                self.history.toolbar(ui);
                if ui
                    .button("开头")
                    .small()
                    .ghost()
                    .icon(I::ArrowUp)
                    .disabled(empty)
                    .clicked()
                {
                    self.go(0, false);
                }
                if ui
                    .button("末尾")
                    .small()
                    .ghost()
                    .icon(I::ArrowDown)
                    .disabled(empty)
                    .clicked()
                {
                    self.go(last, true);
                }
            });
        line(ui);
        if empty {
            ui.column().fill().center().gap(12).children(|ui| {
                glyph(ui, I::MessageSquare, 30, MUTED);
                ui.text("这段会话里没有可预览的文字").font_semibold();
                ui.text("没有可显示的图片或执行记录。").text_color(c(MUTED));
            });
            return;
        }
        let mut target_y = None;
        let mut area = None;
        let mut copied = None;
        ui.key(("reader-body", self.page), |ui| {
            let (_, scroll) = ui
                .scroll()
                .fill()
                .scrollbar_gutter()
                .px(23)
                .py(18)
                .gap(16)
                .children_with_response(|ui| {
                    for (pos, part) in self.pages[self.page].iter().enumerate() {
                        if part.span.start == 0 {
                            self.history.show(ui, part.index, &mut copied);
                        }
                        let m = &self.chat.messages[part.index];
                        ui.key(pos, |ui| {
                            let (_, card) = ui
                                .column()
                                .w_fill()
                                .rounded(10)
                                .p(15)
                                .gap(10)
                                .bg(c(if m.role == Role::User {
                                    FOCUS
                                } else {
                                    0xf6f8fa
                                }))
                                .children_with_response(|ui| {
                                    let fg = if m.role == Role::User { TEAL } else { 0x415981 };
                                    ui.row().w_fill().gap(9).items_center().children(|ui| {
                                        glyph(
                                            ui,
                                            if m.role == Role::User {
                                                I::User
                                            } else {
                                                I::MessageSquare
                                            },
                                            16,
                                            fg,
                                        );
                                        ui.text(role(m.role))
                                            .font_semibold()
                                            .text_size(14)
                                            .text_color(c(fg));
                                        ui.text(format!(
                                            "#{:02}  ·  {}",
                                            part.index + 1,
                                            date(m.at, "%Y-%m-%d %H:%M:%S")
                                        ))
                                        .text_size(12)
                                        .text_color(c(MUTED));
                                        if part.span.start != 0 {
                                            chip(ui, "续", TEAL, MINT);
                                        }
                                        ui.spacer();
                                        if ui
                                            .button("复制消息")
                                            .small()
                                            .ghost()
                                            .icon(I::Copy)
                                            .clicked()
                                        {
                                            ui.copy_text(&m.text);
                                            copied = Some("已复制整条消息");
                                        }
                                    });
                                    body(ui, m, &part.span, self.pattern.as_ref(), &mut copied);
                                });
                            if self.jump == Some(pos) && card.rect().h > 0.0 {
                                target_y = Some(card.rect().y);
                            }
                        });
                    }
                    if self.page == last {
                        self.history.show(ui, total, &mut copied);
                    }
                });
            area = Some(scroll);
        });
        let area = area.unwrap();
        if self.end {
            ui.scroll_to_end(&area);
            self.end = false;
        } else if self.jump == Some(0) {
            ui.set_scroll_offset(&area, 0.0);
            self.jump = None;
        } else if let Some(y) = target_y {
            ui.set_scroll_offset(
                &area,
                (ui.scroll_offset(&area) + y - area.rect().y - 12.).max(0.),
            );
            self.jump = None;
        } else if self.jump.is_some() {
            ui.request_repaint();
        }
        if let Some(msg) = copied {
            self.copied = Some((msg, Instant::now()));
        }
        line(ui);
        ui.row()
            .w_fill()
            .h(50)
            .items_center()
            .px(22)
            .gap(10)
            .children(|ui| {
                if let Some((text, when)) = self.copied
                    && when.elapsed() < Duration::from_secs(2)
                {
                    ui.text(text)
                        .font_medium()
                        .text_color(c(TEAL))
                        .text_size(13);
                    ui.request_repaint_after(Duration::from_secs(2).saturating_sub(when.elapsed()));
                } else {
                    ui.text(format!(
                        "{}  ·  更新于 {}",
                        self.status,
                        date(self.chat.updated, "%Y-%m-%d %H:%M")
                    ))
                    .truncate()
                    .w_fill()
                    .text_size(12)
                    .text_color(c(MUTED));
                }
                ui.spacer();
                if last > 0 {
                    if ui
                        .button("上一页")
                        .outline()
                        .small()
                        .disabled(self.page == 0)
                        .clicked()
                    {
                        self.go(self.page - 1, false);
                    }
                    ui.text(format!("{} / {}", self.page + 1, last + 1))
                        .text_size(13);
                    if ui
                        .button("下一页")
                        .outline()
                        .small()
                        .disabled(self.page == last)
                        .clicked()
                    {
                        self.go(self.page + 1, false);
                    }
                } else {
                    ui.text(if self.history.activity.groups.is_empty() {
                        "仅显示文字和代码"
                    } else {
                        "搜索和复制全文仅包含消息正文"
                    })
                    .text_size(12)
                    .text_color(c(MUTED));
                }
            });
    }
    pub(super) fn show(&mut self, d: &mut Desk, ui: &mut Ui) -> bool {
        let mut keep = true;
        ui.key("conversation-preview", |ui| {
            ui.column().fill().children(|ui| {
                keep = self.header(d, ui);
                ui.row().fill().items_start().children(|ui| {
                    self.index(ui);
                    vertical(ui);
                    ui.column().fill().children(|ui| {
                        self.messages(ui);
                    });
                });
            });
        });
        keep
    }
}

fn paragraph(ui: &mut Ui, text: &str, code: bool, pattern: Option<&regex::Regex>) {
    let size = if code { 14 } else { 15 };
    let height = if code { 21 } else { 23 };
    let color = c(if code { 0xf2f7fc } else { INK });
    if let Some(re) = pattern.filter(|p| p.is_match(text)) {
        ui.rich_text::<()>(|t| {
            let mut start = 0;
            for hit in re.find_iter(text).take(256) {
                if start < hit.start() {
                    let run = t.text(&text[start..hit.start()]);
                    if code {
                        run.mono();
                    }
                }
                let run = t.text(hit.as_str()).bg(c(0xffde88)).text_color(c(0x493005));
                if code {
                    run.mono();
                }
                start = hit.end();
            }
            if start < text.len() {
                let run = t.text(&text[start..]);
                if code {
                    run.mono();
                }
            }
        })
        .text_color(color)
        .w_fill()
        .line_height(height)
        .text_size(size)
        .selectable();
    } else {
        let label = ui
            .text(text)
            .text_color(color)
            .w_fill()
            .line_height(height)
            .text_size(size)
            .selectable();
        if code {
            label.mono();
        }
    }
}
fn body(
    ui: &mut Ui,
    m: &Message,
    span: &Range<usize>,
    pattern: Option<&regex::Regex>,
    copied: &mut Option<&'static str>,
) {
    let raw = &m.text[span.clone()];
    if raw.len() != m.text.len() {
        paragraph(ui, raw, false, pattern);
        return;
    }
    crate::documents::blocks(raw, |lang, s| {
        if let Some(label) = lang {
            ui.column()
                .w_fill()
                .bg(c(0x1c3040))
                .rounded(8)
                .p(13)
                .gap(8)
                .children(|ui| {
                    ui.row().w_fill().items_center().gap(10).children(|ui| {
                        ui.text(label)
                            .text_color(c(0xafe0d8))
                            .mono()
                            .text_size(13)
                            .w_fill()
                            .truncate();
                        if ui
                            .button("复制代码")
                            .icon(I::Copy)
                            .small()
                            .outline()
                            .clicked()
                        {
                            ui.copy_text(s);
                            *copied = Some("已复制代码");
                        }
                    });
                    paragraph(ui, s.trim_end_matches(['\r', '\n']), true, pattern);
                });
        } else {
            paragraph(ui, s.trim_end_matches(['\r', '\n']), false, pattern);
        }
    });
}

#[cfg(test)]
mod tests;
