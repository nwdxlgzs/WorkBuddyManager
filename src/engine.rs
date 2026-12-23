// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! A single transaction covers an entire batch. Preview, backup and publish are separate phases.
use crate::{catalog::*, files::*, history::*};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, TransactionBehavior, params, params_from_iter, types::Value as Sql};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Import(std::sync::Arc<Vec<crate::exchange::Chat>>),
    Copy(String),
    Move(String),
    Rename(String),
    Pin(bool),
    Unread(bool),
    Trash,
    Restore,
    Backup,
    Undo(PathBuf),
}
impl Action {
    pub fn label(&self) -> String {
        match self {
            Self::Import(_) => "导入对话".into(),
            Self::Copy(to) => format!("复制到 {}", tag(to)),
            Self::Move(to) => format!("移动到 {}", tag(to)),
            Self::Rename(_) => "修改标题".into(),
            Self::Pin(on) => if *on { "置顶任务" } else { "取消置顶" }.into(),
            Self::Unread(on) => if *on { "标为未读" } else { "标为已读" }.into(),
            Self::Trash => "移入回收区".into(),
            Self::Restore => "恢复任务".into(),
            Self::Backup => "手动备份".into(),
            Self::Undo(_) => "撤销操作".into(),
        }
    }
    pub fn target(&self) -> Option<&str> {
        match self {
            Self::Copy(t) | Self::Move(t) => Some(t),
            _ => None,
        }
    }
    pub fn info(&self) -> String {
        match self {
            Self::Import(_) => "导入为新的本地文字对话。保留已有任务，跳过同源记录。请只导入可信文件，继续前先检查历史内容。".into(),
            Self::Copy(_) => "保留源任务。新副本使用独立编号，项目文件仍共用。".into(),
            Self::Move(_) => "副本校验通过后，将源任务移入回收区。两边共用项目文件。".into(),
            Self::Rename(s) => format!("新标题为“{}”。原始对话内容不变。", s),
            Self::Pin(_) | Self::Unread(_) => "仅调整所选任务在本地列表中的显示。".into(),
            Self::Trash => "隐藏所选任务，保留对话和项目文件，可从回收区恢复。".into(),
            Self::Restore => "将任务放回原账号。已丢失的对话文件无法通过此操作找回。".into(),
            Self::Backup => "保存完整数据库快照、所选任务的本地记录和关联文件，并校验备份。".into(),
            Self::Undo(_) => {
                "恢复本次操作涉及的任务属性，并将新增副本移至回收区。若任务已变化，会停止撤销。"
                    .into()
            }
        }
    }
}
#[derive(Debug, Clone)]
pub struct Plan {
    pub action: Action,
    pub tasks: Vec<Task>,
    pub skipped: Vec<(String, String)>,
    pub owners: BTreeSet<String>,
    pub backup_id: Option<String>,
}
impl Plan {
    pub fn make(catalog: &Catalog, selected: &[Task], action: Action) -> Result<Self> {
        ensure!(!selected.is_empty(), "请先选择任务");
        ensure!(!matches!(action, Action::Import(_)), "请从对话包预览导入");
        let from = &selected[0].user;
        if let Action::Rename(s) = &action {
            ensure!(
                selected.len() == 1
                    && !s.trim().is_empty()
                    && s.chars().count() <= 120
                    && !s.chars().any(char::is_control),
                "新标题需要 1 至 120 个字符，不能包含换行"
            );
        }
        let mut owners = BTreeSet::from([from.clone()]);
        let mut keys = BTreeSet::new();
        if let Some(to) = action.target() {
            ensure!(
                to != from && catalog.users.iter().any(|x| x == to),
                "请选择另一个本地账号"
            );
            owners.insert(to.to_owned());
            keys.extend(
                catalog
                    .tasks
                    .iter()
                    .filter(|t| t.user == to && !t.removed)
                    .map(|t| t.key.clone()),
            );
        }
        let mut plan = Self {
            action,
            tasks: vec![],
            skipped: vec![],
            owners,
            backup_id: None,
        };
        let mut ids = BTreeSet::new();
        for t in selected {
            ensure!(
                t.user == *from && ids.insert(t.id.clone()),
                "请选择同一账号的不同任务"
            );
            let reason = match &plan.action {
                Action::Backup => None,
                _ if t.auto => Some("自动任务仅可备份"),
                Action::Restore if !t.removed => Some("未移除"),
                Action::Restore if t.log.is_none() => Some("对话文件缺失"),
                Action::Restore
                    if catalog
                        .tasks
                        .iter()
                        .any(|v| v.user == t.user && v.key == t.key && !v.removed) =>
                {
                    Some("已有同源任务")
                }
                Action::Restore if !keys.insert(t.key.clone()) => Some("本次已选同源任务"),
                Action::Restore => None,
                _ if t.removed => Some("需先恢复"),
                Action::Pin(on) if t.pin == *on => Some("置顶状态未改变"),
                Action::Unread(on) if t.unread == *on => Some("已是目标状态"),
                Action::Rename(s) if t.title == *s => Some("标题未改变"),
                Action::Copy(_) | Action::Move(_) if t.log.is_none() || t.length == 0 => {
                    Some("缺少对话记录")
                }
                Action::Copy(_) | Action::Move(_) if !keys.insert(t.key.clone()) => {
                    Some("目标已有同源任务")
                }
                _ => None,
            };
            if let Some(why) = reason {
                plan.skipped
                    .push((format!("{} · {}", t.group, t.title), why.to_string()))
            } else {
                plan.tasks.push(t.clone())
            }
        }
        Ok(plan)
    }
}
impl Store {
    pub fn undo_plan(&self, h: &History, catalog: &Catalog) -> Result<Plan> {
        ensure!(h.undoable, "此备份没有可撤销的操作");
        let rec = self.read_record(&h.dir)?;
        let mut tasks = vec![];
        let mut owners = BTreeSet::new();
        for patch in rec.changes {
            let t = catalog
                .tasks
                .iter()
                .find(|x| x.id == patch.id && x.user == patch.owner)
                .context("任务已不存在，无法安全撤销")?;
            ensure!(
                patch.after_hash == t.stamp,
                "“{}”已发生变化。为保留后续进度，已取消撤销。",
                t.title
            );
            tasks.push(t.clone());
            owners.insert(patch.owner);
        }
        Ok(Plan {
            action: Action::Undo(h.dir.clone()),
            tasks,
            skipped: vec![],
            owners,
            backup_id: Some(h.digest.clone()),
        })
    }
}
fn sql_value(v: &Value) -> Result<Sql> {
    Ok(match v {
        Value::Null => Sql::Null,
        Value::Number(n) => Sql::Integer(n.as_i64().context("数据库值超出范围")?),
        Value::String(s) => Sql::Text(s.clone()),
        _ => bail!("数据库包含未知类型"),
    })
}
fn insert(c: &Connection, table: &str, row: &Row) -> Result<()> {
    ensure!(
        row.keys()
            .all(|k| k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')),
        "数据字段不兼容"
    );
    let keys = row.keys().cloned().collect::<Vec<_>>().join(",");
    let vars = vec!["?"; row.len()].join(",");
    let values = row.values().map(sql_value).collect::<Result<Vec<_>>>()?;
    ensure!(
        c.execute(
            &format!("INSERT INTO {table} ({keys}) VALUES ({vars})"),
            params_from_iter(values)
        )? == 1,
        "写入记录失败"
    );
    Ok(())
}
fn optional_fields(
    c: &Connection,
    table: &str,
    row: &mut Row,
    fields: &[(&str, Value)],
) -> Result<()> {
    let cols = query(c, "SELECT name FROM pragma_table_info(?1)", [table])?;
    for (k, v) in fields {
        if cols.iter().any(|r| text(r, "name") == *k) {
            row.insert((*k).into(), v.clone());
        }
    }
    Ok(())
}
fn update(c: &Connection, r: &Row) -> Result<()> {
    let count=c.execute("UPDATE sessions SET custom_title=?1,unread=?2,pin_order=?3,deleted_at=?4,updated_at=?5 WHERE id=?6 AND user_id=?7 AND transport='local'",params![sql_value(&r["custom_title"])?,sql_value(&r["unread"])?,sql_value(&r["pin_order"])?,sql_value(&r["deleted_at"])?,sql_value(&r["updated_at"])?,text(r,"id"),text(r,"user_id")])?;
    ensure!(count == 1, "更新任务失败");
    Ok(())
}
fn field(r: &mut Row, k: &str, v: impl Into<Value>) {
    if r.contains_key(k) {
        r.insert(k.into(), v.into());
    }
}
fn del(r: &mut Row, at: i64) {
    field(r, "deleted_at", at);
    field(r, "updated_at", at);
}
fn get_original(c: &Connection, t: &Task) -> Result<Row> {
    let r = by_id(c, "sessions", &t.id)?;
    ensure!(
        digest(&r)? == t.stamp && text(&r, "transport") == "local" && text(&r, "user_id") == t.user,
        "“{}”自预览后发生变化，请刷新",
        t.title
    );
    Ok(r)
}
fn patch(c: &Connection, before: Option<Row>, id: &str, log: Option<String>) -> Result<Patch> {
    let r = by_id(c, "sessions", id)?;
    Ok(Patch {
        id: id.to_owned(),
        owner: text(&r, "user_id").to_owned(),
        before,
        after_hash: digest(&r)?,
        log,
    })
}
fn existing(c: &Connection, target: &str, r: &Row) -> Result<bool> {
    Ok(query(c,"select cwd,created_at from sessions where user_id=?1 and transport='local' and created_at=?2 and coalesce(deleted_at,-1)<=0",params![target,num(r,"created_at")])?.iter().any(|q|match_key(q)==match_key(r)))
}

struct Migration<'a> {
    store: &'a Store,
    tx: &'a Connection,
    before: &'a Path,
    stage: &'a mut Stage,
    spaces: HashMap<String, String>,
    folders: Vec<PathBuf>,
}
impl Migration<'_> {
    fn group(&mut self, t: &Task, row: &Row, dest: &str) -> Result<String> {
        let sp = text(row, "space_id");
        if sp.is_empty() {
            return Ok(String::new());
        }
        ensure!(valid(sp), "未知的空间格式");
        if let Some(found) = self.spaces.get(sp) {
            return Ok(found.clone());
        }
        let c = self.tx;
        let mut g = by_id(c, "spaces", sp)?;
        ensure!(
            text(&g, "user_id") == t.user && text(&g, "transport") == "local" && !deleted(&g),
            "任务分组不是可用的本地分组"
        );
        let links = query(
            c,
            "select * from space_folders where space_id=?1 order by sort_order",
            [sp],
        )?;
        ensure!(
            links.iter().all(|x| text(x, "type") == "local")
                && query(
                    c,
                    "select 1 from space_library_folders where space_id=?1",
                    [sp]
                )?
                .is_empty(),
            "分组关联了云端资料，无法安全迁移"
        );
        let norm = crate::platform::path_key;
        let cwd = norm(&t.cwd);
        let path = text(&g, "primary_folder_path");
        let match_dir = |g: &Row| {
            ["primary_folder_path", "create_folder_path"]
                .iter()
                .any(|k| norm(text(g, k)) == cwd)
        };
        for other in query(
            c,
            "select * from spaces where user_id=?1 and transport='local' and deleted_at=-1 and status='active'",
            [dest],
        )? {
            if match_dir(&other) {
                let id = text(&other, "id");
                ensure!(valid(id), "无效的目标分组");
                self.spaces.insert(sp.into(), id.into());
                return Ok(id.into());
            }
        }
        let id = uid();
        let home = self.store.root.parent().context("没有本地用户目录")?;
        let container = home.join("WorkBuddy/spaces");
        let new_folder = container.join(format!(
            "{}_{}",
            date(timestamp(), "%Y_%m_%d_%H-%M-%S"),
            &id[..8]
        ));
        if path.is_empty() && links.is_empty() {
            field(
                &mut g,
                "create_folder_path",
                crate::platform::native_path(&t.cwd),
            );
        } else {
            field(
                &mut g,
                "create_folder_path",
                new_folder.to_string_lossy().to_string(),
            );
            self.folders.push(new_folder);
        }
        field(&mut g, "id", id.clone());
        field(&mut g, "user_id", dest);
        field(&mut g, "pinned", 0);
        field(&mut g, "primary_library_node_id", Value::Null);
        let order:i64=c.query_row("select coalesce(max(sort_order),-1)+1 from spaces where user_id=?1 and transport='local'",[dest],|r|r.get(0))?;
        field(&mut g, "sort_order", order);
        insert(c, "spaces", &g)?;
        let mut list = vec![];
        for mut link in links {
            field(&mut link, "space_id", id.clone());
            list.push(link["path"].clone());
            insert(c, "space_folders", &link)?;
        }
        let history = json!({"version":1,"spaceId":id,"snapshots":[{"at":timestamp(),"reason":"create","primaryFolderPath":g["primary_folder_path"],"folders":list}]});
        self.stage.add(
            Path::new("space-history/spaces").join(format!("{id}.json")),
            serde_json::to_vec(&history)?,
        )?;
        self.spaces.insert(sp.into(), id.clone());
        Ok(id)
    }
    // Create new local records from an explicit field list. No settings or database
    // rows are accepted from an exchange archive.
    fn import_chat(
        &mut self,
        t: &Task,
        chat: &crate::exchange::Chat,
        source: &Row,
    ) -> Result<Patch> {
        let c = self.tx;
        ensure!(!existing(c, &t.user, source)?, "同源对话已存在");
        let folder = crate::platform::native_path(&t.cwd);
        let mut space = String::new();
        let groups = query(
            c,
            "SELECT * FROM spaces WHERE user_id=?1 AND transport='local' AND deleted_at=-1 AND status='active'",
            [&t.user],
        )?;
        for g in &groups {
            if ["primary_folder_path", "create_folder_path"]
                .iter()
                .any(|k| {
                    crate::platform::path_key(text(g, k)) == crate::platform::path_key(&folder)
                })
            {
                ensure!(valid(text(g, "id")), "本地分组编号格式异常");
                space = text(g, "id").to_owned();
                break;
            }
        }
        if space.is_empty() {
            let devices = query(
                c,
                "SELECT device_id FROM spaces WHERE transport='local' AND length(device_id)>0 ORDER BY user_id=?1 DESC LIMIT 1",
                [&t.user],
            )?;
            if let Some(device) = devices.first() {
                space = uid();
                let now = timestamp();
                let label = if t.group.trim().is_empty() {
                    Path::new(&folder)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                } else {
                    t.group.clone()
                };
                let order: i64 = c.query_row(
                    "SELECT coalesce(max(sort_order),-1)+1 FROM spaces WHERE user_id=?1",
                    [&t.user],
                    |r| r.get(0),
                )?;
                let mut group = Row::from([
                    ("id".into(), json!(space)),
                    ("user_id".into(), json!(t.user)),
                    ("name".into(), json!(label)),
                    ("primary_folder_path".into(), json!(folder)),
                    ("create_folder_path".into(), json!(folder)),
                    ("device_id".into(), json!(text(device, "device_id"))),
                    ("status".into(), json!("active")),
                    ("transport".into(), json!("local")),
                    ("sort_order".into(), json!(order)),
                    ("deleted_at".into(), json!(-1)),
                ]);
                optional_fields(
                    c,
                    "spaces",
                    &mut group,
                    &[
                        ("created_at", json!(now)),
                        ("updated_at", json!(now)),
                        ("last_activity_at", json!(t.updated)),
                        ("source_kind", json!("user")),
                    ],
                )?;
                insert(c, "spaces", &group)?;
                c.execute("INSERT INTO space_folders(space_id,path,type,sort_order) VALUES (?1,?2,'local',0)",params![space,folder])?;
                self.stage.add(Path::new("space-history/spaces").join(format!("{space}.json")),serde_json::to_vec(&json!({"version":1,"spaceId":space,"snapshots":[{"at":now,"reason":"create","primaryFolderPath":folder,"folders":[folder]}]}))?)?;
            }
        }
        let mut row = Row::from([
            ("id".into(), json!(t.id)),
            ("user_id".into(), json!(t.user)),
            ("transport".into(), json!("local")),
            ("cwd".into(), json!(t.cwd)),
            ("title".into(), json!(t.title)),
            ("custom_title".into(), json!(t.title)),
            ("created_at".into(), json!(t.created)),
            ("updated_at".into(), json!(t.updated)),
            ("status".into(), json!(t.state)),
            (
                "space_id".into(),
                if space.is_empty() {
                    Value::Null
                } else {
                    json!(space)
                },
            ),
            ("is_background_automation".into(), json!(0)),
            ("pin_order".into(), json!(0)),
            ("unread".into(), json!(0)),
        ]);
        optional_fields(
            c,
            "sessions",
            &mut row,
            &[
                ("last_activity_at", json!(t.updated)),
                ("mode", json!("craft")),
                ("source_mode", json!("craft")),
            ],
        )?;
        insert(c, "sessions", &row)?;
        let slug = t.cwd.replace(":/", "-").replace(['/', '\\', ':'], "-");
        ensure!(
            slug.len() <= 255 && !slug.ends_with([' ', '.']),
            "项目目录名称过长或无效，请指定更短的目录"
        );
        let project = Path::new("projects").join(slug);
        let log = crate::exchange::wb_log(t, chat)?;
        let sha = hash(&log);
        self.stage
            .add(project.join(format!("{}.jsonl", t.id)), log)?;
        self.stage.add(
            project.join(format!("{}.acp-session.json", t.id)),
            serde_json::to_vec(&json!({"acpSessionId":t.id}))?,
        )?;
        if !space.is_empty() {
            self.stage.add(Path::new("space-history/conversations").join(format!("{}.json",t.id)),serde_json::to_vec(&json!({"version":1,"sessionId":t.id,"spaceIdHistory":[{"spaceId":space,"at":timestamp(),"reason":"create"}]}))?)?;
        }
        patch(c, None, &t.id, Some(sha))
    }
    fn clone_task(
        &mut self,
        t: &Task,
        old: &Row,
        target: &str,
        paths: &[PathBuf],
    ) -> Result<Patch> {
        let c = self.tx;
        ensure!(
            !existing(c, target, old)?,
            "目标账号已出现同源任务，请重新预览"
        );
        let pref=query(c,"select permission_mode,use_sandbox_cli from sessions where user_id=?1 and transport='local' and deleted_at is null and coalesce(is_background_automation,0)=0 order by updated_at desc limit 1",[target])?.into_iter().next();
        let id = uid();
        let space = self.group(t, old, target)?;
        let sp = text(old, "space_id");
        let mut r = old.clone();
        for key in [
            "expert_id",
            "expert_locale",
            "expert_runtime_identity",
            "expert_marketplace",
            "project_id",
            "plugin_context_json",
            "session_settings",
            "last_user_prompt_expert_selection",
            "buddy_snapshot_id",
            "buddy_binding_json",
            "conversation_origin",
            "visibility",
            "group_id",
            "group_title",
            "agent_dirty",
            "agent_dirty_at",
            "agent_last_synced",
            "verified_at",
            "released_from_automation_id",
            "goal_json",
            "artifact_storage",
        ] {
            field(&mut r, key, Value::Null)
        }
        field(&mut r, "addon_selection", Value::Null);
        for k in ["permission_mode", "use_sandbox_cli"] {
            field(
                &mut r,
                k,
                pref.as_ref()
                    .and_then(|p| p.get(k))
                    .cloned()
                    .unwrap_or(Value::Null),
            );
        }
        field(&mut r, "id", id.clone());
        field(
            &mut r,
            "space_id",
            if space.is_empty() {
                Value::Null
            } else {
                json!(space)
            },
        );
        field(&mut r, "user_id", target);
        field(&mut r, "pin_order", 0);
        field(&mut r, "deleted_at", Value::Null);
        if text(&r, "status") == "working" {
            field(&mut r, "status", "active");
        }
        insert(c, "sessions", &r)?;
        for table in [
            "session_usage",
            "session_turn_interruptions",
            "session_model_switch_events",
        ] {
            for mut entry in query(
                c,
                &format!("SELECT * FROM {table} WHERE session_id=?1"),
                [&t.id],
            )? {
                field(&mut entry, "session_id", id.clone());
                field(&mut entry, "credit_json", Value::Null);
                field(&mut entry, "user_id", target);
                field(&mut entry, "id", uid());
                insert(c, table, &entry)?;
            }
        }
        let mapping = FileMap {
            task: t,
            new: &id,
            space: sp,
            new_space: &space,
        };
        let mut found = None;
        for rel in paths {
            if rel.starts_with("space-history/conversations") && space.is_empty() {
                continue;
            }
            let newpath =
                PathBuf::from(rel.to_str().context("文件名编码无效")?.replace(&t.id, &id));
            ensure!(newpath != *rel, "无效的关联路径");
            let data = mapping.render(rel, fs::read(checked(self.before, rel)?)?)?;
            if newpath
                .file_name()
                .is_some_and(|x| x.to_string_lossy() == format!("{id}.jsonl"))
            {
                found = Some(hash(&data))
            }
            self.stage.add(newpath, data)?;
        }
        ensure!(found.is_some(), "缺少可用的任务正文");
        ensure!(by_id(c, "sessions", &id)? == r, "新任务元数据校验失败");
        patch(c, None, &id, found)
    }
}
impl Store {
    #[cfg(test)]
    pub fn apply(&self, plan: &Plan, progress: impl Fn(String)) -> Result<PathBuf> {
        let h = self.execute(plan, plan.action == Action::Backup, progress)?;
        self.finish_backup(&h, crate::retention::Disposition::Keep)?;
        Ok(h.dir)
    }
    #[cfg(test)]
    pub fn execute(
        &self,
        plan: &Plan,
        favorite: bool,
        progress: impl Fn(String),
    ) -> Result<History> {
        self.execute_reserved(plan, favorite, progress)
            .map(|(h, _)| h)
    }
    // Keep the same writer reservation until the user has decided the fate of this snapshot.
    pub fn execute_reserved(
        &self,
        plan: &Plan,
        favorite: bool,
        progress: impl Fn(String),
    ) -> Result<(History, fs::File)> {
        self.offline()?;
        let undo_guard = matches!(plan.action, Action::Undo(_))
            .then(|| self.backup_lock())
            .transpose()?;
        ensure!(!plan.tasks.is_empty(), "没有需要变更的任务");
        let undo = if let Action::Undo(folder) = &plan.action {
            progress("校验原备份与后续修改…".into());
            let rec = self.verify_backup(folder)?;
            ensure!(
                self.history()?.iter().any(|item| item.dir == *folder
                    && item.undoable
                    && Some(&item.digest) == plan.backup_id.as_ref()),
                "本次操作已撤销或记录已变化"
            );
            for (f, sha) in &rec.copies {
                if f.starts_with("space-history/spaces") {
                    continue;
                }
                ensure!(
                    fingerprint(&checked(&self.root, f)?)? == *sha,
                    "副本已产生新内容，停止撤销以保留进度"
                );
            }
            Some(rec)
        } else {
            None
        };
        let mut db = self.open(true)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut originals = vec![];
        for (i, t) in plan.tasks.iter().enumerate() {
            if let Action::Import(chats) = &plan.action {
                ensure!(
                    chats.len() == plan.tasks.len()
                        && valid(&t.id)
                        && valid(&t.user)
                        && plan.owners.len() == 1
                        && plan.owners.contains(&t.user)
                        && t.created == chats[i].created,
                    "导入计划不一致"
                );
                crate::exchange::local_dir(&t.cwd)?;
                ensure!(!query(&tx,"select user_id from sessions where user_id=?1 and transport='local' union select user_id from spaces where user_id=?1 and transport='local'",[&t.user])?.is_empty(),"目标账号已不存在");
                let row = Row::from([
                    ("cwd".into(), json!(t.cwd)),
                    ("created_at".into(), json!(t.created)),
                ]);
                ensure!(
                    !existing(&tx, &t.user, &row)?,
                    "目标已有同源任务，请重新预览"
                );
                originals.push(row);
                continue;
            }
            let original = get_original(&tx, t)?;
            if let Some(log) = &t.log {
                let now = fs::metadata(log).context("预览时的对话文件已找不到，请刷新")?;
                ensure!(
                    now.len() == t.length && now.modified().ok() == t.modified,
                    "“{}”的对话文件已改变，请刷新后再操作",
                    t.title
                );
            }
            if let Some(record) = &undo
                && let Some(p) = record.changes.iter().find(|p| p.id == t.id)
                && let Some(before) = &p.before
                && deleted(&original)
                && !deleted(before)
            {
                ensure!(
                    !existing(&tx, &t.user, before)?,
                    "原账号已存在同源任务，请先核对当前进度"
                );
            }
            if plan.action != Action::Backup {
                ensure!(
                    num(&original, "is_background_automation") == 0,
                    "自动任务仅可备份"
                );
            }
            if let Some(target) = plan.action.target() {
                ensure!(
                    valid(target) && target != t.user && !deleted(&original),
                    "源账号或目标账号无效"
                );
                ensure!(!query(&tx,"select user_id from sessions where user_id=?1 and transport='local' union select user_id from spaces where user_id=?1 and transport='local'",[target])?.is_empty(),"目标账号已不存在");
                ensure!(
                    !existing(&tx, target, &original)?,
                    "目标已有同源记录，请重新预览"
                );
            }
            if plan.action == Action::Restore {
                ensure!(
                    deleted(&original)
                        && !existing(&tx, &t.user, &original)?
                        && t.log.as_ref().is_some_and(|f| f.is_file()),
                    "会话已恢复、缺失或已有同源任务"
                );
            }
            originals.push(original);
        }
        progress("保存并校验数据库快照…".into());
        let guard = match undo_guard {
            Some(g) => g,
            None => self.backup_lock()?,
        };
        let dir = self.new_backup()?;
        let base = dir.join("before");
        // Use a second read connection under the writer reservation. SQLite backs up the WAL as well.
        let reader = self.open(false)?;
        let db_hash = backup_db(&reader, &base)?;
        drop(reader);
        let mut rec = Record {
            version: 1,
            at: timestamp(),
            label: plan.action.label(),
            count: plan.tasks.len(),
            database: db_hash,
            original: BTreeMap::new(),
            changes: vec![],
            copies: BTreeMap::new(),
            undo_of: plan.backup_id.clone(),
        };
        let mut batches = HashMap::new();
        let mut paths = BTreeSet::new();
        for owner in &plan.owners {
            let p = sidepath(owner)?;
            if checked(&self.root, &p)?.try_exists()? {
                paths.insert(p);
            }
        }
        for (task, old) in plan.tasks.iter().zip(&originals) {
            let related_files = if task.log.is_some() {
                related(self, task)?
            } else {
                vec![]
            };
            let sp = text(old, "space_id");
            if valid(sp) {
                let p = Path::new("space-history/spaces").join(format!("{sp}.json"));
                if checked(&self.root, &p)?.try_exists()? {
                    paths.insert(p);
                }
            }
            paths.extend(related_files.iter().cloned());
            batches.insert(task.id.clone(), related_files);
        }
        for (i, rel) in paths.iter().enumerate() {
            if i % 10 == 0 {
                progress(format!("备份并校验文件  {} / {}", i + 1, paths.len()));
            }
            let from = checked(&self.root, rel)?;
            let dest = checked(&base, rel)?;
            rec.original
                .insert(rel.clone(), verified_copy(&from, &dest)?);
        }
        create(&dir.join("backup.json"), &serde_json::to_vec_pretty(&rec)?)?;
        let stage_dir = dir.join("stage");
        fs::create_dir(&stage_dir)?;
        let mut stage = Stage::new(stage_dir);
        let mut sides = vec![];
        let mut applied = 0usize;
        let write_result = (|| -> Result<String> {
            let mut migration = Migration {
                store: self,
                tx: &tx,
                before: &base,
                stage: &mut stage,
                spaces: HashMap::new(),
                folders: vec![],
            };
            let mut top:i64=tx.query_row("SELECT coalesce(max(pin_order),0) FROM sessions WHERE user_id=?1 AND transport='local'",[&plan.tasks[0].user],|r|r.get(0))?;
            for (i, (t, row)) in plan.tasks.iter().zip(&originals).enumerate() {
                progress(format!("处理任务  {} / {}", i + 1, plan.tasks.len()));
                let mut after = row.clone();
                let now = timestamp();
                match &plan.action {
                    Action::Backup => continue,
                    Action::Import(chats) => {
                        rec.changes.push(migration.import_chat(t, &chats[i], row)?);
                        continue;
                    }
                    Action::Copy(target) | Action::Move(target) => {
                        let p = migration
                            .clone_task(t, row, target, &batches[&t.id])
                            .with_context(|| format!("无法迁移“{}”", t.title))?;
                        rec.changes.push(p);
                        if matches!(plan.action, Action::Copy(_)) {
                            continue;
                        }
                        del(&mut after, now);
                    }
                    Action::Rename(v) => {
                        field(&mut after, "custom_title", v.trim());
                        field(&mut after, "updated_at", now);
                    }
                    Action::Pin(on) => {
                        top = top.checked_add(1).context("置顶顺序超出范围")?;
                        field(&mut after, "pin_order", if *on { top } else { 0 });
                    }
                    Action::Unread(on) => field(&mut after, "unread", i64::from(*on)),
                    Action::Trash => del(&mut after, now),
                    Action::Restore => {
                        field(&mut after, "deleted_at", Value::Null);
                        field(&mut after, "updated_at", now);
                    }
                    Action::Undo(_) => {
                        let patch = undo
                            .as_ref()
                            .unwrap()
                            .changes
                            .iter()
                            .find(|p| p.id == t.id && p.owner == t.user)
                            .context("撤销清单无效")?;
                        ensure!(
                            patch.after_hash == digest(row)?,
                            "会话已更改，已保留之后的工作"
                        );
                        if let Some(before) = &patch.before {
                            after = before.clone();
                        } else {
                            del(&mut after, now)
                        }
                    }
                }
                update(&tx, &after)?;
                ensure!(by_id(&tx, "sessions", &t.id)? == after, "写入后校验不一致");
                rec.changes
                    .push(patch(&tx, Some(row.clone()), &t.id, None)?);
            }
            let folders = std::mem::take(&mut migration.folders);
            drop(migration);
            if !rec.changes.is_empty() {
                for user in &plan.owners {
                    if !rec.changes.iter().any(|patch| patch.owner == *user) {
                        continue;
                    }
                    if let Some(sidebar) = Sidebar::prepare(&tx, &self.root, user, &rec.changes)? {
                        ensure!(
                            rec.original.get(&sidepath(user)?) == Some(&hash(&sidebar.old)),
                            "侧栏在备份后发生变化"
                        );
                        sides.push(sidebar);
                    }
                }
            }
            progress("校验任务、分组和关联文件…".into());
            integrity(&tx)?;
            rec.copies = stage.entries.clone();
            let payload = serde_json::to_vec_pretty(&rec)?;
            create(&dir.join("manifest.json"), &payload)?;
            let checksum = hash(&payload);
            create(&dir.join("pending.sha256"), checksum.as_bytes())?;
            // Store the choice before publication, even if the application exits before review.
            crate::retention::write_class(&dir, &checksum, favorite)?;
            self.offline()?;
            for (rel, h) in &rec.original {
                ensure!(
                    fingerprint(&checked(&self.root, rel)?)? == *h,
                    "备份后源文件已发生变化，请重新预览"
                )
            }
            for f in folders {
                let parent = f.parent().unwrap();
                let home = self.root.parent().unwrap();
                let _ = checked(home, parent.strip_prefix(home)?)?;
                fs::create_dir_all(parent)?;
                fs::create_dir(&f)?;
                stage.dirs.push(f);
            }
            stage.publish(&self.root)?;
            progress("正在保存侧栏和数据库…".into());
            for side in &sides {
                side.replace(false)?;
                applied += 1;
            }
            self.offline()?;
            tx.commit()?;
            Ok(checksum)
        })();
        let digest = match write_result {
            Err(e) => {
                let mut cache_ok = true;
                for side in sides[..applied].iter().rev() {
                    if side.replace(true).is_err() {
                        cache_ok = false;
                    }
                }
                stage.rollback(&self.root);
                if !cache_ok {
                    bail!(
                        "{e:#}。数据库已回滚，侧栏可能需要刷新。备份位于 {}",
                        dir.display()
                    );
                }
                return Err(e.context("操作未提交，已保留写入前的备份"));
            }
            Ok(checksum) => {
                fs::rename(dir.join("pending.sha256"), dir.join("committed.sha256")).with_context(
                    || {
                        format!(
                            "变更已提交，但未能标记回执。请先检查 {}，不要重复执行",
                            dir.display()
                        )
                    },
                )?;
                checksum
            }
        };
        Ok((
            History {
                dir,
                at: rec.at,
                label: rec.label,
                count: rec.count,
                files: rec.original.len() + 1,
                undoable: !rec.changes.is_empty() && rec.undo_of.is_none(),
                done: true,
                digest,
                favorite,
            },
            guard,
        ))
    }
}
