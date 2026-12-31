//! 方寸阁解析核心：格式识别、失败分类、安全上限、硬超时、结果判定。
//!
//! 需求依据：SRS V0.5.24 FR-005⑧⑨、FR-006、FR-007③、FR-010。
//!
//! 本 crate **无业务 IO 依赖**，只做判定与分类，供各格式解析器复用。

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::path::Path;

// ---------------------------------------------------------------------------
// 格式
// ---------------------------------------------------------------------------

/// 支持的九种格式（FR-006）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileFormat {
    Pdf,
    Doc,
    Docx,
    Ppt,
    Pptx,
    Png,
    Jpg,
    Jpeg,
    Html,
}

impl FileFormat {
    /// 全部九种格式。
    pub const ALL: [FileFormat; 9] = [
        FileFormat::Pdf,
        FileFormat::Doc,
        FileFormat::Docx,
        FileFormat::Ppt,
        FileFormat::Pptx,
        FileFormat::Png,
        FileFormat::Jpg,
        FileFormat::Jpeg,
        FileFormat::Html,
    ];

    /// 数据库存储值（E04 `file_type`）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FileFormat::Pdf => "pdf",
            FileFormat::Doc => "doc",
            FileFormat::Docx => "docx",
            FileFormat::Ppt => "ppt",
            FileFormat::Pptx => "pptx",
            FileFormat::Png => "png",
            FileFormat::Jpg => "jpg",
            FileFormat::Jpeg => "jpeg",
            FileFormat::Html => "html",
        }
    }

    /// 是否为图片格式（走 OCR）。
    #[must_use]
    pub fn is_image(self) -> bool {
        matches!(self, FileFormat::Png | FileFormat::Jpg | FileFormat::Jpeg)
    }

    /// 是否为 OOXML 容器（zip）。
    #[must_use]
    pub fn is_ooxml(self) -> bool {
        matches!(self, FileFormat::Docx | FileFormat::Pptx)
    }

    /// 是否为 CFB 复合文档（OLE2）。
    #[must_use]
    pub fn is_cfb(self) -> bool {
        matches!(self, FileFormat::Doc | FileFormat::Ppt)
    }

    /// 是否需要 OCR（图片，或 PDF 无文本层时由调用方决定）。
    #[must_use]
    pub fn needs_ocr(self) -> bool {
        self.is_image()
    }

    /// 从扩展名解析（大小写不敏感）。
    #[must_use]
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
            "pdf" => Some(FileFormat::Pdf),
            "doc" => Some(FileFormat::Doc),
            "docx" => Some(FileFormat::Docx),
            "ppt" => Some(FileFormat::Ppt),
            "pptx" => Some(FileFormat::Pptx),
            "png" => Some(FileFormat::Png),
            "jpg" => Some(FileFormat::Jpg),
            "jpeg" => Some(FileFormat::Jpeg),
            "html" | "htm" => Some(FileFormat::Html),
            _ => None,
        }
    }
}

impl fmt::Display for FileFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

// ---------------------------------------------------------------------------
// 失败分类
// ---------------------------------------------------------------------------

/// 失败阶段（`import_item_result.failure_stage`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FailureStage {
    Read,
    Decompress,
    Extract,
    Ocr,
    Structure,
    Validate,
    Store,
}

impl FailureStage {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FailureStage::Read => "read",
            FailureStage::Decompress => "decompress",
            FailureStage::Extract => "extract",
            FailureStage::Ocr => "ocr",
            FailureStage::Structure => "structure",
            FailureStage::Validate => "validate",
            FailureStage::Store => "store",
        }
    }
}

/// 九类导入失败（FR-010，逐字口径）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCode {
    /// 格式不支持（非九格式：TXT/压缩包/HEIC/邮件正文等）。
    UnsupportedFormat,
    /// 加密。
    Encrypted,
    /// 损坏。
    Corrupted,
    /// OCR 无有效文本。
    OcrNoText,
    /// 超时。
    Timeout,
    /// 解压超限（解压后 > 1GB）。
    DecompressOverflow,
    /// 嵌套超限（压缩嵌套 > 3 层）。
    NestingOverflow,
    /// 图片像素超限（> 1 亿像素）。
    PixelOverflow,
    /// 源文件不可用（不存在/无读权限/已移动）。
    SourceUnavailable,
}

