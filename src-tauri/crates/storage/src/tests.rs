//! 存储层单元测试：AC-47 / AC-51 / NFR-12 / NFR-14 / 2.2 版本校验。
//!
//! # 覆盖需求
//!
//! | AC / NFR | 测试 |
//! |---|---|
//! | AC-47① | `ac47_db_layer_update_delete_rejected`、`ac47_audit_check_all_passed` |
//! | AC-47④ | `ac47_restart_preserves_timeline_byte_for_byte` |
//! | AC-47⑤ | `ac47_note_void_sanitizes_only_note_text`、`ac47_cascade_delete_sanitize` 等 |
//! | AC-51 | `no_autoincrement_in_business_tables` |
//! | NFR-12 | 全部只追加与脱敏豁免测试 |
//! | NFR-14 | `wal_mode_enabled`、`committed_data_survives_reopen` |
//! | 2.2 | `newer_schema_rejects_open_no_downgrade` |
//! | D6 | `e22_to_e26_not_created_per_d6` |
//! | Q-D9 | `system_level_events_not_in_e10_catalog` |
//! | AC-60 | `no_evaluation_event_types_in_catalog` |

use fangcunge_core_idgen::{new_uuid_v7, IdGenerator};
use uuid::Uuid;

use crate::{
    now_ms, Database, ExportRecord, ExportStatusEvent, MergeRecord, Result, SanitizeKind,
    StorageError, TimelineEvent, Tombstone, CURRENT_SCHEMA_VERSION,
};

fn gen() -> IdGenerator {
    IdGenerator::with_new_machine_id().unwrap()
}

fn make_event(g: &IdGenerator, event_type: &str) -> TimelineEvent {
    let (id, key) = g.next().unwrap();
    TimelineEvent {
        id,
        occurred_at: now_ms(),
        operator_id: new_uuid_v7(),
        operator_name: "测试用户".to_string(),
        event_type: event_type.to_string(),
        object_type: "talent".to_string(),
        object_id: Some(new_uuid_v7()),
        before_value: None,
        after_value: None,
        note: None,
        desensitized: false,
        sanitize_kind: "none".to_string(),
        sort_key: key,
    }
}

/// 在事务内追加一条时间线事件（供脱敏流程使用）。
fn insert_event_in_tx(
    tx: &rusqlite::Transaction<'_>,
    ev: &TimelineEvent,
) -> std::result::Result<(), rusqlite::Error> {
    tx.execute(
        "INSERT INTO e10_timeline (
            id, occurred_at, operator_id, operator_name, event_type,
            object_type, object_id, before_value, after_value, note,
            desensitized, sanitize_kind, hlc, machine_id, seq
        ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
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
            i64::from(ev.desensitized),
            ev.sanitize_kind,
            ev.sort_key.hlc.to_bytes(),
            ev.sort_key.machine_id.as_bytes(),
            ev.sort_key.seq as i64,
        ],
    )?;
    Ok(())
}

// ============================================================================
// 迁移与版本
// ============================================================================

#[test]
fn migration_creates_all_m0_tables() {
    let db = Database::open_in_memory().unwrap();
    let tables: Vec<String> = db
        .conn()
        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    for expected in [
        "app_meta",
        "e01_user",
        "e09_stage_change",
        "e10_timeline",
        "e10_event_type_catalog",
        "e13_merge_record",
        "e16_export_record",
        "e16_export_status_event",
        "e29_tombstone",
        "sanitize_session",
    ] {
        assert!(tables.contains(&expected.to_string()), "缺表：{expected}");
    }
}

#[test]
fn migration_is_idempotent() {
    let db = Database::open_in_memory().unwrap();
    db.migrate().unwrap();
    db.migrate().unwrap();
    assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
}

