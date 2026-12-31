//! 方寸阁解析子进程。
//!
//! 需求依据：SRS V0.5.24 FR-005⑧（硬超时与取消）、FR-005⑨（受限解析环境）、
//! NFR-07（内存 ≤2GB）、NFR-16（4 小时无崩溃）、EXT-07（零出站）。
//!
//! ## 架构
//!
//! ```text
//! 主进程                      parse-worker
//!   │                            │
//!   ├── stdin: 任务 JSON ────────>│
//!   │                            ├─ 解析（无网络能力）
//!   │<─── stdout: 结果 JSON ─────┤
//!   │                            │
//!   ├── Job Object 绑定 ─────────┤（主进程退出时子进程自动终止）
//!   └── 超时 → TerminateJobObject│（进程级 kill，不产生半成品）
//! ```
//!
//! ## 为何需要子进程
//!
//! | 需求 | 为何主进程内做不到 |
//! |---|---|
//! | 硬超时后不产生半成品 | 线程无法安全强杀；进程级 kill 是唯一可靠手段 |
//! | 崩溃隔离（NFR-16） | 单文件解析崩溃不能拖垮主界面 |
//! | 内存约束（NFR-07） | 进程退出即释放全部内存 |
//! | 零出站（EXT-07） | 子进程不注入网络库 |
//!
//! ## 协议
//!
//! - 输入：stdin 一行 JSON（[`WorkerRequest`]）
//! - 输出：stdout 一行 JSON（[`WorkerResponse`]）
//! - 大数据走临时文件（`raw_text` 超过阈值时落盘并返回路径）

#![forbid(unsafe_code)]

use fangcunge_parse_core::{FailureCode, FailureStage};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// 子进程请求。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerRequest {
    /// 请求 ID（回显）。
    pub request_id: String,
    /// 待解析文件路径。
    pub file_path: PathBuf,
    /// vendor 目录（pdfium/OCR 模型/onnxruntime）。
    pub vendor_dir: Option<PathBuf>,
    /// 硬超时（秒）。
    pub timeout_secs: u64,
    /// 大文本落盘阈值（字符数）；超过则写临时文件。
    pub spill_threshold: usize,
}

/// 子进程响应。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerResponse {
    /// 请求 ID（回显）。
    pub request_id: String,
    /// 是否成功。
    pub ok: bool,
    /// 失败代码（失败时）。
    pub failure_code: Option<String>,
    /// 失败阶段（失败时）。
    pub failure_stage: Option<String>,
    /// 失败详情（脱敏，不含正文）。
    pub failure_detail: Option<String>,
    /// 识别格式。
    pub format: Option<String>,
    /// 解析出的全文（未落盘时）。
    pub raw_text: Option<String>,
    /// 全文落盘路径（超阈值时）。
    pub raw_text_file: Option<PathBuf>,
    /// 全文 SHA-256。
    pub raw_text_sha256: Option<String>,
    /// 结构化内容（JSON）。
    pub structured_json: Option<String>,
    /// 解析判定（JSON）。
    pub verdict_json: Option<String>,
    /// 是否经 OCR。
    pub used_ocr: bool,
    /// 耗时（毫秒）。
    pub elapsed_ms: u64,
}

/// 默认大文本落盘阈值：1,000,000 字符。
pub const DEFAULT_SPILL_THRESHOLD: usize = 1_000_000;

fn main() {
    let stdin = std::io::stdin();
    let mut line = String::new();
    if stdin.lock().read_line(&mut line).is_err() || line.trim().is_empty() {
        emit_error("", FailureCode::Corrupted, FailureStage::Read, "空请求");
        return;
    }

    let req: WorkerRequest = match serde_json::from_str(line.trim()) {
        Ok(r) => r,
        Err(e) => {
            emit_error(
                "",
                FailureCode::Corrupted,
                FailureStage::Read,
                &format!("请求解析失败：{e}"),
            );
            return;
        }
    };

    if let Some(v) = &req.vendor_dir {
        std::env::set_var("FANGCUNGE_VENDOR_DIR", v);
    }

    let start = std::time::Instant::now();
    let resp = process(&req, start);
    emit(&resp);
}

