//! 方寸阁 DOCX / PPTX 解析。
//!
//! 需求依据：SRS V0.5.24 FR-006、FR-005⑨。
//!
//! 约束：
//! - **不执行宏、脚本或外部引用**（FR-005⑨）：只读 OOXML 的 XML 文本节点
//! - 解压总量 ≤1GB、嵌套 ≤3 层（[`SafetyLimits`]）
//! - 全程不联网

#![forbid(unsafe_code)]

use fangcunge_parse_core::{
    join_blocks, FileFormat, ParseError, ParseResult, SafetyLimits,
};
use std::io::Read;
use std::path::Path;

/// 解析产出。
#[derive(Debug, Clone, Default)]
pub struct OoxmlText {
    /// 提取的文本块（保持阅读顺序）。
    pub blocks: Vec<String>,
    /// 合并后的全文。
    pub text: String,
    /// 页/幻灯片数量。
    pub page_count: usize,
}

/// 解析 DOCX。
///
/// # Errors
///
/// 加密/损坏/解压超限/嵌套超限时返回对应 [`FailureCode`]。
pub fn parse_docx(path: &Path) -> ParseResult<OoxmlText> {
    parse_container(path, FileFormat::Docx)
}

/// 解析 PPTX。
///
/// # Errors
///
/// 同 [`parse_docx`]。
pub fn parse_pptx(path: &Path) -> ParseResult<OoxmlText> {
    parse_container(path, FileFormat::Pptx)
}

/// 解析 OOXML 容器。
fn parse_container(path: &Path, format: FileFormat) -> ParseResult<OoxmlText> {
    let limits = SafetyLimits::SRS;
    let file = std::fs::File::open(path)
        .map_err(|e| ParseError::source_unavailable(format!("无法打开文件：{e}")))?;

    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| classify_zip_error(&e.to_string()))?;

    // 加密检测：OOXML 加密时会出现 EncryptedPackage
    if archive.by_name("EncryptedPackage").is_ok() {
        return Err(ParseError::encrypted("OOXML 文档已加密"));
    }

    // 收集目标 entry
    let names: Vec<String> = archive.file_names().map(str::to_string).collect();

    // 嵌套层级前置校验：扫描**全部** entry（不只正文部件）。
    // 内嵌压缩包可能藏在任何位置，只检查正文部件会漏判。
    for name in &names {
        limits.check_nesting(count_nesting(name))?;
    }

    let targets: Vec<String> = match format {
        FileFormat::Docx => collect_docx_targets(&names),
        FileFormat::Pptx => collect_pptx_targets(&names),
        _ => Vec::new(),
    };

    if targets.is_empty() {
        return Err(ParseError::corrupted(format!(
            "未找到 {format} 的正文部件，文件结构异常"
        )));
    }

    let mut blocks: Vec<String> = Vec::new();
    let mut total_decompressed: u64 = 0;

    for name in &targets {
        let mut entry = archive
            .by_name(name)
            .map_err(|e| ParseError::corrupted(format!("读取部件 {name} 失败：{e}")))?;

        // 嵌套已在上方对全部 entry 统一校验；此处只累计解压体积
        let declared = entry.size();
        limits.check_decompressed(total_decompressed.saturating_add(declared))?;

        let mut xml = String::new();
        entry
            .read_to_string(&mut xml)
            .map_err(|e| ParseError::corrupted(format!("解析部件 {name} 失败：{e}")))?;

        total_decompressed = total_decompressed.saturating_add(xml.len() as u64);
        limits.check_decompressed(total_decompressed)?;

        let extracted = match format {
            FileFormat::Docx => extract_wordml(&xml),
            FileFormat::Pptx => extract_pptml(&xml),
            _ => Vec::new(),
        };
        blocks.extend(extracted);
    }

    let page_count = match format {
        FileFormat::Pptx => targets.len(),
        _ => 1,
    };

    Ok(OoxmlText {
        text: join_blocks(&blocks),
        blocks,
        page_count,
    })
}

/// 收集 DOCX 正文部件（按阅读顺序）。
fn collect_docx_targets(names: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    // 主文档
    if names.iter().any(|n| n == "word/document.xml") {
        out.push("word/document.xml".to_string());
    }
    // 页眉页脚按序补充
    let mut extras: Vec<&String> = names
        .iter()
        .filter(|n| {
            n.starts_with("word/header")
                || n.starts_with("word/footer")
                || n.starts_with("word/footnotes")
                || n.starts_with("word/endnotes")
        })
        .collect();
    extras.sort();
    for e in extras {
        out.push(e.clone());
    }
    out
}

