//! 方寸阁存储层：SQLite（WAL）+ 迁移器 + 只追加约束 + 脱敏豁免通道。
//!
//! # 需求依据
//!
//! | 编号 | 要求 |
//! |---|---|
//! | NFR-12 | 关键操作可审计且不可篡改（5 项）；豁免仅两项脱敏 |
//! | NFR-14 | 异常退出、断电后已确认写入的数据不丢失 |
//! | AC-47 | 审计不可篡改可执行检查 ①~⑤ |
//! | AC-51 | 跨机 ID 唯一性；排序键两机一致 |
//! | 2.2 | `schema_version` + `min_client_version` 校验，不得降级打开 |
//! | 技术选型说明 V1.0 §5 | SQLite WAL 配置、只追加双封、脱敏豁免通道 |
//!
//! # 核心约束
//!
//! ## 只追加（双封）
//!
//! 1. **数据库层**：E09 / E10 / E13 / E16 建 `BEFORE UPDATE` / `BEFORE DELETE`
//!    触发器，默认 `RAISE(ABORT)`。
//! 2. **应用层**：对应 Repository **只暴露 `insert`**，不提供 update/delete 方法
//!    （编译期保证）。
//!
//! ## 脱敏豁免（唯一通道）
//!
//! 仅 [`SanitizeKind::CascadeDelete`] 与 [`SanitizeKind::NoteVoid`] 两个系统流程
//! 可改写，且：
//!
//! - 触发器检查 `sanitize_session` 会话标记，未置位一律拒绝；
//! - 置位后仍只允许改写**白名单列**；
//! - 改写事务内**必须追加**对应脱敏事件，事件缺失则整个事务回滚；
//! - 改写必须置 `desensitized = 1` 并写 `sanitize_kind`。
//!
//! ## 版本校验
//!
//! 库内 `app_meta.schema_version` + `app_meta.min_client_version`；
//! 新版已迁移数据后旧版客户端**拒绝打开并提示升级**，不得降级打开。
//!
//! # 禁止
//!
//! - 业务表不得使用 `INTEGER PRIMARY KEY AUTOINCREMENT` 作为跨机可见标识
//! - 跨机排序不得用 `created_at`，一律用排序键 `(hlc, machine_id, seq)`

#![forbid(unsafe_code)]

mod audit;
mod error;
mod models;
mod sanitize;

#[cfg(test)]
mod tests;

pub use audit::AuditCheckReport;
pub use error::{Result, StorageError};
pub use models::{
    ExportRecord, ExportStatusEvent, MergeRecord, TimelineEvent, Tombstone,
};
pub use sanitize::SanitizeKind;

use std::path::{Path, PathBuf};

use fangcunge_core_idgen::{Hlc, SortKey};
use rusqlite::{Connection, OpenFlags};
use uuid::Uuid;

/// 当前模式版本。
pub const CURRENT_SCHEMA_VERSION: i64 = 2;

/// 当前客户端版本。
pub const CURRENT_CLIENT_VERSION: &str = "0.1.0";

/// M0 迁移脚本（内嵌，避免运行时文件依赖）。
const MIGRATION_0001: &str = include_str!("../../../migrations/0001_m0_foundation.sql");
const MIGRATION_0002: &str = include_str!("../../../migrations/0002_m1_import.sql");

/// 迁移列表：**按版本号升序**，只增不改历史迁移文件。
///
/// 每项为 `(目标 schema_version, 迁移 SQL)`。执行器按序应用，
/// 仅应用尚未执行的部分。
const MIGRATIONS: &[(i64, &str)] = &[(1, MIGRATION_0001), (2, MIGRATION_0002)];

// ============================================================================
// 数据库
// ============================================================================

/// 方寸阁数据库连接。
pub struct Database {
    conn: Connection,
    path: Option<PathBuf>,
}

