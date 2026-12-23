// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
use super::*;
use cpui::{Context, Offscreen};
pub(super) fn example() -> Desk {
    let root = std::env::temp_dir().join(uid());
    let store = Store {
        backups: root.join("sample"),
        root,
        fixture: true,
    };
    let mut d = Desk::new(store);
    d.store.backups = PathBuf::from(r"D:\示例\WorkBuddy-Backups\Manager");
    d.load_error.clear();
    d.running = false;
    d.cat.users = vec![
        "00000000-0000-4000-8000-000000000001".to_string(),
        "00000000-0000-4000-8000-000000000002".to_string(),
    ];
    d.account = d.cat.users[0].clone();
    d.target = d.cat.users[1].clone();
    d.aliases.insert(d.account.clone(), "模拟账号 A".into());
    d.aliases.insert(d.target.clone(), "模拟账号 B".into());
    let labels = [
        "设计星空观测站的横幅",
        "为月相日历绘制八个图标",
        "整理星座卡片的示例数据",
        "给虚构行星取名",
        "调整观测手册的章节顺序",
        "绘制银河系的示意图",
        "给望远镜图标增加深色主题",
        "设计星云明信片",
        "编写天文知识问答",
        "制作离线星图的使用说明",
    ];
    for i in 0..25 {
        let user = if i < 18 {
            d.account.clone()
        } else {
            d.target.clone()
        };
        let n = 1 + i % 10;
        let group = format!("示例 {n:02}");
        let ms = 1704103200000 - i * 300000;
        d.cat.tasks.push(Task {
            id: uid(),
            user,
            title: labels[i as usize % 10].into(),
            cwd: format!("D:/示例/演示项目/{group}"),
            group,
            state: if i % 3 == 1 { "active" } else { "completed" }.into(),
            model: "Example".into(),
            key: i.to_string(),
            updated: ms,
            created: ms - 345000,
            pin: i == 0,
            unread: i == 2 || i == 6,
            removed: i == 17,
            auto: i == 8,
            log: Some(PathBuf::from("data.jsonl")),
            length: 1456780,
            modified: None,
            stamp: "".into(),
        });
    }
    d
}
pub(super) fn snapshot(d: &mut impl App, name: &str, w: u32, h: u32) {
    let fonts = with_fonts(cpui::Options::new("WorkBuddy")).fonts;
    let mut screen = Offscreen::with_fonts(w as f32, h as f32, 1., &fonts).unwrap();
    let mut ctx = Context::new(theme());
    for _ in 0..3 {
        ctx.frame(&mut screen, d);
    }
    let snap = screen.snapshot();
    let mut data = Vec::new();
    for &px in &snap.pixels {
        data.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, px as u8]);
    }
    let dir = PathBuf::from("snapshots");
    fs::create_dir_all(&dir).unwrap();
    let file = fs::File::create(dir.join(format!("{name}.png"))).unwrap();
    let mut enc = png::Encoder::new(file, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&data).unwrap();
}
#[test]
fn previews() {
    let mut d = example();
    snapshot(&mut d, "default", 1250, 798);
    d.select(&d.cat.tasks[1].id.clone(), true);
    d.select(&d.cat.tasks[3].id.clone(), true);
    snapshot(&mut d, "selected", 1250, 798);
    d.begin_port(Mode::Export);
    d.port.as_mut().unwrap().path = r"D:\对话迁移\WorkBuddy-demo.wbe".into();
    snapshot(&mut d, "export", 990, 610);
    d.port
        .as_mut()
        .unwrap()
        .choose_format(crate::documents::Format::Html);
    snapshot(&mut d, "html", 990, 610);
    d.port
        .as_mut()
        .unwrap()
        .choose_format(crate::documents::Format::Doubao);
    snapshot(&mut d, "doubao", 990, 610);
    let port = d.port.as_mut().unwrap();
    port.receipts = (1..=2)
        .map(|n| crate::clients::Receipt {
            title: format!("观测站测试 · 对话 {n}"),
            session_id: String::new(),
            cwd: PathBuf::new(),
            path: PathBuf::from(format!("D:/示例/WorkBuddy-{n:03}.txt")),
        })
        .collect();
    port.copies = vec!["示例一".into(), "示例二".into()];
    snapshot(&mut d, "doubao-done", 990, 610);

    d.begin_port(Mode::Clients);
    d.port.as_mut().unwrap().available = [
        true, false, true, false, false, false, false, false, false, false,
    ];
    snapshot(&mut d, "unavailable", 990, 610);
    d.port.as_mut().unwrap().available = [true; crate::clients::Client::ALL.len()];
    d.port.as_mut().unwrap().client = Some(crate::clients::Client::OpenCode);
    snapshot(&mut d, "clients-small", 990, 610);
    d.port.as_mut().unwrap().client = Some(crate::clients::Client::MiniMax);
    snapshot(&mut d, "clients", 1250, 798);
    let port = d.port.as_mut().unwrap();
    port.client = Some(crate::clients::Client::ZCode);
    port.receipts = (1..=2)
        .map(|i| crate::clients::Receipt {
            title: format!("观测站测试 · 对话 {i}"),
            session_id: format!("sess_00000000-0000-4000-8000-00000000000{i}"),
            cwd: PathBuf::from(r"D:\示例\项目"),
            path: PathBuf::from(r"D:\示例\.zcode\cli\db\db.sqlite"),
        })
        .collect();
    port.review = Some(History {
        label: "导出到 ZCode".into(),
        dir: PathBuf::from(r"D:\示例\备份"),
        at: timestamp(),
        count: 2,
        undoable: false,
        files: 1,
        done: true,
        favorite: false,
        digest: uid(),
    });
    snapshot(&mut d, "clients-done", 990, 610);
    d.begin_port(Mode::Import);
    snapshot(&mut d, "import", 990, 610);
    let form = d.port.as_mut().unwrap();
    form.path = "D:/示例.wbe".into();
    form.loaded(vec![crate::tests::sample_chat()]);
    snapshot(&mut d, "import-choice", 990, 610);
    let form = d.port.as_mut().unwrap();
    let mut other = crate::tests::sample_chat();
    other.title = "其他项目".into();
    form.loaded(vec![crate::tests::sample_chat(), other]);
    form.query = "观测站".into();
    snapshot(&mut d, "hidden-selection", 990, 610);
    d.port = None;
    d.preview(Action::Copy(d.target.clone()));
    snapshot(&mut d, "preview", 1100, 680);
    d.save_favorite = true;
    snapshot(&mut d, "preview-small", 990, 610);
    d.plan = None;
    d.selection.clear();
    d.tab = Tab::Edit;
    d.select(&d.cat.tasks[0].id.clone(), true);
    d.running = true;
    snapshot(&mut d, "small", 990, 610);
    d.running = false;
    d.navigate(Page::History);
    snapshot(&mut d, "empty", 990, 610);
    for i in 0..10 {
        let at = 1704103200000 - i * 1300000;
        d.history.push(History {
            dir: d
                .store
                .backups
                .join(format!("{}-abcdef0{i}", date(at, "%Y%m%d-%H%M%S"))),
            at,
            label: [
                "复制到 ···000002",
                "修改标题",
                "标为已读",
                "手动备份",
                "移动到 ···000002",
            ][i as usize % 5]
                .into(),
            count: if i % 5 == 1 { 1 } else { 3 },
            files: if i % 5 == 1 { 12 } else { 37 },
            done: i != 5,
            favorite: matches!(i, 1 | 3 | 8),
            undoable: !matches!(i, 3 | 5 | 8),
            digest: uid(),
        });
    }
    snapshot(&mut d, "history", 990, 610);
    snapshot(&mut d, "backups", 1250, 798);
    d.favorites = true;
    snapshot(&mut d, "favorites", 990, 610);
    d.dialog = Some(Dialog::Review(d.history[0].clone()));
    snapshot(&mut d, "confirm", 990, 610);
    d.result_ok = true;
    snapshot(&mut d, "confirmed", 990, 610);
    d.dialog = Some(Dialog::Review(d.history[1].clone()));
    snapshot(&mut d, "protected", 990, 610);
    d.dialog = Some(Dialog::Delete(d.history[1].clone()));
    snapshot(&mut d, "delete", 990, 610);
    d.dialog = Some(Dialog::Limit(3, 3));
    snapshot(&mut d, "limit", 990, 610);
}
pub(super) fn wait_for_job(d: &mut Desk) {
    let start = Instant::now();
    while d.job.is_some() {
        assert!(start.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(10));
        d.poll();
    }
    assert!(
        !d.notice.as_ref().is_some_and(|(bad, _)| *bad),
        "{:?}",
        d.notice
    );
}
/// Optional native reader test setup in a disposable profile, never a user's home.
#[test]
#[ignore = "requires the isolated CLI lab and an initialized MiniMax v2 fixture"]
fn cli_form_isolated() -> Result<()> {
    use crate::clients::Client;
    use crate::files::checked;
    use anyhow::ensure;
    use serde_json::json;
    use std::env;
    ensure!(
        env::var_os("WBM_VERIFY_CLI14").is_some(),
        "未启用隔离表单测试"
    );
    let lab = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/verify151");
    plain(&lab)?;
    ensure!(
        fs::read_to_string(checked(&lab, Path::new("fixture.txt"))?)? == "synthetic",
        "测试目录未初始化"
    );
    let home = checked(&lab, Path::new("home"))?;
    let wd = checked(&lab, Path::new("中文 示例"))?;
    let (temp, store, account, _, _) = crate::tests::fixture()?;
    let mut chat = crate::tests::sample_chat();
    chat.completed = true;
    let mut partial = chat.clone();
    partial.title = "观测站测试 · 等待回复".into();
    partial.completed = false;
    partial.created -= 1;
    partial.messages.pop();
    partial.updated = partial.messages.last().unwrap().at;
    let chats = [chat, partial];
    let plan = Plan::import(
        &store.scan()?,
        &account,
        &chats,
        temp.path().to_str().unwrap(),
    )?;
    store.execute(&plan, false, |_| {})?;
    assert_eq!(plan.tasks.len(), chats.len());
    let mut d = Desk::new(store.clone());
    d.switch(account);
    let mut out = [json!({}), json!({})];
    for (client, rel) in [
        (Client::Pi, ".pi/agent"),
        (Client::Kimi, ".kimi-code"),
        (Client::Qoder, ".qoder"),
        (Client::Trae, ".trae/cli"),
        (Client::MiniMax, ".minimax"),
    ] {
        let base = checked(&home, Path::new(rel))?;
        assert_eq!(client.home()?, base);
        for task in &plan.tasks {
            d.select(&task.id, true);
        }
        d.begin_port(Mode::Clients);
        let mut form = d.port.take().unwrap();
        assert!(form.available[Client::ALL.iter().position(|x| *x == client).unwrap()]);
        assert_eq!(form.chosen.len(), chats.len());
        form.dir = wd.display().to_string();
        form.client = Some(client);
        form.favorite = true;
        form.run(&mut d);
        d.port = Some(form);
        wait_for_job(&mut d);
        let port = d.port.take().unwrap();
        assert_eq!(port.receipts.len(), chats.len());
        assert_ne!(port.receipts[0].session_id, port.receipts[1].session_id);
        for (chat, row) in chats.iter().zip(&mut out) {
            let r = port
                .receipts
                .iter()
                .find(|r| r.title == chat.title)
                .unwrap();
            assert!(r.path.is_file() && r.path.starts_with(&base));
            row[client.name()] = json!({"session":r.session_id,"path":r.path,"cwd":r.cwd,"command":client.resume_command(&r.session_id)});
        }
        assert_eq!(client.database(), port.review.is_some());
        if let Some(h) = port.review {
            assert!(h.favorite && !h.undoable);
            store.verify_backup(&h.dir)?;
            d.dialog = Some(Dialog::Review(h.clone()));
            d.finish_review(h, Disposition::Keep, false);
            wait_for_job(&mut d);
        }
        println!(
            "{} form, recognition, complete + unfinished batch and receipts verified",
            client.name()
        );
    }
    let cat = store.scan()?;
    for (task, chat) in plan.tasks.iter().zip(chats) {
        let original = cat.tasks.iter().find(|x| x.id == task.id).unwrap();
        let stored = store.collect_chats(std::slice::from_ref(original), |_| {})?;
        assert_eq!(stored[0].messages, chat.messages);
        assert_eq!(stored[0].completed, chat.completed);
    }
    for (file, row) in ["receipts.json", "receipts-partial.json"].iter().zip(out) {
        fs::write(
            checked(&lab, Path::new(file))?,
            serde_json::to_vec_pretty(&row)?,
        )?;
    }
    Ok(())
}
#[test]
fn convert_package_without_local_accounts() -> Result<()> {
    use crate::documents::Format;
    let temp = tempfile::tempdir()?;
    let mut d = example();
    d.cat = Catalog::default();
    d.account.clear();
    let source = temp.path().join("跨设备.wbe");
    let mut other = crate::tests::sample_chat();
    other.title = "未选择的对话".into();
    crate::exchange::write_wbe(
        &source,
        vec![crate::tests::sample_chat(), other],
        "跨系统密码",
    )?;
    let original = fs::read(&source)?;
    for format in [Format::Doubao, Format::Html] {
        d.begin_port(Mode::Import);
        let mut form = d.port.take().unwrap();
        form.path = source.display().to_string();
        form.password = zeroize::Zeroizing::new("跨系统密码".into());
        form.run(&mut d);
        d.port = Some(form);
        wait_for_job(&mut d);
        let mut form = d.port.take().unwrap();
        assert_eq!(form.chats.len(), 2);
        form.query = "观测站测试".into();
        let hidden = form.hidden(&d);
        assert_eq!(hidden, BTreeSet::from([1]));
        form.choose_format(format);
        form.path = temp.path().join("不应写入").display().to_string();
        form.run(&mut d);
        assert!(
            d.notice
                .as_ref()
                .is_some_and(|n| n.0 && n.1.contains("隐藏"))
        );
        assert!(!format.path(&form.path).exists());
        d.notice = None;
        form.chosen.retain(|i| !hidden.contains(i));
        assert!(form.hidden(&d).is_empty());
        form.choose_format(format);
        form.choose_format(Format::Wbe);
        assert_eq!(Path::new(&form.path), source);
        form.choose_format(format);
        form.path = temp.path().join("转存").display().to_string();
        form.run(&mut d);
        d.port = Some(form);
        wait_for_job(&mut d);
        let result = d.port.take().unwrap();
        assert_eq!(result.receipts.len(), 1);
        let raw = fs::read_to_string(&result.receipts[0].path)?;
        assert!(raw.contains("let x = 42;") && !raw.contains("未选择的对话"));
        assert_eq!(fs::read(&source)?, original);
        assert!(d.plan.is_none());
    }
    Ok(())
}
#[test]
fn readable_export_form() -> Result<()> {
    use crate::documents::Format;
    let (temp, store, a, _, id) = crate::tests::fixture()?;
    let mut d = Desk::new(store.clone());
    d.switch(a.clone());
    for (mode, format) in [
        (Mode::Clients, Format::Doubao),
        (Mode::Export, Format::Html),
    ] {
        d.select(&id, true);
        d.begin_port(mode);
        let mut form = d.port.take().unwrap();
        form.password = zeroize::Zeroizing::new("ephemeral".into());
        form.confirm = form.password.clone();
        form.choose_format(format);
        assert!(form.password.is_empty() && form.confirm.is_empty());
        assert_eq!(form.chosen.len(), 1);
        form.path = temp.path().join("迁移测试.wbe").display().to_string();
        form.run(&mut d);
        d.port = Some(form);
        wait_for_job(&mut d);
        let result = d.port.take().unwrap();
        assert_eq!(result.receipts.len(), 1);
        let path = &result.receipts[0].path;
        assert_eq!(path.extension().unwrap(), format.ext());
        let body = fs::read_to_string(path)?;
        assert!(body.contains("星空观测站") && body.contains("test"));
        assert!(!body.contains("fixture-private-memory") && !body.contains("ephemeral"));
        assert!(!body.contains(&id) && !body.contains(&a));
        if format == Format::Doubao {
            assert_eq!(result.copies, [body]);
        } else {
            assert!(result.copies.is_empty());
        }
    }
    assert!(!store.backups.exists());
    Ok(())
}
#[test]
fn exchange_form() -> Result<()> {
    let (temp, store, a, b, id) = crate::tests::fixture()?;
    let mut d = Desk::new(store.clone());
    d.switch(a);
    d.select(&id, true);
    d.begin_port(Mode::Export);
    let mut form = d.port.take().unwrap();
    assert_eq!(form.chosen.len(), 1);
    form.path = temp.path().join("跨设备").display().to_string();
    form.password = zeroize::Zeroizing::new("example-1234".into());
    form.run(&mut d);
    assert!(
        d.notice
            .as_ref()
            .is_some_and(|n| n.0 && n.1.contains("密码"))
    );
    assert!(!temp.path().join("跨设备.wbe").exists());
    d.notice = None;
    form.confirm = form.password.clone();
    form.run(&mut d);
    d.port = Some(form);
    wait_for_job(&mut d);
    let path = d.port.take().unwrap().receipts[0].path.clone();
    assert_eq!(path.extension().unwrap(), "wbe");
    d.begin_port(Mode::Import);
    let mut form = d.port.take().unwrap();
    form.account = b.clone();
    form.path = path.display().to_string();
    form.password = zeroize::Zeroizing::new("example-1234".into());
    form.run(&mut d);
    d.port = Some(form);
    wait_for_job(&mut d);
    let mut form = d.port.take().unwrap();
    assert_eq!(form.chats.len(), 1);
    assert_eq!(form.chosen.len(), 1);
    assert!(form.password.is_empty());
    form.dir = temp.path().display().to_string();
    form.run(&mut d);
    d.port = Some(form);
    assert!(d.plan.is_some());
    assert!(!store.backups.exists());
    d.work(None);
    wait_for_job(&mut d);
    assert!(d.port.is_none() && d.account == b);
    let Some(Dialog::Review(h)) = d.dialog.clone() else {
        panic!()
    };
    assert!(h.undoable);
    assert_eq!(d.cat.tasks.len(), 3);
    d.finish_review(h, Disposition::Keep, false);
    wait_for_job(&mut d);
    Ok(())
}
#[test]
fn result_prompt_and_protection() -> Result<()> {
    let (_tmp, store, owner, _, id) = crate::tests::fixture()?;
    let mut d = Desk::new(store.clone());
    d.switch(owner);
    d.select(&id, true);
    d.preview(Action::Rename("任务结果".into()));
    assert!(!d.save_favorite);
    d.work(None);
    wait_for_job(&mut d);
    let Some(Dialog::Review(h)) = d.dialog.clone() else {
        panic!("没有显示完成提示")
    };
    assert!(store.delete_backup(&h).is_err());
    d.finish_review(h.clone(), Disposition::Delete, false);
    assert!(d.dialog.is_some() && d.job.is_none() && h.dir.exists());
    d.result_ok = true;
    d.finish_review(h.clone(), Disposition::Delete, false);
    wait_for_job(&mut d);
    assert!(d.dialog.is_none() && !h.dir.exists());
    assert!(
        d.cat
            .tasks
            .iter()
            .any(|t| t.id == id && t.title == "任务结果")
    );
    d.select(&id, true);
    d.preview(Action::Pin(true));
    d.work(None);
    wait_for_job(&mut d);
    let Some(Dialog::Review(h)) = d.dialog.clone() else {
        panic!()
    };
    assert!(!d.result_ok);
    d.finish_review(h, Disposition::Favorite, true);
    wait_for_job(&mut d);
    assert!(
        d.page == Page::History && d.favorites && d.history[0].favorite && d.history[0].undoable
    );
    d.navigate(Page::All);
    d.select(&id, true);
    d.preview(Action::Backup);
    assert!(d.save_favorite);
    d.work(None);
    wait_for_job(&mut d);
    assert!(d.dialog.is_none() && d.history.len() == 2 && d.history[0].favorite);
    d.work(Some(d.history[0].dir.clone()));
    wait_for_job(&mut d);
    assert!(d.dialog.is_none());
    d.select(&id, true);
    d.preview(Action::Unread(true));
    d.save_favorite = true;
    d.work(None);
    wait_for_job(&mut d);
    let Some(Dialog::Review(h)) = d.dialog.clone() else {
        panic!()
    };
    assert!(h.favorite);
    d.result_ok = true;
    d.finish_review(h.clone(), Disposition::Delete, false);
    assert!(d.dialog.is_some() && h.dir.exists());
    assert!(Desk::new(store).history.iter().all(|v| v.favorite));
    Ok(())
}
