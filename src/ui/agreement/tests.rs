// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
use super::*;
use crate::ui::layout_tests::{example, snapshot};
use cpui::{Context as ScreenContext, Offscreen};

fn blocked() -> Desk {
    panic!("opened the store before acceptance")
}

fn form(path: &Path) -> Startup {
    Startup::new(Some(path.to_owned()), blocked)
}

#[test]
fn receipt_is_local_complete_and_keeps_first_time() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("个人 软件");
    fs::create_dir(&dir)?;
    let path = receipt_path(&dir.join("renamed.exe")).unwrap();
    assert_eq!(path, dir.join(RECEIPT));
    assert_eq!(
        Some(path.clone()),
        receipt_path(&dir.join("workbuddy-manager"))
    );
    assert!(!accepted(&path)?);
    assert!(matches!(form(&path), Startup::Review(_)));
    let before = Local::now().timestamp();
    save(&path, Purpose::Personal)?;
    let data = fs::read_to_string(&path)?;
    let stamp = data.lines().next().unwrap().strip_prefix(TIME).unwrap();
    let at = DateTime::parse_from_rfc3339(stamp)?;
    assert!((before..=Local::now().timestamp()).contains(&at.timestamp()));
    assert_eq!(
        data,
        format!("{TIME}{stamp}\n所选场景 个人多账号\n{CONFIRMED}\n\n{TEXT}")
    );
    assert_eq!(TEXT.lines().nth(1), Some("协议版本 1.1"));
    assert!(TEXT.contains("本人实际持有并混用多个账号"));
    assert_eq!(
        TEXT.lines()
            .filter(|s| s.starts_with(|c: char| c.is_ascii_digit()))
            .count(),
        12
    );
    assert!(matches!(
        Startup::new(Some(path.clone()), example),
        Startup::Active(_)
    ));
    let previous = receipt(
        DateTime::parse_from_rfc3339("2024-01-02T03:04:05-03:30")?,
        Purpose::Personal,
    );
    fs::write(&path, &previous)?;
    save(&path, Purpose::Personal)?;
    assert_eq!(fs::read_to_string(&path)?, previous);
    assert_eq!(fs::read_dir(&dir)?.count(), 1);
    fs::remove_file(&path)?;
    assert!(matches!(form(&path), Startup::Review(_)));
    Ok(())
}

#[test]
fn damaged_foreign_or_blocked_entries_are_preserved() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join(RECEIPT);
    let data = receipt(Local::now().fixed_offset(), Purpose::Personal);
    for content in [
        String::new(),
        TEXT.to_owned(),
        data.replace(TIME, ""),
        data.replace("所选场景 个人多账号", "所选场景 未选择"),
        data.replace("多个账号", ""),
        data.replace("协议版本 1.1", "协议版本 0.9"),
        "x".repeat(TEXT.len() + 2048),
    ] {
        fs::write(&path, &content)?;
        assert!(matches!(
            form(&path),
            Startup::Review(Review { error: Some(_), .. })
        ));
        assert!(save(&path, Purpose::Personal).is_err());
        assert_eq!(fs::read_to_string(&path)?, content);
    }
    fs::remove_file(&path)?;
    fs::create_dir(&path)?;
    assert!(save(&path, Purpose::Personal).is_err() && path.is_dir());
    #[cfg(unix)]
    {
        let other = tmp.path().join("other");
        fs::write(&other, &data)?;
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&other, &link)?;
        assert!(save(&link, Purpose::Personal).is_err() && accepted(&link).is_err());
        assert_eq!(fs::read_to_string(other)?, data);
    }
    Ok(())
}

#[test]
fn simultaneous_acceptance_leaves_one_complete_record() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join(RECEIPT);
    std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| save(&path, Purpose::Personal)))
            .collect();
        for job in jobs {
            job.join().unwrap().unwrap();
        }
    });
    assert!(accepted(&path)?);
    assert_eq!(fs::read_dir(tmp.path())?.count(), 1);
    Ok(())
}

