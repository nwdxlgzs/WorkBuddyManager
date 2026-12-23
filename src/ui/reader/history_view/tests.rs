// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
use super::super::tests::{click, sample};
use super::*;
use crate::ui::layout_tests::{example, snapshot};
use cpui::{Context, Offscreen};
use serde_json::json;
fn demo(steps: usize) -> Desk {
    let mut d = example();
    let mut r = Reader::new(
        sample(),
        Origin::Main("demo".into()),
        "模拟账号 A   ···000001".into(),
        "未完成",
    );
    let mut a = Activity::new(env!("CARGO_MANIFEST_DIR"), Path::new(""), "demo");
    for i in 0..steps {
        let (name, args) = match i {
            0 => ("Read", json!({"file_path":"src/observatory.js"})),
            1 => ("RunCommand", json!({"command":"npm run render"})),
            2 => ("ViewImage", json!({"image_path":"assets/mock-night.jpg"})),
            3 => (
                "present_files",
                json!({"files":["assets/mock-night.webp","index.html"]}),
            ),
            _ => ("Read", json!({"file_path":"src/stars.js"})),
        };
        a.event(1,&json!({"type":"function_call","name":name,"callId":i.to_string(),"arguments":args.to_string(),"timestamp":r.chat.created+10000+i as i64*9200}),"demo-user");
        let text = match i {
            0 => "const observatory = new THREE.Scene();\n".repeat(52),
            1 => "已生成场景预览图。\nExit Code: 0".into(),
            _ => "已读取".into(),
        };
        a.event(1,&json!({"type":"function_call_result","callId":i.to_string(),"output":{"type":"text","text":text},"status":"completed"}),"demo-user");
    }
    a.event(3,&json!({"type":"function_call","name":"RunCommand","callId":"pending","arguments":{"command":"npm run render"}}),"demo-user");
    a.finish();
    r.history.activity = a;
    d.reader = Some(Box::new(r));
    d
}
fn load(ctx: &mut Context, screen: &mut Offscreen, d: &mut Desk) {
    for _ in 0..80 {
        ctx.frame(screen, d);
        if let Some((_, result)) = &d.reader.as_ref().unwrap().history.gallery.cached {
            assert!(result.is_ok(), "{:?}", result.as_ref().err());
            return;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    panic!("Image was not loaded");
}
#[test]
fn gallery_and_steps() {
    let mut d = demo(4);
    let fonts = with_fonts(cpui::Options::new("WorkBuddy")).fonts;
    let mut screen = Offscreen::with_fonts(1250., 798., 1., &fonts).unwrap();
    let mut ctx = Context::new(theme());
    for _ in 0..3 {
        ctx.frame(&mut screen, &mut d);
    }
    snapshot(&mut d, "conversation-folded", 1250, 798);
    click(&mut ctx, &mut screen, &mut d, 397., 278.);
    assert!(d.reader.as_ref().unwrap().history.expanded.contains_key(&1));
    snapshot(&mut d, "conversation-steps", 1250, 798);
    click(&mut ctx, &mut screen, &mut d, 1145., 278.);
    load(&mut ctx, &mut screen, &mut d);
    snapshot(&mut d, "conversation-rich", 1250, 798);
    snapshot(&mut d, "conversation-rich-small", 990, 610);
    let history = |d: &Desk| d.reader.as_ref().unwrap().history.gallery.selected;
    assert_eq!(history(&d), Some((1, 0)));
    click(&mut ctx, &mut screen, &mut d, 1018., 310.);
    assert!(d.reader.as_ref().unwrap().history.gallery.zoom);
    click(&mut ctx, &mut screen, &mut d, 1171., 310.);
    load(&mut ctx, &mut screen, &mut d);
    assert_eq!(history(&d), Some((1, 1)));
    let gallery = &d.reader.as_ref().unwrap().history.gallery;
    assert!(!gallery.zoom);
    assert_eq!(
        gallery.cached.as_ref().unwrap().1.as_ref().unwrap().size(),
        (144, 60)
    );
    click(&mut ctx, &mut screen, &mut d, 1150., 278.);
    assert_eq!(history(&d), None);
    click(&mut ctx, &mut screen, &mut d, 1174., 319.);
    snapshot(&mut d, "conversation-detail", 1250, 798);
    let detail = d.reader.as_ref().unwrap().history.detail.as_ref().unwrap();
    assert_eq!(detail.step, 0);
    let all = &d.reader.as_ref().unwrap().history.activity.groups[&1].steps[0].detail;
    let rebuilt: String = detail.pages.iter().map(|p| &all[p.clone()]).collect();
    assert_eq!(rebuilt, *all);
    click(&mut ctx, &mut screen, &mut d, 1062., 362.);
    assert_eq!(
        d.reader
            .as_ref()
            .unwrap()
            .history
            .detail
            .as_ref()
            .unwrap()
            .page,
        1
    );
    let copied = click(&mut ctx, &mut screen, &mut d, 1144., 362.);
    assert_eq!(copied, Some(rebuilt));
    click(&mut ctx, &mut screen, &mut d, 1174., 319.);
    assert!(d.reader.as_ref().unwrap().history.detail.is_none());
    click(&mut ctx, &mut screen, &mut d, 1041., 105.);
    assert!(d.reader.as_ref().unwrap().history.expanded.is_empty());
    click(&mut ctx, &mut screen, &mut d, 1041., 105.);
    assert_eq!(d.reader.as_ref().unwrap().history.expanded.len(), 2);
    click(&mut ctx, &mut screen, &mut d, 397., 278.);
    let expanded = &d.reader.as_ref().unwrap().history.expanded;
    assert_eq!(expanded.len(), 1);
    assert!(expanded.contains_key(&3));
}
#[test]
fn activity_only_and_long_chain() {
    let mut d = demo(513);
    let r = d.reader.as_mut().unwrap();
    r.chat.messages.clear();
    r.pages = pages(&r.chat);
    r.results.clear();
    let group = r.history.activity.groups.remove(&1).unwrap();
    r.history.activity.groups.clear();
    r.history.activity.groups.insert(0, group);
    let fonts = with_fonts(cpui::Options::new("WorkBuddy")).fonts;
    let mut screen = Offscreen::with_fonts(990., 610., 1., &fonts).unwrap();
    let mut ctx = Context::new(theme());
    for _ in 0..3 {
        ctx.frame(&mut screen, &mut d);
    }
    click(&mut ctx, &mut screen, &mut d, 350., 175.);
    snapshot(&mut d, "conversation-tools-only", 990, 610);
    assert_eq!(
        d.reader.as_ref().unwrap().history.expanded.get(&0),
        Some(&0)
    );
    click(&mut ctx, &mut screen, &mut d, 907., 216.);
    assert_eq!(
        d.reader.as_ref().unwrap().history.expanded.get(&0),
        Some(&1)
    );
    click(&mut ctx, &mut screen, &mut d, 848., 216.);
    assert_eq!(
        d.reader.as_ref().unwrap().history.expanded.get(&0),
        Some(&0)
    );
    click(&mut ctx, &mut screen, &mut d, 350., 175.);
    assert!(d.reader.as_ref().unwrap().history.expanded.is_empty());
    click(&mut ctx, &mut screen, &mut d, 869., 175.);
    load(&mut ctx, &mut screen, &mut d);
    assert!(d.reader.as_ref().unwrap().history.expanded.is_empty());
    click(&mut ctx, &mut screen, &mut d, 779., 105.);
    assert!(
        d.reader
            .as_ref()
            .unwrap()
            .history
            .gallery
            .selected
            .is_none()
    );
}
