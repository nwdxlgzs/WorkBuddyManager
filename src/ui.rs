// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! Native CPUI views. All mutations go through a second, explicit review screen.
mod agreement;
mod license;
pub use agreement::start;
mod backups;
mod reader;
use reader::{Origin, Reader};
mod transfer;
use crate::{catalog::*, engine::*, history::*, retention::*};
use anyhow::Result;
use backups::{Dialog, Outcome};
use cpui::{Align, App, Bitmap, Color as C, CursorIcon, IconName as I, Theme, Ui};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use transfer::{Mode, Port};
const INK: u32 = 0x172b3b;
const MUTED: u32 = 0x607383;
const FAINT: u32 = 0x748796;
const LINE: u32 = 0xe1e8ed;
const WHITE: u32 = 0xffffff;
const TEAL: u32 = 0x08796f;
const MINT: u32 = 0xe1f4ef;
const PAPER: u32 = 0xf4f7f9;
const FOCUS: u32 = 0xecf8f5;
const ORANGE: u32 = 0xab5a16;
const RED: u32 = 0xb13c34;
fn c(hex: u32) -> C {
    C::hex(hex)
}
pub fn theme() -> Theme {
    Theme {
        background: c(WHITE),
        surface: c(WHITE),
        foreground: c(INK),
        muted: c(PAPER),
        muted_foreground: c(MUTED),
        border: c(0xd6e0e6),
        secondary: c(0xeff4f6),
        secondary_foreground: c(INK),
        ..Theme::light()
            .with_accent(c(TEAL))
            .with_font_size(14)
            .with_radius(7)
    }
}
// Keep the existing UI fonts where installed. Minimal desktops and Wine may
// have neither those fonts nor a CJK fallback. The bundled face needs no install.
pub fn with_fonts(options: cpui::Options) -> cpui::Options {
    use cpui::FontSpec;
    const FALLBACK: &[u8] = include_bytes!("../assets/wqy-microhei.ttc");
    #[cfg(windows)]
    let options = {
        let fonts =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
                .join("Fonts");
        if fonts.join("segoeui.ttf").is_file() && fonts.join("msyh.ttc").is_file() {
            return options;
        }
        options
            .font(FontSpec::Path(fonts.join("segoeui.ttf")))
            .font(FontSpec::Path(fonts.join("msyh.ttf")))
    };
    #[cfg(target_os = "linux")]
    if Path::new("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc").is_file()
        && Path::new("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").is_file()
    {
        return options;
    }
    options.font(FontSpec::Bytes(FALLBACK))
}
pub fn logo() -> Bitmap {
    Bitmap::from_png(include_bytes!("../assets/app.png")).unwrap()
}
fn line(ui: &mut Ui) {
    ui.row().w_fill().h(1).bg(c(LINE)).children(|_| {});
}
fn vertical(ui: &mut Ui) {
    ui.column().w(1).h_fill().bg(c(LINE)).children(|_| {});
}
fn note(ui: &mut Ui, msg: &str) {
    ui.text(msg).text_size(12).text_color(c(MUTED)).w_fill();
}
fn glyph(ui: &mut Ui, i: I, sz: u32, color: u32) {
    ui.icon(i).size(sz as i32).text_color(c(color));
}
fn chip(ui: &mut Ui, s: &str, fg: u32, bg: u32) {
    ui.row()
        .rounded(5)
        .bg(c(bg))
        .px(7)
        .py(3)
        .items_center()
        .children(|ui| {
            ui.text(s).text_size(12).font_medium().text_color(c(fg));
        });
}
fn pill(t: &Task) -> (u32, u32) {
    match t.status() {
        "已完成" => (0x28745b, 0xe7f6ed),
        "未完成" | "出错" => (ORANGE, 0xfff1dc),
        "处理中" => (0x295fae, 0xe9f1fe),
        "已移除" => (0x93524b, 0xfcece9),
        _ => (MUTED, 0xedf2f6),
    }
}
fn notice(ui: &mut Ui, msg: &str, bad: bool) {
    let (ink, bg, ico) = if bad {
        (ORANGE, 0xfff5e4, I::Alert)
    } else {
        (TEAL, FOCUS, I::ShieldCheck)
    };
    ui.row()
        .w_fill()
        .items_start()
        .gap(8)
        .p(12)
        .rounded(8)
        .bg(c(bg))
        .children(|ui| {
            glyph(ui, ico, 16, ink);
            ui.text(msg).text_color(c(ink)).text_size(13).w_fill();
        });
}
fn open_dir(path: &Path) -> Result<()> {
    anyhow::ensure!(path.is_dir(), "本地目录不存在");
    open_target(path.canonicalize()?.as_os_str())
}
fn open_target(target: &std::ffi::OsStr) -> Result<()> {
    #[cfg(windows)]
    let opener =
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
            .join("explorer.exe");
    #[cfg(target_os = "linux")]
    let opener = "xdg-open";
    let child = Command::new(opener).arg(target).spawn()?;
    #[cfg(target_os = "linux")]
    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });
    #[cfg(windows)]
    drop(child);
    Ok(())
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    All,
    Pending,
    Pins,
    Unread,
    Removed,
    History,
}
impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::All => "全部任务",
            Page::Pending => "未完成",
            Page::Pins => "已置顶",
            Page::Unread => "未读任务",
            Page::Removed => "回收区",
            Page::History => "备份与撤销",
        }
    }
    fn matches(self, t: &Task) -> bool {
        match self {
            Page::All => !t.removed,
            Page::Pending => !t.removed && !t.auto && t.state != "completed",
            Page::Pins => !t.removed && t.pin,
            Page::Unread => !t.removed && t.unread,
            Page::Removed => t.removed,
            Page::History => false,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Filter {
    All,
    Manual,
    Auto,
    Completed,
    Missing,
    Duplicate,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Transfer,
    Edit,
}
enum Event {
    Progress(String),
    Done(Result<Outcome, String>),
}
pub struct Desk {
    store: Store,
    logo: Bitmap,
    cat: Catalog,
    history: Vec<History>,
    favorites: bool,
    save_favorite: bool,
    result_ok: bool,
    dialog: Option<Dialog>,
    review_lock: Option<fs::File>,
    limit: usize,
    limit_input: String,
    limit_error: bool,
    managing: bool,
    account: String,
    target: String,
    page: Page,
    query: String,
    filter: Filter,
    oldest: bool,
    selection: BTreeSet<String>,
    tab: Tab,
    moving: bool,
    rename: String,
    port: Option<Port>,
    reader: Option<Box<Reader>>,
    license: Option<license::Viewer>,
    return_row: Option<(usize, f32)>,
    return_offset: Option<f32>,
    plan: Option<Plan>,
    backup_ok: bool,
    running: bool,
    checked: Instant,
    notice: Option<(bool, String)>,
    job: Option<Receiver<Event>>,
    progress: String,
    load_error: String,
    aliases: HashMap<String, String>,
    alias_edit: Option<String>,
}
impl Desk {
    pub fn new(store: Store) -> Self {
        let mut desk = Self {
            store,
            logo: logo(),
            cat: Catalog::default(),
            history: vec![],
            favorites: false,
            save_favorite: false,
            result_ok: false,
            dialog: None,
            review_lock: None,
            limit: DEFAULT_LIMIT,
            limit_input: DEFAULT_LIMIT.to_string(),
            limit_error: false,
            managing: false,
            account: String::new(),
            target: String::new(),
            page: Page::All,
            query: String::new(),
            filter: Filter::All,
            oldest: false,
            selection: BTreeSet::new(),
            tab: Tab::Transfer,
            moving: false,
            rename: String::new(),
            port: None,
            reader: None,
            license: None,
            return_row: None,
            return_offset: None,
            plan: None,
            backup_ok: false,
            running: true,
            checked: Instant::now(),
            notice: None,
            job: None,
            progress: String::new(),
            load_error: String::new(),
            aliases: HashMap::new(),
            alias_edit: None,
        };
        desk.aliases = fs::read(desk.alias_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        desk.reload();
        desk
    }
    fn alias_file(&self) -> PathBuf {
        self.store.backups.join("account-labels.json")
    }
    fn save_alias(&mut self, value: &str) -> Result<()> {
        let value = value.trim();
        anyhow::ensure!(
            value.chars().count() <= 16 && !value.chars().any(char::is_control),
            "账号备注最多 16 字"
        );
        let mut updated = self.aliases.clone();
        if value.is_empty() {
            updated.remove(&self.account);
        } else {
            updated.insert(self.account.clone(), value.to_owned());
        }
        let b = &self.store.backups;
        if let Some(parent) = b.parent()
            && parent.exists()
        {
            plain(parent)?;
        }
        fs::create_dir_all(b)?;
        plain(b)?;
        let temp = b.join(format!("{}.tmp", uid()));
        crate::files::create(&temp, &serde_json::to_vec_pretty(&updated)?)?;
        fs::rename(temp, self.alias_file())?;
        self.aliases = updated;
        Ok(())
    }
    fn alias(&self, uid: &str) -> String {
        self.aliases.get(uid).cloned().unwrap_or_else(|| {
            format!(
                "账号 {}",
                self.cat
                    .users
                    .iter()
                    .position(|x| x == uid)
                    .map_or(0, |i| i + 1)
            )
        })
    }
    fn caption(&self, owner: &str) -> String {
        format!("{}   {}", self.alias(owner), tag(owner))
    }
    fn reload(&mut self) {
        self.plan = None;
        self.selection.clear();
        self.rename.clear();
        self.moving = false;
        self.alias_edit = None;
        self.backup_ok = false;
        self.load_error.clear();
        self.running = self.store.running().unwrap_or(true);
        self.checked = Instant::now();
        self.limit_error = false;
        self.limit = self.store.limit().unwrap_or_else(|e| {
            self.limit_error = true;
            self.notice = Some((true, format!("{e:#}。请重新保存保留份数。")));
            DEFAULT_LIMIT
        });
        self.limit_input = self.limit.to_string();
        self.history = self.store.history().unwrap_or_else(|e| {
            self.notice = Some((true, format!("无法读取备份目录 · {e:#}")));
            vec![]
        });
        self.cat = self.store.scan().unwrap_or_else(|e| {
            self.load_error = format!("{e:#}");
            Catalog::default()
        });
        if !self.cat.users.contains(&self.account) {
            self.account = self.cat.users.first().cloned().unwrap_or_default();
        }
        if self.account == self.target || !self.cat.users.contains(&self.target) {
            self.target = self
                .cat
                .users
                .iter()
                .find(|id| **id != self.account)
                .cloned()
                .unwrap_or_default();
        }
    }
    fn navigate(&mut self, page: Page) {
        self.page = page;
        self.plan = None;
        self.alias_edit = None;
        self.selection.clear();
        self.rename.clear();
        self.query.clear();
        self.filter = Filter::All;
        self.notice = None;
        self.moving = false;
        self.tab = Tab::Transfer;
    }
    fn switch(&mut self, user: String) {
        if self.account != user {
            self.target = self.account.clone();
            self.account = user;
            self.navigate(Page::All);
        }
    }
    fn select(&mut self, id: &str, on: bool) {
        if on {
            self.selection.insert(id.into());
        } else {
            self.selection.remove(id);
        }
        self.change_selection()
    }
    fn change_selection(&mut self) {
        self.notice = None;
        self.rename = if self.selection.len() == 1 {
            self.cat
                .tasks
                .iter()
                .find(|t| self.selection.contains(&t.id))
                .map_or(String::new(), |t| t.title.clone())
        } else {
            String::new()
        };
    }
    fn selected(&self) -> Vec<Task> {
        self.cat
            .tasks
            .iter()
            .filter(|t| t.user == self.account && self.selection.contains(&t.id))
            .cloned()
            .collect()
    }
    fn duplicates(&self) -> BTreeSet<&str> {
        self.cat
            .tasks
            .iter()
            .filter(|t| t.user == self.target && !t.removed)
            .map(|t| t.key.as_str())
            .collect()
    }
    fn visible(&self) -> Vec<usize> {
        let q = self.query.trim().to_lowercase();
        let keys = self.duplicates();
        let mut indices = self
            .cat
            .tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.user == self.account
                    && self.page.matches(t)
                    && match self.filter {
                        Filter::All => true,
                        Filter::Manual => !t.auto,
                        Filter::Auto => t.auto,
                        Filter::Completed => t.state == "completed",
                        Filter::Missing => t.log.is_none(),
                        Filter::Duplicate => keys.contains(t.key.as_str()),
                    }
                    && (q.is_empty()
                        || [&t.title, &t.group, &t.cwd, &t.model, &t.id]
                            .iter()
                            .any(|s| s.to_lowercase().contains(&q)))
            })
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        if self.oldest {
            indices.sort_by_key(|&i| self.cat.tasks[i].updated)
        }
        indices
    }
    fn preview(&mut self, action: Action) {
        self.set_plan(Plan::make(&self.cat, &self.selected(), action))
    }
    fn set_plan(&mut self, res: Result<Plan>) {
        self.notice = None;
        self.backup_ok = false;
        match res {
            Ok(p) => {
                self.save_favorite = p.action == Action::Backup;
                self.plan = Some(p)
            }
            Err(e) => self.notice = Some((true, format!("{e:#}"))),
        }
    }
    fn open(&mut self, path: &Path) {
        if let Err(e) = open_dir(path) {
            self.notice = Some((true, format!("{e:#}")))
        }
    }
    fn start(
        &mut self,
        managing: bool,
        job: impl FnOnce(Store, &mpsc::Sender<Event>) -> Result<Outcome> + Send + 'static,
    ) {
        if self.job.is_some() {
            return;
        }
        let store = self.store.clone();
        let (sender, recv) = mpsc::channel();
        self.job = Some(recv);
        self.managing = managing;
        self.progress = if managing {
            "正在检查备份文件…"
        } else {
            "检查本地数据…"
        }
        .into();
        self.notice = None;
        std::thread::spawn(move || {
            let result = job(store, &sender).map_err(|e| format!("{e:#}"));
            let _ = sender.send(Event::Done(result));
        });
    }
    fn work(&mut self, verify: Option<PathBuf>) {
        let plan = self.plan.clone();
        let favorite = self.save_favorite;
        self.start(verify.is_some(), move |store, sender| {
            if let Some(folder) = verify {
                let _guard = store.backup_lock()?;
                let r = store.verify_backup(&folder)?;
                return Ok(Outcome::Message(
                    false,
                    format!("备份校验通过，共 {} 个文件。", r.original.len() + 1),
                ));
            }
            let p = plan.as_ref().unwrap();
            let (h, guard) = store.execute_reserved(p, favorite, |v| {
                let _ = sender.send(Event::Progress(v));
            })?;
            if p.action == Action::Backup {
                let msg = format!(
                    "手动备份完成，共 {} 项。已存入{}。",
                    h.count,
                    if h.favorite {
                        "收藏备份"
                    } else {
                        "临时备份"
                    }
                );
                return Ok(Outcome::cleaned(
                    msg,
                    store.finish_reserved(&h, Disposition::Keep, guard),
                ));
            }
            Ok(Outcome::Review(h, guard))
        });
    }
    fn poll(&mut self) {
        if self.checked.elapsed() > Duration::from_secs(3) {
            self.checked = Instant::now();
            self.running = self.store.running().unwrap_or(true)
        }
        while let Some(recv) = &self.job {
            match recv.try_recv() {
                Ok(Event::Progress(text)) => self.progress = text,
                Ok(Event::Done(r)) => {
                    self.job = None;
                    match r {
                        Ok(Outcome::Conversation(reader)) => self.reader = Some(reader),
                        Ok(Outcome::Loaded(chats)) => {
                            if let Some(port) = self.port.as_mut() {
                                port.loaded(chats);
                            }
                        }
                        Ok(Outcome::Documents(doc)) => {
                            if let Some(port) = self.port.as_mut() {
                                port.receipts = doc.files;
                                port.copies = doc.copies;
                            }
                        }
                        Ok(Outcome::Delivered(delivery)) => {
                            if let Some(port) = self.port.as_mut() {
                                port.receipts = delivery.receipts;
                                port.password = Default::default();
                                port.confirm = Default::default();
                                if let Some((h, guard)) = delivery.backup {
                                    self.review_lock = Some(guard);
                                    self.result_ok = false;
                                    port.review = Some(h);
                                }
                            }
                        }
                        Ok(Outcome::Review(h, guard)) => {
                            if let Some(port) = self.port.take() {
                                self.switch(port.account);
                                self.navigate(Page::All);
                            }
                            self.reload();
                            self.result_ok = false;
                            self.review_lock = Some(guard);
                            self.dialog = Some(Dialog::Review(h));
                        }
                        Ok(Outcome::Message(warning, msg)) => {
                            self.reload();
                            self.notice = Some((warning, msg))
                        }
                        Err(msg) => {
                            self.running = self.store.running().unwrap_or(true);
                            self.notice = Some((true, msg))
                        }
                    }
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.job = None;
                    self.notice = Some((true, "操作意外中断，请先检查备份与当前任务。".into()));
                    break;
                }
            }
        }
    }
    fn header(&mut self, ui: &mut Ui) {
        ui.row()
            .w_fill()
            .h(65)
            .px(22)
            .gap(11)
            .items_center()
            .children(|ui| {
                ui.image(&self.logo).size(34, 34);
                ui.text("WorkBuddy").font_bold().text_size(19);
                ui.text("任务管理器").text_size(17).text_color(c(MUTED));
                ui.spacer();
                if self.port.is_none()
                    && self.plan.is_none()
                    && self.dialog.is_none()
                    && self.alias_edit.is_none()
                    && self.job.is_none()
                {
                    if ui
                        .button(Mode::Import.title())
                        .icon(I::Download)
                        .outline()
                        .clicked()
                    {
                        self.begin_port(Mode::Import);
                    }
                    if ui
                        .button(Mode::Export.title())
                        .icon(I::Upload)
                        .outline()
                        .clicked()
                    {
                        self.begin_port(Mode::Export);
                    }
                    if ui
                        .button(Mode::Clients.title())
                        .icon(I::ArrowUpRight)
                        .primary()
                        .clicked()
                    {
                        self.begin_port(Mode::Clients);
                    }
                }
                if self.running {
                    chip(ui, "WorkBuddy 正在运行 · 只读", ORANGE, 0xfff3df)
                } else {
                    chip(ui, "本地模式 · 可写入", TEAL, MINT)
                }
                if ui
                    .button("刷新")
                    .icon(I::Refresh)
                    .outline()
                    .disabled(
                        self.job.is_some()
                            || self.plan.is_some()
                            || self.dialog.is_some()
                            || self.port.is_some(),
                    )
                    .clicked()
                {
                    self.notice = None;
                    self.reload();
                }
            });
        line(ui);
    }
    fn nav(&mut self, ui: &mut Ui) {
        ui.column()
            .w(205)
            .h_fill()
            .bg(c(PAPER))
            .px(13)
            .pt(19)
            .pb(14)
            .gap(4)
            .children(|ui| {
                ui.row().w_fill().h(26).px(9).items_center().children(|ui| {
                    ui.text("本机账号")
                        .text_color(c(MUTED))
                        .text_size(12)
                        .font_semibold();
                    ui.spacer();
                    if ui
                        .button("设置账号备注")
                        .icon(I::Edit)
                        .icon_only()
                        .small()
                        .ghost()
                        .disabled(self.account.is_empty())
                        .tooltip("设置当前账号备注")
                        .clicked()
                    {
                        self.alias_edit =
                            Some(self.aliases.get(&self.account).cloned().unwrap_or_default());
                        self.notice = None;
                    }
                });
                let users = self.cat.users.clone();
                let count = users.len();
                // Leave room for the backup and license buttons on small windows.
                let available =
                    ui.window_size().1 - if self.notice.is_some() { 540. } else { 480. };
                let rows = (available / 61.).floor().clamp(1., 3.) as usize;
                let accounts = |ui: &mut Ui| {
                    for (i, user) in users.iter().enumerate() {
                        let active = self.account == *user;
                        let n = self
                            .cat
                            .tasks
                            .iter()
                            .filter(|t| t.user == *user && !t.removed)
                            .count();
                        let alias = self.alias(user);
                        let (_, hit) = ui
                            .row()
                            .w_fill()
                            .h(58)
                            .gap(10)
                            .rounded(8)
                            .px(10)
                            .items_center()
                            .bg(c(if active { MINT } else { PAPER }))
                            .hover(|s| s.bg(c(if active { 0xdaf0ea } else { 0xe8eff2 })))
                            .children_with_response(|ui| {
                                ui.row()
                                    .size(30, 30)
                                    .center()
                                    .rounded(9)
                                    .bg(c(if active { TEAL } else { 0xdde6ec }))
                                    .children(|ui| {
                                        ui.text(format!("{:02}", i + 1))
                                            .text_size(13)
                                            .font_bold()
                                            .text_color(c(if active { WHITE } else { MUTED }));
                                    });
                                ui.column().w_fill().gap(3).children(|ui| {
                                    ui.text(alias)
                                        .font_semibold()
                                        .text_color(c(if active { TEAL } else { INK }))
                                        .w_fill()
                                        .truncate();
                                    ui.text(tag(user)).text_size(12).text_color(c(MUTED));
                                });
                                ui.text(n).text_size(12).text_color(c(if active {
                                    TEAL
                                } else {
                                    MUTED
                                }));
                            });
                        if hit.hovered() {
                            ui.set_cursor(CursorIcon::Pointer);
                            ui.tooltip(&hit, format!("账号 ID  {user}"));
                        }
                        if hit.clicked() {
                            self.switch(user.clone())
                        }
                    }
                };
                if count > rows {
                    ui.scroll()
                        .w_fill()
                        .h(rows as i32 * 61 - 3)
                        .gap(3)
                        .children(accounts);
                } else {
                    let mut accounts = accounts;
                    accounts(ui)
                }
                ui.row().w_fill().px(9).pt(21).pb(5).children(|ui| {
                    ui.text("任务视图")
                        .text_color(c(MUTED))
                        .text_size(12)
                        .font_semibold();
                });
                for (page, icon) in [
                    (Page::All, I::Layers),
                    (Page::Pending, I::Clock),
                    (Page::Pins, I::Pin),
                    (Page::Unread, I::Mail),
                    (Page::Removed, I::Trash),
                ] {
                    let n = self
                        .cat
                        .tasks
                        .iter()
                        .filter(|t| t.user == self.account && page.matches(t))
                        .count();
                    let active = page == self.page;
                    if nav_item(ui, icon, page.title(), active, Some(n)) {
                        self.navigate(page)
                    }
                }
                ui.spacer();
                line(ui);
                ui.row().h(3).children(|_| {});
                if nav_item(
                    ui,
                    I::History,
                    Page::History.title(),
                    self.page == Page::History,
                    Some(self.history.len()),
                ) {
                    self.navigate(Page::History);
                }
                if ui
                    .button("关于与许可")
                    .icon(I::ShieldCheck)
                    .small()
                    .ghost()
                    .w_fill()
                    .clicked()
                {
                    self.license = Some(license::Viewer::default());
                    ui.request_repaint();
                }
            });
        vertical(ui);
    }
    fn list(&mut self, ui: &mut Ui) {
        let compact = ui.window_size().0 < 1180.;
        ui.column().fill().children(|ui| {
            let n = self
                .cat
                .tasks
                .iter()
                .filter(|t| self.page.matches(t) && t.user == self.account)
                .count();
            ui.column()
                .w_fill()
                .px(22)
                .pt(21)
                .pb(17)
                .gap(16)
                .children(|ui| {
                    ui.row().w_fill().items_center().gap(10).children(|ui| {
                        ui.text(self.page.title()).font_bold().text_size(23);
                        chip(ui, &n.to_string(), MUTED, PAPER);
                        ui.spacer();
                        if ui
                            .button("备份所选")
                            .icon(I::Database)
                            .outline()
                            .disabled(self.selection.is_empty())
                            .clicked()
                        {
                            self.preview(Action::Backup)
                        }
                    });
                    ui.row().w_fill().gap(9).items_center().children(|ui| {
                        let mut changed = ui
                            .text_input(&mut self.query)
                            .placeholder(if compact {
                                "搜索任务或路径"
                            } else {
                                "搜索任务、分组、模型或路径"
                            })
                            .icon(I::Search)
                            .w_fill()
                            .changed();
                        if !self.query.is_empty()
                            && ui
                                .button("清空搜索")
                                .icon(I::Close)
                                .icon_only()
                                .ghost()
                                .small()
                                .clicked()
                        {
                            self.query.clear();
                            changed = true;
                        }
                        let filters = [
                            (Filter::All, "全部类型"),
                            (Filter::Manual, "普通任务"),
                            (Filter::Auto, "自动任务"),
                            (Filter::Completed, "已完成"),
                            (Filter::Duplicate, "目标已存在"),
                            (Filter::Missing, "文件缺失"),
                        ];
                        changed |= ui.select(&mut self.filter, &filters).w(119).changed();
                        if changed {
                            self.selection.clear();
                            self.change_selection()
                        }
                    });
                });
            let visible = self.visible();
            let count = visible.len();
            let selected = self.selection.len();
            let mut all = selected > 0 && selected == count;
            line(ui);
            ui.row()
                .w_fill()
                .h(39)
                .px(22)
                .gap(12)
                .items_center()
                .bg(c(0xf8fafb))
                .children(|ui| {
                    if ui
                        .checkbox(&mut all, "")
                        .aria_label("全选当前结果")
                        .indeterminate(selected != 0 && selected < count)
                        .disabled(count == 0)
                        .changed()
                    {
                        self.selection.clear();
                        if all {
                            self.selection
                                .extend(visible.iter().map(|&i| self.cat.tasks[i].id.clone()));
                        }
                        self.change_selection()
                    }
                    ui.text("任务 / 分组")
                        .text_size(12)
                        .text_color(c(MUTED))
                        .w_fill();
                    ui.text("状态").text_size(12).text_color(c(MUTED)).w(66);
                    if ui
                        .button("更新时间")
                        .icon_end(if self.oldest {
                            I::ArrowUp
                        } else {
                            I::ArrowDown
                        })
                        .ghost()
                        .small()
                        .w(95)
                        .clicked()
                    {
                        self.oldest = !self.oldest;
                    }
                    ui.text("会话")
                        .w(if compact { 46 } else { 68 })
                        .text_align(Align::Center)
                        .text_color(c(MUTED))
                        .text_size(12);
                });
            line(ui);
            if count == 0 {
                ui.column().fill().center().gap(11).px(30).children(|ui| {
                    glyph(
                        ui,
                        if self.load_error.is_empty() {
                            I::Inbox
                        } else {
                            I::Alert
                        },
                        35,
                        FAINT,
                    );
                    ui.text(if !self.load_error.is_empty() {
                        "无法打开本地数据"
                    } else if self.query.is_empty() && self.filter == Filter::All {
                        "这里还没有任务"
                    } else {
                        "未找到匹配的任务"
                    })
                    .font_semibold()
                    .text_size(17);
                    if !self.load_error.is_empty() {
                        note(ui, &self.load_error)
                    } else if !self.query.is_empty() || self.filter != Filter::All {
                        if ui.button("清除筛选").outline().clicked() {
                            self.navigate(self.page)
                        }
                    }
                });
            } else {
                ui.key(
                    (
                        self.page,
                        self.account.clone(),
                        self.query.clone(),
                        self.filter,
                        self.oldest,
                    ),
                    |ui| {
                        let list = ui.list(count).row_height(67).fill().show(|ui, idx| {
                            let task = &self.cat.tasks[visible[idx]];
                            let mut on = self.selection.contains(&task.id);
                            let label = task.title.clone();
                            let id = task.id.clone();
                            let mut clicked = false;
                            let mut read = false;
                            ui.column().fill().children(|ui| {
                                ui.row()
                                    .w_fill()
                                    .h(66)
                                    .items_center()
                                    .px(22)
                                    .gap(12)
                                    .bg(c(if on { FOCUS } else { WHITE }))
                                    .hover(|s| s.bg(c(if on { MINT } else { 0xf6f9fb })))
                                    .children(|ui| {
                                        if ui.checkbox(&mut on, "").aria_label(&label).changed() {
                                            clicked = true
                                        }
                                        let (_, area) = ui
                                            .row()
                                            .fill()
                                            .gap(12)
                                            .items_center()
                                            .children_with_response(|ui| {
                                                ui.column().w_fill().gap(5).children(|ui| {
                                                    ui.row()
                                                        .w_fill()
                                                        .gap(5)
                                                        .items_center()
                                                        .children(|ui| {
                                                            if task.pin {
                                                                glyph(ui, I::Pin, 13, TEAL)
                                                            }
                                                            if task.unread {
                                                                ui.row()
                                                                    .size(6, 6)
                                                                    .rounded(3)
                                                                    .bg(c(0x3385e6))
                                                                    .children(|_| {});
                                                            }
                                                            ui.text(&task.title)
                                                                .w_fill()
                                                                .truncate()
                                                                .text_size(14)
                                                                .font_semibold()
                                                                .text_color(c(if on {
                                                                    TEAL
                                                                } else {
                                                                    INK
                                                                }));
                                                        });
                                                    ui.row()
                                                        .w_fill()
                                                        .items_center()
                                                        .gap(5)
                                                        .children(|ui| {
                                                            glyph(ui, I::Folder, 13, FAINT);
                                                            ui.text(if task.group.is_empty() {
                                                                "未分组"
                                                            } else {
                                                                &task.group
                                                            })
                                                            .text_color(c(MUTED))
                                                            .text_size(12)
                                                            .truncate()
                                                            .w_fill();
                                                        });
                                                });
                                                ui.row().w(66).items_center().children(|ui| {
                                                    let (fg, bg) = pill(task);
                                                    if task.log.is_none() {
                                                        chip(ui, "缺文件", RED, 0xffefed)
                                                    } else {
                                                        chip(ui, task.status(), fg, bg)
                                                    }
                                                });
                                                ui.text(date(task.updated, "%m-%d %H:%M"))
                                                    .w(95)
                                                    .text_align(Align::End)
                                                    .text_color(c(MUTED))
                                                    .text_size(12)
                                                    .tabular_nums(true);
                                            });
                                        if area.hovered() {
                                            ui.set_cursor(CursorIcon::Pointer);
                                            ui.tooltip(&area, format!("{}\n{}", label, task.cwd))
                                        }
                                        if area.clicked() {
                                            on = !on;
                                            clicked = true;
                                        }
                                        read = reader::button(
                                            ui,
                                            task.log.is_some() && task.length > 0,
                                            compact,
                                        );
                                    });
                                line(ui);
                            });
                            if read {
                                self.read_local(task.clone(), Origin::Main(id.clone()));
                            }
                            if clicked {
                                self.select(&id, on)
                            }
                        });
                        if self.job.is_some() {
                            self.return_row = Some(ui.top_row(&list));
                        } else if let Some((row, offset)) = self.return_row.take() {
                            ui.set_top_row(&list, row, offset);
                        }
                    },
                );
            }
            line(ui);
            ui.row()
                .w_fill()
                .h(43)
                .px(20)
                .gap(9)
                .items_center()
                .children(|ui| {
                    ui.text(format!("共 {count} 项"))
                        .text_size(12)
                        .text_color(c(MUTED));
                    ui.text(format!("已选 {} 项", self.selection.len()))
                        .font_semibold()
                        .text_color(c(TEAL))
                        .text_size(12);
                    ui.spacer();
                    if ui
                        .button("取消选择")
                        .small()
                        .ghost()
                        .disabled(self.selection.is_empty())
                        .clicked()
                    {
                        self.selection.clear();
                        self.change_selection()
                    }
                });
        });
    }
    fn inspector(&mut self, ui: &mut Ui) {
        let w = if ui.window_size().0 < 1180. { 295 } else { 336 };
        let selected = self.selected();
        let n = selected.len();
        let removed = self.page == Page::Removed;
        let auto = selected.iter().any(|t| t.auto);
        vertical(ui);
        ui.column().w(w).h_fill().bg(c(0xfbfcfd)).children(|ui|{
    ui.scroll().fill().px(20).py(23).gap(17).scrollbar_gutter().children(|ui|{
        ui.row().w_fill().items_center().gap(8).children(|ui|{glyph(ui,I::Checklist,20,TEAL);ui.text("任务操作").text_size(18).font_bold();ui.spacer();chip(ui,&format!("已选 {n}"),TEAL,MINT);});
        if removed{note(ui,"这里列出本地已移除的任务。恢复会保留原账号和项目路径。");}
        else{ui.segmented(&mut self.tab).w_fill().children(|s|{s.item(Tab::Transfer,"跨账号迁移");s.item(Tab::Edit,"编辑与整理");});}
        if !removed&&self.tab==Tab::Transfer{
            ui.column().w_fill().gap(8).children(|ui|{
                ui.text("来源账号").font_medium().text_size(13);
                ui.row().w_fill().px(11).h(37).items_center().gap(7).rounded(7).bg(c(0xeef3f6)).children(|ui|{glyph(ui,I::User,16,MUTED);ui.text(self.caption(&self.account)).truncate().w_fill();});
            });
            ui.column().w_fill().gap(8).children(|ui|{
                ui.row().w_fill().items_center().gap(6).children(|ui|{ui.text("目标账号").font_medium().text_size(13);ui.spacer();
                  if ui.button("交换").icon(I::ArrowLeftRight).small().ghost().disabled(self.target.is_empty()).tooltip("交换来源和目标，同时清空选择").clicked(){self.switch(self.target.clone());}});
                let choices=self.cat.users.iter().filter(|x|**x!=self.account).map(|id|(id.clone(),self.caption(id))).collect::<Vec<_>>();
                if choices.is_empty(){note(ui,"请在 WorkBuddy 中登录另一个账号，再刷新列表。")}
                else if ui.select(&mut self.target,&choices).w_fill().changed()&&self.filter==Filter::Duplicate{self.selection.clear();self.change_selection()}
            });
            ui.column().w_fill().gap(8).children(|ui|{ui.text("迁移方式").font_medium().text_size(13);ui.segmented(&mut self.moving).w_fill().children(|s|{s.item(false,"复制").icon(I::Copy);s.item(true,"移动").icon(I::Move);});
             note(ui,if self.moving{"副本验证成功后，将源任务移入回收区。"}else{"保留原任务，为副本分配新编号。"});
            });
            let keys=self.duplicates();let dup=selected.iter().filter(|t|keys.contains(t.key.as_str())).count();
            if n==0{notice(ui,"从左侧勾选任务，可按项目路径搜索并全选。已存在的同源任务会自动跳过。",false)}
            else if dup>0{notice(ui,&format!("目标已有 {dup} 项同源任务。将跳过这些任务，保留两边的进度。"),true)}
            else{notice(ui,"两个账号仍使用同一项目目录。副本会过滤部分个人上下文和常见凭据。",false)}
        }else if removed{
            if ui.button("预览恢复").icon(I::RotateCcw).primary().w_fill().disabled(n==0).clicked(){self.preview(Action::Restore)}
        }else{
            ui.column().w_fill().gap(9).children(|ui|{ui.text("任务标题").font_semibold().text_size(13);ui.text_input(&mut self.rename).placeholder("选择单个任务后可重命名").disabled(n!=1||auto).w_fill();
             if ui.button("预览改名").icon(I::Edit).outline().w_fill().disabled(n!=1||auto||self.rename.trim().is_empty()).clicked(){self.preview(Action::Rename(self.rename.trim().into()))}
            });
            ui.column().w_fill().gap(8).children(|ui|{ui.text("批量整理").font_semibold().text_size(13);
            for pair in [[(I::Pin,"置顶",Action::Pin(true)),(I::PinOff,"取消置顶",Action::Pin(false))],[(I::Check,"标为已读",Action::Unread(false)),(I::Mail,"标为未读",Action::Unread(true))]]{
             ui.row().w_fill().gap(7).children(|ui|{for (ic,title,act) in pair{if ui.button(title).icon(ic).outline().w_fill().disabled(n==0).clicked(){self.preview(act)}}});}
             if ui.button("移入回收区").icon(I::Trash).outline().disabled(n==0).w_fill().clicked(){self.preview(Action::Trash)}
            });note(ui,"操作前可预览变更。移入回收区会保留任务文件。");
        }
        if auto{note(ui,"自动任务只可备份，其他操作会跳过它们。")}
        if let Some(t)=selected.first(){line(ui);ui.column().w_fill().gap(9).children(|ui|{
          ui.row().w_fill().items_center().children(|ui|{ui.text(if n==1{"任务详情"}else{"选择摘要"}).font_semibold();ui.spacer();ui.text(bytes(selected.iter().map(|t|t.length).sum())).text_size(12).text_color(c(MUTED));});
          if n==1{ui.text(&t.title).line_clamp(2).w_fill().font_medium();detail(ui,"模型",&t.model);detail(ui,"创建",&date(t.created,"%Y-%m-%d %H:%M"));ui.text(&t.cwd).text_size(12).text_color(c(MUTED)).w_fill().line_clamp(3).selectable();
             ui.row().w_fill().gap(6).children(|ui|{if ui.button("项目目录").icon(I::FolderOpen).small().outline().clicked(){let p=Path::new(&t.cwd);if crate::platform::local_path(p){self.open(p)}else{self.notice=Some((true,"仅支持本机项目目录".into()))}}
             if ui.button("复制编号").icon(I::Copy).small().ghost().clicked(){ui.copy_text(&t.id);self.notice=Some((false,"已复制任务编号".into()));}});
          }else{for t in selected.iter().take(3){ui.text(&t.title).text_color(c(MUTED)).text_size(12).w_fill().truncate();}if n>3{note(ui,&format!("另有 {} 项",n-3))}}
        });}
    });
    if !removed&&self.tab==Tab::Transfer{line(ui);ui.column().w_fill().px(20).py(15).gap(9).children(|ui|{
        if ui.button(if self.moving{"预览移动"}else{"预览复制"}).icon_end(I::ArrowRight).disabled(n==0||self.target.is_empty()).primary().large().w_fill().clicked(){self.preview(if self.moving{Action::Move(self.target.clone())}else{Action::Copy(self.target.clone())})}
        ui.row().w_fill().gap(6).justify_center().items_center().children(|ui|{glyph(ui,I::ShieldCheck,14,TEAL);ui.text("每次写入前自动备份").text_size(12).text_color(c(MUTED));});
    });}
 });
    }
    fn review(&mut self, ui: &mut Ui, p: Plan) {
        let count = p.tasks.len();
        let risky = matches!(p.action, Action::Move(_) | Action::Trash | Action::Undo(_));
        let manual = p.action == Action::Backup;
        ui.column().fill().px(36).py(18).gap(12).children(|ui|{
      ui.row().w_fill().items_center().gap(12).children(|ui|{if ui.button("返回").icon(I::ArrowLeft).ghost().clicked(){self.plan=None;self.notice=None;}ui.text(format!("确认{}",p.action.label())).text_size(22).font_bold();ui.spacer();chip(ui,&format!("待处理 {count}"),TEAL,MINT);if !p.skipped.is_empty(){chip(ui,&format!("跳过 {}",p.skipped.len()),ORANGE,0xfff3df)}});
      if let Some(to)=p.action.target(){ui.row().w_fill().gap(12).py(6).items_center().children(|ui|{glyph(ui,I::User,16,MUTED);ui.text(self.caption(&self.account)).font_semibold().truncate().w_fill();glyph(ui,I::ArrowRight,18,TEAL);ui.text(self.caption(to)).text_color(c(TEAL)).font_semibold().truncate().w_fill();});}
      if let Action::Import(chats)=&p.action && let Some(owner)=p.owners.first(){
          ui.row().w_fill().items_center().gap(10).children(|ui|{glyph(ui,I::User,16,TEAL);ui.text(format!("导入至  {}",self.caption(owner))).font_semibold();ui.spacer();chip(ui,&format!("{} 条消息",chats.iter().map(|v|v.messages.len()).sum::<usize>()),TEAL,MINT);});
      }
      notice(ui,&p.action.info(),risky);
      if p.action.target().is_some(){note(ui,"不复制登录状态、云端资源、专家绑定或权限授权。会处理常见凭据与个人记忆提示，历史内容仍可能含敏感信息。请仅在你有权管理的账号间操作。")}
      line(ui);let (_,list)=ui.scroll().fill().scrollbar_gutter().children_with_response(|ui|{
         for (idx,t) in p.tasks.iter().enumerate(){ui.key(idx, |ui|{ui.row().w_fill().items_center().gap(12).py(10).children(|ui|{glyph(ui,I::Check,17,TEAL);ui.column().w_fill().gap(3).children(|ui|{ui.text(&t.title).font_medium().w_fill().truncate();ui.text(&t.cwd).w_fill().text_size(12).text_color(c(MUTED)).truncate();});ui.text(tag(&t.user)).text_size(12).text_color(c(MUTED));ui.text(bytes(t.length)).text_size(12).w(88).text_align(Align::End);
            if let Action::Import(chats)=&p.action {
                if let Some(chat)=chats.get(idx) && reader::button(ui,true,false) {self.read_package(chat, Origin::Review);}
            } else if reader::button(ui,t.log.is_some() && t.length>0,false){self.read_local(t.clone(),Origin::Review);}
         });line(ui);});}
         for (name,why) in &p.skipped{ui.row().w_fill().items_center().gap(12).py(13).children(|ui|{glyph(ui,I::Info,16,ORANGE);ui.text(name).text_color(c(MUTED)).w_fill().truncate();ui.text(why).text_color(c(ORANGE)).text_size(13);});line(ui);}
      });
      self.preview_position(ui,&list);
      if count==0{notice(ui,"所有任务都已跳过。没有写入任何数据。",false)}else if self.running{notice(ui,"请保存当前工作，并从系统托盘退出 WorkBuddy。退出后这里会自动解锁。",true)}
      else if risky{ui.checkbox(&mut self.backup_ok,"我已核对所选任务，确认将相关任务移入回收区或恢复原属性。");}
      if count>0 {ui.row().w_fill().gap(12).items_center().children(|ui|{
          ui.checkbox(&mut self.save_favorite,"将本次备份设为收藏");
          let text = if self.save_favorite { "收藏备份不会被自动清理。".into() } else if self.limit_error { "临时备份自动清理已暂停，请检查保留份数。".into() } else { format!("临时备份只保留最近 {} 份，超出后自动清理最早的备份。", self.limit) };
          note(ui,&text);
      });}
      ui.row().w_fill().items_center().gap(12).children(|ui|{ui.text("备份位置").text_size(12).text_color(c(MUTED));ui.text(self.store.backups.display()).w_fill().truncate().text_size(12).text_color(c(MUTED));
       if ui.button("取消").outline().clicked(){self.plan=None;self.port=None;self.notice=None;}
       if ui.button(if manual{"开始备份"}else{"备份并执行"}).icon(I::ShieldCheck).primary().disabled(self.running||count==0||(risky&&!self.backup_ok)).clicked(){self.work(None)}
      });
   });
    }
    fn edit_alias(&mut self, ui: &mut Ui) {
        let mut value = self.alias_edit.clone().unwrap_or_default();
        ui.column().fill().center().children(|ui| {
            ui.column().w(424).gap(16).children(|ui| {
                ui.text("设置账号备注").font_bold().text_size(22);
                ui.text(&self.account)
                    .text_size(13)
                    .selectable()
                    .text_color(c(MUTED));
                ui.text_input(&mut value)
                    .placeholder("例如 个人、工作")
                    .w_fill();
                note(ui, "仅保存在本管理器。留空可恢复默认名称。");
                self.alias_edit = Some(value.clone());
                ui.row().w_fill().gap(9).children(|ui| {
                    ui.spacer();
                    if ui.button("取消").outline().clicked() {
                        self.alias_edit = None;
                        self.notice = None;
                    }
                    if ui.button("保存备注").primary().clicked() {
                        match self.save_alias(&value) {
                            Ok(()) => {
                                self.alias_edit = None;
                                self.notice = None
                            }
                            Err(e) => self.notice = Some((true, e.to_string())),
                        }
                    }
                });
            });
        });
    }
}
fn detail(ui: &mut Ui, label: &str, value: &str) {
    ui.row().w_fill().items_center().gap(10).children(|ui| {
        ui.text(label).text_size(12).text_color(c(MUTED));
        ui.text(value)
            .text_size(12)
            .w_fill()
            .truncate()
            .text_align(Align::End);
    });
}
fn nav_item(ui: &mut Ui, i: I, s: &str, active: bool, n: Option<usize>) -> bool {
    let fg = if active { TEAL } else { 0x455b69 };
    let (_, response) = ui
        .row()
        .w_fill()
        .h(39)
        .items_center()
        .gap(10)
        .px(11)
        .rounded(7)
        .bg(c(if active { WHITE } else { PAPER }))
        .hover(|s| s.bg(c(if active { WHITE } else { 0xe8eff2 })))
        .children_with_response(|ui| {
            glyph(ui, i, 17, fg);
            ui.text(s).text_color(c(fg)).font_semibold();
            ui.spacer();
            if let Some(n) = n {
                ui.text(n)
                    .text_size(12)
                    .text_color(c(if active { TEAL } else { FAINT }));
            }
        });
    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer)
    }
    response.clicked()
}
impl App for Desk {
    fn close_requested(&mut self, _: cpui::Window) -> bool {
        if self.job.is_some() {
            return false;
        }
        let pending = match &self.dialog {
            Some(Dialog::Review(h)) => Some(h),
            _ => self.port.as_ref().and_then(|port| port.review.as_ref()),
        };
        if let Some(h) = pending
            && let Some(guard) = self.review_lock.take()
        {
            // Closing without an answer always keeps the new snapshot.
            let _ = self.store.finish_reserved(h, Disposition::Keep, guard);
        }
        true
    }
    fn ui(&mut self, ui: &mut Ui) {
        self.poll();
        ui.request_repaint_after(if self.job.is_some() {
            Duration::from_millis(90)
        } else {
            Duration::from_secs(3)
        });
        if let Some(viewer) = &mut self.license {
            if viewer.show(ui) {
                self.license = None;
            }
            return;
        }
        if let Some(mut reader) = self.reader.take() {
            if reader.show(self, ui) {
                self.reader = Some(reader);
            }
            return;
        }
        ui.column().fill().children(|ui| {
            self.header(ui);
            if let Some((error, msg)) = self.notice.clone() {
                ui.row()
                    .w_fill()
                    .px(21)
                    .py(10)
                    .items_center()
                    .gap(10)
                    .bg(c(if error { 0xffeeec } else { FOCUS }))
                    .children(|ui| {
                        let ink = if error { RED } else { TEAL };
                        glyph(ui, if error { I::Alert } else { I::Check }, 17, ink);
                        ui.text(&msg)
                            .text_size(13)
                            .text_color(c(ink))
                            .w_fill()
                            .line_clamp(4)
                            .selectable();
                        if ui
                            .button("关闭提示")
                            .icon(I::Close)
                            .icon_only()
                            .small()
                            .ghost()
                            .clicked()
                        {
                            self.notice = None;
                        }
                    });
            }
            if self.job.is_some() {
                ui.column().fill().center().gap(14).children(|ui| {
                    ui.spinner();
                    ui.text(&self.progress).text_size(18).font_semibold();
                    ui.text(if self.managing {
                        "正在处理本地文件，请稍候。"
                    } else {
                        "处理期间请保持 WorkBuddy 关闭。"
                    })
                    .text_color(c(MUTED));
                });
            } else if let Some(dialog) = self.dialog.clone() {
                self.backup_dialog(ui, dialog)
            } else if self.alias_edit.is_some() {
                self.edit_alias(ui)
            } else if let Some(plan) = self.plan.clone() {
                self.review(ui, plan)
            } else if let Some(mut port) = self.port.take() {
                if port.show(self, ui) {
                    self.port = Some(port);
                }
            } else {
                ui.row().fill().items_start().children(|ui| {
                    self.nav(ui);
                    if self.page == Page::History {
                        self.backups(ui)
                    } else {
                        self.list(ui);
                        self.inspector(ui)
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod layout_tests;
