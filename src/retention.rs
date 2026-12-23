// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! Storage policy for snapshots. Listing is read-only. Deletion always rechecks the
//! exact receipt, classification and file inventory under the manager-wide lock.
use crate::{catalog::*, files::*, history::*};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    path::{Path, PathBuf},
};

pub const DEFAULT_LIMIT: usize = 20;
const POLICY: &str = "temporary-limit.json";
const CLASS: &str = "retention.json";
const UNDONE: &str = "undone.sha256";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    Keep,
    Favorite,
    Delete,
}

#[derive(Default, Debug)]
pub struct Cleanup {
    pub removed: usize,
    pub warnings: Vec<String>,
}

fn atomic_write(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let target = checked(dir, Path::new(name))?;
    let tmp = dir.join(format!(".{}.tmp", uid()));
    create(&tmp, bytes)?;
    if let Err(e) = fs::rename(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Class {
    digest: String,
    favorite: bool,
}

pub fn write_class(dir: &Path, digest: &str, favorite: bool) -> Result<()> {
    atomic_write(
        dir,
        CLASS,
        &serde_json::to_vec(&Class {
            digest: digest.to_owned(),
            favorite,
        })?,
    )
}

pub fn favorite_status(dir: &Path, digest: &str, label: &str) -> Result<bool> {
    let path = checked(dir, Path::new(CLASS))?;
    if !path.try_exists()? {
        // Version 1.0 had no classification. Protect its deliberate manual snapshots.
        return Ok(label == "手动备份");
    }
    let status: Class = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(status.digest == digest, "备份分类与清单不匹配");
    Ok(status.favorite)
}

pub fn parse_limit(text: &str) -> Result<usize> {
    let n = text.trim().parse::<usize>().unwrap_or(0);
    ensure!((1..=9999).contains(&n), "请输入 1 至 9999 之间的整数");
    Ok(n)
}

impl Store {
    pub fn is_backup_dir(&self, dir: &Path) -> bool {
        if !self.backups.is_absolute() || dir.parent() != Some(self.backups.as_path()) {
            return false;
        }
        let Some(name) = dir.file_name().and_then(|v| v.to_str()) else {
            return false;
        };
        name.len() == 24
            && name.bytes().enumerate().all(|(i, b)| match i {
                8 | 15 => b == b'-',
                16.. => b.is_ascii_hexdigit(),
                _ => b.is_ascii_digit(),
            })
    }
    pub fn backup_lock(&self) -> Result<File> {
        self.prepare_backups()?;
        let p = checked(&self.backups, Path::new("manager.lock"))?;
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(p)?;
        file.try_lock()
            .context("另一个管理器正在处理备份或等待结果确认，请完成后刷新重试")?;
        Ok(file)
    }
    pub fn limit(&self) -> Result<usize> {
        if !self.backups.try_exists()? {
            return Ok(DEFAULT_LIMIT);
        }
        plain(self.backups.parent().context("无法定位用户备份目录")?)?;
        let path = checked(&self.backups, Path::new(POLICY))?;
        if !path.try_exists()? {
            return Ok(DEFAULT_LIMIT);
        }
        parse_limit(&fs::read_to_string(path)?).context("保留份数设置损坏，已暂停自动清理")
    }
    pub fn save_limit(&self, n: usize, preview: &[History]) -> Result<Cleanup> {
        let _guard = self.backup_lock()?;
        parse_limit(&n.to_string())?;
        // A second window may have changed the candidates during the confirmation dialog.
        let affected = |list: &[History]| {
            list.iter()
                .filter(|h| h.done && !h.favorite)
                .skip(n)
                .map(|h| (h.dir.clone(), h.digest.clone()))
                .collect::<Vec<_>>()
        };
        ensure!(
            affected(preview) == affected(&self.history()?),
            "待清理的备份已变化，请刷新后重新确认"
        );
        atomic_write(&self.backups, POLICY, n.to_string().as_bytes())?;
        Ok(self.trim(None))
    }
    fn validated(&self, h: &History) -> Result<Record> {
        ensure!(h.done, "未提交或状态异常的备份受保护");
        let r = self.read_record(&h.dir)?;
        ensure!(
            fs::read_to_string(h.dir.join("committed.sha256"))? == h.digest
                && favorite_status(&h.dir, &h.digest, &r.label)? == h.favorite,
            "备份内容或收藏状态已变化，请刷新后重新选择"
        );
        Ok(r)
    }
    pub fn set_favorite(&self, h: &History, favorite: bool) -> Result<()> {
        let _guard = self.backup_lock()?;
        self.validated(h)?;
        // Returning an older favorite to the temporary list must not delete it mid-click.
        write_class(&h.dir, &h.digest, favorite)
    }
    pub fn delete_backup(&self, h: &History) -> Result<()> {
        let _guard = self.backup_lock()?;
        self.erase(h)
    }
    #[cfg(test)]
    pub fn finish_backup(&self, h: &History, choice: Disposition) -> Result<Cleanup> {
        self.finish_reserved(h, choice, self.backup_lock()?)
    }
    pub fn finish_reserved(
        &self,
        h: &History,
        choice: Disposition,
        _guard: File,
    ) -> Result<Cleanup> {
        self.validated(h)?;
        match choice {
            Disposition::Delete => {
                ensure!(!h.favorite, "请在收藏备份列表中确认删除");
                self.erase(h)?;
            }
            Disposition::Favorite if !h.favorite => write_class(&h.dir, &h.digest, true)?,
            _ => (),
        }
        // Wait until the result has been reviewed. An immediately discarded snapshot
        // must not displace the oldest of the previous 20.
        Ok(self.trim(Some(&h.dir)))
    }
    fn trim(&self, protect: Option<&Path>) -> Cleanup {
        let mut report = Cleanup::default();
        let run = || -> Result<_> {
            let limit = self.limit()?;
            let list = self.history()?;
            Ok((limit, list))
        };
        match run() {
            Err(e) => report.warnings.push(format!("{e:#}")),
            Ok((limit, list)) => {
                let mut rows: Vec<_> = list.iter().filter(|h| h.done && !h.favorite).collect();
                // Preserve the new snapshot even when the system clock moved backwards.
                rows.sort_by_key(|h| Some(h.dir.as_path()) != protect);
                for old in rows.into_iter().skip(limit).rev() {
                    match self.erase(old) {
                        Ok(()) => report.removed += 1,
                        Err(e) => report.warnings.push(format!(
                            "{} · {e:#}",
                            old.dir.file_name().unwrap().to_string_lossy()
                        )),
                    }
                }
            }
        }
        report
    }
    fn erase(&self, h: &History) -> Result<()> {
        let r = self.validated(h)?;
        let dir = &h.dir;
        let initial: Record =
            serde_json::from_slice(&fs::read(checked(dir, Path::new("backup.json"))?)?)?;
        ensure!(
            initial.version == r.version
                && initial.at == r.at
                && initial.database == r.database
                && initial.original == r.original
                && initial.label == r.label
                && initial.count == r.count
                && initial.undo_of == r.undo_of
                && initial.copies.is_empty()
                && initial.changes.is_empty(),
            "写入前清单与提交记录不匹配"
        );
        let mut allowed = BTreeSet::new();
        for path in [
            "manifest.json",
            "backup.json",
            "committed.sha256",
            CLASS,
            UNDONE,
            "before/workbuddy.db-wal",
            "before/workbuddy.db-shm",
        ] {
            allowed.insert(PathBuf::from(path));
        }
        allowed.insert(Path::new("before").join(r.snapshot_name()));
        for path in r.original.keys() {
            allowed.insert(Path::new("before").join(path));
        }
        for path in r.copies.keys() {
            allowed.insert(Path::new("stage").join(path));
        }
        let mut dirs = BTreeSet::from([PathBuf::from("before"), PathBuf::from("stage")]);
        for path in &allowed {
            dirs.extend(
                path.ancestors()
                    .skip(1)
                    .filter(|a| !a.as_os_str().is_empty())
                    .map(Path::to_owned),
            );
        }
        let mut files = Vec::new();
        let mut folders = Vec::new();
        inventory(dir, dir, &allowed, &dirs, &mut files, &mut folders)?;
        // No links or unknown entries are accepted, even in empty staging trees.
        let wal = dir.join("before/workbuddy.db-wal");
        let shm = dir.join("before/workbuddy.db-shm");
        ensure!(
            !wal.try_exists()? || wal.metadata()?.len() == 0,
            "快照有待写入的日志，已停止删除"
        );
        ensure!(
            !shm.try_exists()? || shm.metadata()?.len() == 32768,
            "快照共享内存文件异常"
        );
        self.verify_backup(dir)?;
        // A read-only SQLite open may create empty WAL and shared-memory sidecars.
        files.clear();
        folders.clear();
        inventory(dir, dir, &allowed, &dirs, &mut files, &mut folders)?;
        for path in &files {
            ensure!(
                !path.metadata()?.permissions().readonly(),
                "存在只读文件，已停止删除"
            );
            if let Ok(rel) = path.strip_prefix(dir.join("stage")) {
                ensure!(
                    r.copies.get(rel) == Some(&fingerprint(path)?),
                    "暂存文件校验失败"
                );
            }
        }
        if dir.join(UNDONE).try_exists()? {
            ensure!(
                fs::read_to_string(dir.join(UNDONE))? == h.digest,
                "撤销标记异常"
            );
        }
        // Preserve the 1.0 undo relationship even when the undo receipt is removed.
        if let Some(original) = &r.undo_of {
            for prev in self
                .history()?
                .iter()
                .filter(|v| &v.digest == original && v.dir != *dir)
            {
                let mark = checked(&prev.dir, Path::new(UNDONE))?;
                if mark.try_exists()? {
                    ensure!(
                        fs::read_to_string(mark)? == *original,
                        "原操作的撤销标记异常"
                    );
                } else {
                    create(&mark, original.as_bytes())?;
                }
            }
        }
        self.validated(h)?;
        // Invalidate first so a power loss cannot leave a partially removed usable receipt.
        let commit = dir.join("committed.sha256");
        fs::remove_file(&commit)?;
        for path in files.into_iter().filter(|v| *v != commit) {
            fs::remove_file(checked(dir, path.strip_prefix(dir)?)?)?;
        }
        for path in folders {
            plain(&path)?;
            fs::remove_dir(path)?;
        }
        Ok(())
    }
}

fn inventory(
    base: &Path,
    dir: &Path,
    allowed: &BTreeSet<PathBuf>,
    dirs: &BTreeSet<PathBuf>,
    files: &mut Vec<PathBuf>,
    folders: &mut Vec<PathBuf>,
) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        plain(&path)?;
        let rel = path.strip_prefix(base)?;
        if path.is_dir() {
            ensure!(
                dirs.contains(rel) && rel.components().count() < 48,
                "存在清单外目录，已停止删除"
            );
            inventory(base, &path, allowed, dirs, files, folders)?;
        } else {
            ensure!(
                path.is_file() && allowed.contains(rel),
                "存在清单外文件 {}，已停止删除",
                rel.display()
            );
            files.push(path);
        }
    }
    folders.push(dir.to_owned());
    Ok(())
}
