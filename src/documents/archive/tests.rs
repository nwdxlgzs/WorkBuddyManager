// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
use super::*;
use crate::tests::{fixture, sample_chat};
use serde_json::json;
fn setup() -> Result<(tempfile::TempDir, Store, Task)> {
    let (tmp, store, _, _, id) = fixture()?;
    let task = store
        .scan()?
        .tasks
        .into_iter()
        .find(|t| t.id == id)
        .unwrap();
    let log = task.log.unwrap();
    let mut jpg = include_bytes!("../../../assets/mock-night.jpg").to_vec();
    jpg.extend_from_slice(b"trailing-private-metadata");
    let folder = store.root.join("tasks").join(&id);
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("观测站全景.jpg"), &jpg)?;
    fs::write(
        folder.join("缩略图.webp"),
        include_bytes!("../../../assets/mock-night.webp"),
    )?;
    let at = 1704103200000i64;
    store.open(true)?.execute(
        "UPDATE sessions SET title='星空观测站横幅', cwd=?, created_at=?, updated_at=? WHERE id=?",
        rusqlite::params![folder.to_str().unwrap(), at, at + 94000, id],
    )?;
    let mut rows = vec![
        json!({"sessionId":id,"type":"message","role":"user","timestamp":at,"content":[{"type":"input_text","text":"请把观测站放在山脊上，右上角画一弯新月。"}]}),
        json!({"type":"reasoning","rawContent":"private-internal"}),
    ];
    for i in 0..10 {
        let (name, args) = match i {
            0 => ("Read", json!({"file_path":"src/observatory.js"})),
            1 => ("RunCommand", json!({"command":"npm run render"})),
            2 => ("ViewImage", json!({"image_path":"观测站全景.jpg"})),
            3 => (
                "present_files",
                json!({"files":["缩略图.webp","未保存.png"]}),
            ),
            4 => ("Read", json!({"file_path":"src/stars.js"})),
            5 => ("Edit", json!({"file_path":"src/stars.js"})),
            6 => ("RunCommand", json!({"command":"npm test"})),
            7 => ("Read", json!({"file_path":"src/sky.js"})),
            8 => ("RunCommand", json!({"command":"npm run build"})),
            _ => ("RunCommand", json!({"command":"npm run render"})),
        };
        rows.push(json!({"type":"function_call","callId":i.to_string(),"name":name,"timestamp":at+3100+i*6000,"arguments":args.to_string()}));
        let output = match i {
            0 => "const observatory = new Scene();".to_string(),
            1 => "已生成观测站预览图。\nExit Code: 0".into(),
            6 => "星星间距需要调整。\nExit Code: 1".into(),
            8 => "渲染中…\n".repeat(100) + "构建结束",
            _ => "已完成".into(),
        };
        rows.push(json!({"type":"function_call_result","callId":i.to_string(),"output":{"type":"text","text":output},"status":"completed"}));
    }
    rows.push(json!({"type":"message","role":"assistant","timestamp":at+70000,"content":[{"type":"output_text","text":"观测站的窗户加了暖光。接下来调整星星的间距。\n```js\nconst starSpacing = 0.45;\n```"}]}));
    rows.push(json!({"type":"message","role":"user","timestamp":at+89000,"content":[{"type":"input_text","text":"再把视角拉远一点。"},{"type":"image","source":{"data":STANDARD.encode(include_bytes!("../../../assets/app.png"))}}]}));
    rows.push(json!({"type":"function_call","callId":"pending","name":"RunCommand","timestamp":at+93000,"arguments":{"command":"npm run render"}}));
    fs::write(
        &log,
        rows.iter()
            .map(|r| r.to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    )?;
    let task = store
        .scan()?
        .tasks
        .into_iter()
        .find(|t| t.id == id)
        .unwrap();
    // Use a synthetic project root. Only relative names should appear in the archive.
    assert_eq!(Path::new(&task.cwd), folder);
    Ok((tmp, store, task))
}
#[test]
fn standalone_html_options_and_real_decoders() -> Result<()> {
    let (tmp, store, task) = setup()?;
    let log = task.log.clone().unwrap();
    let before = fs::read(&log)?;
    for (images, steps) in [(true, true), (true, false), (false, true), (false, false)] {
        let target = tmp.path().join(format!("{images}-{steps}.html"));
        let write = || {
            local_html(
                &store,
                std::slice::from_ref(&task),
                &target,
                HtmlOptions { images, steps },
                |_| {},
            )
        };
        let result = write()?;
        let html = fs::read_to_string(&target)?;
        assert_eq!(html.matches("<img ").count(), if images { 3 } else { 0 });
        assert_eq!(
            html.matches("<div class=step>").count(),
            if steps { 11 } else { 0 }
        );
        assert_eq!(html.contains("const observatory"), steps);
        assert_eq!(html.contains("未嵌入 ·"), images);
        assert_eq!(result.files[0].title.contains("1 张未嵌入"), images);
        assert!(
            !html.contains("private-internal")
                && !html.contains(&task.id)
                && !html.contains("file://")
                && !html.contains(&task.cwd)
        );
        assert_eq!(
            html.matches("<details class=gallery").count(),
            if images { 3 } else { 0 }
        );
        assert_eq!(html.contains("步骤 3 的图片"), images);
        assert_eq!(html.contains("步骤 4 的图片"), images);
        assert_eq!(html.contains("<b>ViewImage</b>"), steps);
        if images {
            let encoded = html
                .split_once("data:image/png;base64,")
                .unwrap()
                .1
                .split('"')
                .next()
                .unwrap();
            let data = STANDARD.decode(encoded)?;
            assert_eq!(cpui::Bitmap::from_png(&data).unwrap().size(), (960, 400));
            assert!(!String::from_utf8_lossy(&data).contains("trailing-private"));
        }
        if images && steps {
            assert!(html.find("放在山脊").unwrap() < html.find("<details class=run>").unwrap());
            assert!(html.find("const observatory").unwrap() < html.find("观测站的窗户").unwrap());
            let position = |needle: &str| html.find(needle).unwrap();
            let first = position("<b>ViewImage</b>");
            let second = position("<b>present_files</b>");
            let first_image = position("<img ");
            assert!(
                first < first_image && first_image < second,
                "step 3 image is outside step 3"
            );
            let fourth = &html[second..position("<b>Edit</b>")];
            assert_eq!(fourth.matches("<figure>").count(), 2);
            assert!(fourth.contains("<span class=filename>缩略图.webp"));
            assert!(fourth.contains("<span class=filename>未保存.png"));
            assert!(position("再把视角拉远一点") < position("<span class=filename>内嵌图片"));
            if let Some(base) = std::env::var_os("WBM_SAMPLE_DIR") {
                fs::copy(&target, Path::new(&base).join("图文对话.html"))?;
            }
        }
        assert!(write().is_err());
        assert_eq!(fs::read_to_string(target)?, html);
    }
    assert_eq!(before, fs::read(&log)?);
    assert!(!store.backups.exists());
    fs::write(&log, b"changed")?;
    let path = tmp.path().join("stale.html");
    assert!(
        local_html(
            &store,
            &[task],
            &path,
            HtmlOptions {
                images: true,
                steps: true
            },
            |_| {}
        )
        .is_err()
    );
    assert!(!path.exists());
    Ok(())
}
#[test]
fn html_options_respect_boundaries_and_wbe_text() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut chat = sample_chat();
    chat.messages[0].text = "![plain](assets/app.png)".into();
    let mut history = Activity::new(env!("CARGO_MANIFEST_DIR"), tmp.path(), "example");
    history.event(0,&json!({"type":"function_call","name":"<b>action</b>","arguments":{"token":"private-value","body":"</pre><script>1</script>"},"callId":"a"}),"sample-user");
    history.event(0,&json!({"type":"function_call_result","output":{"type":"text","text":"<img src=x onerror=func()>"},"callId":"a"}),"sample-user");
    history.attachments(
        0,
        &[
            json!({"type":"image","path":"https://example.invalid/outside.png"}),
            json!({"type":"image","path":"assets/app.png"}),
        ],
        &[],
    );
    history.finish();
    let mut page = Archive {
        image_bytes: MAX_IMAGES,
        ..Default::default()
    };
    page.add(
        &chat,
        Some(&history),
        HtmlOptions {
            images: true,
            steps: true,
        },
    )?;
    assert_eq!(page.skipped, 2);
    page.add(&chat, None, Default::default())?;
    let path = tmp.path().join("mixed.html");
    page.save(&path)?;
    let html = fs::read_to_string(path)?;
    assert_eq!(html.matches("<script>").count(), 1);
    assert!(
        !html.contains("private-value") && !html.contains("<img ") && !html.contains("<b>action")
    );
    assert!(html.contains("&lt;/pre&gt;&lt;script&gt;"));
    let plain = tmp.path().join("plain.html");
    export(Format::Html, &plain, &[chat])?;
    let html = fs::read_to_string(plain)?;
    assert!(!html.contains("<img "));
    assert_eq!(html.matches("<details").count(), 1);
    assert!(html.contains("<details class=license>"));
    assert!(html.contains("AGPL-3.0-only") && html.contains("GitHub @nwdxlgzs"));
    let mut escaped = String::new();
    text(&mut escaped, crate::LICENSE);
    assert!(html.contains(&escaped));
    assert!(html.contains("![plain]"));
    Ok(())
}