impl FailureCode {
    /// 全部九类。
    pub const ALL: [FailureCode; 9] = [
        FailureCode::UnsupportedFormat,
        FailureCode::Encrypted,
        FailureCode::Corrupted,
        FailureCode::OcrNoText,
        FailureCode::Timeout,
        FailureCode::DecompressOverflow,
        FailureCode::NestingOverflow,
        FailureCode::PixelOverflow,
        FailureCode::SourceUnavailable,
    ];

    /// 面向用户的 NFR-37 文案键。
    #[must_use]
    pub fn message_key(self) -> &'static str {
        match self {
            FailureCode::UnsupportedFormat => "import.fail.unsupported_format",
            FailureCode::Encrypted => "import.fail.encrypted",
            FailureCode::Corrupted => "import.fail.corrupted",
            FailureCode::OcrNoText => "import.fail.ocr_no_text",
            FailureCode::Timeout => "import.fail.timeout",
            FailureCode::DecompressOverflow => "import.fail.decompress_overflow",
            FailureCode::NestingOverflow => "import.fail.nesting_overflow",
            FailureCode::PixelOverflow => "import.fail.pixel_overflow",
            FailureCode::SourceUnavailable => "import.fail.source_unavailable",
        }
    }

    /// 失败阶段（用于失败清单定位）。
    #[must_use]
    pub fn stage(self) -> FailureStage {
        match self {
            FailureCode::UnsupportedFormat => FailureStage::Read,
            FailureCode::Encrypted => FailureStage::Read,
            FailureCode::Corrupted => FailureStage::Extract,
            FailureCode::OcrNoText => FailureStage::Ocr,
            FailureCode::Timeout => FailureStage::Extract,
            FailureCode::DecompressOverflow => FailureStage::Decompress,
            FailureCode::NestingOverflow => FailureStage::Decompress,
            FailureCode::PixelOverflow => FailureStage::Validate,
            FailureCode::SourceUnavailable => FailureStage::Read,
        }
    }

    /// 存储值（`import_item_result.failure_code`）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FailureCode::UnsupportedFormat => "unsupported_format",
            FailureCode::Encrypted => "encrypted",
            FailureCode::Corrupted => "corrupted",
            FailureCode::OcrNoText => "ocr_no_text",
            FailureCode::Timeout => "timeout",
            FailureCode::DecompressOverflow => "decompress_overflow",
            FailureCode::NestingOverflow => "nesting_overflow",
            FailureCode::PixelOverflow => "pixel_overflow",
            FailureCode::SourceUnavailable => "source_unavailable",
        }
    }
}

/// 解析错误。
#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    /// 已知九类失败。
    #[error("{code:?} at {stage:?}")]
    Classified {
        code: FailureCode,
        stage: FailureStage,
        detail: String,
    },
    /// 未归类内部错误（按「损坏」处理）。
    #[error("internal: {0}")]
    Internal(String),
}

impl ParseError {
    /// 构造分类错误。
    #[must_use]
    pub fn new(code: FailureCode, detail: impl Into<String>) -> Self {
        ParseError::Classified {
            code,
            stage: code.stage(),
            detail: detail.into(),
        }
    }

    /// 失败代码。
    #[must_use]
    pub fn code(&self) -> FailureCode {
        match self {
            ParseError::Classified { code, .. } => *code,
            ParseError::Internal(_) => FailureCode::Corrupted,
        }
    }

    /// 失败阶段。
    #[must_use]
    pub fn stage(&self) -> FailureStage {
        match self {
            ParseError::Classified { stage, .. } => *stage,
            ParseError::Internal(_) => FailureStage::Extract,
        }
    }

