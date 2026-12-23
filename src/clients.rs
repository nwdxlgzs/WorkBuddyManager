// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! Export text-only history without launching a model or copying client settings.
mod database;
mod formats;
mod harness;
mod minimax;
#[cfg(test)]
mod tests;
use crate::{
    catalog::*,
    exchange::{Chat, Role, local_dir, publish_new},
    files::{checked, fingerprint},
};
use anyhow::{Context, Result, ensure};
use chrono::{SecondsFormat, Utc};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    Codex,
    Claude,
    OpenCode,
    ZCode,
    Harness,
    MiniMax,
    Pi,
    Kimi,
    Qoder,
    Trae,
}

pub struct Delivery {
    pub receipts: Vec<Receipt>,
    pub backup: Option<(crate::history::History, fs::File)>,
}

// Electron installers may live on a different volume from the user's profile.
// Read the registered icon's parent and require the actual executable there.
#[cfg(windows)]
fn registered_app(key: &str, exe: &str) -> bool {
    use windows_sys::Win32::System::Registry::*;
    let key: Vec<_> = format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{key}")
        .encode_utf16()
        .chain([0])
        .collect();
    let value: Vec<_> = "DisplayIcon".encode_utf16().chain([0]).collect();
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut buf = vec![0u16; 32768];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: both names are nul-terminated, and bytes is the buffer capacity in bytes.
        if unsafe {
            RegGetValueW(
                hive,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        } == 0
        {
            let icon = String::from_utf16_lossy(&buf[..(bytes as usize / 2).saturating_sub(1)]);
            let icon = Path::new(icon.trim_end_matches(",0").trim_matches('"'));
            if icon.is_absolute() && icon.with_file_name(exe).is_file() {
                return true;
            }
        }
    }
    false
}

fn project(chat: &Chat, dir: &str) -> Result<PathBuf> {
    local_dir(if dir.trim().is_empty() {
        &chat.cwd
    } else {
        dir
    })
    .map(|path| path.components().collect())
    .with_context(|| format!("找不到“{}”的项目目录", chat.title))
}

