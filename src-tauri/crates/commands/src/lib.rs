//! 方寸阁 Tauri commands。
//!
//! 需求依据：SRS V0.5.24 FR-005 ~ FR-011、AC-32、AC-68；技术选型说明 V1.0 §11。
//!
//! ## 命令域划分
//!
//! | 域 | 命令 |
//! |---|---|
//! | 预览 | `import_preview` / `import_preview_correct` / `import_confirm` / `import_discard` |
//! | 导入 | `import_batch` / `import_retry` / `import_collect_folder` |
//! | 任务 | `task_list` / `task_detail` |
//! | 检索 | `search_resume` |
//! | 文案 | `message_get` / `message_keys` |
//! | 环境 | `app_info` |
//!
//! ## 硬约束
//!
//! - **预览态不落库**（AC-32）：`import_preview` 只在会话内存建会话
//! - **失败不落库**（FR-010）：失败项仅写 `import_item_result`
//! - **文案集中管理**（NFR-37）：前端不得硬编码文案，一律走 `message_get`
//! - **日志脱敏**（NFR-08）：不记录正文、手机号、邮箱

#![forbid(unsafe_code)]

use fangcunge_core_idgen::IdGenerator;
use fangcunge_import_engine::{ImportMode, ImportStore, Importer, PreviewStore, SearchResult};
use fangcunge_msgcatalog::Catalog;
use fangcunge_storage::Database;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use uuid::Uuid;

/// 应用状态。
pub struct AppState {
    /// 数据库（Mutex 保护写操作）。
    pub db: Mutex<Database>,
    /// ID 生成器。
    pub idgen: IdGenerator,
    /// 预览会话存储（**仅内存**，AC-32）。
    pub previews: PreviewStore,
    /// 原件根目录。
    pub originals_root: PathBuf,
    /// 文案表（NFR-37 唯一来源）。
    pub catalog: Catalog,
    /// 操作人 ID。
    pub operator_id: Uuid,
    /// 操作人显示名。
    pub operator_name: String,
}

/// 命令错误（面向前端）。
#[derive(Debug, Serialize)]
pub struct CmdError {
    /// 错误代码（供前端分支处理）。
    pub code: String,
    /// NFR-37 文案键（前端据此取面向用户的消息与按钮）。
    pub message_key: String,
    /// 技术详情（脱敏，仅供诊断）。
    pub detail: Option<String>,
}

impl CmdError {
    fn new(code: &str, message_key: &str, detail: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message_key: message_key.to_string(),
            detail: Some(detail.into()),
        }
    }

    fn internal(detail: impl Into<String>) -> Self {
        Self::new("internal", "validation.internal_error", detail)
    }
}

type CmdResult<T> = Result<T, CmdError>;

// ---------------------------------------------------------------------------
// 预览（手动上传单份，AC-32）
// ---------------------------------------------------------------------------

/// 预览会话视图（面向前端）。
#[derive(Debug, Serialize)]
pub struct PreviewView {
    pub session_id: String,
    pub file_name: String,
    pub file_size: i64,
    pub format: String,
    pub format_display: String,
    pub raw_text: String,
    pub structured: fangcunge_resume_struct::StructuredResume,
    pub verdict: VerdictView,
    pub low_confidence_fields: Vec<String>,
    pub used_ocr: bool,
    pub source_available: bool,
}

/// 解析判定视图。
#[derive(Debug, Serialize)]
pub struct VerdictView {
    pub status: String,
    pub reasons: Vec<String>,
    pub dedup_limited: bool,
    pub needs_supplement: bool,
}

fn to_preview_view(session: &fangcunge_import_engine::PreviewSession) -> PreviewView {
    PreviewView {
        session_id: session.id.to_string(),
        file_name: session.file_name.clone(),
        file_size: session.file_size,
        format: session.format.as_str().to_string(),
        format_display: fangcunge_import_engine::store::format_display(session.format).to_string(),
        raw_text: session.raw_text.clone(),
        structured: session.structured.clone(),
        verdict: VerdictView {
            status: session.verdict.status.as_str().to_string(),
            reasons: session.verdict.reasons.clone(),
            dedup_limited: session.verdict.dedup_limited,
            needs_supplement: session.verdict.needs_supplement,
        },
        low_confidence_fields: session.low_confidence_fields(0.8),
        used_ocr: session.used_ocr,
        source_available: session.source_available(),
    }
}

