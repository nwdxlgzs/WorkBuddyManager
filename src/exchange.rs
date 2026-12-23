// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! WBE is a ZIP containing one typed, bounded JSON document. No archived path
//! is ever used to extract a file, execute a command or construct SQL.
use crate::{
    catalog::*,
    engine::{Action, Plan},
    files::*,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

pub(crate) mod activity;
use activity::Activity;

const LIMIT: u64 = 128 * 1024 * 1024;
const ENTRY: &str = "conversations.json";
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub role: Role,
    pub at: i64,
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Chat {
    pub title: String,
    pub cwd: String,
    pub group: String,
    pub created: i64,
    pub updated: i64,
    pub completed: bool,
    pub messages: Vec<Message>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    format: String,
    version: u32,
    sha256: String,
    conversations: Vec<Chat>,
}

fn validate(chats: &[Chat]) -> Result<()> {
    validate_content(chats, true)
}
pub(crate) fn validate_content(chats: &[Chat], require_user: bool) -> Result<()> {
    ensure!(
        (1..=1000).contains(&chats.len()),
        "每个文件支持 1 至 1000 个对话"
    );
    let mut total = 0usize;
    let valid_time = |n| (1..=253402300799999_i64).contains(&n);
    for chat in chats {
        ensure!(
            !chat.title.trim().is_empty()
                && chat.title.len() <= 16384
                && chat.group.len() <= 4096
                && chat.cwd.len() <= 4096
                && !chat.cwd.chars().any(char::is_control)
                && !chat.title.contains('\0')
                && !chat.group.contains('\0'),
            "对话标题或路径无效"
        );
        ensure!(
            valid_time(chat.created) && valid_time(chat.updated),
            "任务时间无效"
        );
        ensure!(
            !require_user || chat.messages.iter().any(|m| m.role == Role::User),
            "“{}”没有可迁移的用户文本",
            chat.title
        );
        for m in &chat.messages {
            ensure!(
                valid_time(m.at) && !m.text.trim().is_empty() && m.text.len() <= 16 * 1024 * 1024,
                "对话内容或消息时间无效"
            );
            total += m.text.len();
        }
    }
    ensure!(total <= LIMIT as usize, "对话文字超过 128 MB，请分批导出");
    Ok(())
}
fn visible_text(block: &str, role: Role) -> Option<&str> {
    if block.trim().is_empty() {
        return None;
    }
    if role == Role::Assistant {
        return Some(block);
    }
    let s = block.trim();
    if let Some(q) = s
        .strip_prefix("<user_query>")
        .and_then(|v| v.strip_suffix("</user_query>"))
    {
        return Some(q);
    }
    if [
        "<system-reminder",
        "<task-notification",
        "<conversation_history_summary",
        "<cb_summary",
        "<system_info",
        "<environment_context",
        "<tool_result",
    ]
    .iter()
    .any(|prefix| s.starts_with(prefix))
    {
        return None;
    }
    Some(block)
}
fn read_chat(store: &Store, t: &Task, mut activity: Option<&mut Activity>) -> Result<Chat> {
    let path = t.log.as_ref().context("缺少对话文件")?;
    let path = checked(&store.root, path.strip_prefix(&store.root)?)?;
    let file = File::open(&path)?;
    let same = |m: fs::Metadata| m.len() == t.length && m.modified().ok() == t.modified;
    ensure!(same(file.metadata()?), "对话已更新，请刷新后重新选择");
    let mut messages = Vec::new();
    let mut matched = false;
    for line in BufReader::new(file).lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value =
            serde_json::from_str(&line).context("对话记录不完整，请等待任务保存后重试")?;
        if let Some(id) = v["sessionId"].as_str() {
            ensure!(id == t.id, "对话文件混入了其他任务");
            matched = true;
        }
        if v["type"] != "message" {
            if let Some(a) = activity.as_deref_mut() {
                a.event(messages.len(), &v, &t.user);
            }
            continue;
        }
        let role = match v["role"].as_str() {
            Some("user") => Role::User,
            Some("assistant") => Role::Assistant,
            _ => continue,
        };
        let mut parts = Vec::new();
        let blocks = v["content"]
            .as_array()
            .map(|xs| xs.as_slice())
            .unwrap_or_else(|| std::slice::from_ref(&v["content"]));
        for b in blocks {
            if let Some(k) = b["type"].as_str()
                && !matches!(k, "input_text" | "output_text" | "text")
            {
                continue;
            }
            if let Some(part) = b
                .as_str()
                .or_else(|| b["text"].as_str())
                .and_then(|s| visible_text(s, role))
            {
                parts.push(part);
            }
        }
        let text = clean(&parts.join("\n"), &t.user);
        if !text.trim().is_empty() {
            messages.push(Message {
                role,
                at: v["timestamp"]
                    .as_i64()
                    .filter(|n| *n > 0)
                    .unwrap_or(t.created),
                text,
            });
        }
        if let Some(a) = activity.as_deref_mut() {
            a.attachments(messages.len(), blocks, &parts);
        }
    }
    ensure!(
        matched && same(path.metadata()?),
        "文件不属于所选任务或读取期间被修改，请刷新后重试"
    );
    Ok(Chat {
        title: clean(&t.title, &t.user),
        group: clean(&t.group, &t.user),
        cwd: clean(&t.cwd, &t.user),
        created: t.created,
        updated: t.updated.max(t.created),
        completed: t.state == "completed",
        messages,
    })
}
impl Store {
    fn read_checked(
        &self,
        db: &rusqlite::Connection,
        t: &Task,
        activity: Option<&mut Activity>,
    ) -> Result<Chat> {
        ensure!(valid(&t.id) && valid(&t.user), "无效的会话或账号编号");
        let row = by_id(db, "sessions", &t.id)?;
        ensure!(
            digest(&row)? == t.stamp
                && text(&row, "user_id") == t.user
                && text(&row, "transport") == "local",
            "任务已变化，请刷新后重试"
        );
        read_chat(self, t, activity).with_context(|| format!("无法读取“{}”", t.title))
    }
    // Reading an existing transcript is also allowed for archived and automatic
    // tasks. Export eligibility and batch limits still apply in collect_chats.
    pub fn preview_chat(&self, t: &Task) -> Result<(Chat, Activity)> {
        let mut activity = Activity::new(&t.cwd, &self.root, &t.id);
        let chat = self.read_checked(&self.open(false)?, t, Some(&mut activity))?;
        activity.artifacts(&self.root, &t.id, &chat.messages);
        activity.finish();
        Ok((chat, activity))
    }
    pub fn collect_chats(&self, tasks: &[Task], progress: impl Fn(String)) -> Result<Vec<Chat>> {
        ensure!(!tasks.is_empty(), "请勾选要导出的对话");
        let db = self.open(false)?;
        let mut chats = Vec::new();
        for (i, t) in tasks.iter().enumerate() {
            progress(format!("读取对话  {} / {}", i + 1, tasks.len()));
            ensure!(
                t.user == tasks[0].user && valid(&t.id) && valid(&t.user) && !t.removed && !t.auto,
                "请选择同一账号下的普通任务"
            );
            chats.push(self.read_checked(&db, t, None)?);
        }
        validate(&chats)?;
        Ok(chats)
    }
}

