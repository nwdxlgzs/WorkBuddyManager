// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! The activity cards share the message scroll area, so a long run never displaces the header.
use super::*;
use crate::exchange::activity::{Activity, Group, State};
const PAGE: usize = 8;
type ImageId = (usize, usize);
type ImageResult = std::result::Result<Bitmap, String>;
#[derive(Default)]
struct Gallery {
    selected: Option<ImageId>,
    zoom: bool,
    loading: Option<(ImageId, Receiver<ImageResult>)>,
    cached: Option<(ImageId, ImageResult)>,
}
impl Gallery {
    fn select(&mut self, id: Option<ImageId>) {
        self.selected = id;
        self.zoom = false;
        self.cached = None;
    }
    fn show(&mut self, ui: &mut Ui, at: usize, group: &Group) {
        let Some((key, index)) = self.selected else {
            return;
        };
        if key != at {
            return;
        }
        let id = (key, index);
        let pic = &group.images[index];
        if let Some((token, rx)) = &self.loading {
            let ready = match rx.try_recv() {
                Ok(res) => Some(res),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("图片解码失败".into())),
            };
            if let Some(res) = ready {
                if *token == id {
                    self.cached = Some((id, res));
                }
                self.loading = None;
            }
        }
        if self.loading.is_none() && self.cached.is_none() {
            let (tx, rx) = mpsc::channel();
            let pic = pic.clone();
            self.loading = Some((id, rx));
            let _ = std::thread::Builder::new()
                .name("preview-image".into())
                .spawn(move || {
                    let _ = tx.send(pic.load().map_err(|e| e.to_string()));
                });
        }
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            if let Some(step) = pic.step {
                chip(ui, &format!("步骤 {}", step + 1), TEAL, MINT);
            }
            ui.text(&pic.name)
                .w_fill()
                .truncate()
                .text_size(13)
                .text_color(c(MUTED))
                .tooltip(&pic.name);
            if let Some((_, Ok(bitmap))) = &self.cached {
                let (w, h) = bitmap.size();
                ui.text(format!("{w} × {h}"))
                    .text_size(12)
                    .text_color(c(MUTED));
                if ui
                    .button(if self.zoom { "缩小" } else { "放大" })
                    .small()
                    .outline()
                    .clicked()
                {
                    self.zoom = !self.zoom;
                }
            }
            if group.images.len() > 1 {
                if ui
                    .button("上一张")
                    .small()
                    .ghost()
                    .disabled(index == 0)
                    .clicked()
                {
                    self.select(Some((at, index - 1)));
                }
                ui.text(format!("{} / {}", index + 1, group.images.len()))
                    .text_size(12);
                if ui
                    .button("下一张")
                    .small()
                    .ghost()
                    .disabled(index + 1 >= group.images.len())
                    .clicked()
                {
                    self.select(Some((at, index + 1)));
                }
            }
        });
        if self.selected != Some(id) {
            ui.request_repaint();
            return;
        }
        match &self.cached {
            Some((_, Ok(bitmap))) => {
                let (w, h) = bitmap.size();
                let (width, height) = ui.window_size();
                let max_w = width - if width < 1100. { 350. } else { 390. };
                let max_h = if self.zoom {
                    height * 1.8
                } else {
                    (height * 0.32).min(242.)
                };
                let scale =
                    (max_w / w as f32)
                        .min(max_h / h as f32)
                        .min(if self.zoom { 4. } else { 1. });
                ui.column()
                    .w_fill()
                    .items_center()
                    .bg(c(0xe6edf1))
                    .rounded(7)
                    .py(6)
                    .children(|ui| {
                        ui.image(bitmap)
                            .size(w as f32 * scale, h as f32 * scale)
                            .alt(&pic.name);
                    });
            }
            Some((_, Err(error))) => {
                ui.text(error).w_fill().text_size(13).text_color(c(ORANGE));
            }
            None => {
                ui.text("正在读取图片…").text_size(13).text_color(c(MUTED));
                ui.request_repaint_after(Duration::from_millis(40));
            }
        }
    }
}