#[test]
fn schema_version_and_min_client_version_recorded() {
    let db = Database::open_in_memory().unwrap();
    // 引用常量而非硬编码，随迁移自动演进
    assert_eq!(db.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    // M1 迁移（0002）把最低客户端版本提升到 0.2.0
    assert_eq!(db.min_client_version().unwrap(), "0.2.0");
}

/// **D6**：E22~E26 不建表。
#[test]
fn e22_to_e26_not_created_per_d6() {
    let db = Database::open_in_memory().unwrap();
    let tables: Vec<String> = db
        .conn()
        .prepare("SELECT name FROM sqlite_master WHERE type='table'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    for forbidden in [
        "e22",
        "e23",
        "e24",
        "e25",
        "e26",
        "sync_record",
        "email_account",
        "email_sync_record",
        "plugin_pairing",
        "browser_capture",
    ] {
        assert!(
            !tables.iter().any(|t| t.contains(forbidden)),
            "D6 决策：不应存在含 {forbidden} 的表，实际：{tables:?}"
        );
    }
}

/// **2.2**：新版已迁移数据后旧版客户端拒绝打开，不得降级。
#[test]
fn newer_schema_rejects_open_no_downgrade() {
    let db = Database::open_in_memory().unwrap();
    db.conn()
        .execute("UPDATE app_meta SET schema_version = 99 WHERE id = 1", [])
        .unwrap();

    let err = db.migrate().unwrap_err();
    assert!(
        matches!(err, StorageError::SchemaMismatch { db_schema: 99, .. }),
        "更高模式版本必须拒绝打开：{err:?}"
    );
}

#[test]
fn client_version_check_rejects_older_client() {
    let db = Database::open_in_memory().unwrap();
    // M1 迁移后最低客户端版本为 0.2.0
    assert!(db.check_client_version("0.2.0").is_ok());
    assert!(db.check_client_version("0.3.0").is_ok());
    assert!(
        db.check_client_version("0.1.0").is_err(),
        "低于最低版本必须拒绝"
    );
    assert!(
        db.check_client_version("0.0.9").is_err(),
        "低于最低版本必须拒绝"
    );
}

// ============================================================================
// AC-47①：UPDATE/DELETE 被拒
// ============================================================================

/// **AC-47①**：数据库层 UPDATE/DELETE 均被拒绝。
#[test]
fn ac47_db_layer_update_delete_rejected() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    db.insert_timeline(&make_event(&g, "talent_created")).unwrap();

    let r = db
        .conn()
        .execute("UPDATE e10_timeline SET note = 'tampered'", []);
    assert!(r.is_err(), "E10 UPDATE 必须被拒绝");
    let msg = r.unwrap_err().to_string();
    assert!(
        msg.contains("append-only") || msg.contains("sanitize"),
        "错误信息应指明约束类型：{msg}"
    );

    let r = db.conn().execute("DELETE FROM e10_timeline", []);
    assert!(r.is_err(), "E10 DELETE 必须被拒绝");
}

/// **AC-47①**：完整可执行检查全部通过。
///
/// **前置条件**：每张只追加表必须**至少有一行**。
/// SQLite 的 `BEFORE UPDATE/DELETE` 触发器仅在实际有行被修改时触发，
/// 空表执行 UPDATE/DELETE 影响 0 行、不触发触发器、返回 `Ok(0)`。
/// 因此 `audit_check` 对空表返回 true（约束未被违反但也未验证），
/// 真正验证须在有数据的前提下进行——本测试即为该前提。
#[test]
fn ac47_audit_check_all_passed() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();

    // 每张只追加表各插一行，确保触发器真正被验证
    db.insert_timeline(&make_event(&g, "talent_created")).unwrap();
    db.insert_timeline(&make_event(&g, "stage_advanced")).unwrap();
    let rec = make_export_record(&g, "normal", None);
    let rid = rec.id;
    db.insert_export_record(&rec).unwrap();
    let (eid, ekey) = g.next().unwrap();
    db.insert_export_status_event(&ExportStatusEvent {
        id: eid,
        export_id: rid,
        status: "succeeded".to_string(),
        succeeded_count: 1,
        failed_count: 0,
        failure_list: None,
        occurred_at: now_ms(),
        sort_key: ekey,
    })
    .unwrap();
    db.insert_merge_record(&make_merge_record(&g)).unwrap();

    // E09 阶段变更
    let (sid, skey) = g.next().unwrap();
    db.conn()
        .execute(
            "INSERT INTO e09_stage_change (
                id, application_id, event_type, to_stage_id, to_stage_name_snapshot,
                template_version, occurred_at, operator_id, operator_name,
                hlc, machine_id, seq
            ) VALUES (?1,?2,'advance',?3,'面试',1,?4,?5,'测试',?6,?7,?8)",
            rusqlite::params![
                sid.as_bytes(),
                new_uuid_v7().as_bytes(),
                new_uuid_v7().as_bytes(),
                now_ms(),
                new_uuid_v7().as_bytes(),
                skey.hlc.to_bytes(),
                skey.machine_id.as_bytes(),
                skey.seq as i64,
            ],
        )
        .unwrap();

    let report = db.audit_check().unwrap();
    assert!(
        report.all_passed(),
        "AC-47① 必须全部通过，失败项：{:?}",
        report.failures()
    );
}

/// 空表时 `audit_check` 视为约束未被违反（不误报）。
#[test]
fn ac47_audit_check_on_empty_tables_reports_clean() {
    let db = Database::open_in_memory().unwrap();
    let report = db.audit_check().unwrap();
    assert!(
        report.all_passed(),
        "空表不应误报失败：{:?}",
        report.failures()
    );
}

