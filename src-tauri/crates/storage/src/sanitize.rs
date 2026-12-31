//! 脱敏豁免通道（唯一）。
//!
//! # 需求依据
//!
//! - **NFR-12⑤**：豁免仅两项——彻底删除级联脱敏（FR-053）与备注作废脱敏
//!   （仅备注原文）；仅系统脱敏流程可改写可识别字段并写入脱敏标记，
//!   同时须追加对应脱敏事件；该豁免路径不开放给任何界面或常规接口。
//! - **AC-47⑤**：脱敏豁免校验——执行彻底删除后，仅可识别字段被匿名化、
//!   操作类型与时间戳保留、已追加「彻底删除级联脱敏」事件；备注作废时仅备注
//!   原文被脱敏、追加作废事件、其他字段不变，且除两项系统流程外的任何路径
//!   均无法改写时间线。
//! - **4.3 第 4 条**：时间线只增，例外仅两项脱敏。
//!
//! # 流程（单事务）
//!
//! 1. 置位 `sanitize_session`（`enabled = 1` + `kind`）
//! 2. 调用 `mutate` 执行白名单列改写
//! 3. **必须追加**对应脱敏事件（缺失则回滚）
//! 4. 复位 `sanitize_session`
//! 5. 提交
//!
//! # 白名单列
//!
//! | 允许改写 | 永不可改 |
//! |---|---|
//! | `before_value`、`after_value`、`note`、`desensitized`、`sanitize_kind` | `id`、`occurred_at`、`operator_id`、`operator_name`、`event_type`、`object_type`、`hlc`、`machine_id`、`seq` |
//!
//! `object_id` 仅在 `cascade_delete` 时允许置 NULL。

use rusqlite::Transaction;

use crate::{now_ms, Database, Result, StorageError};

/// 脱敏类型（仅两个系统流程）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SanitizeKind {
    /// 彻底删除级联脱敏（FR-053）。
    CascadeDelete,
    /// 备注作废脱敏（仅备注原文）。
    NoteVoid,
}

impl SanitizeKind {
    /// 数据库存储值。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CascadeDelete => "cascade_delete",
            Self::NoteVoid => "note_void",
        }
    }

    /// 对应的时间线事件类型。
    #[must_use]
    pub const fn event_type(self) -> &'static str {
        match self {
            Self::CascadeDelete => "sanitize_cascade_delete",
            Self::NoteVoid => "sanitize_note_void",
        }
    }
}

impl Database {
    /// 执行脱敏改写（唯一豁免通道）。
    ///
    /// # Errors
    ///
    /// - `mutate` 失败 → 回滚
    /// - 脱敏事件缺失 → [`StorageError::MissingSanitizeEvent`] + 回滚
    /// - 白名单外列被改写 → 触发器拒绝 + 回滚
    pub fn sanitize_in_transaction<F>(&mut self, kind: SanitizeKind, mutate: F) -> Result<()>
    where
        F: FnOnce(&Transaction<'_>) -> Result<()>,
    {
        // 先记录改写前的事件数，用于判断是否真的追加了脱敏事件
        let before_count: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM e10_timeline WHERE event_type = ?1",
            [kind.event_type()],
            |r| r.get(0),
        )?;

        let tx = self.conn_mut().transaction()?;

        // 1. 置位会话标记
        tx.execute(
            "UPDATE sanitize_session SET enabled = 1, kind = ?1, started_at = ?2 WHERE id = 1",
            rusqlite::params![kind.as_str(), now_ms()],
        )?;

        // 2. 执行改写
        let mutate_result = mutate(&tx);

        // 3. 校验脱敏事件已追加（无论改写成败都校验）
        let after_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM e10_timeline WHERE event_type = ?1",
            [kind.event_type()],
            |r| r.get(0),
        )?;

        match mutate_result {
            Err(e) => {
                drop(tx);
                self.reset_sanitize_session();
                return Err(e);
            }
            Ok(()) => {
                if after_count <= before_count {
                    drop(tx);
                    self.reset_sanitize_session();
                    return Err(StorageError::MissingSanitizeEvent(format!(
                        "脱敏改写未追加 {} 事件，事务已回滚",
                        kind.event_type()
                    )));
                }
            }
        }

        // 4. 复位会话标记（同一事务内）
        tx.execute(
            "UPDATE sanitize_session SET enabled = 0, kind = NULL, started_at = 0 WHERE id = 1",
            [],
        )?;

        // 5. 提交
        tx.commit()?;
        Ok(())
    }

    /// 复位脱敏会话标记（异常路径兜底）。
    fn reset_sanitize_session(&self) {
        let _ = self.conn().execute(
            "UPDATE sanitize_session SET enabled = 0, kind = NULL, started_at = 0 WHERE id = 1",
            [],
        );
    }

    /// 当前脱敏会话状态 `(enabled, kind)`。
    ///
    /// # Errors
    ///
    /// 查询失败。
    pub fn sanitize_session_state(&self) -> Result<(bool, Option<String>)> {
        let (enabled, kind): (i64, Option<String>) = self.conn().query_row(
            "SELECT enabled, kind FROM sanitize_session WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((enabled != 0, kind))
    }
}
