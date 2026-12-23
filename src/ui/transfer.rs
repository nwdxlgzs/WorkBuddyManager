// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
use super::*;
use crate::documents::{self, Format};
use crate::{
    clients::{Client, Delivery, Receipt},
    exchange::{Chat, read_wbe, write_wbe},
};
use cpui::FileDialog;
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Import,
    Export,
    Clients,
}
impl Mode {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Import => "导入对话",
            Self::Export => "导出对话",
            Self::Clients => "从 WorkBuddy 迁移",
        }
    }
}
pub(super) struct Port {
    pub account: String,
    pub mode: Mode,
    pub available: [bool; Client::ALL.len()],
    pub review: Option<History>,
    pub(super) favorite: bool,
    pub client: Option<Client>,
    pub format: Format,
    pub(super) html: documents::HtmlOptions,
    source: String,
    pub copies: Vec<String>,
    pub path: String,
    pub dir: String,
    pub password: Zeroizing<String>,
    pub confirm: Zeroizing<String>,
    pub chats: Vec<Chat>,
    pub receipts: Vec<Receipt>,
    pub chosen: BTreeSet<usize>,
    pub(super) query: String,
}
impl Desk {
    pub(super) fn begin_port(&mut self, mode: Mode) {
        self.notice = None;
        let available = if mode == Mode::Clients {
            Client::ALL.map(Client::installed)
        } else {
            [false; Client::ALL.len()]
        };
        let chosen = self
            .cat
            .tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                mode != Mode::Import
                    && t.user == self.account
                    && self.selection.contains(&t.id)
                    && usable(t)
            })
            .map(|(i, _)| i)
            .collect();
        let path = if mode == Mode::Export {
            default_path()
        } else {
            String::new()
        };
        self.port = Some(Port {
            account: self.account.clone(),
            mode,
            available,
            review: None,
            favorite: false,
            client: None,
            format: Format::Wbe,
            html: Default::default(),
            source: String::new(),
            copies: vec![],
            path,
            dir: String::new(),
            password: Default::default(),
            confirm: Default::default(),
            chats: vec![],
            receipts: vec![],
            chosen,
            query: String::new(),
        });
    }
}
fn usable(t: &Task) -> bool {
    !t.removed && !t.auto && t.log.is_some() && t.length > 0
}
fn label(ui: &mut Ui, s: &str) {
    ui.text(s).font_semibold().text_size(13);
}
fn default_path() -> String {
    let home = crate::platform::home();
    let out = if home.join("Downloads").is_dir() {
        home.join("Downloads")
    } else {
        home
    };
    out.join(format!(
        "WorkBuddy-{}.wbe",
        date(timestamp(), "%Y%m%d-%H%M%S")
    ))
    .display()
    .to_string()
}
impl Port {
    pub(super) fn choose_format(&mut self, format: Format) {
        if self.mode == Mode::Clients {
            self.path = default_path();
        }
        if self.mode == Mode::Import {
            if self.format == Format::Wbe {
                self.source = self.path.clone();
                self.path = default_path();
            }
            if format == Format::Wbe {
                self.path = self.source.clone();
            }
        } else {
            self.mode = Mode::Export;
        }
        self.client = None;
        self.favorite = false;
        self.format = format;
        self.html = Default::default();
        if self.mode != Mode::Import || format != Format::Wbe {
            self.path = format.path(&self.path).display().to_string();
        }
        if format != Format::Wbe {
            self.password = Default::default();
            self.confirm = Default::default();
        }
    }
    fn formats(&mut self, ui: &mut Ui) {
        label(
            ui,
            if self.mode == Mode::Import {
                "使用方式"
            } else {
                "导出格式"
            },
        );
        ui.row().w_fill().gap(5).children(|ui| {
            for fmt in [Format::Wbe, Format::Html, Format::Doubao] {
                let name = if self.mode == Mode::Import && fmt == Format::Wbe {
                    "导入账号"
                } else {
                    fmt.label()
                };
                let b = ui.button(name).small().w_fill();
                let b = if fmt == self.format {
                    b.primary()
                } else {
                    b.outline()
                };
                if b.clicked() && self.format != fmt {
                    self.choose_format(fmt);
                }
            }
        });
    }
    pub(super) fn loaded(&mut self, chats: Vec<Chat>) {
        self.chosen = (0..chats.len()).collect();
        self.chats = chats;
        self.query.clear();
        self.password = Default::default();
    }
    fn picker(&mut self, ui: &mut Ui) {
        let save = self.mode == Mode::Export || self.format != Format::Wbe;
        if let Some([path]) = ui.file_dialog_result("wbe-path") {
            self.path = path.display().to_string();
        }
        label(
            ui,
            if save {
                "保存到"
            } else {
                "选择 .wbe 文件"
            },
        );
        ui.row().w_fill().gap(7).items_center().children(|ui| {
            ui.text_input(&mut self.path)
                .placeholder("选择或粘贴文件路径")
                .w_fill();
            if ui.button("浏览").outline().icon(I::FolderOpen).clicked() {
                let path = self.format.path(&self.path);
                let dialog = if save {
                    FileDialog::save_file()
                        .file_name(path.file_name().unwrap_or_default().to_string_lossy())
                } else {
                    FileDialog::open_file()
                };
                ui.show_file_dialog(
                    "wbe-path",
                    dialog.filter(self.format.label(), &[self.format.ext()]),
                );
            }
        });
        if save && !self.path.trim().is_empty() {
            let resolved = self.format.path(&self.path);
            if resolved != Path::new(self.path.trim().trim_matches('"')) {
                note(
                    ui,
                    &format!(
                        "实际文件名将使用 {}",
                        resolved.file_name().unwrap_or_default().to_string_lossy()
                    ),
                );
            }
        }
        if self.format != Format::Wbe {
            let tip = if self.format == Format::Html {
                if self.mode == Mode::Import {
                    "WBE 只含文字与代码。转存不会读取原设备的图片或执行记录。"
                } else {
                    "对话合并为一份离线网页。可选内容默认折叠，打开网页后可展开。"
                }
            } else {
                "每个对话保存为一份 TXT。可以复制全文到豆包新对话，也可以选择文件上传。"
            };
            notice(ui, tip, false);
            if self.format == Format::Html && self.mode == Mode::Export {
                ui.checkbox(&mut self.html.images, "嵌入图片（含项目内引用的本地图片）");
                ui.checkbox(&mut self.html.steps, "包含执行记录（参数和返回结果）");
            }
            if self.format == Format::Doubao && self.chosen.len() > 1 {
                let path = self.format.path(&self.path);
                note(
                    ui,
                    &format!(
                        "文件名将依次编号，如 {}-001.txt。",
                        path.file_stem().unwrap_or_default().to_string_lossy()
                    ),
                );
            }
            ui.text(if self.html.images || self.html.steps {
                "明文保存。折叠内容也会写入文件，分享前请检查图片、路径和命令输出。"
            } else {
                "明文文件，分享前请检查对话内容。"
            })
            .w_fill()
            .text_size(13)
            .text_color(c(ORANGE));
            return;
        }
        label(
            ui,
            if save {
                "导出密码（可选）"
            } else {
                "文件密码"
            },
        );
        ui.text_input(&mut self.password)
            .password()
            .icon(I::Lock)
            .w_fill()
            .placeholder(if save {
                "留空则不加密"
            } else {
                "未加密的文件无需填写"
            });
        if save {
            ui.text_input(&mut self.confirm)
                .password()
                .w_fill()
                .placeholder("再次输入密码");
            if self.password != self.confirm {
                ui.text("两次输入的密码不一致")
                    .text_size(12)
                    .text_color(c(RED));
            } else if self.password.is_empty() {
                note(ui, "未设置密码，拿到文件的人可以查看对话。")
            } else if !self.password.is_ascii() {
                note(
                    ui,
                    "ZIP · AES-256 加密。请妥善保管密码。部分解压工具无法识别中文或表情密码，请用本管理器导入。",
                )
            } else {
                note(ui, "ZIP · AES-256 加密。请妥善保管密码，丢失后无法找回。")
            }
        }
    }
    fn directory(&mut self, ui: &mut Ui) {
        if let Some([p]) = ui.file_dialog_result("wbe-project") {
            self.dir = p.display().to_string();
        }
        label(ui, "本机项目目录（可选）");
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            ui.text_input(&mut self.dir)
                .w_fill()
                .placeholder("留空沿用各对话的原目录");
            if ui
                .button("选择目录")
                .icon(I::FolderOpen)
                .icon_only()
                .outline()
                .clicked()
            {
                ui.show_file_dialog("wbe-project", FileDialog::open_folder());
            }
        });
        note(ui, "所选对话共用此目录。项目文件需另行复制。");
    }
    fn accounts(&mut self, d: &Desk, ui: &mut Ui) {
        let entries = d
            .cat
            .users
            .iter()
            .map(|id| (id.clone(), d.caption(id)))
            .collect::<Vec<_>>();
        let import = self.mode == Mode::Import;
        label(
            ui,
            if import {
                "导入到本机账号"
            } else {
                "来源账号"
            },
        );
        if entries.is_empty() {
            notice(
                ui,
                "未找到账号，请先在 WorkBuddy 登录并创建本地任务。",
                true,
            );
        } else if ui.select(&mut self.account, &entries).w_fill().changed() && !import {
            self.chosen.clear();
            self.html = Default::default();
            self.query.clear();
        }
    }
    fn targets(&mut self, ui: &mut Ui) {
        ui.row().w_fill().items_center().children(|ui| {
            label(ui, "选择目标客户端");
            ui.spacer();
            ui.text(format!(
                "已检测到 {} / {}",
                self.available.iter().filter(|v| **v).count(),
                Client::ALL.len()
            ))
            .text_size(12)
            .text_color(c(MUTED));
        });
        ui.column().w_fill().gap(4).children(|ui| {
            for (row, pair) in Client::ALL.chunks(2).enumerate() {
                ui.row().w_fill().gap(6).children(|ui| {
                    for (col, &client) in pair.iter().enumerate() {
                        let available = self.available[row * 2 + col];
                        let selected = self.client == Some(client);
                        let text = client.name();
                        let mut b = ui.button(text).small().w_fill().disabled(!available);
                        if selected {
                            b = b.icon(I::Check).primary();
                        } else {
                            b = b.outline();
                        }
                        if b.clicked() && available {
                            self.client = Some(client);
                        }
                    }
                });
            }
        });
        ui.row().w_fill().gap(6).children(|ui| {
            for format in [Format::Doubao, Format::Html] {
                if ui
                    .button(format.label())
                    .icon(I::ArrowUpRight)
                    .outline()
                    .w_fill()
                    .small()
                    .clicked()
                {
                    self.choose_format(format);
                }
            }
        });
        if self.available.contains(&false) {
            note(ui, "灰色表示未检测到安装，安装后重新进入此页。")
        }
        if let Some(client) = self.client {
            if client.database() {
                ui.checkbox(&mut self.favorite, "将本次备份设为收藏");
                note(ui, "请先退出目标客户端。写入前会备份相关表。");
            } else if let Ok(path) = client.home() {
                ui.text(path.display())
                    .w_fill()
                    .truncate()
                    .text_color(c(MUTED))
                    .text_size(12);
            }
        }
    }
    fn matches(title: &str, cwd: &str, q: &str) -> bool {
        q.is_empty() || title.to_lowercase().contains(q) || cwd.to_lowercase().contains(q)
    }
    // Keep multi-search selections, but require the user to reveal or discard
    // anything hidden before exporting, migrating or importing the batch.
    pub(super) fn hidden(&self, d: &Desk) -> BTreeSet<usize> {
        let q = self.query.trim().to_lowercase();
        self.chosen
            .iter()
            .copied()
            .filter(|&i| {
                if self.mode == Mode::Import {
                    !self
                        .chats
                        .get(i)
                        .is_some_and(|c| Self::matches(&c.title, &c.cwd, &q))
                } else {
                    !d.cat.tasks.get(i).is_some_and(|t| {
                        t.user == self.account && usable(t) && Self::matches(&t.title, &t.cwd, &q)
                    })
                }
            })
            .collect()
    }
    fn choices(&mut self, d: &mut Desk, ui: &mut Ui) {
        let import = self.mode == Mode::Import;
        ui.row().w_fill().items_center().gap(12).children(|ui| {
            ui.text("选择对话").font_semibold().text_size(17);
            chip(ui, &format!("已选 {}", self.chosen.len()), TEAL, MINT);
            ui.spacer();
            if ui
                .button("清空选择")
                .small()
                .ghost()
                .disabled(self.chosen.is_empty())
                .clicked()
            {
                self.chosen.clear();
            }
        });
        ui.text_input(&mut self.query)
            .w_fill()
            .icon(I::Search)
            .placeholder("搜索对话标题或项目路径");
        let q = self.query.trim().to_lowercase();
        let rows: Vec<_> = if import {
            self.chats
                .iter()
                .enumerate()
                .filter(|(_, c)| Self::matches(&c.title, &c.cwd, &q))
                .map(|(i, c)| {
                    (
                        i,
                        c.title.clone(),
                        c.cwd.clone(),
                        format!("{} 条消息", c.messages.len()),
                    )
                })
                .collect()
        } else {
            d.cat
                .tasks
                .iter()
                .enumerate()
                .filter(|(_, t)| {
                    t.user == self.account && usable(t) && Self::matches(&t.title, &t.cwd, &q)
                })
                .map(|(i, t)| {
                    (
                        i,
                        t.title.clone(),
                        t.cwd.clone(),
                        date(t.updated, "%m-%d %H:%M"),
                    )
                })
                .collect()
        };
        let hidden = self.hidden(d);
        if !hidden.is_empty() {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                ui.text(format!("已选中 {} 条隐藏对话，请先核对", hidden.len()))
                    .text_size(13)
                    .text_color(c(ORANGE));
                ui.spacer();
                if ui.button("显示全部").small().outline().clicked() {
                    self.query.clear();
                }
                if ui.button("取消隐藏项勾选").small().outline().clicked() {
                    self.chosen.retain(|i| !hidden.contains(i));
                }
            });
        }
        let mut all = !rows.is_empty() && rows.iter().all(|(i, ..)| self.chosen.contains(i));
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            if ui
                .checkbox(&mut all, format!("全选当前结果  {}", rows.len()))
                .disabled(rows.is_empty())
                .changed()
            {
                for (i, ..) in &rows {
                    if all {
                        self.chosen.insert(*i);
                    } else {
                        self.chosen.remove(i);
                    }
                }
            }
            ui.spacer();
            if !import {
                ui.text("仅显示有记录的普通任务")
                    .text_size(12)
                    .text_color(c(MUTED));
            }
        });
        line(ui);
        if rows.is_empty() {
            ui.column().fill().center().children(|ui| {
                note(ui, "没有符合条件的对话");
            });
            return;
        }
        ui.key(("export", self.account.clone(), q), |ui| {
            let (_, list) = ui
                .scroll()
                .fill()
                .scrollbar_gutter()
                .children_with_response(|ui| {
                    for (idx, title, cwd, a) in rows {
                        ui.key(idx, |ui| {
                            let mut on = self.chosen.contains(&idx);
                            ui.row()
                                .w_fill()
                                .py(11)
                                .px(8)
                                .items_center()
                                .gap(9)
                                .bg(c(if on { FOCUS } else { WHITE }))
                                .children(|ui| {
                                    if ui.checkbox(&mut on, "").aria_label(&title).changed() {
                                        if on {
                                            self.chosen.insert(idx);
                                        } else {
                                            self.chosen.remove(&idx);
                                        }
                                    }
                                    ui.column().w_fill().gap(4).children(|ui| {
                                        ui.text(title).truncate().w_fill().font_medium();
                                        ui.text(cwd)
                                            .text_size(12)
                                            .w_fill()
                                            .truncate()
                                            .text_color(c(MUTED));
                                    });
                                    ui.text(a).text_size(12).text_color(c(MUTED));
                                    if reader::button(ui, true, ui.window_size().0 < 1100.) {
                                        if import {
                                            d.read_package(&self.chats[idx], Origin::Port(idx));
                                        } else {
                                            d.read_local(
                                                d.cat.tasks[idx].clone(),
                                                Origin::Port(idx),
                                            );
                                        }
                                    }
                                });
                            line(ui);
                        });
                    }
                });
            d.preview_position(ui, &list);
        });
    }
    pub(super) fn run(&mut self, d: &mut Desk) {
        if !self.hidden(d).is_empty() {
            d.notice = Some((true, "请先显示全部对话或取消隐藏项勾选。".into()));
            return;
        }
        if self.mode == Mode::Export && self.format == Format::Wbe && self.password != self.confirm
        {
            d.notice = Some((true, "两次输入的密码不一致。".into()));
            return;
        }
        if self.mode == Mode::Import {
            if self.chats.is_empty() {
                let path = PathBuf::from(self.path.trim().trim_matches('"'));
                let password = std::mem::take(&mut self.password);
                d.start(true, move |_, tx| {
                    let _ = tx.send(Event::Progress("正在解密并校验对话包…".into()));
                    Ok(Outcome::Loaded(read_wbe(&path, &password)?))
                });
            } else {
                let selected: Vec<_> = self
                    .chosen
                    .iter()
                    .filter_map(|i| self.chats.get(*i).cloned())
                    .collect();
                if self.format == Format::Wbe {
                    d.set_plan(Plan::import(&d.cat, &self.account, &selected, &self.dir));
                } else {
                    let format = self.format;
                    let path = format.path(&self.path);
                    d.start(true, move |_, tx| {
                        let _ = tx.send(Event::Progress(format!("正在生成{}…", format.label())));
                        Ok(Outcome::Documents(documents::export(
                            format, &path, &selected,
                        )?))
                    });
                }
            }
            return;
        }
        let tasks = self
            .chosen
            .iter()
            .filter_map(|&i| {
                d.cat
                    .tasks
                    .get(i)
                    .filter(|t| t.user == self.account && usable(t))
                    .cloned()
            })
            .collect::<Vec<_>>();
        let mode = self.mode;
        let format = self.format;
        let client = self.client;
        let favorite = self.favorite;
        let dir = self.dir.clone();
        let path = self.format.path(&self.path);
        let password = self.password.clone();
        let html = self.html;
        d.start(true, move |store, tx| {
            if mode == Mode::Export && format == Format::Html && (html.steps || html.images) {
                return Ok(Outcome::Documents(documents::local_html(
                    &store,
                    &tasks,
                    &path,
                    html,
                    |msg| {
                        let _ = tx.send(Event::Progress(msg));
                    },
                )?));
            }
            let chats = store.collect_chats(&tasks, |msg| {
                let _ = tx.send(Event::Progress(msg));
            })?;
            if mode == Mode::Export && format != Format::Wbe {
                let _ = tx.send(Event::Progress(format!("正在生成{}…", format.label())));
                return Ok(Outcome::Documents(documents::export(
                    format, &path, &chats,
                )?));
            }
            let delivery = if mode == Mode::Export {
                let _ = tx.send(Event::Progress("正在压缩并回读校验对话包…".into()));
                let n = chats.len();
                let count = chats.iter().map(|v| v.messages.len()).sum::<usize>();
                if path.file_name().is_none() || path.is_dir() {
                    return Err(anyhow::anyhow!("请填写 .wbe 文件名"));
                }
                write_wbe(&path, chats, &password)?;
                Delivery {
                    backup: None,
                    receipts: vec![Receipt {
                        title: format!(
                            "{n} 个对话 · {count} 条消息 · {}",
                            if password.is_empty() {
                                "未加密"
                            } else {
                                "AES-256 已加密"
                            }
                        ),
                        session_id: String::new(),
                        cwd: PathBuf::new(),
                        path,
                    }],
                }
            } else {
                let client = client.ok_or_else(|| anyhow::anyhow!("请选择目标客户端"))?;
                let _ = tx.send(Event::Progress(
                    if client.database() {
                        "正在备份目标客户端数据并创建会话…"
                    } else {
                        "正在创建独立的本地会话…"
                    }
                    .into(),
                ));
                client.export(&store, &chats, &dir, favorite)?
            };
            Ok(Outcome::Delivered(delivery))
        });
    }
    fn document_results(&self, d: &mut Desk, ui: &mut Ui) -> bool {
        let doubao = self.format == Format::Doubao;
        let mut keep = true;
        ui.column().fill().px(38).py(28).gap(16).children(|ui|{
            ui.row().w_fill().gap(10).items_center().children(|ui|{
                glyph(ui,I::ShieldCheck,24,TEAL);
                let title=if doubao {format!("豆包续聊文件已保存 · {} 份",self.receipts.len())}else{"HTML 单文件已保存".to_owned()};
                ui.text(title).font_bold().text_size(22);
                ui.spacer();
                if doubao {
                    if ui.button("复制续聊提示").outline().icon(I::Copy).clicked() {
                        ui.copy_text(documents::DOUBAO_PROMPT);
                        d.notice=Some((false,"已复制提示语，可配合 TXT 附件使用。".into()));
                    }
                    if ui.button("打开豆包").outline().icon(I::ArrowUpRight).clicked()
                      && let Err(e)=open_target(std::ffi::OsStr::new("https://www.doubao.com/chat/")){d.notice=Some((true,e.to_string()));}
                }
                if ui.button("完成").primary().clicked(){keep=false;d.notice=None;}
            });
            notice(ui, if doubao {"文件仅保存在本机。点击“复制全文”，在豆包新对话中粘贴并确认发送。内容较长时可上传 TXT，配合续聊提示使用。"}else{"可在浏览器中离线阅读。请核对导出数量和敏感内容，折叠的记录也能被其他人看到。"},false);
            ui.scroll().fill().scrollbar_gutter().children(|ui|{
                for (index,r) in self.receipts.iter().enumerate(){
                    ui.key(r.path.clone(),|ui|{
                        ui.column().w_fill().gap(8).py(12).children(|ui|{
                            ui.row().w_fill().items_center().gap(8).children(|ui|{
                                ui.text(&r.title).font_semibold().truncate().w_fill().tooltip(&r.title);
                                if let Some(body)=self.copies.get(index) {
                                    if ui.button("复制全文").small().primary().icon(I::Copy).clicked(){
                                        ui.copy_text(body);
                                        d.notice=Some((false,"已复制当前对话与续聊提示，请在豆包确认发送。".into()));
                                    }
                                }else if !doubao && ui.button("打开网页").primary().small().icon(I::ArrowUpRight).clicked(){
                                    if !r.path.is_file() || plain(&r.path).is_err() {d.notice=Some((true,"导出的网页已被移动或删除。".into()));}
                                    else if let Err(e)=open_target(r.path.as_os_str()){d.notice=Some((true,e.to_string()));}
                                }
                                if ui.button("打开文件夹").small().outline().icon(I::FolderOpen).clicked() && let Some(parent)=r.path.parent(){d.open(parent);}
                            });
                            ui.text(r.path.display()).w_fill().text_color(c(MUTED)).selectable().text_size(12);
                        });line(ui);
                    });
                }
            });
        });
        keep
    }
    fn results(&mut self, d: &mut Desk, ui: &mut Ui) -> bool {
        if self.mode != Mode::Clients && self.format != Format::Wbe {
            return self.document_results(d, ui);
        }

        let mut keep = true;
        ui.column().fill().px(42).py(32).gap(18).children(|ui|{
            ui.row().w_fill().gap(10).items_center().children(|ui|{
                glyph(ui,I::ShieldCheck,24,TEAL);
                ui.text(if let Some(c)=self.client {format!("已导出到 {} · {} 个对话",c.name(),self.receipts.len())}else{"对话包已保存".into()}).font_bold().text_size(23);
                ui.spacer();
                if ui.button(if self.review.is_some(){"确认结果并管理备份"}else{"完成"}).primary().clicked(){
                    if let Some(h)=self.review.take(){d.dialog=Some(Dialog::Review(h));}
                    keep=false;
                }
            });
            notice(ui,match self.client {
                None=>"将 .wbe 文件复制到目标设备，在管理器点击“导入对话”。如果设置了密码，请通过其他方式单独传递密码。",
                Some(Client::MiniMax)=>"在项目目录运行下方命令。请先核对标题、消息和模型，再确认是否保留备份。",
                Some(Client::Pi)=>"在项目目录运行下方命令恢复会话，也可使用 pi -r 按标题查找。首次续聊前请选择可用模型。",
                Some(Client::Kimi)=>"在项目目录使用新版 Kimi Code CLI 打开会话。首次续聊请先选择模型，也可以在命令后加 --model 模型别名。",
                Some(Client::Qoder)=>"请在对应目录登录 Qoder CLI 后运行下方命令。此会话保存在 CLI，独立于 IDE 聊天列表。",
                Some(Client::Trae)=>"请在对应目录登录 TRAE CLI 后运行下方命令。列表可能显示首条提问，可按会话编号核对。",
                Some(Client::Codex)=>"在项目目录运行下方命令。列表可能显示首条提问，可按会话编号核对。",
                Some(Client::ZCode)=>"重新打开 ZCode，进入对应项目，在任务列表中按标题查找。需要区分同名任务时，可核对下方会话编号。",
                Some(Client::Harness)=>"重新打开 DeepSeek Harness，进入对应项目，在历史会话中按标题查找。下方列出了会话编号和文件位置。",
                Some(Client::OpenCode)=>"在对应目录运行下方命令，或在 OpenCode 的会话列表中按标题查找。首次继续前请选好可用模型。",
                Some(Client::Claude)=>"请在对应项目目录打开 Claude Code 并运行下方继续命令。未自动发送消息。",
            },false);
            ui.scroll().fill().scrollbar_gutter().children(|ui| {
                for r in &self.receipts {
                    ui.key((r.path.clone(),r.session_id.clone()),|ui| {
                        ui.column().w_fill().gap(8).py(13).children(|ui|{
                            ui.row().w_fill().gap(8).items_center().children(|ui|{
                                ui.text(&r.title).w_fill().truncate().font_semibold();
                                if ui.button("打开文件夹").outline().small().icon(I::FolderOpen).clicked() && let Some(p)=r.path.parent(){d.open(p);}
                            });
                            if let Some(client)=self.client {
                                let command=client.resume_command(&r.session_id);
                                let copy_label=if command.is_some(){"复制继续命令"}else{"复制会话编号"};
                                let text=command.as_ref().unwrap_or(&r.session_id);
                                ui.text(r.cwd.display()).w_fill().text_color(c(MUTED)).selectable().text_size(13);
                                ui.row().w_fill().bg(c(PAPER)).rounded(6).p(10).items_center().gap(12).children(|ui|{
                                    ui.text(text).w_fill().selectable();
                                    if ui.button(copy_label).icon(I::Copy).small().outline().clicked(){ui.copy_text(text);d.notice=Some((false,format!("已{copy_label}。")));}
                                });
                            }
                            ui.text(r.path.display()).w_fill().selectable().text_color(c(MUTED)).text_size(12);
                        });line(ui);
                    });
                }
            });
        });
        keep
    }
    pub(super) fn show(&mut self, d: &mut Desk, ui: &mut Ui) -> bool {
        if !self.receipts.is_empty() {
            return self.results(d, ui);
        }
        let mut keep = true;
        let loading = self.mode == Mode::Import && self.chats.is_empty();
        ui.column().fill().px(30).py(17).gap(14).children(|ui|{
            ui.row().w_fill().gap(14).items_center().children(|ui|{
                if ui.button("返回").icon(I::ArrowLeft).ghost().clicked(){keep=false;d.notice=None;}
                ui.text(self.mode.title()).font_bold().text_size(22);ui.spacer();
                if self.mode==Mode::Export && ui.button("迁移到本机客户端").outline().small().clicked(){self.mode=Mode::Clients;self.format=Format::Wbe;self.available=Client::ALL.map(Client::installed);self.password=Default::default();self.confirm=Default::default();}
                chip(ui,if self.mode==Mode::Clients{"本机迁移"}else{self.format.label()},TEAL,MINT);
            });
            line(ui);
            if loading {
                ui.column().fill().center().children(|ui|{ui.column().w(510).gap(14).children(|ui| {
                    self.picker(ui);
                    notice(ui,"读取后可导入到本机账号，也可直接生成 HTML 或豆包续聊文件。读取文件不会修改任务。",false);
                });});
            } else {
                ui.row().fill().gap(24).items_start().children(|ui|{
                    ui.column().fill().gap(10).children(|ui| { self.choices(d,ui); });
                    vertical(ui);
                    let width=if ui.window_size().0<1100.{340}else{392};ui.column().w(width).h_fill().children(|ui|{
                        ui.scroll().fill().gap(if self.mode==Mode::Clients{7}else{11}).scrollbar_gutter().children(|ui|{
                            match self.mode {
                                Mode::Export=>{self.accounts(d,ui);self.formats(ui);self.picker(ui);}
                                Mode::Clients=>{self.accounts(d,ui);self.targets(ui);if self.mode==Mode::Clients{self.directory(ui);}}
                                Mode::Import=>{
                                    ui.row().w_fill().items_center().gap(8).children(|ui|{
                                        let source=if self.format==Format::Wbe{&self.path}else{&self.source};
                                        ui.text(Path::new(source).file_name().unwrap_or_default().to_string_lossy()).truncate().w_fill().text_color(c(MUTED));
                                        if ui.button("更换文件").outline().small().clicked(){self.chats.clear();self.chosen.clear();self.path.clear();self.source.clear();self.format=Format::Wbe;self.query.clear();self.dir.clear();}
                                    });
                                    if self.chats.is_empty() {return;}
                                    self.formats(ui);
                                    if self.format==Format::Wbe {self.accounts(d,ui);self.directory(ui);}
                                    else{self.picker(ui);}
                                }
                            }
                        });
                    });
                });
            }
            line(ui);
            ui.row().w_fill().gap(16).items_center().children(|ui|{
                note(ui,match self.mode {
                    Mode::Clients=>"仅复制用户和助手的文字及代码。目标客户端将以明文保存，会话独立，原任务保留。",
                    _ if self.format==Format::Doubao=>"本机生成续聊文本，不自动上传，也不改写豆包历史。",
                    _ if self.format==Format::Html=>"所有对话保存在一份 HTML 中，不加载外部资源。",
                    Mode::Export=>"仅包含对话文字、代码、标题、时间和项目路径。请妥善保管，正文中可能含敏感信息。",
                    Mode::Import=>"只导入文字对话。请仅使用可信的对话包，导入前会自动备份。",
                });
                let documents=self.mode!=Mode::Clients && self.format!=Format::Wbe;
                let disabled=!self.hidden(d).is_empty() || if loading { self.path.trim().is_empty() }
                    else if documents { self.chosen.is_empty() || self.path.trim().is_empty() || (self.mode==Mode::Export && self.account.is_empty()) }
                    else {self.chosen.is_empty() || self.account.is_empty() || match self.mode {
                        Mode::Import=>self.chats.is_empty(),Mode::Export=>self.path.trim().is_empty() || self.password!=self.confirm,
                        Mode::Clients=>self.client.is_none(),
                    }};
                let action=match self.mode {
                    Mode::Import if loading=>"读取对话包",
                    Mode::Clients if self.client.is_some_and(Client::database)=>"备份并导出",
                    Mode::Clients=>"导出到本机",
                    _ if self.format==Format::Html=>"导出 HTML",
                    _ if self.format==Format::Doubao=>"导出到豆包",
                    Mode::Import=>"预览导入",
                    Mode::Export=>"导出 .wbe",
                };
                if ui.button(action).primary().icon_end(I::ArrowRight).disabled(disabled).clicked(){self.run(d);}
            });
        });
        keep
    }
}
