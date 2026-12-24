// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! Build a single self-contained HTML document, one checked local history at a time.
use super::*;
use crate::{
    catalog::{Store, Task},
    exchange::{
        activity::{Activity, Group, Picture, State},
        validate_content,
    },
};
use std::collections::BTreeMap;

#[derive(Default, Clone, Copy)]
pub struct HtmlOptions {
    pub images: bool,
    pub steps: bool,
}

pub fn local_html(
    store: &Store,
    tasks: &[Task],
    path: &Path,
    options: HtmlOptions,
    progress: impl Fn(String),
) -> Result<Documents> {
    validate_path(path, Format::Html)?;
    ensure!(!path.try_exists()?, "文件已存在，请换一个文件名");
    ensure!((1..=1000).contains(&tasks.len()), "请选择 1 至 1000 个对话");
    let mut page = Archive::default();
    let mut size = 0usize;
    for (i, task) in tasks.iter().enumerate() {
        ensure!(
            task.user == tasks[0].user && !task.removed && !task.auto,
            "请选择同一账号下的普通任务"
        );
        progress(format!("正在整理网页  {} / {}", i + 1, tasks.len()));
        let (chat, history) = store.preview_chat(task)?;
        validate_content(std::slice::from_ref(&chat), false)?;
        size += chat.messages.iter().map(|m| m.text.len()).sum::<usize>();
        ensure!(size <= 128 * 1024 * 1024, "对话文字超过 128 MB，请分批导出");
        ensure!(
            !chat.messages.is_empty()
                || history
                    .groups
                    .values()
                    .any(|g| options.steps && !g.steps.is_empty()
                        || options.images && !g.images.is_empty()),
            "“{}”没有所选类型的内容，请查看预览并调整导出选项",
            chat.title
        );
        page.add(&chat, Some(&history), options)?;
    }
    page.save(path)
}