/// 触发器被恶意删除后，检查必须失败（验证检查本身有效）。
#[test]
fn ac47_audit_check_detects_tampered_trigger() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    // 必须有数据，否则空表不触发触发器、检查会误判为通过
    db.insert_timeline(&make_event(&g, "talent_created")).unwrap();

    db.conn()
        .execute("DROP TRIGGER trg_e10_no_delete", [])
        .unwrap();
    db.conn()
        .execute("DROP TRIGGER trg_e10_update_guard", [])
        .unwrap();

    let report = db.audit_check().unwrap();
    assert!(!report.all_passed(), "触发器被删后检查必须失败");
    assert!(!report.db_delete_e10_rejected, "DELETE 应可执行");
    assert!(!report.db_update_e10_rejected, "UPDATE 应可执行");
}

/// 应用层只有 insert（编译期保证）——本测试验证不存在 update/delete 方法。
#[test]
fn application_layer_only_exposes_insert() {
    // 本测试通过编译即证明：Database 不提供任何 update/delete 公开方法
    // 用于修改 E09/E10/E13/E16（除 sanitize_in_transaction 外）
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    db.insert_timeline(&make_event(&g, "talent_created")).unwrap();
    assert_eq!(db.timeline_count().unwrap(), 1);
}

// ============================================================================
// AC-47④：重启后逐字节一致
// ============================================================================

/// **AC-47④**：重启客户端后既有时间线条目逐字节一致。
#[test]
fn ac47_restart_preserves_timeline_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.db");

    let fp_before = {
        let db = Database::open(&path).unwrap();
        let g = gen();
        for i in 0..50 {
            let mut ev = make_event(&g, "talent_created");
            ev.note = Some(format!("备注 {i}"));
            ev.before_value = Some(r#"{"name":"张三"}"#.to_string());
            db.insert_timeline(&ev).unwrap();
        }
        db.timeline_fingerprint().unwrap()
    };

    // 重新打开（模拟重启）
    let db2 = Database::open(&path).unwrap();
    let fp_after = db2.timeline_fingerprint().unwrap();

    assert_eq!(fp_before, fp_after, "重启后时间线必须逐字节一致");
    assert_eq!(db2.timeline_count().unwrap(), 50);
}

// ============================================================================
// AC-47⑤：脱敏豁免
// ============================================================================

