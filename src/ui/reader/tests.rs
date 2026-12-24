// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
use super::*;
use crate::ui::layout_tests::{example, snapshot, wait_for_job};
use cpui::{Context, Key, Offscreen};
pub(super) fn sample() -> Chat {
    let mut chat = crate::tests::sample_chat();
    chat.title = "设计星空观测站的横幅".into();
    chat.cwd = "D:/示例/演示项目/观测站展示".into();
    chat.created = 1704103200000;
    chat.messages.clear();
    for (i,text) in ["为虚构的星空观测站画一张横幅。山脊上放两座圆顶，右上角挂一弯新月。",
        "我把观测站放在左侧，让右上角的新月和两座圆顶保持平衡。星空用深蓝色，窗户用暖黄色。\n```js\nconst palette = { sky: '#16294e', light: '#ffd887' };\nconst banner = { width: 960, height: 400 };\n```",
        "观测站上方能加一颗流星吗？",
        "加好了。流星从左上方划向山顶，光迹在圆顶上方结束。",
        "再做一张适合放在卡片里的缩略图。"].into_iter().enumerate(){
            chat.messages.push(Message{role:if i%2==0{Role::User}else{Role::Assistant},at:chat.created+i as i64*62000,text:text.into()});
    }
    chat.updated = chat.messages.last().unwrap().at;
    chat
}
#[test]
fn preview_screens() {
    let mut d = example();
    d.reader = Some(Box::new(Reader::new(
        sample(),
        Origin::Main("demo".into()),
        "模拟账号 A   ···000001".into(),
        "未完成",
    )));
    snapshot(&mut d, "conversation", 1250, 798);
    snapshot(&mut d, "conversation-small", 990, 610);
    let r = d.reader.as_mut().unwrap();
    r.query = "观测站".into();
    r.search();
    r.select_result(2);
    snapshot(&mut d, "conversation-search", 990, 610);
    let mut empty = sample();
    empty.messages.clear();
    d.read_package(&empty, Origin::Review);
    snapshot(&mut d, "conversation-empty", 990, 610);
}
#[test]
fn long_text_search_and_copy() {
    let mut chat = sample();
    chat.messages[1].text = format!(
        "{}Only.[Here]{}",
        "🌙 观测站\n".repeat(5000),
        "星".repeat(5000)
    );
    chat.messages.extend((0..65).map(|i| Message {
        role: Role::User,
        at: chat.updated,
        text: format!("第{i}次追问"),
    }));
    let mut r = Reader::new(chat, Origin::Review, "WBE".into(), "未完成");
    let mut rebuilt = vec![String::new(); r.chat.messages.len()];
    for page in &r.pages {
        assert!(page.len() <= 20 && page.iter().map(|p| p.span.len()).sum::<usize>() <= 24576);
        for p in page {
            rebuilt[p.index].push_str(&r.chat.messages[p.index].text[p.span.clone()]);
        }
    }
    for (s, m) in rebuilt.iter().zip(&r.chat.messages) {
        assert_eq!(s, &m.text);
    }
    r.query = "only.[here]".into();
    r.search();
    assert_eq!(r.results.len(), 1);
    assert_eq!(r.active, 1);
    assert!(r.page > 0);
    assert!(
        r.pages[r.page][r.jump.unwrap()]
            .span
            .contains(&r.results[0].1)
    );
    r.query = "没有这条消息".into();
    r.search();
    assert!(r.results.is_empty());
    r.query.clear();
    r.search();
    assert_eq!(r.results.len(), 70);
    r.go(r.pages.len() - 1, true);
    assert_eq!(r.active, 69);
    let text = transcript(&r.chat);
    assert!(text.contains(&r.chat.messages[1].text));
    assert!(text.ends_with("第64次追问"));
    assert!(!text.contains(&r.chat.cwd));
}
#[test]
fn local_preview_readonly_and_stale() -> Result<()> {
    let (_tmp, store, user, _, id) = crate::tests::fixture()?;
    let mut d = Desk::new(store.clone());
    d.switch(user.clone());
    let t = d.cat.tasks.iter().find(|t| t.id == id).unwrap().clone();
    let path = t.log.as_ref().unwrap();
    let input = fs::read(path)?;
    d.query = "观测站".into();
    d.read_local(t.clone(), Origin::Main(id.clone()));
    wait_for_job(&mut d);
    let r = d.reader.take().unwrap();
    assert_eq!(r.chat.messages.len(), 1);
    assert_eq!(r.chat.messages[0].text, "test");
    assert!(!transcript(&r.chat).contains("fixture-private-memory"));
    assert_eq!(d.query, "观测站");
    assert!(d.selection.is_empty());
    assert_eq!(fs::read(path)?, input);
    assert!(!store.backups.exists());
    assert_eq!(
        store
            .scan()?
            .tasks
            .iter()
            .find(|s| s.id == id)
            .unwrap()
            .stamp,
        t.stamp
    );
    let mut wrong = t.clone();
    wrong.user = uid();
    assert!(store.preview_chat(&wrong).is_err());
    let db = store.open(true)?;
    db.execute(
        "UPDATE sessions SET deleted_at=1,is_background_automation=1,unread=1 WHERE id=?",
        [&id],
    )?;
    assert!(store.preview_chat(&t).is_err());
    let t = store
        .scan()?
        .tasks
        .into_iter()
        .find(|t| t.id == id)
        .unwrap();
    assert!(t.unread && t.removed && t.auto);
    assert_eq!(store.preview_chat(&t)?.0, r.chat);
    assert!(
        store
            .collect_chats(std::slice::from_ref(&t), |_| {})
            .is_err()
    );
    assert!(
        store
            .scan()?
            .tasks
            .iter()
            .find(|s| s.id == id)
            .unwrap()
            .unread
    );
    fs::write(path, b"changed")?;
    assert!(store.preview_chat(&t).is_err());
    Ok(())
}
pub(super) fn click(
    ctx: &mut Context,
    screen: &mut Offscreen,
    d: &mut Desk,
    x: f32,
    y: f32,
) -> Option<String> {
    ctx.input.pointer = Some((x, y));
    ctx.frame(screen, d);
    ctx.input.pressed = true;
    ctx.input.down = true;
    let press = ctx.frame(screen, d).clipboard;
    ctx.input.released = true;
    ctx.input.down = false;
    ctx.frame(screen, d).clipboard.or(press)
}
#[test]
fn click_html_options_and_export_local_activity() -> Result<()> {
    use crate::documents::Format;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde_json::json;
    let (tmp, store, user, _, id) = crate::tests::fixture()?;
    let task = store
        .scan()?
        .tasks
        .into_iter()
        .find(|t| t.id == id)
        .unwrap();
    let log = task.log.unwrap();
    let mut content = fs::read_to_string(&log)?;
    content.push('\n');
    content.push_str(&json!({"type":"function_call","name":"InspectScene","callId":"s","arguments":{"scene":"demo"}}).to_string());
    content.push('\n');
    content.push_str(&json!({"type":"function_call_result","callId":"s","output":[{"type":"image","data":STANDARD.encode(include_bytes!("../../../assets/app.png"))}]}).to_string());
    fs::write(&log, &content)?;
    let mut desk = Desk::new(store.clone());
    desk.switch(user);
    desk.select(&id, true);
    desk.begin_port(Mode::Export);
    let target = tmp.path().join("archive.html");
    let port = desk.port.as_mut().unwrap();
    port.choose_format(Format::Html);
    port.path = target.display().to_string();
    assert!(!port.html.images && !port.html.steps);
    let fonts = with_fonts(cpui::Options::new("WorkBuddy")).fonts;
    let mut screen = Offscreen::with_fonts(990., 610., 1., &fonts).unwrap();
    let mut ctx = Context::new(theme());
    for _ in 0..3 {
        ctx.frame(&mut screen, &mut desk);
    }
    // Font metrics and wrapping vary. Use the on-screen control bounds.
    let click_control =
        |ctx: &mut Context, screen: &mut Offscreen, desk: &mut Desk, label: &str| {
            let tree = ctx.accessibility();
            let bounds = tree
                .nodes
                .iter()
                .find(|(_, node)| node.label().is_some_and(|text| text.starts_with(label)))
                .and_then(|(_, node)| node.bounds())
                .unwrap_or_else(|| panic!("missing control: {label}"));
            click(
                ctx,
                screen,
                desk,
                (bounds.x0 + 8.) as f32,
                ((bounds.y0 + bounds.y1) / 2.) as f32,
            );
        };
    click_control(&mut ctx, &mut screen, &mut desk, "嵌入图片");
    let opts = desk.port.as_ref().unwrap().html;
    assert!(opts.images && !opts.steps);
    click_control(&mut ctx, &mut screen, &mut desk, "包含执行记录");
    let opts = desk.port.as_ref().unwrap().html;
    assert!(opts.images && opts.steps);
    click_control(&mut ctx, &mut screen, &mut desk, "导出 HTML");
    wait_for_job(&mut desk);
    let html = fs::read_to_string(target)?;
    assert!(
        html.contains("InspectScene")
            && html.contains("<img ")
            && html.contains("<details class=run>")
            && html.contains("步骤 1 的图片")
            && html.find("InspectScene") < html.find("<img ")
    );
    assert_eq!(fs::read_to_string(log)?, content);
    assert!(!store.backups.exists());
    Ok(())
}
#[test]
fn return_preserves_form_and_selection() -> Result<()> {
    let mut d = example();
    let fonts = with_fonts(cpui::Options::new("WorkBuddy")).fonts;
    let mut screen = Offscreen::with_fonts(990., 610., 1., &fonts).unwrap();
    let mut ctx = Context::new(theme());
    let chat = sample();
    d.begin_port(Mode::Import);
    let p = d.port.as_mut().unwrap();
    p.path = "原文件.wbe".into();
    p.loaded(vec![chat.clone()]);
    p.chosen.clear();
    p.query = "观测站".into();
    for _ in 0..3 {
        ctx.frame(&mut screen, &mut d);
    }
    click(&mut ctx, &mut screen, &mut d, 525., 290.);
    assert!(d.reader.is_some());
    for _ in 0..3 {
        ctx.frame(&mut screen, &mut d);
    }
    let whole = click(&mut ctx, &mut screen, &mut d, 782., 37.);
    assert_eq!(whole, Some(transcript(&chat)));
    let first = click(&mut ctx, &mut screen, &mut d, 890., 180.);
    assert_eq!(first.as_ref(), Some(&chat.messages[0].text));
    let code = click(&mut ctx, &mut screen, &mut d, 886., 364.).unwrap();
    assert_eq!(
        code,
        chat.messages[1]
            .text
            .split("```js\n")
            .nth(1)
            .unwrap()
            .trim_end_matches("```")
    );
    click(&mut ctx, &mut screen, &mut d, 940., 105.);
    assert_eq!(d.reader.as_ref().unwrap().active, 4);
    click(&mut ctx, &mut screen, &mut d, 860., 105.);
    assert_eq!(d.reader.as_ref().unwrap().active, 0);
    click(&mut ctx, &mut screen, &mut d, 110., 340.);
    assert_eq!(d.reader.as_ref().unwrap().active, 1);
    click(&mut ctx, &mut screen, &mut d, 106., 173.);
    ctx.input.text = "palette".into();
    ctx.frame(&mut screen, &mut d);
    assert_eq!(d.reader.as_ref().unwrap().results.len(), 1);
    ctx.input.push_key(Key::Escape);
    ctx.frame(&mut screen, &mut d);
    assert!(d.reader.is_none());
    let p = d.port.as_ref().unwrap();
    assert_eq!(p.query, "观测站");
    assert_eq!(p.path, "原文件.wbe");
    assert!(p.chosen.is_empty());
    d.read_package(&chat, Origin::Port(0));
    for _ in 0..3 {
        ctx.frame(&mut screen, &mut d);
    }
    click(&mut ctx, &mut screen, &mut d, 910., 37.);
    assert!(d.reader.is_none());
    assert!(d.port.as_ref().unwrap().chosen.contains(&0));
    Ok(())
}

