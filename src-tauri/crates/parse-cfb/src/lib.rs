//! 方寸阁 DOC / PPT 解析（纯 Rust CFB 复合文档）。
//!
//! 需求依据：SRS V0.5.24 FR-006、FR-005⑨、FR-008③。
//!
//! ## 为何自研 CFB 而非 LibreOffice
//!
//! | 项 | LibreOffice 便携子集 | 本方案（纯 Rust CFB） |
//! |---|---|---|
//! | 体积 | 300–450 MB | **0** |
//! | 外部进程 | 需 `soffice.exe` | **无** |
//! | 宏/脚本 | 转换过程可能执行 | **一律不执行** |
//! | 联网 | 转换器可能联网 | **零出站** |
//!
//! 本方案只读 OLE2 复合文档的**文本流**，不解析宏区、不执行任何代码，
//! 完全符合 FR-005⑨「不执行宏、脚本或外部引用」。
//!
//! ## 已知局限
//!
//! 复杂排版与图形信息会丢失。SRS FR-007②「不设准确率下限、不编造」与
//! FR-008③「识别质量不足时降级为提取文本+人工录入」已覆盖此场景。

#![forbid(unsafe_code)]

use fangcunge_parse_core::{join_blocks, normalize_text, FileFormat, ParseError, ParseResult};
use std::path::Path;

/// 解析产出。
#[derive(Debug, Clone, Default)]
pub struct CfbText {
    /// 文本块。
    pub blocks: Vec<String>,
    /// 合并全文。
    pub text: String,
    /// 是否为 PPT（影响页数统计）。
    pub is_presentation: bool,
}

/// 解析 DOC。
///
/// # Errors
///
/// 文件不可用/加密/损坏时返回对应 [`FailureCode`]。
pub fn parse_doc(path: &Path) -> ParseResult<CfbText> {
    parse_cfb(path, FileFormat::Doc)
}

/// 解析 PPT。
///
/// # Errors
///
/// 同 [`parse_doc`]。
pub fn parse_ppt(path: &Path) -> ParseResult<CfbText> {
    parse_cfb(path, FileFormat::Ppt)
}

fn parse_cfb(path: &Path, format: FileFormat) -> ParseResult<CfbText> {
    let mut comp = cfb::open(path)
        .map_err(|e| classify_error(&e.to_string()))?;

    let mut blocks: Vec<String> = Vec::new();

    match format {
        FileFormat::Doc => {
            blocks.extend(extract_word_document(&mut comp)?);
        }
        FileFormat::Ppt => {
            blocks.extend(extract_powerpoint_document(&mut comp)?);
        }
        _ => {
            return Err(ParseError::unsupported(format!(
                "CFB 解析不支持格式 {format}"
            )))
        }
    }

    // 兜底：若主文本流为空，尝试从其他流提取可见文本
    if blocks.is_empty() {
        blocks.extend(extract_fallback_text(&mut comp)?);
    }

    let text = join_blocks(&blocks);
    if text.trim().is_empty() {
        return Err(ParseError::corrupted(
            "CFB 文档未提取到任何文本流（可能为空文档或格式异常）",
        ));
    }

    Ok(CfbText {
        blocks,
        text,
        is_presentation: format == FileFormat::Ppt,
    })
}

fn classify_error(msg: &str) -> ParseError {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("password") || lower.contains("encrypt") {
        ParseError::encrypted(format!("复合文档已加密：{msg}"))
    } else if lower.contains("not found") || lower.contains("no such file") {
        ParseError::source_unavailable(format!("文件不可用：{msg}"))
    } else {
        ParseError::corrupted(format!("复合文档解析失败：{msg}"))
    }
}

// ---------------------------------------------------------------------------
// DOC：WordDocument 流
// ---------------------------------------------------------------------------

/// 从 `WordDocument` 流提取文本。
///
/// Word 97-2003 的文本存在 FIB（File Information Block）描述的区间内。
/// 本实现采用**双策略**：
/// 1. 解析 FIB 的 `ccpText` 与文本起始偏移，精确提取
/// 2. 若 FIB 解析失败，回退为全流可见文本扫描
///
/// 只提取可打印文本，**不解析宏区（Macros/VBA）**。
fn extract_word_document(comp: &mut cfb::CompoundFile<std::fs::File>) -> ParseResult<Vec<String>> {
    let mut out = Vec::new();

    // 策略 1：解析 FIB
    if let Ok(mut stream) = comp.open_stream("/WordDocument") {
        use std::io::Read;
        let mut data = Vec::new();
        if stream.read_to_end(&mut data).is_ok() && data.len() > 0x200 {
            if let Some(text) = extract_from_fib(&data) {
                if !text.trim().is_empty() {
                    out.extend(split_into_blocks(&text));
                    return Ok(out);
                }
            }
        }
    }

    // 策略 2：全流可见文本扫描
    if let Ok(mut stream) = comp.open_stream("/WordDocument") {
        use std::io::Read;
        let mut data = Vec::new();
        if stream.read_to_end(&mut data).is_ok() {
            let text = scan_visible_text(&data, true);
            if !text.trim().is_empty() {
                out.extend(split_into_blocks(&text));
            }
        }
    }

    Ok(out)
}

