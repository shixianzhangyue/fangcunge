//! 导入落库：人才/版本/原件/结构化内容/导入记录。
//!
//! 需求依据：SRS V0.5.24 4.1 E02/E03/E04/E05/E27、FR-011、AC-26、AC-32、AC-68。
//!
//! ## 硬约束
//!
//! | 约束 | 实现 |
//! |---|---|
//! | 原件只读、不可在线修改 | E04 触发器 + `read_only=1` |
//! | 简历版本 1:N 不可覆盖 | E03 内容字段触发器 |
//! | 解析失败不落库 | 失败项仅写 `import_item_result` |
//! | 存储键不含 PII | 实际文件名用 UUID |
//! | 判重仅文件级 | `checksum` 唯一依据；**严禁自动合并** |

use crate::error::{ImportError, Result};
use crate::task::{ImportItem, ImportMode, ImportTask, ItemResult, TaskCounts, TaskStatus};
use fangcunge_core_idgen::{now_ms, IdGenerator};
use fangcunge_parse_core::FileFormat;
use fangcunge_storage::{Database, TimelineEvent};
use rusqlite::params;
use serde_json::json;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// 落库产出（成功条目）。
#[derive(Debug, Clone)]
pub struct PersistOutcome {
    /// 人才 ID。
    pub talent_id: Uuid,
    /// 简历版本 ID。
    pub version_id: Uuid,
    /// 原件 ID。
    pub original_id: Uuid,
    /// 版本序号。
    pub version_no: i64,
    /// 是否为新人才（false = 追加版本到已有人才）。
    pub is_new_talent: bool,
    /// 去重能力受限。
    pub dedup_limited: bool,
}

/// 原件存储。
pub struct OriginalStore {
    root: PathBuf,
}

impl OriginalStore {
    /// 构造原件存储。
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 原件根目录。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 存入原件（复制为只读，存储键用 UUID，**不含 PII**）。
    ///
    /// # Errors
    ///
    /// IO 失败返回错误。
    pub fn store(&self, src: &Path, checksum: &str) -> Result<String> {
        let dir = self.root.join(&checksum[..2]).join(&checksum[2..4]);
        std::fs::create_dir_all(&dir)?;

        // 存储键：UUID 文件名，不含原文件名（PII）
        let key = format!("{}.bin", Uuid::now_v7());
        let dst = dir.join(&key);
        std::fs::copy(src, &dst)?;

        // 设为只读（AC-26）
        #[cfg(windows)]
        {
            let mut perms = std::fs::metadata(&dst)?.permissions();
            perms.set_readonly(true);
            std::fs::set_permissions(&dst, perms)?;
        }

        Ok(format!("{}/{}/{}", &checksum[..2], &checksum[2..4], key))
    }

    /// 解析存储键为绝对路径。
    #[must_use]
    pub fn resolve(&self, storage_key: &str) -> PathBuf {
        self.root.join(storage_key.replace('/', std::path::MAIN_SEPARATOR_STR))
    }

    /// 读取原件字节（下载用）。
    ///
    /// # Errors
    ///
    /// 文件不存在返回错误。
    pub fn read(&self, storage_key: &str) -> Result<Vec<u8>> {
        Ok(std::fs::read(self.resolve(storage_key))?)
    }
}

/// 导入落库器。
pub struct ImportStore<'a> {
    db: &'a Database,
    idgen: &'a IdGenerator,
    originals: OriginalStore,
    operator_id: Uuid,
    operator_name: String,
}

impl<'a> ImportStore<'a> {
    /// 构造落库器。
    #[must_use]
    pub fn new(
        db: &'a Database,
        idgen: &'a IdGenerator,
        originals_root: impl Into<PathBuf>,
        operator_id: Uuid,
        operator_name: impl Into<String>,
    ) -> Self {
        Self {
            db,
            idgen,
            originals: OriginalStore::new(originals_root),
            operator_id,
            operator_name: operator_name.into(),
        }
    }

    /// 原件存储引用。
    #[must_use]
    pub fn originals(&self) -> &OriginalStore {
        &self.originals
    }