/// 收集 PPTX 幻灯片部件（按编号排序）。
fn collect_pptx_targets(names: &[String]) -> Vec<String> {
    let mut slides: Vec<&String> = names
        .iter()
        .filter(|n| {
            n.starts_with("ppt/slides/slide")
                && n.ends_with(".xml")
                && !n.contains("_rels")
        })
        .collect();
    slides.sort_by_key(|n| slide_number(n));
    slides.into_iter().cloned().collect()
}

fn slide_number(name: &str) -> u32 {
    name.strip_prefix("ppt/slides/slide")
        .and_then(|s| s.strip_suffix(".xml"))
        .and_then(|s| s.parse().ok())
        .unwrap_or(u32::MAX)
}

/// 统计 entry 名中的嵌套层级（防止 zip 套 zip）。
fn count_nesting(name: &str) -> u32 {
    name.matches(".zip").count() as u32
}

/// 分类 zip 错误。
fn classify_zip_error(msg: &str) -> ParseError {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("encrypted") || lower.contains("password") {
        ParseError::encrypted(format!("OOXML 文档已加密：{msg}"))
    } else if lower.contains("invalid") || lower.contains("corrupt") || lower.contains("signature")
    {
        ParseError::corrupted(format!("OOXML 容器损坏：{msg}"))
    } else {
        ParseError::corrupted(format!("OOXML 容器解析失败：{msg}"))
    }
}

// ---------------------------------------------------------------------------
// WordprocessingML 文本抽取
// ---------------------------------------------------------------------------

/// 从 WordprocessingML 抽取文本块。
///
/// 规则：
/// - `<w:p>` 为段落边界
/// - `<w:t>` 为文本节点
/// - `<w:tab/>` → 制表符，`<w:br/>` → 换行
/// - **忽略** `<w:instrText>`（域代码，可能触发外部引用）
/// - **忽略** `<w:object>` / `<w:pict>`（嵌入对象，不执行）
fn extract_wordml(xml: &str) -> Vec<String> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut blocks = Vec::new();
    let mut cur = String::new();
    let mut in_text = false;
    let mut skip_depth = 0u32; // 跳过 instrText / object 内部

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.name();
                let local = local_name(name.as_ref());
                match local {
                    "t" => in_text = true,
                    "instrText" | "object" | "pict" | "embed" => skip_depth += 1,
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                let local = local_name(name.as_ref());
                match local {
                    "t" => in_text = false,
                    "instrText" | "object" | "pict" | "embed" => {
                        skip_depth = skip_depth.saturating_sub(1);
                    }
                    "p" => {
                        let t = cur.trim().to_string();
                        if !t.is_empty() {
                            blocks.push(t);
                        }
                        cur.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let name = e.name();
                match local_name(name.as_ref()) {
                    "tab" => cur.push('\t'),
                    "br" | "cr" => cur.push('\n'),
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if in_text && skip_depth == 0 {
                    if let Ok(s) = t.unescape() {
                        cur.push_str(&s);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    // 收尾：未闭合段落
    let t = cur.trim().to_string();
    if !t.is_empty() {
        blocks.push(t);
    }
    blocks
}

// ---------------------------------------------------------------------------
// PresentationML 文本抽取
// ---------------------------------------------------------------------------

/// 从 PresentationML 抽取文本块。
///
/// 规则：
/// - `<a:t>` 为文本节点
/// - `<p:sp>`（形状）为块边界
/// - **忽略** `<p:oleObj>` / `<p:pic>`（嵌入对象与图片，不执行）
fn extract_pptml(xml: &str) -> Vec<String> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut blocks = Vec::new();
    let mut cur = String::new();
    let mut in_text = false;
    let mut skip_depth = 0u32;

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.name();
                let local = local_name(name.as_ref());
                match local {
                    "t" => in_text = true,
                    "oleObj" | "pic" | "graphicFrame" => skip_depth += 1,
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                let local = local_name(name.as_ref());
                match local {
                    "t" => in_text = false,
                    "oleObj" | "pic" | "graphicFrame" => {
                        skip_depth = skip_depth.saturating_sub(1);
                    }
                    "p" => {
                        let t = cur.trim().to_string();
                        if !t.is_empty() {
                            blocks.push(t);
                        }
                        cur.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if in_text && skip_depth == 0 {
                    if let Ok(s) = t.unescape() {
                        cur.push_str(&s);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let t = cur.trim().to_string();
    if !t.is_empty() {
        blocks.push(t);
    }
    blocks
}

/// 取本地名（去命名空间前缀）。
fn local_name(raw: &[u8]) -> &str {
    let s = std::str::from_utf8(raw).unwrap_or("");
    match s.rsplit_once(':') {
        Some((_, local)) => local,
        None => s,
    }
}