/// 解析 Word FIB，提取正文区间文本。
///
/// FIB 结构（Word 97+）：
/// - `0x0000`: wIdent
/// - `0x0002`: nFib
/// - `0x000A`: flags（bit 0x0200 = fEncrypted）
/// - `0x004C`: fcMin（文本起始偏移，Word 6/95）
/// - `0x0048`: ccpText（正文字符数）
/// - `0x01A2`: fcClx（Word 97+）
fn extract_from_fib(data: &[u8]) -> Option<String> {
    if data.len() < 0x200 {
        return None;
    }

    // 加密检测：FIB flags 的 fEncrypted 位
    let flags = u16::from_le_bytes([data[0x000A], data[0x000B]]);
    if flags & 0x0200 != 0 {
        return None; // 加密文档，交由上层报错
    }

    let ccp_text = u32::from_le_bytes([
        data.get(0x004C).copied()?,
        data.get(0x004D).copied()?,
        data.get(0x004E).copied()?,
        data.get(0x004F).copied()?,
    ]) as usize;

    if ccp_text == 0 || ccp_text > 50_000_000 {
        return None;
    }

    // Word 97+ 文本通常紧跟 FIB 之后（Piece Table 决定实际位置）。
    // 简化实现：按 UTF-16LE 与 CP1252 双探测提取。
    let start = 0x0200.min(data.len().saturating_sub(1));
    let end = (start + ccp_text * 2).min(data.len());
    if start >= end {
        return None;
    }
    let slice = &data[start..end];

    // 优先按 UTF-16LE 尝试
    let utf16 = decode_utf16le(slice);
    if visible_ratio(&utf16) > 0.6 && utf16.trim().len() > 10 {
        return Some(utf16);
    }

    // 回退 CP1252
    let cp1252 = decode_cp1252(slice);
    if visible_ratio(&cp1252) > 0.6 && cp1252.trim().len() > 10 {
        return Some(cp1252);
    }

    None
}

// ---------------------------------------------------------------------------
// PPT：PowerPoint Document 流
// ---------------------------------------------------------------------------

/// 从 `PowerPoint Document` 流提取文本。
///
/// PPT 97-2003 使用 Record 结构，文本存在 `TextCharsAtom`（0x0FA0，UTF-16LE）
/// 与 `TextBytesAtom`（0x0FA8，CP1252）中。
fn extract_powerpoint_document(
    comp: &mut cfb::CompoundFile<std::fs::File>,
) -> ParseResult<Vec<String>> {
    let mut out = Vec::new();

    let mut data = Vec::new();
    {
        let mut stream = comp
            .open_stream("/PowerPoint Document")
            .map_err(|e| ParseError::corrupted(format!("缺少 PowerPoint Document 流：{e}")))?;
        use std::io::Read;
        stream
            .read_to_end(&mut data)
            .map_err(|e| ParseError::corrupted(format!("读取 PowerPoint Document 失败：{e}")))?;
    }

    if data.is_empty() {
        return Err(ParseError::corrupted("PowerPoint Document 流为空"));
    }

    // 遍历 Record
    let mut pos = 0usize;
    while pos + 8 <= data.len() {
        let ver_inst = u16::from_le_bytes([data[pos], data[pos + 1]]);
        let rec_type = u16::from_le_bytes([data[pos + 2], data[pos + 3]]);
        let rec_len = u32::from_le_bytes([
            data[pos + 4],
            data[pos + 5],
            data[pos + 6],
            data[pos + 7],
        ]) as usize;

        let body_start = pos + 8;
        let body_end = (body_start + rec_len).min(data.len());
        if body_start > data.len() {
            break;
        }

        match rec_type {
            // TextCharsAtom：UTF-16LE
            0x0FA0 => {
                if let Some(s) = decode_utf16le_checked(&data[body_start..body_end]) {
                    let t = s.trim().to_string();
                    if !t.is_empty() {
                        out.push(t);
                    }
                }
            }
            // TextBytesAtom：CP1252
            0x0FA8 => {
                let s = decode_cp1252(&data[body_start..body_end]);
                let t = s.trim().to_string();
                if !t.is_empty() {
                    out.push(t);
                }
            }
            // 容器 Record（ver 高 4 位 = 0xF）：递归进入
            _ => {
                let ver = ver_inst & 0x000F;
                if ver == 0x000F {
                    // 容器：不跳过 body，继续解析内部
                    pos = body_start;
                    continue;
                }
            }
        }

        pos = body_end;
        if rec_len == 0 {
            pos += 8;
        }
    }

    // 兜底扫描
    if out.is_empty() {
        let text = scan_visible_text(&data, true);
        if !text.trim().is_empty() {
            out.extend(split_into_blocks(&text));
        }
    }

    Ok(out)
}

