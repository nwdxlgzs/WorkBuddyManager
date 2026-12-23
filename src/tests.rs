// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
use crate::{catalog::*, engine::*, files::*, history::*};
use anyhow::Result;
use rusqlite::{Connection, params};
use serde_json::json;
use std::{fs, path::Path};
use tempfile::TempDir;
pub(crate) fn fixture() -> Result<(TempDir, Store, String, String, String)> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join(".workbuddy");
    fs::create_dir(&root)?;
    let s = Store {
        root: root.clone(),
        backups: tmp.path().join("Backups/Manager"),
        fixture: true,
    };
    let c = Connection::open(root.join("workbuddy.db"))?;
    c.execute_batch("CREATE TABLE sessions(id TEXT PRIMARY KEY, user_id TEXT, cwd TEXT, title TEXT, custom_title TEXT, created_at INTEGER, updated_at INTEGER,status TEXT,transport TEXT,deleted_at INTEGER,unread INTEGER DEFAULT 0,pin_order INTEGER DEFAULT 0,space_id TEXT,is_background_automation INTEGER,permission_mode TEXT, use_sandbox_cli INTEGER, addon_selection TEXT,model TEXT);CREATE TABLE spaces(id TEXT PRIMARY KEY,user_id TEXT,name TEXT,transport TEXT,status TEXT,deleted_at INTEGER,primary_folder_path TEXT,create_folder_path TEXT,device_id TEXT,sort_order INTEGER); CREATE TABLE space_folders(space_id TEXT,path TEXT,type TEXT,sort_order INTEGER,PRIMARY KEY(space_id,path)); CREATE TABLE session_usage(session_id TEXT PRIMARY KEY,used INTEGER,size INTEGER,credit_json TEXT);CREATE TABLE session_turn_interruptions(session_id TEXT,request_id TEXT);CREATE TABLE session_model_switch_events(id TEXT PRIMARY KEY,session_id TEXT,user_id TEXT);CREATE TABLE space_library_folders(space_id TEXT);PRAGMA journal_mode=WAL;")?;
    let a = uid();
    let b = uid();
    let x = uid();
    let space = uid();
    let cwd = "D:/示例/演示项目/观测站展示";
    c.execute("insert into sessions(id,user_id,cwd,title,created_at,updated_at,status,transport,space_id,permission_mode) values(?,?,?,'星空观测站',101,102,'active','local',?,'fullAccess')",params![x,a,cwd,space])?;
    c.execute("insert into sessions(id,user_id,cwd,title,created_at,updated_at,status,transport,permission_mode) values(?,?,'D:/示例/其他','接收方原对话',1,2,'completed','local','default')",params![uid(),b])?;
    c.execute(
        "insert into spaces values(?,?,'观测站展示','local','active',-1,?,'','device',0)",
        params![space, a, cwd],
    )?;
    c.execute(
        "insert into space_folders values(?,?,'local',0)",
        params![space, cwd],
    )?;
    c.execute(
        "insert into session_usage values(?,100,1000,'source billing')",
        [&x],
    )?;
    c.execute(
        "insert into session_turn_interruptions values(?,'turn')",
        [&x],
    )?;
    c.execute(
        "insert into session_model_switch_events values(?,?,?)",
        params![uid(), x, a],
    )?;
    let p = root.join("projects/D-示例-演示项目-观测站展示");
    create(
        &p.join(format!("{x}.jsonl")),
        &serde_json::to_vec(
            &json!({"sessionId":x,"role":"user","type":"message","content":[{"text":format!("<system-reminder data-role=\"user-context\"><memory_system>fixture-private-memory {a}</memory_system></system-reminder>")},{"text":"<user_query>test</user_query>"}],"output":"Bearer abcdefghijklmnopqrstuvwxyz"}),
        )?,
    )?;
    create(
        &p.join(format!("{x}.acp-session.json")),
        &serde_json::to_vec(&json!({"acpSessionId":x}))?,
    )?;
    create(&p.join(&x).join("tool-results/example.txt"), b"abc")?;
    for owner in [&a, &b] {
        create(
            &root.join(sidepath(owner)?),
            br#"{"version":3,"items":[{"id":"other"}]}"#,
        )?;
    }
    Ok((tmp, s, a, b, x))
}
fn prepare(s: &Store, id: &str, action: Action) -> Result<Plan> {
    let cat = s.scan()?;
    let task = cat.tasks.iter().find(|t| t.id == id).unwrap();
    Plan::make(&cat, std::slice::from_ref(task), action)
}
fn run(s: &Store, id: &str, action: Action) -> Result<()> {
    s.apply(&prepare(s, id, action)?, |_| {})?;
    Ok(())
}
#[test]
fn move_restore_and_undo() -> Result<()> {
    let (_d, s, a, b, id) = fixture()?;
    run(&s, &id, Action::Move(b.clone()))?;
    let cat = s.scan()?;
    let src = cat.tasks.iter().find(|x| x.user == a).unwrap();
    assert!(src.removed);
    let dst = cat
        .tasks
        .iter()
        .find(|x| x.user == b && x.title == src.title)
        .unwrap();
    assert_ne!(src.id, dst.id);
    assert_eq!(dst.group, "观测站展示");
    let log = fs::read_to_string(dst.log.as_ref().unwrap())?;
    assert!(
        log.contains(&dst.id)
            && !log.contains(&a)
            && !log.contains("fixture-private-memory")
            && !log.contains("abcdefghi")
            && log.contains("user_query")
    );
    let db = s.open(false)?;
    assert_eq!(
        text(&by_id(&db, "sessions", &dst.id)?, "permission_mode"),
        "default"
    );
    assert!(
        query(
            &db,
            "select * from session_usage where session_id=? and credit_json is null",
            [&dst.id]
        )?
        .len()
            == 1
    );
    assert_eq!(
        query(
            &db,
            "select * from session_model_switch_events where session_id=? and user_id=?",
            [&dst.id, &b]
        )?
        .len(),
        1
    );
    let h = s.history()?.remove(0);
    s.verify_backup(&h.dir)?;
    let plan = s.undo_plan(&h, &cat)?;
    s.apply(&plan, |_| {})?;
    let cat = s.scan()?;
    assert_eq!(cat.tasks.iter().filter(|t| !t.removed).count(), 2);
    assert!(cat.tasks.iter().any(|t| t.id == id && !t.removed));
    assert!(s.history()?.iter().all(|x| !x.undoable));
    Ok(())
}
#[test]
fn duplicate_and_modified_copy() -> Result<()> {
    let (_d, s, _a, b, id) = fixture()?;
    run(&s, &id, Action::Copy(b.clone()))?;
    let dup = prepare(&s, &id, Action::Move(b.clone()))?;
    assert!(dup.tasks.is_empty() && dup.skipped.len() == 1);
    assert!(s.apply(&dup, |_| {}).is_err());
    let cat = s.scan()?;
    let h = s.history()?.remove(0);
    let undo = s.undo_plan(&h, &cat)?;
    let log = cat
        .tasks
        .iter()
        .find(|x| x.user == b && x.log.is_some())
        .unwrap()
        .log
        .as_ref()
        .unwrap();
    fs::write(log, "new progress")?;
    assert!(s.apply(&undo, |_| {}).is_err());
    assert_eq!(fs::read_to_string(log)?, "new progress");
    Ok(())
}
#[test]
fn changes_are_scoped() -> Result<()> {
    let (_d, s, _, _, id) = fixture()?;
    let old = prepare(&s, &id, Action::Unread(true))?;
    run(&s, &id, Action::Rename("已改名".into()))?;
    assert!(s.apply(&old, |_| {}).is_err());
    run(&s, &id, Action::Pin(true))?;
    run(&s, &id, Action::Unread(true))?;
    run(&s, &id, Action::Trash)?;
    run(&s, &id, Action::Restore)?;
    let t = s.scan()?.tasks.into_iter().find(|t| t.id == id).unwrap();
    assert!(t.pin && t.unread && !t.removed && t.title == "已改名");
    let original = fs::read(t.log.unwrap())?;
    run(&s, &id, Action::Backup)?;
    let h = s.history()?.remove(0);
    assert!(!h.undoable);
    let rec = s.verify_backup(&h.dir)?;
    let rel = rec
        .original
        .keys()
        .find(|x| x.extension().is_some_and(|e| e == "jsonl"))
        .unwrap();
    let path = h.dir.join("before").join(rel);
    assert_eq!(fs::read(&path)?, original);
    fs::write(path, "broken")?;
    assert!(s.verify_backup(&h.dir).is_err());
    Ok(())
}
#[test]
fn rollback_when_copy_is_corrupt() -> Result<()> {
    let (_d, s, _, b, id) = fixture()?;
    let cat = s.scan()?;
    let t = cat.tasks.iter().find(|t| t.id == id).unwrap();
    fs::write(t.log.as_ref().unwrap(), "incomplete {")?;
    assert!(run(&s, &id, Action::Move(b)).is_err());
    assert_eq!(s.scan()?.tasks.len(), 2);
    assert_eq!(query(&s.open(false)?, "select * from spaces", [])?.len(), 1);
    assert!(s.scan()?.tasks.iter().all(|x| !x.removed));
    assert!(checked(&s.root, Path::new("../outside")).is_err());
    Ok(())
}
#[test]
fn published_files_rollback_on_failure() -> Result<()> {
    let (_d, s, _, b, id) = fixture()?;
    let side = s.root.join(sidepath(&b)?);
    let plan = prepare(&s, &id, Action::Move(b))?;
    let result = s.apply(&plan, |msg| {
        if msg.starts_with("处理任务") {
            fs::write(&side, b"{\"version\":4,\"items\":[]}").unwrap()
        }
    });
    assert!(result.is_err());
    assert_eq!(s.scan()?.tasks.len(), 2);
    assert_eq!(log_index(&s.root)?.len(), 1);
    assert!(s.scan()?.tasks.iter().all(|x| !x.removed));
    Ok(())
}
#[test]
fn batch_copy_preview_export_and_undo() -> Result<()> {
    // Build both accounts and every transcript in a temporary store.
    let (tmp, sandbox, source, target, first) = fixture()?;
    let original = prepare(&sandbox, &first, Action::Backup)?.tasks.remove(0);
    let log = original.log.unwrap();
    let db = sandbox.open(true)?;
    for i in 1..4 {
        let id = uid();
        db.execute(
            "INSERT INTO sessions(id,user_id,cwd,title,created_at,updated_at,status,transport,space_id)
             SELECT ?1,user_id,cwd,?2,created_at+?3,updated_at+?3,'completed',transport,space_id
             FROM sessions WHERE id=?4",
            params![id, format!("演示对话 {i}"), i * 1000, first],
        )?;
        let message = json!({"sessionId":id, "type":"message", "role":"user",
            "content":[{"text":format!("<user_query>示例问题 {i}</user_query>")}]});
        create(
            &log.with_file_name(format!("{id}.jsonl")),
            &serde_json::to_vec(&message)?,
        )?;
    }
    drop(db);
    let cat = sandbox.scan()?;
    let pick = cat
        .tasks
        .iter()
        .filter(|t| t.user == source)
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(pick.len(), 4);
    let action = Action::Copy(target.clone());
    let plan = Plan::make(&cat, &pick, action.clone())?;
    assert_eq!(plan.tasks.len(), pick.len());
    let path = sandbox.apply(&plan, |_| {})?;
    let receipt = sandbox.verify_backup(&path)?;
    assert_eq!(receipt.changes.len(), pick.len());
    let cat = sandbox.scan()?;
    let duplicate = Plan::make(&cat, &pick, action)?;
    assert_eq!(duplicate.skipped.len(), pick.len());
    let is_copy = |t: &&Task| t.user == target && !t.removed && t.cwd == original.cwd;
    let copies = cat.tasks.iter().filter(is_copy).collect::<Vec<_>>();
    assert_eq!(copies.len(), pick.len());
    for dst in copies {
        let src = pick.iter().find(|src| src.key == dst.key).unwrap();
        assert_eq!(src.title, dst.title);
        assert_eq!(src.group, dst.group);
        let before = fs::read_to_string(src.log.as_ref().unwrap())?;
        let after = fs::read_to_string(dst.log.as_ref().unwrap())?;
        assert_eq!(before.lines().count(), after.lines().count());
        assert!(!after.contains(&source) && !after.contains(&src.id));
    }
    let undo = sandbox.undo_plan(&sandbox.history()?[0], &cat)?;
    sandbox.apply(&undo, |_| {})?;
    assert_eq!(sandbox.scan()?.tasks.iter().filter(is_copy).count(), 0);
    let mut rows = sandbox.history()?;
    let original = rows.pop().unwrap();
    let undo_receipt = rows.pop().unwrap();
    sandbox.set_favorite(&original, true)?;
    sandbox.delete_backup(&undo_receipt)?;
    let original = sandbox.history()?.remove(0);
    assert!(original.favorite && !original.undoable);
    sandbox.delete_backup(&original)?;
    assert!(sandbox.history()?.is_empty());
    let chats = sandbox.collect_chats(&pick, |_| {})?;
    assert_eq!(chats.len(), pick.len());
    for (task, chat) in pick.iter().zip(&chats) {
        let (preview, _) = sandbox.preview_chat(task)?;
        assert_eq!(preview, *chat);
    }
    let path = tmp.path().join("transfer.wbe");
    crate::exchange::write_wbe(&path, chats.clone(), "isolated-test")?;
    let other = crate::exchange::read_wbe(&path, "isolated-test")?;
    assert_eq!(chats, other);
    let dest = tmp.path().join("迁移项目");
    fs::create_dir(&dest)?;
    let plan_wbe = Plan::import(&sandbox.scan()?, &target, &other, dest.to_str().unwrap())?;
    assert_eq!(plan_wbe.tasks.len(), pick.len());
    let imported = sandbox.execute(&plan_wbe, true, |_| {})?;
    let after = sandbox.scan()?;
    let restored = plan_wbe
        .tasks
        .iter()
        .map(|t| after.tasks.iter().find(|r| r.id == t.id).unwrap().clone())
        .collect::<Vec<_>>();
    let parsed = sandbox.collect_chats(&restored, |_| {})?;
    assert!(
        chats
            .iter()
            .zip(&parsed)
            .all(|(a, b)| a.messages == b.messages && a.title == b.title)
    );
    sandbox.apply(&sandbox.undo_plan(&imported, &after)?, |_| {})?;
    Ok(())
}
#[test]
fn source_untouched_and_second_copy_uses_same_space() -> Result<()> {
    let (_d, s, a, b, id) = fixture()?;
    let side = s.root.join(sidepath(&a)?);
    let before = fs::read(&side)?;
    let c = s.open(true)?;
    let next = uid();
    let old = s.scan()?.tasks.into_iter().find(|t| t.id == id).unwrap();
    let p = old.log.unwrap();
    let f = p.with_file_name(format!("{next}.jsonl"));
    create(&f, fs::read_to_string(&p)?.replace(&id, &next).as_bytes())?;
    c.execute("insert into sessions(id,user_id,cwd,title,created_at,updated_at,status,transport,space_id) select ?,user_id,cwd,'新会话',154,155,'completed',transport,space_id from sessions where id=?",params![next,id])?;
    drop(c);
    let cat = s.scan()?;
    let selected = cat
        .tasks
        .iter()
        .filter(|x| x.user == a)
        .cloned()
        .collect::<Vec<_>>();
    let plan = Plan::make(&cat, &selected, Action::Copy(b.clone()))?;
    s.apply(&plan, |_| {})?;
    assert_eq!(before, fs::read(&side)?);
    assert_eq!(
        query(
            &s.open(false)?,
            "select id from spaces where user_id=?",
            [&b]
        )?
        .len(),
        1
    );
    let cat = s.scan()?;
    let copy = cat
        .tasks
        .iter()
        .find(|t| t.user == b && t.log.is_some())
        .unwrap();
    assert_eq!(copy.group, "观测站展示");
    Ok(())
}
#[test]
fn rollback_after_publication() -> Result<()> {
    let (_d, s, _, b, id) = fixture()?;
    let side = s.root.join(sidepath(&b)?);
    let plan = prepare(&s, &id, Action::Move(b))?;
    let result = s.apply(&plan, |msg| {
        if msg.starts_with("正在保存侧栏") {
            fs::write(&side, b"changed by another program").unwrap()
        }
    });
    assert!(result.is_err());
    assert_eq!(fs::read(&side)?, b"changed by another program");
    assert_eq!(s.scan()?.tasks.len(), 2);
    assert_eq!(log_index(&s.root)?.len(), 1);
    assert!(s.scan()?.tasks.iter().all(|x| !x.removed));
    Ok(())
}
#[test]
fn stale_transcript_aborts_and_auto_is_readonly() -> Result<()> {
    let (_d, s, _, b, id) = fixture()?;
    let p = prepare(&s, &id, Action::Move(b.clone()))?;
    let log = p.tasks[0].log.as_ref().unwrap();
    fs::write(log, b"changed while previewing")?;
    assert!(s.apply(&p, |_| {}).is_err());
    assert!(!s.backups.exists());
    s.open(true)?.execute(
        "update sessions set is_background_automation=1 where id=?",
        [&id],
    )?;
    assert!(prepare(&s, &id, Action::Move(b))?.tasks.is_empty());
    assert!(prepare(&s, &id, Action::Trash)?.tasks.is_empty());
    assert_eq!(prepare(&s, &id, Action::Backup)?.tasks.len(), 1);
    Ok(())
}

