//! 导入引擎错误类型。

use fangcunge_parse_core::FailureCode;

/// 导入错误。
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// 存储层错误。
    #[error("存储错误：{0}")]
    Storage(#[from] fangcunge_storage::StorageError),

    /// 解析错误（已分类到九类失败）。
    #[error("解析失败：{0}")]
    Parse(#[from] fangcunge_parse_core::ParseError),

    /// ID 生成错误。
    #[error("ID 生成失败：{0}")]
    Idgen(#[from] fangcunge_core_idgen::IdgenError),

    /// IO 错误。
    #[error("IO 错误：{0}")]
    Io(#[from] std::io::Error),

    /// 数据库错误。
    #[error("数据库错误：{0}")]
    Db(#[from] rusqlite::Error),

    /// 序列化错误。
    #[error("序列化失败：{0}")]
    Json(#[from] serde_json::Error),

    /// 守恒等式被破坏（AC-68）。
    #[error("守恒等式被破坏：{0}")]
    Conservation(String),

    /// 状态机非法转移。
    #[error("非法状态转移：{0}")]
    InvalidTransition(String),

    /// 预览会话不存在或已过期（AC-32）。
    #[error("预览会话不存在或已丢弃：{0}")]
    PreviewNotFound(String),

    /// 任务不存在。
    #[error("导入任务不存在：{0}")]
    TaskNotFound(String),

    /// 源文件不可用（重试时文件已移动/删除）。
    #[error("源文件不可用：{0}")]
    SourceUnavailable(String),

    /// 参数非法。
    #[error("参数非法：{0}")]
    InvalidArgument(String),

    /// 内部错误。
    #[error("内部错误：{0}")]
    Internal(String),
}

impl ImportError {
    /// 是否为「源文件不可用」（重试场景须明确提示，FR-005⑤）。
    #[must_use]
    pub fn is_source_unavailable(&self) -> bool {
        match self {
            ImportError::SourceUnavailable(_) => true,
            ImportError::Parse(e) => e.code() == FailureCode::SourceUnavailable,
            _ => false,
        }
    }

    /// 对应的失败代码（用于失败清单）。
    #[must_use]
    pub fn failure_code(&self) -> Option<FailureCode> {
        match self {
            ImportError::Parse(e) => Some(e.code()),
            ImportError::SourceUnavailable(_) => Some(FailureCode::SourceUnavailable),
            ImportError::Io(_) => Some(FailureCode::SourceUnavailable),
            _ => None,
        }
    }
}

/// 导入引擎结果类型。
pub type Result<T> = std::result::Result<T, ImportError>;