    /// 文案键。
    #[must_use]
    pub fn message_key(&self) -> &'static str {
        self.code().message_key()
    }

    /// 构造「格式不支持」。
    #[must_use]
    pub fn unsupported(detail: impl Into<String>) -> Self {
        Self::new(FailureCode::UnsupportedFormat, detail)
    }
    /// 构造「加密」。
    #[must_use]
    pub fn encrypted(detail: impl Into<String>) -> Self {
        Self::new(FailureCode::Encrypted, detail)
    }
    /// 构造「损坏」。
    #[must_use]
    pub fn corrupted(detail: impl Into<String>) -> Self {
        Self::new(FailureCode::Corrupted, detail)
    }
    /// 构造「OCR 无有效文本」。
    #[must_use]
    pub fn ocr_no_text(detail: impl Into<String>) -> Self {
        Self::new(FailureCode::OcrNoText, detail)
    }
    /// 构造「超时」。
    #[must_use]
    pub fn timeout(detail: impl Into<String>) -> Self {
        Self::new(FailureCode::Timeout, detail)
    }
    /// 构造「解压超限」。
    #[must_use]
    pub fn decompress_overflow(detail: impl Into<String>) -> Self {
        Self::new(FailureCode::DecompressOverflow, detail)
    }
    /// 构造「嵌套超限」。
    #[must_use]
    pub fn nesting_overflow(detail: impl Into<String>) -> Self {
        Self::new(FailureCode::NestingOverflow, detail)
    }
    /// 构造「图片像素超限」。
    #[must_use]
    pub fn pixel_overflow(detail: impl Into<String>) -> Self {
        Self::new(FailureCode::PixelOverflow, detail)
    }
    /// 构造「源文件不可用」。
    #[must_use]
    pub fn source_unavailable(detail: impl Into<String>) -> Self {
        Self::new(FailureCode::SourceUnavailable, detail)
    }
}

pub type ParseResult<T> = Result<T, ParseError>;

// ---------------------------------------------------------------------------
// 安全上限（FR-005⑨）
// ---------------------------------------------------------------------------

/// 受限解析环境的安全上限（FR-005⑨）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SafetyLimits {
    /// 解压后体积上限：1 GB。
    pub max_decompressed_bytes: u64,
    /// 压缩嵌套层级上限：3 层。
    pub max_nesting_depth: u32,
    /// 图片像素上限：1 亿像素。
    pub max_image_pixels: u64,
}

impl SafetyLimits {
    /// SRS 规定值。
    pub const SRS: SafetyLimits = SafetyLimits {
        max_decompressed_bytes: 1_073_741_824, // 1 GB
        max_nesting_depth: 3,
        max_image_pixels: 100_000_000, // 1 亿
    };

    /// 检查解压累计体积。
    ///
    /// # Errors
    ///
    /// 超过 1GB 返回 [`FailureCode::DecompressOverflow`]。
    pub fn check_decompressed(&self, bytes: u64) -> ParseResult<()> {
        if bytes > self.max_decompressed_bytes {
            return Err(ParseError::decompress_overflow(format!(
                "解压后体积 {bytes} 字节超过上限 {} 字节",
                self.max_decompressed_bytes
            )));
        }
        Ok(())
    }

    /// 检查嵌套层级。
    ///
    /// # Errors
    ///
    /// 超过 3 层返回 [`FailureCode::NestingOverflow`]。
    pub fn check_nesting(&self, depth: u32) -> ParseResult<()> {
        if depth > self.max_nesting_depth {
            return Err(ParseError::nesting_overflow(format!(
                "嵌套层级 {depth} 超过上限 {} 层",
                self.max_nesting_depth
            )));
        }
        Ok(())
    }

    /// 检查图片像素。
    ///
    /// # Errors
    ///
    /// 超过 1 亿像素返回 [`FailureCode::PixelOverflow`]。
    pub fn check_pixels(&self, pixels: u64) -> ParseResult<()> {
        if pixels > self.max_image_pixels {
            return Err(ParseError::pixel_overflow(format!(
                "图片 {pixels} 像素超过上限 {} 像素",
                self.max_image_pixels
            )));
        }
        Ok(())
    }
}

impl Default for SafetyLimits {
    fn default() -> Self {
        Self::SRS
    }
}

// ---------------------------------------------------------------------------
// 硬超时（FR-005⑧）
// ---------------------------------------------------------------------------

/// 解析档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseTier {
    /// 文本型解析。
    Text,
    /// OCR。
    Ocr,
}

