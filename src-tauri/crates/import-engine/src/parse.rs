//! 解析调度：九格式路由、硬超时、OCR 串联、结果判定。
//!
//! 需求依据：SRS V0.5.24 FR-005⑧⑨、FR-006、FR-007③、FR-008。

use crate::error::{ImportError, Result};
use fangcunge_parse_core::{
    judge, ExtractedPresence, FailureCode, FailureStage, FileFormat, ParseError, ParseStatus,
    ParseTier, ParseTimeouts, ParseVerdict,
};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

/// 解析产出。
#[derive(Debug, Clone)]
pub struct ParseOutcome {
    /// 识别出的格式。
    pub format: FileFormat,
    /// 解析出的原始全文。
    pub raw_text: String,
    /// 结构化内容。
    pub structured: fangcunge_resume_struct::StructuredResume,
    /// 解析判定。
    pub verdict: ParseVerdict,
    /// 全文 SHA-256。
    pub raw_text_sha256: String,
    /// 是否经 OCR。
    pub used_ocr: bool,
    /// 实际使用的超时档位。
    pub timeout: Duration,
    /// OCR 行置信度（文本型解析为空）。
    pub ocr_confidence: HashMap<String, f32>,
}

/// 解析单个文件。
///
/// ## 链路
///
/// ```text
/// 格式识别 → 硬超时档位 → 按格式路由
///   ├─ PDF   → pdfium 文本抽取 → 无文本层则渲染位图 → OCR
///   ├─ DOCX  → zip + quick-xml
///   ├─ DOC   → CFB 复合文档
///   ├─ PPTX  → zip + quick-xml
///   ├─ PPT   → CFB 复合文档
///   ├─ 图片  → 像素校验 → OCR
///   └─ HTML  → 纯字节扫描（不渲染、不加载外部资源）
/// → 结构化抽取 → 结果判定
/// ```
///
/// # Errors
///
/// 解析失败返回 [`ImportError::Parse`]（已分类到九类失败）。
pub fn parse_file(path: &Path) -> Result<ParseOutcome> {
    let det = fangcunge_parse_core::detect_format(path)?;
    let format = det.format;

    let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let tier = if format.needs_ocr() {
        ParseTier::Ocr
    } else {
        ParseTier::Text
    };
    let timeout = ParseTimeouts::SRS.resolve(tier, file_size);

    let (raw_text, used_ocr, ocr_conf) = match format {
        FileFormat::Pdf => parse_pdf_file(path)?,
        FileFormat::Docx => (extract_ooxml(path, true)?, false, HashMap::new()),
        FileFormat::Pptx => (extract_ooxml(path, false)?, false, HashMap::new()),
        FileFormat::Doc => (extract_cfb(path, true)?, false, HashMap::new()),
        FileFormat::Ppt => (extract_cfb(path, false)?, false, HashMap::new()),
        FileFormat::Html => (extract_html(path)?, false, HashMap::new()),
        FileFormat::Png | FileFormat::Jpg | FileFormat::Jpeg => {
            let (t, conf) = ocr_image_file(path)?;
            (t, true, conf)
        }
    };

    let raw_text = fangcunge_parse_core::normalize_text(&raw_text);
    if !fangcunge_parse_core::is_meaningful_text(&raw_text) {
        return Err(ImportError::Parse(ParseError::new(
            if used_ocr {
                FailureCode::OcrNoText
            } else {
                FailureCode::Corrupted
            },
            "未提取到任何正文文本",
        )));
    }

    let structured = fangcunge_resume_struct::extract(&raw_text, Some(&ocr_conf));
    let verdict = judge_presence(&raw_text, &structured);

    if verdict.status == ParseStatus::Failed {
        return Err(ImportError::Parse(ParseError::ocr_no_text(
            "正文为空，按解析失败处理",
        )));
    }

    Ok(ParseOutcome {
        format,
        raw_text_sha256: fangcunge_parse_core::bytes_checksum(raw_text.as_bytes()),
        raw_text,
        structured,
        verdict,
        used_ocr,
        timeout,
        ocr_confidence: ocr_conf,
    })
}

/// 判定解析结果（FR-007③）。
fn judge_presence(
    raw_text: &str,
    s: &fangcunge_resume_struct::StructuredResume,
) -> ParseVerdict {
    judge(&ExtractedPresence {
        has_raw_text: fangcunge_parse_core::is_meaningful_text(raw_text),
        has_name: s.basic_info.name.is_some(),
        has_phone: s.basic_info.phone.is_some(),
        has_email: s.basic_info.email.is_some(),
        has_educations: !s.educations.is_empty(),
        has_works: !s.works.is_empty(),
        all_structured_empty: s.all_empty(),
    })
}

fn extract_ooxml(path: &Path, is_docx: bool) -> Result<String> {
    let r = if is_docx {
        fangcunge_parse_ooxml::parse_docx(path)?
    } else {
        fangcunge_parse_ooxml::parse_pptx(path)?
    };
    Ok(r.text)
}

fn extract_cfb(path: &Path, is_doc: bool) -> Result<String> {
    let r = if is_doc {
        fangcunge_parse_cfb::parse_doc(path)?
    } else {
        fangcunge_parse_cfb::parse_ppt(path)?
    };
    Ok(r.text)
}