const MAX_HTML: usize = 256 * 1024 * 1024;
const MAX_IMAGES: usize = 96 * 1024 * 1024;
#[derive(Default)]
pub(super) struct Archive {
    nav: String,
    body: String,
    chats: usize,
    messages: usize,
    pictures: usize,
    skipped: usize,
    steps: usize,
    image_bytes: usize,
}
impl Archive {
    fn check_size(&self) -> Result<()> {
        ensure!(
            self.body.len() + self.nav.len() <= MAX_HTML,
            "网页过大，请分批导出或取消嵌入图片、执行记录"
        );
        Ok(())
    }
    fn embed(&mut self, pic: &Picture) -> Result<()> {
        ensure!(self.image_bytes < MAX_IMAGES, "已达图片总量限制");
        let bitmap = pic.load()?;
        let (w, h) = bitmap.size();
        // Keep the rendered pixels only. Do not expose EXIF, trailing bytes or filesystem URLs.
        ensure!(
            u64::from(w) * u64::from(h) <= 32 * 1024 * 1024,
            "图片尺寸过大"
        );
        let png = cpui::ClipboardImage::from_bitmap(&bitmap).context("图片转码失败")?;
        ensure!(
            png.png().len() <= MAX_IMAGES - self.image_bytes,
            "超过图片总量限制"
        );
        self.image_bytes += png.png().len();
        self.pictures += 1;
        write!(
            self.body,
            "<img loading=lazy decoding=async width={w} height={h} alt=会话图片 src=\"data:image/png;base64,"
        )?;
        STANDARD.encode_string(png.png(), &mut self.body);
        self.body.push_str("\">");
        Ok(())
    }
    fn gallery(&mut self, pictures: &[&Picture], step: Option<usize>, inline: bool) -> Result<()> {
        let open = if inline { " open" } else { "" };
        write!(self.body, "<details class=gallery{open}><summary>")?;
        if let Some(i) = step {
            write!(self.body, "步骤 {} 的图片", i + 1)?;
        } else {
            self.body.push_str("查看图片");
        }
        write!(
            self.body,
            " <span class=badge>{} 张</span></summary><div class=photos>",
            pictures.len()
        )?;
        for (i, pic) in pictures.iter().enumerate() {
            self.body.push_str("<figure>");
            if let Err(e) = self.embed(pic) {
                self.skipped += 1;
                self.body.push_str("<div class=missing>图片未嵌入 · ");
                let reason = e.to_string();
                text(
                    &mut self.body,
                    if e.is::<std::io::Error>() {
                        "文件无法读取"
                    } else {
                        &reason
                    },
                );
                self.body.push_str("</div>");
            }
            write!(
                self.body,
                "<figcaption><span>图 {}</span> <span class=filename>",
                i + 1
            )?;
            text(&mut self.body, &pic.name);
            self.body.push_str("</span></figcaption></figure>");
            self.check_size()?;
        }
        self.body.push_str("</div></details>");
        Ok(())
    }
    fn group(&mut self, g: &Group, options: HtmlOptions) -> Result<()> {
        let images = options.images && !g.images.is_empty();
        let steps = options.steps && !g.steps.is_empty();
        if !images && !steps {
            return Ok(());
        }
        self.body.push_str("<div class=activity>");
        // Results may arrive out of order. Use the call's step, never the first
        // image offset or the arrival order, and never guess an attachment's owner.
        let mut by_step = BTreeMap::<usize, Vec<&Picture>>::new();
        if images {
            let mut attachments = Vec::new();
            for pic in &g.images {
                if let Some(i) = pic.step.filter(|&i| i < g.steps.len()) {
                    by_step.entry(i).or_default().push(pic);
                } else {
                    attachments.push(pic);
                }
            }
            if !attachments.is_empty() {
                self.gallery(&attachments, None, false)?;
            }
        }
        if steps {
            self.steps += g.steps.len();
            write!(
                self.body,
                "<details class=run><summary>执行记录 <span class=badge>{} 步</span>",
                g.steps.len()
            )?;
            if !by_step.is_empty() {
                let count: usize = by_step.values().map(Vec::len).sum();
                write!(self.body, " <span class=badge>{count} 张图片</span>")?;
            }
            if g.failed > 0 {
                write!(self.body, " <span class=fail>{} 失败</span>", g.failed)?;
            }
            if g.unfinished > 0 {
                write!(
                    self.body,
                    " <span class=warn>{} 不完整</span>",
                    g.unfinished
                )?;
            }
            self.body.push_str("</summary><div class=steps>");
            for (i, step) in g.steps.iter().enumerate() {
                let (label, class) = match step.state {
                    State::Returned => ("已返回", "ok"),
                    State::Pending => ("未返回", "warn"),
                    State::Failed => ("失败", "fail"),
                    State::Interrupted => ("已中断", "warn"),
                    State::Orphan => ("仅有结果", "warn"),
                };
                write!(
                    self.body,
                    "<div class=step><details class=action><summary><span class=num>{:02}</span> <b>",
                    i + 1
                )?;
                text(&mut self.body, &step.name);
                self.body.push_str("</b>");
                if step.at > 0 {
                    write!(self.body, " <time>{}</time>", date(step.at, "%H:%M:%S"))?;
                }
                write!(
                    self.body,
                    " <span class={class}>{label}</span></summary><div class=detail><div class=bar>"
                )?;
                self.body
                    .push_str("<button class=copy type=button>复制详情</button></div><pre>");
                text(&mut self.body, &step.detail);
                self.body.push_str("</pre></div></details>");
                if let Some(pictures) = by_step.get(&i) {
                    self.gallery(pictures, Some(i), true)?;
                }
                self.body.push_str("</div>");
                self.check_size()?;
            }
            self.body.push_str("</div></details>");
        } else {
            // Images-only exports retain the source number without the tool or its arguments.
            for (i, pictures) in by_step {
                self.gallery(&pictures, Some(i), false)?;
            }
        }
        self.body.push_str("</div>");
        Ok(())
    }
    pub(super) fn add(
        &mut self,
        c: &Chat,
        history: Option<&Activity>,
        options: HtmlOptions,
    ) -> Result<()> {
        let i = self.chats;
        self.chats += 1;
        self.messages += c.messages.len();
        write!(self.nav, "<a href=\"#chat-{i}\"><span>")?;
        text(&mut self.nav, &c.title);
        write!(
            self.nav,
            "</span><small>{} · {} 条消息</small></a>",
            date(c.updated, "%Y-%m-%d"),
            c.messages.len()
        )?;
        write!(
            self.body,
            "<article id=chat-{i}><div class=meta>对话 {:02}　·　{}　·　{} 条消息</div><h1>",
            i + 1,
            if c.completed {
                "已完成"
            } else {
                "未完成"
            },
            c.messages.len()
        )?;
        text(&mut self.body, &c.title);
        write!(
            self.body,
            "</h1><div class=dates>创建于 {}　 更新于 {}</div>",
            date(c.created, "%Y-%m-%d %H:%M"),
            date(c.updated, "%Y-%m-%d %H:%M %:z")
        )?;
        for pos in 0..=c.messages.len() {
            if let Some(group) = history.and_then(|h| h.groups.get(&pos)) {
                self.group(group, options)?;
            }
            let Some(m) = c.messages.get(pos) else {
                break;
            };
            let (kind, role) = if m.role == Role::User {
                ("user", "用户")
            } else {
                ("assistant", "WorkBuddy 助手")
            };
            write!(
                self.body,
                "<section class={kind}><div class=byline><strong>{role}</strong><time>{}</time></div>",
                date(m.at, "%Y-%m-%d %H:%M:%S")
            )?;
            message(&mut self.body, &m.text);
            self.body.push_str("</section>");
            self.check_size()?;
        }
        self.body
            .push_str("<footer><a href=\"#top\">返回目录 ↑</a></footer></article>");
        Ok(())
    }
    pub(super) fn save(mut self, path: &Path) -> Result<Documents> {
        let mut summary = format!("{} 个对话 · {} 条消息", self.chats, self.messages);
        if self.steps > 0 {
            write!(summary, " · {} 步", self.steps)?;
        }
        if self.pictures > 0 {
            write!(summary, " · 已嵌入 {} 张", self.pictures)?;
        }
        if self.skipped > 0 {
            write!(summary, " · {} 张未嵌入", self.skipped)?;
        }
        let css = include_str!("../archive.css").replace("\r\n", "\n");
        let js = include_str!("../archive.js").replace("\r\n", "\n");
        let hash = |s: &str| STANDARD.encode(Sha256::digest(s.as_bytes()));
        let mut head = format!(
            r#"<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; base-uri 'none'; form-action 'none'; img-src data:; script-src 'sha256-{}'; style-src 'sha256-{}'"><title>WorkBuddy 对话存档</title><style>{css}</style></head><body><header id="top"><div class="brand"><b>W</b> WorkBuddy <span>对话存档</span></div><div class="tools"><button id="theme" type="button">切换明暗</button><button id="print" type="button">打印</button></div></header><div class="layout"><aside><label for="query">搜索存档</label><input id="query" type="search" placeholder="搜索标题和消息" autocomplete="off"><div class="summary" aria-live="polite" id="summary">{summary}</div>"#,
            hash(&js),
            hash(&css)
        );
        if self.steps > 0 || self.pictures + self.skipped > 0 {
            head.push_str("<div class=toggle><button id=expand type=button>展开各组</button><button id=collapse type=button>全部收起</button></div>");
        }
        head.push_str("<nav aria-label=对话目录>");
        head.push_str(&std::mem::take(&mut self.nav));
        head.push_str(
            "</nav></aside><main><p id=empty hidden>没有匹配的对话，请尝试其他关键词。</p>",
        );
        self.body
            .reserve_exact(head.len() + js.len() + crate::LICENSE.len() + 512);
        self.body.insert_str(0, &head);
        self.body.push_str("</main></div><details class=license><summary>网页阅读器许可 · GNU AGPL v3 · GitHub @nwdxlgzs</summary><p>© 2026 nwdxlgzs。可按 AGPL-3.0-only 修改和再分发本页阅读器。阅读器按现状提供，不附担保。此许可仅涉及阅读器代码，对话与附件保留原有权利。</p><pre>");
        text(&mut self.body, crate::LICENSE);
        self.body.push_str("</pre></details><script>");
        self.body.push_str(&js);
        self.body.push_str("</script></body></html>");
        self.check_size()?;
        publish_new(path, self.body.as_bytes())?;
        Ok(Documents {
            copies: vec![],
            files: vec![Receipt {
                title: summary,
                session_id: String::new(),
                cwd: PathBuf::new(),
                path: path.to_owned(),
            }],
        })
    }
}
#[cfg(test)]
mod tests;
