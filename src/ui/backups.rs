// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
use super::*;

#[derive(Clone)]
pub(super) enum Dialog {
    Review(History),
    Delete(History),
    Limit(usize, usize),
}
pub(super) enum Outcome {
    Conversation(Box<reader::Reader>),
    Loaded(Vec<crate::exchange::Chat>),
    Delivered(crate::clients::Delivery),
    Documents(crate::documents::Documents),
    Review(History, fs::File),
    Message(bool, String),
}
impl Outcome {
    pub(super) fn cleaned(mut text: String, report: Result<Cleanup>) -> Self {
        match report {
            Err(e) => Self::Message(
                true,
                format!("{text} 备份管理未完成，请检查备份列表。{e:#}"),
            ),
            Ok(report) => {
                if report.removed > 0 {
                    text.push_str(&format!(" 已清理 {} 份旧临时备份。", report.removed));
                }
                if let Some(first) = report.warnings.first() {
                    text.push_str(&format!(
                        " 有 {} 项清理未完成。{first}",
                        report.warnings.len()
                    ));
                }
                Self::Message(!report.warnings.is_empty(), text)
            }
        }
    }
}

fn summary(ui: &mut Ui, h: &History) {
    ui.column()
        .w_fill()
        .p(18)
        .gap(10)
        .rounded(10)
        .bg(c(PAPER))
        .children(|ui| {
            ui.row().w_fill().items_center().gap(9).children(|ui| {
                glyph(ui, if h.favorite { I::Star } else { I::Database }, 18, TEAL);
                ui.text(&h.label)
                    .font_semibold()
                    .text_size(16)
                    .truncate()
                    .w_fill();
                chip(
                    ui,
                    if h.favorite {
                        "收藏备份"
                    } else {
                        "临时备份"
                    },
                    TEAL,
                    MINT,
                );
            });
            ui.text(format!(
                "{}     {} 项任务     {} 个文件",
                date(h.at, "%Y-%m-%d %H:%M:%S"),
                h.count,
                h.files
            ))
            .text_color(c(MUTED))
            .text_size(13);
            ui.text(h.dir.display())
                .text_size(12)
                .text_color(c(MUTED))
                .selectable()
                .w_fill();
        });
}
impl Desk {
    fn change_limit(&mut self, n: usize) {
        self.dialog = None;
        let preview = self.history.clone();
        self.start(true, move |s, _| {
            let report = s.save_limit(n, &preview)?;
            Ok(Outcome::cleaned(
                format!("临时备份已设为保留最近 {n} 份。"),
                Ok(report),
            ))
        });
    }
    fn toggle_favorite(&mut self, h: &History) {
        let favorite = !h.favorite;
        match self.store.set_favorite(h, favorite) {
            Ok(()) => {
                self.reload();
                self.notice = Some((
                    false,
                    if favorite {
                        "已移至收藏备份，不会被自动清理。"
                    } else {
                        "已移回临时备份。下次清理将按原备份时间计算。"
                    }
                    .into(),
                ));
            }
            Err(e) => self.notice = Some((true, format!("收藏状态未更新。{e:#}"))),
        }
    }
    pub(super) fn backups(&mut self, ui: &mut Ui) {
        let fav = self.history.iter().filter(|v| v.favorite).count();
        let temp = self.history.len() - fav;
        let eligible = self
            .history
            .iter()
            .filter(|v| v.done && !v.favorite)
            .count();
        ui.column().fill().px(25).py(21).gap(14).children(|ui| {
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                ui.text("备份与撤销").text_size(23).font_bold();
                ui.spacer();
                if ui
                    .button("打开备份目录")
                    .icon(I::FolderOpen)
                    .outline()
                    .disabled(!self.store.backups.is_dir())
                    .clicked()
                {
                    self.open(&self.store.backups.clone())
                }
            });
            ui.row().w_fill().gap(10).items_center().children(|ui| {
                ui.row().w(315).children(|ui| {
                    ui.segmented(&mut self.favorites).w_fill().children(|s| {
                        s.item(false, format!("临时备份  {temp}")).icon(I::Clock);
                        s.item(true, format!("收藏备份  {fav}")).icon(I::Star);
                    });
                });
                ui.spacer();
                if !self.favorites {
                    ui.text("保留最近").text_size(13).text_color(c(MUTED));
                    ui.text_input(&mut self.limit_input).w(66).small();
                    ui.text("份").text_size(13).text_color(c(MUTED));
                    let apply = !self.limit_error
                        && self.limit_input == self.limit.to_string()
                        && eligible > self.limit;
                    if ui
                        .button(if apply {
                            "清理超额"
                        } else {
                            "保存设置"
                        })
                        .small()
                        .outline()
                        .clicked()
                    {
                        match parse_limit(&self.limit_input) {
                            Err(e) => self.notice = Some((true, e.to_string())),
                            Ok(n) if n < eligible => {
                                self.notice = None;
                                self.dialog = Some(Dialog::Limit(n, eligible - n));
                            }
                            Ok(n) => self.change_limit(n),
                        }
                    }
                } else {
                    chip(ui, "不计入临时备份上限", TEAL, MINT);
                }
            });
            if self.favorites {
                notice(
                    ui,
                    "收藏备份长期保留。取消收藏后，会按原来的备份时间排入临时列表。",
                    false,
                );
            } else if self.limit_error {
                notice(
                    ui,
                    "保留份数设置无法读取，自动清理已暂停。请重新保存设置。",
                    true,
                );
            } else {
                notice(
                    ui,
                    &format!(
                        "自动保留最近 {} 份临时备份。收藏和未提交的备份不参与清理。",
                        self.limit
                    ),
                    false,
                );
            }
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.text("最新在前")
                    .text_size(12)
                    .font_medium()
                    .text_color(c(MUTED));
                ui.text(self.store.backups.display())
                    .text_color(c(FAINT))
                    .text_size(12)
                    .w_fill()
                    .text_align(Align::End)
                    .truncate()
                    .selectable();
            });
            line(ui);
            let rows: Vec<_> = self
                .history
                .iter()
                .filter(|h| h.favorite == self.favorites)
                .cloned()
                .collect();
            if rows.is_empty() {
                ui.column().fill().center().gap(10).children(|ui| {
                    glyph(
                        ui,
                        if self.favorites { I::Star } else { I::Database },
                        36,
                        FAINT,
                    );
                    ui.text(if self.favorites {
                        "还没有收藏备份"
                    } else {
                        "还没有临时备份"
                    })
                    .font_semibold()
                    .text_size(17);
                    ui.text(if self.favorites {
                        "可以在执行前勾选收藏，也可以从临时列表中收藏。"
                    } else {
                        "修改任务时，程序会先备份数据库和关联文件。"
                    })
                    .text_color(c(MUTED))
                    .text_size(13);
                });
            } else {
                ui.key(("backup-list", self.favorites), |ui| {
                    ui.scroll().fill().scrollbar_gutter().children(|ui| {
                        for h in &rows {
                            ui.key(h.dir.clone(), |ui| {
                                ui.row()
                                    .w_fill()
                                    .items_center()
                                    .gap(8)
                                    .py(13)
                                    .children(|ui| {
                                        glyph(
                                            ui,
                                            if h.favorite { I::Star } else { I::Database },
                                            18,
                                            if h.favorite { ORANGE } else { TEAL },
                                        );
                                        ui.column().w_fill().gap(5).children(|ui| {
                                            ui.text(if h.done {
                                                h.label.clone()
                                            } else {
                                                format!("{} · 未提交或异常", h.label)
                                            })
                                            .font_semibold()
                                            .text_color(c(if h.done { INK } else { ORANGE }))
                                            .truncate()
                                            .w_fill();
                                            ui.text(format!(
                                                "{}    {} 项任务    {} 个文件",
                                                date(h.at, "%Y-%m-%d %H:%M:%S"),
                                                h.count,
                                                h.files
                                            ))
                                            .text_color(c(MUTED))
                                            .text_size(12)
                                            .w_fill()
                                            .truncate();
                                        });
                                        if ui.button("打开").small().ghost().clicked() {
                                            self.open(&h.dir)
                                        }
                                        if ui
                                            .button("校验")
                                            .small()
                                            .outline()
                                            .disabled(!h.done)
                                            .clicked()
                                        {
                                            self.work(Some(h.dir.clone()));
                                        }
                                        if ui
                                            .button("撤销")
                                            .icon(I::Undo)
                                            .small()
                                            .outline()
                                            .disabled(!h.undoable)
                                            .clicked()
                                        {
                                            let res = self.store.undo_plan(h, &self.cat);
                                            self.set_plan(res);
                                        }
                                        if ui
                                            .button(if h.favorite {
                                                "取消收藏"
                                            } else {
                                                "收藏"
                                            })
                                            .icon(I::Star)
                                            .small()
                                            .outline()
                                            .disabled(!h.done)
                                            .clicked()
                                        {
                                            self.toggle_favorite(h);
                                        }
                                        if ui
                                            .button("删除")
                                            .icon(I::Trash)
                                            .small()
                                            .ghost()
                                            .disabled(!h.done)
                                            .clicked()
                                        {
                                            self.notice = None;
                                            self.dialog = Some(Dialog::Delete(h.clone()));
                                        }
                                    });
                                line(ui);
                            });
                        }
                    });
                });
            }
        });
    }
    pub(super) fn finish_review(&mut self, h: History, choice: Disposition, inspect: bool) {
        if choice == Disposition::Delete && (!self.result_ok || h.favorite) {
            return;
        }
        let Some(guard) = self.review_lock.take() else {
            return;
        };
        self.dialog = None;
        self.result_ok = false;
        self.favorites = h.favorite || choice == Disposition::Favorite;
        if inspect {
            self.port = None;
            self.navigate(Page::History);
        }
        self.start(true,move |store,_|{
            let result=store.finish_reserved(&h,choice,guard);
            if result.is_err() {
                return Ok(Outcome::cleaned(format!("{}已完成，无需重复执行。",h.label),result));
            }
            let text=if inspect {
                if h.undoable {"已收藏本次备份。请先检查任务，如需撤销，请退出 WorkBuddy 后点击对应记录的“撤销”。"}
                else {"已收藏本次备份。可以打开目录或校验备份，核对当前任务。"}
            } else if choice==Disposition::Delete {"已删除本次备份，任务保持不变。"}
            else if h.favorite || choice==Disposition::Favorite {"已保留本次收藏备份。"}
            else {"已保留本次临时备份。"};
            Ok(Outcome::cleaned(text.into(),result))
        });
    }
    pub(super) fn backup_dialog(&mut self, ui: &mut Ui, dialog: Dialog) {
        ui.column().fill().center().children(|ui| {
            ui.column().w(660).gap(17).children(|ui| {
                match dialog {
                    Dialog::Review(h) => {
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            glyph(ui,I::ShieldCheck,20,TEAL);
                            ui.text(format!("已完成 · {}    共 {} 项",h.label,h.count)).font_semibold().text_color(c(TEAL));
                        });
                        ui.text("操作结果是否正常？").text_size(24).font_bold();
                        ui.text(if h.label.starts_with("导出到 ") {"请打开目标客户端核对会话。暂时无法确认时，可保留本次表快照。"}else{"现在可以打开 WorkBuddy 核对任务。暂时无法确认时，可以先保留备份。"}).w_fill().text_color(c(MUTED));
                        summary(ui,&h);
                        if h.favorite {
                            notice(ui,"本次备份已提前收藏，不会自动清理。如需删除，请前往收藏备份列表。",false);
                        } else {
                            ui.column().w_fill().gap(7).children(|ui| {
                                ui.checkbox(&mut self.result_ok,"我已确认操作结果正常");
                                note(ui,"勾选后可以立即删除本次备份。删除无法恢复，之后也无法通过这份备份撤销操作。");
                            });
                        }
                        line(ui);
                        ui.row().w_fill().gap(10).items_center().children(|ui| {
                            if ui.button(if h.favorite {"异常，查看备份"} else {"异常，收藏并检查"}).icon(I::Alert).ghost().clicked(){self.finish_review(h.clone(),Disposition::Favorite,true);}
                            ui.spacer();
                            if !h.favorite {
                                if ui.button("删除本次备份").danger().disabled(!self.result_ok).clicked(){self.finish_review(h.clone(),Disposition::Delete,false);}
                                if ui.button("收藏备份").icon(I::Star).outline().clicked(){self.finish_review(h.clone(),Disposition::Favorite,false);}
                            }
                            if ui.button(if h.favorite {"正常，保留收藏"}else{"保留临时备份"}).primary().clicked(){self.finish_review(h.clone(),Disposition::Keep,false);}
                        });
                    }
                    Dialog::Delete(h) => {
                        ui.text(if h.favorite {"确定永久删除这份收藏备份？"}else{"确定永久删除这份临时备份？"}).font_bold().text_size(23);
                        summary(ui,&h);
                        notice(ui,"只删除上面这份备份，当前任务保持不变。删除无法恢复，之后也无法通过这份备份撤销操作。",true);
                        ui.row().w_fill().items_center().gap(12).children(|ui| {
                            ui.spacer();
                            if ui.button("取消").outline().clicked(){self.dialog=None;}
                            if ui.button("永久删除").icon(I::Trash).danger().clicked(){
                                self.dialog=None;
                                self.start(true,move |s,_|{s.delete_backup(&h)?;Ok(Outcome::Message(false,"已删除所选备份，任务保持不变。".into()))});
                            }
                        });
                    }
                    Dialog::Limit(n,excess) => {
                        ui.text(format!("只保留最近 {n} 份临时备份？")).font_bold().text_size(23);
                        notice(ui,&format!("保存后将立即清理最早的 {excess} 份临时备份。删除无法恢复，收藏备份和未提交的记录将保留。"),true);
                        ui.row().w_fill().items_center().gap(12).children(|ui| {
                            ui.spacer();
                            if ui.button("取消").outline().clicked(){self.dialog=None;}
                            if ui.button("保存并清理").danger().clicked(){self.change_limit(n);}
                        });
                    }
                }
            });
        });
    }
}
