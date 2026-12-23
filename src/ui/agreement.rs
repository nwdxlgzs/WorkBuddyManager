// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! The data store is opened only after local acceptance has been verified.
use super::*;
use crate::platform;
use anyhow::{Context, ensure};
use chrono::{DateTime, FixedOffset, Local, SecondsFormat};
use cpui::Key;
use std::io::{Read, Write};

const TEXT: &str = include_str!("../../用户协议与免责声明.txt");
const RECEIPT: &str = "WorkBuddyManager.accepted-v1.1.txt";
const TIME: &str = "接受时间（本机时间，含时区偏移） ";
const CONFIRMED: &str =
    "本人确认所选场景声明属实，有权处理相关数据，已阅读并同意以下用户协议与免责声明。";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Personal,
    Other,
}
impl Purpose {
    fn label(self) -> &'static str {
        match self {
            Self::Personal => "个人多账号",
            Self::Other => "其他授权场景",
        }
    }
    fn alternate(self) -> Self {
        match self {
            Self::Personal => Self::Other,
            Self::Other => Self::Personal,
        }
    }
    fn statement(self) -> [&'static str; 2] {
        // Keep the display and the complete text in the receipt in sync.
        let mut lines = TEXT.lines();
        match self {
            Self::Personal => lines.nth(1),
            Self::Other => lines.find(|line| *line == "其他授权场景声明"),
        }
        .expect("missing declaration in bundled terms");
        std::array::from_fn(|_| lines.next().unwrap())
    }
}
const INVALID: &str = "同名文件不是有效的接受记录。请先将它移出程序目录，再重新确认。";
const UNWRITABLE: &str =
    "无法保存接受记录。请将程序放到个人可写的本地目录，检查权限和剩余空间后重试。";
const UNREADABLE: &str =
    "无法读取接受记录。请检查程序目录的访问权限，或移至个人可读写的目录后重试。";

fn receipt_path(exe: &Path) -> Option<PathBuf> {
    Some(exe.parent()?.join(RECEIPT))
}

fn receipt(at: DateTime<FixedOffset>, purpose: Purpose) -> String {
    let when = at.to_rfc3339_opts(SecondsFormat::Secs, false);
    format!(
        "{TIME}{when}\n所选场景 {}\n{CONFIRMED}\n\n{TEXT}",
        purpose.label()
    )
}

// This checks completeness, not the identity of the person who accepted.
fn accepted(path: &Path) -> Result<bool> {
    let metadata = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e).context(UNREADABLE),
    };
    let limit = (TEXT.len() + 1024) as u64;
    ensure!(
        metadata.is_file() && platform::regular_entry(&metadata) && metadata.len() < limit,
        INVALID
    );
    let mut bytes = Vec::new();
    fs::File::open(path)
        .context(UNREADABLE)?
        .take(limit)
        .read_to_end(&mut bytes)
        .context(UNREADABLE)?;
    let data = std::str::from_utf8(&bytes)
        .context(INVALID)?
        .replace("\r\n", "\n");
    let stamp = data
        .lines()
        .next()
        .and_then(|line| line.strip_prefix(TIME))
        .context(INVALID)?;
    let at = DateTime::parse_from_rfc3339(stamp).context(INVALID)?;
    ensure!(
        [Purpose::Personal, Purpose::Other]
            .into_iter()
            .any(|p| data == receipt(at, p).replace("\r\n", "\n")),
        INVALID
    );
    Ok(true)
}