/// 解析单份简历进入预览态（**不落库**，AC-32）。
pub fn import_preview(
    state: &AppState,
    file_path: String,
) -> CmdResult<PreviewView> {
    let path = PathBuf::from(&file_path);

    let db = state
        .db
        .lock()
        .map_err(|_| CmdError::internal("数据库锁 poisoned"))?;
    let store = ImportStore::new(
        &db,
        &state.idgen,
        &state.originals_root,
        state.operator_id,
        &state.operator_name,
    );
    let importer = Importer::new(store, &state.idgen, state.previews.clone());

    let session = importer.preview_single(&path).map_err(|e| {
        let key = e
            .failure_code()
            .map_or("validation.internal_error", |c| c.message_key());
        CmdError::new("parse_failed", key, e.to_string())
    })?;

    Ok(to_preview_view(&session))
}

/// 校正预览内容（FR-009④：全部字段可编辑）。
///
/// **预览校正不记时间线**（FR-009⑤）。
pub fn import_preview_correct(
    state: &AppState,
    session_id: String,
    structured: fangcunge_resume_struct::StructuredResume,
) -> CmdResult<PreviewView> {
    let id =
        Uuid::parse_str(&session_id).map_err(|e| CmdError::new("invalid_id", "validation.internal_error", e.to_string()))?;

    let mut session = state.previews.get(id).map_err(|e| {
        CmdError::new("preview_not_found", "import.confirm.discarded", e.to_string())
    })?;

    session.apply_correction(structured);
    session.recompute_verdict();

    state
        .previews
        .update(id, session.clone())
        .map_err(|e| CmdError::internal(e.to_string()))?;

    Ok(to_preview_view(&session))
}

/// 确认入库结果。
#[derive(Debug, Serialize)]
pub struct ConfirmResult {
    pub talent_id: Option<String>,
    pub version_id: Option<String>,
}

/// 确认入库（AC-32：点击后才写入人才库）。
pub fn import_confirm(
    state: &AppState,
    session_id: String,
) -> CmdResult<ConfirmResult> {
    let id =
        Uuid::parse_str(&session_id).map_err(|e| CmdError::new("invalid_id", "validation.internal_error", e.to_string()))?;

    let db = state
        .db
        .lock()
        .map_err(|_| CmdError::internal("数据库锁 poisoned"))?;
    let store = ImportStore::new(
        &db,
        &state.idgen,
        &state.originals_root,
        state.operator_id,
        &state.operator_name,
    );
    let importer = Importer::new(store, &state.idgen, state.previews.clone());

    let outcome = importer
        .confirm_preview(id)
        .map_err(|e| CmdError::internal(e.to_string()))?;

    Ok(ConfirmResult {
        talent_id: outcome.talent_id.map(|u| u.to_string()),
        version_id: outcome.version_id.map(|u| u.to_string()),
    })
}

/// 丢弃预览（关闭即丢弃，**不留任何数据**，AC-32）。
pub fn import_discard(state: &AppState, session_id: String) -> CmdResult<bool> {
    let id =
        Uuid::parse_str(&session_id).map_err(|e| CmdError::new("invalid_id", "validation.internal_error", e.to_string()))?;
    state
        .previews
        .discard(id)
        .map_err(|e| CmdError::internal(e.to_string()))
}

// ---------------------------------------------------------------------------
// 批量导入
// ---------------------------------------------------------------------------

/// 批量导入请求。
#[derive(Debug, Deserialize)]
pub struct BatchRequest {
    /// 文件路径列表。
    pub file_paths: Vec<String>,
    /// 导入方式。
    pub mode: String,
}