/// 硬超时分档（FR-005⑧）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseTimeouts {
    /// 文本型解析：60 秒。
    pub text_secs: u64,
    /// OCR：180 秒。
    pub ocr_secs: u64,
    /// 文件 ≥100MB：300 秒。
    pub large_file_secs: u64,
    /// 大文件阈值：100 MB。
    pub large_file_bytes: u64,
}

impl ParseTimeouts {
    /// SRS 规定值。
    pub const SRS: ParseTimeouts = ParseTimeouts {
        text_secs: 60,
        ocr_secs: 180,
        large_file_secs: 300,
        large_file_bytes: 104_857_600, // 100 MB
    };

    /// 计算实际超时：**同时命中多档时取最大值**（FR-005⑧）。
    #[must_use]
    pub fn resolve(&self, tier: ParseTier, file_size: u64) -> std::time::Duration {
        let mut secs = match tier {
            ParseTier::Text => self.text_secs,
            ParseTier::Ocr => self.ocr_secs,
        };
        if file_size >= self.large_file_bytes {
            secs = secs.max(self.large_file_secs);
        }
        std::time::Duration::from_secs(secs)
    }
}

impl Default for ParseTimeouts {
    fn default() -> Self {
        Self::SRS
    }
}

// ---------------------------------------------------------------------------
// 格式识别
// ---------------------------------------------------------------------------

/// 魔数签名。
const MAGIC_PDF: &[u8] = b"%PDF-";
const MAGIC_PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const MAGIC_JPEG: &[u8] = b"\xff\xd8\xff";
const MAGIC_ZIP: &[u8] = b"PK\x03\x04";
const MAGIC_CFB: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";

/// 识别结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatDetection {
    /// 识别出的格式。
    pub format: FileFormat,
    /// 识别依据。
    pub basis: DetectionBasis,
}

/// 识别依据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectionBasis {
    /// 魔数（权威）。
    Magic,
    /// 扩展名（回退）。
    Extension,
}

/// 按魔数识别格式。
///
/// OOXML（docx/pptx）与 CFB（doc/ppt）**无法靠魔数区分内部类型**，
/// 返回 `None` 时需结合扩展名或深入探测。
#[must_use]
pub fn detect_by_magic(head: &[u8]) -> Option<FileFormat> {
    if head.starts_with(MAGIC_PDF) {
        return Some(FileFormat::Pdf);
    }
    if head.starts_with(MAGIC_PNG) {
        return Some(FileFormat::Png);
    }
    if head.starts_with(MAGIC_JPEG) {
        // JPG 与 JPEG 魔数相同，按扩展名区分；此处返回 Jpg
        return Some(FileFormat::Jpg);
    }
    if head.starts_with(MAGIC_ZIP) {
        // OOXML 容器，需深入探测区分 docx/pptx
        return None;
    }
    if head.starts_with(MAGIC_CFB) {
        // CFB 复合文档，需深入探测区分 doc/ppt
        return None;
    }
    None
}

/// 是否为 zip 容器（OOXML）。
#[must_use]
pub fn is_zip(head: &[u8]) -> bool {
    head.starts_with(MAGIC_ZIP)
}

/// 是否为 CFB 复合文档。
#[must_use]
pub fn is_cfb(head: &[u8]) -> bool {
    head.starts_with(MAGIC_CFB)
}

/// 读取文件头部（最多 `n` 字节）。
///
/// # Errors
///
/// 文件不存在或无读权限返回 [`FailureCode::SourceUnavailable`]。
pub fn read_head(path: &Path, n: usize) -> ParseResult<Vec<u8>> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)
        .map_err(|e| ParseError::source_unavailable(format!("无法打开文件：{e}")))?;
    let mut buf = vec![0u8; n];
    let read = f
        .read(&mut buf)
        .map_err(|e| ParseError::source_unavailable(format!("读取失败：{e}")))?;
    buf.truncate(read);
    Ok(buf)
}