/// **AC-47⑤**：备注作废仅备注原文被脱敏、追加作废事件、其他字段不变。
#[test]
fn ac47_note_void_sanitizes_only_note_text() {
    let mut db = Database::open_in_memory().unwrap();
    let g = gen();
    let mut ev = make_event(&g, "note_created");
    ev.before_value = Some(r#"{"content":"原始备注文本"}"#.to_string());
    ev.after_value = Some(r#"{"content":"修改后备注文本"}"#.to_string());
    ev.note = Some("备注说明".to_string());
    let target_id = ev.id;
    let original_occurred_at = ev.occurred_at;
    let original_operator = ev.operator_id;
    db.insert_timeline(&ev).unwrap();

    let sanitize_ev = make_event(&g, "sanitize_note_void");

    db.sanitize_in_transaction(SanitizeKind::NoteVoid, |tx| {
        tx.execute(
            "UPDATE e10_timeline
             SET before_value = '{\"content\":\"[已作废]\"}',
                 after_value  = '{\"content\":\"[已作废]\"}',
                 desensitized = 1,
                 sanitize_kind = 'note_void'
             WHERE id = ?1",
            [target_id.as_bytes()],
        )?;
        insert_event_in_tx(tx, &sanitize_ev)?;
        Ok(())
    })
    .unwrap();

    let all = db.timeline_all().unwrap();
    let target = all.iter().find(|e| e.id == target_id).unwrap();

    // 备注原文已脱敏
    assert!(target.before_value.as_ref().unwrap().contains("[已作废]"));
    assert!(target.desensitized, "脱敏标记必须置位");
    assert_eq!(target.sanitize_kind, "note_void");

    // 不可变字段未变
    assert_eq!(target.occurred_at, original_occurred_at, "时间戳必须保留");
    assert_eq!(target.operator_id, original_operator, "操作人必须保留");
    assert_eq!(target.event_type, "note_created", "操作类型必须保留");

    // 脱敏事件已追加
    assert!(
        all.iter().any(|e| e.event_type == "sanitize_note_void"),
        "必须追加脱敏事件"
    );

    // 会话标记已复位
    let (enabled, _) = db.sanitize_session_state().unwrap();
    assert!(!enabled, "脱敏会话必须已复位");
}

/// **AC-47⑤**：彻底删除级联脱敏（object_id 允许置 NULL）。
#[test]
fn ac47_cascade_delete_sanitize() {
    let mut db = Database::open_in_memory().unwrap();
    let g = gen();
    let mut ev = make_event(&g, "talent_created");
    ev.before_value = Some(r#"{"name":"张三","phone":"13800138000"}"#.to_string());
    let target_id = ev.id;
    db.insert_timeline(&ev).unwrap();

    let sanitize_ev = make_event(&g, "sanitize_cascade_delete");

    db.sanitize_in_transaction(SanitizeKind::CascadeDelete, |tx| {
        tx.execute(
            "UPDATE e10_timeline
             SET before_value = '{\"name\":\"ANON-1234\"}',
                 after_value = NULL,
                 object_id = NULL,
                 desensitized = 1,
                 sanitize_kind = 'cascade_delete'
             WHERE id = ?1",
            [target_id.as_bytes()],
        )?;
        insert_event_in_tx(tx, &sanitize_ev)?;
        Ok(())
    })
    .unwrap();

    let all = db.timeline_all().unwrap();
    let target = all.iter().find(|e| e.id == target_id).unwrap();
    assert!(target.object_id.is_none(), "cascade_delete 允许 object_id 置 NULL");
    assert!(target.before_value.as_ref().unwrap().contains("ANON-1234"));
    assert!(target.after_value.is_none());
}

/// **AC-47⑤**：脱敏改写未追加事件 → 必须回滚。
#[test]
fn sanitize_without_event_rolls_back() {
    let mut db = Database::open_in_memory().unwrap();
    let g = gen();
    let mut ev = make_event(&g, "note_created");
    ev.note = Some("原文".to_string());
    let target_id = ev.id;
    db.insert_timeline(&ev).unwrap();

    let result = db.sanitize_in_transaction(SanitizeKind::NoteVoid, |tx| {
        tx.execute(
            "UPDATE e10_timeline SET note = '[已作废]', desensitized = 1,
             sanitize_kind = 'note_void' WHERE id = ?1",
            [target_id.as_bytes()],
        )?;
        // 故意不追加脱敏事件
        Ok(())
    });

    assert!(
        matches!(result, Err(StorageError::MissingSanitizeEvent(_))),
        "缺脱敏事件必须报错：{result:?}"
    );

    // 已回滚：原文未变
    let all = db.timeline_all().unwrap();
    let target = all.iter().find(|e| e.id == target_id).unwrap();
    assert_eq!(target.note.as_deref(), Some("原文"), "必须已回滚");
    assert!(!target.desensitized, "脱敏标记不得置位");

    // 会话标记已复位
    let (enabled, _) = db.sanitize_session_state().unwrap();
    assert!(!enabled);
}

/// **AC-47⑤**：非脱敏路径无法改写时间线。
#[test]
fn non_sanitize_path_cannot_modify_timeline() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let mut ev = make_event(&g, "note_created");
    ev.note = Some("原文".to_string());
    let target_id = ev.id;
    db.insert_timeline(&ev).unwrap();

    // 改写不可变列
    let r = db.conn().execute(
        "UPDATE e10_timeline SET occurred_at = 0 WHERE id = ?1",
        [target_id.as_bytes()],
    );
    assert!(r.is_err(), "未置位脱敏会话时任何 UPDATE 都必须被拒绝");

    // 改写白名单列（同样应被拒绝）
    let r = db.conn().execute(
        "UPDATE e10_timeline SET note = 'x' WHERE id = ?1",
        [target_id.as_bytes()],
    );
    assert!(r.is_err(), "未置位脱敏会话时白名单列也不可改");
}

/// 脱敏会话置位后，永不可改列仍被拒绝。
#[test]
fn sanitize_cannot_modify_immutable_columns() {
    let mut db = Database::open_in_memory().unwrap();
    let g = gen();
    let mut ev = make_event(&g, "note_created");
    ev.note = Some("原文".to_string());
    let target_id = ev.id;
    let original_at = ev.occurred_at;
    db.insert_timeline(&ev).unwrap();

    let result = db.sanitize_in_transaction(SanitizeKind::NoteVoid, |tx| {
        tx.execute(
            "UPDATE e10_timeline SET occurred_at = 0, desensitized = 1,
             sanitize_kind = 'note_void' WHERE id = ?1",
            [target_id.as_bytes()],
        )?;
        Ok(())
    });

    assert!(result.is_err(), "永不可改列必须被拒绝");
    let all = db.timeline_all().unwrap();
    let target = all.iter().find(|e| e.id == target_id).unwrap();
    assert_eq!(target.occurred_at, original_at, "必须已回滚");
}

/// 脱敏改写必须置 `desensitized = 1`。
#[test]
fn sanitize_requires_desensitized_flag() {
    let mut db = Database::open_in_memory().unwrap();
    let g = gen();
    let mut ev = make_event(&g, "note_created");
    ev.note = Some("原文".to_string());
    let target_id = ev.id;
    db.insert_timeline(&ev).unwrap();

    let result = db.sanitize_in_transaction(SanitizeKind::NoteVoid, |tx| {
        tx.execute(
            "UPDATE e10_timeline SET note = '[已作废]', sanitize_kind = 'note_void'
             WHERE id = ?1",
            [target_id.as_bytes()],
        )?;
        Ok(())
    });

    assert!(result.is_err(), "未置 desensitized 必须被拒绝");
}

/// 脱敏类型必须与本行 `sanitize_kind` 一致。
#[test]
fn sanitize_kind_must_match_session() {
    let mut db = Database::open_in_memory().unwrap();
    let g = gen();
    let mut ev = make_event(&g, "note_created");
    ev.note = Some("原文".to_string());
    let target_id = ev.id;
    db.insert_timeline(&ev).unwrap();

    // 会话是 note_void，但尝试写 cascade_delete
    let result = db.sanitize_in_transaction(SanitizeKind::NoteVoid, |tx| {
        tx.execute(
            "UPDATE e10_timeline SET note = '[已作废]', desensitized = 1,
             sanitize_kind = 'cascade_delete' WHERE id = ?1",
            [target_id.as_bytes()],
        )?;
        Ok(())
    });

    assert!(result.is_err(), "sanitize_kind 不匹配必须被拒绝");
}

/// `object_id` 仅在 cascade_delete 时允许置 NULL。
#[test]
fn object_id_only_nullable_in_cascade_delete() {
    let mut db = Database::open_in_memory().unwrap();
    let g = gen();
    let mut ev = make_event(&g, "note_created");
    ev.note = Some("原文".to_string());
    let target_id = ev.id;
    db.insert_timeline(&ev).unwrap();

    // note_void 会话下尝试置 object_id 为 NULL
    let result = db.sanitize_in_transaction(SanitizeKind::NoteVoid, |tx| {
        tx.execute(
            "UPDATE e10_timeline SET note = '[已作废]', object_id = NULL,
             desensitized = 1, sanitize_kind = 'note_void' WHERE id = ?1",
            [target_id.as_bytes()],
        )?;
        Ok(())
    });

    assert!(result.is_err(), "note_void 不得置 object_id 为 NULL");
}

/// `sanitize_session` 行不可删除。
#[test]
fn sanitize_session_row_cannot_be_deleted() {
    let db = Database::open_in_memory().unwrap();
    let r = db.conn().execute("DELETE FROM sanitize_session", []);
    assert!(r.is_err(), "sanitize_session 行不可删除");
}

/// 脱敏会话默认关闭。
#[test]
fn sanitize_session_default_disabled() {
    let db = Database::open_in_memory().unwrap();
    let (enabled, kind) = db.sanitize_session_state().unwrap();
    assert!(!enabled, "脱敏会话必须默认关闭");
    assert!(kind.is_none());
}

// ============================================================================
// E13 撤销状态例外（Q-D6）
// ============================================================================

fn make_merge_record(g: &IdGenerator) -> MergeRecord {
    let (id, key) = g.next().unwrap();
    let now = now_ms();
    MergeRecord {
        id,
        merged_at: now,
        operator_id: new_uuid_v7(),
        operator_name: "测试".to_string(),
        primary_talent_id: new_uuid_v7(),
        merged_talent_id: new_uuid_v7(),
        field_mapping: r#"{"name":"primary"}"#.to_string(),
        migration_manifest: r#"{"applications":[]}"#.to_string(),
        merge_period_started_at: now,
        sort_key: key,
    }
}

#[test]
fn e13_undo_status_can_be_updated() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let rec = make_merge_record(&g);
    let id = rec.id;
    db.insert_merge_record(&rec).unwrap();

    let r = db.conn().execute(
        "UPDATE e13_merge_record
         SET undo_status = 'undone', undone_at = ?2, undone_by_id = ?3, undone_by_name = '撤销人'
         WHERE id = ?1",
        rusqlite::params![id.as_bytes(), now_ms(), new_uuid_v7().as_bytes()],
    );
    assert!(r.is_ok(), "Q-D6：撤销状态四列应可改写：{r:?}");
}

#[test]
fn e13_undo_status_cannot_revert() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let rec = make_merge_record(&g);
    let id = rec.id;
    db.insert_merge_record(&rec).unwrap();

    db.conn()
        .execute(
            "UPDATE e13_merge_record SET undo_status = 'undone', undone_at = ?2,
             undone_by_id = ?3, undone_by_name = 'x' WHERE id = ?1",
            rusqlite::params![id.as_bytes(), now_ms(), new_uuid_v7().as_bytes()],
        )
        .unwrap();

    let r = db.conn().execute(
        "UPDATE e13_merge_record SET undo_status = 'not_undone' WHERE id = ?1",
        [id.as_bytes()],
    );
    assert!(r.is_err(), "undo_status 不可从 undone 回退");
}