/// 批量导入结果。
#[derive(Debug, Serialize)]
pub struct BatchResult {
    pub task_id: String,
    pub total: i64,
    pub success: i64,
    pub failed: i64,
    pub duplicate: i64,
    pub pending: i64,
    pub cancelled: i64,
    pub not_executed: i64,
    /// 守恒差额（必须为 0，AC-68）。
    pub diff: i64,
    pub items: Vec<ItemView>,
}

/// 条目结果视图。
#[derive(Debug, Serialize)]
pub struct ItemView {
    pub item_seq: i64,
    pub file_name: String,
    pub file_path: String,
    pub file_size: i64,
    pub result: String,
    pub failure_code: Option<String>,
    pub failure_stage: Option<String>,
    /// 面向用户的失败文案键（NFR-37）。
    pub failure_message_key: Option<String>,
    pub talent_id: Option<String>,
    pub version_id: Option<String>,
}

/// 批量导入（多选/拖拽/文件夹，直接入库）。
pub fn import_batch(
    state: &AppState,
    request: BatchRequest,
) -> CmdResult<BatchResult> {
    let mode = ImportMode::from_str(&request.mode).ok_or_else(|| {
        CmdError::new(
            "invalid_mode",
            "validation.internal_error",
            format!("未知导入方式：{}", request.mode),
        )
    })?;

    // FR-005⑦：仅手动单份须确认；其余直接入库
    if mode.requires_confirmation() {
        return Err(CmdError::new(
            "mode_requires_preview",
            "import.confirm.required",
            "手动上传单份必须走预览确认流程",
        ));
    }

    let paths: Vec<PathBuf> = request.file_paths.iter().map(PathBuf::from).collect();

    let db = state
        .db
        .lock()
        .map_err(|_| CmdError::internal("数据库锁 poisoned"))?;
    let store = ImportStore::new(
        &db,
        &state.idgen,
        &state.originals_root,
        state.operator_id,
        &state.operator_name,
    );
    let importer = Importer::new(store, &state.idgen, state.previews.clone());

    let (task_id, outcomes) = importer
        .import_batch(&paths, mode, None)
        .map_err(|e| CmdError::internal(e.to_string()))?;

    build_batch_result(&db, task_id, &outcomes, &paths)
}

/// 失败重试（生成新任务并关联原任务，**原任务计数不变**，NFR-04）。
pub fn import_retry(
    state: &AppState,
    original_task_id: String,
    file_paths: Vec<String>,
) -> CmdResult<BatchResult> {
    let orig = Uuid::parse_str(&original_task_id)
        .map_err(|e| CmdError::new("invalid_id", "validation.internal_error", e.to_string()))?;
    let paths: Vec<PathBuf> = file_paths.iter().map(PathBuf::from).collect();

    let db = state
        .db
        .lock()
        .map_err(|_| CmdError::internal("数据库锁 poisoned"))?;
    let store = ImportStore::new(
        &db,
        &state.idgen,
        &state.originals_root,
        state.operator_id,
        &state.operator_name,
    );
    let importer = Importer::new(store, &state.idgen, state.previews.clone());

    let (task_id, outcomes) = importer.retry_failed(orig, &paths, None).map_err(|e| {
        if e.is_source_unavailable() {
            // FR-005⑤：源文件已移动/删除须明确提示，不得静默失败
            CmdError::new("source_unavailable", "import.retry.no_source", e.to_string())
        } else {
            CmdError::internal(e.to_string())
        }
    })?;

    build_batch_result(&db, task_id, &outcomes, &paths)
}

