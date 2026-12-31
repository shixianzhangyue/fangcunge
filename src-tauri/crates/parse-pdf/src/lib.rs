//! 方寸阁 PDF 解析。
//!
//! 需求依据：SRS V0.5.24 FR-006②、FR-005⑨、FR-008、AC-01、AC-02、AC-33。
//!
//! ## 链路
//!
//! ```text
//! PDF → pdfium 文本抽取
//!        ├─ 有文本层 → 直接出文本
//!        └─ 无文本层 → 渲染位图 → 交 OCR（由调用方串联）
//! ```
//!
//! ## 硬约束
//!
//! | 约束 | 实现 |
//! |---|---|
//! | 全本地、不联网 | pdfium 二进制随包内置（`vendor/pdfium/pdfium.dll`） |
//! | 不执行脚本/外部引用 | pdfium 只读渲染，**不触发 PDF 内嵌 JS 动作** |
//! | 加密 → 九类失败之「加密」 | 密码错误/需密码时分类 |
//! | 损坏 → 九类失败之「损坏」 | pdfium 内部错误分类 |

#![forbid(unsafe_code)]

use fangcunge_parse_core::{join_blocks, normalize_text, ParseError, ParseResult};
use pdfium_render::prelude::*;
use std::path::{Path, PathBuf};

/// 解析产出。
#[derive(Debug, Clone, Default)]
pub struct PdfText {
    /// 文本块（每页一块）。
    pub blocks: Vec<String>,
    /// 合并全文。
    pub text: String,
    /// 页数。
    pub page_count: usize,
    /// 是否含文本层（false 表示需走 OCR）。
    pub has_text_layer: bool,
    /// 渲染出的位图（仅在无文本层时生成，供 OCR 使用）。
    pub page_images: Vec<image::DynamicImage>,
}

/// PDF 解析配置。
#[derive(Debug, Clone)]
pub struct PdfConfig {
    /// pdfium.dll 所在目录。
    pub library_dir: PathBuf,
    /// 渲染最大宽度（像素），防止位图过大。
    pub max_render_width: u32,
    /// 单文档最大页数（防止超大 PDF 耗尽内存）。
    pub max_pages: usize,
    /// 渲染页数上限（无文本层时只渲染前 N 页）。
    pub max_render_pages: usize,
    /// 判定「有文本层」的最小字符数。
    pub text_layer_min_chars: usize,
}

impl Default for PdfConfig {
    fn default() -> Self {
        Self {
            library_dir: default_library_dir(),
            max_render_width: 2480,
            max_pages: 2000,
            max_render_pages: 50,
            text_layer_min_chars: 20,
        }
    }
}

/// 默认 pdfium 库目录。
///
/// 顺序：环境变量 → exe 同级 `vendor/pdfium` → exe 上级 `vendor/pdfium`。
#[must_use]
pub fn default_library_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("FANGCUNGE_VENDOR_DIR") {
        return PathBuf::from(dir).join("pdfium");
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let same = dir.join("vendor").join("pdfium");
            if same.exists() {
                return same;
            }
            let up = dir.join("..").join("vendor").join("pdfium");
            if up.exists() {
                return up;
            }
        }
    }
    PathBuf::from("vendor").join("pdfium")
}

/// 绑定 pdfium 库。
fn bind(config: &PdfConfig) -> ParseResult<Pdfium> {
    let lib_path = Pdfium::pdfium_platform_library_name_at_path(&config.library_dir);
    if !lib_path.exists() {
        return Err(ParseError::Internal(format!(
            "pdfium 库缺失：{}（解析组件未安装，见 vendor/VENDOR.md）",
            lib_path.display()
        )));
    }
    let bindings = Pdfium::bind_to_library(&lib_path)
        .map_err(|e| ParseError::Internal(format!("pdfium 库加载失败：{e}")))?;
    Ok(Pdfium::new(bindings))
}