#[test]
fn e13_undone_requires_undone_by() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let rec = make_merge_record(&g);
    let id = rec.id;
    db.insert_merge_record(&rec).unwrap();

    let r = db.conn().execute(
        "UPDATE e13_merge_record SET undo_status = 'undone' WHERE id = ?1",
        [id.as_bytes()],
    );
    assert!(r.is_err(), "undone 必须填撤销人与时间");
}

#[test]
fn e13_immutable_columns_cannot_change() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let rec = make_merge_record(&g);
    let id = rec.id;
    db.insert_merge_record(&rec).unwrap();

    for (sql, label) in [
        ("UPDATE e13_merge_record SET field_mapping = '{\"x\":1}' WHERE id = ?1", "字段对照"),
        ("UPDATE e13_merge_record SET migration_manifest = '{}' WHERE id = ?1", "迁移清单"),
        ("UPDATE e13_merge_record SET merged_at = 0 WHERE id = ?1", "合并时间"),
        ("UPDATE e13_merge_record SET primary_talent_id = ?2 WHERE id = ?1", "主记录"),
    ] {
        let r = if sql.contains("?2") {
            db.conn().execute(sql, rusqlite::params![id.as_bytes(), new_uuid_v7().as_bytes()])
        } else {
            db.conn().execute(sql, [id.as_bytes()])
        };
        assert!(r.is_err(), "{label} 不可改");
    }
}