fn build_batch_result(
    db: &Database,
    task_id: Uuid,
    outcomes: &[fangcunge_import_engine::ItemOutcome],
    paths: &[PathBuf],
) -> CmdResult<BatchResult> {
    let conn = db.conn();
    let counts: (i64, i64, i64, i64, i64, i64, i64) = conn
        .query_row(
            "SELECT total_count, success_count, failed_count, duplicate_count,
                    pending_count, cancelled_count, not_executed_count
             FROM e27_import_task WHERE id = ?1",
            [task_id.as_bytes()],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .map_err(|e| CmdError::internal(e.to_string()))?;

    let sum = counts.1 + counts.2 + counts.3 + counts.4 + counts.5 + counts.6;

    let items: Vec<ItemView> = outcomes
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let path = paths.get(i).cloned().unwrap_or_default();
            ItemView {
                item_seq: i as i64,
                file_name: path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
                file_path: path.to_string_lossy().to_string(),
                file_size: std::fs::metadata(&path).map(|m| m.len() as i64).unwrap_or(0),
                result: o.result.as_str().to_string(),
                failure_code: o.failure_code.map(|c| c.as_str().to_string()),
                failure_stage: o.failure_stage.map(|s| s.as_str().to_string()),
                failure_message_key: o.failure_code.map(|c| c.message_key().to_string()),
                talent_id: o.talent_id.map(|u| u.to_string()),
                version_id: o.version_id.map(|u| u.to_string()),
            }
        })
        .collect();

    Ok(BatchResult {
        task_id: task_id.to_string(),
        total: counts.0,
        success: counts.1,
        failed: counts.2,
        duplicate: counts.3,
        pending: counts.4,
        cancelled: counts.5,
        not_executed: counts.6,
        diff: counts.0 - sum,
        items,
    })
}

/// 文件夹递归收集（FR-005⑧：递归含子文件夹，不静默跳过）。
pub fn import_collect_folder(root: String) -> CmdResult<Vec<String>> {
    let files = Importer::collect_folder(&PathBuf::from(root));
    Ok(files
        .into_iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect())
}

// ---------------------------------------------------------------------------
// 任务历史
// ---------------------------------------------------------------------------

/// 任务视图。
#[derive(Debug, Serialize)]
pub struct TaskView {
    pub id: String,
    pub mode: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub status: String,
    pub total: i64,
    pub success: i64,
    pub failed: i64,
    pub duplicate: i64,
    pub pending: i64,
    pub cancelled: i64,
    pub not_executed: i64,
    pub diff: i64,
    pub retry_of_task_id: Option<String>,
}

/// 任务列表（FR-005⑥：导入任务历史可回看）。
pub fn task_list(state: &AppState, limit: i64) -> CmdResult<Vec<TaskView>> {
    let db = state
        .db
        .lock()
        .map_err(|_| CmdError::internal("数据库锁 poisoned"))?;
    let conn = db.conn();
    let mut stmt = conn
        .prepare(
            "SELECT id, import_mode, started_at, ended_at, status,
                    total_count, success_count, failed_count, duplicate_count,
                    pending_count, cancelled_count, not_executed_count, retry_of_task_id
             FROM e27_import_task ORDER BY started_at DESC LIMIT ?1",
        )
        .map_err(|e| CmdError::internal(e.to_string()))?;

    let rows = stmt
        .query_map([limit.clamp(1, 500)], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, i64>(9)?,
                r.get::<_, i64>(10)?,
                r.get::<_, i64>(11)?,
                r.get::<_, Option<Vec<u8>>>(12)?,
            ))
        })
        .map_err(|e| CmdError::internal(e.to_string()))?;

    let mut out = Vec::new();
    for row in rows.flatten() {
        let sum = row.5 + row.6 + row.7 + row.8 + row.9 + row.10;
        out.push(TaskView {
            id: uuid_str(&row.0),
            mode: row.1,
            started_at: row.2,
            ended_at: row.3,
            status: row.4,
            total: row.5,
            success: row.6,
            failed: row.7,
            duplicate: row.8,
            pending: row.9,
            cancelled: row.10,
            not_executed: row.11,
            diff: row.5 - sum,
            retry_of_task_id: row.12.as_ref().map(|b| uuid_str(b)),
        });
    }
    Ok(out)
}

