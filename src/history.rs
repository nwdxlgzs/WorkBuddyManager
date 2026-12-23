// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! Committed manifests are immutable. Undo changes only a small whitelist of task metadata,
//! and moves new copies to the recycle view. It never restores a whole DB over live data.
use crate::{catalog::*, files::*};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Patch {
    pub id: String,
    pub owner: String,
    pub before: Option<Row>,
    pub after_hash: String,
    pub log: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Record {
    pub version: u32,
    pub at: i64,
    pub label: String,
    pub count: usize,
    pub database: String,
    pub original: BTreeMap<PathBuf, String>,
    pub changes: Vec<Patch>,
    pub copies: BTreeMap<PathBuf, String>,
    pub undo_of: Option<String>,
}
impl Record {
    // v2 is a client table snapshot. It can be verified and managed but must
    // never be used as a WorkBuddy undo journal.
    fn supported(&self) -> bool {
        self.version == 1
            || (self.version == 2
                && self.undo_of.is_none()
                && self.changes.is_empty()
                && self.original.is_empty()
                && self.copies.is_empty())
    }
    pub fn snapshot_name(&self) -> &'static str {
        if self.version == 2 {
            "client.sqlite"
        } else {
            "workbuddy.db"
        }
    }
}
#[derive(Clone, Debug)]
pub struct History {
    pub dir: PathBuf,
    pub at: i64,
    pub label: String,
    pub count: usize,
    pub undoable: bool,
    pub files: usize,
    pub done: bool,
    pub favorite: bool,
    pub digest: String,
}
pub fn backup_db(c: &Connection, base: &Path) -> Result<String> {
    let p = base.join("workbuddy.db");
    ensure!(!p.try_exists()?, "备份已存在");
    c.backup(rusqlite::MAIN_DB, &p, None)?;
    let snap = Connection::open_with_flags(&p, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    integrity(&snap)?;
    drop(snap);
    fingerprint(&p)
}
impl Store {
    pub(crate) fn prepare_backups(&self) -> Result<()> {
        ensure!(
            self.backups.is_absolute(),
            "无法确定用户主目录，已停止写入备份"
        );
        let parent = self.backups.parent().context("无法定位用户备份目录")?;
        if parent.exists() {
            plain(parent)?;
        }
        fs::create_dir_all(&self.backups)?;
        plain(&self.backups)
    }
    pub fn new_backup(&self) -> Result<PathBuf> {
        self.prepare_backups()?;
        let folder = self.backups.join(format!(
            "{}-{}",
            date(timestamp(), "%Y%m%d-%H%M%S"),
            &uid()[..8]
        ));
        fs::create_dir(&folder)?;
        fs::create_dir(folder.join("before"))?;
        Ok(folder)
    }
    pub fn history(&self) -> Result<Vec<History>> {
        let mut all = vec![];
        let mut reverted = BTreeSet::new();
        if !self.backups.try_exists()? {
            return Ok(all);
        }
        plain(self.backups.parent().context("无法定位用户备份目录")?)?;
        plain(&self.backups)?;
        for entry in fs::read_dir(&self.backups)? {
            let folder = entry?.path();
            if !folder.is_dir() || !self.is_backup_dir(&folder) || plain(&folder).is_err() {
                continue;
            }
            let manifest =
                checked(&folder, Path::new("manifest.json")).and_then(|p| Ok(fs::read(p)?));
            let has_manifest = manifest.is_ok();
            let Ok(bytes) = manifest.or_else(|_| -> Result<_> {
                Ok(fs::read(checked(&folder, Path::new("backup.json"))?)?)
            }) else {
                continue;
            };
            let Ok(rec) = serde_json::from_slice::<Record>(&bytes) else {
                continue;
            };
            let digest = hash(&bytes);
            let committed = has_manifest
                && rec.supported()
                && checked(&folder, Path::new("committed.sha256"))
                    .is_ok_and(|path| fs::read_to_string(path).is_ok_and(|v| v == digest));
            if committed && let Some(v) = &rec.undo_of {
                reverted.insert(v.clone());
            }
            let class = crate::retention::favorite_status(&folder, &digest, &rec.label);
            let done = committed && class.is_ok();
            let undone = folder.join("undone.sha256").try_exists().unwrap_or(true);
            all.push(History {
                dir: folder,
                at: rec.at,
                count: rec.count,
                label: rec.label,
                undoable: done && !undone && !rec.changes.is_empty() && rec.undo_of.is_none(),
                files: rec.original.len() + 1,
                done,
                favorite: class.unwrap_or(true),
                digest,
            });
        }
        for entry in &mut all {
            if reverted.contains(&entry.digest) {
                entry.undoable = false
            }
        }
        all.sort_by(|a, b| (b.at, &b.dir).cmp(&(a.at, &a.dir)));
        Ok(all)
    }
    pub fn read_record(&self, folder: &Path) -> Result<Record> {
        ensure!(self.is_backup_dir(folder), "未知备份目录");
        plain(self.backups.parent().context("无法定位用户备份目录")?)?;
        plain(&self.backups)?;
        plain(folder)?;
        let manifest = fs::read(checked(folder, Path::new("manifest.json"))?)?;
        ensure!(
            hash(&manifest) == fs::read_to_string(checked(folder, Path::new("committed.sha256"))?)?,
            "记录不完整或已被修改"
        );
        let rec: Record = serde_json::from_slice(&manifest)?;
        ensure!(rec.supported(), "不支持此备份格式");
        Ok(rec)
    }
    pub fn verify_backup(&self, folder: &Path) -> Result<Record> {
        let rec = self.read_record(folder)?;
        let before = folder.join("before");
        let db = checked(&before, Path::new(rec.snapshot_name()))?;
        ensure!(
            fingerprint(&db)? == rec.database,
            "数据库快照的校验值不匹配"
        );
        let snap = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        integrity(&snap)?;
        if rec.version == 2 {
            let n: usize =
                snap.query_row("SELECT count(*) FROM new_sessions", [], |row| row.get(0))?;
            ensure!(n == rec.count, "导出会话清单不匹配");
        }
        for (f, h) in &rec.original {
            ensure!(
                fingerprint(&checked(&before, f)?)? == *h,
                "备份文件校验失败 {}",
                f.display()
            );
        }
        for p in &rec.changes {
            ensure!(valid(&p.id) && valid(&p.owner), "任务标识格式错误");
            if let Some(before) = &p.before {
                ensure!(
                    by_id(&snap, "sessions", &p.id)? == *before,
                    "备份元数据不一致"
                );
            } else {
                ensure!(
                    query(&snap, "select id from sessions where id=?1", [&p.id])?.is_empty(),
                    "新增任务与快照冲突"
                );
            }
        }
        Ok(rec)
    }
}

pub fn sidepath(owner: &str) -> Result<PathBuf> {
    ensure!(valid(owner), "无效的账号编号");
    Ok(Path::new(owner).join("sidebar-list-snapshot.json"))
}
/// Preserve unrelated snapshot items. If there is no supported cache, WorkBuddy will rebuild it.
pub struct Sidebar {
    pub path: PathBuf,
    pub old: Vec<u8>,
    pub new: Vec<u8>,
}
impl Sidebar {
    pub fn prepare(
        c: &Connection,
        root: &Path,
        owner: &str,
        changes: &[Patch],
    ) -> Result<Option<Self>> {
        let path = checked(root, &sidepath(owner)?)?;
        if !path.try_exists()? {
            return Ok(None);
        }
        let old = fs::read(&path)?;
        let mut snapshot: Value = serde_json::from_slice(&old).context("侧栏文件无法解析")?;
        ensure!(
            snapshot["version"] == 3,
            "未知的侧栏缓存版本，为避免覆盖已停止操作"
        );
        let items = snapshot["items"].as_array_mut().context("侧栏格式无效")?;
        for p in changes.iter().filter(|p| p.owner == owner) {
            let row = by_id(c, "sessions", &p.id)?;
            let pos = items.iter().position(|it| it["id"] == p.id);
            if deleted(&row) {
                items.retain(|it| it["id"] != p.id);
                continue;
            }
            let mut it=pos.map(|i|items[i].clone()).unwrap_or_else(||json!({"id":p.id,"kind":"task","transport":"local","state":"idle","conversationOrigin":"local","space":{"type":"local","name":text(&row,"cwd")}}));
            it["title"] = json!(title(&row));
            it["updatedAt"] = json!(num(&row, "updated_at"));
            it["isPinned"] = json!(num(&row, "pin_order") != 0);
            it["lastActivityAt"] =
                json!(num(&row, "last_activity_at").max(num(&row, "created_at")));
            if !text(&row, "custom_title").is_empty() {
                it["isUserDefinedTitle"] = json!(1)
            } else if p
                .before
                .as_ref()
                .is_some_and(|r| !text(r, "custom_title").is_empty())
            {
                if let Some(obj) = it.as_object_mut() {
                    obj.remove("isUserDefinedTitle");
                }
            }
            if let Some(i) = pos {
                items[i] = it
            } else {
                items.insert(0, it)
            }
        }
        snapshot["savedAt"] = json!(timestamp());
        Ok(Some(Self {
            path,
            old,
            new: serde_json::to_vec(&snapshot)?,
        }))
    }
    pub fn replace(&self, undo: bool) -> Result<()> {
        let (expected, replacement) = if undo {
            (&self.new, &self.old)
        } else {
            (&self.old, &self.new)
        };
        ensure!(
            fs::read(&self.path)? == *expected,
            "侧栏缓存已变更，请重新预览"
        );
        let tmp = self.path.with_file_name(format!(".wb-{}.tmp", uid()));
        create(&tmp, replacement)?;
        if let Err(err) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(err.into());
        }
        Ok(())
    }
}