/// 识别文件格式：魔数优先，扩展名回退；两者冲突时以魔数为准。
///
/// # Errors
///
/// 既无有效魔数、扩展名也不在九格式内 → [`FailureCode::UnsupportedFormat`]。
pub fn detect_format(path: &Path) -> ParseResult<FormatDetection> {
    let head = read_head(path, 512)?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");

    // 1. 魔数可直接确定的格式
    if let Some(fmt) = detect_by_magic(&head) {
        // JPEG：按扩展名细分 jpg/jpeg
        if fmt == FileFormat::Jpg {
            if let Some(e) = FileFormat::from_extension(ext) {
                if e == FileFormat::Jpeg {
                    return Ok(FormatDetection {
                        format: FileFormat::Jpeg,
                        basis: DetectionBasis::Magic,
                    });
                }
            }
        }
        return Ok(FormatDetection {
            format: fmt,
            basis: DetectionBasis::Magic,
        });
    }

    // 2. zip 容器：结合扩展名区分 docx/pptx
    if is_zip(&head) {
        return match FileFormat::from_extension(ext) {
            Some(f @ (FileFormat::Docx | FileFormat::Pptx)) => Ok(FormatDetection {
                format: f,
                basis: DetectionBasis::Magic,
            }),
            _ => Err(ParseError::unsupported(format!(
                "zip 容器但扩展名「{ext}」不是 docx/pptx（压缩包不在支持范围）"
            ))),
        };
    }

    // 3. CFB 复合文档：结合扩展名区分 doc/ppt
    if is_cfb(&head) {
        return match FileFormat::from_extension(ext) {
            Some(f @ (FileFormat::Doc | FileFormat::Ppt)) => Ok(FormatDetection {
                format: f,
                basis: DetectionBasis::Magic,
            }),
            _ => Err(ParseError::unsupported(format!(
                "CFB 复合文档但扩展名「{ext}」不是 doc/ppt"
            ))),
        };
    }

    // 4. HTML：魔数无固定签名，靠扩展名 + 内容探测
    if let Some(FileFormat::Html) = FileFormat::from_extension(ext) {
        return Ok(FormatDetection {
            format: FileFormat::Html,
            basis: DetectionBasis::Extension,
        });
    }

    // 5. 扩展名回退（魔数不可识别时）
    if let Some(fmt) = FileFormat::from_extension(ext) {
        // 图片/PDF 有强魔数，若魔数不符说明文件损坏
        if matches!(
            fmt,
            FileFormat::Pdf | FileFormat::Png | FileFormat::Jpg | FileFormat::Jpeg
        ) {
            return Err(ParseError::corrupted(format!(
                "扩展名为 {fmt} 但文件头魔数不符，文件可能损坏"
            )));
        }
        return Ok(FormatDetection {
            format: fmt,
            basis: DetectionBasis::Extension,
        });
    }

    Err(ParseError::unsupported(format!(
        "扩展名「{ext}」不在支持范围（PDF/DOC/DOCX/PPT/PPTX/PNG/JPG/JPEG/HTML）"
    )))
}

// ---------------------------------------------------------------------------
// 文件校验
// ---------------------------------------------------------------------------

/// 计算文件 SHA-256（E04 `checksum`，文件级判重唯一依据）。
///
/// # Errors
///
/// 读取失败返回 [`FailureCode::SourceUnavailable`]。
pub fn file_checksum(path: &Path) -> ParseResult<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)
        .map_err(|e| ParseError::source_unavailable(format!("无法打开文件：{e}")))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| ParseError::source_unavailable(format!("读取失败：{e}")))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

/// 计算字节切片 SHA-256。
#[must_use]
pub fn bytes_checksum(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex(&h.finalize())
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

// ---------------------------------------------------------------------------
// 解析结果判定（FR-007③）
// ---------------------------------------------------------------------------

/// 解析结果判定结论。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParseVerdict {
    /// 解析状态。
    pub status: ParseStatus,
    /// 解析不完整的具体原因（供 `parse_summary`）。
    pub reasons: Vec<String>,
    /// 去重能力受限（手机号与邮箱均缺失）。
    pub dedup_limited: bool,
    /// 是否进入待补全清单。
    pub needs_supplement: bool,
}

/// 解析状态（E03 `parse_status`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParseStatus {
    Ok,
    Incomplete,
    Failed,
}

impl ParseStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ParseStatus::Ok => "ok",
            ParseStatus::Incomplete => "incomplete",
            ParseStatus::Failed => "failed",
        }
    }
}