    /// 文件级判重（FR-025②）。
    ///
    /// `checksum` 为**文件级判重唯一依据**（4.1 E04、AC-35）。
    ///
    /// # Errors
    ///
    /// DB 查询失败返回错误。
    pub fn find_by_checksum(&self, checksum: &str) -> Result<Option<(Uuid, Uuid)>> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare(
            "SELECT version_id FROM e04_original_file WHERE checksum = ?1 LIMIT 1",
        )?;
        let mut rows = stmt.query(params![checksum])?;
        if let Some(row) = rows.next()? {
            let vb: Vec<u8> = row.get(0)?;
            let version_id = uuid_from_slice(&vb)?;
            // 反查人才
            let mut s2 = conn.prepare("SELECT talent_id FROM e03_resume_version WHERE id = ?1")?;
            let mut r2 = s2.query(params![version_id.as_bytes()])?;
            if let Some(row2) = r2.next()? {
                let tb: Vec<u8> = row2.get(0)?;
                return Ok(Some((uuid_from_slice(&tb)?, version_id)));
            }
        }
        Ok(None)
    }

    /// 落库一个成功解析的简历。
    ///
    /// ## 语义
    ///
    /// - `talent_id = None` → **新建人才 + 首个版本**
    /// - `talent_id = Some(id)` → **追加新版本到已有人才**（1:N 不可覆盖，4.3 第 2 条）
    ///
    /// # Errors
    ///
    /// DB 约束失败或 IO 失败返回错误。
    pub fn persist(
        &self,
        src_path: &Path,
        original_filename: &str,
        checksum: &str,
        outcome: &crate::parse::ParseOutcome,
        existing_talent_id: Option<Uuid>,
    ) -> Result<PersistOutcome> {
        let conn = self.db.conn();
        let now = now_ms() as i64;
        let is_new_talent = existing_talent_id.is_none();

        // ---- 1. 人才主档 ----
        let talent_id = match existing_talent_id {
            Some(id) => id,
            None => {
                let (id, sk) = self.idgen.next()?;
                let b = outcome.structured.basic_info.clone();
                let derived = outcome.structured.derive();
                conn.execute(
                    "INSERT INTO e02_talent (
                        id, name, gender, birth_date, job_status,
                        expect_city, expect_salary_min, expect_salary_max,
                        expect_salary_negotiable, available_date,
                        first_source, first_source_at, latest_source, latest_source_at,
                        source_note, current_version_id, current_version_locked,
                        dedup_fingerprint, dedup_limited, deleted_at, merged_into_id,
                        desensitized, derived_city, derived_degree, derived_school,
                        derived_major, derived_company, derived_title, derived_first_work_ym,
                        hlc, machine_id, seq, created_at, updated_at
                    ) VALUES (
                        ?1,?2,?3,NULL,'unknown',
                        ?4,?5,?6,?7,NULL,
                        'manual_import',?8,'manual_import',?8,
                        NULL,NULL,0,
                        NULL,?9,NULL,NULL,
                        0,?10,?11,?12,
                        ?13,?14,?15,?16,
                        ?17,?18,?19,?8,?8
                    )",
                    params![
                        id.as_bytes(),
                        b.name,
                        b.gender.as_str(),
                        outcome.structured.job_intent.expect_city,
                        outcome.structured.job_intent.expect_salary_min,
                        outcome.structured.job_intent.expect_salary_max,
                        i32::from(outcome.structured.job_intent.expect_salary_negotiable),
                        now,
                        i32::from(outcome.verdict.dedup_limited),
                        derived.derived_city,
                        derived.derived_degree,
                        derived.derived_school,
                        derived.derived_major,
                        derived.derived_company,
                        derived.derived_title,
                        derived.derived_first_work_ym,
                        sk.hlc.to_bytes(),
                        sk.machine_id.as_bytes(),
                        sk.seq as i64,
                    ],
                )?;

                // 手机号子表
                if let Some(phone) = &b.phone {
                    let (pid, psk) = self.idgen.next()?;
                    let normalized = normalize_phone(phone);
                    conn.execute(
                        "INSERT INTO talent_phone (
                            id, talent_id, raw_value, normalized_value, is_primary,
                            kind, extension, source_version_id, created_at
                        ) VALUES (?1,?2,?3,?4,1,'mobile',NULL,NULL,?5)",
                        params![pid.as_bytes(), id.as_bytes(), phone, normalized, now],
                    )?;
                    let _ = psk;
                }
                // 邮箱子表
                if let Some(email) = &b.email {
                    let (eid, esk) = self.idgen.next()?;
                    let normalized = email.to_lowercase();
                    conn.execute(
                        "INSERT INTO talent_email (
                            id, talent_id, raw_value, normalized_value, is_primary,
                            source_version_id, created_at
                        ) VALUES (?1,?2,?3,?4,1,NULL,?5)",
                        params![eid.as_bytes(), id.as_bytes(), email, normalized, now],
                    )?;
                    let _ = esk;
                }

                id
            }
        };

        // ---- 2. 简历版本（1:N 不覆盖）----
        let (version_id, vsk) = self.idgen.next()?;
        let version_no: i64 = conn.query_row(
            "SELECT COALESCE(MAX(version_no), 0) + 1 FROM e03_resume_version WHERE talent_id = ?1",
            params![talent_id.as_bytes()],
            |r| r.get(0),
        )?;

        conn.execute(
            "INSERT INTO e03_resume_version (
                id, talent_id, version_no, source, source_note, uploaded_at,
                is_current, parse_status, parse_summary, desensitized,
                hlc, machine_id, seq, created_at, updated_at
            ) VALUES (?1,?2,?3,'manual_import',NULL,?4,0,?5,?6,0,?7,?8,?9,?4,?4)",
            params![
                version_id.as_bytes(),
                talent_id.as_bytes(),
                version_no,
                now,
                outcome.verdict.status.as_str(),
                if outcome.verdict.reasons.is_empty() {
                    None
                } else {
                    Some(outcome.verdict.reasons.join("；"))
                },
                vsk.hlc.to_bytes(),
                vsk.machine_id.as_bytes(),
                vsk.seq as i64,
            ],
        )?;

        // ---- 3. 原件（1:1 只读）----
        let storage_key = self.originals.store(src_path, checksum)?;
        let file_size = std::fs::metadata(src_path).map(|m| m.len() as i64).unwrap_or(0);
        let (original_id, osk) = self.idgen.next()?;

        conn.execute(
            "INSERT INTO e04_original_file (
                id, version_id, original_filename, file_type, file_size,
                storage_key, checksum, attachment_hash, online_hash,
                snapshot_text, snapshot_structured, snapshot_url, snapshot_captured_at,
                is_snapshot, read_only, desensitized,
                hlc, machine_id, seq, created_at
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,NULL,NULL,NULL,NULL,NULL,NULL,0,1,0,?8,?9,?10,?11)",
            params![
                original_id.as_bytes(),
                version_id.as_bytes(),
                original_filename,
                outcome.format.as_str(),
                file_size,
                storage_key,
                checksum,
                osk.hlc.to_bytes(),
                osk.machine_id.as_bytes(),
                osk.seq as i64,
                now,
            ],
        )?;

        // ---- 4. 结构化内容（1:1）----
        let (content_id, csk) = self.idgen.next()?;
        let cols = outcome.structured.to_e05_columns();
        conn.execute(
            "INSERT INTO e05_resume_content (
                id, version_id, basic_info, job_intent, educations, works,
                projects, skills, languages, summary, field_source_map,
                raw_text, raw_text_sha256, desensitized,
                hlc, machine_id, seq, created_at
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'{}',?11,?12,0,?13,?14,?15,?16)",
            params![
                content_id.as_bytes(),
                version_id.as_bytes(),
                cols.basic_info,
                cols.job_intent,
                cols.educations,
                cols.works,
                cols.projects,
                cols.skills,
                cols.languages,
                cols.summary,
                outcome.raw_text,
                outcome.raw_text_sha256,
                csk.hlc.to_bytes(),
                csk.machine_id.as_bytes(),
                csk.seq as i64,
                now,
            ],
        )?;

        // ---- 5. 全文检索索引（仅已入库版本，AC-34）----
        let structured_text = build_fts_structured(&outcome.structured);
        conn.execute(
            "INSERT INTO resume_fts (version_id, talent_id, structured, raw_text)
             VALUES (?1,?2,?3,?4)",
            params![
                version_id.to_string(),
                talent_id.to_string(),
                structured_text,
                outcome.raw_text,
            ],
        )?;

        // ---- 6. 设为当前版本（尊重锁定，FR-020）----
        let locked: i64 = conn.query_row(
            "SELECT current_version_locked FROM e02_talent WHERE id = ?1",
            params![talent_id.as_bytes()],
            |r| r.get(0),
        )?;
        if locked == 0 {
            conn.execute(
                "UPDATE e03_resume_version SET is_current = 0 WHERE talent_id = ?1",
                params![talent_id.as_bytes()],
            )?;
            conn.execute(
                "UPDATE e03_resume_version SET is_current = 1 WHERE id = ?1",
                params![version_id.as_bytes()],
            )?;
            conn.execute(
                "UPDATE e02_talent SET current_version_id = ?1, updated_at = ?2 WHERE id = ?3",
                params![version_id.as_bytes(), now, talent_id.as_bytes()],
            )?;
        }

        // ---- 7. 派生投影重算（FR-021）----
        if locked == 0 {
            let derived = outcome.structured.derive();
            conn.execute(
                "UPDATE e02_talent SET
                    derived_city = ?1, derived_degree = ?2, derived_school = ?3,
                    derived_major = ?4, derived_company = ?5, derived_title = ?6,
                    derived_first_work_ym = ?7, updated_at = ?8
                 WHERE id = ?9",
                params![
                    derived.derived_city,
                    derived.derived_degree,
                    derived.derived_school,
                    derived.derived_major,
                    derived.derived_company,
                    derived.derived_title,
                    derived.derived_first_work_ym,
                    now,
                    talent_id.as_bytes(),
                ],
            )?;
        }

        // ---- 8. 时间线事件 ----
        // 事件类型必须在 FR-043 目录内（M0 触发器强制校验）
        self.append_event("talent_created", "talent", Some(talent_id), None)?;
        self.append_event("version_uploaded", "version", Some(version_id), None)?;
        if locked == 0 {
            self.append_event(
                "version_set_current",
                "version",
                Some(version_id),
                Some(json!({ "version_no": version_no }).to_string()),
            )?;
        }

        Ok(PersistOutcome {
            talent_id,
            version_id,
            original_id,
            version_no,
            is_new_talent,
            dedup_limited: outcome.verdict.dedup_limited,
        })
    }

    /// 追加时间线事件（只追加，AC-47）。
    ///
    /// # Errors
    ///
    /// 事件类型不在 FR-043 目录内或 DB 约束失败返回错误。
    pub fn append_event(
        &self,
        event_type: &str,
        object_type: &str,
        object_id: Option<Uuid>,
        after_value: Option<String>,
    ) -> Result<()> {
        let (id, sk) = self.idgen.next()?;
        let ev = TimelineEvent {
            id,
            occurred_at: now_ms() as i64,
            operator_id: self.operator_id,
            operator_name: self.operator_name.clone(),
            event_type: event_type.to_string(),
            object_type: object_type.to_string(),
            object_id,
            before_value: None,
            after_value,
            note: None,
            desensitized: false,
            sanitize_kind: "none".to_string(),
            sort_key: sk,
        };
        self.db.insert_timeline(&ev)?;
        Ok(())
    }

    /// 创建导入任务。
    ///
    /// # Errors
    ///
    /// DB 约束失败返回错误。
    pub fn create_task(
        &self,
        mode: ImportMode,
        total: i64,
        batch_key: &str,
        retry_of: Option<Uuid>,
    ) -> Result<ImportTask> {
        let (id, sk) = self.idgen.next()?;
        let now = now_ms() as i64;
        let task = ImportTask {
            id,
            mode,
            started_at: now,
            ended_at: None,
            counts: TaskCounts {
                total,
                ..Default::default()
            },
            status: TaskStatus::Running,
            batch_idempotency_key: batch_key.to_string(),
            retry_of_task_id: retry_of,
            note: None,
            sort_key: sk,
            created_by_id: self.operator_id,
            created_by_name: self.operator_name.clone(),
        };

        self.db.conn().execute(
            "INSERT INTO e27_import_task (
                id, import_mode, started_at, ended_at,
                total_count, success_count, failed_count, duplicate_count,
                pending_count, cancelled_count, not_executed_count,
                status, batch_idempotency_key, retry_of_task_id, note,
                hlc, machine_id, seq, created_by_id, created_by_name
            ) VALUES (?1,?2,?3,NULL,?4,0,0,0,0,0,0,'running',?5,?6,NULL,?7,?8,?9,?10,?11)",
            params![
                id.as_bytes(),
                mode.as_str(),
                now,
                total,
                batch_key,
                retry_of.map(|u| *u.as_bytes()),
                sk.hlc.to_bytes(),
                sk.machine_id.as_bytes(),
                sk.seq as i64,
                self.operator_id.as_bytes(),
                self.operator_name,
            ],
        )?;

        self.append_event("import_started", "import_task", Some(id), None)?;
        Ok(task)
    }

    /// 写入条目结果。
    ///
    /// # Errors
    ///
    /// DB 约束失败返回错误。
    pub fn insert_item(&self, item: &ImportItem) -> Result<()> {
        self.db.conn().execute(
            "INSERT INTO import_item_result (
                id, task_id, item_seq, file_name, file_path_snapshot, file_size,
                file_checksum, item_idempotency_key, result, failure_stage, failure_code,
                talent_id, version_id, pending_item_id, retry_count, last_retry_at,
                processed_at, hlc, machine_id, seq
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
            params![
                item.id.as_bytes(),
                item.task_id.as_bytes(),
                item.item_seq,
                item.file_name,
                item.file_path_snapshot,
                item.file_size,
                item.file_checksum,
                item.item_idempotency_key,
                item.result.as_str(),
                item.failure_stage.map(|s| s.as_str()),
                item.failure_code.map(|c| c.as_str()),
                item.talent_id.map(|u| *u.as_bytes()),
                item.version_id.map(|u| *u.as_bytes()),
                item.pending_item_id.map(|u| *u.as_bytes()),
                item.retry_count,
                item.last_retry_at,
                item.processed_at,
                item.sort_key.hlc.to_bytes(),
                item.sort_key.machine_id.as_bytes(),
                item.sort_key.seq as i64,
            ],
        )?;
        Ok(())
    }

    /// 更新条目结果（状态机转移）。
    ///
    /// # Errors
    ///
    /// DB 约束失败返回错误。
    pub fn update_item_result(
        &self,
        item_id: Uuid,
        result: ItemResult,
        failure_code: Option<fangcunge_parse_core::FailureCode>,
        failure_stage: Option<fangcunge_parse_core::FailureStage>,
        talent_id: Option<Uuid>,
        version_id: Option<Uuid>,
    ) -> Result<()> {
        let now = now_ms() as i64;
        self.db.conn().execute(
            "UPDATE import_item_result SET
                result = ?1, failure_code = ?2, failure_stage = ?3,
                talent_id = ?4, version_id = ?5, processed_at = ?6
             WHERE id = ?7",
            params![
                result.as_str(),
                failure_code.map(|c| c.as_str()),
                failure_stage.map(|s| s.as_str()),
                talent_id.map(|u| *u.as_bytes()),
                version_id.map(|u| *u.as_bytes()),
                now,
                item_id.as_bytes(),
            ],
        )?;
        Ok(())
    }

    /// 重算并更新任务计数（AC-68 三处一致）。
    ///
    /// # Errors
    ///
    /// 守恒被破坏或 DB 失败返回错误。
    pub fn refresh_task_counts(&self, task_id: Uuid) -> Result<TaskCounts> {
        let conn = self.db.conn();
        let total: i64 = conn.query_row(
            "SELECT total_count FROM e27_import_task WHERE id = ?1",
            params![task_id.as_bytes()],
            |r| r.get(0),
        )?;

        let counts = conn.query_row(
            "SELECT
                COALESCE(SUM(result='success'),0),
                COALESCE(SUM(result='failed'),0),
                COALESCE(SUM(result='duplicate'),0),
                COALESCE(SUM(result='pending'),0),
                COALESCE(SUM(result='cancelled'),0),
                COALESCE(SUM(result='not_executed'),0)
             FROM import_item_result WHERE task_id = ?1",
            params![task_id.as_bytes()],
            |r| {
                Ok(TaskCounts {
                    total,
                    success: r.get(0)?,
                    failed: r.get(1)?,
                    duplicate: r.get(2)?,
                    pending: r.get(3)?,
                    cancelled: r.get(4)?,
                    not_executed: r.get(5)?,
                })
            },
        )?;

        conn.execute(
            "UPDATE e27_import_task SET
                success_count = ?1, failed_count = ?2, duplicate_count = ?3,
                pending_count = ?4, cancelled_count = ?5, not_executed_count = ?6
             WHERE id = ?7",
            params![
                counts.success,
                counts.failed,
                counts.duplicate,
                counts.pending,
                counts.cancelled,
                counts.not_executed,
                task_id.as_bytes(),
            ],
        )?;

        Ok(counts)
    }

    /// 终结任务（触发守恒校验）。
    ///
    /// # Errors
    ///
    /// 守恒被破坏返回 [`ImportError::Conservation`]（AC-68）。
    pub fn finalize_task(&self, task_id: Uuid, status: TaskStatus) -> Result<TaskCounts> {
        let counts = self.refresh_task_counts(task_id)?;
        let now = now_ms() as i64;

        // 守恒校验：终结时差额必须为 0
        if !counts.is_conserved() {
            return Err(ImportError::Conservation(format!(
                "任务 {task_id} 守恒被破坏：total={} 六类和={} 差额={}",
                counts.total,
                counts.total - counts.diff(),
                counts.diff()
            )));
        }

        self.db.conn().execute(
            "UPDATE e27_import_task SET status = ?1, ended_at = ?2 WHERE id = ?3",
            params![status.as_str(), now, task_id.as_bytes()],
        )?;
        Ok(counts)
    }

    /// 按幂等键查已入库记录（中断恢复不重复处理，FR-005⑤）。
    ///
    /// # Errors
    ///
    /// DB 查询失败返回错误。
    pub fn find_by_idempotency_key(&self, key: &str) -> Result<Option<ItemResult>> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare(
            "SELECT result FROM import_item_result WHERE item_idempotency_key = ?1 LIMIT 1",
        )?;
        let mut rows = stmt.query(params![key])?;
        if let Some(row) = rows.next()? {
            let s: String = row.get(0)?;
            return Ok(ItemResult::from_str(&s));
        }
        Ok(None)
    }

    /// 标记中断任务的解析中条目回退为排队（FR-005⑤）。
    ///
    /// # Errors
    ///
    /// DB 失败返回错误。
    pub fn rollback_parsing_items(&self, task_id: Uuid) -> Result<usize> {
        let n = self.db.conn().execute(
            "UPDATE import_item_result SET result = 'queued'
             WHERE task_id = ?1 AND result = 'parsing'",
            params![task_id.as_bytes()],
        )?;
        Ok(n)
    }

    /// 标记排队条目为未执行（放弃/任务级取消，FR-005⑤⑧）。
    ///
    /// # Errors
    ///
    /// DB 失败返回错误。
    pub fn mark_queued_not_executed(&self, task_id: Uuid) -> Result<usize> {
        let n = self.db.conn().execute(
            "UPDATE import_item_result SET result = 'not_executed'
             WHERE task_id = ?1 AND result = 'queued'",
            params![task_id.as_bytes()],
        )?;
        Ok(n)
    }

    /// 创建疑似重复待处理事项（E28，**严禁自动合并**，AC-36）。
    ///
    /// # Errors
    ///
    /// DB 失败返回错误。
    pub fn create_pending_item(
        &self,
        talent_id: Option<Uuid>,
        related_talent_id: Option<Uuid>,
        import_item_id: Option<Uuid>,
        payload: &str,
    ) -> Result<Uuid> {
        let (id, sk) = self.idgen.next()?;
        let now = now_ms() as i64;
        self.db.conn().execute(
            "INSERT INTO e28_pending_item (
                id, kind, status, talent_id, related_talent_id, import_item_id,
                payload, payload_expired, created_at, remind_at, expires_at,
                resolved_at, resolved_by_id, resolved_by_name, resolution,
                hlc, machine_id, seq
            ) VALUES (?1,'suspected_duplicate','pending',?2,?3,?4,?5,0,?6,?7,?8,NULL,NULL,NULL,NULL,?9,?10,?11)",
            params![
                id.as_bytes(),
                talent_id.map(|u| *u.as_bytes()),
                related_talent_id.map(|u| *u.as_bytes()),
                import_item_id.map(|u| *u.as_bytes()),
                payload,
                now,
                now + 30 * 24 * 3600 * 1000, // 30 天提醒
                now + 90 * 24 * 3600 * 1000, // 90 天过期
                sk.hlc.to_bytes(),
                sk.machine_id.as_bytes(),
                sk.seq as i64,
            ],
        )?;
        self.append_event("dedup_pending_created", "pending_item", Some(id), None)?;
        Ok(id)
    }
}