struct View {
    ctx: ScreenContext,
    screen: Offscreen,
}
impl View {
    fn new(app: &mut Startup) -> Self {
        let fonts = with_fonts(cpui::Options::new("WorkBuddy")).fonts;
        let mut view = Self {
            ctx: ScreenContext::new(theme()),
            screen: Offscreen::with_fonts(990., 610., 1., &fonts).unwrap(),
        };
        view.settle(app);
        view
    }
    fn settle(&mut self, app: &mut Startup) {
        for _ in 0..3 {
            self.ctx.frame(&mut self.screen, app);
        }
    }
    fn click(&mut self, app: &mut Startup, label: &str) -> (bool, Option<String>) {
        let tree = self.ctx.accessibility();
        let b = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label().is_some_and(|s| s.starts_with(label)))
            .and_then(|(_, n)| n.bounds())
            .unwrap_or_else(|| panic!("missing {label}"));
        assert!(
            b.x0 >= 0. && b.y0 >= 0. && b.x1 <= 990. && b.y1 <= 610.,
            "{label}: {b:?}"
        );
        self.ctx.input.pointer = Some(((b.x0 + 8.) as f32, ((b.y0 + b.y1) * 0.5) as f32));
        self.ctx.frame(&mut self.screen, app);
        self.ctx.input.pressed = true;
        self.ctx.input.down = true;
        let press = self.ctx.frame(&mut self.screen, app);
        self.ctx.input.down = false;
        self.ctx.input.released = true;
        let release = self.ctx.frame(&mut self.screen, app);
        (
            press.quit || release.quit,
            press.clipboard.or(release.clipboard),
        )
    }
}

#[test]
fn first_launch_requires_both_checks_and_explicit_click() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join(RECEIPT);
    let mut app = Startup::new(Some(path.clone()), example);
    snapshot(&mut app, "agreement", 1250, 798);
    snapshot(&mut app, "agreement-small", 990, 610);
    let mut view = View::new(&mut app);
    assert_eq!(
        view.click(&mut app, "复制协议全文").1.as_deref(),
        Some(TEXT)
    );
    view.click(&mut app, "查看无担保说明");
    view.settle(&mut app);
    let visible: Vec<_> = view
        .ctx
        .accessibility()
        .nodes
        .iter()
        .filter_map(|(_, n)| {
            let name = n.label().or_else(|| n.value())?;
            Some((name.chars().take(18).collect::<String>(), n.bounds()?.y0))
        })
        .collect();
    assert!(
        view.ctx.accessibility().nodes.iter().any(|(_, n)| {
            n.label()
                .is_some_and(|s| s.contains("无担保说明与操作风险"))
                && n.bounds().is_some_and(|r| r.y0 > 120. && r.y0 < 390.)
        }),
        "visible controls {visible:?}"
    );
    view.ctx.input.push_key(Key::End);
    view.settle(&mut app);
    assert!(
        view.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.value().is_some_and(|s| s.contains("部分条款无效")))
    );
    view.click(&mut app, "回到开头");
    view.settle(&mut app);
    assert!(
        view.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label().is_some_and(|s| s.contains("适用范围与确认方式")))
    );
    view.click(&mut app, "同意并进入");
    view.click(&mut app, "我确认上述");
    view.click(&mut app, "同意并进入");
    assert!(!path.exists());
    view.click(&mut app, "我确认上述");
    view.click(&mut app, "我已阅读");
    view.click(&mut app, "同意并进入");
    assert!(!path.exists());
    view.click(&mut app, "我确认上述");
    assert!(!path.exists());
    view.click(&mut app, "同意并进入");
    assert!(accepted(&path)? && matches!(app, Startup::Active(_)));
    view.settle(&mut app);
    assert!(app.close_requested(cpui::Window::MAIN));
    Ok(())
}

#[test]
fn decline_escape_close_and_failed_save_never_open_store() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("missing").join(RECEIPT);
    let mut app = form(&path);
    let mut view = View::new(&mut app);
    view.click(&mut app, "我已阅读");
    view.click(&mut app, "我确认上述");
    view.click(&mut app, "同意并进入");
    assert!(matches!(
        app,
        Startup::Review(Review { error: Some(_), .. })
    ));
    view.settle(&mut app);
    snapshot(&mut app, "agreement-error", 990, 610);
    assert!(view.click(&mut app, "不同意并退出").0);
    let mut app = form(&path);
    let mut view = View::new(&mut app);
    view.ctx.input.push_key(Key::Escape);
    assert!(view.ctx.frame(&mut view.screen, &mut app).quit);
    assert!(form(&path).close_requested(cpui::Window::MAIN));
    assert_eq!(fs::read_dir(tmp.path())?.count(), 0);
    Ok(())
}

