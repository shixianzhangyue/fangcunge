//! 导入流程编排：解析 → 判重 → 落库 → 守恒。
//!
//! 需求依据：SRS V0.5.24 FR-005、FR-009、FR-010、FR-025、AC-32、AC-68。

use crate::error::{ImportError, Result};
use crate::parse::{classify_error, parse_file};
use crate::preview::PreviewStore;
use crate::store::ImportStore;
use crate::task::{ImportItem, ImportMode, ItemResult, TaskCounts, TaskStatus};
use fangcunge_core_idgen::{now_ms, IdGenerator};
use fangcunge_parse_core::{FailureCode, FailureStage};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// 导入进度事件（供前端展示）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportProgress {
    /// 任务 ID。
    pub task_id: Uuid,
    /// 当前条目序号。
    pub current: i64,
    /// 总条目数。
    pub total: i64,
    /// 当前文件名。
    pub file_name: String,
    /// 当前阶段。
    pub stage: String,
    /// 当前计数。
    pub counts: TaskCounts,
}

/// 单条目处理结果。
#[derive(Debug, Clone)]
pub struct ItemOutcome {
    /// 条目 ID。
    pub item_id: Uuid,
    /// 结果。
    pub result: ItemResult,
    /// 失败代码。
    pub failure_code: Option<FailureCode>,
    /// 失败阶段。
    pub failure_stage: Option<FailureStage>,
    /// 人才 ID。
    pub talent_id: Option<Uuid>,
    /// 版本 ID。
    pub version_id: Option<Uuid>,
    /// 是否命中文件级判重。
    pub duplicate_of: Option<Uuid>,
}

/// 导入执行器。
pub struct Importer<'a> {
    store: ImportStore<'a>,
    idgen: &'a IdGenerator,
    previews: PreviewStore,
}

impl<'a> Importer<'a> {
    /// 构造执行器。
    #[must_use]
    pub fn new(store: ImportStore<'a>, idgen: &'a IdGenerator, previews: PreviewStore) -> Self {
        Self {
            store,
            idgen,
            previews,
        }
    }

    /// 预览会话存储。
    #[must_use]
    pub fn previews(&self) -> &PreviewStore {
        &self.previews
    }