/// 手机号归一化（0.7 规则，判重用）。
#[must_use]
pub fn normalize_phone(raw: &str) -> String {
    // 1. 去除空格、连字符、括号、点号
    let mut digits = String::new();
    for c in raw.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        }
    }
    // 2. 去除国际前缀（仅当后续为 11 位中国大陆号码时）
    for prefix in ["0086", "86"] {
        if let Some(rest) = digits.strip_prefix(prefix) {
            if rest.len() == 11 && rest.starts_with('1') {
                return rest.to_string();
            }
        }
    }
    // 3. 中国大陆手机号保留 11 位纯数字
    if digits.len() == 11 && digits.starts_with('1') {
        return digits;
    }
    // 其余：去空白后原值
    digits
}

/// 构造 FTS 结构化检索文本。
fn build_fts_structured(s: &fangcunge_resume_struct::StructuredResume) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(v) = &s.basic_info.name {
        parts.push(v.clone());
    }
    if let Some(v) = &s.basic_info.city {
        parts.push(v.clone());
    }
    if let Some(v) = &s.job_intent.expect_position {
        parts.push(v.clone());
    }
    for e in &s.educations {
        if let Some(v) = &e.school {
            parts.push(v.clone());
        }
        if let Some(v) = &e.major {
            parts.push(v.clone());
        }
    }
    for w in &s.works {
        if let Some(v) = &w.company {
            parts.push(v.clone());
        }
        if let Some(v) = &w.position {
            parts.push(v.clone());
        }
    }
    for p in &s.projects {
        if let Some(v) = &p.name {
            parts.push(v.clone());
        }
    }
    for sk in &s.skills {
        parts.push(sk.name.clone());
    }
    parts.join(" ")
}