/// 任务明细（逐文件清单，FR-005⑥）。
pub fn task_detail(state: &AppState, task_id: String) -> CmdResult<Vec<ItemView>> {
    let id =
        Uuid::parse_str(&task_id).map_err(|e| CmdError::new("invalid_id", "validation.internal_error", e.to_string()))?;
    let db = state
        .db
        .lock()
        .map_err(|_| CmdError::internal("数据库锁 poisoned"))?;
    let conn = db.conn();

    let mut stmt = conn
        .prepare(
            "SELECT item_seq, file_name, file_path_snapshot, file_size, result,
                    failure_code, failure_stage, talent_id, version_id
             FROM import_item_result WHERE task_id = ?1 ORDER BY item_seq",
        )
        .map_err(|e| CmdError::internal(e.to_string()))?;

    let rows = stmt
        .query_map([id.as_bytes()], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<Vec<u8>>>(7)?,
                r.get::<_, Option<Vec<u8>>>(8)?,
            ))
        })
        .map_err(|e| CmdError::internal(e.to_string()))?;

    let mut out = Vec::new();
    for row in rows.flatten() {
        let msg_key = row.5.as_deref().and_then(|c| {
            fangcunge_parse_core::FailureCode::ALL
                .iter()
                .find(|x| x.as_str() == c)
        });
        out.push(ItemView {
            item_seq: row.0,
            file_name: row.1,
            file_path: row.2,
            file_size: row.3,
            result: row.4,
            failure_code: row.5,
            failure_stage: row.6,
            failure_message_key: msg_key.map(|c| c.message_key().to_string()),
            talent_id: row.7.as_ref().map(|b| uuid_str(b)),
            version_id: row.8.as_ref().map(|b| uuid_str(b)),
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 检索
// ---------------------------------------------------------------------------

/// 全文检索（FR-002、AC-34）。
pub fn search_resume(
    state: &AppState,
    keyword: String,
) -> CmdResult<SearchResult> {
    let db = state
        .db
        .lock()
        .map_err(|_| CmdError::internal("数据库锁 poisoned"))?;
    fangcunge_import_engine::search(&db, &keyword).map_err(|e| CmdError::internal(e.to_string()))
}

// ---------------------------------------------------------------------------
// 文案（NFR-37 唯一来源）
// ---------------------------------------------------------------------------

/// 文案视图。
#[derive(Debug, Serialize)]
pub struct MessageView {
    pub key: String,
    pub text: String,
    pub buttons: Vec<String>,
    pub level: String,
    pub what_happened: Option<String>,
    pub what_to_do: Option<String>,
}

/// 取文案（**前端禁止硬编码**，NFR-37）。
pub fn message_get(
    state: &AppState,
    key: String,
    variables: Option<BTreeMap<String, String>>,
) -> CmdResult<MessageView> {
    let msg = state.catalog.get(&key).ok_or_else(|| {
        CmdError::new(
            "message_not_found",
            "validation.internal_error",
            format!("文案键不存在：{key}"),
        )
    })?;

    let vars = variables.unwrap_or_default();
    Ok(MessageView {
        key,
        text: msg.render(&vars),
        buttons: msg.button_list().into_iter().map(str::to_string).collect(),
        level: format!("{:?}", msg.level).to_lowercase(),
        what_happened: msg.what_happened(),
        what_to_do: msg.what_to_do(),
    })
}

/// 全部文案键（前端预加载）。
pub fn message_keys(state: &AppState) -> CmdResult<Vec<String>> {
    Ok(state.catalog.keys().cloned().collect())
}

// ---------------------------------------------------------------------------
// 环境
// ---------------------------------------------------------------------------

/// 应用信息。
#[derive(Debug, Serialize)]
pub struct AppInfo {
    pub version: String,
    pub schema_version: i64,
    pub min_client_version: String,
    pub originals_root: String,
    pub message_count: usize,
}

/// 应用信息。
pub fn app_info(state: &AppState) -> CmdResult<AppInfo> {
    let db = state
        .db
        .lock()
        .map_err(|_| CmdError::internal("数据库锁 poisoned"))?;
    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        schema_version: db.schema_version().unwrap_or(0),
        min_client_version: db.min_client_version().unwrap_or_default(),
        originals_root: state.originals_root.to_string_lossy().to_string(),
        message_count: state.catalog.len(),
    })
}

fn uuid_str(b: &[u8]) -> String {
    let arr: [u8; 16] = b.try_into().unwrap_or([0u8; 16]);
    Uuid::from_bytes(arr).to_string()
}
