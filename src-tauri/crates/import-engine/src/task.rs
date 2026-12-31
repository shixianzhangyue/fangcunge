//! 导入任务与条目状态机。
//!
//! 需求依据：SRS V0.5.24 FR-005⑥、AC-68、4.1 E27。

use fangcunge_parse_core::{FailureCode, FailureStage};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 导入方式（FR-005）。
///
/// **仅 `SingleUpload` 须人工确认入库**（AC-32、FR-005⑦）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportMode {
    /// 手动上传单份（**须点击「确认入库」**）。
    SingleUpload,
    /// 批量多选（直接入库）。
    MultiSelect,
    /// 拖拽导入（直接入库）。
    DragDrop,
    /// 文件夹导入（直接入库，递归含子文件夹）。
    Folder,
}

impl ImportMode {
    /// 存储值。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ImportMode::SingleUpload => "single_upload",
            ImportMode::MultiSelect => "multi_select",
            ImportMode::DragDrop => "drag_drop",
            ImportMode::Folder => "folder",
        }
    }

    /// 是否须人工确认入库（FR-005②③⑦、AC-32）。
    #[must_use]
    pub fn requires_confirmation(self) -> bool {
        self == ImportMode::SingleUpload
    }

    /// 从存储值解析。
    #[must_use]
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "single_upload" => Some(ImportMode::SingleUpload),
            "multi_select" => Some(ImportMode::MultiSelect),
            "drag_drop" => Some(ImportMode::DragDrop),
            "folder" => Some(ImportMode::Folder),
            _ => None,
        }
    }
}

/// 任务状态（E27 `status`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    /// 进行中。
    Running,
    /// 已完成（全部成功）。
    Completed,
    /// 部分成功。
    PartiallySucceeded,
    /// 已取消。
    Cancelled,
    /// 中断（应用重启）。
    Interrupted,
}

impl TaskStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            TaskStatus::Running => "running",
            TaskStatus::Completed => "completed",
            TaskStatus::PartiallySucceeded => "partially_succeeded",
            TaskStatus::Cancelled => "cancelled",
            TaskStatus::Interrupted => "interrupted",
        }
    }

    /// 是否为终结态（守恒等式仅在终结时成立，AC-68）。
    #[must_use]
    pub fn is_terminal(self) -> bool {
        !matches!(self, TaskStatus::Running)
    }

    /// 从存储值解析。
    #[must_use]
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "running" => Some(TaskStatus::Running),
            "completed" => Some(TaskStatus::Completed),
            "partially_succeeded" => Some(TaskStatus::PartiallySucceeded),
            "cancelled" => Some(TaskStatus::Cancelled),
            "interrupted" => Some(TaskStatus::Interrupted),
            _ => None,
        }
    }
}

/// 条目结果（E27 `import_item_result.result`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemResult {
    /// 排队中（运行期中间态）。
    Queued,
    /// 解析中（运行期中间态）。
    Parsing,
    /// 成功。
    Success,
    /// 失败。
    Failed,
    /// 重复。
    Duplicate,
    /// 待处理（疑似重复，待人工裁决）。
    Pending,
    /// 取消。
    Cancelled,
    /// 未执行。
    NotExecuted,
}

impl ItemResult {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ItemResult::Queued => "queued",
            ItemResult::Parsing => "parsing",
            ItemResult::Success => "success",
            ItemResult::Failed => "failed",
            ItemResult::Duplicate => "duplicate",
            ItemResult::Pending => "pending",
            ItemResult::Cancelled => "cancelled",
            ItemResult::NotExecuted => "not_executed",
        }
    }

    /// 是否为终态（守恒等式六类之一）。
    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            ItemResult::Success
                | ItemResult::Failed
                | ItemResult::Duplicate
                | ItemResult::Pending
                | ItemResult::Cancelled
                | ItemResult::NotExecuted
        )
    }

    /// 映射到六类计数桶。
    ///
    /// 运行期中间态（Queued / Parsing）不计入六类。
    #[must_use]
    pub fn counter_bucket(self) -> Option<CounterBucket> {
        match self {
            ItemResult::Success => Some(CounterBucket::Success),
            ItemResult::Failed => Some(CounterBucket::Failed),
            ItemResult::Duplicate => Some(CounterBucket::Duplicate),
            ItemResult::Pending => Some(CounterBucket::Pending),
            ItemResult::Cancelled => Some(CounterBucket::Cancelled),
            ItemResult::NotExecuted => Some(CounterBucket::NotExecuted),
            ItemResult::Queued | ItemResult::Parsing => None,
        }
    }

    /// 从存储值解析。
    #[must_use]
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "queued" => Some(ItemResult::Queued),
            "parsing" => Some(ItemResult::Parsing),
            "success" => Some(ItemResult::Success),
            "failed" => Some(ItemResult::Failed),
            "duplicate" => Some(ItemResult::Duplicate),
            "pending" => Some(ItemResult::Pending),
            "cancelled" => Some(ItemResult::Cancelled),
            "not_executed" => Some(ItemResult::NotExecuted),
            _ => None,
        }
    }
}

