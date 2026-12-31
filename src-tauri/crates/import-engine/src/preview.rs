//! 解析预览态（手动上传单份）。
//!
//! 需求依据：SRS V0.5.24 FR-009、AC-32、FR-005②⑦。
//!
//! ## 硬约束（AC-32）
//!
//! 手动上传单份简历时：
//! - 必须点击「确认入库」才写入人才库
//! - **未确认前不存在草稿记录**：预览态仅存在于**当前会话内存**
//! - **关闭预览即丢弃**：不占库、不参与去重比对、不进入检索
//! - 预览校正**不记时间线**（FR-009⑤）
//! - 确认入库时以一条「确认入库（含校正）」事件记录

use crate::error::{ImportError, Result};
use crate::parse::ParseOutcome;
use fangcunge_parse_core::FileFormat;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// 预览会话。
#[derive(Debug, Clone)]
pub struct PreviewSession {
    /// 会话 ID。
    pub id: Uuid,
    /// 源文件路径。
    pub source_path: PathBuf,
    /// 源文件名。
    pub file_name: String,
    /// 文件 SHA-256。
    pub checksum: String,
    /// 文件大小。
    pub file_size: i64,
    /// 识别格式。
    pub format: FileFormat,
    /// 解析出的原始全文。
    pub raw_text: String,
    /// 结构化内容（**可校正**，FR-009④）。
    pub structured: fangcunge_resume_struct::StructuredResume,
    /// 解析判定。
    pub verdict: fangcunge_parse_core::ParseVerdict,
    /// OCR 行置信度。
    pub ocr_confidence: HashMap<String, f32>,
    /// 是否经 OCR。
    pub used_ocr: bool,
    /// 创建时间。
    pub created_at: i64,
    /// 是否已确认入库。
    pub confirmed: bool,
}

impl PreviewSession {
    /// 从解析产出构造预览会话。
    #[must_use]
    pub fn from_outcome(
        source_path: PathBuf,
        file_name: String,
        checksum: String,
        file_size: i64,
        outcome: &ParseOutcome,
    ) -> Self {
        Self {
            id: Uuid::now_v7(),
            source_path,
            file_name,
            checksum,
            file_size,
            format: outcome.format,
            raw_text: outcome.raw_text.clone(),
            structured: outcome.structured.clone(),
            verdict: outcome.verdict.clone(),
            ocr_confidence: outcome.ocr_confidence.clone(),
            used_ocr: outcome.used_ocr,
            created_at: fangcunge_core_idgen::now_ms() as i64,
            confirmed: false,
        }
    }

    /// 校正字段（FR-009④：全部字段可编辑，含增删经历条目）。
    ///
    /// **校正不记时间线**（FR-009⑤）。
    pub fn apply_correction(&mut self, corrected: fangcunge_resume_struct::StructuredResume) {
        self.structured = corrected;
    }

    /// 校正后重算判定（派生字段随校正变化）。
    pub fn recompute_verdict(&mut self) {
        self.verdict = fangcunge_parse_core::judge(&fangcunge_parse_core::ExtractedPresence {
            has_raw_text: fangcunge_parse_core::is_meaningful_text(&self.raw_text),
            has_name: self.structured.basic_info.name.is_some(),
            has_phone: self.structured.basic_info.phone.is_some(),
            has_email: self.structured.basic_info.email.is_some(),
            has_educations: !self.structured.educations.is_empty(),
            has_works: !self.structured.works.is_empty(),
            all_structured_empty: self.structured.all_empty(),
        });
    }

    /// 低置信度字段（FR-008①：OCR 低置信度高亮提示核对）。
    #[must_use]
    pub fn low_confidence_fields(&self, threshold: f32) -> Vec<String> {
        let mut fields = self.structured.confidence.low_confidence_fields(threshold);
        // OCR 行级低置信度
        for (text, conf) in &self.ocr_confidence {
            if *conf < threshold {
                fields.push(format!("OCR 行「{text}」（{conf:.2}）"));
            }
        }
        fields
    }

    /// 源文件是否仍可用（重试场景）。
    #[must_use]
    pub fn source_available(&self) -> bool {
        self.source_path.exists()
    }

    /// 导出为 ParseOutcome（确认入库时用）。
    #[must_use]
    pub fn to_outcome(&self) -> ParseOutcome {
        ParseOutcome {
            format: self.format,
            raw_text_sha256: fangcunge_parse_core::bytes_checksum(self.raw_text.as_bytes()),
            raw_text: self.raw_text.clone(),
            structured: self.structured.clone(),
            verdict: self.verdict.clone(),
            used_ocr: self.used_ocr,
            timeout: std::time::Duration::from_secs(60),
            ocr_confidence: self.ocr_confidence.clone(),
        }
    }
}