fn save(path: &Path, purpose: Purpose) -> Result<()> {
    if accepted(path)? {
        return Ok(());
    }
    let dir = path.parent().context(UNWRITABLE)?;
    let tmp = dir.join(format!(".wbm-{}.tmp", uid()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .context(UNWRITABLE)?;
    let result = (|| -> Result<()> {
        file.write_all(receipt(Local::now().fixed_offset(), purpose).as_bytes())?;
        file.sync_all()?;
        drop(file);
        // Never replace another instance's record, a link or an unrelated file.
        platform::publish(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    // A competing instance may have published its own valid record first.
    ensure!(accepted(path)?, UNWRITABLE);
    Ok(())
}

pub fn start() -> impl App {
    let path = std::env::current_exe()
        .ok()
        .and_then(|exe| receipt_path(&exe));
    Startup::new(path, || Desk::new(Store::local()))
}

enum Startup {
    Review(Review),
    Active(Box<Desk>),
}

struct Review {
    path: Option<PathBuf>,
    open: fn() -> Desk,
    purpose: Purpose,
    license: Option<license::Viewer>,
    authorized: bool,
    agreed: bool,
    error: Option<String>,
    copied: bool,
}

impl Startup {
    fn new(path: Option<PathBuf>, open: fn() -> Desk) -> Self {
        let checked = path
            .as_deref()
            .context("无法定位程序文件。请将程序放到本地目录后重新启动。")
            .and_then(accepted);
        if matches!(checked, Ok(true)) {
            return Self::Active(Box::new(open()));
        }
        Self::Review(Review {
            path,
            open,
            purpose: Purpose::Personal,
            license: None,
            authorized: false,
            agreed: false,
            copied: false,
            error: checked.err().map(|e| e.to_string()),
        })
    }
}

impl App for Startup {
    fn close_requested(&mut self, window: cpui::Window) -> bool {
        match self {
            Self::Review(_) => true,
            Self::Active(desk) => desk.close_requested(window),
        }
    }

    fn ui(&mut self, ui: &mut Ui) {
        match self {
            Self::Active(desk) => desk.ui(ui),
            Self::Review(form) => {
                if form.show(ui)
                    && form.authorized
                    && form.agreed
                    && let Some(path) = &form.path
                {
                    match save(path, form.purpose) {
                        Ok(()) => *self = Self::Active(Box::new((form.open)())),
                        Err(e) => form.error = Some(e.to_string()),
                    }
                    ui.request_repaint();
                }
            }
        }
    }
}

impl Review {
    fn show(&mut self, ui: &mut Ui) -> bool {
        if let Some(viewer) = &mut self.license {
            if viewer.show(ui) {
                self.license = None;
            }
            return false;
        }
        if ui.key_pressed(Key::Escape) {
            ui.quit();
            return false;
        }
        let mut lines = TEXT.lines();
        let [title, version, _, _, risks] = std::array::from_fn(|_| lines.next().unwrap());
        let mut confirm = false;
        let compact = ui.window_size().1 < 700.;
        let pad = if compact { 24 } else { 38 };
        ui.column().fill().children(|ui| {
            ui.row().w_fill().h(if compact { 54 } else { 66 }).px(pad).gap(12).items_center().children(|ui| {
                glyph(ui, I::ShieldCheck, 24, TEAL);
                ui.title(title).font_bold().text_size(21).text_color(c(INK));
                chip(ui, version, TEAL, MINT);
                ui.spacer();
                if ui.button("关于与许可").outline().clicked() {
                    self.license = Some(license::Viewer::default());
                    ui.request_repaint();
                }
                if ui.button(if self.copied { "已复制全文" } else { "复制协议全文" }).outline().clicked() {
                    ui.copy_text(TEXT);
                    self.copied = true;
                }
            });
            line(ui);
            ui.row().w_fill().px(pad).py(if compact { 10 } else { 16 }).gap(10).items_center().bg(c(FOCUS)).children(|ui| {
                ui.column().w_fill().gap(4).children(|ui| {
                    for text in self.purpose.statement() {
                        ui.text(text).font_bold().text_size(if compact { 21 } else { 24 }).text_color(c(0x075c55)).w_fill();
                    }
                });
                if ui.button(self.purpose.alternate().label()).outline().clicked() {
                    self.purpose = self.purpose.alternate();
                    self.authorized = false;
                    self.agreed = false;
                    ui.request_repaint();
                }
            });
            ui.row().w_fill().items_center().bg(c(0xfff4e2)).px(pad).py(10).gap(9).children(|ui| {
                glyph(ui, I::Alert, 17, ORANGE);
                ui.text(risks).text_color(c(0x804012)).font_semibold().text_size(14).w_fill();
            });
            let mut jump = false;
            let mut top = false;
            ui.row().w_fill().px(pad).h(43).gap(8).items_center().children(|ui| {
                ui.text("协议全文").font_semibold().text_size(15);
                ui.text("向下滚动阅读全部条款").text_color(c(MUTED)).text_size(13);
                ui.spacer();
                jump = ui.button("查看无担保说明").small().outline().clicked();
                top = ui.button("回到开头").small().ghost().clicked();
            });
            line(ui);
            let mut warranty_y = None;
            let (_, area) = ui.scroll().fill().scrollbar_gutter().px(pad).py(12).gap(9).children_with_response(|ui| {
                for text in lines.filter(|s| !s.is_empty()) {
                    if text.starts_with(|ch: char| ch.is_ascii_digit()) {
                        // CPUI only tracks the rectangle of interactive text.
                        let header = ui.heading(text).text_color(c(TEAL)).text_size(17).w_fill().selectable().response();
                        if text.starts_with("10 ") { warranty_y = Some(header.rect().y); }
                    } else {
                        ui.text(text).text_size(15).text_color(c(INK)).w_fill().selectable();
                    }
                }
            });
            let offset = ui.scroll_offset(&area);
            if top || ui.key_pressed(Key::Home) {
                ui.set_scroll_offset(&area, 0.);
            } else if jump && let Some(y) = warranty_y {
                ui.set_scroll_offset(&area, (offset + y - area.rect().y - 10.).max(0.));
            } else if ui.key_pressed(Key::End) {
                ui.scroll_to_end(&area);
            } else if ui.key_pressed(Key::PageDown) {
                ui.set_scroll_offset(&area, offset + area.rect().h * 0.85);
            } else if ui.key_pressed(Key::PageUp) {
                ui.set_scroll_offset(&area, (offset - area.rect().h * 0.85).max(0.));
            }
            line(ui);
            ui.column().w_fill().px(pad).py(if compact { 10 } else { 16 }).gap(8).children(|ui| {
                if let Some(error) = &self.error {
                    ui.text(error).text_color(c(RED)).font_semibold().w_fill();
                }
                ui.checkbox(&mut self.authorized, "我确认上述场景声明属实，并有权处理所选账号、对话和文件。");
                ui.checkbox(&mut self.agreed, "我已阅读并同意《用户协议与免责声明》，理解数据处理、备份与撤销风险及无担保说明。");
                ui.row().w_fill().items_center().gap(12).children(|ui| {
                    ui.column().w_fill().gap(2).children(|ui| {
                        ui.text(format!("同意后在程序同级目录保存 {RECEIPT}")).text_size(12).text_color(c(MUTED)).w_fill();
                        ui.text("记录含协议全文和接受时间。同目录后续启动免确认，请勿与他人共用或转发此记录。").text_size(12).text_color(c(MUTED)).w_fill();
                    });
                    if ui.button("不同意并退出").outline().clicked() { ui.quit(); }
                    confirm = ui.button("同意并进入").primary().disabled(!self.authorized || !self.agreed || self.path.is_none()).clicked();
                });
            });
        });
        confirm
    }
}

#[cfg(test)]
mod tests;
