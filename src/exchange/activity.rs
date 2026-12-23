// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! Supplemental local history. No field of this type is part of a portable Chat.
use crate::{
    catalog::plain,
    files::{checked, clean},
    platform::{local_path, path_key},
};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use cpui::Bitmap;
use regex::Regex;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
};

const IMAGE_BYTES: usize = 16 * 1024 * 1024;
const TEXT_BYTES: usize = 1024 * 1024;
const OVER_LIMIT: &str = "内容超出预览大小限制";
const OUTSIDE: &str = "仅可查看项目或当前任务目录内的本地图片";
const BAD_IMAGE: &str = "图片损坏、尺寸过大或格式不支持。支持 PNG、JPEG 和 WebP";

#[derive(Clone)]
enum Source {
    File(PathBuf, PathBuf),
    Inline(Arc<str>),
    Unavailable(&'static str),
}
#[derive(Clone)]
pub struct Picture {
    pub name: String,
    source: Source,
    pub step: Option<usize>,
}
impl Picture {
    pub fn load(&self) -> Result<Bitmap> {
        let bytes = match &self.source {
            Source::Unavailable(reason) => anyhow::bail!(*reason),
            Source::Inline(data) => STANDARD
                .decode(data.as_bytes())
                .map_err(|_| anyhow::anyhow!(BAD_IMAGE))?,
            Source::File(root, rel) => {
                // Recheck every component at click time. Do not follow directory links.
                let path = (|| -> Result<_> {
                    for ancestor in root
                        .ancestors()
                        .filter(|p| p.has_root())
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                    {
                        plain(ancestor)?;
                    }
                    let path = checked(root, rel)?;
                    plain(&path)?;
                    ensure!(
                        path.is_file() && path.canonicalize()?.starts_with(root.canonicalize()?),
                        OUTSIDE
                    );
                    Ok(path)
                })()
                .map_err(|_| anyhow::anyhow!("图片已移动、无法读取或路径包含链接"))?;
                let mut bytes = Vec::new();
                File::open(path)?
                    .take(IMAGE_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)?;
                bytes
            }
        };
        ensure!(bytes.len() <= IMAGE_BYTES, "图片超过 16 MB，已跳过");
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Bitmap::from_png(&bytes)
        } else if bytes.starts_with(b"\xff\xd8\xff") {
            Bitmap::from_jpeg(&bytes)
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            Bitmap::from_webp(&bytes)
        } else {
            anyhow::bail!(BAD_IMAGE)
        }
        .map_err(|_| anyhow::anyhow!(BAD_IMAGE))
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum State {
    Returned,
    Failed,
    Interrupted,
    Pending,
    Orphan,
}

pub struct Step {
    pub name: String,
    pub at: i64,
    pub state: State,
    pub detail: String,
    pub image: Option<usize>,
}
#[derive(Default)]
pub struct Group {
    pub steps: Vec<Step>,
    pub images: Vec<Picture>,
    pub failed: usize,
    pub unfinished: usize,
}
#[derive(Default)]
pub struct Activity {
    // Key is the number of visible messages already read. One run per gap.
    pub groups: BTreeMap<usize, Group>,
    pub has_steps: bool,
    roots: Vec<PathBuf>,
    calls: HashMap<String, (usize, usize)>,
    text_bytes: usize,
    inline_bytes: usize,
}
static MARKDOWN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"!\[[^\]\r\n]*\]\(([^)\r\n]+)\)").unwrap());
static EXIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?im)^\s*exit[ _-]?code\s*[:=]\s*(-?\d+)\b").unwrap());
fn image_path(path: &str) -> bool {
    matches!(
        Path::new(path)
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "avif" | "heic" | "svg"
    )
}
fn values(v: &Value) -> &[Value] {
    v.as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(v))
}
fn text_block(v: &Value) -> Option<&str> {
    if !matches!(
        v["type"].as_str(),
        None | Some("text" | "input_text" | "output_text")
    ) {
        return None;
    }
    v.as_str().or_else(|| v["text"].as_str())
}
fn redact(value: &mut Value) {
    match value {
        Value::Object(o) => {
            o.retain(|k, _| {
                !matches!(
                    k.as_str(),
                    "providerData" | "__codebuddyLocal" | "rawContent" | "reasoning" | "thinking"
                )
            });
            for (k, v) in o {
                match k.to_ascii_lowercase().replace(['-', '_'], "").as_str() {
                    "authorization" | "password" | "cookie" | "apikey" | "accesstoken"
                    | "refreshtoken" | "token" | "clientsecret" | "secret" => {
                        *v = Value::from("[REDACTED]")
                    }
                    _ => redact(v),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact),
        Value::String(s) if s.starts_with("data:image/") => *s = "[图片]".into(),
        _ => {}
    }
}
fn formatted(v: &mut Value) -> String {
    redact(v);
    if let Some(s) = v.as_str() {
        s.to_owned()
    } else if v.is_null() {
        String::new()
    } else {
        serde_json::to_string_pretty(v).unwrap_or_default()
    }
}
fn state(v: &Value, text: &str, fallback: State) -> State {
    let tool = &v["providerData"]["toolResult"];
    let failure =
        |s: &Value| !matches!(s, Value::Null | Value::Bool(false)) && s.as_str() != Some("");
    if matches!(v["status"].as_str(), Some("failed" | "error"))
        || failure(&tool["error"])
        || failure(&v["error"])
        || tool["isError"] == true
        || v["isError"] == true
        || v["output"]["isError"] == true
        || EXIT
            .captures_iter(text)
            .any(|cap| cap[1].parse::<i64>().is_ok_and(|code| code != 0))
    {
        State::Failed
    } else if matches!(
        v["status"].as_str(),
        Some("incomplete" | "cancelled" | "canceled" | "interrupted")
    ) {
        State::Interrupted
    } else {
        fallback
    }
}
fn file_uri(uri: &str) -> Option<String> {
    let raw = uri.strip_prefix("file://")?;
    let decoded = percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .ok()?;
    if !decoded.starts_with('/') || decoded.starts_with("//") || decoded.contains(['?', '#', '\0'])
    {
        return None;
    }
    #[cfg(windows)]
    let decoded = &decoded[1..];
    #[cfg(target_os = "linux")]
    let decoded: &str = &decoded;
    local_path(Path::new(decoded)).then(|| decoded.to_string())
}

impl Activity {
    pub fn new(cwd: &str, root: &Path, id: &str) -> Self {
        Self {
            roots: vec![
                PathBuf::from(cwd),
                root.join("workspace/sessions").join(id),
                root.join("tasks").join(id),
            ],
            ..Self::default()
        }
    }
    fn picture(&mut self, at: usize, step: Option<usize>, raw: &str, encoded: bool) {
        let local = file_uri(raw.trim());
        let raw = local.as_deref().unwrap_or_else(|| raw.trim());
        let mut name = "内嵌图片".to_string();
        let source = if encoded || raw.starts_with("data:image/") {
            let data = if raw.starts_with("data:") {
                raw.split_once(";base64,").map_or("", |(_, data)| data)
            } else {
                raw
            };
            if data.is_empty() {
                Source::Unavailable(BAD_IMAGE)
            } else if data.len() > IMAGE_BYTES.div_ceil(3) * 4
                || self.inline_bytes + data.len() > 48 * 1024 * 1024
            {
                Source::Unavailable(OVER_LIMIT)
            } else {
                self.inline_bytes += data.len();
                Source::Inline(Arc::from(data))
            }
        } else if raw.len() > 4096
            || raw.is_empty()
            || raw.starts_with("//")
            || raw.starts_with(r"\\")
            || raw.contains("://")
            || raw.chars().any(char::is_control)
        {
            name = "外部图片".into();
            Source::Unavailable(OUTSIDE)
        } else {
            let original = Path::new(raw);
            name = original
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("图片")
                .chars()
                .take(128)
                .collect();
            let path = if original.is_absolute() {
                original.to_owned()
            } else {
                self.roots[0].join(original)
            };
            self.roots
                .iter()
                .filter(|root| local_path(root) && root.parent().is_some() && local_path(&path))
                .find_map(|root| {
                    let mut parts = path.components();
                    for base in root.components() {
                        let part = parts.next()?;
                        if path_key(&part.as_os_str().to_string_lossy())
                            != path_key(&base.as_os_str().to_string_lossy())
                        {
                            return None;
                        }
                    }
                    let rel = parts.as_path();
                    image_path(&rel.to_string_lossy())
                        .then(|| Source::File(root.clone(), rel.to_owned()))
                })
                .unwrap_or(Source::Unavailable(OUTSIDE))
        };
        let group = self.groups.entry(at).or_default();
        if let Some(i) = step {
            group.steps[i].image.get_or_insert(group.images.len());
        }
        group.images.push(Picture { name, source, step });
    }
    fn block(&mut self, at: usize, step: Option<usize>, v: &Value) {
        if !matches!(
            v["type"].as_str(),
            Some("input_image" | "image" | "output_image" | "image_url")
        ) {
            return;
        }
        if let Some(data) = v["source"]["data"].as_str().or_else(|| v["data"].as_str()) {
            self.picture(at, step, data, true);
            return;
        }
        let path = [
            &v["image_path"],
            &v["path"],
            &v["file_path"],
            &v["image_url"],
            &v["image_url"]["url"],
            &v["source"]["url"],
            &v["url"],
        ]
        .into_iter()
        .find_map(Value::as_str)
        .unwrap_or_default();
        self.picture(at, step, path, false);
    }
    pub fn attachments(&mut self, at: usize, blocks: &[Value], texts: &[&str]) {
        for b in blocks {
            self.block(at, None, b);
        }
        for s in texts {
            if s.contains("![") {
                for cap in MARKDOWN.captures_iter(s) {
                    self.picture(at, None, cap[1].trim_matches(['<', '>']), false);
                }
            }
        }
    }
    fn bounded(&mut self, s: &str, user: &str) -> String {
        let n = TEXT_BYTES.min((48 * 1024 * 1024usize).saturating_sub(self.text_bytes));
        let mut end = n.min(s.len());
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        let mut safe = clean(&s[..end], user);
        self.text_bytes += safe.len();
        if end < s.len() {
            safe.push_str("\n[内容超出预览大小限制，余下部分已省略]");
        }
        safe
    }
    pub fn event(&mut self, at: usize, v: &Value, user: &str) {
        let is_result = match v["type"].as_str() {
            Some("function_call") => false,
            Some("function_call_result") => true,
            _ => return,
        };
        self.has_steps = true;
        let id = v["callId"].as_str().filter(|s| !s.is_empty());
        let paired = if is_result {
            id.and_then(|k| self.calls.remove(k))
        } else {
            None
        };
        let (at, i) = paired.unwrap_or_else(|| {
            let group = self.groups.entry(at).or_default();
            let i = group.steps.len();
            group.steps.push(Step {
                name: clean(v["name"].as_str().unwrap_or("工具调用"), user)
                    .chars()
                    .take(120)
                    .collect(),
                at: v["timestamp"].as_i64().unwrap_or_default(),
                state: state(v, "", State::Pending),
                detail: String::new(),
                image: None,
            });
            (at, i)
        });
        if !is_result {
            if let Some(id) = id {
                self.calls.insert(id.into(), (at, i));
            }
            let arg = &v["arguments"];
            let mut args: Value = arg
                .as_str()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_else(|| arg.clone());
            match v["name"].as_str() {
                Some("ViewImage" | "view_image" | "Read" | "screenshot_file_preview") => {
                    if let Some(path) = [&args["image_path"], &args["file_path"], &args["path"]]
                        .into_iter()
                        .find_map(Value::as_str)
                        && (image_path(path)
                            || path.starts_with("data:image/")
                            || matches!(v["name"].as_str(), Some("ViewImage" | "view_image")))
                    {
                        self.picture(at, Some(i), path, false);
                    }
                }
                Some("present_files") => {
                    for item in values(&args["files"]) {
                        if let Some(path) = item
                            .as_str()
                            .or_else(|| item["path"].as_str())
                            .filter(|s| image_path(s))
                        {
                            self.picture(at, Some(i), path, false);
                        }
                    }
                }
                _ => {}
            }
            let args = self.bounded(&formatted(&mut args), user);
            self.groups.get_mut(&at).unwrap().steps[i].detail = if args.is_empty() {
                "没有记录参数".into()
            } else {
                format!("参数\n{args}")
            };
        } else {
            let blocks = values(&v["output"]);
            for block in blocks {
                self.block(at, Some(i), block);
            }
            let text = blocks
                .iter()
                .filter_map(text_block)
                .collect::<Vec<_>>()
                .join("\n");
            let status = state(
                v,
                &text,
                if paired.is_none() {
                    State::Orphan
                } else {
                    State::Returned
                },
            );
            let output = if let Ok(mut obj @ (Value::Array(_) | Value::Object(_))) =
                serde_json::from_str(&text)
            {
                formatted(&mut obj)
            } else {
                text
            };
            let output = self.bounded(&output, user);
            let step = &mut self.groups.get_mut(&at).unwrap().steps[i];
            if step.state != State::Failed
                && (step.state != State::Interrupted || status == State::Failed)
            {
                step.state = status;
            }
            if paired.is_none() {
                step.detail.push_str("未找到对应调用");
            }
            step.detail.push_str("\n\n返回结果\n");
            step.detail.push_str(if output.trim().is_empty() {
                "没有文字结果"
            } else {
                &output
            });
        }
    }
    // Some generated images are only recorded in the optional per-task artifact index.
    // This file is never consulted for WBE, and broken indexes don't hide the messages.
    pub fn artifacts(&mut self, root: &Path, id: &str, messages: &[super::Message]) {
        let read = || -> Option<Value> {
            let path = checked(
                root,
                &Path::new("artifact-index").join(format!("{id}.json")),
            )
            .ok()?;
            if !path.is_file() {
                return None;
            }
            let mut buf = Vec::new();
            File::open(path)
                .ok()?
                .take(8 * 1024 * 1024 + 1)
                .read_to_end(&mut buf)
                .ok()?;
            if buf.len() > 8 * 1024 * 1024 {
                return None;
            }
            serde_json::from_slice(&buf).ok()
        };
        let Some(index) = read() else { return };
        let Some(items) = index["artifacts"].as_array() else {
            return;
        };
        let mut seen: HashSet<String> = self
            .groups
            .values()
            .flat_map(|g| &g.images)
            .filter_map(|p| match &p.source {
                Source::File(base, rel) => Some(path_key(&base.join(rel).to_string_lossy())),
                _ => None,
            })
            .collect();
        for entry in items {
            if entry["_meta"]["ownerConversationId"] != id {
                continue;
            }
            let Some(path) = entry["uri"].as_str().and_then(file_uri) else {
                continue;
            };
            if !image_path(&path) || !seen.insert(path_key(&path)) {
                continue;
            }
            let at = entry["createdAt"].as_i64().map_or(messages.len(), |stamp| {
                messages.partition_point(|msg| msg.at <= stamp)
            });
            self.picture(at, None, &path, false);
        }
    }
    pub fn finish(&mut self) {
        self.calls.clear();
        for group in self.groups.values_mut() {
            group.failed = group
                .steps
                .iter()
                .filter(|s| s.state == State::Failed)
                .count();
            group.unfinished = group
                .steps
                .iter()
                .filter(|s| matches!(s.state, State::Interrupted | State::Pending | State::Orphan))
                .count();
        }
    }
}
#[cfg(test)]
mod tests;
