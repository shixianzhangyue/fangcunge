//! 存储层数据模型（对应数据字典 V1.0）。
//!
//! # 通用约定
//!
//! - 主键：UUIDv7（`BLOB(16)`）
//! - 排序键：`(hlc, machine_id, seq)`
//! - 操作人：`operator_id` + `operator_name` 双字段（Q-D5）

use fangcunge_core_idgen::SortKey;
use uuid::Uuid;

/// 时间线事件（E10，只追加）。
///
/// 依据：4.1 E10、FR-043 事件类型目录、NFR-12。
#[derive(Debug, Clone)]
pub struct TimelineEvent {
    /// 事件 ID（UUIDv7）。
    pub id: Uuid,
    /// 事件时间（UTC 毫秒，**不可变**）。
    pub occurred_at: i64,
    /// 操作人 ID → E01。
    pub operator_id: Uuid,
    /// 操作人显示名快照（冗余，Q-D5）。
    pub operator_name: String,
    /// 事件类型（必须在 FR-043 目录内 58 个类型中）。
    pub event_type: String,
    /// 对象类型（19 值枚举）。
    pub object_type: String,
    /// 对象稳定 ID（脱敏后可为 NULL）。
    pub object_id: Option<Uuid>,
    /// 变更前值（JSON，可含 PII）。
    pub before_value: Option<String>,
    /// 变更后值（JSON，可含 PII）。
    pub after_value: Option<String>,
    /// 备注。
    pub note: Option<String>,
    /// 脱敏标记。
    pub desensitized: bool,
    /// 脱敏类型（none / cascade_delete / note_void）。
    pub sanitize_kind: String,
    /// 排序键。
    pub sort_key: SortKey,
}

/// 导出记录（E16，只追加）。
///
/// 依据：4.1 E16「永久保存、不可删除」、AC-43、NFR-33。
#[derive(Debug, Clone)]
pub struct ExportRecord {
    /// 记录 ID。
    pub id: Uuid,
    /// 导出类型（word / original / excel）。
    pub export_type: String,
    /// 导出范围描述。
    pub scope: String,
    /// 范围类型（filtered_all / selected / all / recycle_bin）。
    pub scope_kind: String,
    /// 字段清单（JSON 有序数组）。
    pub field_list: String,
    /// 发起时间（**不可变**）。
    pub started_at: i64,
    /// 发起人 ID。
    pub operator_id: Uuid,
    /// 发起人显示名快照。
    pub operator_name: String,
    /// 导出文件路径。
    pub file_path: String,
    /// 条数。
    pub row_count: i64,
    /// 导出模式（normal / informed）。
    pub export_mode: String,
    /// 知情导出原因（informed 时必填）。
    pub informed_reason: Option<String>,
    /// 目标目录规范化真实路径快照。
    pub target_dir_snapshot: String,
    /// Word 模板 ID。
    pub template_id: Option<Uuid>,
    /// 排序键。
    pub sort_key: SortKey,
}

/// 导出状态事件（E16 子记录，只追加）。
///
/// 依据：4.1 E16「状态以追加事件表达，记录本身只增不改」。
#[derive(Debug, Clone)]
pub struct ExportStatusEvent {
    /// 事件 ID。
    pub id: Uuid,
    /// 关联导出记录。
    pub export_id: Uuid,
    /// 状态（running / succeeded / partially_succeeded / failed / cancelled）。
    pub status: String,
    /// 成功条数。
    pub succeeded_count: i64,
    /// 失败条数。
    pub failed_count: i64,
    /// 失败清单（JSON）。
    pub failure_list: Option<String>,
    /// 事件时间。
    pub occurred_at: i64,
    /// 排序键。
    pub sort_key: SortKey,
}

/// 合并记录（E13，只追加，撤销状态四列例外）。
///
/// 依据：4.1 E13「不可删除」、Q-D6。
#[derive(Debug, Clone)]
pub struct MergeRecord {
    /// 记录 ID。
    pub id: Uuid,
    /// 合并时间（**不可变**）。
    pub merged_at: i64,
    /// 操作人 ID。
    pub operator_id: Uuid,
    /// 操作人显示名快照。
    pub operator_name: String,
    /// 主记录（保留）。
    pub primary_talent_id: Uuid,
    /// 并入记录。
    pub merged_talent_id: Uuid,
    /// 字段对照（JSON）。
    pub field_mapping: String,
    /// 数据迁移清单（JSON）。
    pub migration_manifest: String,
    /// 合并期起点（= `merged_at`）。
    pub merge_period_started_at: i64,
    /// 排序键。
    pub sort_key: SortKey,
}

/// 删除墓碑（E29）。
///
/// 依据：4.1 E29「不含任何个人信息」、FR-053⑥、AC-69。
#[derive(Debug, Clone)]
pub struct Tombstone {
    /// 墓碑 ID。
    pub id: Uuid,
    /// 原人才全局 UUID。
    pub original_talent_id: Uuid,
    /// 随机匿名标识（不可反推原身份）。
    pub anonymous_label: String,
    /// 删除时间。
    pub deleted_at: i64,
    /// 来源机器。
    pub source_machine_id: Uuid,
    /// 排序键。
    pub sort_key: SortKey,
}
