// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! On-disk conversation formats for the terminal clients. No provider settings, tools
//! or approvals are copied. All project and session identifiers are generated locally.
use super::*;
use crate::exchange::Message;

pub(super) fn base36(mut n: u32) -> String {
    let mut digits = Vec::new();
    loop {
        digits.push(char::from_digit(n % 36, 36).unwrap());
        n /= 36;
        if n == 0 {
            break;
        }
    }
    digits.into_iter().rev().collect()
}

// MiniMax and Pi both use Pi messages. Usage reflects the local import, not a model call.
pub(super) fn pi_message(m: &Message) -> Value {
    let content = json!([{"type":"text","text":m.text}]);
    if m.role == Role::User {
        json!({"role":"user","content":content,"timestamp":m.at})
    } else {
        json!({"role":"assistant","content":content,"timestamp":m.at,
            "api":"openai-completions","provider":"workbuddy","model":"history","stopReason":"stop",
            "usage":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"totalTokens":0,
            "cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}}})
    }
}

pub(super) fn pi(chat: &Chat, cwd: &str, id: &str) -> Result<(PathBuf, Vec<u8>, String)> {
    // Pi strips the leading root separator before encoding the workspace.
    let project = cwd.strip_prefix('/').unwrap_or(cwd);
    let key = format!("--{}--", project.replace(['/', '\\', ':'], "-"));
    ensure!(
        key.encode_utf16().count() <= 255 && (cfg!(windows) || key.len() <= 255),
        "Pi 的工作区目录名过长，请换用较短的本机目录"
    );
    let started = iso(chat.created)?;
    let file = format!("{}_{id}.jsonl", started.replace([':', '.'], "-"));
    let mut out = Vec::new();
    line(
        &mut out,
        json!({"type":"session","version":3,"id":id,"timestamp":started,"cwd":cwd}),
    )?;
    let mut parent = None::<String>;
    for m in &chat.messages {
        let next = uid();
        line(
            &mut out,
            json!({"type":"message","id":next,"parentId":parent,
             "timestamp":iso(m.at)?,"message":pi_message(m)}),
        )?;
        parent = Some(next);
    }
    line(
        &mut out,
        json!({"type":"session_info","id":uid(),"parentId":parent,
        "timestamp":iso(chat.updated)?,"name":chat.title}),
    )?;
    Ok((
        Path::new("sessions").join(key).join(file),
        out,
        id.to_owned(),
    ))
}

fn kimi_key(cwd: &str) -> String {
    let normalized = cwd.trim_end_matches('/');
    let leaf = normalized
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let mut slug = String::new();
    for ch in leaf.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            slug.push(ch);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    let slug = slug[..slug.len().min(40)].trim_matches('-');
    let slug = if matches!(slug, "" | "." | "..") {
        "workspace"
    } else {
        slug
    };
    format!("wd_{slug}_{}", &hash(normalized.as_bytes())[..12])
}

pub(super) fn kimi(chat: &Chat, cwd: &str, id: &str, root: &Path) -> Result<Transcript> {
    let sid = format!("ses_{id}");
    let cwd = crate::platform::db_path(cwd);
    let dir = Path::new("sessions").join(kimi_key(&cwd)).join(&sid);
    let main = dir.join("agents/main");
    let mut wire = Vec::new();
    line(
        &mut wire,
        json!({"type":"metadata","protocol_version":"1.0","created_at":chat.created}),
    )?;
    let mut turn = 0;
    let mut last_prompt = String::new();
    for (i, m) in chat.messages.iter().enumerate() {
        let text = json!([{"type":"text","text":m.text}]);
        if m.role == Role::User || i == 0 {
            if i != 0 {
                turn += 1;
            }
            let (origin, input) = if m.role == Role::User {
                last_prompt = m.text.chars().take(200).collect();
                (json!({"kind":"user"}), text.clone())
            } else {
                (
                    json!({"kind":"system_trigger","name":"imported_orphan"}),
                    json!([]),
                )
            };
            line(
                &mut wire,
                json!({"type":"turn.prompt","agentId":"main","input":input,"origin":origin,"time":m.at}),
            )?;
        }
        line(
            &mut wire,
            json!({"type":"context.append_message","message":{"role":m.role,"content":text,"toolCalls":[]}}),
        )?;
        if m.role == Role::Assistant
            && chat
                .messages
                .get(i + 1)
                .is_none_or(|m| m.role == Role::User)
        {
            line(
                &mut wire,
                json!({"type":"turn.ended","agentId":"main","turnId":turn,"reason":"completed","time":m.at}),
            )?;
        }
    }
    let state = json!({"id":sid,"version":2,"cwd":cwd,"createdAt":chat.created,"updatedAt":chat.updated,
        "archived":false,"title":chat.title,"titleKind":"custom","isCustomTitle":true,"lastPrompt":last_prompt,
        "lastTurnReason":if chat.completed {"completed"}else{"cancelled"},
        "agents":{"main":{"homedir":crate::platform::db_path(&root.join(&main).to_string_lossy()),"type":"main","parentAgentId":null}},
        "custom":{"imported_from":"workbuddy"}});
    // state.json is the discovery point. Publish it last and let the CLI update its own index.
    Ok(Transcript {
        session_id: sid,
        files: vec![
            (main.join("wire.jsonl"), wire),
            (dir.join("state.json"), serde_json::to_vec(&state)?),
        ],
    })
}