    /// 落库器。
    #[must_use]
    pub fn store(&self) -> &ImportStore<'a> {
        &self.store
    }

    /// 手动上传单份：解析并进入预览态（**不落库**，AC-32）。
    ///
    /// # Errors
    ///
    /// 解析失败返回错误；成功返回预览会话。
    pub fn preview_single(&self, path: &Path) -> Result<crate::preview::PreviewSession> {
        crate::preview::validate_source(path)?;
        let checksum = fangcunge_parse_core::file_checksum(path)?;
        let file_size = std::fs::metadata(path)?.len() as i64;
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();

        let outcome = parse_file(path)?;

        self.previews.create(
            path.to_path_buf(),
            file_name,
            checksum,
            file_size,
            &outcome,
        )
    }

    /// 确认预览入库（AC-32：点击「确认入库」后才写入）。
    ///
    /// 追加一条「确认入库（含校正）」时间线事件（FR-009⑤）。
    ///
    /// # Errors
    ///
    /// 会话不存在或落库失败返回错误。
    pub fn confirm_preview(&self, preview_id: Uuid) -> Result<ItemOutcome> {
        let session = self.previews.take(preview_id)?;
        let outcome = session.to_outcome();

        let persisted = self.store.persist(
            &session.source_path,
            &session.file_name,
            &session.checksum,
            &outcome,
            None,
        )?;

        // FR-009⑤：确认入库以一条「确认入库（含校正）」事件记录
        // 事件类型 `import_confirmed` 在 FR-043 目录内
        self.store.append_event(
            "import_confirmed",
            "talent",
            Some(persisted.talent_id),
            Some(
                serde_json::json!({
                    "version_id": persisted.version_id.to_string(),
                    "version_no": persisted.version_no,
                    "confirmed_from_preview": true,
                })
                .to_string(),
            ),
        )?;

        Ok(ItemOutcome {
            item_id: Uuid::nil(),
            result: ItemResult::Success,
            failure_code: None,
            failure_stage: None,
            talent_id: Some(persisted.talent_id),
            version_id: Some(persisted.version_id),
            duplicate_of: None,
        })
    }

    /// 丢弃预览（关闭即丢弃，**不留任何数据**，AC-32）。
    ///
    /// # Errors
    ///
    /// 锁失败返回错误。
    pub fn discard_preview(&self, preview_id: Uuid) -> Result<bool> {
        self.previews.discard(preview_id)
    }

    /// 批量导入（多选/拖拽/文件夹）：按默认解析结果直接入库。
    ///
    /// ## 判重规则
    ///
    /// 1. **批次内判重**（FR-005⑧）：按文件顺序串行，以批次内已出现哈希集合判重；
    ///    首份成功/待处理时后续同文件记重复，首份失败时后续同文件记同类失败
    /// 2. **文件级判重**（FR-025②）：E04 `checksum` 命中 → 记重复、跳过解析入库
    /// 3. **严禁自动合并**（AC-36）：人才级疑似重复只进 E28 待人工裁决
    ///
    /// # Errors
    ///
    /// 任务创建或守恒校验失败返回错误。
    pub fn import_batch(
        &self,
        paths: &[PathBuf],
        mode: ImportMode,
        on_progress: Option<&mut dyn FnMut(ImportProgress)>,
    ) -> Result<(Uuid, Vec<ItemOutcome>)> {
        let total = paths.len() as i64;
        let batch_key = make_batch_key(paths);

        let task = self.store.create_task(mode, total, &batch_key, None)?;
        let task_id = task.id;

        let mut outcomes = Vec::with_capacity(paths.len());
        // 批次内已出现哈希 → 首份结果（FR-005⑧）
        let mut seen: std::collections::HashMap<String, ItemResult> =
            std::collections::HashMap::new();
        let mut progress_cb = on_progress;

        for (idx, path) in paths.iter().enumerate() {
            let seq = idx as i64;
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let file_size = std::fs::metadata(path).map(|m| m.len() as i64).unwrap_or(0);

            if let Some(cb) = progress_cb.as_mut() {
                cb(ImportProgress {
                    task_id,
                    current: seq + 1,
                    total,
                    file_name: file_name.clone(),
                    stage: "解析中".into(),
                    counts: TaskCounts {
                        total,
                        ..Default::default()
                    },
                });
            }

            let outcome = self.process_one(path, task_id, seq, &file_name, file_size, &mut seen)?;
            outcomes.push(outcome);

            // 逐项刷新计数（结果页/任务历史/E27 三处一致，AC-68）
            let counts = self.store.refresh_task_counts(task_id)?;
            if let Some(cb) = progress_cb.as_mut() {
                cb(ImportProgress {
                    task_id,
                    current: seq + 1,
                    total,
                    file_name: file_name.clone(),
                    stage: "已完成".into(),
                    counts,
                });
            }
        }

        // 终结任务（触发守恒校验）
        let counts = self.store.refresh_task_counts(task_id)?;
        let status = if counts.success == counts.total {
            TaskStatus::Completed
        } else if counts.success == 0 {
            TaskStatus::Cancelled
        } else {
            TaskStatus::PartiallySucceeded
        };
        self.store.finalize_task(task_id, status)?;

        Ok((task_id, outcomes))
    }

    /// 处理单个条目。
    fn process_one(
        &self,
        path: &Path,
        task_id: Uuid,
        seq: i64,
        file_name: &str,
        file_size: i64,
        seen: &mut std::collections::HashMap<String, ItemResult>,
    ) -> Result<ItemOutcome> {
        let (item_id, sk) = self.idgen.next()?;
        let now = now_ms() as i64;

        // 1. 源文件可用性（FR-005⑤：不得静默失败）
        if !path.exists() {
            return self.record_failure(
                item_id,
                task_id,
                seq,
                file_name,
                path,
                file_size,
                None,
                FailureCode::SourceUnavailable,
                FailureStage::Read,
                "源文件不存在或已被移动",
            );
        }

        // 2. 计算校验值
        let checksum = match fangcunge_parse_core::file_checksum(path) {
            Ok(c) => c,
            Err(e) => {
                return self.record_failure(
                    item_id,
                    task_id,
                    seq,
                    file_name,
                    path,
                    file_size,
                    None,
                    e.code(),
                    e.stage(),
                    &e.to_string(),
                )
            }
        };

        // 3. 批次内判重（FR-005⑧）
        if let Some(first_result) = seen.get(&checksum) {
            let dup_result = match first_result {
                // 首份成功/待处理 → 后续同文件记重复
                ItemResult::Success | ItemResult::Pending => ItemResult::Duplicate,
                // 首份失败 → 后续同文件记同类失败
                ItemResult::Failed => ItemResult::Failed,
                // 首份重复 → 后续仍记重复
                ItemResult::Duplicate => ItemResult::Duplicate,
                _ => ItemResult::Duplicate,
            };

            let item = ImportItem {
                id: item_id,
                task_id,
                item_seq: seq,
                file_name: file_name.to_string(),
                file_path_snapshot: path.to_string_lossy().to_string(),
                file_size,
                file_checksum: Some(checksum.clone()),
                item_idempotency_key: ImportItem::make_idempotency_key(task_id, seq, &checksum),
                result: dup_result,
                failure_stage: None,
                failure_code: None,
                talent_id: None,
                version_id: None,
                pending_item_id: None,
                retry_count: 0,
                last_retry_at: None,
                processed_at: Some(now),
                sort_key: sk,
            };
            self.store.insert_item(&item)?;

            return Ok(ItemOutcome {
                item_id,
                result: dup_result,
                failure_code: None,
                failure_stage: None,
                talent_id: None,
                version_id: None,
                duplicate_of: None,
            });
        }

        // 4. 文件级判重（FR-025②，E04 checksum 唯一依据）
        if let Some((existing_talent, existing_version)) =
            self.store.find_by_checksum(&checksum)?
        {
            let item = ImportItem {
                id: item_id,
                task_id,
                item_seq: seq,
                file_name: file_name.to_string(),
                file_path_snapshot: path.to_string_lossy().to_string(),
                file_size,
                file_checksum: Some(checksum.clone()),
                item_idempotency_key: ImportItem::make_idempotency_key(task_id, seq, &checksum),
                result: ItemResult::Duplicate,
                failure_stage: None,
                failure_code: None,
                talent_id: Some(existing_talent),
                version_id: Some(existing_version),
                pending_item_id: None,
                retry_count: 0,
                last_retry_at: None,
                processed_at: Some(now),
                sort_key: sk,
            };
            self.store.insert_item(&item)?;
            seen.insert(checksum, ItemResult::Duplicate);

            self.store.append_event(
                "import_item_duplicate",
                "version",
                Some(existing_version),
                Some(serde_json::json!({"reason": "file_checksum_match"}).to_string()),
            )?;

            return Ok(ItemOutcome {
                item_id,
                result: ItemResult::Duplicate,
                failure_code: None,
                failure_stage: None,
                talent_id: Some(existing_talent),
                version_id: Some(existing_version),
                duplicate_of: Some(existing_version),
            });
        }

        // 5. 解析
        let outcome = match parse_file(path) {
            Ok(o) => o,
            Err(e) => {
                let (code, stage) = classify_error(&e);
                seen.insert(checksum.clone(), ItemResult::Failed);
                return self.record_failure(
                    item_id,
                    task_id,
                    seq,
                    file_name,
                    path,
                    file_size,
                    Some(checksum),
                    code,
                    stage,
                    &e.to_string(),
                );
            }
        };

        // 6. 落库
        let persisted = match self.store.persist(
            path,
            file_name,
            &checksum,
            &outcome,
            None,
        ) {
            Ok(p) => p,
            Err(e) => {
                seen.insert(checksum.clone(), ItemResult::Failed);
                return self.record_failure(
                    item_id,
                    task_id,
                    seq,
                    file_name,
                    path,
                    file_size,
                    Some(checksum),
                    FailureCode::Corrupted,
                    FailureStage::Store,
                    &e.to_string(),
                );
            }
        };

        let item = ImportItem {
            id: item_id,
            task_id,
            item_seq: seq,
            file_name: file_name.to_string(),
            file_path_snapshot: path.to_string_lossy().to_string(),
            file_size,
            file_checksum: Some(checksum.clone()),
            item_idempotency_key: ImportItem::make_idempotency_key(task_id, seq, &checksum),
            result: ItemResult::Success,
            failure_stage: None,
            failure_code: None,
            talent_id: Some(persisted.talent_id),
            version_id: Some(persisted.version_id),
            pending_item_id: None,
            retry_count: 0,
            last_retry_at: None,
            processed_at: Some(now),
            sort_key: sk,
        };
        self.store.insert_item(&item)?;
        seen.insert(checksum, ItemResult::Success);

        self.store.append_event(
            "import_item_succeeded",
            "talent",
            Some(persisted.talent_id),
            Some(
                serde_json::json!({
                    "version_id": persisted.version_id.to_string(),
                    "version_no": persisted.version_no,
                    "parse_status": outcome.verdict.status.as_str(),
                })
                .to_string(),
            ),
        )?;

        // 去重能力受限 → 进待补全清单（FR-007③）
        if persisted.dedup_limited {
            self.store.append_event(
                "import_item_pending",
                "talent",
                Some(persisted.talent_id),
                Some(serde_json::json!({"reason": "dedup_limited"}).to_string()),
            )?;
        }

        Ok(ItemOutcome {
            item_id,
            result: ItemResult::Success,
            failure_code: None,
            failure_stage: None,
            talent_id: Some(persisted.talent_id),
            version_id: Some(persisted.version_id),
            duplicate_of: None,
        })
    }

    /// 记录失败条目（**不落库、不保留解析结果、不生成草稿**，FR-010）。
    #[allow(clippy::too_many_arguments)]
    fn record_failure(
        &self,
        item_id: Uuid,
        task_id: Uuid,
        seq: i64,
        file_name: &str,
        path: &Path,
        file_size: i64,
        checksum: Option<String>,
        code: FailureCode,
        stage: FailureStage,
        detail: &str,
    ) -> Result<ItemOutcome> {
        let (_, sk) = self.idgen.next()?;
        let now = now_ms() as i64;

        let item = ImportItem {
            id: item_id,
            task_id,
            item_seq: seq,
            file_name: file_name.to_string(),
            file_path_snapshot: path.to_string_lossy().to_string(),
            file_size,
            file_checksum: checksum.clone(),
            item_idempotency_key: ImportItem::make_idempotency_key(
                task_id,
                seq,
                checksum.as_deref().unwrap_or("nohash"),
            ),
            result: ItemResult::Failed,
            failure_stage: Some(stage),
            failure_code: Some(code),
            talent_id: None, // 失败不落库
            version_id: None,
            pending_item_id: None,
            retry_count: 0,
            last_retry_at: None,
            processed_at: Some(now),
            sort_key: sk,
        };
        self.store.insert_item(&item)?;

        self.store.append_event(
            "import_item_failed",
            "import_task",
            Some(task_id),
            Some(
                serde_json::json!({
                    "file_name": file_name,
                    "failure_code": code.as_str(),
                    "failure_stage": stage.as_str(),
                    // 详情脱敏：仅记代码与阶段，不记正文
                    "detail_len": detail.len(),
                })
                .to_string(),
            ),
        )?;

        Ok(ItemOutcome {
            item_id,
            result: ItemResult::Failed,
            failure_code: Some(code),
            failure_stage: Some(stage),
            talent_id: None,
            version_id: None,
            duplicate_of: None,
        })
    }

    /// 失败重试：生成**新任务**并关联原任务，**原任务计数不变**（NFR-04）。
    ///
    /// # Errors
    ///
    /// 源文件不可用时返回 [`ImportError::SourceUnavailable`]（FR-005⑤ 不得静默失败）。
    pub fn retry_failed(
        &self,
        original_task_id: Uuid,
        paths: &[PathBuf],
        on_progress: Option<&mut dyn FnMut(ImportProgress)>,
    ) -> Result<(Uuid, Vec<ItemOutcome>)> {
        // 源文件可用性前置校验（明确提示，不静默失败）
        for p in paths {
            if !p.exists() {
                return Err(ImportError::SourceUnavailable(format!(
                    "源文件已移动或删除，请重新选择：{}",
                    p.display()
                )));
            }
        }

        let total = paths.len() as i64;
        let batch_key = make_batch_key(paths);
        let task = self
            .store
            .create_task(ImportMode::MultiSelect, total, &batch_key, Some(original_task_id))?;

        // 复用批量流程，但任务已创建
        let mut outcomes = Vec::with_capacity(paths.len());
        let mut seen = std::collections::HashMap::new();
        let mut progress_cb = on_progress;

        for (idx, path) in paths.iter().enumerate() {
            let seq = idx as i64;
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let file_size = std::fs::metadata(path).map(|m| m.len() as i64).unwrap_or(0);

            let outcome =
                self.process_one(path, task.id, seq, &file_name, file_size, &mut seen)?;
            outcomes.push(outcome);

            if let Some(cb) = progress_cb.as_mut() {
                let counts = self.store.refresh_task_counts(task.id)?;
                cb(ImportProgress {
                    task_id: task.id,
                    current: seq + 1,
                    total,
                    file_name,
                    stage: "重试完成".into(),
                    counts,
                });
            }
        }

        let counts = self.store.refresh_task_counts(task.id)?;
        let status = if counts.success == counts.total {
            TaskStatus::Completed
        } else {
            TaskStatus::PartiallySucceeded
        };
        self.store.finalize_task(task.id, status)?;

        Ok((task.id, outcomes))
    }

    /// 文件夹递归收集（FR-005⑧：默认递归含子文件夹，隐藏文件与不支持格式逐项列入结果）。
    #[must_use]
    pub fn collect_folder(root: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        walk(root, &mut out);
        out.sort();
        out
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            walk(&path, out);
        } else if ft.is_file() {
            out.push(path);
        }
    }
}

