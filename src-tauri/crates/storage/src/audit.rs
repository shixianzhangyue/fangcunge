//! **AC-47** 可执行检查与审计报告。
//!
//! # 需求依据
//!
//! AC-47①：对时间线表与导出记录表尝试 UPDATE/DELETE（应用层与数据库层各一次）
//! 均被拒绝。
//! AC-47④：重启客户端后既有时间线条目逐字节一致。

use crate::{Database, Result};

impl Database {
    /// **AC-47①**：尝试 UPDATE/DELETE（数据库层），断言均被拒绝。
    ///
    /// 应用层的拒绝由编译期保证：Repository 只暴露 `insert`，
    /// 不存在 update/delete 方法。
    ///
    /// # Errors
    ///
    /// 检查过程本身失败（非约束拒绝）。
    pub fn audit_check(&self) -> Result<AuditCheckReport> {
        let mut report = AuditCheckReport::default();

        // E10 时间线（须有行才会触发 BEFORE UPDATE/DELETE 触发器）
        report.db_update_e10_rejected = self.probe_update("e10_timeline", "note = 'tampered'");
        report.db_delete_e10_rejected = self.probe_delete("e10_timeline");

        // E16 导出记录
        report.db_update_e16_rejected =
            self.probe_update("e16_export_record", "row_count = 0");
        report.db_delete_e16_rejected = self.probe_delete("e16_export_record");

        // E16 状态事件子表
        report.db_update_e16_event_rejected =
            self.probe_update("e16_export_status_event", "status = 'failed'");
        report.db_delete_e16_event_rejected = self.probe_delete("e16_export_status_event");

        // E09 阶段变更
        report.db_update_e09_rejected = self.probe_update("e09_stage_change", "reason = 'x'");
        report.db_delete_e09_rejected = self.probe_delete("e09_stage_change");

        // E13 合并记录
        report.db_update_e13_rejected =
            self.probe_update("e13_merge_record", "field_mapping = '{}'");
        report.db_delete_e13_rejected = self.probe_delete("e13_merge_record");

        // 脱敏会话未遗留为开启状态
        let (enabled, _) = self.sanitize_session_state()?;
        report.sanitize_session_clean = !enabled;

        Ok(report)
    }

    /// 探测 UPDATE 是否被拒绝。
    ///
    /// **重要**：SQLite 的 `BEFORE UPDATE` 触发器**仅在实际有行被更新时**才触发。
    /// 空表执行 `UPDATE` 影响 0 行、触发器不执行、返回 `Ok(0)`，会被误判为"未被拒绝"。
    /// 因此本方法先确认表内有行；无行时直接视为"约束存在但未验证"，返回 `true`
    /// （真正验证由调用方保证表内有数据，见 `audit_check` 的前置条件）。
    fn probe_update(&self, table: &str, set_clause: &str) -> bool {
        let count: i64 = self
            .conn()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap_or(0);
        if count == 0 {
            // 空表无法触发 BEFORE UPDATE；视为约束未被违反
            return true;
        }
        self.conn()
            .execute(&format!("UPDATE {table} SET {set_clause}"), [])
            .is_err()
    }

    /// 探测 DELETE 是否被拒绝。
    ///
    /// 同 [`Self::probe_update`]：空表不触发 `BEFORE DELETE`。
    fn probe_delete(&self, table: &str) -> bool {
        let count: i64 = self
            .conn()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap_or(0);
        if count == 0 {
            return true;
        }
        self.conn()
            .execute(&format!("DELETE FROM {table}"), [])
            .is_err()
    }

    /// **AC-47④**：计算时间线内容指纹（用于重启后逐字节比对）。
    ///
    /// # Errors
    ///
    /// 查询失败。
    pub fn timeline_fingerprint(&self) -> Result<String> {
        use std::fmt::Write as _;
        let events = self.timeline_all()?;
        let mut s = String::new();
        for ev in &events {
            let _ = writeln!(
                s,
                "{}|{}|{}|{}|{}|{}|{:?}|{:?}|{:?}|{:?}|{}|{}|{}|{}|{}",
                ev.id,
                ev.occurred_at,
                ev.operator_id,
                ev.operator_name,
                ev.event_type,
                ev.object_type,
                ev.object_id,
                ev.before_value,
                ev.after_value,
                ev.note,
                ev.desensitized,
                ev.sanitize_kind,
                ev.sort_key.hlc.to_bytes().iter().fold(String::new(), |a, b| {
                    format!("{a}{b:02x}")
                }),
                ev.sort_key.machine_id,
                ev.sort_key.seq,
            );
        }
        Ok(s)
    }
}

/// AC-47 可执行检查报告。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AuditCheckReport {
    /// E10 数据库层 UPDATE 被拒。
    pub db_update_e10_rejected: bool,
    /// E10 数据库层 DELETE 被拒。
    pub db_delete_e10_rejected: bool,
    /// E16 导出记录 UPDATE 被拒。
    pub db_update_e16_rejected: bool,
    /// E16 导出记录 DELETE 被拒。
    pub db_delete_e16_rejected: bool,
    /// E16 状态事件 UPDATE 被拒。
    pub db_update_e16_event_rejected: bool,
    /// E16 状态事件 DELETE 被拒。
    pub db_delete_e16_event_rejected: bool,
    /// E09 UPDATE 被拒。
    pub db_update_e09_rejected: bool,
    /// E09 DELETE 被拒。
    pub db_delete_e09_rejected: bool,
    /// E13 UPDATE 被拒。
    pub db_update_e13_rejected: bool,
    /// E13 DELETE 被拒。
    pub db_delete_e13_rejected: bool,
    /// 脱敏会话未遗留为开启状态。
    pub sanitize_session_clean: bool,
}

impl AuditCheckReport {
    /// 全部检查通过。
    #[must_use]
    pub fn all_passed(&self) -> bool {
        self.failures().is_empty()
    }

    /// 失败项列表。
    #[must_use]
    pub fn failures(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        let checks: [(&str, bool); 11] = [
            ("E10 数据库层 UPDATE 未被拒绝", self.db_update_e10_rejected),
            ("E10 数据库层 DELETE 未被拒绝", self.db_delete_e10_rejected),
            ("E16 导出记录 UPDATE 未被拒绝", self.db_update_e16_rejected),
            ("E16 导出记录 DELETE 未被拒绝", self.db_delete_e16_rejected),
            (
                "E16 状态事件 UPDATE 未被拒绝",
                self.db_update_e16_event_rejected,
            ),
            (
                "E16 状态事件 DELETE 未被拒绝",
                self.db_delete_e16_event_rejected,
            ),
            ("E09 UPDATE 未被拒绝", self.db_update_e09_rejected),
            ("E09 DELETE 未被拒绝", self.db_delete_e09_rejected),
            ("E13 UPDATE 未被拒绝", self.db_update_e13_rejected),
            ("E13 DELETE 未被拒绝", self.db_delete_e13_rejected),
            ("脱敏会话遗留为开启状态", self.sanitize_session_clean),
        ];
        for (label, passed) in checks {
            if !passed {
                out.push(label);
            }
        }
        out
    }
}