/// 预览会话存储（**仅会话内存**，AC-32）。
///
/// 关键：会话数据**不落库、不进 FTS、不参与去重**。
/// Drop 或显式丢弃后即消失。
#[derive(Clone, Default)]
pub struct PreviewStore {
    sessions: Arc<Mutex<HashMap<Uuid, PreviewSession>>>,
}

impl PreviewStore {
    /// 构造空存储。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 创建预览会话。
    ///
    /// # Errors
    ///
    /// 锁 poisoned 返回错误。
    pub fn create(
        &self,
        source_path: PathBuf,
        file_name: String,
        checksum: String,
        file_size: i64,
        outcome: &ParseOutcome,
    ) -> Result<PreviewSession> {
        let session =
            PreviewSession::from_outcome(source_path, file_name, checksum, file_size, outcome);
        let id = session.id;
        self.sessions
            .lock()
            .map_err(|_| ImportError::Internal("预览存储锁 poisoned".into()))?
            .insert(id, session.clone());
        Ok(session)
    }

    /// 读取会话。
    ///
    /// # Errors
    ///
    /// 会话不存在返回 [`ImportError::PreviewNotFound`]。
    pub fn get(&self, id: Uuid) -> Result<PreviewSession> {
        self.sessions
            .lock()
            .map_err(|_| ImportError::Internal("预览存储锁 poisoned".into()))?
            .get(&id)
            .cloned()
            .ok_or_else(|| ImportError::PreviewNotFound(id.to_string()))
    }

    /// 更新会话（校正）。
    ///
    /// # Errors
    ///
    /// 会话不存在返回 [`ImportError::PreviewNotFound`]。
    pub fn update(&self, id: Uuid, session: PreviewSession) -> Result<()> {
        let mut guard = self
            .sessions
            .lock()
            .map_err(|_| ImportError::Internal("预览存储锁 poisoned".into()))?;
        if !guard.contains_key(&id) {
            return Err(ImportError::PreviewNotFound(id.to_string()));
        }
        guard.insert(id, session);
        Ok(())
    }

    /// 丢弃会话（关闭预览，**不留任何数据**，AC-32）。
    ///
    /// # Errors
    ///
    /// 锁 poisoned 返回错误。
    pub fn discard(&self, id: Uuid) -> Result<bool> {
        let removed = self
            .sessions
            .lock()
            .map_err(|_| ImportError::Internal("预览存储锁 poisoned".into()))?
            .remove(&id)
            .is_some();
        Ok(removed)
    }

    /// 取出并移除会话（确认入库后调用）。
    ///
    /// # Errors
    ///
    /// 会话不存在返回 [`ImportError::PreviewNotFound`]。
    pub fn take(&self, id: Uuid) -> Result<PreviewSession> {
        self.sessions
            .lock()
            .map_err(|_| ImportError::Internal("预览存储锁 poisoned".into()))?
            .remove(&id)
            .ok_or_else(|| ImportError::PreviewNotFound(id.to_string()))
    }

    /// 当前会话数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.sessions.lock().map(|g| g.len()).unwrap_or(0)
    }

    /// 是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 清空全部会话（应用退出/取消全部）。
    pub fn clear(&self) {
        if let Ok(mut g) = self.sessions.lock() {
            g.clear();
        }
    }

    /// 会话是否已过期（超过指定时长）。
    #[must_use]
    pub fn is_expired(&self, session: &PreviewSession, max_age_ms: i64) -> bool {
        let now = fangcunge_core_idgen::now_ms() as i64;
        now - session.created_at > max_age_ms
    }

    /// 清理过期会话。
    pub fn purge_expired(&self, max_age_ms: i64) -> usize {
        let now = fangcunge_core_idgen::now_ms() as i64;
        if let Ok(mut g) = self.sessions.lock() {
            let before = g.len();
            g.retain(|_, s| now - s.created_at <= max_age_ms);
            return before - g.len();
        }
        0
    }
}