struct Detail {
    at: usize,
    step: usize,
    pages: Vec<Range<usize>>,
    page: usize,
}
impl Detail {
    fn new(at: usize, step: usize, text: &str) -> Self {
        let mut pages = Vec::new();
        let mut start = 0;
        let mut lines = 0;
        for (byte, ch) in text.char_indices() {
            if ch == '\n' {
                lines += 1;
            }
            let end = byte + ch.len_utf8();
            if lines >= 14 || end - start >= 2048 {
                pages.push(start..end);
                start = end;
                lines = 0;
            }
        }
        if start < text.len() || pages.is_empty() {
            pages.push(start..text.len());
        }
        Self {
            at,
            step,
            pages,
            page: 0,
        }
    }
    fn show(&mut self, ui: &mut Ui, text: &str, copied: &mut Option<&'static str>) {
        ui.column()
            .w_fill()
            .bg(c(WHITE))
            .rounded(7)
            .p(12)
            .gap(9)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text("执行详情").font_semibold().text_size(13);
                    ui.spacer();
                    if self.pages.len() > 1 {
                        if ui
                            .button("上段")
                            .small()
                            .ghost()
                            .disabled(self.page == 0)
                            .clicked()
                        {
                            self.page -= 1;
                        }
                        ui.text(format!("{} / {}", self.page + 1, self.pages.len()))
                            .text_size(12);
                        if ui
                            .button("下段")
                            .small()
                            .ghost()
                            .disabled(self.page + 1 == self.pages.len())
                            .clicked()
                        {
                            self.page += 1;
                        }
                    }
                    if ui
                        .button("复制详情")
                        .icon(I::Copy)
                        .small()
                        .outline()
                        .clicked()
                    {
                        ui.copy_text(text);
                        *copied = Some("已复制当前步骤的详情");
                    }
                });
                ui.text(text[self.pages[self.page].clone()].trim_end_matches(['\r', '\n']))
                    .mono()
                    .selectable()
                    .text_size(13)
                    .line_height(20)
                    .w_fill()
                    .text_color(c(INK));
            });
    }
}
#[derive(Default)]
pub(super) struct HistoryView {
    pub(super) activity: Activity,
    expanded: HashMap<usize, usize>,
    detail: Option<Detail>,
    gallery: Gallery,
}
impl HistoryView {
    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        if !self.activity.has_steps {
            return;
        }
        let collapse = !self.expanded.is_empty() || self.gallery.selected.is_some();
        if ui
            .button(if collapse {
                "全部收起"
            } else {
                "展开全部执行"
            })
            .small()
            .outline()
            .clicked()
        {
            if collapse {
                self.expanded.clear();
                self.detail = None;
                self.gallery.select(None);
            } else {
                self.expanded.extend(
                    self.activity
                        .groups
                        .iter()
                        .filter(|(_, g)| !g.steps.is_empty())
                        .map(|(i, _)| (*i, 0)),
                );
            }
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui, at: usize, copied: &mut Option<&'static str>) {
        let Some(group) = self.activity.groups.get(&at) else {
            return;
        };
        let count = group.steps.len();
        ui.key(("activity", at), |ui| {
            ui.column()
                .w_fill()
                .bg(c(PAPER))
                .rounded(10)
                .px(13)
                .py(10)
                .gap(8)
                .children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        if count > 0 {
                            let open = self.expanded.contains_key(&at);
                            if ui
                                .button(format!("执行记录  ·  {count} 步"))
                                .icon(if open {
                                    I::ChevronDown
                                } else {
                                    I::ChevronRight
                                })
                                .small()
                                .ghost()
                                .clicked()
                            {
                                if open {
                                    self.expanded.remove(&at);
                                } else {
                                    self.expanded.insert(at, 0);
                                }
                            }
                            if group.failed > 0 {
                                chip(ui, &format!("{} 失败", group.failed), RED, 0xffe9e7);
                            }
                            if group.unfinished > 0 {
                                chip(
                                    ui,
                                    &format!("{} 不完整", group.unfinished),
                                    ORANGE,
                                    0xfff1dc,
                                );
                            }
                            if group.failed == 0 && group.unfinished == 0 {
                                chip(ui, "已返回", TEAL, MINT);
                            }
                        } else {
                            ui.text("会话图片").font_semibold().text_size(14);
                        }
                        ui.spacer();
                        if !group.images.is_empty() {
                            let showing = self.gallery.selected.is_some_and(|(key, _)| key == at);
                            let label = if showing {
                                "收起图片".to_owned()
                            } else {
                                format!("查看图片  ·  {} 张", group.images.len())
                            };
                            if ui.button(label).icon(I::Eye).small().outline().clicked() {
                                self.gallery.select((!showing).then_some((at, 0)));
                            }
                        }
                    });
                    self.gallery.show(ui, at, group);
                    let Some(page) = self.expanded.get_mut(&at) else {
                        return;
                    };
                    line(ui);
                    if count > PAGE {
                        ui.row().w_fill().items_center().gap(10).children(|ui| {
                            ui.text(format!(
                                "第 {} – {} 步，共 {count} 步",
                                *page * PAGE + 1,
                                ((*page + 1) * PAGE).min(count)
                            ))
                            .text_size(12)
                            .text_color(c(MUTED));
                            ui.spacer();
                            if ui
                                .button("上一组")
                                .small()
                                .outline()
                                .disabled(*page == 0)
                                .clicked()
                            {
                                *page -= 1;
                            }
                            if ui
                                .button("下一组")
                                .small()
                                .outline()
                                .disabled((*page + 1) * PAGE >= count)
                                .clicked()
                            {
                                *page += 1;
                            }
                        });
                    }
                    for (i, step) in group.steps.iter().enumerate().skip(*page * PAGE).take(PAGE) {
                        ui.key(("step", i), |ui| {
                            ui.row().w_fill().items_center().gap(10).children(|ui| {
                                ui.text(format!("{:02}", i + 1))
                                    .text_size(12)
                                    .tabular_nums(true)
                                    .text_color(c(MUTED));
                                ui.text(&step.name)
                                    .w_fill()
                                    .font_semibold()
                                    .text_size(14)
                                    .truncate()
                                    .tooltip(&step.name);
                                if step.at > 0 {
                                    ui.text(date(step.at, "%H:%M:%S"))
                                        .text_size(12)
                                        .text_color(c(MUTED));
                                }
                                let (label, color) = match step.state {
                                    State::Returned => ("已返回", TEAL),
                                    State::Failed => ("失败", RED),
                                    State::Pending => ("未返回", ORANGE),
                                    State::Interrupted => ("已中断", ORANGE),
                                    State::Orphan => ("仅有结果", ORANGE),
                                };
                                ui.text(label).text_size(13).text_color(c(color));
                                if let Some(index) = step.image
                                    && ui.button("图片").small().outline().clicked()
                                {
                                    self.gallery.select(Some((at, index)));
                                    ui.request_repaint();
                                }
                                let open = self
                                    .detail
                                    .as_ref()
                                    .is_some_and(|d| d.at == at && d.step == i);
                                if ui
                                    .button(if open { "收起" } else { "详情" })
                                    .icon(if open {
                                        I::ChevronDown
                                    } else {
                                        I::ChevronRight
                                    })
                                    .small()
                                    .ghost()
                                    .clicked()
                                {
                                    self.detail = (!open).then(|| Detail::new(at, i, &step.detail));
                                }
                            });
                            if let Some(detail) =
                                self.detail.as_mut().filter(|d| d.at == at && d.step == i)
                            {
                                detail.show(ui, &step.detail, copied);
                            }
                        });
                    }
                });
        });
    }
}
#[cfg(test)]
mod tests;