#[test]
fn retention_twenty_favorites_and_immediate_delete() -> Result<()> {
    use crate::retention::*;
    let (_d, s, _, _, id) = fixture()?;
    assert_eq!(s.limit()?, 20);
    let plan = prepare(&s, &id, Action::Backup)?;
    let saved = s.execute(&plan, true, |_| {})?;
    assert!(s.history()?[0].favorite);
    assert!(s.finish_backup(&saved, Disposition::Delete).is_err());
    let mut kept = vec![];
    for i in 0..23 {
        let h = s.execute(&plan, false, |_| {})?;
        let report = s.finish_backup(&h, Disposition::Keep)?;
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(report.removed, usize::from(i >= 20));
        kept.push(h.dir);
    }
    let rows = s.history()?;
    assert_eq!(rows.len(), 21);
    assert_eq!(rows.iter().filter(|h| h.favorite).count(), 1);
    assert!(saved.dir.is_dir());
    for (i, p) in kept.iter().enumerate() {
        assert_eq!(p.exists(), i >= 3);
    }
    let discard = s.execute(&plan, false, |_| {})?;
    assert_eq!(s.history()?.len(), 22);
    assert_eq!(s.finish_backup(&discard, Disposition::Delete)?.removed, 0);
    assert!(!discard.dir.exists());
    assert!(kept[3].exists());
    let star = s.execute(&plan, false, |_| {})?;
    s.finish_backup(&star, Disposition::Favorite)?;
    assert!(s.history()?.iter().any(|v| v.dir == star.dir && v.favorite));
    assert!(s.delete_backup(&star).is_err());
    assert!(s.save_limit(0, &s.history()?).is_err() && s.save_limit(10000, &s.history()?).is_err());
    assert_eq!(s.save_limit(3, &s.history()?)?.removed, 17);
    assert_eq!(s.clone().limit()?, 3);
    assert_eq!(s.history()?.len(), 5);
    s.set_favorite(&saved, false)?;
    assert!(saved.dir.exists());
    assert_eq!(s.save_limit(3, &s.history()?)?.removed, 1);
    assert!(!saved.dir.exists());
    Ok(())
}
#[test]
fn removed_undo_receipt_stays_undone() -> Result<()> {
    use crate::retention::*;
    let (_d, s, _, _, id) = fixture()?;
    let h = s.execute(
        &prepare(&s, &id, Action::Rename("新任务名".into()))?,
        true,
        |_| {},
    )?;
    let undo = s.undo_plan(&h, &s.scan()?)?;
    let receipt = s.execute(&undo, false, |_| {})?;
    s.finish_backup(&receipt, Disposition::Delete)?;
    assert!(!receipt.dir.exists());
    assert!(!s.history()?[0].undoable);
    assert!(s.apply(&undo, |_| {}).is_err());
    s.verify_backup(&h.dir)?;
    s.delete_backup(&h)?;
    assert!(s.history()?.is_empty());
    Ok(())
}
#[test]
fn retention_protects_foreign_damaged_and_pending_data() -> Result<()> {
    use crate::retention::*;
    let (_d, s, _, b, id) = fixture()?;
    let plan = prepare(&s, &id, Action::Backup)?;
    let legacy = s.execute(&plan, true, |_| {})?;
    fs::remove_file(legacy.dir.join("retention.json"))?;
    assert!(s.history()?[0].favorite);
    let extra = s.execute(&plan, false, |_| {})?;
    let unknown = extra.dir.join("before/keep.txt");
    create(&unknown, b"external")?;
    let damaged = s.execute(&plan, false, |_| {})?;
    fs::write(damaged.dir.join("before/workbuddy.db"), b"damaged")?;
    let pending = s.execute(&plan, false, |_| {})?;
    fs::rename(
        pending.dir.join("committed.sha256"),
        pending.dir.join("pending.sha256"),
    )?;
    let foreign = s.backups.join("private");
    fs::create_dir(&foreign)?;
    fs::copy(
        legacy.dir.join("manifest.json"),
        foreign.join("manifest.json"),
    )?;
    let last = s.execute(&prepare(&s, &id, Action::Copy(b))?, false, |_| {})?;
    let guard = s.backup_lock()?;
    assert!(s.delete_backup(&last).is_err());
    drop(guard);
    assert!(s.save_limit(1, &[]).is_err());
    assert_eq!(s.limit()?, DEFAULT_LIMIT);
    let report = s.save_limit(1, &s.history()?)?;
    assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
    for h in [&extra, &damaged, &pending] {
        assert!(s.delete_backup(h).is_err());
        assert!(h.dir.exists());
    }
    assert_eq!(fs::read(&unknown)?, b"external");
    assert!(legacy.dir.exists() && foreign.join("manifest.json").is_file());
    assert!(s.history()?.iter().all(|h| h.dir != foreign));
    assert!(!s.is_backup_dir(&s.root.join(last.dir.file_name().unwrap())));
    fs::write(s.backups.join("temporary-limit.json"), "-5")?;
    assert!(
        !s.finish_backup(&last, Disposition::Keep)?
            .warnings
            .is_empty()
    );
    let n = s.scan()?.tasks.len();
    s.delete_backup(&last)?;
    assert_eq!(s.scan()?.tasks.len(), n);
    assert_eq!(log_index(&s.root)?.len(), 2);
    Ok(())
}