#[test]
fn click_preview_from_task_forms_and_confirmation() -> Result<()> {
    let (_tmp, store, account, _, id) = crate::tests::fixture()?;
    let mut d = Desk::new(store.clone());
    d.switch(account);
    let fonts = with_fonts(cpui::Options::new("WorkBuddy")).fonts;
    let mut screen = Offscreen::with_fonts(990., 610., 1., &fonts).unwrap();
    let mut ctx = Context::new(theme());
    for mode in [None, Some(Mode::Export), Some(Mode::Clients)] {
        if let Some(m) = mode {
            d.begin_port(m);
        }
        for _ in 0..3 {
            ctx.frame(&mut screen, &mut d);
        }
        let (x, y) = if mode.is_some() {
            (525., 290.)
        } else {
            (647., 258.)
        };
        click(&mut ctx, &mut screen, &mut d, x, y);
        wait_for_job(&mut d);
        let r = d.reader.as_ref().expect("open from list");
        assert_eq!(r.chat.messages[0].text, "test");
        for _ in 0..3 {
            ctx.frame(&mut screen, &mut d);
        }
        click(&mut ctx, &mut screen, &mut d, 60., 37.);
        assert!(d.reader.is_none());
        assert!(d.selection.is_empty());
        if let Some(p) = d.port.take() {
            assert!(p.chosen.is_empty());
        }
    }
    d.select(&id, true);
    d.preview(Action::Copy(d.target.clone()));
    for _ in 0..3 {
        ctx.frame(&mut screen, &mut d);
    }
    click(&mut ctx, &mut screen, &mut d, 902., 295.);
    wait_for_job(&mut d);
    assert!(d.reader.is_some() && d.plan.is_some());
    assert!(!store.backups.exists());
    Ok(())
}