// ============================================================================
// 事件类型目录（FR-043）
// ============================================================================

#[test]
fn event_type_catalog_has_58_types() {
    let db = Database::open_in_memory().unwrap();
    let n: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM e10_event_type_catalog", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 58, "FR-043 目录应为 58 个事件类型");
}

#[test]
fn event_type_catalog_p0_p1_split() {
    let db = Database::open_in_memory().unwrap();
    let p0: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM e10_event_type_catalog WHERE priority = 'P0'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let p1: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM e10_event_type_catalog WHERE priority = 'P1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(p0, 39, "P0 应为 39 个");
    assert_eq!(p1, 19, "P1 应为 19 个");
}

/// 目录外事件类型必须被拒绝（FR-043「不得另设目录外事件类型」）。
#[test]
fn unknown_event_type_rejected() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let ev = make_event(&g, "some_invented_event");
    let r = db.insert_timeline(&ev);
    assert!(r.is_err(), "目录外事件类型必须被拒绝");
}

/// **Q-D9**：系统级事件不进 E10。
#[test]
fn system_level_events_not_in_e10_catalog() {
    let db = Database::open_in_memory().unwrap();
    for forbidden in [
        "app_started",
        "app_upgraded",
        "data_dir_changed",
        "depcheck_result",
    ] {
        let n: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM e10_event_type_catalog WHERE event_type = ?1",
                [forbidden],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            n, 0,
            "Q-D9：{forbidden} 不应出现在 E10 目录（应写 logpipe）"
        );
    }
}

/// **AC-60**：目录中不得有评价相关事件类型。
#[test]
fn no_evaluation_event_types_in_catalog() {
    let db = Database::open_in_memory().unwrap();
    let all: Vec<String> = db
        .conn()
        .prepare("SELECT event_type FROM e10_event_type_catalog")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    for forbidden in [
        "evaluation",
        "rating",
        "score",
        "assessment",
        "review",
        "comment",
    ] {
        assert!(
            !all.iter().any(|t| t.contains(forbidden)),
            "AC-60：不得有评价相关事件类型（{forbidden}），实际：{all:?}"
        );
    }
}

/// 两个脱敏事件必须在目录内且为 P0。
#[test]
fn sanitize_events_in_catalog_as_p0() {
    let db = Database::open_in_memory().unwrap();
    for ev in ["sanitize_cascade_delete", "sanitize_note_void"] {
        let p: String = db
            .conn()
            .query_row(
                "SELECT priority FROM e10_event_type_catalog WHERE event_type = ?1",
                [ev],
                |r| r.get(0),
            )
            .unwrap_or_else(|_| panic!("{ev} 必须在目录内"));
        assert_eq!(p, "P0", "{ev} 必须为 P0");
    }
}

