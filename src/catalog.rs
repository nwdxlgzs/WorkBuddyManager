// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! Read-only catalogue, metadata and WorkBuddy process checks.
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, params, types::ValueRef};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

pub type Row = BTreeMap<String, Value>;
pub fn hash(d: &[u8]) -> String {
    format!("{:x}", Sha256::digest(d))
}
pub fn digest<T: serde::Serialize>(obj: &T) -> Result<String> {
    Ok(hash(&serde_json::to_vec(obj)?))
}
pub fn uid() -> String {
    Uuid::new_v4().to_string()
}
pub fn valid(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|u| u.to_string().eq_ignore_ascii_case(id))
}
pub fn tag(id: &str) -> String {
    format!(
        "···{}",
        id.chars()
            .skip(id.chars().count().saturating_sub(6))
            .collect::<String>()
    )
}
pub fn timestamp() -> i64 {
    chrono::Local::now().timestamp_millis()
}
pub fn date(ms: i64, fmt: &str) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.with_timezone(&chrono::Local).format(fmt).to_string())
        .unwrap_or_default()
}
pub fn bytes(n: u64) -> String {
    if n >= 1 << 30 {
        format!("{:.1} GB", n as f64 / 1073741824.)
    } else if n >= 1 << 20 {
        format!("{:.1} MB", n as f64 / 1048576.)
    } else {
        format!("{} KB", n.div_ceil(1024))
    }
}

