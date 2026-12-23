// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
use super::*;
use crate::tests::sample_chat;
#[test]
fn fenced_code_handles_incomplete_nested_and_inline_markers() {
    for raw in [
        "```单行```\n正文",
        "```rust\n    未完成",
        "    ```\n    缩进\n    ```",
    ] {
        let mut html = String::new();
        message(&mut html, raw);
        assert!(html.contains(raw) && !html.contains("class=snippet"));
    }
    let mut html = String::new();
    message(
        &mut html,
        "开头\n````markdown\n```rs\n    fn main() {}\n```\n````\n~~~html\r\n</script>\r\n~~~\r\n结尾",
    );
    assert!(html.contains("<code>```rs\n    fn main() {}\n```\n</code>"));
    assert!(html.contains("<code>&lt;/script&gt;\r\n</code>"));
    assert_eq!(html.matches("class=snippet").count(), 2);
    assert!(html.contains("<span>结尾</span>"));
}
#[test]
fn documents_are_private_and_never_overwrite() -> Result<()> {
    let t = tempfile::tempdir()?;
    let mut c = sample_chat();
    c.completed = true;
    let mut d = c.clone();
    d.title = "进度 <标题> & 测试".into();
    d.messages.pop();
    d.completed = false;
    d.messages[1].text =
        "显示原始标记 <div>示例</div> & 文本\n```html\n<span>你好</span>\n```".into();
    let pair = [c, d];
    let dir = t.path();
    let file = dir.join("工作对话.html");
    let export_html = || export(Format::Html, &file, &pair);
    let r = export_html()?;
    assert_eq!(r.files.len(), 1);
    assert!(r.copies.is_empty());
    let page = fs::read_to_string(&file)?;
    assert_eq!(page.matches("<article ").count(), 2);
    assert_eq!(page.matches("<section class=").count(), 7);
    assert!(page.contains("&lt;span&gt;你好&lt;/span&gt;"));
    assert!(page.contains("&lt;标题&gt; &amp; 测试"));
    assert_eq!(page.matches("<script>").count(), 1);
    assert!(!page.contains("<script src="));
    assert!(!page.contains(&pair[0].cwd));
    assert!(!page.contains(&pair[0].group));
    assert!(export_html().is_err());
    assert_eq!(fs::read_to_string(&file)?, page);
    assert_eq!(
        Format::Doubao.path("工作对话.html"),
        Path::new("工作对话.txt")
    );
    assert_eq!(Format::Html.path("摘要.wbe"), Path::new("摘要.html"));
    assert_eq!(Format::Wbe.path("摘要.html"), Path::new("摘要.wbe"));
    let txt = dir.join("续聊.txt");
    let first = dir.join("续聊-001.txt");
    let second = dir.join("续聊-002.txt");
    fs::write(&second, b"keep")?;
    assert!(export(Format::Doubao, &txt, &pair).is_err());
    assert!(!first.exists());
    assert_eq!(fs::read(&second)?, b"keep");
    fs::remove_file(&second)?;
    let receipt = export(Format::Doubao, &txt, &pair)?;
    assert_eq!(receipt.copies.len(), 2);
    for (r, expected) in receipt.files.iter().zip(&receipt.copies) {
        assert_eq!(&fs::read_to_string(&r.path)?, expected);
        assert!(!expected.contains(&pair[0].cwd));
        assert!(expected.starts_with(DOUBAO_PROMPT));
    }
    assert!(receipt.copies[0].contains("let x = 42;"));
    assert!(receipt.copies[1].contains("颜色呢？"));
    assert!(!receipt.copies[1].contains("蓝色"));
    if let Some(base) = std::env::var_os("WBM_SAMPLE_DIR") {
        let base = Path::new(&base);
        fs::copy(&file, base.join("工作对话.html"))?;
        fs::copy(first, base.join("续聊.txt"))?;
    }
    Ok(())
}