// Exclusive same-directory publication also works on filesystems without hard links.
pub fn publish_new(path: &Path, data: &[u8]) -> Result<()> {
    ensure!(
        crate::platform::local_path(path),
        "请填写本机绝对路径，不要使用上级目录符号"
    );
    let parent = path.parent().context("路径无效")?;
    fs::create_dir_all(parent)?;
    plain(parent)?;
    ensure!(!path.try_exists()?, "文件已存在或路径无效，请换一个文件名");
    let temp = parent.join(format!(".wb-{}.tmp", uid()));
    let result = (|| -> Result<()> {
        create(&temp, data)?;
        ensure!(fingerprint(&temp)? == hash(data), "写入校验失败");
        crate::platform::publish(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}
fn extension(path: &Path) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("wbe")),
        "请选择 .wbe 对话文件"
    );
    Ok(())
}
pub fn write_wbe(path: &Path, chats: Vec<Chat>, password: &str) -> Result<()> {
    extension(path)?;
    ensure!(
        crate::platform::local_path(path),
        "请填写完整的本机 .wbe 保存路径"
    );
    validate(&chats)?;
    ensure!(
        password.is_empty() || !password.trim().is_empty(),
        "密码不能全是空白字符"
    );
    let doc = Bundle {
        format: "WorkBuddy Exchange".into(),
        version: 1,
        sha256: digest(&chats)?,
        conversations: chats,
    };
    let raw = serde_json::to_vec(&doc)?;
    ensure!(raw.len() as u64 <= LIMIT, "压缩前超过 128 MB，请分批导出");
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut opt = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    if !password.is_empty() {
        opt = opt.with_aes_encryption(AesMode::Aes256, password);
    }
    zip.start_file(ENTRY, opt)?;
    zip.write_all(&raw)?;
    let bytes = zip.finish()?.into_inner();
    ensure!(
        unpack(std::io::Cursor::new(&bytes), password)? == doc.conversations,
        "对话包回读校验失败"
    );
    publish_new(path, &bytes)
}
pub fn read_wbe(path: &Path, password: &str) -> Result<Vec<Chat>> {
    extension(path)?;
    plain(path)?;
    let f = File::open(path)?;
    ensure!(
        f.metadata()?.len() <= LIMIT + 1024 * 1024,
        "对话包过大，请分批导出"
    );
    unpack(f, password)
}
fn unpack(input: impl Read + std::io::Seek, password: &str) -> Result<Vec<Chat>> {
    let mut z = ZipArchive::new(input).context("文件损坏或不是 WBE 压缩包")?;
    ensure!(z.len() == 1, "仅支持由任务管理器导出的 WBE 对话包");
    let info = z.by_index_raw(0)?;
    let size = info.size();
    let encrypted = info.encrypted();
    ensure!(
        info.name() == ENTRY
            && info.is_file()
            && !info.is_symlink()
            && size <= LIMIT
            && info.compression() == CompressionMethod::Deflated,
        "包内文件名、大小或压缩格式不受支持"
    );
    drop(info);
    ensure!(
        !encrypted || !password.is_empty(),
        "此文件已加密，请输入导出时设置的密码"
    );
    let entry = if encrypted {
        z.by_index_decrypt(0, password.as_bytes())
            .context("密码错误或文件损坏")?
    } else {
        z.by_index(0)?
    };
    let mut raw = Vec::new();
    entry
        .take(size + 1)
        .read_to_end(&mut raw)
        .context("密码错误或文件损坏")?;
    ensure!(raw.len() as u64 == size, "包内文件长度不匹配");
    let doc: Bundle = serde_json::from_slice(&raw).context("无法解析对话包，密码错误或数据损坏")?;
    ensure!(
        doc.version == 1
            && doc.format == "WorkBuddy Exchange"
            && doc.sha256 == digest(&doc.conversations)?,
        "对话包版本不兼容或内容校验失败"
    );
    validate(&doc.conversations)?;
    Ok(doc.conversations)
}