#[derive(Clone, Debug)]
pub struct Store {
    pub root: PathBuf,
    pub backups: PathBuf,
    #[cfg(test)]
    pub fixture: bool,
}
impl Store {
    pub fn local() -> Self {
        let home = crate::platform::home();
        Self {
            root: home.join(".workbuddy"),
            backups: home.join("WorkBuddy-Backups/Manager"),
            #[cfg(test)]
            fixture: false,
        }
    }
    pub fn open(&self, write: bool) -> Result<Connection> {
        let path = self.root.join("workbuddy.db");
        ensure!(
            self.root.is_absolute() && path.is_file(),
            "未找到本地数据库 {}。请先登录 WorkBuddy。",
            path.display()
        );
        if write {
            self.offline()?;
            plain(&self.root)?;
            plain(&path)?;
        }
        let conn = Connection::open_with_flags(
            &path,
            if write {
                OpenFlags::SQLITE_OPEN_READ_WRITE
            } else {
                OpenFlags::SQLITE_OPEN_READ_ONLY
            },
        )?;
        conn.busy_timeout(Duration::from_secs(3))?;
        conn.execute_batch("PRAGMA trusted_schema=OFF;PRAGMA foreign_keys=ON;")?;
        if write {
            check_schema(&conn)?;
        }
        Ok(conn)
    }
    pub fn running(&self) -> Result<bool> {
        #[cfg(test)]
        if self.fixture {
            return Ok(false);
        }
        processes_running(&["workbuddy-app.exe", "workbuddy.exe"])
    }
    pub fn offline(&self) -> Result<()> {
        ensure!(
            !self.running()?,
            "WorkBuddy 仍在运行。请先保存工作并从托盘退出，再重试。程序不会强制关闭它。"
        );
        Ok(())
    }
}
pub fn plain(p: &Path) -> Result<()> {
    let m = p
        .symlink_metadata()
        .with_context(|| format!("未能检查 {}", p.display()))?;
    ensure!(
        crate::platform::regular_entry(&m),
        "跳过链接或重解析点 {}",
        p.display()
    );
    Ok(())
}
pub fn check_schema(c: &Connection) -> Result<()> {
    for (table, columns) in [
        (
            "sessions",
            "id user_id cwd title custom_title created_at updated_at status transport deleted_at unread pin_order space_id is_background_automation",
        ),
        (
            "spaces",
            "id user_id name transport status deleted_at primary_folder_path create_folder_path device_id",
        ),
        ("space_folders", "space_id path type"),
        ("session_usage", "session_id used size credit_json"),
        ("session_turn_interruptions", "session_id request_id"),
        ("session_model_switch_events", "id session_id user_id"),
    ] {
        let mut st = c.prepare(&format!("PRAGMA table_info({table})"))?;
        let cols = st
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        ensure!(
            columns
                .split_whitespace()
                .all(|x| cols.iter().any(|y| x == y)),
            "当前 WorkBuddy 的 {table} 结构不兼容，已暂停写入"
        );
        let triggers: i64 = c.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='trigger' AND tbl_name=?1",
            [table],
            |r| r.get(0),
        )?;
        ensure!(triggers == 0, "检测到未知数据触发器，已暂停写入");
    }
    Ok(())
}
pub fn integrity(c: &Connection) -> Result<()> {
    ensure!(
        c.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))? == "ok",
        "数据库完整性检查失败"
    );
    ensure!(
        !c.prepare("pragma foreign_key_check")?.exists([])?,
        "存在异常数据库关联，已停止写入"
    );
    Ok(())
}
pub fn query(c: &Connection, sql: &str, params: impl rusqlite::Params) -> Result<Vec<Row>> {
    let mut st = c.prepare(sql)?;
    let names = st
        .column_names()
        .iter()
        .map(|k| k.to_string())
        .collect::<Vec<_>>();
    let mut cur = st.query(params)?;
    let mut out = Vec::new();
    while let Some(row) = cur.next()? {
        let mut item = Row::new();
        for (i, key) in names.iter().enumerate() {
            let v = match row.get_ref(i)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(x) => Value::from(x),
                ValueRef::Real(x) => Value::from(x),
                ValueRef::Text(x) => Value::from(std::str::from_utf8(x)?),
                ValueRef::Blob(_) => bail!("当前记录含未支持的二进制字段，请保留原数据"),
            };
            item.insert(key.clone(), v);
        }
        out.push(item)
    }
    Ok(out)
}
pub fn by_id(c: &Connection, t: &str, id: &str) -> Result<Row> {
    let mut v = query(c, &format!("SELECT * FROM {t} WHERE id=?1"), [id])?;
    ensure!(v.len() == 1, "记录已发生变化，请刷新列表");
    Ok(v.remove(0))
}
pub fn text<'a>(r: &'a Row, k: &str) -> &'a str {
    r.get(k).and_then(Value::as_str).unwrap_or("")
}
pub fn num(r: &Row, k: &str) -> i64 {
    r.get(k).and_then(Value::as_i64).unwrap_or(0)
}
pub fn deleted(r: &Row) -> bool {
    num(r, "deleted_at") > 0
}
pub fn title(r: &Row) -> String {
    ["custom_title", "title"]
        .iter()
        .map(|k| text(r, k))
        .find(|v| !v.trim().is_empty())
        .unwrap_or("未命名任务")
        .to_string()
}
pub fn match_key(r: &Row) -> String {
    format!(
        "{}|{}",
        crate::platform::path_key(text(r, "cwd")),
        num(r, "created_at")
    )
}
#[derive(Clone, Debug)]
pub struct Task {
    pub id: String,
    pub user: String,
    pub title: String,
    pub cwd: String,
    pub group: String,
    pub state: String,
    pub model: String,
    pub key: String,
    pub updated: i64,
    pub created: i64,
    pub pin: bool,
    pub unread: bool,
    pub removed: bool,
    pub auto: bool,
    pub log: Option<PathBuf>,
    pub length: u64,
    pub modified: Option<std::time::SystemTime>,
    pub stamp: String,
}
impl Task {
    pub fn status(&self) -> &str {
        if self.removed {
            "已移除"
        } else if self.auto {
            "自动任务"
        } else {
            match self.state.as_str() {
                "completed" => "已完成",
                "working" => "处理中",
                "active" => "未完成",
                "error" => "出错",
                _ => "其他",
            }
        }
    }
}
#[derive(Clone, Default)]
pub struct Catalog {
    pub users: Vec<String>,
    pub tasks: Vec<Task>,
}
pub fn log_index(root: &Path) -> Result<HashMap<String, PathBuf>> {
    let mut result = HashMap::new();
    let dir = root.join("projects");
    if !dir.exists() {
        return Ok(result);
    }
    plain(&dir)?;
    for project in fs::read_dir(&dir)? {
        let project = project?.path();
        if !project.is_dir() || plain(&project).is_err() {
            continue;
        }
        for f in fs::read_dir(project)? {
            let p = f?.path();
            if p.extension().is_some_and(|e| e == "jsonl") && p.is_file() {
                let stem = p.file_stem().unwrap().to_string_lossy().to_string();
                if valid(&stem) {
                    ensure!(
                        !result.contains_key(&stem),
                        "发现同一任务的多个历史文件，无法确定正确目录"
                    );
                    result.insert(stem, p);
                }
            }
        }
    }
    Ok(result)
}
impl Store {
    pub fn scan(&self) -> Result<Catalog> {
        let c = self.open(false)?;
        let logs = log_index(&self.root)?;
        let accounts = query(
            &c,
            "SELECT user_id FROM (SELECT user_id FROM sessions WHERE transport='local' UNION SELECT user_id FROM spaces WHERE transport='local') ORDER BY user_id",
            [],
        )?;
        let users = accounts
            .iter()
            .map(|a| text(a, "user_id").to_string())
            .filter(|id| valid(id))
            .collect::<Vec<_>>();
        let mut tasks = vec![];
        let spaces: HashMap<_, _> =
            query(&c, "SELECT id,name FROM spaces WHERE transport='local'", [])?
                .into_iter()
                .map(|x| (text(&x, "id").to_owned(), text(&x, "name").to_owned()))
                .collect();
        for r in query(
            &c,
            "SELECT * FROM sessions WHERE transport='local' ORDER BY pin_order DESC,updated_at DESC,id",
            params![],
        )? {
            let user = text(&r, "user_id").to_string();
            let id = text(&r, "id").to_string();
            if !users.contains(&user) || !valid(&id) {
                continue;
            }
            let cwd = text(&r, "cwd").to_string();
            let group = spaces
                .get(text(&r, "space_id"))
                .cloned()
                .unwrap_or_else(|| {
                    Path::new(&cwd)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string()
                });
            let log = logs.get(&id).cloned();
            let length = log
                .as_ref()
                .and_then(|p| fs::metadata(p).ok())
                .map_or(0, |x| x.len());
            tasks.push(Task {
                id,
                user,
                title: title(&r),
                group,
                cwd,
                state: text(&r, "status").into(),
                model: text(&r, "model").to_string(),
                key: match_key(&r),
                updated: num(&r, "updated_at"),
                created: num(&r, "created_at"),
                pin: num(&r, "pin_order") != 0,
                unread: num(&r, "unread") != 0,
                removed: deleted(&r),
                auto: num(&r, "is_background_automation") != 0,
                modified: log
                    .as_ref()
                    .and_then(|p| fs::metadata(p).ok()?.modified().ok()),
                log,
                length,
                stamp: digest(&r)?,
            });
        }
        Ok(Catalog { users, tasks })
    }
}

#[cfg(target_os = "linux")]
pub use crate::platform::processes_running;

#[cfg(windows)]
pub fn processes_running(names: &[&str]) -> Result<bool> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_NO_MORE_FILES, GetLastError, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::*,
    };
    // Only executable names are examined. Never close a process or access its memory.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        ensure!(snap != INVALID_HANDLE_VALUE, "无法确定客户端是否已退出");
        let mut row: PROCESSENTRY32W = std::mem::zeroed();
        row.dwSize = std::mem::size_of_val(&row) as u32;
        let mut active = Process32FirstW(snap, &mut row);
        let mut found = false;
        while active != 0 {
            let n = row
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(row.szExeFile.len());
            let name = String::from_utf16_lossy(&row.szExeFile[..n]).to_ascii_lowercase();
            if names.contains(&name.as_str()) {
                found = true;
                break;
            }
            active = Process32NextW(snap, &mut row);
        }
        let last = GetLastError();
        CloseHandle(snap);
        ensure!(
            found || last == ERROR_NO_MORE_FILES,
            "无法确认客户端状态，已保持只读"
        );
        Ok(found)
    }
}