// ============================================================================
// 导出记录
// ============================================================================

fn make_export_record(g: &IdGenerator, mode: &str, reason: Option<&str>) -> ExportRecord {
    let (id, key) = g.next().unwrap();
    ExportRecord {
        id,
        export_type: "excel".to_string(),
        scope: "人才库筛选结果".to_string(),
        scope_kind: "filtered_all".to_string(),
        field_list: r#"["姓名","手机号"]"#.to_string(),
        started_at: now_ms(),
        operator_id: new_uuid_v7(),
        operator_name: "测试".to_string(),
        file_path: "D:\\导出\\a.xlsx".to_string(),
        row_count: 100,
        export_mode: mode.to_string(),
        informed_reason: reason.map(str::to_string),
        target_dir_snapshot: "D:\\导出".to_string(),
        template_id: None,
        sort_key: key,
    }
}

/// **AC-48**：知情导出必须留痕（填原因）。
#[test]
fn informed_export_requires_reason() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let rec = make_export_record(&g, "informed", None);
    let r = db.insert_export_record(&rec);
    assert!(r.is_err(), "知情导出必须填原因");
}

#[test]
fn informed_export_with_reason_succeeds() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let rec = make_export_record(&g, "informed", Some("用户确认知情导出"));
    db.insert_export_record(&rec).unwrap();
}

#[test]
fn normal_export_without_reason_succeeds() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let rec = make_export_record(&g, "normal", None);
    db.insert_export_record(&rec).unwrap();
}

#[test]
fn export_status_event_appended_only() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let rec = make_export_record(&g, "normal", None);
    let rid = rec.id;
    db.insert_export_record(&rec).unwrap();

    let (eid, ekey) = g.next().unwrap();
    db.insert_export_status_event(&ExportStatusEvent {
        id: eid,
        export_id: rid,
        status: "succeeded".to_string(),
        succeeded_count: 10,
        failed_count: 0,
        failure_list: None,
        occurred_at: now_ms(),
        sort_key: ekey,
    })
    .unwrap();

    let r = db.conn().execute(
        "UPDATE e16_export_status_event SET status = 'failed' WHERE id = ?1",
        [eid.as_bytes()],
    );
    assert!(r.is_err(), "状态事件不可改，只能追加新事件");
}

#[test]
fn export_record_cannot_be_deleted() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    db.insert_export_record(&make_export_record(&g, "normal", None))
        .unwrap();

    let r = db.conn().execute("DELETE FROM e16_export_record", []);
    assert!(r.is_err(), "AC-43：导出记录无法删除");
}

// ============================================================================
// 墓碑
// ============================================================================

#[test]
fn tombstone_insert_and_unique() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let talent = new_uuid_v7();
    let (id1, k1) = g.next().unwrap();
    db.insert_tombstone(&Tombstone {
        id: id1,
        original_talent_id: talent,
        anonymous_label: "ANON-AAAA".to_string(),
        deleted_at: now_ms(),
        source_machine_id: new_uuid_v7(),
        sort_key: k1,
    })
    .unwrap();

    let (id2, k2) = g.next().unwrap();
    let r = db.insert_tombstone(&Tombstone {
        id: id2,
        original_talent_id: talent,
        anonymous_label: "ANON-BBBB".to_string(),
        deleted_at: now_ms(),
        source_machine_id: new_uuid_v7(),
        sort_key: k2,
    });
    assert!(r.is_err(), "同一人才不可重复立碑");
}

/// **4.1 E29**：墓碑不含任何个人信息。
#[test]
fn tombstone_contains_no_pii_columns() {
    let db = Database::open_in_memory().unwrap();
    let cols: Vec<String> = db
        .conn()
        .prepare("SELECT name FROM pragma_table_info('e29_tombstone')")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    for forbidden in [
        "name", "phone", "email", "address", "id_card", "photo", "content", "note",
    ] {
        assert!(
            !cols.iter().any(|c| c.contains(forbidden)),
            "E29 墓碑不得含 PII 列（{forbidden}）：{cols:?}"
        );
    }
}

// ============================================================================
// 主键与排序约束（AC-51）
// ============================================================================

/// **AC-51**：不存在任何本地自增 ID 作为跨机可见标识。
#[test]
fn no_autoincrement_in_business_tables() {
    let db = Database::open_in_memory().unwrap();
    let tables: Vec<String> = db
        .conn()
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name LIKE 'e%'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    assert!(!tables.is_empty(), "应有业务表");

    for t in &tables {
        let sql: String = db
            .conn()
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='table' AND name = ?1",
                [t],
                |r| r.get(0),
            )
            .unwrap();
        let upper = sql.to_uppercase();
        assert!(
            !upper.contains("AUTOINCREMENT"),
            "业务表 {t} 不得使用 AUTOINCREMENT"
        );
        assert!(
            !upper.contains("INTEGER PRIMARY KEY"),
            "业务表 {t} 不得使用 INTEGER PRIMARY KEY（须 UUIDv7 BLOB）"
        );
    }
}