#[test]
fn pictures_follow_the_call_across_pages_and_reversed_results() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut activity = Activity::new(env!("CARGO_MANIFEST_DIR"), root.path(), "demo");
    let image = |name: &str| json!({"type":"image", "path":name});
    activity.attachments(0, &[image("message.png")], &[]);
    for i in 1..=9 {
        activity.event(
            0,
            &json!({"type":"function_call", "callId":i.to_string(), "name":format!("tool-{i}")}),
            "demo",
        );
    }
    // A later message and the order of results must not move images to another run.
    for (id, images) in [
        ("9", vec![image("last.png"), image("shared.png")]),
        ("1", vec![image("first.png"), image("shared.png")]),
    ] {
        activity.event(
            1,
            &json!({"type":"function_call_result", "callId":id, "output":images}),
            "demo",
        );
    }
    activity.finish();
    let mut page = Archive::default();
    page.add(
        &sample_chat(),
        Some(&activity),
        HtmlOptions {
            images: true,
            steps: true,
        },
    )?;
    let rows: Vec<_> = page.body.split("<div class=step>").collect();
    assert_eq!(rows.len(), 10);
    assert!(rows[0].contains("message.png") && !rows[0].contains("shared.png"));
    for (i, file) in [(1, "first.png"), (9, "last.png")] {
        assert!(rows[i].contains(&format!("步骤 {i} 的图片")));
        assert!(rows[i].contains(file) && rows[i].contains("shared.png"));
        assert_eq!(rows[i].matches("<figure>").count(), 2);
    }
    assert!(rows[2..9].iter().all(|row| !row.contains("<figure>")));
    assert_eq!(page.skipped, 5);
    Ok(())
}