pub fn local_dir(path: &str) -> Result<PathBuf> {
    let p = PathBuf::from(crate::platform::native_path(path.trim()));
    ensure!(
        crate::platform::local_path(&p) && p.is_dir(),
        "项目目录不可用，请选择本机已有的项目目录"
    );
    plain(&p)?;
    Ok(p)
}
impl Plan {
    pub fn import(
        cat: &Catalog,
        account: &str,
        chats: &[Chat],
        override_dir: &str,
    ) -> Result<Self> {
        ensure!(
            valid(account) && cat.users.iter().any(|v| v == account),
            "请先选择本机 WorkBuddy 账号"
        );
        validate(chats)?;
        let mut keys: BTreeSet<_> = cat
            .tasks
            .iter()
            .filter(|t| t.user == account && !t.removed)
            .map(|t| t.key.clone())
            .collect();
        let mut tasks = vec![];
        let mut skipped = vec![];
        let mut accepted = vec![];
        for chat in chats {
            let dir = local_dir(if override_dir.trim().is_empty() {
                &chat.cwd
            } else {
                override_dir
            })
            .with_context(|| format!("“{}”需要指定本机项目目录", chat.title))?;
            let cwd =
                crate::platform::db_path(dir.to_str().context("项目目录不是有效的 Unicode 路径")?);
            let key = format!("{}|{}", crate::platform::path_key(&cwd), chat.created);
            if !keys.insert(key.clone()) {
                skipped.push((chat.title.clone(), "已有同源对话".into()));
                continue;
            }
            tasks.push(Task {
                id: uid(),
                user: account.into(),
                title: chat.title.clone(),
                group: chat.group.clone(),
                cwd,
                state: if chat.completed {
                    "completed"
                } else {
                    "active"
                }
                .into(),
                model: String::new(),
                key,
                updated: chat.updated,
                created: chat.created,
                pin: false,
                unread: false,
                removed: false,
                auto: false,
                log: None,
                length: chat.messages.iter().map(|m| m.text.len() as u64).sum(),
                modified: None,
                stamp: String::new(),
            });
            accepted.push(chat.clone());
        }
        Ok(Plan {
            action: Action::Import(Arc::new(accepted)),
            tasks,
            skipped,
            owners: BTreeSet::from([account.into()]),
            backup_id: None,
        })
    }
}

pub fn wb_log(t: &Task, chat: &Chat) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut parent = None;
    for m in &chat.messages {
        let id = uid();
        let user = m.role == Role::User;
        let body = if user {
            format!("<user_query>{}</user_query>", m.text)
        } else {
            m.text.clone()
        };
        let mut item = json!({"type":"message","id":id,"role":m.role,"timestamp":m.at,"sessionId":t.id,"cwd":t.cwd,"content":[{"type":if user{"input_text"}else{"output_text"},"text":body}]});
        if let Some(previous) = parent {
            item["parentId"] = json!(previous);
        }
        if !user {
            item["status"] = json!("completed");
        }
        serde_json::to_writer(&mut out, &item)?;
        out.push(b'\n');
        parent = Some(id);
    }
    Ok(out)
}
