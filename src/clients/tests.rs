// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
use super::*;
use crate::{
    retention::Disposition,
    tests::{fixture, sample_chat},
};
use rusqlite::Connection;

fn schema(base: &Path, client: Client) -> Result<PathBuf> {
    let z = client == Client::ZCode;
    let path = base.join(if z { "cli/db/db.sqlite" } else { "opencode.db" });
    fs::create_dir_all(path.parent().unwrap())?;
    let c = Connection::open(&path)?;
    c.execute_batch("PRAGMA journal_mode=WAL;
        CREATE TABLE session(id TEXT PRIMARY KEY, project_id TEXT,slug TEXT,directory TEXT,path TEXT,title TEXT,version TEXT,time_created INTEGER,time_updated INTEGER,task_type TEXT,title_source TEXT,time_title_updated INTEGER,trace_id TEXT,permission TEXT,time_deleted INTEGER,last_outcome TEXT,model TEXT);
        CREATE TABLE message(id TEXT PRIMARY KEY,session_id TEXT REFERENCES session(id),time_created INTEGER,time_updated INTEGER,data TEXT,sequence INTEGER);
        CREATE TABLE part(id TEXT PRIMARY KEY,session_id TEXT REFERENCES session(id),message_id TEXT REFERENCES message(id),time_created INTEGER,time_updated INTEGER,data TEXT,sequence INTEGER);
        CREATE TABLE account(unrelated TEXT); INSERT INTO account VALUES ('excluded');
        INSERT INTO session(id,title) VALUES('existing','保留原对话');")?;
    if z {
        fs::create_dir_all(base.join("v2"))?;
        let desktop = Connection::open(base.join("v2/tasks-index.sqlite"))?;
        desktop.execute_batch("PRAGMA journal_mode=WAL;
            CREATE TABLE hosts(host_id TEXT PRIMARY KEY,kind TEXT); INSERT INTO hosts VALUES('local','local');
            CREATE TABLE projects(project_id TEXT PRIMARY KEY,host_id TEXT,name TEXT,position INTEGER,created_at INTEGER,updated_at INTEGER,deleted INTEGER DEFAULT 0);
            CREATE TABLE project_roots(project_id TEXT REFERENCES projects(project_id),root_path TEXT,position INTEGER,is_primary INTEGER);
            CREATE TABLE tasks(workspace_key TEXT,workspace_path TEXT,task_id TEXT PRIMARY KEY,title TEXT,task_status TEXT,provider TEXT,mode TEXT,created_at INTEGER,updated_at INTEGER,title_overridden INTEGER,meta_json TEXT,searchable_text TEXT,host_id TEXT,root_path TEXT,project_id TEXT,cli_title TEXT,cli_title_source TEXT,cli_created_at INTEGER,cli_updated_at INTEGER,cli_deleted INTEGER,cli_last_outcome TEXT);
            CREATE TABLE task_group_admissions(workspace_key TEXT,task_id TEXT,user_organized INTEGER);")?;
    } else {
        c.execute_batch("CREATE TABLE project(id TEXT PRIMARY KEY,worktree TEXT,time_created INTEGER,time_updated INTEGER,sandboxes TEXT);
            CREATE TABLE project_directory(project_id TEXT,directory TEXT);")?;
    }
    Ok(path)
}

#[test]
fn database_exports_preserve_history_and_backups() -> Result<()> {
    for client in [Client::OpenCode, Client::ZCode] {
        let (temp, store, ..) = fixture()?;
        let base = temp.path().join(client.name());
        let db = schema(&base, client)?;
        let proj = temp.path().join("演示 项目");
        fs::create_dir_all(&proj)?;
        let z = client == Client::ZCode;
        let mut chat = sample_chat();
        chat.cwd = proj.display().to_string();
        for m in &mut chat.messages {
            m.at = chat.created;
        }
        let mut second = chat.clone();
        second.messages.pop();
        let delivery = database::export(client, &store, &base, &[chat.clone(), second], "", z)?;
        assert_eq!(delivery.receipts.len(), 2);
        assert_ne!(
            delivery.receipts[0].session_id,
            delivery.receipts[1].session_id
        );
        let id = delivery.receipts[0].session_id.as_str();
        let conn = Connection::open(db)?;
        assert_eq!(
            conn.query_row("SELECT title FROM session WHERE id='existing'", [], |r| {
                r.get::<_, String>(0)
            })?,
            "保留原对话"
        );
        assert_eq!(
            conn.query_row("SELECT count(*) FROM session", [], |r| r.get::<_, usize>(0))?,
            3
        );
        let texts=conn.prepare("SELECT json_extract(p.data,'$.text') FROM part p JOIN message m ON p.message_id=m.id WHERE p.session_id=? ORDER BY m.sequence,m.id")?.query_map([id],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        assert_eq!(
            texts,
            chat.messages
                .iter()
                .map(|m| m.text.as_str())
                .collect::<Vec<_>>()
        );
        if z {
            let idx = Connection::open(base.join("v2/tasks-index.sqlite"))?;
            assert_eq!(
                idx.query_row("SELECT count(*) FROM projects", [], |r| r
                    .get::<_, usize>(0))?,
                1
            );
            assert_eq!(
                idx.query_row(
                    "SELECT count(*) FROM tasks JOIN projects USING(project_id)",
                    [],
                    |r| r.get::<_, usize>(0)
                )?,
                2
            );
        }
        let (history, lock) = delivery.backup.unwrap();
        let record = store.verify_backup(&history.dir)?;
        assert_eq!(record.version, 2);
        let before = Connection::open(history.dir.join("before/client.sqlite"))?;
        assert_eq!(
            before.query_row("SELECT count(*) FROM session", [], |r| r.get::<_, usize>(0))?,
            1
        );
        assert!(
            !before
                .prepare("SELECT 1 FROM sqlite_schema WHERE name='account'")?
                .exists([])?
        );
        drop(before);
        assert!(!history.undoable && history.favorite == z);
        assert!(store.delete_backup(&history).is_err());
        store.finish_reserved(
            &history,
            if z {
                Disposition::Keep
            } else {
                Disposition::Delete
            },
            lock,
        )?;
        assert_eq!(store.history()?.len(), usize::from(z));
        if z {
            store.delete_backup(&history)?;
        }
        assert!(!history.dir.exists());
    }
    Ok(())
}

#[test]
fn database_export_rolls_back_both_databases() -> Result<()> {
    let (temp, store, ..) = fixture()?;
    let base = temp.path().join("ZCode");
    let db = schema(&base, Client::ZCode)?;
    let idx = Connection::open(base.join("v2/tasks-index.sqlite"))?;
    idx.execute_batch("CREATE TRIGGER fail_second BEFORE INSERT ON tasks WHEN NEW.title='reject' BEGIN SELECT RAISE(ABORT,'stop'); END;")?;
    let mut chat = sample_chat();
    chat.cwd = base.display().to_string();
    let mut second = chat.clone();
    second.title = "reject".into();
    let result = database::export(Client::ZCode, &store, &base, &[chat, second], "", false);
    assert!(result.is_err());
    assert_eq!(
        Connection::open(db)?
            .query_row("SELECT count(*) FROM session", [], |r| r.get::<_, usize>(0))?,
        1
    );
    assert_eq!(
        idx.query_row("SELECT count(*) FROM tasks", [], |r| r.get::<_, usize>(0))?,
        0
    );
    assert_eq!(
        idx.query_row("SELECT count(*) FROM projects", [], |r| r
            .get::<_, usize>(0))?,
        0
    );
    let h = store.history()?.remove(0);
    assert!(!h.done && store.delete_backup(&h).is_err());
    Ok(())
}

#[test]
fn harness_separate_frames_and_multiturn() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("中文 ~ 测试");
    fs::create_dir(&dir)?;
    let chat = sample_chat();
    let mut more = chat.clone();
    more.messages.pop();
    more.messages.insert(2, chat.messages[1].clone());
    let receipts = Client::Harness.export_to(
        &tmp.path().join(".dsh"),
        &[chat.clone(), more],
        dir.to_str().unwrap(),
    )?;
    assert_ne!(receipts[0].path, receipts[1].path);
    for receipt in receipts {
        assert!(
            receipt
                .path
                .to_string_lossy()
                .contains("~4E2D~6587~0020~007E~0020~6D4B~8BD5")
        );
        let bytes = fs::read(&receipt.path)?;
        let size = zstd::zstd_safe::find_frame_compressed_size(&bytes).unwrap();
        let header: Value = serde_json::from_slice(&zstd::decode_all(&bytes[..size])?)?;
        assert_eq!(header["version"], 4);
        assert_eq!(header["id"], receipt.session_id.as_str());
        assert_eq!(header["cwd"], dir.to_str().unwrap());
        let events = String::from_utf8(zstd::decode_all(&bytes[size..])?)?
            .lines()
            .map(serde_json::from_str::<Value>)
            .collect::<serde_json::Result<Vec<_>>>()?;
        for (i, event) in events.iter().enumerate() {
            assert_eq!(event["seq"], i);
        }
        assert!(
            events
                .iter()
                .any(|v| v["type"] == "session/title" && v["data"]["title"] == chat.title)
        );
        assert_eq!(
            events
                .iter()
                .filter(|v| v["type"] == "user/message")
                .count(),
            2
        );
        assert_eq!(events.last().unwrap()["type"], "turn/end");
    }
    Ok(())
}

#[test]
fn registered_repository_and_directory_model() -> Result<()> {
    let (tmp, store, ..) = fixture()?;
    let base = tmp.path().join("oc");
    let db = schema(&base, Client::OpenCode)?;
    let git = tmp.path().join("git");
    fs::create_dir_all(git.join(".git"))?;
    let sub = git.join("中文 子目录");
    fs::create_dir(&sub)?;
    let mut chat = sample_chat();
    chat.cwd = sub.to_string_lossy().to_string();
    let export = || {
        database::export(
            Client::OpenCode,
            &store,
            &base,
            std::slice::from_ref(&chat),
            "",
            false,
        )
    };
    assert!(export().is_err());
    assert!(store.history()?.is_empty());
    let c = Connection::open(db)?;
    c.execute(
        "INSERT INTO project(id,worktree) VALUES('repo',?)",
        [git.to_str().unwrap()],
    )?;
    c.execute(
        "UPDATE session SET directory=?,model=? WHERE id='existing'",
        rusqlite::params![
            chat.cwd.replace('\\', "/"),
            r#"{"providerID":"local","id":"default"}"#
        ],
    )?;
    let delivery = export()?;
    let id = &delivery.receipts[0].session_id;
    assert_eq!(
        c.query_row(
            "SELECT path FROM session WHERE id=? AND project_id='repo'",
            [id],
            |r| r.get::<_, String>(0)
        )?,
        "中文 子目录"
    );
    assert_eq!(c.query_row("SELECT json_extract(data,'$.model.modelID') FROM message WHERE session_id=? ORDER BY id LIMIT 1",[id],|r|r.get::<_,String>(0))?,"default");
    Ok(())
}

// Optional integration harness. The test only targets this preinitialized, disposable lab.
#[test]
#[ignore = "requires a disposable OpenCode, ZCode and Harness profile"]
fn native_client_samples() -> Result<()> {
    ensure!(
        env::var_os("WBM_VERIFY_NATIVE_CLIENTS").is_some(),
        "未启用隔离客户端测试"
    );
    let lab = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/portcheck");
    plain(&lab)?;
    ensure!(
        fs::read_to_string(lab.join("fixture.txt"))? == "synthetic",
        "未初始化隔离测试目录"
    );
    let h = checked(&lab, Path::new("home"))?;
    let store = Store {
        root: lab.join(".workbuddy"),
        backups: lab.join("backups"),
        fixture: true,
    };
    let wd = lab.join("测试 项目");
    let mut chat = sample_chat();
    chat.cwd = wd.display().to_string();
    chat.completed = true;
    let mut partial = chat.clone();
    partial.messages.pop();
    partial.completed = false;
    partial.title = "观测站测试 · 等待回复".into();
    partial.updated = partial.messages.last().unwrap().at;
    for client in Client::ALL {
        println!("{} installed={}", client.name(), client.installed());
    }
    for (client, rel) in [
        (Client::OpenCode, "XDG_DATA_HOME/opencode"),
        (Client::ZCode, ".zcode"),
    ] {
        let base = checked(&h, Path::new(rel))?;
        let delivery = database::export(
            client,
            &store,
            &base,
            &[chat.clone(), partial.clone()],
            "",
            false,
        )?;
        let (h, lock) = delivery.backup.unwrap();
        store.verify_backup(&h.dir)?;
        store.finish_reserved(&h, Disposition::Keep, lock)?;
        assert_eq!(delivery.receipts.len(), 2);
        assert_ne!(
            delivery.receipts[0].session_id,
            delivery.receipts[1].session_id
        );
        fs::write(
            lab.join(format!("{}-partial.txt", client.name())),
            &delivery.receipts[1].session_id,
        )?;
        fs::write(
            lab.join(format!("{}.txt", client.name())),
            &delivery.receipts[0].session_id,
        )?;
    }
    let mut extra = chat.clone();
    extra.messages.pop();
    extra.messages.insert(2, chat.messages[1].clone());
    let receipts = Client::Harness.export_to(
        &checked(&h, Path::new(".dsh"))?,
        &[chat, extra, partial],
        "",
    )?;
    fs::write(
        lab.join("harness.json"),
        serde_json::to_vec(&[&receipts[0].path, &receipts[1].path, &receipts[2].path])?,
    )?;
    Ok(())
}

#[test]
fn cli_file_targets_round_trip_and_preflight() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let folder = tmp.path().join("观测站 练习");
    fs::create_dir(&folder)?;
    let mut chat = sample_chat();
    chat.cwd = folder.display().to_string();
    let mut partial = chat.clone();
    partial.messages.pop();
    for client in [Client::Pi, Client::Kimi, Client::Trae, Client::Qoder] {
        let root = tmp.path().join(client.name()).join("data");
        let mut missing = chat.clone();
        missing.cwd = tmp.path().join("missing").display().to_string();
        assert!(
            client
                .export_to(&root, &[chat.clone(), missing], "")
                .is_err()
        );
        assert!(!root.exists());
        let r = client.export_to(&root, &[chat.clone(), partial.clone()], "")?;
        assert_ne!(r[0].session_id, r[1].session_id);
        for (receipt, original) in r.iter().zip([&chat, &partial]) {
            let raw = fs::read_to_string(&receipt.path)?;
            let data = raw
                .lines()
                .map(serde_json::from_str::<Value>)
                .collect::<serde_json::Result<Vec<_>>>()?;
            let command = client.resume_command(&receipt.session_id).unwrap();
            assert!(command.ends_with(&receipt.session_id));
            assert!(!command.contains(&original.title));
            let mut pairs = vec![];
            for v in &data {
                let msg = match client {
                    Client::Qoder if v["type"] != "custom-title" => &v["message"],
                    Client::Trae if v["type"] == "response_item" => &v["payload"],
                    Client::Pi if v["type"] == "message" => &v["message"],
                    Client::Kimi if v["type"] == "context.append_message" => &v["message"],
                    _ => continue,
                };
                let text = msg["content"]
                    .as_str()
                    .or_else(|| msg["content"][0]["text"].as_str())
                    .unwrap();
                pairs.push((msg["role"].clone(), text));
            }
            assert_eq!(
                pairs,
                original
                    .messages
                    .iter()
                    .map(|m| (json!(m.role), m.text.as_str()))
                    .collect::<Vec<_>>()
            );
            match client {
                Client::Pi => {
                    let key = receipt
                        .path
                        .parent()
                        .unwrap()
                        .file_name()
                        .unwrap()
                        .to_string_lossy();
                    let cwd = chat.cwd.trim_start_matches('/');
                    assert_eq!(key, format!("--{}--", cwd.replace(['/', '\\', ':'], "-")));
                    assert_eq!(data[0]["version"], 3);
                    assert_eq!(data[0]["cwd"], chat.cwd);
                    assert!(data[1]["parentId"].is_null());
                    for pair in data[1..].windows(2) {
                        assert_eq!(pair[0]["id"], pair[1]["parentId"]);
                    }
                    assert_eq!(data.last().unwrap()["name"], chat.title);
                }
                Client::Kimi => {
                    let session = receipt.path.ancestors().nth(3).unwrap();
                    let state: Value =
                        serde_json::from_slice(&fs::read(session.join("state.json"))?)?;
                    assert_eq!(state["title"], chat.title);
                    assert_eq!(state["id"], receipt.session_id);
                    assert_eq!(
                        data.iter().filter(|v| v["type"] == "turn.prompt").count(),
                        2
                    );
                    assert!(
                        session
                            .parent()
                            .unwrap()
                            .file_name()
                            .unwrap()
                            .to_string_lossy()
                            .starts_with("wd_workspace_")
                    );
                }
                Client::Qoder => {
                    assert_eq!(data.last().unwrap()["customTitle"], chat.title);
                    assert_eq!(data[1]["parentUuid"], data[0]["uuid"]);
                }
                Client::Trae => {
                    assert_eq!(data[0]["payload"]["model_provider"], "trae");
                    assert_eq!(data[0]["payload"]["id"], receipt.session_id);
                }
                _ => unreachable!(),
            }
        }
    }
    Ok(())
}

#[test]
fn file_rollback_preserves_changes_and_existing_files() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut files = Published::default();
    files.write(root, Path::new("dir/wire.jsonl"), b"first")?;
    files.write(root, Path::new("dir/state.json"), b"second")?;
    fs::write(root.join("dir/state.json"), b"changed")?;
    let error = files
        .write(root, Path::new("dir/state.json"), b"conflict")
        .unwrap_err();
    let _ = files.rollback(error);
    assert_eq!(fs::read(root.join("dir/state.json"))?, b"changed");
    assert!(!root.join("dir/wire.jsonl").exists());
    Ok(())
}

#[test]
fn mini_snapshots_and_double_write_rollback() -> Result<()> {
    let (tmp, store, ..) = fixture()?;
    let root = tmp.path().join("minimax");
    fs::create_dir_all(root.join("v2/sqlite"))?;
    let c = Connection::open(root.join("v2/sqlite/runtime-state.sqlite"))?;
    c.execute_batch("PRAGMA journal_mode=WAL;
        CREATE TABLE local_runtime_projects(project_id INTEGER PRIMARY KEY,workspace_dir TEXT UNIQUE,session_count INTEGER DEFAULT 0);
        CREATE TABLE local_runtime_sessions(session_id TEXT PRIMARY KEY,record_json TEXT,updated_at_ms INTEGER,columnar_version INTEGER,agent_name TEXT,runtime TEXT,session_type TEXT,status TEXT,archived INTEGER,visibility TEXT,session_kind TEXT,workspace_dir TEXT,project_workspace_dir TEXT,title TEXT,created_at_ms INTEGER,extra_data_json TEXT,history_relative_dir TEXT,project_id INTEGER);
        CREATE TABLE local_runtime_message_rows(session_id TEXT,msg_id TEXT,role TEXT,turn_id TEXT,created_at_ms INTEGER,data_json TEXT,source TEXT);
        CREATE TABLE local_runtime_message_row_migrations(session_id TEXT,display_rows_backfilled_at_ms INTEGER);
        CREATE TRIGGER trg_local_runtime_project_session_insert_v5 AFTER INSERT ON local_runtime_sessions BEGIN
        INSERT INTO local_runtime_projects(workspace_dir,session_count) VALUES(NEW.workspace_dir,1) ON CONFLICT(workspace_dir) DO UPDATE SET session_count=session_count+1;
        UPDATE local_runtime_sessions SET project_id=(SELECT project_id FROM local_runtime_projects WHERE workspace_dir=NEW.workspace_dir) WHERE session_id=NEW.session_id; END;
        CREATE TRIGGER fail_late BEFORE INSERT ON local_runtime_sessions WHEN NEW.title='reject' BEGIN SELECT RAISE(ABORT,'stop'); END;")?;
    let mut chat = sample_chat();
    chat.cwd = root.display().to_string();
    let mut second = chat.clone();
    second.title = "reject".into();
    let export = |a: &[Chat]| database::export(Client::MiniMax, &store, &root, a, "", true);
    assert!(export(&[chat.clone(), second]).is_err());
    assert_eq!(
        c.query_row("SELECT count(*) FROM local_runtime_projects", [], |r| r
            .get::<_, usize>(
            0
        ))?,
        0
    );
    fn count_files(path: &Path) -> Result<usize> {
        let mut n = 0;
        for f in fs::read_dir(path)? {
            let path = f?.path();
            n += if path.is_dir() {
                count_files(&path)?
            } else {
                1
            };
        }
        Ok(n)
    }
    assert_eq!(count_files(&root.join("v2/sessions"))?, 0);
    let delivered = export(&[chat.clone(), chat.clone()])?;
    let (h, lock) = delivered.backup.unwrap();
    assert!(h.favorite && !h.undoable);
    store.verify_backup(&h.dir)?;
    store.finish_reserved(&h, Disposition::Keep, lock)?;
    assert_eq!(count_files(&root.join("v2/sessions"))?, 2);
    for receipt in delivered.receipts {
        let raw = fs::read_to_string(&receipt.path)?;
        let records = raw
            .lines()
            .map(serde_json::from_str::<Value>)
            .collect::<serde_json::Result<Vec<_>>>()?;
        for (row, m) in records.iter().zip(&chat.messages) {
            assert!(row["message_id"].as_str().unwrap().starts_with("msg-"));
            assert_eq!(row["message"]["content"][0]["text"], m.text);
        }
        assert_eq!(records.len(), 4);
        assert_eq!(records[0]["turn_id"], records[1]["turn_id"]);
        assert_ne!(records[1]["turn_id"], records[2]["turn_id"]);
    }
    Ok(())
}