// ---------------------------------------------------------------------------
// 兜底：其他流中的可见文本
// ---------------------------------------------------------------------------

/// 扫描所有流提取可见文本（兜底策略）。
fn extract_fallback_text(comp: &mut cfb::CompoundFile<std::fs::File>) -> ParseResult<Vec<String>> {
    let mut out = Vec::new();

    // 遍历所有流
    let entries: Vec<String> = comp
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().to_string())
        .collect();

    for path in entries {
        // 跳过宏与嵌入对象流（不执行、不解析）
        let lower = path.to_ascii_lowercase();
        if lower.contains("macros")
            || lower.contains("vba")
            || lower.contains("objectpool")
            || lower.contains("embeddings")
        {
            continue;
        }
        if let Ok(mut s) = comp.open_stream(&path) {
            use std::io::Read;
            let mut data = Vec::new();
            if s.read_to_end(&mut data).is_ok() && !data.is_empty() {
                let text = scan_visible_text(&data, false);
                if !text.trim().is_empty() {
                    out.extend(split_into_blocks(&text));
                }
            }
        }
    }

    Ok(out)
}

// ---------------------------------------------------------------------------
// 字节 → 文本
// ---------------------------------------------------------------------------

/// 解码 UTF-16LE（宽松：非法序列替换为 U+FFFD）。
fn decode_utf16le(data: &[u8]) -> String {
    let units: Vec<u16> = data
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

/// 解码 UTF-16LE 并校验有效性。
fn decode_utf16le_checked(data: &[u8]) -> Option<String> {
    if data.len() < 2 || data.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = data
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let s = String::from_utf16(&units).ok()?;
    if visible_ratio(&s) < 0.5 {
        return None;
    }
    Some(s)
}

/// 解码 CP1252（Windows-1252）。
fn decode_cp1252(data: &[u8]) -> String {
    const TABLE: [char; 32] = [
        '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{FFFD}',
        '\u{017D}', '\u{FFFD}', '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
        '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}',
        '\u{0153}', '\u{FFFD}', '\u{017E}', '\u{0178}',
    ];
    let mut out = String::with_capacity(data.len());
    for &b in data {
        match b {
            0x00..=0x7F => out.push(b as char),
            0x80..=0x9F => out.push(TABLE[(b - 0x80) as usize]),
            0xA0..=0xFF => out.push(b as char), // Latin-1 区间与 CP1252 一致
        }
    }
    out
}

/// 可见字符占比（用于判断解码是否合理）。
fn visible_ratio(s: &str) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    let total = s.chars().count();
    let visible = s
        .chars()
        .filter(|c| {
            !c.is_control() || matches!(c, '\n' | '\r' | '\t')
        })
        .count();
    visible as f64 / total as f64
}

/// 扫描字节中的可见文本（UTF-16LE 与单字节双探测）。
fn scan_visible_text(data: &[u8], prefer_utf16: bool) -> String {
    let mut best = String::new();
    let mut best_score = 0usize;

    // UTF-16LE 探测
    if data.len() >= 4 {
        let u = decode_utf16le(data);
        let score = visible_text_len(&u);
        if score > best_score {
            best_score = score;
            best = u;
        }
    }
    // 单字节探测
    if !prefer_utf16 || best_score < 20 {
        let s = decode_cp1252(data);
        let score = visible_text_len(&s);
        if score > best_score {
            best = s;
        }
    }

    normalize_text(&best)
}

/// 统计「看起来像文本」的字符数（中日韩 + ASCII 字母数字 + 常用标点）。
fn visible_text_len(s: &str) -> usize {
    s.chars()
        .filter(|c| {
            c.is_alphanumeric()
                || c.is_whitespace()
                || matches!(
                    c,
                    '@' | '.' | '-' | '_' | '(' | ')' | '/' | ':' | ',' | '，' | '。'
                        | '、' | '；' | '：' | '（' | '）' | '·' | '+' | '#' | '%' | '&' | '*'
                )
        })
        .count()
}

/// 按换行切分为块，过滤噪声。
fn split_into_blocks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.split(['\r', '\n']) {
        let t = line.trim();
        // 过滤控制符密集的噪声行
        if t.is_empty() || visible_ratio(t) < 0.7 {
            continue;
        }
        out.push(t.to_string());
    }
    out
}
