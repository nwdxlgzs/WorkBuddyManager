// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! MiniMax Code v2 stores the visible transcript in SQLite. On the next turn
//! the runtime reads the independent canonical history from messages.jsonl.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::{Connection, params};

pub(super) const TABLES: &[&str] = &[
    "local_runtime_sessions",
    "local_runtime_message_rows",
    "local_runtime_message_row_migrations",
    "local_runtime_projects",
];

pub(super) fn check(c: &Connection) -> Result<()> {
    c.prepare("SELECT session_id,record_json,columnar_version,history_relative_dir,project_id,project_workspace_dir,session_kind FROM local_runtime_sessions LIMIT 0")?;
    c.prepare(
        "SELECT session_id,msg_id,turn_id,data_json,source FROM local_runtime_message_rows LIMIT 0",
    )?;
    c.prepare("SELECT session_id,display_rows_backfilled_at_ms FROM local_runtime_message_row_migrations LIMIT 0")?;
    ensure!(c.prepare("SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='trg_local_runtime_project_session_insert_v5' AND tbl_name='local_runtime_sessions'")?.exists([])?,"MiniMax Code 的项目索引版本不匹配，请先检查版本");
    Ok(())
}

pub(super) fn insert(
    c: &Connection,
    root: &Path,
    chat: &Chat,
    cwd: &str,
    id: &str,
    files: &mut Published,
) -> Result<PathBuf> {
    let ts =
        chrono::DateTime::<Utc>::from_timestamp_millis(chat.created).context("对话时间无效")?;
    let relative = format!(
        "{}-session_{}",
        ts.format("%Y/%m/%d/%H-%M-%S-%3f"),
        URL_SAFE_NO_PAD.encode(id)
    );
    let dir = Path::new("v2/sessions").join(&relative);
    ensure!(
        !checked(root, &dir)?.try_exists()?,
        "会话目录已存在，已停止写入"
    );
    // This compatibility field is hidden from pre-v2 readers. Current clients use the
    // columnar record, including the visible flag and the project assignment trigger.
    let legacy = json!({"sessionId":id,"agentName":"__local_runtime_v2__","workspaceDir":cwd,
        "runtime":"pi-agent","sessionType":"branch","archived":true,"visibility":"hidden",
        "status":"idle","createdAtMs":chat.created,"updatedAtMs":chat.updated});
    let extra = json!({"titleSource":"manual","appMode":"coding","origin":"user",
        "sessionDataVersion":4,"sessionOrigin":"local-runtime"});
    c.execute("INSERT INTO local_runtime_sessions(
        session_id,record_json,updated_at_ms,columnar_version,agent_name,runtime,session_type,
        status,archived,visibility,session_kind,workspace_dir,project_workspace_dir,title,
        created_at_ms,extra_data_json,history_relative_dir)
        VALUES (?1,?2,?3,3,'mavis','pi-agent','branch','idle',0,'visible','conversation',?4,?4,?5,?6,?7,?8)",
        params![id,legacy.to_string(),chat.updated,cwd,chat.title,chat.created,extra.to_string(),relative])?;
    let mut insert = c.prepare(
        "INSERT INTO local_runtime_message_rows(session_id,msg_id,role,turn_id,
        created_at_ms,data_json,source) VALUES(?,?,?,?,?,?,'api')",
    )?;
    let mut history = Vec::new();
    let mut turn = String::new();
    for m in &chat.messages {
        let user = m.role == Role::User;
        if user {
            turn = format!("turn_{}", uuid::Uuid::new_v4().simple());
        }
        let role = if user { "user" } else { "assistant" };
        let prefix = if user { "msg-user-v1-" } else { "msg-" };
        let mid = format!("{prefix}{}", uuid::Uuid::new_v4().simple());
        let mut row = json!({"role":role,"msg_id":mid,"msg_content":m.text,"msg_type":1,"timestamp":m.at,
            "turnId":turn,"query_key":format!("turn:{turn}"),"source":"api"});
        if !user {
            row["turn_id"] = json!(turn);
            row["finish_reason"] = json!("stop");
            row["canonical_message_id"] = json!(mid);
        }
        insert.execute(params![id, mid, role, turn, m.at, row.to_string()])?;
        line(
            &mut history,
            json!({"message_id":mid,"turn_id":turn,"message":formats::pi_message(m)}),
        )?;
    }
    c.execute("INSERT INTO local_runtime_message_row_migrations(session_id,display_rows_backfilled_at_ms) VALUES(?,?)",params![id,timestamp()])?;
    let count:usize=c.query_row("SELECT COUNT(*) FROM local_runtime_message_rows m JOIN local_runtime_sessions s USING(session_id)
        JOIN local_runtime_projects p USING(project_id) WHERE s.session_id=?1 AND p.workspace_dir=?2",params![id,cwd],|r|r.get(0))?;
    ensure!(
        count == chat.messages.len(),
        "MiniMax Code 的消息或项目关联校验失败"
    );
    // The runtime generates its manifest when it first opens the history directory.
    let rel = dir.join("messages.jsonl");
    files.write(root, &rel, &history)?;
    Ok(root.join(rel))
}