/// 六类计数桶（AC-68 守恒等式）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterBucket {
    Success,
    Failed,
    Duplicate,
    Pending,
    Cancelled,
    NotExecuted,
}

/// 六类计数（E27 主表）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCounts {
    pub total: i64,
    pub success: i64,
    pub failed: i64,
    pub duplicate: i64,
    pub pending: i64,
    pub cancelled: i64,
    pub not_executed: i64,
}

impl TaskCounts {
    /// 守恒等式（AC-68）：总额 = 六类之和。
    ///
    /// 仅在任务终结时成立；运行期含排队与解析中条目。
    #[must_use]
    pub fn is_conserved(&self) -> bool {
        self.total == self.success + self.failed + self.duplicate + self.pending
            + self.cancelled
            + self.not_executed
    }

    /// 差额（必须为 0）。
    #[must_use]
    pub fn diff(&self) -> i64 {
        self.total
            - (self.success + self.failed + self.duplicate + self.pending
                + self.cancelled
                + self.not_executed)
    }

    /// 运行期差额（含排队与解析中）。
    #[must_use]
    pub fn in_flight(&self) -> i64 {
        self.diff()
    }

    /// 按条目结果累加计数。
    pub fn add(&mut self, r: ItemResult) {
        match r.counter_bucket() {
            Some(CounterBucket::Success) => self.success += 1,
            Some(CounterBucket::Failed) => self.failed += 1,
            Some(CounterBucket::Duplicate) => self.duplicate += 1,
            Some(CounterBucket::Pending) => self.pending += 1,
            Some(CounterBucket::Cancelled) => self.cancelled += 1,
            Some(CounterBucket::NotExecuted) => self.not_executed += 1,
            None => {}
        }
    }

    /// 从条目结果列表重算。
    #[must_use]
    pub fn from_results(total: i64, results: &[ItemResult]) -> Self {
        let mut c = TaskCounts {
            total,
            ..Default::default()
        };
        for r in results {
            c.add(*r);
        }
        c
    }
}

/// 导入条目（`import_item_result`）。
#[derive(Debug, Clone)]
pub struct ImportItem {
    /// 条目 ID。
    pub id: Uuid,
    /// 所属任务 ID。
    pub task_id: Uuid,
    /// 条目序号（任务内唯一）。
    pub item_seq: i64,
    /// 源文件名。
    pub file_name: String,
    /// 源文件路径快照（重试时据此提示文件已移动）。
    pub file_path_snapshot: String,
    /// 文件大小（字节）。
    pub file_size: i64,
    /// 文件 SHA-256（计算完成前为空）。
    pub file_checksum: Option<String>,
    /// 条目级幂等键（任务ID + 条目序号 + 文件哈希，FR-005⑤）。
    pub item_idempotency_key: String,
    /// 结果。
    pub result: ItemResult,
    /// 失败阶段。
    pub failure_stage: Option<FailureStage>,
    /// 失败代码（映射 NFR-37 文案键）。
    pub failure_code: Option<FailureCode>,
    /// 关联人才 ID（成功时非空）。
    pub talent_id: Option<Uuid>,
    /// 关联简历版本 ID（成功时非空）。
    pub version_id: Option<Uuid>,
    /// 关联待处理事项 ID（`pending` 时非空）。
    pub pending_item_id: Option<Uuid>,
    /// 重试次数。
    pub retry_count: i64,
    /// 最近重试时间。
    pub last_retry_at: Option<i64>,
    /// 处理完成时间。
    pub processed_at: Option<i64>,
    /// 排序键。
    pub sort_key: fangcunge_core_idgen::SortKey,
}

