// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! Append to initialized desktop databases. No client command, project hook or model runs.
//! The primary DB and ZCode's desktop index are locked by the same IMMEDIATE transaction.
use super::*;
use crate::{
    files::create,
    history::{History, Record},
    retention::write_class,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::time::Duration;

const COMMON: &[&str] = &["session", "message", "part"];
const INDEX: &[&str] = &[
    "projects",
    "project_roots",
    "tasks",
    "task_group_admissions",
];

fn offline(client: Client, store: &Store) -> Result<()> {
    #[cfg(test)]
    if store.fixture {
        return Ok(());
    }
    let _ = store;
    let names: &[&str] = if client == Client::MiniMax {
        &[
            "mcode.exe",
            "minimax code.exe",
            "minimaxcode.exe",
            "minimax.exe",
        ]
    } else if client == Client::ZCode {
        &["zcode.exe", "zcode-cli.exe"]
    } else {
        &["opencode.exe", "opencode-cli.exe", "opencode-desktop.exe"]
    };
    ensure!(
        !processes_running(names)?,
        "请先完全退出 {}（包括托盘和终端），再导出。",
        client.name()
    );
    Ok(())
}

fn database_path(root: &Path, rel: &str, client: Client) -> Result<PathBuf> {
    let path = checked(root, Path::new(rel))?;
    ensure!(
        path.is_file(),
        "请先启动 {} 并创建一个本地会话，再退出客户端。未找到 {}",
        client.name(),
        path.display()
    );
    for suffix in ["-wal", "-shm", "-journal"] {
        checked(root, Path::new(&format!("{rel}{suffix}")))?;
    }
    Ok(path)
}

// Read the source through a second connection while the writer holds both reservations.
// Back up only the affected tables, never the client account or credential database tables.
fn snapshot(
    client: Client,
    dir: &Path,
    primary: &Path,
    index: Option<&Path>,
    ids: &[String],
) -> Result<String> {
    let file = dir.join("before/client.sqlite");
    create(&file, &[])?;
    let mut dst = Connection::open_with_flags(&file, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    dst.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;")?;
    dst.execute(
        "ATTACH DATABASE ?1 AS src",
        [primary.to_str().context("会话库路径无效")?],
    )?;
    if let Some(p) = index {
        dst.execute(
            "ATTACH DATABASE ?1 AS desktop",
            [p.to_str().context("任务索引路径无效")?],
        )?;
    }
    let tx = dst.transaction()?;
    tx.execute_batch("CREATE TABLE new_sessions(id TEXT PRIMARY KEY);CREATE TABLE saved_schema(name TEXT PRIMARY KEY, definition TEXT);")?;
    for id in ids {
        tx.execute("INSERT INTO new_sessions VALUES (?)", [id])?;
    }
    let tables: &[(&str, &[&str])] = match client {
        Client::MiniMax => &[("src", minimax::TABLES)],
        Client::ZCode => &[("src", COMMON), ("desktop", INDEX)],
        Client::OpenCode => &[("src", COMMON), ("src", &["project"])],
        _ => anyhow::bail!("不支持的数据库客户端"),
    };
    for &(schema, tables) in tables {
        for table in tables {
            let n=tx.execute(&format!("INSERT INTO saved_schema SELECT name,sql FROM {schema}.sqlite_schema WHERE type='table' AND name=?1"),[table])?;
            ensure!(n == 1, "客户端数据库缺少表 {table}");
            tx.execute_batch(&format!(
                "CREATE TABLE main.{table} AS SELECT * FROM {schema}.{table}"
            ))?;
        }
    }
    tx.commit()?;
    dst.execute_batch("DETACH src;")?;
    if index.is_some() {
        dst.execute_batch("DETACH desktop;")?;
    }
    integrity(&dst)?;
    drop(dst);
    fingerprint(&file)
}

pub(super) fn export(
    client: Client,
    store: &Store,
    root: &Path,
    chats: &[Chat],
    dir: &str,
    favorite: bool,
) -> Result<Delivery> {
    ensure!(
        !chats.is_empty() && client.database(),
        "请选择要迁移的对话和客户端"
    );
    let zcode = client == Client::ZCode;
    let mini = client == Client::MiniMax;
    for chat in chats {
        ensure!(
            chat.messages.first().is_some_and(|m| m.role == Role::User),
            "“{}”缺少开头的用户提问，无法建立回复关系。请取消勾选此对话后重试。",
            chat.title
        );
    }
    let folders = chats
        .iter()
        .map(|chat| project(chat, dir))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        root.is_dir(),
        "请先打开 {} 创建会话并退出，再重试。",
        client.name()
    );
    offline(client, store)?;
    let db = database_path(
        root,
        if mini {
            "v2/sqlite/runtime-state.sqlite"
        } else if zcode {
            "cli/db/db.sqlite"
        } else {
            "opencode.db"
        },
        client,
    )?;
    let index = if zcode {
        Some(database_path(root, "v2/tasks-index.sqlite", client)?)
    } else {
        None
    };
    let guard = store.backup_lock()?;
    let mut conn = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.busy_timeout(Duration::from_secs(3))?;
    conn.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;",
    )?;
    if let Some(index) = &index {
        conn.execute(
            "ATTACH DATABASE ?1 AS desktop",
            [index.to_str().context("索引路径无效")?],
        )?;
        conn.execute_batch("PRAGMA desktop.synchronous=FULL;")?;
    }
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .context("目标数据库繁忙，请退出客户端后重试")?;
    if mini {
        minimax::check(&tx).context("MiniMax Code v2 数据结构不兼容，未写入会话")?;
    } else {
        tx.prepare("SELECT id,project_id,slug,directory,path,title,version,time_created,time_updated FROM session LIMIT 0")?;
        if zcode {
            tx.prepare(
            "SELECT time_deleted,task_type,trace_id,title_source,last_outcome FROM session LIMIT 0",
        )?;
            tx.prepare("SELECT task_id,cli_title_source,cli_last_outcome,project_id FROM desktop.tasks LIMIT 0")?;
            ensure!(
                tx.prepare("SELECT 1 FROM desktop.hosts WHERE host_id='local' AND kind='local'")?
                    .exists([])?,
                "请在 ZCode 桌面端先打开一个本机项目并退出。"
            );
        } else {
            tx.prepare("SELECT id,worktree FROM project LIMIT 0")?;
            tx.prepare("SELECT model FROM session LIMIT 0")?;
        }
    }
    let ids = chats
        .iter()
        .map(|_| {
            if mini {
                format!("mvs_{}", uuid::Uuid::new_v4().simple())
            } else if zcode {
                format!("sess_{}", uid())
            } else {
                format!("ses_{}", &uuid::Uuid::new_v4().simple().to_string()[..26])
            }
        })
        .collect::<Vec<_>>();
    let plans = folders
        .iter()
        .map(|p| {
            if zcode || mini {
                Ok(None)
            } else {
                open_project(&tx, p).map(Some)
            }
        })
        .collect::<Result<Vec<_>>>()?;
    let folder = store.new_backup()?;
    let checksum = snapshot(client, &folder, &db, index.as_deref(), &ids)
        .context("创建目标客户端表快照失败，尚未写入会话")?;
    let rec = Record {
        version: 2,
        at: timestamp(),
        label: format!("导出到 {}", client.name()),
        count: chats.len(),
        database: checksum,
        original: Default::default(),
        changes: vec![],
        copies: Default::default(),
        undo_of: None,
    };
    let bytes = serde_json::to_vec_pretty(&rec)?;
    let digest = hash(&bytes);
    create(&folder.join("backup.json"), &bytes)?;
    write_class(&folder, &digest, favorite)?;
    let mut receipts = vec![];
    let mut files = Published::default();
    let result = (|| -> Result<()> {
        for (i, chat) in chats.iter().enumerate() {
            let cwd = folders[i].to_str().context("工作区路径无效")?;
            let id = &ids[i];
            let path = if mini {
                minimax::insert(&tx, root, chat, cwd, id, &mut files)?
            } else {
                if let Some(project) = &plans[i] {
                    open_session(&tx, chat, cwd, id, project)?;
                } else {
                    z_session(&tx, chat, cwd, id)?;
                };
                messages(&tx, chat, cwd, id, zcode)?;
                db.clone()
            };
            receipts.push(Receipt {
                title: chat.title.clone(),
                session_id: id.clone(),
                path,
                cwd: folders[i].clone(),
            });
        }
        for schema in if zcode {
            &["main", "desktop"][..]
        } else {
            &["main"][..]
        } {
            ensure!(
                tx.query_row(&format!("PRAGMA {schema}.quick_check"), [], |r| r
                    .get::<_, String>(0))?
                    == "ok",
                "目标库校验未通过"
            );
        }
        create(&folder.join("manifest.json"), &bytes)?;
        create(&folder.join("pending.sha256"), digest.as_bytes())?;
        offline(client, store)?;
        tx.commit()?;
        Ok(())
    })();
    result
        .map_err(|err| {
            if files.0.is_empty() {
                err
            } else {
                files.rollback(err)
            }
        })
        .with_context(|| {
            format!(
                "{} 写入中断，已保留写入前快照 {}。请核对客户端版本和数据库状态。",
                client.name(),
                folder.display()
            )
        })?;
    fs::rename(
        folder.join("pending.sha256"),
        folder.join("committed.sha256"),
    )
    .with_context(|| {
        format!(
            "会话已写入，备份标记未完成，请勿重复导出。请检查 {}",
            folder.display()
        )
    })?;
    let h = History {
        dir: folder,
        at: rec.at,
        label: rec.label,
        count: rec.count,
        undoable: false,
        files: 1,
        done: true,
        favorite,
        digest,
    };
    Ok(Delivery {
        receipts,
        backup: Some((h, guard)),
    })
}