fn uuid_from_slice(b: &[u8]) -> Result<Uuid> {
    let arr: [u8; 16] = b
        .try_into()
        .map_err(|_| ImportError::InvalidArgument("UUID 长度非 16 字节".into()))?;
    Ok(Uuid::from_bytes(arr))
}

/// 格式显示名（供界面）。
#[must_use]
pub fn format_display(f: FileFormat) -> &'static str {
    match f {
        FileFormat::Pdf => "PDF",
        FileFormat::Doc => "Word 97-2003",
        FileFormat::Docx => "Word",
        FileFormat::Ppt => "PowerPoint 97-2003",
        FileFormat::Pptx => "PowerPoint",
        FileFormat::Png => "PNG 图片",
        FileFormat::Jpg => "JPG 图片",
        FileFormat::Jpeg => "JPEG 图片",
        FileFormat::Html => "HTML 网页",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_mobile_keeps_11_digits() {
        assert_eq!(normalize_phone("138 0013 8000"), "13800138000");
        assert_eq!(normalize_phone("138-0013-8000"), "13800138000");
        assert_eq!(normalize_phone("(138) 0013 8000"), "13800138000");
        assert_eq!(normalize_phone("138.0013.8000"), "13800138000");
    }

    #[test]
    fn normalize_strips_china_prefix() {
        assert_eq!(normalize_phone("+86 13800138000"), "13800138000");
        assert_eq!(normalize_phone("008613800138000"), "13800138000");
        assert_eq!(normalize_phone("8613800138000"), "13800138000");
    }

    #[test]
    fn normalize_keeps_non_mobile_as_digits() {
        // 固话/国际号不做本地化，仅去分隔符
        assert_eq!(normalize_phone("010-8888 6666"), "01088886666");
        assert_eq!(normalize_phone("+1 555 0100"), "15550100");
    }

    #[test]
    fn normalize_does_not_strip_prefix_for_landline() {
        // 86 前缀后不是 11 位手机号 → 不剥离
        assert_eq!(normalize_phone("86 010 88886666"), "8601088886666");
    }

    #[test]
    fn counts_conservation_check() {
        let c = TaskCounts {
            total: 5,
            success: 3,
            failed: 1,
            duplicate: 1,
            ..Default::default()
        };
        assert!(c.is_conserved());

        let bad = TaskCounts {
            total: 5,
            success: 3,
            ..Default::default()
        };
        assert!(!bad.is_conserved());
        assert_eq!(bad.diff(), 2);
    }
}