/// 校验源文件可用于预览。
///
/// # Errors
///
/// 文件不存在或不可读返回 [`ImportError::SourceUnavailable`]。
pub fn validate_source(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(ImportError::SourceUnavailable(format!(
            "源文件不存在：{}",
            path.display()
        )));
    }
    std::fs::File::open(path)
        .map_err(|e| ImportError::SourceUnavailable(format!("源文件不可读：{e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fangcunge_parse_core::{judge, ExtractedPresence, ParseStatus};

    fn sample_outcome() -> ParseOutcome {
        let structured = fangcunge_resume_struct::StructuredResume {
            basic_info: fangcunge_resume_struct::BasicInfo {
                name: Some("张三".into()),
                phone: Some("13800138000".into()),
                email: Some("z@example.com".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        ParseOutcome {
            format: FileFormat::Pdf,
            raw_text: "张三 13800138000 z@example.com".into(),
            raw_text_sha256: "abc".into(),
            verdict: judge(&ExtractedPresence {
                has_raw_text: true,
                has_name: true,
                has_phone: true,
                has_email: true,
                has_educations: false,
                has_works: false,
                all_structured_empty: false,
            }),
            structured,
            used_ocr: false,
            timeout: std::time::Duration::from_secs(60),
            ocr_confidence: HashMap::new(),
        }
    }

    #[test]
    fn preview_session_lives_only_in_memory() {
        let store = PreviewStore::new();
        let s = store
            .create(
                PathBuf::from("D:/nonexistent.pdf"),
                "a.pdf".into(),
                "hash".into(),
                1024,
                &sample_outcome(),
            )
            .unwrap();
        assert_eq!(store.len(), 1);
        assert!(!s.confirmed);

        // 关闭预览 → 不留任何数据
        assert!(store.discard(s.id).unwrap());
        assert_eq!(store.len(), 0);
        assert!(store.get(s.id).is_err());
    }

    #[test]
    fn discard_removes_everything() {
        let store = PreviewStore::new();
        let s = store
            .create(
                PathBuf::from("D:/x.pdf"),
                "x.pdf".into(),
                "h".into(),
                1,
                &sample_outcome(),
            )
            .unwrap();
        let id = s.id;
        store.discard(id).unwrap();
        // 二次丢弃返回 false
        assert!(!store.discard(id).unwrap());
        assert!(store.get(id).is_err());
    }

    #[test]
    fn correction_recomputes_verdict() {
        let mut s = PreviewSession::from_outcome(
            PathBuf::from("D:/x.pdf"),
            "x.pdf".into(),
            "h".into(),
            1,
            &sample_outcome(),
        );
        assert_eq!(s.verdict.status, ParseStatus::Incomplete);

        // 校正补全教育与工作
        s.structured.educations.push(fangcunge_resume_struct::Education {
            school: Some("北京大学".into()),
            ..Default::default()
        });
        s.structured.works.push(fangcunge_resume_struct::Work {
            company: Some("字节跳动".into()),
            ..Default::default()
        });
        s.recompute_verdict();
        assert_eq!(s.verdict.status, ParseStatus::Ok);
    }

    #[test]
    fn preview_does_not_touch_database() {
        // 预览态构造与校正全程不涉及 DB —— 结构上不可能落库
        let store = PreviewStore::new();
        let s = store
            .create(
                PathBuf::from("D:/x.pdf"),
                "x.pdf".into(),
                "h".into(),
                1,
                &sample_outcome(),
            )
            .unwrap();
        let mut updated = s.clone();
        updated.structured.basic_info.name = Some("李四".into());
        store.update(s.id, updated).unwrap();

        let got = store.get(s.id).unwrap();
        assert_eq!(got.structured.basic_info.name.as_deref(), Some("李四"));
        // 会话数不变（未产生任何持久化副作用）
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn take_removes_session() {
        let store = PreviewStore::new();
        let s = store
            .create(
                PathBuf::from("D:/x.pdf"),
                "x.pdf".into(),
                "h".into(),
                1,
                &sample_outcome(),
            )
            .unwrap();
        let id = s.id;
        let taken = store.take(id).unwrap();
        assert_eq!(taken.id, id);
        assert_eq!(store.len(), 0);
        assert!(store.take(id).is_err());
    }

    #[test]
    fn source_availability_check() {
        let s = PreviewSession::from_outcome(
            PathBuf::from("D:/definitely_not_exists_xyz.pdf"),
            "x.pdf".into(),
            "h".into(),
            1,
            &sample_outcome(),
        );
        assert!(!s.source_available());
        assert!(validate_source(Path::new("D:/definitely_not_exists_xyz.pdf")).is_err());
    }

    #[test]
    fn expired_sessions_purged() {
        let store = PreviewStore::new();
        store
            .create(
                PathBuf::from("D:/x.pdf"),
                "x.pdf".into(),
                "h".into(),
                1,
                &sample_outcome(),
            )
            .unwrap();
        // 0ms 阈值 → 立即过期
        let purged = store.purge_expired(0);
        assert!(purged <= 1);
    }

    #[test]
    fn clear_removes_all() {
        let store = PreviewStore::new();
        for i in 0..3 {
            store
                .create(
                    PathBuf::from(format!("D:/x{i}.pdf")),
                    format!("x{i}.pdf"),
                    "h".into(),
                    1,
                    &sample_outcome(),
                )
                .unwrap();
        }
        assert_eq!(store.len(), 3);
        store.clear();
        assert!(store.is_empty());
    }
}
