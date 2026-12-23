// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! Only files belonging to the selected conversation are considered. Authentication,
//! permission grants, profiles, runtime locks and cloud mappings are deliberately excluded.
use crate::catalog::*;
use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::LazyLock,
};

pub fn checked(base: &Path, rel: &Path) -> Result<PathBuf> {
    ensure!(
        rel.components().next().is_some()
            && rel.components().all(|c| matches!(c, Component::Normal(_)))
            && !rel.to_string_lossy().contains(':'),
        "无效的相对文件路径"
    );
    let mut p = base.to_owned();
    plain(base)?;
    for part in rel.components() {
        p.push(part.as_os_str());
        if p.symlink_metadata().is_ok() {
            plain(&p)?
        }
    }
    Ok(p)
}
pub fn create(p: &Path, bytes: &[u8]) -> Result<()> {
    fs::create_dir_all(p.parent().context("没有父目录")?)?;
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(p)
        .with_context(|| format!("无法新建 {}，不会覆盖已有文件", p.display()))?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}
pub fn fingerprint(p: &Path) -> Result<String> {
    let mut f = File::open(p)?;
    let mut buf = [0; 65536];
    let mut h = Sha256::new();
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n])
    }
    Ok(format!("{:x}", h.finalize()))
}
pub fn verified_copy(a: &Path, b: &Path) -> Result<String> {
    fs::create_dir_all(b.parent().context("备份路径不可用")?)?;
    let mut input = File::open(a)?;
    let mut out = OpenOptions::new().write(true).create_new(true).open(b)?;
    std::io::copy(&mut input, &mut out)?;
    out.sync_all()?;
    drop(out);
    let sha = fingerprint(b)?;
    ensure!(
        sha == fingerprint(a)?,
        "文件已变化或备份校验失败，请刷新后重试"
    );
    Ok(sha)
}
fn gather(root: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let p = checked(root, rel)?;
    if !p.try_exists()? {
        return Ok(());
    }
    if p.is_dir() {
        ensure!(rel.components().count() < 32, "目录层级过深");
        for entry in fs::read_dir(p)? {
            let entry = entry?;
            let name = entry.file_name();
            let s = name.to_string_lossy();
            if s.ends_with(".lock") || s.ends_with(".pid") || s == "box-binding.json" {
                continue;
            }
            gather(root, &rel.join(name), out)?
        }
    } else if p.is_file() {
        out.push(rel.to_owned())
    }
    Ok(())
}
pub fn related(store: &Store, t: &Task) -> Result<Vec<PathBuf>> {
    ensure!(valid(&t.id), "无效的任务标识");
    let id = &t.id;
    let log = t.log.as_ref().context("缺少本地对话文件，无法迁移")?;
    let dir = log
        .strip_prefix(&store.root)?
        .parent()
        .context("缺少项目目录")?;
    ensure!(
        dir.components().count() == 2 && dir.starts_with("projects"),
        "项目目录格式不匹配"
    );
    let mut out = vec![];
    for suffix in [".jsonl", ".acp-session.json", ".file-rollback.ndjson", ""] {
        gather(&store.root, &dir.join(format!("{id}{suffix}")), &mut out)?;
    }
    for base in [
        "changes-index",
        "artifact-index",
        "file-tree-manifests",
        "user-display",
        "assistant-display",
        "space-history/conversations",
    ] {
        gather(
            &store.root,
            &Path::new(base).join(format!("{id}.json")),
            &mut out,
        )?;
    }
    for base in ["changes-detail", "file-history", "tasks"] {
        gather(&store.root, &Path::new(base).join(id), &mut out)?;
    }
    let work = Path::new("workspace/sessions").join(id);
    for part in [
        "modify_backup_v2",
        "snapfile",
        ".modify_backup_meta/path_hash.sqlite",
    ] {
        gather(&store.root, &work.join(part), &mut out)?;
    }
    let wal = checked(
        &store.root,
        &work.join(".modify_backup_meta/path_hash.sqlite-wal"),
    )?;
    ensure!(
        !wal.try_exists()? || wal.metadata()?.len() == 0,
        "文件历史仍有待保存的数据，请完全退出 WorkBuddy 后再迁移"
    );
    ensure!(
        out.iter().any(|f| store.root.join(f) == *log),
        "对话文件已不在原路径"
    );
    out.sort();
    Ok(out)
}
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(?:bearer\s+[a-z0-9_.~+/=-]{10,}|sk-[a-z0-9_-]{22,}|eyJ[a-zA-Z0-9_-]{10,}\.eyJ[a-zA-Z0-9_-]+\.[a-zA-Z0-9_-]+|(?:access[_-]?token|refresh[_-]?token|api[_-]?key|password|client_secret|authorization|cookie)\b[\\"'\s:=]{1,12}[a-z0-9_.~+/%=-]{12,})"#).unwrap()
});
static PROFILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)user-[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}-[a-z0-9_-]+").unwrap()
});
static PERSONAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)<user_info>.*?</user_info>|<identity_context>.*?</identity_context>|<memory_system>.*?</memory_system>").unwrap()
});
pub(crate) fn clean(s: &str, uid: &str) -> String {
    let safe = PROFILE.replace_all(s, "[previous-profile]");
    let safe = safe.replace(uid, "[previous-account]");
    SECRET.replace_all(&safe, "[REDACTED]").into_owned()
}
fn scrub(v: &mut Value, user: &str) {
    match v {
        Value::String(s) => {
            if s.starts_with("<system-reminder data-role=\"user-context\">") {
                *s = PERSONAL.replace_all(s, "").into_owned()
            }
            if s.contains(user) || s.contains("user-") || SECRET.is_match(s) {
                *s = clean(s, user)
            }
        }
        Value::Array(a) => {
            for x in a {
                scrub(x, user)
            }
        }
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                if matches!(
                    k.to_ascii_lowercase().as_str(),
                    "authorization"
                        | "access_token"
                        | "refreshtoken"
                        | "refresh_token"
                        | "accesstoken"
                        | "apikey"
                        | "api_key"
                        | "password"
                        | "cookie"
                        | "client_secret"
                ) && x.is_string()
                {
                    *x = Value::String("[REDACTED]".into())
                } else {
                    scrub(x, user)
                }
            }
        }
        _ => (),
    }
}
#[derive(Clone)]
pub struct FileMap<'a> {
    pub task: &'a Task,
    pub new: &'a str,
    pub space: &'a str,
    pub new_space: &'a str,
}
impl FileMap<'_> {
    pub fn render(&self, rel: &Path, raw: Vec<u8>) -> Result<Vec<u8>> {
        let id = &self.task.id;
        let main = rel
            .file_name()
            .is_some_and(|n| n.to_string_lossy() == format!("{id}.jsonl"));
        let data = match String::from_utf8(raw) {
            Ok(s) => s,
            Err(e) => {
                ensure!(!main, "记录文本编码不兼容");
                return Ok(e.into_bytes());
            }
        };
        let mut s = data.replace(id, self.new);
        if !self.space.is_empty() && !self.new_space.is_empty() {
            s = s.replace(self.space, self.new_space);
        }
        if rel.starts_with("space-history/conversations") {
            ensure!(valid(self.new_space), "任务缺少有效的分组");
            return Ok(serde_json::to_vec(
                &serde_json::json!({"version":1,"sessionId":self.new,"spaceIdHistory":[{"spaceId":self.new_space,"at":timestamp(),"reason":"create"}]}),
            )?);
        }
        if rel.starts_with("projects")
            && rel
                .extension()
                .is_some_and(|e| e == "jsonl" || e == "ndjson")
        {
            let mut result = Vec::with_capacity(s.len());
            let mut count = 0;
            let mut matching = false;
            for l in s.lines().filter(|x| !x.trim().is_empty()) {
                let mut item: Value = serde_json::from_str(l)
                    .with_context(|| format!("历史内容损坏，第 {} 行", count + 1))?;
                if main {
                    if let Some(v) = item.get("sessionId").and_then(Value::as_str) {
                        ensure!(v == self.new, "历史文件含其他任务的编号，已阻止混合迁移");
                        matching = true;
                    }
                }
                scrub(&mut item, &self.task.user);
                serde_json::to_writer(&mut result, &item)?;
                result.push(b'\n');
                count += 1;
            }
            ensure!(!main || (count > 0 && matching), "空白或无法识别的对话文件");
            return Ok(result);
        }
        if rel.to_string_lossy().ends_with(".acp-session.json") {
            let acp: Value = serde_json::from_str(&s)?;
            ensure!(acp["acpSessionId"] == self.new, "本地历史与任务编号不一致");
            return Ok(serde_json::to_vec(
                &serde_json::json!({"acpSessionId":self.new}),
            )?);
        }
        if rel.extension().is_some_and(|e| e == "json") && !rel.ends_with("commit.json") {
            let mut v: Value = serde_json::from_str(&s)
                .with_context(|| format!("关联文件格式无效 {}", rel.display()))?;
            scrub(&mut v, &self.task.user);
            return Ok(serde_json::to_vec(&v)?);
        }
        if !rel.extension().is_some_and(|e| e == "sqlite") {
            s = clean(&s, &self.task.user);
        }
        Ok(s.into_bytes())
    }
}
/// Staged files have a fresh name. The final publish never replaces an existing file.
pub struct Stage {
    pub base: PathBuf,
    pub entries: BTreeMap<PathBuf, String>,
    pub dirs: Vec<PathBuf>,
    pub published: Vec<PathBuf>,
}
impl Stage {
    pub fn new(base: PathBuf) -> Self {
        Self {
            base,
            entries: BTreeMap::new(),
            dirs: vec![],
            published: vec![],
        }
    }
    pub fn add(&mut self, rel: PathBuf, data: Vec<u8>) -> Result<()> {
        ensure!(!self.entries.contains_key(&rel), "副本文件名冲突");
        let p = checked(&self.base, &rel)?;
        create(&p, &data)?;
        self.entries.insert(rel, hash(&data));
        Ok(())
    }
    pub fn publish(&mut self, root: &Path) -> Result<()> {
        for (rel, h) in &self.entries {
            let dest = checked(root, rel)?;
            ensure!(!dest.try_exists()?, "目标文件已存在，终止操作");
            let src = checked(&self.base, rel)?;
            ensure!(fingerprint(&src)? == *h, "临时文件已改变");
            fs::create_dir_all(dest.parent().unwrap())?;
            // Both publishing paths use exclusive creation, including across volumes.
            if fs::hard_link(&src, &dest).is_ok() {
                self.published.push(rel.clone());
                fs::remove_file(&src)?;
            } else {
                let tmp = dest.with_file_name(format!(".wb-publish-{}.tmp", uid()));
                ensure!(!tmp.try_exists()?, "发布临时文件已存在");
                let result = (|| -> Result<()> {
                    let mut out = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
                    std::io::copy(&mut File::open(&src)?, &mut out)?;
                    out.sync_all()?;
                    ensure!(fingerprint(&tmp)? == *h, "临时副本校验失败");
                    drop(out);
                    crate::platform::publish(&tmp, &dest)?;
                    Ok(())
                })();
                if result.is_err() {
                    let _ = fs::remove_file(&tmp);
                }
                result?;
                self.published.push(rel.clone());
            }
            ensure!(fingerprint(&dest)? == *h, "副本文件校验失败");
        }
        Ok(())
    }
    pub fn rollback(&self, root: &Path) {
        for rel in &self.published {
            if let Ok(path) = checked(root, rel) {
                if fingerprint(&path).ok().as_ref() == self.entries.get(rel) {
                    let _ = fs::remove_file(path);
                }
            }
        }
        for dir in &self.dirs {
            let _ = fs::remove_dir(dir);
        }
    }
}