// OpenCode represents non-repository workspaces under the global project.
fn open_project(c: &Connection, folder: &Path) -> Result<(String, String)> {
    let mut q = c.prepare(
        "SELECT id,worktree FROM project UNION SELECT project_id,directory FROM project_directory",
    )?;
    let registered = q
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for ancestor in folder.ancestors() {
        let name = crate::platform::path_key(&ancestor.to_string_lossy());
        if let Some((id, _)) = registered
            .iter()
            .find(|(_, root)| crate::platform::path_key(root) == name)
        {
            return Ok((
                id.clone(),
                crate::platform::db_path(&folder.strip_prefix(ancestor)?.to_string_lossy()),
            ));
        }
        ensure!(
            !ancestor.join(".git").try_exists()?,
            "请先在 OpenCode 打开 Git 项目 {}，退出后再迁移，以便对应正确的项目编号。",
            ancestor.display()
        );
    }
    let root = folder.ancestors().last().context("无效的项目根目录")?;
    let path = crate::platform::db_path(&folder.strip_prefix(root)?.to_string_lossy());
    Ok(("global".into(), path))
}
fn open_session(
    c: &Connection,
    chat: &Chat,
    cwd: &str,
    id: &str,
    project: &(String, String),
) -> Result<()> {
    if project.0 == "global" {
        c.execute("INSERT INTO project(id,worktree,time_created,time_updated,sandboxes) SELECT 'global','/',?1,?1,'[]' WHERE NOT EXISTS(SELECT 1 FROM project WHERE id='global')",[timestamp()])?;
    }
    c.execute("INSERT INTO session(id,project_id,slug,directory,path,title,version,time_created,time_updated) VALUES(?,?,?,?,?,?,'1.19.4',?,?)",
        params![id,project.0,format!("workbuddy-{}",&id[4..12]),crate::platform::db_path(cwd),project.1,chat.title,chat.created,chat.updated])?;
    Ok(())
}