/// 判定输入：解析出的关键字段存在性。
#[derive(Debug, Clone, Default)]
pub struct ExtractedPresence {
    /// 正文是否非空。
    pub has_raw_text: bool,
    /// 姓名是否非空。
    pub has_name: bool,
    /// 手机号是否非空。
    pub has_phone: bool,
    /// 邮箱是否非空。
    pub has_email: bool,
    /// 教育经历是否非空。
    pub has_educations: bool,
    /// 工作经历是否非空。
    pub has_works: bool,
    /// 全部结构化字段是否均为空。
    pub all_structured_empty: bool,
}

/// 判定解析结果（FR-007③）。
///
/// 规则：
/// | 情形 | 处置 |
/// |---|---|
/// | 正文为空 | **解析失败**（不入库） |
/// | 正文非空 + 结构化全空 | 入库，标记「解析不完整」 |
/// | 姓名/手机/邮箱任一缺失 | 标记「解析不完整」 |
/// | 教育 + 工作均为空 | 标记「解析不完整」 |
/// | 手机与邮箱同时缺失 | 另标记 `dedup_limited`，进待补全清单 |
///
/// 姓名为空时列表显示「未命名人才」，**不入待补全清单**（FR-007③）。
#[must_use]
pub fn judge(p: &ExtractedPresence) -> ParseVerdict {
    // 正文为空 → 解析失败
    if !p.has_raw_text {
        return ParseVerdict {
            status: ParseStatus::Failed,
            reasons: vec!["未提取到任何正文文本".to_string()],
            dedup_limited: false,
            needs_supplement: false,
        };
    }

    let mut reasons = Vec::new();
    let mut incomplete = false;

    if p.all_structured_empty {
        incomplete = true;
        reasons.push("全部结构化字段为空（仅提取到正文）".to_string());
    }
    if !p.has_name {
        incomplete = true;
        reasons.push("姓名为空".to_string());
    }
    if !p.has_phone {
        incomplete = true;
        reasons.push("手机号为空".to_string());
    }
    if !p.has_email {
        incomplete = true;
        reasons.push("邮箱为空".to_string());
    }
    if !p.has_educations && !p.has_works {
        incomplete = true;
        reasons.push("教育经历与工作经历均为空".to_string());
    }

    // 手机号与邮箱同时缺失 → 去重能力受限
    let dedup_limited = !p.has_phone && !p.has_email;
    if dedup_limited {
        reasons.push("手机号与邮箱均缺失，去重能力受限".to_string());
    }

    // 待补全清单：仅手机号/邮箱缺失触发；姓名为空不入此清单（FR-007③）
    let needs_supplement = dedup_limited;

    ParseVerdict {
        status: if incomplete {
            ParseStatus::Incomplete
        } else {
            ParseStatus::Ok
        },
        reasons,
        dedup_limited,
        needs_supplement,
    }
}

/// 姓名为空时的列表/详情显示文案（FR-007③）。
pub const UNNAMED_TALENT_LABEL: &str = "未命名人才（姓名待补全，不入待补全清单）";

/// 导出文件名中代替姓名的前缀（FR-007③）。
pub const UNNAMED_EXPORT_PREFIX: &str = "talent";

// ---------------------------------------------------------------------------
// 文本工具
// ---------------------------------------------------------------------------

/// 归一化空白：统一换行、去除首尾空白、压缩连续空行。
#[must_use]
pub fn normalize_text(raw: &str) -> String {
    let unified = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(unified.len());
    let mut blank_run = 0usize;
    for line in unified.split('\n') {
        let t = line.trim_end();
        if t.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 {
                out.push('\n');
            }
        } else {
            blank_run = 0;
            out.push_str(t);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

/// 判断文本是否「有效」（非空且非纯空白）。
#[must_use]
pub fn is_meaningful_text(s: &str) -> bool {
    !s.trim().is_empty()
}

/// 截断文本到指定字符数（按字符，不截断半个 UTF-8 序列）。
#[must_use]
pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    s.chars().take(max_chars).collect()
}

/// 拼接文本块为段落（保留阅读顺序）。
#[must_use]
pub fn join_blocks(blocks: &[String]) -> String {
    let mut out = String::new();
    for b in blocks {
        let t = b.trim();
        if t.is_empty() {
            continue;
        }
        out.push_str(t);
        out.push('\n');
    }
    normalize_text(&out)
}
