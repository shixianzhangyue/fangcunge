//! 方寸阁 HTML 解析。
//!
//! 需求依据：SRS V0.5.24 FR-006②、FR-005⑨、FR-008⑤、EXT-07、AC-33。
//!
//! ## 硬约束
//!
//! | 约束 | 实现 |
//! |---|---|
//! | **禁止加载外部资源**（远程图片/字体/样式表/脚本/iframe） | 纯字节扫描，**不渲染** |
//! | **禁止执行脚本** | `<script>` 内容整体丢弃 |
//! | **零出站**（AC-33 抓包验证） | 本 crate **不依赖任何网络库** |
//! | 仅解析本地文件字节 | 不发起任何 DNS/HTTP 请求 |
//!
//! ## 相对路径资源
//!
//! 相对路径的 `<img src="a.png">` 指向本地文件，但为彻底消除外传与副作用
//! 风险，本实现**一律不加载任何图片资源**（无论远程或本地），仅提取文本。

#![forbid(unsafe_code)]

use encoding_rs::Encoding;
use fangcunge_parse_core::{join_blocks, ParseError, ParseResult};
use std::path::Path;

/// 解析产出。
#[derive(Debug, Clone, Default)]
pub struct HtmlText {
    /// 文本块。
    pub blocks: Vec<String>,
    /// 合并全文。
    pub text: String,
    /// 探测到的字符集。
    pub charset: String,
    /// 检测到但**未加载**的外部资源引用数（供诊断与 AC-33 验证）。
    pub external_refs_skipped: usize,
}

/// 需跳过的标签（内容整体丢弃）。
///
/// - `script` / `noscript`：脚本，**绝不执行、绝不保留**
/// - `style`：样式表，可能含 `@import` 外部引用
/// - `iframe` / `frame` / `object` / `embed` / `applet`：可执行/可加载外部内容
/// - `svg`：可能含 `<script>` 与外部引用
/// - `canvas` / `video` / `audio`：媒体资源
const SKIP_CONTENT_TAGS: &[&str] = &[
    "script", "noscript", "style", "iframe", "frame", "frameset", "object", "embed", "applet",
    "svg", "canvas", "video", "audio", "template",
];

/// 块级标签（作为文本块边界）。
const BLOCK_TAGS: &[&str] = &[
    "p", "div", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "section", "article", "header",
    "footer", "main", "aside", "nav", "blockquote", "pre", "table", "ul", "ol", "dl", "dd", "dt",
    "figure", "figcaption", "address", "hr",
];

/// 带外部引用的属性名。
const REF_ATTRS: &[&str] = &["src", "href", "data", "srcset", "poster", "action", "background"];

/// 解析 HTML 文件。
///
/// # Errors
///
/// 文件不可用返回 [`FailureCode::SourceUnavailable`]；无有效文本返回
/// [`FailureCode::Corrupted`]。
pub fn parse_html(path: &Path) -> ParseResult<HtmlText> {
    let bytes = std::fs::read(path)
        .map_err(|e| ParseError::source_unavailable(format!("无法读取 HTML 文件：{e}")))?;
    parse_html_bytes(&bytes)
}

/// 解析 HTML 字节。
///
/// # Errors
///
/// 无有效文本返回 [`FailureCode::Corrupted`]。
pub fn parse_html_bytes(bytes: &[u8]) -> ParseResult<HtmlText> {
    let (decoded, charset) = decode_html(bytes);

    let mut blocks: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut skip_depth = 0usize;
    let mut external_refs = 0usize;

    extract_text(
        &decoded,
        &mut blocks,
        &mut cur,
        &mut skip_depth,
        &mut external_refs,
    );

    let text = join_blocks(&blocks);
    if text.trim().is_empty() {
        return Err(ParseError::corrupted(
            "HTML 未提取到任何有效文本（可能为空页面或全为脚本/样式）",
        ));
    }

    Ok(HtmlText {
        blocks,
        text,
        charset: charset.to_string(),
        external_refs_skipped: external_refs,
    })
}

/// 扫描式文本提取（不渲染、不加载资源）。
///
/// 规则：
/// - 跳过标签内的内容整体丢弃（[`SKIP_CONTENT_TAGS`]）
/// - 块级标签作为文本块边界
/// - 统计但**不加载**外部引用（[`REF_ATTRS`]）
/// - HTML 实体解码
fn extract_text(
    html: &str,
    blocks: &mut Vec<String>,
    cur: &mut String,
    skip_depth: &mut usize,
    external_refs: &mut usize,
) {
    let bytes = html.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let c = bytes[i];

        if c != b'<' {
            // 文本节点：按 UTF-8 字符边界累积
            if *skip_depth == 0 {
                let ch_len = utf8_len(c);
                if i + ch_len <= bytes.len() {
                    if let Some(s) = html.get(i..i + ch_len) {
                        cur.push_str(s);
                    }
                }
                i += ch_len;
            } else {
                i += utf8_len(c);
            }
            continue;
        }

        // 遇到 '<'
        if let Some(tag) = peek_tag(html, i) {
            let name = tag_name(&tag);
            let closing = tag.starts_with('/');
            let self_closing = tag.ends_with('/');

            // 统计外部引用（仅计数，不加载）
            if !closing {
                *external_refs += count_refs(&tag);
            }

            if SKIP_CONTENT_TAGS.contains(&name.as_str()) {
                if closing {
                    *skip_depth = skip_depth.saturating_sub(1);
                } else if !self_closing {
                    *skip_depth += 1;
                }
            } else if BLOCK_TAGS.contains(&name.as_str()) && *skip_depth == 0 {
                flush_block(blocks, cur);
            }

            // 跳过整个标签
            i += tag.len() + 2; // '<' + tag + '>'
        } else {
            // 孤立的 '<'，按文本处理
            if *skip_depth == 0 {
                cur.push('<');
            }
            i += 1;
        }
    }

    flush_block(blocks, cur);
}