/// 解析 PDF。
///
/// 无文本层时渲染位图到 `page_images`，由调用方交 OCR。
///
/// # Errors
///
/// 加密/损坏/源文件不可用时返回对应 [`FailureCode`]。
pub fn parse_pdf(path: &Path) -> ParseResult<PdfText> {
    parse_pdf_with(path, &PdfConfig::default())
}

/// 按配置解析 PDF。
///
/// # Errors
///
/// 同 [`parse_pdf`]。
pub fn parse_pdf_with(path: &Path, config: &PdfConfig) -> ParseResult<PdfText> {
    if !path.exists() {
        return Err(ParseError::source_unavailable(format!(
            "文件不存在：{}",
            path.display()
        )));
    }

    let pdfium = bind(config)?;
    let doc = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|e| classify_pdfium_error(&e))?;

    let pages = doc.pages();
    let total = pages.len() as usize;
    if total == 0 {
        return Err(ParseError::corrupted("PDF 无任何页面"));
    }
    let page_limit = total.min(config.max_pages);

    let mut blocks: Vec<String> = Vec::new();
    let mut page_images: Vec<image::DynamicImage> = Vec::new();
    let mut text_chars = 0usize;

    for i in 0..page_limit {
        let page = pages
            .get(i as u16)
            .map_err(|e| ParseError::corrupted(format!("读取第 {} 页失败：{e}", i + 1)))?;

        let page_text = page.text().map(|t| t.all()).unwrap_or_default();
        let trimmed = page_text.trim();
        text_chars += trimmed.chars().count();

        if !trimmed.is_empty() {
            blocks.push(normalize_text(trimmed));
        }
    }

    let has_text_layer = text_chars >= config.text_layer_min_chars;

    // 无文本层 → 渲染位图供 OCR
    if !has_text_layer {
        let render_limit = page_limit.min(config.max_render_pages);
        for i in 0..render_limit {
            let page = pages
                .get(i as u16)
                .map_err(|e| ParseError::corrupted(format!("读取第 {} 页失败：{e}", i + 1)))?;

            // pdfium-render 的 Pixels 为 i32；上限已在配置中约束，转换安全
            let target = i32::try_from(config.max_render_width).unwrap_or(i32::MAX);
            let render_config = PdfRenderConfig::new()
                .set_target_width(target)
                .set_maximum_width(target);

            let bitmap = page
                .render_with_config(&render_config)
                .map_err(|e| ParseError::corrupted(format!("渲染第 {} 页失败：{e}", i + 1)))?;

            page_images.push(bitmap.as_image());
        }
    }

    Ok(PdfText {
        text: join_blocks(&blocks),
        blocks,
        page_count: total,
        has_text_layer,
        page_images,
    })
}

/// 分类 pdfium 错误到九类失败。
fn classify_pdfium_error(e: &PdfiumError) -> ParseError {
    let msg = format!("{e}");

    // PdfiumInternalError 以 Debug 形式内嵌在 Display 中
    if msg.contains("PasswordError") {
        return ParseError::encrypted("PDF 已加密，需要密码");
    }
    if msg.contains("FileError") {
        return ParseError::source_unavailable(format!("PDF 文件不可读：{msg}"));
    }
    if msg.contains("FormatError") {
        return ParseError::corrupted(format!("PDF 格式损坏：{msg}"));
    }
    if msg.contains("LoadLibraryError") {
        return ParseError::Internal(format!("pdfium 库加载失败：{msg}"));
    }
    if msg.contains("IoError") {
        return ParseError::source_unavailable(format!("PDF 读取失败：{msg}"));
    }

    ParseError::corrupted(format!("PDF 解析失败：{msg}"))
}

/// 探测 PDF 是否有文本层（只读前若干页，快速判断）。
///
/// # Errors
///
/// 同 [`parse_pdf`]。
pub fn has_text_layer(path: &Path) -> ParseResult<bool> {
    let config = PdfConfig {
        max_pages: 5,
        ..PdfConfig::default()
    };
    Ok(parse_pdf_with(path, &config)?.has_text_layer)
}
