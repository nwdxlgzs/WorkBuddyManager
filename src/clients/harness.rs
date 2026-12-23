// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! DeepSeek Harness v4. The header and the event stream must be separate zstd frames.
use super::*;
use std::io::Write;

fn project_key(cwd: &str) -> String {
    let mut key = String::new();
    let mut separator = false;
    for n in cwd.encode_utf16() {
        let ch = char::from_u32(n as u32).unwrap_or(char::REPLACEMENT_CHARACTER);
        if matches!(ch, ':' | '/' | '\\') {
            if !separator {
                key.push('-');
            }
            separator = true;
        } else {
            separator = false;
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                key.push(ch);
            } else {
                key.push_str(&format!("~{n:04X}"));
            }
        }
    }
    key.truncate(251);
    format!("--{key}--")
}

fn frame(out: &mut Vec<u8>, bytes: &[u8]) -> Result<()> {
    let mut encoder = zstd::Encoder::new(out, 3)?;
    encoder.include_checksum(true)?;
    encoder.set_pledged_src_size(Some(bytes.len() as u64))?;
    encoder.write_all(bytes)?;
    encoder.finish()?;
    Ok(())
}

pub(super) fn transcript(chat: &Chat, cwd: &str, uuid: &str) -> Result<(PathBuf, Vec<u8>, String)> {
    let id = format!("session-{uuid}");
    let path = Path::new("sessions")
        .join(project_key(cwd))
        .join(&id)
        .join("session.v4.jsonl.zstd");
    let mut header = vec![];
    line(
        &mut header,
        json!({"type":"session","version":4,"id":id,"createdAt":chat.created,"cwd":cwd,"isSeeded":false,"delegationDepth":0}),
    )?;
    let mut out = vec![];
    frame(&mut out, &header)?;
    let mut events = vec![];
    let mut seq = 0;
    let mut time = chat.created;
    let mut push = |at: i64, kind: &str, data: Value| -> Result<()> {
        time = time.max(at);
        let mut event = json!({"seq":seq,"type":kind,"time":time,"data":data});
        if kind.ends_with("/message") {
            event["surfaceOp"] = json!("append");
        }
        line(&mut events, event)?;
        seq += 1;
        Ok(())
    };
    let mut turn = 0;
    let mut step = 1;
    for (i, m) in chat.messages.iter().enumerate() {
        let at = m.at;
        if m.role == Role::User || i == 0 {
            turn += 1;
            step = 1;
            push(at, "turn/start", json!({"turn":turn}))?;
            push(at, "step/start", json!({"turn":turn,"step":step}))?;
            if turn == 1 {
                push(
                    at,
                    "system/message",
                    json!({"turn":turn,"step":step,"message":{"id":uid(),"role":"system","content":[],"source":{"kind":"system-prompt"}}}),
                )?;
            }
        }
        let text = json!([{"type":"text","text":m.text}]);
        if m.role == Role::User {
            push(
                at,
                "user/message",
                json!({"id":uid(),"role":"user","source":{"kind":"user"},"content":text}),
            )?;
        } else {
            if i > 0 && chat.messages[i - 1].role == Role::Assistant {
                push(at, "step/end", json!({"turn":turn,"step":step}))?;
                step += 1;
                push(at, "step/start", json!({"turn":turn,"step":step}))?;
            }
            push(
                at,
                "assistant/message",
                json!({"turn":turn,"step":step,"stream":[],"message":{"id":uid(),"role":"assistant","content":text,"source":{"kind":"model","provider":"workbuddy","model":"history"}}}),
            )?;
        }
        if chat
            .messages
            .get(i + 1)
            .is_none_or(|next| next.role == Role::User)
        {
            push(at, "step/end", json!({"turn":turn,"step":step}))?;
            let reason = if m.role == Role::Assistant {
                json!({"kind":"completed"})
            } else {
                json!({"kind":"error","error":{"code":"WORKBUDDY_NO_REPLY","message":"原对话中这条消息没有回复。"}})
            };
            push(at, "turn/end", json!({"turn":turn,"reason":reason}))?;
            if turn == 1 {
                push(
                    at,
                    "session/title",
                    json!({"title":chat.title,"messageSeqs":[],"source":{"kind":"user"}}),
                )?;
            }
        }
    }
    frame(&mut out, &events)?;
    Ok((path, out, id))
}