impl Client {
    pub const ALL: [Self; 10] = [
        Self::Codex,
        Self::Claude,
        Self::OpenCode,
        Self::ZCode,
        Self::Harness,
        Self::MiniMax,
        Self::Pi,
        Self::Kimi,
        Self::Qoder,
        Self::Trae,
    ];
    pub fn database(self) -> bool {
        matches!(self, Self::OpenCode | Self::ZCode | Self::MiniMax)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::OpenCode => "OpenCode",
            Self::ZCode => "ZCode",
            Self::Harness => "DeepSeek Harness",
            Self::MiniMax => "MiniMax Code",
            Self::Pi => "Pi",
            Self::Kimi => "Kimi Code",
            Self::Qoder => "Qoder CLI",
            Self::Trae => "TRAE CLI",
        }
    }
    pub fn resume_command(self, id: &str) -> Option<String> {
        match self {
            Self::Codex => Some(format!("codex resume {id}")),
            Self::Claude => Some(format!("claude --resume {id}")),
            Self::OpenCode => Some(format!("opencode --session {id}")),
            Self::MiniMax => Some(format!("mcode --session {id}")),
            Self::Pi => Some(format!("pi --session {id}")),
            Self::Kimi => Some(format!("kimi --session {id}")),
            Self::Qoder => Some(format!("qoder --resume {id}")),
            Self::Trae => Some(format!("traecli resume {id}")),
            Self::ZCode | Self::Harness => None,
        }
    }
    pub fn installed(self) -> bool {
        let name = match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::OpenCode => "opencode",
            Self::ZCode => "zcode",
            Self::Harness => "dsh",
            Self::MiniMax => "mcode",
            Self::Pi => "pi",
            Self::Kimi => "kimi",
            Self::Qoder => "qoder",
            Self::Trae => "traecli",
        };
        #[cfg(windows)]
        let desktop = match self {
            Self::ZCode => Some("268ce9e6-a30b-5890-ad18-d4b3ebba5377"),
            Self::Harness => Some("1bf39983-50d0-5fe0-9ef4-cece76f67c5e"),
            _ => None,
        };
        #[cfg(windows)]
        if let Some(id) = desktop {
            let exe = format!("{}.exe", self.name());
            if registered_app(id, &exe)
                || ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"]
                    .iter()
                    .filter_map(env::var_os)
                    .map(PathBuf::from)
                    .any(|base| {
                        base.is_absolute()
                            && [base.join("Programs"), base]
                                .iter()
                                .any(|p| p.join(self.name()).join(&exe).is_file())
                    })
            {
                return true;
            }
        }
        let mut dirs: Vec<_> = env::var_os("PATH")
            .map(|p| env::split_paths(&p).collect())
            .unwrap_or_default();
        let home = crate::platform::home();
        if home.is_absolute() {
            match self {
                Self::MiniMax => {
                    dirs.extend([home.join(".minimax-code/bin"), home.join(".minimax/bin")])
                }
                Self::Kimi => dirs.push(home.join(".kimi-code/bin")),
                Self::Qoder => dirs.push(home.join(".qoder/bin")),
                _ => (),
            }
            dirs.extend([
                home.join(".local/bin"),
                home.join(".bun/bin"),
                home.join(".cargo/bin"),
                #[cfg(windows)]
                home.join("scoop/shims"),
                #[cfg(windows)]
                home.join("AppData/Roaming/npm"),
                #[cfg(target_os = "linux")]
                home.join(".local/share/pnpm"),
                #[cfg(target_os = "linux")]
                home.join(".opencode/bin"),
                #[cfg(target_os = "linux")]
                home.join(".npm-global/bin"),
            ]);
        }
        match self {
            Self::Trae => dirs.extend(env::var_os("TRAECLI_INSTALL_DIR").map(PathBuf::from)),
            Self::Kimi => {
                dirs.extend(env::var_os("KIMI_INSTALL_DIR").map(|p| PathBuf::from(p).join("bin")))
            }
            _ => (),
        }
        #[cfg(target_os = "linux")]
        {
            dirs.extend([
                PathBuf::from("/usr/local/bin"),
                PathBuf::from("/usr/bin"),
                PathBuf::from("/snap/bin"),
            ]);
            let desktop: &[&str] = match self {
                Self::ZCode => &["/opt/ZCode/zcode", "/opt/zcode/zcode"],
                Self::Harness => &[
                    "/opt/DeepSeek Harness/deepseek-harness",
                    "/opt/deepseek-harness/deepseek-harness",
                ],
                _ => &[],
            };
            desktop
                .iter()
                .any(|p| crate::platform::executable(Path::new(p)))
                || dirs
                    .iter()
                    .any(|d| crate::platform::executable(&d.join(name)))
        }
        #[cfg(windows)]
        {
            if let Some(local) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
                dirs.push(local.join("Programs").join(name));
                dirs.push(local.join("Programs").join(name).join("bin"));
                dirs.push(local.join("pnpm"));
                if self==Self::Codex && local.join("Microsoft/WindowsApps/OpenAI.Codex_2p2nqsd0c76g0/codex-core-command-runner.exe").is_file(){return true;}
            }
            if let Some(npm) = env::var_os("APPDATA").map(PathBuf::from) {
                dirs.push(npm.join("npm"));
                if self == Self::OpenCode
                    && npm
                        .join("npm/node_modules/opencode-ai/bin/opencode.exe")
                        .is_file()
                {
                    return true;
                }
            }
            dirs.iter().any(|p| {
                p.is_absolute()
                    && ["exe", "cmd", "bat", "ps1"]
                        .iter()
                        .any(|ext| p.join(format!("{name}.{ext}")).is_file())
            })
        }
    }
    pub fn home(self) -> Result<PathBuf> {
        let user = crate::platform::home();
        let base = |key: &str, fallback: &str| {
            env::var_os(key)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| user.join(fallback))
        };
        let root = match self {
            Self::Codex => base("CODEX_HOME", ".codex"),
            Self::Claude => base("CLAUDE_CONFIG_DIR", ".claude"),
            Self::OpenCode => base("XDG_DATA_HOME", ".local/share").join("opencode"),
            Self::ZCode => base("ZCODE_DATA_BASE_DIR", "").join(".zcode"),
            Self::Harness => base("DSH_HOME", ".dsh"),
            Self::MiniMax => base("MINIMAX_DATA_DIR", ".minimax"),
            Self::Pi => base("PI_CODING_AGENT_DIR", ".pi/agent"),
            Self::Kimi => base("KIMI_CODE_HOME", ".kimi-code"),
            Self::Qoder => base("QODER_CONFIG_DIR", ".qoder"),
            Self::Trae => env::var_os("TRAECLI_HOME")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| base("TRAE_HOME", ".trae").join("cli")),
        };
        ensure!(
            crate::platform::local_path(&root),
            "{} 数据目录必须在本机",
            self.name()
        );
        Ok(root)
    }
    pub fn export(
        self,
        store: &Store,
        chats: &[Chat],
        dir: &str,
        favorite: bool,
    ) -> Result<Delivery> {
        ensure!(
            self.installed(),
            "未检测到 {}，请安装后重新打开此页面",
            self.name()
        );
        let root = self.home()?;
        if self.database() {
            return database::export(self, store, &root, chats, dir, favorite);
        }
        Ok(Delivery {
            receipts: self.export_to(&root, chats, dir)?,
            backup: None,
        })
    }
    pub(crate) fn export_to(self, root: &Path, chats: &[Chat], dir: &str) -> Result<Vec<Receipt>> {
        ensure!(!chats.is_empty(), "请先勾选对话");
        let mut batch = Vec::new();
        for chat in chats {
            let folder = project(chat, dir)?;
            let cwd = folder.to_str().context("项目目录不是有效的 Unicode 路径")?;
            let id = uid();
            let now = timestamp();
            let data = match self {
                Self::OpenCode | Self::ZCode | Self::MiniMax => {
                    anyhow::bail!("需要数据库备份后才能导出")
                }
                Self::Harness => Transcript::single(harness::transcript(chat, cwd, &id)?),
                Self::Pi => Transcript::single(formats::pi(chat, cwd, &id)?),
                Self::Kimi => formats::kimi(chat, cwd, &id, root)?,
                Self::Codex | Self::Trae => {
                    let local = date(now, "%Y/%m/%d");
                    let ts = date(now, "%Y-%m-%dT%H-%M-%S");
                    let file = PathBuf::from(format!("sessions/{local}/rollout-{ts}-{id}.jsonl"));
                    Transcript::single((
                        file,
                        rollout(chat, cwd, &id, now, self == Self::Trae)?,
                        id,
                    ))
                }
                Self::Claude | Self::Qoder => {
                    let key = project_key(cwd, self)?;
                    Transcript::single((
                        Path::new("projects").join(key).join(format!("{id}.jsonl")),
                        transcript(
                            chat,
                            cwd,
                            &id,
                            if self == Self::Qoder {
                                "1.2.3"
                            } else {
                                "2.1.310"
                            },
                        )?,
                        id,
                    ))
                }
            };
            batch.push((
                Receipt {
                    title: chat.title.clone(),
                    path: root.join(&data.files[0].0),
                    session_id: data.session_id,
                    cwd: folder,
                },
                data.files,
            ));
        }
        // An agent home such as .pi/agent may not exist on first use.
        for ancestor in root.ancestors() {
            if ancestor.symlink_metadata().is_ok() {
                plain(ancestor)?;
            }
        }
        fs::create_dir_all(root)?;
        plain(root)?;
        let mut files = Published::default();
        let mut receipts = Vec::new();
        for (receipt, items) in batch {
            for (rel, raw) in items {
                if let Err(err) = files.write(root, &rel, &raw) {
                    return Err(files.rollback(err));
                }
            }
            receipts.push(receipt);
        }
        Ok(receipts)
    }
}
struct Transcript {
    session_id: String,
    files: Vec<(PathBuf, Vec<u8>)>,
}
impl Transcript {
    fn single((path, data, session_id): (PathBuf, Vec<u8>, String)) -> Self {
        Self {
            session_id,
            files: vec![(path, data)],
        }
    }
}

