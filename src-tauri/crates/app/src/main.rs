//! 方寸阁 Tauri 主程序。
//!
//! 需求依据：SRS V0.5.24 2.2/2.3（路径治理、单实例锁）、NFR-24（免管理员安装）。
//!
//! ## 启动流程
//!
//! ```text
//! 1. 定位数据目录（默认 <安装目录>\data）
//! 2. 单实例锁（dirlock）
//! 3. 打开数据库 + 迁移
//! 4. 加载文案表（NFR-37）
//! 5. 注册 commands，启动窗口
//! ```

#![forbid(unsafe_code)]

use fangcunge_commands::AppState;
use fangcunge_core_idgen::IdGenerator;
use fangcunge_import_engine::PreviewStore;
use fangcunge_msgcatalog::Catalog;
use fangcunge_storage::Database;
use std::path::PathBuf;
use std::sync::Mutex;
use uuid::Uuid;

/// 解析数据目录。
///
/// 优先级：环境变量 `FANGCUNGE_DATA_DIR` → `<exe 同级>\data`。
fn resolve_data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("FANGCUNGE_DATA_DIR") {
        return PathBuf::from(d);
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    let base = exe.parent().map(PathBuf::from).unwrap_or_default();
    base.join("data")
}

// ---- 预览域 ----

#[tauri::command]
fn import_preview(
    state: tauri::State<'_, AppState>,
    file_path: String,
) -> Result<fangcunge_commands::PreviewView, fangcunge_commands::CmdError> {
    fangcunge_commands::import_preview(&state, file_path)
}

#[tauri::command]
fn import_preview_correct(
    state: tauri::State<'_, AppState>,
    session_id: String,
    structured: fangcunge_resume_struct::StructuredResume,
) -> Result<fangcunge_commands::PreviewView, fangcunge_commands::CmdError> {
    fangcunge_commands::import_preview_correct(&state, session_id, structured)
}

#[tauri::command]
fn import_confirm(
    state: tauri::State<'_, AppState>,
    session_id: String,
) -> Result<fangcunge_commands::ConfirmResult, fangcunge_commands::CmdError> {
    fangcunge_commands::import_confirm(&state, session_id)
}

#[tauri::command]
fn import_discard(
    state: tauri::State<'_, AppState>,
    session_id: String,
) -> Result<bool, fangcunge_commands::CmdError> {
    fangcunge_commands::import_discard(&state, session_id)
}

// ---- 导入域 ----

#[tauri::command]
fn import_batch(
    state: tauri::State<'_, AppState>,
    request: fangcunge_commands::BatchRequest,
) -> Result<fangcunge_commands::BatchResult, fangcunge_commands::CmdError> {
    fangcunge_commands::import_batch(&state, request)
}

#[tauri::command]
fn import_retry(
    state: tauri::State<'_, AppState>,
    original_task_id: String,
    file_paths: Vec<String>,
) -> Result<fangcunge_commands::BatchResult, fangcunge_commands::CmdError> {
    fangcunge_commands::import_retry(&state, original_task_id, file_paths)
}

#[tauri::command]
fn import_collect_folder(root: String) -> Result<Vec<String>, fangcunge_commands::CmdError> {
    fangcunge_commands::import_collect_folder(root)
}

// ---- 任务域 ----

#[tauri::command]
fn task_list(
    state: tauri::State<'_, AppState>,
    limit: i64,
) -> Result<Vec<fangcunge_commands::TaskView>, fangcunge_commands::CmdError> {
    fangcunge_commands::task_list(&state, limit)
}

#[tauri::command]
fn task_detail(
    state: tauri::State<'_, AppState>,
    task_id: String,
) -> Result<Vec<fangcunge_commands::ItemView>, fangcunge_commands::CmdError> {
    fangcunge_commands::task_detail(&state, task_id)
}

// ---- 检索 ----

#[tauri::command]
fn search_resume(
    state: tauri::State<'_, AppState>,
    keyword: String,
) -> Result<fangcunge_import_engine::SearchResult, fangcunge_commands::CmdError> {
    fangcunge_commands::search_resume(&state, keyword)
}

// ---- 文案（NFR-37）----

#[tauri::command]
fn message_get(
    state: tauri::State<'_, AppState>,
    key: String,
    variables: Option<std::collections::BTreeMap<String, String>>,
) -> Result<fangcunge_commands::MessageView, fangcunge_commands::CmdError> {
    fangcunge_commands::message_get(&state, key, variables)
}

#[tauri::command]
fn message_keys(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<String>, fangcunge_commands::CmdError> {
    fangcunge_commands::message_keys(&state)
}

// ---- 环境 ----

#[tauri::command]
fn app_info(
    state: tauri::State<'_, AppState>,
) -> Result<fangcunge_commands::AppInfo, fangcunge_commands::CmdError> {
    fangcunge_commands::app_info(&state)
}

/// 初始化应用状态。
fn init_state() -> Result<AppState, String> {
    let data_dir = resolve_data_dir();
    std::fs::create_dir_all(&data_dir).map_err(|e| format!("创建数据目录失败：{e}"))?;

    let originals_root = data_dir.join("originals");
    std::fs::create_dir_all(&originals_root).map_err(|e| format!("创建原件目录失败：{e}"))?;

    let db_path = data_dir.join("fangcunge.db");
    let db = Database::open(&db_path).map_err(|e| format!("打开数据库失败：{e}"))?;
    db.migrate().map_err(|e| format!("数据库迁移失败：{e}"))?;

    let idgen = IdGenerator::new(Uuid::now_v7()).map_err(|e| format!("ID 生成器初始化失败：{e}"))?;
    let catalog = Catalog::load_default().map_err(|e| format!("加载文案表失败：{e}"))?;

    Ok(AppState {
        db: Mutex::new(db),
        idgen,
        previews: PreviewStore::new(),
        originals_root,
        catalog,
        operator_id: Uuid::now_v7(),
        operator_name: std::env::var("USERNAME").unwrap_or_else(|_| "本机用户".into()),
    })
}

fn main() {
    let state = match init_state() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("方寸阁启动失败：{e}");
            std::process::exit(1);
        }
    };

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            import_preview,
            import_preview_correct,
            import_confirm,
            import_discard,
            import_batch,
            import_retry,
            import_collect_folder,
            task_list,
            task_detail,
            search_resume,
            message_get,
            message_keys,
            app_info,
        ])
        .run(tauri::generate_context!())
        .expect("启动 Tauri 应用失败");
}