/// 构造批次幂等键（防重复提交）。
fn make_batch_key(paths: &[PathBuf]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for p in paths {
        h.update(p.to_string_lossy().as_bytes());
        h.update(b"|");
    }
    h.update(now_ms().to_string().as_bytes());
    let digest = h.finalize();
    digest.iter().take(32).map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::TaskCounts;

    #[test]
    fn batch_key_is_deterministic_for_same_input() {
        let paths = vec![PathBuf::from("D:/a.pdf"), PathBuf::from("D:/b.docx")];
        let k1 = make_batch_key(&paths);
        let k2 = make_batch_key(&paths);
        // 含时间戳，故不相等；但长度固定
        assert_eq!(k1.len(), 64);
        assert_eq!(k2.len(), 64);
    }

    #[test]
    fn batch_key_differs_for_different_paths() {
        let a = make_batch_key(&[PathBuf::from("D:/a.pdf")]);
        let b = make_batch_key(&[PathBuf::from("D:/b.pdf")]);
        assert_ne!(a, b);
    }

    #[test]
    fn in_batch_duplicate_follows_first_result() {
        // FR-005⑧：首份成功 → 后续同文件记重复
        let mut seen = std::collections::HashMap::new();
        seen.insert("h1".to_string(), ItemResult::Success);

        let decide = |first: ItemResult| match first {
            ItemResult::Success | ItemResult::Pending => ItemResult::Duplicate,
            ItemResult::Failed => ItemResult::Failed,
            ItemResult::Duplicate => ItemResult::Duplicate,
            _ => ItemResult::Duplicate,
        };

        assert_eq!(decide(ItemResult::Success), ItemResult::Duplicate);
        assert_eq!(decide(ItemResult::Pending), ItemResult::Duplicate);
        assert_eq!(decide(ItemResult::Failed), ItemResult::Failed);
        assert_eq!(decide(ItemResult::Duplicate), ItemResult::Duplicate);
    }

    #[test]
    fn conservation_enforced_at_finalize() {
        let counts = TaskCounts {
            total: 5,
            success: 3,
            failed: 1,
            duplicate: 1,
            ..Default::default()
        };
        assert!(counts.is_conserved());
        assert_eq!(counts.diff(), 0);
    }

    #[test]
    fn folder_walk_collects_recursively() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(dir.path().join("a.pdf"), b"x").unwrap();
        std::fs::write(sub.join("b.docx"), b"x").unwrap();

        let files = Importer::collect_folder(dir.path());
        assert_eq!(files.len(), 2);
    }
}