#[test]
fn license_is_available_offline_before_and_after_confirmation() -> Result<()> {
    assert_eq!(env!("CARGO_PKG_LICENSE"), "AGPL-3.0-only");
    assert!(env!("CARGO_PKG_AUTHORS").contains("GitHub @nwdxlgzs"));
    assert!(TEXT.contains(env!("CARGO_PKG_LICENSE")));
    assert!(crate::LICENSE.contains("Version 3, 19 November 2007"));
    assert!(crate::LICENSE.contains("END OF TERMS AND CONDITIONS"));
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join(RECEIPT);
    let mut app = form(&path);
    let mut view = View::new(&mut app);
    view.click(&mut app, "关于与许可");
    view.settle(&mut app);
    snapshot(&mut app, "license-small", 990, 610);
    assert_eq!(
        view.click(&mut app, "复制许可证全文").1.as_deref(),
        Some(crate::LICENSE)
    );
    view.click(&mut app, "第三方声明");
    view.settle(&mut app);
    view.click(&mut app, "下一页");
    view.settle(&mut app);
    assert_eq!(
        view.click(&mut app, "复制声明全文").1.as_deref(),
        Some(license::NOTICES)
    );
    view.click(&mut app, "上一页");
    view.click(&mut app, "返回 AGPL");
    view.settle(&mut app);
    view.ctx.input.push_key(Key::End);
    view.settle(&mut app);
    assert!(view.ctx.accessibility().nodes.iter().any(|(_, n)| {
        n.value()
            .is_some_and(|s| s.contains("copyright disclaimer"))
    }));
    view.ctx.input.push_key(Key::Escape);
    assert!(!view.ctx.frame(&mut view.screen, &mut app).quit);
    assert!(matches!(
        app,
        Startup::Review(Review {
            license: None,
            authorized: false,
            agreed: false,
            ..
        })
    ));
    assert!(!path.exists());
    save(&path, Purpose::Personal)?;
    let before = fs::read(&path)?;
    let mut app = Startup::new(Some(path.clone()), example);
    if let Startup::Active(desk) = &mut app {
        desk.cat
            .users
            .push("00000000-0000-4000-8000-000000000003".into());
        desk.notice = Some((false, "示例提示".into()));
    }
    let mut view = View::new(&mut app);
    view.click(&mut app, "关于与许可");
    view.settle(&mut app);
    assert_eq!(
        view.click(&mut app, "复制许可证全文").1.as_deref(),
        Some(crate::LICENSE)
    );
    view.click(&mut app, "返回");
    assert!(matches!(app,Startup::Active(ref d) if d.license.is_none()));
    assert_eq!(before, fs::read(&path)?);
    Ok(())
}

#[test]
fn other_authorized_data_does_not_require_a_personal_declaration() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let old = tmp.path().join("WorkBuddyManager.accepted-v1.0.txt");
    fs::write(&old, "old receipt")?;
    let path = tmp.path().join(RECEIPT);
    let mut app = Startup::new(Some(path.clone()), example);
    let mut view = View::new(&mut app);
    view.click(&mut app, "我确认上述");
    view.click(&mut app, "我已阅读");
    view.click(&mut app, "其他授权场景");
    view.settle(&mut app);
    assert!(matches!(
        app,
        Startup::Review(Review {
            purpose: Purpose::Other,
            authorized: false,
            agreed: false,
            ..
        })
    ));
    assert!(Purpose::Personal.statement()[1].contains("多个账号"));
    assert!(Purpose::Other.statement()[0].contains("有权处理"));
    snapshot(&mut app, "agreement-other", 990, 610);
    view.click(&mut app, "同意并进入");
    assert!(!path.exists());
    view.click(&mut app, "我确认上述");
    view.click(&mut app, "我已阅读");
    view.click(&mut app, "同意并进入");
    assert!(accepted(&path)?);
    assert_eq!(
        fs::read_to_string(&path)?.lines().nth(1),
        Some("所选场景 其他授权场景")
    );
    assert!(matches!(
        Startup::new(Some(path), example),
        Startup::Active(_)
    ));
    assert_eq!(fs::read_to_string(&old)?, "old receipt");
    Ok(())
}
