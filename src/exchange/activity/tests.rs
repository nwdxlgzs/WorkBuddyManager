// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
use super::*;
use serde_json::json;
use std::fs;
const PNG: &[u8] = include_bytes!("../../../assets/app.png");
const JPG: &[u8] = include_bytes!("../../../assets/mock-night.jpg");
const WEBP: &[u8] = include_bytes!("../../../assets/mock-night.webp");
fn uri(p: &Path) -> String {
    let path = p
        .to_str()
        .unwrap()
        .replace('\\', "/")
        .replace(' ', "%20")
        .replace("星", "%E6%98%9F");
    format!("file:///{}", path.trim_start_matches('/'))
}
#[test]
fn preview_orders_results_and_keeps_export_text_only() -> Result<()> {
    let (tmp, store, user, _, id) = crate::tests::fixture()?;
    let old = store
        .scan()?
        .tasks
        .into_iter()
        .find(|t| t.id == id)
        .unwrap();
    let log = old.log.unwrap();
    let rows = [
        json!({"sessionId":id,"type":"message","role":"user","timestamp":101,"content":[{"type":"input_text","text":"Hello"},{"type":"input_image","image_url":format!("data:image/png;base64,{}",STANDARD.encode(PNG))}]}),
        json!({"type":"function_call","name":"one","callId":"a","arguments":json!({"password":"private","body":"safe","user":user}).to_string()}),
        json!({"type":"reasoning","rawContent":"private"}),
        json!({"type":"function_call","name":"two","callId":"b","arguments":{"apiKey":"private"}}),
        json!({"type":"function_call_result","callId":"b","output":{"type":"text","text":"second\nExit Code: 1"},"status":"completed"}),
        json!({"type":"message","role":"user","content":[{"text":"<system-reminder>private</system-reminder>"}]}),
        json!({"type":"function_call_result","callId":"a","output":[{"type":"text","text":"first"},{"type":"reasoning","text":"private"}],"providerData":{"rawContent":"private"}}),
        json!({"type":"message","role":"assistant","timestamp":105,"content":[{"type":"output_text","text":"done"}]}),
        json!({"type":"function_call","name":"three","callId":"c"}),
        json!({"type":"function_call","name":"four","callId":"d","status":"incomplete"}),
        json!({"type":"function_call_result","name":"extra","callId":"unmatched","output":"extra"}),
        json!({"type":"function_call","name":"five","callId":"e"}),
        json!({"type":"function_call_result","callId":"e","output":"no result","providerData":{"toolResult":{"error":"private"}}}),
    ];
    let content = rows
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&log, &content)?;
    let task = store
        .scan()?
        .tasks
        .into_iter()
        .find(|t| t.id == id)
        .unwrap();
    let (chat, act) = store.preview_chat(&task)?;
    assert_eq!(act.groups.len(), 2);
    let group = &act.groups[&1];
    assert_eq!(
        group.images[0].load()?.size(),
        Bitmap::from_png(PNG).unwrap().size()
    );
    assert_eq!(group.failed, 1);
    assert_eq!(group.steps.len(), 2);
    assert_eq!(group.steps[0].state, State::Returned);
    assert!(group.steps[0].detail.ends_with("first"));
    assert_eq!(group.steps[1].state, State::Failed);
    assert!(group.steps[1].detail.contains("second"));
    for step in act.groups.values().flat_map(|g| &g.steps) {
        assert!(!step.detail.contains("private") && !step.detail.contains(&user));
    }
    assert_eq!(
        act.groups[&2]
            .steps
            .iter()
            .map(|s| s.state)
            .collect::<Vec<_>>(),
        [
            State::Pending,
            State::Interrupted,
            State::Orphan,
            State::Failed
        ]
    );
    assert_eq!(chat.messages.len(), 2);
    assert_eq!(chat.messages[0].text, "Hello");
    assert_eq!(chat.messages[1].text, "done");
    assert_eq!(store.collect_chats(&[task], |_| {})?, [chat.clone()]);
    let package = tmp.path().join("test.wbe");
    super::super::write_wbe(&package, vec![chat.clone()], "example")?;
    assert_eq!(super::super::read_wbe(&package, "example")?, [chat]);
    assert_eq!(fs::read_to_string(log)?, content);
    assert!(!store.backups.exists());
    Ok(())
}
#[test]
fn real_image_formats_and_optional_artifact_index() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let cwd = root.join("project");
    fs::create_dir(&cwd)?;
    let first = cwd.join("星 1.jpg");
    let next = cwd.join("星 2.webp");
    fs::write(&first, JPG)?;
    fs::write(&next, WEBP)?;
    let mut a = Activity::new(cwd.to_str().unwrap(), root, "sample");
    a.event(0,&json!({"type":"function_call","name":"ViewImage","callId":"1","arguments":json!({"file_path":first}).to_string()}),"account");
    a.event(0,&json!({"type":"function_call_result","callId":"1","output":[{"type":"image","source":{"data":STANDARD.encode(PNG)}}]}),"account");
    fs::create_dir(root.join("artifact-index"))?;
    let index = root.join("artifact-index/sample.json");
    fs::write(&index,json!({"artifacts":[{"_meta":{"ownerConversationId":"sample"},"uri":uri(&first)},{"_meta":{"ownerConversationId":"sample"},"uri":uri(&next),"createdAt":12},{"_meta":{"ownerConversationId":"other"},"uri":uri(&cwd.join("ignore.png"))}]}).to_string())?;
    a.artifacts(
        root,
        "sample",
        &[super::super::Message {
            role: super::super::Role::User,
            at: 9,
            text: "check".into(),
        }],
    );
    assert_eq!(a.groups[&0].images.len(), 2);
    assert_eq!(a.groups[&1].images.len(), 1);
    assert_eq!(a.groups[&0].images[0].load()?.size(), (960, 400));
    assert_eq!(
        a.groups[&0].images[1].load()?.size(),
        Bitmap::from_png(PNG).unwrap().size()
    );
    assert_eq!(a.groups[&1].images[0].load()?.size(), (144, 60));
    fs::write(&index, "{")?;
    a.artifacts(root, "sample", &[]);
    assert_eq!(a.groups.len(), 2);
    fs::remove_file(&first)?;
    assert!(a.groups[&0].images[0].load().is_err());
    Ok(())
}
#[test]
fn broken_outside_network_and_oversize_are_local_failures() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let cwd = root.join("project");
    fs::create_dir(&cwd)?;
    fs::write(root.join("outside.png"), PNG)?;
    fs::write(cwd.join("broken.png"), b"invalid")?;
    fs::write(cwd.join("ok.png"), PNG)?;
    File::create(cwd.join("huge.png"))?.set_len(IMAGE_BYTES as u64 + 1)?;
    let mut a = Activity::new(cwd.to_str().unwrap(), root, "sample");
    for path in [
        "../outside.png",
        root.join("outside.png").to_str().unwrap(),
        "https://example.invalid/x.png",
        "file://server/share/x.png",
        r"\\server\share\x.png",
        "missing.png",
        "broken.png",
        "huge.png",
        "data:image/png;base64,!!",
    ] {
        a.picture(0, None, path, false);
    }
    #[cfg(target_os = "linux")]
    {
        std::os::unix::fs::symlink(root.join("outside.png"), cwd.join("link.png"))?;
        a.picture(0, None, "link.png", false);
    }
    for img in &a.groups[&0].images {
        assert!(img.load().is_err());
    }
    a.attachments(1, &[], &["![ok](ok.png)"]);
    assert!(a.groups[&1].images[0].load().is_ok());
    Ok(())
}