fn z_session(c: &Connection, chat: &Chat, cwd: &str, id: &str) -> Result<()> {
    let slug = regex::Regex::new("[^a-z0-9._-]+")?
        .replace_all(&cwd.to_ascii_lowercase(), "-")
        .trim_matches('-')
        .chars()
        .take(80)
        .collect::<String>();
    let project = format!("proj_{slug}");
    let trace = uid();
    c.execute("INSERT INTO session(id,project_id,slug,directory,path,title,version,time_created,time_updated,task_type,title_source,time_title_updated,trace_id,permission) VALUES(?1,?2,?1,?3,?3,?4,'0.17.0',?5,?6,'interactive','custom',?6,?7,?8)",params![id,project,cwd,chat.title,chat.created,chat.updated,trace,r#"{"mode":"build"}"#])?;
    let existing=c.query_row("SELECT p.project_id FROM desktop.projects p JOIN desktop.project_roots r USING(project_id) WHERE p.host_id='local' AND p.deleted=0 AND (r.root_path=?1 COLLATE BINARY OR (?2 AND r.root_path=?1 COLLATE NOCASE)) ORDER BY r.is_primary DESC,p.position LIMIT 1",params![cwd,cfg!(windows)],|r|r.get::<_,String>(0)).optional()?;
    let project_id = if let Some(existing) = existing {
        existing
    } else {
        let project_id = uid();
        let base = Path::new(cwd)
            .file_name()
            .and_then(|v| v.to_str())
            .unwrap_or(cwd);
        let mut name = base.to_owned();
        let mut i = 1;
        let mut lookup = c.prepare(
            "SELECT 1 FROM desktop.projects WHERE host_id='local' AND deleted=0 AND name=?",
        )?;
        while lookup.exists([&name])? {
            i += 1;
            name = format!("{base} ({i})");
        }
        c.execute("INSERT INTO desktop.projects(project_id,host_id,name,position,created_at,updated_at) SELECT ?1,'local',?2,COALESCE(MAX(position),-1)+1,?3,?3 FROM desktop.projects",params![project_id,name,timestamp()])?;
        c.execute("INSERT INTO desktop.project_roots(project_id,root_path,position,is_primary) VALUES(?,?,0,1)",params![project_id,cwd])?;
        project_id
    };
    let status = if chat.completed {
        "completed"
    } else {
        "interrupted"
    };
    let meta = json!({"taskId":id,"traceId":trace,"title":chat.title,"titleOverridden":true,"workspacePath":cwd,"createdAt":chat.created,"updatedAt":chat.updated,"mode":"build","provider":"glm","status":status});
    c.execute("INSERT INTO desktop.tasks(workspace_key,workspace_path,task_id,title,task_status,provider,mode,created_at,updated_at,title_overridden,meta_json,searchable_text,host_id,root_path,project_id,cli_title,cli_title_source,cli_created_at,cli_updated_at,cli_deleted) VALUES(?1,?1,?2,?3,?8,'glm','build',?4,?5,1,?6,?3,'local',?1,?7,?3,'custom',?4,?5,0)",params![cwd,id,chat.title,chat.created,chat.updated,meta.to_string(),project_id,status])?;
    c.execute("INSERT INTO desktop.task_group_admissions(workspace_key,task_id,user_organized) VALUES(?,?,1)",params![cwd,id])?;
    Ok(())
}

// OpenCode orders equal-time messages by ID. Keep IDs increasing within the batch.
fn messages(c: &Connection, chat: &Chat, cwd: &str, sid: &str, zcode: bool) -> Result<()> {
    let mut parent = String::new();
    let workdir = if zcode {
        cwd.to_owned()
    } else {
        crate::platform::db_path(cwd)
    };
    let agent = if zcode { "zcode-agent" } else { "build" };
    // Reuse only a model identifier already selected for this exact directory.
    // The historical assistant remains attributed to WorkBuddy.
    let model = if zcode {
        json!({})
    } else {
        c.query_row(
            "SELECT json_extract(model,'$.providerID'), json_extract(model,'$.id')
            FROM session WHERE (directory=?1 COLLATE BINARY OR (?2 AND directory=?1 COLLATE NOCASE)) AND json_valid(model)
            AND json_type(model,'$.providerID')='text' AND json_type(model,'$.id')='text'
            ORDER BY time_updated DESC LIMIT 1",
            params![&workdir,cfg!(windows)],
            |r| Ok(json!({"providerID":r.get::<_,String>(0)?,"modelID":r.get::<_,String>(1)?})),
        )
        .optional()?
        .unwrap_or_else(|| json!({"providerID":"workbuddy","modelID":"history"}))
    };
    let mut at = chat.created;
    let mut msg=c.prepare(if zcode {"INSERT INTO message(id,session_id,time_created,time_updated,data,sequence) VALUES(?1,?2,?3,?3,?4,?5)"}else{"INSERT INTO message(id,session_id,time_created,time_updated,data) VALUES(?1,?2,?3,?3,?4)"})?;
    let mut part=c.prepare(if zcode {"INSERT INTO part(id,message_id,session_id,time_created,time_updated,data,sequence) VALUES(?1,?2,?3,?4,?4,?5,0)"}else{"INSERT INTO part(id,message_id,session_id,time_created,time_updated,data) VALUES(?1,?2,?3,?4,?4,?5)"})?;
    for (i, m) in chat.messages.iter().enumerate() {
        at = at.max(m.at);
        let suffix = if zcode {
            format!("{sid}_import_{i}")
        } else {
            format!(
                "{:012x}{}",
                ((chat.created as u64).wrapping_mul(4096) + i as u64) & 0xffffffffffff,
                &uuid::Uuid::new_v4().simple().to_string()[..14]
            )
        };
        let mid = format!("msg_{suffix}");
        let pid = if zcode {
            format!("part_{suffix}_text")
        } else {
            format!("prt_{suffix}")
        };
        let mut text = json!({"type":"text","text":m.text});
        if zcode {
            text["time"] = json!({"start":at,"end":at});
            text["metadata"] = json!({"migrationSource":"workbuddy"});
        }
        let data=if m.role==Role::User {
            parent=mid.clone();
            let mut v=json!({"role":"user","time":{"created":at},"agent":agent,"model":model});
            if zcode {v["metadata"]=json!({"migrationSource":"workbuddy"});}
            v
        } else {
            ensure!(!parent.is_empty(),"“{}”的第一条消息缺少对应用户提问，无法建立回复关系",chat.title);
            let mut v=json!({"role":"assistant","time":{"created":at,"completed":at},"parentID":parent,"agent":agent,"mode":"build","path":{"cwd":workdir,"root":workdir},"cost":0,"tokens":{"input":0,"output":0,"reasoning":0,"cache":{"read":0,"write":0}},"finish":"stop"});
            if !zcode {v["modelID"]=json!("history");v["providerID"]=json!("workbuddy");}
            v
        }.to_string();
        if zcode {
            msg.execute(params![mid, sid, at, data, i])?;
        } else {
            msg.execute(params![mid, sid, at, data])?;
        }
        part.execute(params![pid, mid, sid, at, text.to_string()])?;
    }
    let count:usize=c.query_row("SELECT COUNT(*) FROM message m JOIN part p ON p.message_id=m.id AND p.session_id=m.session_id WHERE m.session_id=?",[sid],|r|r.get(0))?;
    ensure!(count == chat.messages.len(), "写入后的消息数量不符");
    Ok(())
}