/// 统计标签中的外部引用属性数。
fn count_refs(tag: &str) -> usize {
    let lower = tag.to_ascii_lowercase();
    REF_ATTRS
        .iter()
        .filter(|a| lower.contains(&format!("{a}=")))
        .count()
}

fn flush_block(blocks: &mut Vec<String>, cur: &mut String) {
    let t = decode_entities(cur.trim());
    let t = t.trim().to_string();
    if !t.is_empty() {
        blocks.push(t);
    }
    cur.clear();
}

/// UTF-8 首字节 → 字符长度。
fn utf8_len(b: u8) -> usize {
    if b < 0x80 {
        1
    } else if b >> 5 == 0b110 {
        2
    } else if b >> 4 == 0b1110 {
        3
    } else if b >> 3 == 0b11110 {
        4
    } else {
        1
    }
}

/// 预读 `<` 后的标签内容（到 `>` 为止）。
fn peek_tag(html: &str, at: usize) -> Option<String> {
    let rest = html.get(at + 1..)?;
    let end = rest.find('>')?;
    let tag = &rest[..end];
    // 注释、DOCTYPE、CDATA 特殊处理
    if tag.starts_with('!') || tag.starts_with('?') {
        return Some(tag.to_string());
    }
    if tag.len() > 4096 {
        return None;
    }
    Some(tag.to_string())
}

/// 提取标签名（去 `/`、去属性、小写）。
fn tag_name(tag: &str) -> String {
    let t = tag.trim_start_matches('/').trim_start();
    let name: String = t
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    name.to_ascii_lowercase()
}

/// 解码 HTML 实体。
fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        if let Some(semi) = after.find(';') {
            if semi <= 10 {
                if let Some(decoded) = decode_one_entity(&after[1..semi]) {
                    out.push_str(&decoded);
                    rest = &after[semi + 1..];
                    continue;
                }
            }
        }
        out.push('&');
        rest = &after[1..];
    }
    out.push_str(rest);
    out
}

fn decode_one_entity(e: &str) -> Option<String> {
    match e {
        "amp" => Some("&".into()),
        "lt" => Some("<".into()),
        "gt" => Some(">".into()),
        "quot" => Some("\"".into()),
        "apos" | "#39" => Some("'".into()),
        "nbsp" | "ensp" | "emsp" | "thinsp" => Some(" ".into()),
        "mdash" => Some("—".into()),
        "ndash" => Some("–".into()),
        "hellip" => Some("…".into()),
        "middot" => Some("·".into()),
        "copy" => Some("©".into()),
        "reg" => Some("®".into()),
        "trade" => Some("™".into()),
        "bull" => Some("•".into()),
        "times" => Some("×".into()),
        _ => {
            if let Some(num) = e.strip_prefix("#x").or_else(|| e.strip_prefix("#X")) {
                u32::from_str_radix(num, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string())
            } else {
                e.strip_prefix('#')
                    .and_then(|n| n.parse::<u32>().ok())
                    .and_then(char::from_u32)
                    .map(|c| c.to_string())
            }
        }
    }
}

/// 探测并解码 HTML 字节。
///
/// 顺序：BOM → `<meta charset>` → UTF-8 → GB18030 回退。
fn decode_html(bytes: &[u8]) -> (String, &'static str) {
    // BOM
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let (s, _, _) = encoding_rs::UTF_8.decode(&bytes[3..]);
        return (s.into_owned(), "utf-8");
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (s, _, _) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
        return (s.into_owned(), "utf-16le");
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (s, _, _) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
        return (s.into_owned(), "utf-16be");
    }

    // meta charset（只看前 2KB）
    let head_len = bytes.len().min(2048);
    if let Ok(head) = std::str::from_utf8(&bytes[..head_len]) {
        if let Some(cs) = find_meta_charset(head) {
            if let Some(enc) = Encoding::for_label(cs.as_bytes()) {
                let (s, _, _) = enc.decode(bytes);
                return (s.into_owned(), enc.name());
            }
        }
    }

    // UTF-8 试探
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.to_string(), "utf-8");
    }

    // GB18030 回退（中文简历常见）
    let (s, _, _) = encoding_rs::GB18030.decode(bytes);
    (s.into_owned(), "gb18030")
}

fn find_meta_charset(head: &str) -> Option<String> {
    let lower = head.to_ascii_lowercase();
    let pos = lower.find("charset")?;
    let rest = head[pos + 7..].trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();

    let value = if let Some(s) = rest.strip_prefix('"') {
        s.split('"').next()?
    } else if let Some(s) = rest.strip_prefix('\'') {
        s.split('\'').next()?
    } else {
        rest.split(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .next()?
    };
    let v = value.trim();
    if v.is_empty() {
        None
    } else {
        Some(v.to_string())
    }
}