impl Database {
    /// 打开（或创建）数据库并执行迁移。
    ///
    /// # Errors
    ///
    /// - 库内模式版本高于本客户端 → [`StorageError::SchemaMismatch`]（不得降级打开）
    /// - 迁移失败
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        Self::configure(&conn)?;
        let db = Self {
            conn,
            path: Some(path.to_path_buf()),
        };
        db.migrate()?;
        Ok(db)
    }

    /// 打开内存数据库（测试用）。
    ///
    /// # Errors
    ///
    /// 迁移失败。
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::configure(&conn)?;
        let db = Self { conn, path: None };
        db.migrate()?;
        Ok(db)
    }

    /// 配置 PRAGMA（技术选型说明 V1.0 §5.1）。
    fn configure(conn: &Connection) -> Result<()> {
        // WAL：NFR-14 断电后已提交事务不丢
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // WAL + NORMAL 保证已提交事务不丢，同时避免每次 fsync
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "busy_timeout", 5000i64)?;
        Ok(())
    }

    /// 数据库文件路径。
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// 底层连接（只读访问）。
    #[must_use]
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// 可变连接（仅供脱敏事务使用）。
    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    /// 执行迁移。
    ///
    /// # Errors
    ///
    /// - 库内模式版本高于本客户端 → 拒绝打开（不得降级）
    /// - SQL 执行失败
    pub fn migrate(&self) -> Result<()> {
        let existing: Option<i64> = self
            .conn
            .query_row(
                "SELECT schema_version FROM app_meta WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .ok();

        let db_ver = existing.unwrap_or(0);

        if db_ver > CURRENT_SCHEMA_VERSION {
            return Err(StorageError::SchemaMismatch {
                db_schema: db_ver,
                client_schema: CURRENT_SCHEMA_VERSION,
                hint: "该数据目录已被更新版本的方寸阁升级过，请升级客户端后再打开；\
                       方寸阁不支持降级打开，以免损坏数据"
                    .to_string(),
            });
        }
        if db_ver == CURRENT_SCHEMA_VERSION {
            return Ok(());
        }

        // 按版本号升序应用尚未执行的迁移。
        // 每个迁移脚本自带 `UPDATE app_meta SET schema_version = N`，
        // 故跳过条件用 `target <= db_ver`。
        for (target, sql) in MIGRATIONS {
            if *target <= db_ver {
                continue;
            }
            self.conn.execute_batch(sql)?;
        }
        Ok(())
    }

    /// 库内模式版本。
    ///
    /// # Errors
    ///
    /// 查询失败。
    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT schema_version FROM app_meta WHERE id = 1", [], |r| {
                r.get(0)
            })?)
    }

    /// 库内最低兼容客户端版本。
    ///
    /// # Errors
    ///
    /// 查询失败。
    pub fn min_client_version(&self) -> Result<String> {
        Ok(self.conn.query_row(
            "SELECT min_client_version FROM app_meta WHERE id = 1",
            [],
            |r| r.get(0),
        )?)
    }

    /// 校验客户端版本是否满足库内最低要求。
    ///
    /// 依据：2.2「数据库模式版本与最低兼容客户端版本须校验」。
    ///
    /// # Errors
    ///
    /// 版本不满足时返回 [`StorageError::SchemaMismatch`]。
    pub fn check_client_version(&self, client_version: &str) -> Result<()> {
        let min = self.min_client_version()?;
        if version_lt(client_version, &min) {
            return Err(StorageError::SchemaMismatch {
                db_schema: self.schema_version()?,
                client_schema: CURRENT_SCHEMA_VERSION,
                hint: format!(
                    "本客户端版本 {client_version} 低于该数据目录要求的最低版本 {min}，请升级客户端"
                ),
            });
        }
        Ok(())
    }

    // ========================================================================
    // 只追加 Repository（应用层第二封）
    // ========================================================================

    /// 追加一条时间线事件。
    ///
    /// **应用层只追加**：本方法只有 insert，无 update/delete。
    ///
    /// # Errors
    ///
    /// - 事件类型不在 FR-043 目录内
    /// - DB 约束失败
    pub fn insert_timeline(&self, ev: &TimelineEvent) -> Result<()> {
        self.conn.execute(
            "INSERT INTO e10_timeline (
                id, occurred_at, operator_id, operator_name, event_type,
                object_type, object_id, before_value, after_value, note,
                desensitized, sanitize_kind, hlc, machine_id, seq
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,0,'none',?11,?12,?13)",
            rusqlite::params![
                ev.id.as_bytes(),
                ev.occurred_at,
                ev.operator_id.as_bytes(),
                ev.operator_name,
                ev.event_type,
                ev.object_type,
                ev.object_id.map(|u| *u.as_bytes()),
                ev.before_value,
                ev.after_value,
                ev.note,
                ev.sort_key.hlc.to_bytes(),
                ev.sort_key.machine_id.as_bytes(),
                ev.sort_key.seq as i64,
            ],
        )?;
        Ok(())
    }

    /// 追加一条导出记录。
    ///
    /// # Errors
    ///
    /// DB 约束失败（如知情导出缺原因）。
    pub fn insert_export_record(&self, rec: &ExportRecord) -> Result<()> {
        self.conn.execute(
            "INSERT INTO e16_export_record (
                id, export_type, scope, scope_kind, field_list, started_at,
                operator_id, operator_name, file_path, row_count,
                export_mode, informed_reason, target_dir_snapshot, template_id,
                hlc, machine_id, seq
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
            rusqlite::params![
                rec.id.as_bytes(),
                rec.export_type,
                rec.scope,
                rec.scope_kind,
                rec.field_list,
                rec.started_at,
                rec.operator_id.as_bytes(),
                rec.operator_name,
                rec.file_path,
                rec.row_count,
                rec.export_mode,
                rec.informed_reason,
                rec.target_dir_snapshot,
                rec.template_id.map(|u| *u.as_bytes()),
                rec.sort_key.hlc.to_bytes(),
                rec.sort_key.machine_id.as_bytes(),
                rec.sort_key.seq as i64,
            ],
        )?;
        Ok(())
    }

    /// 追加一条导出状态事件。
    ///
    /// # Errors
    ///
    /// DB 约束失败。
    pub fn insert_export_status_event(&self, ev: &ExportStatusEvent) -> Result<()> {
        self.conn.execute(
            "INSERT INTO e16_export_status_event (
                id, export_id, status, succeeded_count, failed_count,
                failure_list, occurred_at, hlc, machine_id, seq
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            rusqlite::params![
                ev.id.as_bytes(),
                ev.export_id.as_bytes(),
                ev.status,
                ev.succeeded_count,
                ev.failed_count,
                ev.failure_list,
                ev.occurred_at,
                ev.sort_key.hlc.to_bytes(),
                ev.sort_key.machine_id.as_bytes(),
                ev.sort_key.seq as i64,
            ],
        )?;
        Ok(())
    }

    /// 追加一条合并记录。
    ///
    /// # Errors
    ///
    /// DB 约束失败。
    pub fn insert_merge_record(&self, rec: &MergeRecord) -> Result<()> {
        self.conn.execute(
            "INSERT INTO e13_merge_record (
                id, merged_at, operator_id, operator_name,
                primary_talent_id, merged_talent_id,
                field_mapping, migration_manifest, merge_period_started_at,
                undo_status, hlc, machine_id, seq
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'not_undone',?10,?11,?12)",
            rusqlite::params![
                rec.id.as_bytes(),
                rec.merged_at,
                rec.operator_id.as_bytes(),
                rec.operator_name,
                rec.primary_talent_id.as_bytes(),
                rec.merged_talent_id.as_bytes(),
                rec.field_mapping,
                rec.migration_manifest,
                rec.merge_period_started_at,
                rec.sort_key.hlc.to_bytes(),
                rec.sort_key.machine_id.as_bytes(),
                rec.sort_key.seq as i64,
            ],
        )?;
        Ok(())
    }

    /// 追加一个删除墓碑。
    ///
    /// # Errors
    ///
    /// DB 约束失败（如同一人才重复立碑）。
    pub fn insert_tombstone(&self, ts: &Tombstone) -> Result<()> {
        self.conn.execute(
            "INSERT INTO e29_tombstone (
                id, original_talent_id, anonymous_label, deleted_at,
                source_machine_id, hlc, machine_id, seq
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            rusqlite::params![
                ts.id.as_bytes(),
                ts.original_talent_id.as_bytes(),
                ts.anonymous_label,
                ts.deleted_at,
                ts.source_machine_id.as_bytes(),
                ts.sort_key.hlc.to_bytes(),
                ts.sort_key.machine_id.as_bytes(),
                ts.sort_key.seq as i64,
            ],
        )?;
        Ok(())
    }

    /// 查询时间线条目数。
    ///
    /// # Errors
    ///
    /// 查询失败。
    pub fn timeline_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM e10_timeline", [], |r| r.get(0))?)
    }

    /// 读取全部时间线条目（按排序键）。
    ///
    /// # Errors
    ///
    /// 查询失败。
    pub fn timeline_all(&self) -> Result<Vec<TimelineEvent>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, occurred_at, operator_id, operator_name, event_type,
                    object_type, object_id, before_value, after_value, note,
                    desensitized, sanitize_kind, hlc, machine_id, seq
             FROM e10_timeline
             ORDER BY hlc, machine_id, seq",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Vec<u8>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<Vec<u8>>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, i64>(10)?,
                r.get::<_, String>(11)?,
                r.get::<_, Vec<u8>>(12)?,
                r.get::<_, Vec<u8>>(13)?,
                r.get::<_, i64>(14)?,
            ))
        })?;

        let mut out = Vec::new();
        for row in rows {
            let (
                id_b,
                occurred_at,
                op_b,
                operator_name,
                event_type,
                object_type,
                obj_b,
                before_value,
                after_value,
                note,
                desensitized,
                sanitize_kind,
                hlc_b,
                mid_b,
                seq,
            ) = row?;
            out.push(TimelineEvent {
                id: bytes_to_uuid(&id_b)?,
                occurred_at,
                operator_id: bytes_to_uuid(&op_b)?,
                operator_name,
                event_type,
                object_type,
                object_id: match obj_b {
                    Some(b) => Some(bytes_to_uuid(&b)?),
                    None => None,
                },
                before_value,
                after_value,
                note,
                desensitized: desensitized != 0,
                sanitize_kind,
                sort_key: SortKey::new(
                    hlc_from_bytes(&hlc_b)?,
                    bytes_to_uuid(&mid_b)?,
                    seq as u64,
                ),
            });
        }
        Ok(out)
    }
}