pub(crate) fn sample_chat() -> crate::exchange::Chat {
    use crate::exchange::*;
    let now = timestamp() - 120000;
    Chat {
        title: "观测站测试 · 迁移".into(),
        cwd: "Z:/not-here/project".into(),
        group: "演示".into(),
        created: now,
        updated: now + 3000,
        completed: false,
        messages: vec![
            Message {
                role: Role::User,
                at: now,
                text: "请画一座观测站".into(),
            },
            Message {
                role: Role::Assistant,
                at: now + 1000,
                text: "观测站\n```rust\nlet x = 42;\n```".into(),
            },
            Message {
                role: Role::User,
                at: now + 2000,
                text: "颜色呢？".into(),
            },
            Message {
                role: Role::Assistant,
                at: now + 3000,
                text: "蓝色".into(),
            },
        ],
    }
}
#[test]
fn wbe_cross_device_encrypted_and_plain() -> Result<()> {
    use crate::exchange::*;
    let (temp, s, _, b, id) = fixture()?;
    let original = prepare(&s, &id, Action::Backup)?.tasks;
    let source = s.collect_chats(&original, |_| {})?;
    assert_eq!(source[0].messages.len(), 1);
    assert_eq!(source[0].messages[0].text, "test");
    let chats = vec![sample_chat(), source[0].clone()];
    for (name, password) in [
        ("原始.wbe", ""),
        ("安全.wbe", "甲乙 a$9 你好!🔐"),
        ("portable.wbe", "WbmInteropTest42"),
    ] {
        let path = temp.path().join(name);
        write_wbe(&path, chats.clone(), password)?;
        let raw = fs::read(&path)?;
        assert!(raw.starts_with(b"PK\x03\x04"));
        assert!(write_wbe(&path, chats.clone(), password).is_err());
        if !password.is_empty() {
            assert!(read_wbe(&path, "").is_err());
            assert!(read_wbe(&path, "not right").is_err());
            let mut corrupt = raw.clone();
            let i = corrupt.len() / 2;
            corrupt[i] ^= 1;
            let other = temp.path().join("损坏.wbe");
            fs::write(&other, corrupt)?;
            assert!(read_wbe(&other, password).is_err());
        }
        assert_eq!(read_wbe(&path, password)?, chats);
        if let Ok(folder) = std::env::var("WBM_SAMPLE_DIR") {
            fs::copy(&path, Path::new(&folder).join(name))?;
        }
    }
    assert!(!s.backups.exists());
    let project = temp.path().join("中文 项目");
    fs::create_dir(&project)?;
    let dest = project.to_str().unwrap();
    assert!(Plan::import(&s.scan()?, &b, &chats, "").is_err());
    let plan = Plan::import(&s.scan()?, &b, &chats, dest)?;
    let h = s.execute(&plan, true, |_| {})?;
    assert!(h.favorite && h.undoable);
    assert_eq!(s.verify_backup(&h.dir)?.changes.len(), 2);
    let cat = s.scan()?;
    let imported = cat
        .tasks
        .iter()
        .filter(|t| plan.tasks.iter().any(|p| p.id == t.id))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(imported.len(), 2);
    assert!(
        imported
            .iter()
            .all(|t| t.user == b && !t.removed && t.log.is_some())
    );
    let check = s.collect_chats(&imported, |_| {})?;
    assert_eq!(check[0].messages, chats[0].messages);
    assert_eq!(check[1].messages, chats[1].messages);
    assert_eq!(Plan::import(&cat, &b, &chats, dest)?.skipped.len(), 2);
    assert!(s.execute(&plan, false, |_| {}).is_err());
    s.apply(&s.undo_plan(&h, &cat)?, |_| {})?;
    assert_eq!(s.scan()?.tasks.iter().filter(|t| !t.removed).count(), 2);
    Ok(())
}
#[test]
fn reject_invalid_packages_and_bad_entries() -> Result<()> {
    use crate::exchange::*;
    use std::io::Write;
    let tmp = tempfile::tempdir()?;
    for (i, name) in ["../escape", "conversations.json", "other"]
        .into_iter()
        .enumerate()
    {
        let path = tmp.path().join(format!("{i}.wbe"));
        let mut zip = zip::ZipWriter::new(fs::File::create(&path)?);
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(b"{\"format\":\"invalid\"}")?;
        zip.finish()?;
        assert!(read_wbe(&path, "").is_err());
    }
    assert!(write_wbe(&tmp.path().join("a.wbe"), vec![], "").is_err());
    assert!(write_wbe(&tmp.path().join("a.wbe"), vec![sample_chat()], "  ").is_err());
    assert!(local_dir(r"\\server\folder").is_err());
    let invalid = tmp.path().join("不要新建").join("..").join("相对.wbe");
    assert!(write_wbe(&invalid, vec![sample_chat()], "").is_err());
    assert!(!tmp.path().join("不要新建").exists());
    assert!(!tmp.path().join("相对.wbe").exists());
    Ok(())
}
#[test]
fn client_exports_use_fresh_transcripts() -> Result<()> {
    use crate::clients::*;
    let tmp = tempfile::tempdir()?;
    let base = std::env::var_os("WBM_SAMPLE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| tmp.path().to_owned());
    let project = base.join("示例 项目");
    fs::create_dir_all(&project)?;
    let mut chat = sample_chat();
    chat.completed = true;
    let mut partial = chat.clone();
    partial.messages.pop();
    partial.completed = false;
    partial.title = "观测站测试 · 等待回复".into();
    partial.updated = partial.messages.last().unwrap().at;
    for client in [Client::Codex, Client::Claude, Client::Pi] {
        let root = base.join(client.name());
        let results = client.export_to(
            &root,
            &[chat.clone(), partial.clone()],
            project.to_str().unwrap(),
        )?;
        let [first, second] = results.as_slice() else {
            panic!("应生成两份独立会话")
        };
        assert_ne!(first.path, second.path);
        assert_ne!(first.session_id, second.session_id);
        let unfinished = fs::read_to_string(&second.path)?;
        assert!(unfinished.contains("颜色呢？") && !unfinished.contains("蓝色"));
        let text = fs::read_to_string(&first.path)?;
        let rows = text
            .lines()
            .map(serde_json::from_str::<serde_json::Value>)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        assert!(text.contains("蓝色") && text.contains("请画一座观测站"));
        if client == Client::Codex {
            assert_eq!(
                rows.iter().filter(|x| x["type"] == "response_item").count(),
                4
            );
        } else if client == Client::Pi {
            assert_eq!(rows.len(), 6);
            assert_eq!(rows[5]["name"], chat.title);
        } else {
            assert_eq!(rows.len(), 5);
            assert_eq!(rows[1]["parentUuid"], rows[0]["uuid"]);
        }
    }
    Ok(())
}

// Each host exports three synthetic packages. Run the test on the other host
// with WBM_INTEROP_FROM set to that directory, never a live account.
#[test]
#[ignore = "requires plain and encrypted packages from the other operating system"]
fn cross_os_packages() -> Result<()> {
    use crate::exchange::*;
    let from = std::env::var_os("WBM_INTEROP_FROM").expect("WBM_INTEROP_FROM");
    let (temp, store, _, account, _) = fixture()?;
    let project = temp.path().join("跨平台 样例");
    fs::create_dir(&project)?;
    for (name, password) in [
        ("原始.wbe", ""),
        ("安全.wbe", "甲乙 a$9 你好!🔐"),
        ("portable.wbe", "WbmInteropTest42"),
    ] {
        let chats = read_wbe(&Path::new(&from).join(name), password)?;
        assert_eq!(chats.len(), 2);
        let expected = sample_chat();
        assert_eq!(chats[0].title, expected.title);
        assert_eq!(chats[0].messages.len(), expected.messages.len());
        for (a, b) in chats[0].messages.iter().zip(&expected.messages) {
            assert_eq!(a.role, b.role);
            assert_eq!(a.text, b.text);
        }
        let plan = Plan::import(&store.scan()?, &account, &chats, project.to_str().unwrap())?;
        assert_eq!(plan.tasks.len(), 2);
        let h = store.execute(&plan, true, |_| {})?;
        let cat = store.scan()?;
        for (task, chat) in plan.tasks.iter().zip(&chats) {
            let stored = cat.tasks.iter().find(|t| t.id == task.id).unwrap();
            assert_eq!(
                stored.cwd,
                crate::platform::db_path(project.to_str().unwrap())
            );
            assert_eq!(
                store.collect_chats(std::slice::from_ref(stored), |_| {})?[0].messages,
                chat.messages
            );
        }
        store.verify_backup(&h.dir)?;
        store.apply(&store.undo_plan(&h, &cat)?, |_| {})?;
    }
    Ok(())
}

#[test]
fn mixed_message_blocks_roundtrip_and_reject_stale_selection() -> Result<()> {
    use crate::documents::{self, Format};
    use crate::exchange::*;
    let (temp, store, _, _, id) = fixture()?;
    let original = prepare(&store, &id, Action::Backup)?.tasks;
    let path = original[0].log.as_ref().unwrap();
    let code = "```rust\n    let 文本 = 42;\n```";
    let lines=[
        json!({"sessionId":id,"type":"message","role":"user","content":[{"type":"input_text","text":"<system-reminder>不应导出</system-reminder>"},{"text":"<user_query>第一段</user_query>"},{"type":"input_image","text":"不应导出"},{"text":"<user_query>第二段 🙂</user_query>"}]}),
        json!({"sessionId":id,"type":"message","role":"assistant","content":[{"type":"output_text","text":"示例"},{"type":"reasoning","text":"不应导出"},{"type":"text","text":code}]}),
        json!({"sessionId":id,"type":"message","role":"tool","content":"不应导出"}),
        json!({"sessionId":id,"type":"message","role":"user","content":"<user_query>还有什么？</user_query>"})
    ].map(|v|v.to_string()).join("\n");
    fs::write(path, &lines)?;
    assert!(store.collect_chats(&original, |_| {}).is_err());
    let tasks = prepare(&store, &id, Action::Backup)?.tasks;
    let chats = store.collect_chats(&tasks, |_| {})?;
    let msgs = &chats[0].messages;
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[0].text, "第一段\n第二段 🙂");
    assert_eq!(msgs[1].text, format!("示例\n{code}"));
    assert_eq!(msgs[2].role, Role::User);
    assert_eq!(msgs[2].text, "还有什么？");
    let wbe = temp.path().join("批量.wbe");
    write_wbe(&wbe, chats.clone(), "本机测试")?;
    let from = read_wbe(&wbe, "本机测试")?;
    assert_eq!(from, chats);
    for fmt in [Format::Doubao, Format::Html] {
        let file = temp.path().join(format!("示例.{}", fmt.ext()));
        let converted = temp.path().join(format!("转存.{}", fmt.ext()));
        documents::export(fmt, &file, &chats)?;
        documents::export(fmt, &converted, &from)?;
        let body = fs::read_to_string(file)?;
        assert_eq!(body, fs::read_to_string(converted)?);
        assert!(!body.contains("不应导出"));
        assert!(body.contains("    let 文本 = 42;") && body.contains("还有什么？"));
    }
    assert_eq!(fs::read_to_string(path)?, lines);
    Ok(())
}