impl ImportItem {
    /// 构造条目级幂等键（FR-005⑤）。
    ///
    /// 格式：`{task_id}:{item_seq}:{file_hash}`。
    #[must_use]
    pub fn make_idempotency_key(task_id: Uuid, item_seq: i64, file_hash: &str) -> String {
        format!("{task_id}:{item_seq}:{file_hash}")
    }

    /// 面向用户的失败文案键。
    #[must_use]
    pub fn failure_message_key(&self) -> Option<&'static str> {
        self.failure_code.map(FailureCode::message_key)
    }
}

/// 导入任务（E27 `import_task`）。
#[derive(Debug, Clone)]
pub struct ImportTask {
    /// 任务 ID。
    pub id: Uuid,
    /// 导入方式。
    pub mode: ImportMode,
    /// 开始时间。
    pub started_at: i64,
    /// 结束时间（进行中为空）。
    pub ended_at: Option<i64>,
    /// 六类计数。
    pub counts: TaskCounts,
    /// 状态。
    pub status: TaskStatus,
    /// 批次幂等键。
    pub batch_idempotency_key: String,
    /// 重试关联的原任务 ID（NFR-04）。
    pub retry_of_task_id: Option<Uuid>,
    /// 备注。
    pub note: Option<String>,
    /// 排序键。
    pub sort_key: fangcunge_core_idgen::SortKey,
    /// 发起人 ID。
    pub created_by_id: Uuid,
    /// 发起人显示名快照。
    pub created_by_name: String,
}

impl ImportTask {
    /// 校验守恒等式（AC-68）。
    ///
    /// # Errors
    ///
    /// 终结态任务差额不为 0 时返回错误。
    pub fn verify_conservation(&self) -> crate::Result<()> {
        if !self.status.is_terminal() {
            return Ok(()); // 运行期允许含排队与解析中
        }
        if !self.counts.is_conserved() {
            return Err(crate::ImportError::Conservation(format!(
                "任务 {} 守恒被破坏：total={} 但六类和={}（差额 {}）",
                self.id,
                self.counts.total,
                self.counts.total - self.counts.diff(),
                self.counts.diff()
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conservation_holds_for_terminal_task() {
        let counts = TaskCounts {
            total: 10,
            success: 6,
            failed: 2,
            duplicate: 1,
            pending: 1,
            cancelled: 0,
            not_executed: 0,
        };
        assert!(counts.is_conserved());
        assert_eq!(counts.diff(), 0);
    }

    #[test]
    fn conservation_violated_detected() {
        let counts = TaskCounts {
            total: 10,
            success: 3,
            ..Default::default()
        };
        assert!(!counts.is_conserved());
        assert_eq!(counts.diff(), 7);
    }

    #[test]
    fn in_flight_counts_queued_and_parsing() {
        // 运行期：总额 10，六类记了 7，剩 3 在排队/解析中
        let counts = TaskCounts {
            total: 10,
            success: 5,
            failed: 2,
            ..Default::default()
        };
        assert_eq!(counts.in_flight(), 3);
    }

    #[test]
    fn only_single_upload_requires_confirmation() {
        assert!(ImportMode::SingleUpload.requires_confirmation());
        assert!(!ImportMode::MultiSelect.requires_confirmation());
        assert!(!ImportMode::DragDrop.requires_confirmation());
        assert!(!ImportMode::Folder.requires_confirmation());
    }

    #[test]
    fn intermediate_states_have_no_bucket() {
        assert!(ItemResult::Queued.counter_bucket().is_none());
        assert!(ItemResult::Parsing.counter_bucket().is_none());
        assert!(!ItemResult::Queued.is_terminal());
        assert!(ItemResult::Success.is_terminal());
    }

    #[test]
    fn idempotency_key_is_stable() {
        let t = Uuid::nil();
        let k1 = ImportItem::make_idempotency_key(t, 3, "abc");
        let k2 = ImportItem::make_idempotency_key(t, 3, "abc");
        assert_eq!(k1, k2);
        assert!(k1.contains(":3:"));
    }

    #[test]
    fn counts_from_results() {
        let results = vec![
            ItemResult::Success,
            ItemResult::Success,
            ItemResult::Failed,
            ItemResult::Duplicate,
            ItemResult::Queued, // 不计入六类
        ];
        let c = TaskCounts::from_results(5, &results);
        assert_eq!(c.success, 2);
        assert_eq!(c.failed, 1);
        assert_eq!(c.duplicate, 1);
        assert_eq!(c.in_flight(), 1);
    }
}