// ============================================================================
// 辅助
// ============================================================================

pub(crate) fn bytes_to_uuid(b: &[u8]) -> Result<Uuid> {
    let arr: [u8; 16] = b.try_into().map_err(|_| {
        StorageError::Sqlite(rusqlite::Error::InvalidColumnType(
            0,
            "uuid".to_string(),
            rusqlite::types::Type::Blob,
        ))
    })?;
    Ok(Uuid::from_bytes(arr))
}

pub(crate) fn hlc_from_bytes(b: &[u8]) -> Result<Hlc> {
    let arr: [u8; 8] = b.try_into().map_err(|_| {
        StorageError::Sqlite(rusqlite::Error::InvalidColumnType(
            0,
            "hlc".to_string(),
            rusqlite::types::Type::Blob,
        ))
    })?;
    Ok(Hlc::from_bytes(arr))
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 语义化版本比较（`a < b`）。
fn version_lt(a: &str, b: &str) -> bool {
    let pa: Vec<u32> = a.split('.').filter_map(|s| s.parse().ok()).collect();
    let pb: Vec<u32> = b.split('.').filter_map(|s| s.parse().ok()).collect();
    for i in 0..pa.len().max(pb.len()) {
        let x = pa.get(i).copied().unwrap_or(0);
        let y = pb.get(i).copied().unwrap_or(0);
        if x != y {
            return x < y;
        }
    }
    false
}