/// 处理请求。
fn process(req: &WorkerRequest, start: std::time::Instant) -> WorkerResponse {
    let request_id = req.request_id.clone();

    match parse_in_process(&req.file_path) {
        Ok(outcome) => {
            let elapsed = start.elapsed().as_millis() as u64;

            // 大文本落盘（避免 stdout 管道被撑爆）
            let (raw_text, raw_text_file) =
                if outcome.raw_text.chars().count() > req.spill_threshold {
                    match spill_to_file(&outcome.raw_text) {
                        Ok(p) => (None, Some(p)),
                        Err(_) => (Some(outcome.raw_text.clone()), None),
                    }
                } else {
                    (Some(outcome.raw_text.clone()), None)
                };

            WorkerResponse {
                request_id,
                ok: true,
                failure_code: None,
                failure_stage: None,
                failure_detail: None,
                format: Some(outcome.format.as_str().to_string()),
                raw_text,
                raw_text_file,
                raw_text_sha256: Some(outcome.raw_text_sha256.clone()),
                structured_json: serde_json::to_string(&outcome.structured).ok(),
                verdict_json: serde_json::to_string(&outcome.verdict).ok(),
                used_ocr: outcome.used_ocr,
                elapsed_ms: elapsed,
            }
        }
        Err(e) => WorkerResponse {
            request_id,
            ok: false,
            failure_code: Some(e.code().as_str().to_string()),
            failure_stage: Some(e.stage().as_str().to_string()),
            // 详情脱敏：只记错误摘要，不含简历正文
            failure_detail: Some(truncate_detail(&e.to_string())),
            format: None,
            raw_text: None,
            raw_text_file: None,
            raw_text_sha256: None,
            structured_json: None,
            verdict_json: None,
            used_ocr: false,
            elapsed_ms: start.elapsed().as_millis() as u64,
        },
    }
}

/// 在本进程内执行解析（复用 import-engine 的调度）。
fn parse_in_process(
    path: &Path,
) -> Result<fangcunge_import_engine::ParseOutcome, fangcunge_parse_core::ParseError> {
    match fangcunge_import_engine::parse_file(path) {
        Ok(o) => Ok(o),
        Err(fangcunge_import_engine::ImportError::Parse(pe)) => Err(pe),
        Err(e) => Err(fangcunge_parse_core::ParseError::source_unavailable(
            e.to_string(),
        )),
    }
}

/// 大文本落盘。
fn spill_to_file(text: &str) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("fangcunge-parse");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.txt", uuid::Uuid::now_v7()));
    std::fs::write(&path, text)?;
    Ok(path)
}

/// 截断失败详情（脱敏：不记录正文，仅保留错误摘要）。
fn truncate_detail(s: &str) -> String {
    const MAX: usize = 200;
    let t: String = s.chars().take(MAX).collect();
    // 移除换行，避免日志注入
    t.replace(['\n', '\r'], " ")
}

/// 输出响应（单行 JSON）。
fn emit(resp: &WorkerResponse) {
    let json = serde_json::to_string(resp).unwrap_or_else(|_| {
        r#"{"request_id":"","ok":false,"failure_code":"corrupted","failure_stage":"read","failure_detail":"响应序列化失败","format":null,"raw_text":null,"raw_text_file":null,"raw_text_sha256":null,"structured_json":null,"verdict_json":null,"used_ocr":false,"elapsed_ms":0}"#.to_string()
    });
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{json}");
    let _ = out.flush();
}

fn emit_error(id: &str, code: FailureCode, stage: FailureStage, detail: &str) {
    emit(&WorkerResponse {
        request_id: id.to_string(),
        ok: false,
        failure_code: Some(code.as_str().to_string()),
        failure_stage: Some(stage.as_str().to_string()),
        failure_detail: Some(truncate_detail(detail)),
        format: None,
        raw_text: None,
        raw_text_file: None,
        raw_text_sha256: None,
        structured_json: None,
        verdict_json: None,
        used_ocr: false,
        elapsed_ms: 0,
    });
}