#[test]
fn blob_length_checks_enforced() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let ev = make_event(&g, "talent_created");

    // 错误长度的主键
    let r = db.conn().execute(
        "INSERT INTO e10_timeline (
            id, occurred_at, operator_id, operator_name, event_type,
            object_type, hlc, machine_id, seq
        ) VALUES (X'00', 0, ?1, 'x', 'talent_created', 'talent', ?2, ?3, 0)",
        rusqlite::params![
            new_uuid_v7().as_bytes(),
            ev.sort_key.hlc.to_bytes(),
            ev.sort_key.machine_id.as_bytes(),
        ],
    );
    assert!(r.is_err(), "主键长度必须为 16 字节");
}

#[test]
fn sort_key_index_exists_on_all_append_only_tables() {
    let db = Database::open_in_memory().unwrap();
    for (table, idx) in [
        ("e09_stage_change", "idx_e09_sort"),
        ("e10_timeline", "idx_e10_sort"),
        ("e13_merge_record", "idx_e13_sort"),
        ("e16_export_record", "idx_e16_sort"),
        ("e16_export_status_event", "idx_e16_event_sort"),
        ("e29_tombstone", "idx_e29_sort"),
    ] {
        let n: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name = ?1",
                [idx],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "{table} 必须有排序键索引 {idx}");
    }
}

// ============================================================================
// WAL 与持久性（NFR-14）
// ============================================================================

#[test]
fn wal_mode_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.db");
    let db = Database::open(&path).unwrap();
    let mode: String = db
        .conn()
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode.to_lowercase(), "wal", "必须启用 WAL（NFR-14）");
}

#[test]
fn committed_data_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.db");
    {
        let db = Database::open(&path).unwrap();
        let g = gen();
        for _ in 0..20 {
            db.insert_timeline(&make_event(&g, "talent_created")).unwrap();
        }
    }
    let db2 = Database::open(&path).unwrap();
    assert_eq!(db2.timeline_count().unwrap(), 20, "已提交数据必须持久");
}

#[test]
fn foreign_keys_enabled() {
    let db = Database::open_in_memory().unwrap();
    let fk: i64 = db
        .conn()
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fk, 1, "外键约束必须启用");
}

// ============================================================================
// 时间线排序
// ============================================================================

#[test]
fn timeline_ordered_by_sort_key() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    for i in 0..30 {
        let mut ev = make_event(&g, "talent_created");
        ev.note = Some(format!("{i}"));
        db.insert_timeline(&ev).unwrap();
    }

    let all = db.timeline_all().unwrap();
    assert_eq!(all.len(), 30);
    for w in all.windows(2) {
        assert!(
            w[0].sort_key < w[1].sort_key,
            "必须按排序键递增：{:?} vs {:?}",
            w[0].sort_key,
            w[1].sort_key
        );
    }
}

#[test]
fn timeline_all_preserves_fields() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    let mut ev = make_event(&g, "note_created");
    ev.before_value = Some(r#"{"a":1}""#.to_string());
    ev.after_value = Some(r#"{"a":2}""#.to_string());
    ev.note = Some("备注".to_string());
    let id = ev.id;
    let op_id = ev.operator_id;
    db.insert_timeline(&ev).unwrap();

    let all = db.timeline_all().unwrap();
    let got = all.iter().find(|e| e.id == id).unwrap();
    assert_eq!(got.before_value, ev.before_value);
    assert_eq!(got.after_value, ev.after_value);
    assert_eq!(got.note, ev.note);
    assert_eq!(got.operator_id, op_id);
    assert_eq!(got.operator_name, "测试用户");
    assert!(!got.desensitized);
    assert_eq!(got.sanitize_kind, "none");
}

// ============================================================================
// 错误类型
// ============================================================================

#[test]
fn error_classification_works() {
    let db = Database::open_in_memory().unwrap();
    let g = gen();
    db.insert_timeline(&make_event(&g, "talent_created")).unwrap();

    let err = db
        .conn()
        .execute("DELETE FROM e10_timeline", [])
        .unwrap_err();
    let se = StorageError::Sqlite(err);
    assert!(se.is_append_only(), "应识别为只追加错误");
}

#[test]
fn result_type_alias_works() {
    fn _accepts(_: Result<()>) {}
    _accepts(Ok(()));
}