// Only files created by this export and still matching their digest may be removed.
#[derive(Default)]
pub(crate) struct Published(Vec<(PathBuf, String)>);
impl Published {
    pub(crate) fn write(&mut self, root: &Path, rel: &Path, data: &[u8]) -> Result<()> {
        let p = checked(root, rel)?;
        fs::create_dir_all(p.parent().context("缺少父目录")?)?;
        checked(root, rel)?;
        publish_new(&p, data).with_context(|| format!("无法创建 {}", p.display()))?;
        self.0.push((p, hash(data)));
        Ok(())
    }
    pub(crate) fn rollback(&self, err: anyhow::Error) -> anyhow::Error {
        let mut remaining = 0;
        for (path, digest) in self.0.iter().rev() {
            if fingerprint(path).as_ref().ok() != Some(digest) || fs::remove_file(path).is_err() {
                remaining += 1;
            }
        }
        err.context(format!(
            "导出中断，已撤回可安全移除的新文件，另有 {remaining} 份需要检查"
        ))
    }
}
#[derive(Clone, Debug)]
pub struct Receipt {
    pub title: String,
    pub session_id: String,
    pub path: PathBuf,
    pub cwd: PathBuf,
}
fn iso(ms: i64) -> Result<String> {
    Ok(chrono::DateTime::<Utc>::from_timestamp_millis(ms)
        .context("消息时间无效")?
        .to_rfc3339_opts(SecondsFormat::Millis, true))
}
fn line(out: &mut Vec<u8>, v: Value) -> Result<()> {
    serde_json::to_writer(&mut *out, &v)?;
    out.push(b'\n');
    Ok(())
}
fn rollout(chat: &Chat, cwd: &str, id: &str, now: i64, trae: bool) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut append = |at: i64, kind: &str, payload: Value| {
        line(
            &mut out,
            json!({"timestamp":iso(at)?,"type":kind,"payload":payload}),
        )
    };
    append(
        now,
        "session_meta",
        json!({"id":id,"timestamp":iso(now)?,"cwd":cwd,"originator":"workbuddy_manager","cli_version":if trae{"0.225.0"}else{"0.164.0"},"source":"cli","model_provider":if trae{"trae"}else{"openai"}}),
    )?;
    let mut turn = uid();
    for (i, m) in chat.messages.iter().enumerate() {
        let user = m.role == Role::User;
        if i == 0 || user {
            turn = uid();
            append(
                m.at,
                "event_msg",
                json!({"type":"task_started","turn_id":turn,"started_at":m.at/1000,"collaboration_mode_kind":"default"}),
            )?;
        }
        let kind = if user { "input_text" } else { "output_text" };
        append(
            m.at,
            "response_item",
            json!({"type":"message","role":m.role,"content":[{"type":kind,"text":m.text}]}),
        )?;
        let event = if user {
            json!({"type":"user_message","message":m.text,"images":[],"local_images":[],"text_elements":[]})
        } else {
            json!({"type":"agent_message","message":m.text})
        };
        append(m.at, "event_msg", event)?;
        if chat
            .messages
            .get(i + 1)
            .is_none_or(|next| next.role == Role::User)
        {
            append(
                m.at,
                "event_msg",
                json!({"type":"task_complete","turn_id":turn,"completed_at":m.at/1000,"last_agent_message":(!user).then_some(&m.text)}),
            )?;
        }
    }
    append(
        now,
        "event_msg",
        json!({"type":"thread_name_updated","thread_id":id,"thread_name":chat.title}),
    )?;
    Ok(out)
}
fn project_key(cwd: &str, client: Client) -> Result<String> {
    let mut key = String::new();
    for ch in cwd.encode_utf16() {
        key.push(if ch < 128 && (ch as u8).is_ascii_alphanumeric() {
            ch as u8 as char
        } else {
            '-'
        });
    }
    if client == Client::Qoder && key.len() > 200 {
        let h = cwd
            .encode_utf16()
            .fold(5381i32, |h, v| h.wrapping_mul(33) ^ i32::from(v));
        key.truncate(200);
        key.push('-');
        key.push_str(&formats::base36(h.unsigned_abs()));
    } else {
        ensure!(
            key.len() <= 200,
            "Claude Code 项目目录过长，请指定较短的本机目录"
        );
    }
    Ok(key)
}
fn transcript(chat: &Chat, cwd: &str, id: &str, version: &str) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut parent: Option<String> = None;
    for m in &chat.messages {
        let uuid = uid();
        let body = if m.role == Role::User {
            json!({"role":"user","content":m.text})
        } else {
            json!({"type":"message","id":format!("msg_{}",uid().replace('-',"")),"role":"assistant","model":"workbuddy-import","content":[{"type":"text","text":m.text}],"stop_reason":"end_turn","stop_sequence":null,"usage":{"input_tokens":0,"output_tokens":0}})
        };
        line(
            &mut out,
            json!({"type":m.role,"message":body,"parentUuid":parent,"uuid":uuid,"isSidechain":false,"userType":"external","cwd":cwd,"sessionId":id,"timestamp":iso(m.at)?,"entrypoint":"cli","version":version}),
        )?;
        parent = Some(uuid);
    }
    line(
        &mut out,
        json!({"type":"custom-title","customTitle":chat.title,"sessionId":id}),
    )?;
    Ok(out)
}