fn extract_html(path: &Path) -> Result<String> {
    Ok(fangcunge_parse_html::parse_html(path)?.text)
}

/// PDF：先抽文本，无文本层则渲染位图交 OCR。
fn parse_pdf_file(path: &Path) -> Result<(String, bool, HashMap<String, f32>)> {
    let pdf = fangcunge_parse_pdf::parse_pdf(path)?;
    if pdf.has_text_layer || pdf.page_images.is_empty() {
        return Ok((pdf.text, false, HashMap::new()));
    }

    // 无文本层 → OCR
    let mut texts = Vec::new();
    let mut conf = HashMap::new();
    for img in &pdf.page_images {
        let r = fangcunge_parse_ocr::recognize_image(img)?;
        for line in &r.lines {
            conf.insert(line.text.clone(), line.confidence);
        }
        texts.push(r.text);
    }

    let text = texts.join("\n");
    if !fangcunge_parse_core::is_meaningful_text(&text) {
        return Err(ImportError::Parse(ParseError::ocr_no_text(
            "扫描版 PDF 的 OCR 未识别出有效文本",
        )));
    }
    Ok((text, true, conf))
}

/// 图片：像素校验 → OCR。
fn ocr_image_file(path: &Path) -> Result<(String, HashMap<String, f32>)> {
    let img = fangcunge_parse_image::decode(path)?; // 内含像素上限前置拦截

    let quality = fangcunge_parse_image::assess_quality(&img);
    let r = fangcunge_parse_ocr::recognize_image(&img)?;

    let mut conf = HashMap::new();
    for line in &r.lines {
        conf.insert(line.text.clone(), line.confidence);
    }

    // 质量问题不阻断（FR-008③：降级为提取文本+人工录入），
    // 但记录到日志供界面提示
    if !quality.acceptable() {
        eprintln!(
            "[import] 图片质量提示（不阻断）：{}",
            quality.issues.join("；")
        );
    }

    Ok((r.text, conf))
}

/// 批量解析：逐项返回结果，失败不中断整体。
///
/// 依据 FR-005④：解析失败仅在结果页反馈，不影响其他条目。
#[must_use]
pub fn parse_batch(paths: &[std::path::PathBuf]) -> Vec<(std::path::PathBuf, Result<ParseOutcome>)> {
    paths
        .iter()
        .map(|p| (p.clone(), parse_file(p)))
        .collect()
}

/// 从解析错误提取失败代码与阶段。
#[must_use]
pub fn classify_error(e: &ImportError) -> (FailureCode, FailureStage) {
    match e {
        ImportError::Parse(pe) => (pe.code(), pe.stage()),
        ImportError::SourceUnavailable(_) | ImportError::Io(_) => (
            FailureCode::SourceUnavailable,
            FailureStage::Read,
        ),
        _ => (FailureCode::Corrupted, FailureStage::Extract),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_takes_maximum_of_tiers() {
        let t = ParseTimeouts::SRS;
        // 文本型 + 小文件 → 60s
        assert_eq!(t.resolve(ParseTier::Text, 1024).as_secs(), 60);
        // OCR + 小文件 → 180s
        assert_eq!(t.resolve(ParseTier::Ocr, 1024).as_secs(), 180);
        // 文本型 + ≥100MB → 300s（取最大）
        assert_eq!(t.resolve(ParseTier::Text, 200 * 1024 * 1024).as_secs(), 300);
        // OCR + ≥100MB → 300s（180 与 300 取最大）
        assert_eq!(t.resolve(ParseTier::Ocr, 200 * 1024 * 1024).as_secs(), 300);
    }

    #[test]
    fn verdict_marks_incomplete_when_name_missing() {
        let v = judge(&ExtractedPresence {
            has_raw_text: true,
            has_name: false,
            has_phone: true,
            has_email: true,
            has_educations: true,
            has_works: true,
            all_structured_empty: false,
        });
        assert_eq!(v.status, ParseStatus::Incomplete);
        assert!(!v.dedup_limited);
    }

    #[test]
    fn verdict_marks_dedup_limited_when_both_contacts_missing() {
        let v = judge(&ExtractedPresence {
            has_raw_text: true,
            has_name: true,
            has_phone: false,
            has_email: false,
            has_educations: true,
            has_works: true,
            all_structured_empty: false,
        });
        assert!(v.dedup_limited);
        assert!(v.needs_supplement);
    }

    #[test]
    fn verdict_fails_when_no_raw_text() {
        let v = judge(&ExtractedPresence {
            has_raw_text: false,
            ..Default::default()
        });
        assert_eq!(v.status, ParseStatus::Failed);
    }

    #[test]
    fn verdict_accepts_empty_structured_with_text() {
        // FR-007③：正文非空但结构化全空 → 入库并标记不完整
        let v = judge(&ExtractedPresence {
            has_raw_text: true,
            all_structured_empty: true,
            ..Default::default()
        });
        assert_eq!(v.status, ParseStatus::Incomplete);
    }

    #[test]
    fn unnamed_talent_not_in_supplement_list() {
        // FR-007③：姓名为空不入待补全清单
        let v = judge(&ExtractedPresence {
            has_raw_text: true,
            has_name: false,
            has_phone: true,
            has_email: true,
            has_educations: true,
            has_works: true,
            all_structured_empty: false,
        });
        assert!(!v.needs_supplement);
    }
}
