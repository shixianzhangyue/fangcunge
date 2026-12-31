//! 存储层错误定义。

use thiserror::Error;

/// 存储层错误。
#[derive(Debug, Error)]
pub enum StorageError {
    /// SQLite 错误。
    #[error("SQLite 错误：{0}")]
    Sqlite(#[from] rusqlite::Error),

    /// IO 错误。
    #[error("IO 错误：{0}")]
    Io(#[from] std::io::Error),

    /// 只追加约束被违反（DB 层触发器拒绝）。
    #[error("只追加约束：{0}")]
    AppendOnly(String),

    /// 脱敏会话状态非法。
    #[error("脱敏会话非法：{0}")]
    SanitizeSession(String),

    /// 模式版本不兼容（不得降级打开）。
    #[error("模式版本不兼容：库内 {db_schema}，本客户端支持 {client_schema}；{hint}")]
    SchemaMismatch {
        /// 库内模式版本。
        db_schema: i64,
        /// 本客户端支持的模式版本。
        client_schema: i64,
        /// 处置建议。
        hint: String,
    },

    /// 脱敏事件缺失（改写事务必须追加事件）。
    #[error("脱敏事件缺失：{0}")]
    MissingSanitizeEvent(String),

    /// 事件类型不在 FR-043 目录内。
    #[error("事件类型不在 FR-043 目录内：{0}")]
    UnknownEventType(String),

    /// JSON 错误。
    #[error("JSON 错误：{0}")]
    Json(#[from] serde_json::Error),
}

impl StorageError {
    /// 判断是否为只追加约束错误。
    #[must_use]
    pub fn is_append_only(&self) -> bool {
        match self {
            Self::AppendOnly(_) => true,
            Self::Sqlite(rusqlite::Error::SqliteFailure(_, Some(msg))) => {
                msg.contains("append-only")
                    || msg.contains("immutable column")
                    || msg.contains("sanitize")
            }
            _ => false,
        }
    }

    /// 判断是否为脱敏约束错误。
    #[must_use]
    pub fn is_sanitize_violation(&self) -> bool {
        match self {
            Self::SanitizeSession(_) | Self::MissingSanitizeEvent(_) => true,
            Self::Sqlite(rusqlite::Error::SqliteFailure(_, Some(msg))) => msg.contains("sanitize"),
            _ => false,
        }
    }
}

/// 存储层结果。
pub type Result<T> = std::result::Result<T, StorageError>;
