//! 方寸阁文案集中管理（NFR-37 唯一来源）。
//!
//! # 需求依据
//!
//! | 编号 | 要求 |
//! |---|---|
//! | **NFR-37** | 「交付一份文案表，覆盖导入/解析失败九类、导出拦截、容量预警、同步冲突、彻底删除、去重受限，以及邮箱同步与浏览器插件抓取的结果状态与授权异常场景的提示文案（含文案、触发条件、可行动建议）；**实现时提示文案不得硬编码散落**」 |
//! | **NFR-20** | 「报错提示包含'发生了什么 + 可以做什么'，**禁止只报错误码**；全部面向用户的提示文案取自 NFR-37 文案表」 |
//! | **AC-60** | 全局无评价能力相关入口、文案 |
//! | **技术选型说明 V1.0 §12.1** | `messages.toml` 唯一来源；前端只读映射；CI 校验 |
//!
//! # 使用方式
//!
//! ```no_run
//! use fangcunge_msgcatalog::Catalog;
//!
//! let catalog = Catalog::load_default().unwrap();
//! let msg = catalog.get("import.fail.encrypted").unwrap();
//! assert!(msg.has_two_parts());
//! ```

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use thiserror::Error;

/// 内嵌的冻结文案表（由 `scripts/gen-messages.py` 生成）。
const EMBEDDED_TOML: &str = include_str!("../messages.toml");

/// 文案错误。
#[derive(Debug, Error)]
pub enum CatalogError {
    /// 加载失败。
    #[error("文案表加载失败：{0}")]
    Load(String),

    /// 键不存在。
    #[error("文案键不存在：{0}")]
    KeyNotFound(String),

    /// 校验失败。
    #[error("文案表校验失败：{0}")]
    Validation(String),
}

/// 提示级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// 阻断。
    Error,
    /// 需确认。
    Warning,
    /// 告知。
    Info,
    /// 成功。
    Success,
}

impl Level {
    /// 是否必须含「发生了什么 + 可以做什么」两段结构。
    ///
    /// 依据：NFR-20「报错提示包含'发生了什么 + 可以做什么'」。
    #[must_use]
    pub const fn requires_two_parts(self) -> bool {
        matches!(self, Self::Error | Self::Warning)
    }

    /// 字符串值。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
            Self::Success => "success",
        }
    }
}

/// 单条文案。
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Message {
    /// 触发条件。
    pub trigger: String,
    /// 文案正文（可能含 `<br>` 分段与 `{变量}` 占位符）。
    pub text: String,
    /// 操作按钮（`/` 分隔）。
    pub buttons: String,
    /// 级别。
    pub level: Level,
    /// 所属章节。
    #[serde(default)]
    pub section: String,
}

impl Message {
    /// 是否含「发生了什么 + 可以做什么」两段结构。
    #[must_use]
    pub fn has_two_parts(&self) -> bool {
        self.text.contains("发生了什么") && self.text.contains("可以做什么")
    }

    /// 「发生了什么」段落。
    #[must_use]
    pub fn what_happened(&self) -> Option<String> {
        extract_part(&self.text, "发生了什么")
    }

    /// 「可以做什么」段落。
    #[must_use]
    pub fn what_to_do(&self) -> Option<String> {
        extract_part(&self.text, "可以做什么")
    }

    /// 按钮列表。
    #[must_use]
    pub fn button_list(&self) -> Vec<&str> {
        self.buttons
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "—")
            .collect()
    }

    /// 文本中的变量占位符。
    #[must_use]
    pub fn variables(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut chars = self.text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '{' {
                let mut var = String::new();
                for n in chars.by_ref() {
                    if n == '}' {
                        break;
                    }
                    var.push(n);
                }
                if !var.is_empty() && !out.contains(&var) {
                    out.push(var);
                }
            }
        }
        out
    }

    /// 渲染文案（替换变量）。
    ///
    /// 未提供的变量保留原占位符，便于发现遗漏。
    #[must_use]
    pub fn render(&self, vars: &BTreeMap<String, String>) -> String {
        let mut s = self.text.clone();
        for (k, v) in vars {
            s = s.replace(&format!("{{{k}}}"), v);
        }
        // `<br>` 转换行
        s.replace("<br>", "\n")
    }

    /// 渲染为纯文本（去除 Markdown 标记）。
    #[must_use]
    pub fn plain_text(&self, vars: &BTreeMap<String, String>) -> String {
        self.render(vars).replace("**", "")
    }
}

/// 提取 `**发生了什么**：xxx<br>**可以做什么**：yyy` 中的段落。
fn extract_part(text: &str, marker: &str) -> Option<String> {
    let idx = text.find(marker)?;
    let rest = &text[idx + marker.len()..];
    let rest = rest.trim_start_matches("**：").trim_start_matches(':').trim_start();
    // 截到下一个 `<br>` 或 `**` 或结尾
    let end = rest
        .find("<br>")
        .or_else(|| rest.find("**"))
        .unwrap_or(rest.len());
    Some(rest[..end].trim().to_string())
}

/// 文案表元数据。
#[derive(Debug, Clone, Deserialize)]
pub struct Meta {
    /// 版本。
    pub version: String,
    /// 来源文档。
    pub source: String,
    /// 总条数。
    pub total: usize,
}

/// 文案表。
#[derive(Debug, Clone, Deserialize)]
pub struct Catalog {
    /// 元数据。
    pub meta: Meta,
    /// 文案条目。
    pub messages: BTreeMap<String, Message>,
}

impl Catalog {
    /// 从内嵌的冻结文案表加载。
    ///
    /// # Errors
    ///
    /// 解析失败。
    pub fn load_default() -> Result<Self, CatalogError> {
        Self::from_toml_str(EMBEDDED_TOML)
    }

    /// 从 TOML 字符串加载。
    ///
    /// # Errors
    ///
    /// 解析失败。
    pub fn from_toml_str(s: &str) -> Result<Self, CatalogError> {
        toml::from_str(s).map_err(|e| CatalogError::Load(e.to_string()))
    }

    /// 从文件加载。
    ///
    /// # Errors
    ///
    /// 读取或解析失败。
    pub fn from_file(path: &Path) -> Result<Self, CatalogError> {
        let s = std::fs::read_to_string(path).map_err(|e| CatalogError::Load(e.to_string()))?;
        Self::from_toml_str(&s)
    }

    /// 条数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// 是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// 获取文案。
    ///
    /// # Errors
    ///
    /// 键不存在。
    pub fn require(&self, key: &str) -> Result<&Message, CatalogError> {
        self.messages
            .get(key)
            .ok_or_else(|| CatalogError::KeyNotFound(key.to_string()))
    }

    /// 获取文案（不存在返回 `None`）。
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Message> {
        self.messages.get(key)
    }

    /// 是否含某键。
    #[must_use]
    pub fn contains(&self, key: &str) -> bool {
        self.messages.contains_key(key)
    }

    /// 全部键。
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.messages.keys()
    }

    /// 按级别筛选。
    #[must_use]
    pub fn by_level(&self, level: Level) -> Vec<(&String, &Message)> {
        self.messages
            .iter()
            .filter(|(_, m)| m.level == level)
            .collect()
    }

    /// 按章节筛选。
    #[must_use]
    pub fn by_section(&self, section: &str) -> Vec<(&String, &Message)> {
        self.messages
            .iter()
            .filter(|(_, m)| m.section == section)
            .collect()
    }

    /// **校验文案表**（CI 与启动自检用）。
    ///
    /// # 校验项
    ///
    /// 1. `meta.total` 与实际条数一致
    /// 2. error/warning 级必须含两段结构
    /// 3. 变量占位符在白名单内
    /// 4. 不得含禁用词（AC-60、AC-53、DEP-05）
    /// 5. 覆盖度：九类导入失败、八类结果状态
    ///
    /// # Errors
    ///
    /// 返回首个违规项。
    pub fn validate(&self) -> Result<(), CatalogError> {
        let mut errs: Vec<String> = Vec::new();

        // 1. 条数一致
        if self.meta.total != self.messages.len() {
            errs.push(format!(
                "meta.total={} 与实际条数 {} 不一致",
                self.meta.total,
                self.messages.len()
            ));
        }

        // 2-4. 逐条
        for (key, m) in &self.messages {
            // 两段结构（清单行模板例外）
            if m.level.requires_two_parts()
                && !m.has_two_parts()
                && key != "import.fail_list.item"
            {
                errs.push(format!(
                    "{key}：{} 级必须含「发生了什么 + 可以做什么」",
                    m.level.as_str()
                ));
            }

            // 变量白名单
            for v in m.variables() {
                if !ALLOWED_VARIABLES.contains(&v.as_str()) {
                    errs.push(format!("{key}：变量 {{{v}}} 不在白名单内"));
                }
            }

            // 禁用词（允许伴随否定表述的澄清文案）
            for w in FORBIDDEN_WORDS {
                if m.text.contains(w) {
                    let negated = NEGATION_MARKERS.iter().any(|n| m.text.contains(n));
                    if !negated {
                        errs.push(format!("{key}：含禁用词「{w}」且无否定表述"));
                    }
                }
            }
        }

        // 5. 覆盖度
        for name in REQUIRED_IMPORT_FAILURES {
            let k = format!("import.fail.{name}");
            if !self.contains(&k) {
                errs.push(format!("缺九类导入失败文案：{k}"));
            }
        }
        for name in REQUIRED_RESULT_STATUSES {
            for prefix in ["email.result", "plugin.result"] {
                let full = format!("{prefix}.{name}");
                if self.contains(&full) {
                    continue;
                }
                // 允许引用形式
                let refs = REFERENCE_TARGETS
                    .iter()
                    .find(|(k, _)| *k == full)
                    .map(|(_, targets)| *targets);
                if let Some(targets) = refs {
                    if targets.iter().all(|t| self.contains(t)) {
                        continue;
                    }
                }
                errs.push(format!("缺结果状态文案：{full}"));
            }
        }

        if errs.is_empty() {
            Ok(())
        } else {
            Err(CatalogError::Validation(errs.join("；")))
        }
    }
}

/// 变量白名单（文案表 §0.3）。
pub const ALLOWED_VARIABLES: &[&str] = &[
    "file_name", "file_path", "count", "dir", "limit", "field", "stage_from", "stage_to",
    "job_from", "job_to", "days", "version", "size", "pct", "reason", "status", "value",
    "talent", "account", "folder", "site", "minutes", "n", "window",
    // M1 界面文案新增
    "time", "total", "task_id",
];

/// 禁用词。
///
/// 依据：AC-60（评价能力）、AC-53（无归档）、DEP-05（无 QS 排名）、1.3.2（单人使用）。
pub const FORBIDDEN_WORDS: &[&str] =
    &["评估", "评价", "评分", "归档", "QS 排名", "联系管理员"];

/// 允许的否定表述（声明"不提供"某能力）。
pub const NEGATION_MARKERS: &[&str] = &[
    "不内置", "不提供", "不按", "不存在", "无 ", "不得", "禁止", "不会",
];

/// 九类导入失败（FR-010）。
pub const REQUIRED_IMPORT_FAILURES: &[&str] = &[
    "unsupported_format",
    "encrypted",
    "corrupted",
    "ocr_no_text",
    "timeout",
    "decompress_overflow",
    "nesting_overflow",
    "pixel_overflow",
    "source_unavailable",
];

/// 八类结果状态（FR-057 / FR-058）。
pub const REQUIRED_RESULT_STATUSES: &[&str] = &[
    "success",
    "failed",
    "duplicate",
    "suspected_duplicate",
    "pending_auth",
    "auth_failed",
    "data_missing",
    "expired_undecided",
];

/// 引用形式的结果状态（指向其他键）。
const REFERENCE_TARGETS: &[(&str, &[&str])] = &[
    ("email.result.pending_auth", &["email.auth.pending"]),
    ("email.result.auth_failed", &["email.auth.failed"]),
    ("plugin.result.pending_auth", &["plugin.pair.pending"]),
    ("plugin.result.auth_failed", &["plugin.pair.failed"]),
];

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        Catalog::load_default().expect("内嵌文案表应可加载")
    }

    // ------------------------------------------------------------------------
    // 加载
    // ------------------------------------------------------------------------

    #[test]
    fn embedded_catalog_loads() {
        let c = catalog();
        // 条数随文案表演进，断言与 meta.total 一致而非硬编码
        assert_eq!(c.len(), c.meta.total, "实际条数必须与 meta.total 一致");
        assert!(c.len() >= 200, "文案表不应少于 200 条");
        assert!(!c.is_empty());
    }

    #[test]
    fn meta_total_matches_actual() {
        let c = catalog();
        assert_eq!(
            c.meta.total,
            c.len(),
            "meta.total 必须与实际条数一致"
        );
        assert_eq!(c.meta.version, "1.0");
    }

    // ------------------------------------------------------------------------
    // 校验
    // ------------------------------------------------------------------------

    /// **NFR-20 / NFR-37**：文案表必须通过全部校验。
    #[test]
    fn catalog_passes_validation() {
        let c = catalog();
        if let Err(e) = c.validate() {
            panic!("文案表校验失败：{e}");
        }
    }

    // ------------------------------------------------------------------------
    // 两段结构（NFR-20）
    // ------------------------------------------------------------------------

    #[test]
    fn error_and_warning_have_two_parts() {
        let c = catalog();
        let mut violations = Vec::new();

        for (key, m) in &c.messages {
            if m.level.requires_two_parts()
                && !m.has_two_parts()
                && key != "import.fail_list.item"
            {
                violations.push(format!("{} ({})", key, m.level.as_str()));
            }
        }

        assert!(
            violations.is_empty(),
            "error/warning 级必须含两段结构，违规 {} 条：{:?}",
            violations.len(),
            &violations[..violations.len().min(10)]
        );
    }

    #[test]
    fn extracts_two_parts_correctly() {
        let c = catalog();
        let m = c.require("import.fail.encrypted").unwrap();

        assert!(m.has_two_parts());
        let what = m.what_happened().expect("应能提取「发生了什么」");
        let todo = m.what_to_do().expect("应能提取「可以做什么」");

        assert!(what.contains("加密"), "「发生了什么」应描述事实：{what}");
        assert!(todo.contains("密码"), "「可以做什么」应给出建议：{todo}");
    }

    #[test]
    fn plain_text_removes_markdown() {
        let c = catalog();
        let m = c.require("import.fail.encrypted").unwrap();
        let plain = m.plain_text(&BTreeMap::new());

        assert!(!plain.contains("**"), "纯文本不应含 Markdown 标记");
        assert!(!plain.contains("<br>"), "纯文本不应含 <br>");
    }

    // ------------------------------------------------------------------------
    // 变量
    // ------------------------------------------------------------------------

    #[test]
    fn variables_are_extracted() {
        let c = catalog();
        let m = c.require("import.fail.timeout").unwrap();
        let vars = m.variables();

        assert!(vars.contains(&"file_name".to_string()), "{vars:?}");
        assert!(vars.contains(&"limit".to_string()), "{vars:?}");
    }

    #[test]
    fn all_variables_in_whitelist() {
        let c = catalog();
        let mut bad = Vec::new();

        for (key, m) in &c.messages {
            for v in m.variables() {
                if !ALLOWED_VARIABLES.contains(&v.as_str()) {
                    bad.push(format!("{key}: {{{v}}}"));
                }
            }
        }

        assert!(bad.is_empty(), "变量必须在白名单内，违规：{bad:?}");
    }

    #[test]
    fn render_replaces_variables() {
        let c = catalog();
        let m = c.require("import.fail.encrypted").unwrap();

        let mut vars = BTreeMap::new();
        vars.insert("file_name".to_string(), "张三_简历.pdf".to_string());

        let rendered = m.render(&vars);
        assert!(rendered.contains("张三_简历.pdf"), "{rendered}");
        assert!(!rendered.contains("{file_name}"), "已替换的变量不应残留");
    }

    #[test]
    fn render_keeps_unprovided_variables() {
        let c = catalog();
        let m = c.require("import.fail.encrypted").unwrap();
        let rendered = m.render(&BTreeMap::new());
        assert!(
            rendered.contains("{file_name}"),
            "未提供的变量应保留占位符，便于发现遗漏"
        );
    }

    // ------------------------------------------------------------------------
    // 覆盖度（NFR-37）
    // ------------------------------------------------------------------------

    /// **FR-010 / NFR-37**：九类导入失败文案齐全。
    #[test]
    fn all_nine_import_failures_present() {
        let c = catalog();
        for name in REQUIRED_IMPORT_FAILURES {
            let key = format!("import.fail.{name}");
            assert!(c.contains(&key), "缺九类导入失败文案：{key}");
            let m = c.require(&key).unwrap();
            assert!(m.has_two_parts(), "{key} 必须含两段结构");
            assert_eq!(m.level, Level::Error, "{key} 应为 error 级");
        }
    }

    /// **FR-057 / FR-058 / NFR-37**：八类结果状态齐全（含引用形式）。
    #[test]
    fn all_eight_result_statuses_present() {
        let c = catalog();
        for name in REQUIRED_RESULT_STATUSES {
            for prefix in ["email.result", "plugin.result"] {
                let full = format!("{prefix}.{name}");
                if c.contains(&full) {
                    continue;
                }
                // 引用形式
                let refs = REFERENCE_TARGETS
                    .iter()
                    .find(|(k, _)| *k == full)
                    .map(|(_, t)| *t);
                if let Some(targets) = refs {
                    assert!(
                        targets.iter().all(|t| c.contains(t)),
                        "{full} 的引用目标缺失：{targets:?}"
                    );
                } else {
                    panic!("缺结果状态文案：{full}");
                }
            }
        }
    }

    /// **AC-48**：导出拦截文案齐全。
    #[test]
    fn export_interception_messages_present() {
        let c = catalog();
        for key in [
            "path.data_dir.cloud_blocked",
            "path.data_dir.cloud_blocked_install",
            "path.overlap.blocked",
            "path.export.sync_dir_blocked",
            "path.export.cloud_dir_blocked",
            "path.export.informed_confirm",
            "path.export.informed_done",
        ] {
            assert!(c.contains(key), "缺导出拦截文案：{key}");
        }
    }

    /// **NFR-38 / AC-53**：容量预警文案齐全。
    #[test]
    fn capacity_warning_messages_present() {
        let c = catalog();
        for key in [
            "capacity.warning.low_space",
            "capacity.usage.breakdown",
            "capacity.error.no_space",
            "capacity.migrate.confirm",
            "capacity.migrate.conflict",
            "capacity.migrate.done",
            "capacity.migrate.rolled_back",
        ] {
            assert!(c.contains(key), "缺容量预警文案：{key}");
        }
    }

    /// **FR-053 / AC-44**：彻底删除文案齐全。
    #[test]
    fn purge_messages_present() {
        let c = catalog();
        for key in [
            "delete.soft.confirm",
            "delete.soft.done",
            "delete.purge.confirm",
            "delete.purge.confirm_no_backup",
            "delete.purge.done",
            "delete.purge.tombstone_note",
        ] {
            assert!(c.contains(key), "缺彻底删除文案：{key}");
        }
    }

    /// **FR-024 / 4.3 第 1 条**：去重受限文案齐全。
    #[test]
    fn dedup_limited_messages_present() {
        let c = catalog();
        for key in [
            "import.item.dedup_limited",
            "import.item.parse_incomplete",
            "dedup.suspected.found",
            "dedup.suspected.multi_candidates",
            "dedup.create_new.confirm",
        ] {
            assert!(c.contains(key), "缺去重文案：{key}");
        }
    }

    /// **depcheck（架构基线 V0.3 §2.5）**：依赖自检文案齐全。
    #[test]
    fn depcheck_messages_present() {
        let c = catalog();
        for key in [
            "depcheck.webview2.missing",
            "depcheck.webview2.too_old",
            "depcheck.webview2.ok",
            "depcheck.install_dir.incomplete",
            "depcheck.ocr_model.missing",
            "depcheck.pdfium.missing",
            "depcheck.libreoffice.missing",
            "depcheck.school_lib.missing",
            "depcheck.degraded.summary",
            "depcheck.data_dir.not_writable",
            "depcheck.data_dir.cloud",
            "depcheck.result.logged",
            "depcheck.repair.confirm",
        ] {
            assert!(c.contains(key), "缺依赖自检文案：{key}");
        }
    }

    // ------------------------------------------------------------------------
    // AC-60 禁用词
    // ------------------------------------------------------------------------

    /// **AC-60**：文案中不得出现评价相关词（除非伴随否定表述）。
    #[test]
    fn ac60_no_evaluation_words_in_messages() {
        let c = catalog();
        let mut violations = Vec::new();

        for (key, m) in &c.messages {
            for w in FORBIDDEN_WORDS {
                if m.text.contains(w) {
                    let negated = NEGATION_MARKERS.iter().any(|n| m.text.contains(n));
                    if !negated {
                        violations.push(format!("{key}: 「{w}」"));
                    }
                }
            }
        }

        assert!(
            violations.is_empty(),
            "AC-60：文案不得含评价相关词，违规：{violations:?}"
        );
    }

    /// 明确声明"不提供"的澄清文案是允许的。
    #[test]
    fn negation_clarifications_allowed() {
        let c = catalog();
        let m = c.require("app.school_lib.version").unwrap();
        assert!(
            m.text.contains("不内置 QS 排名"),
            "应保留「不内置 QS 排名」的澄清"
        );
        assert!(c.validate().is_ok(), "否定表述不应被判违规");
    }

    // ------------------------------------------------------------------------
    // 级别与按钮
    // ------------------------------------------------------------------------

    #[test]
    fn all_levels_valid() {
        let c = catalog();
        let mut counts = BTreeMap::new();
        for m in c.messages.values() {
            *counts.entry(m.level.as_str()).or_insert(0) += 1;
        }
        for lvl in ["error", "warning", "info", "success"] {
            assert!(counts.contains_key(lvl), "缺 {lvl} 级文案");
        }
    }

    #[test]
    fn button_list_parsed() {
        let c = catalog();
        let m = c.require("import.fail.source_unavailable").unwrap();
        let btns = m.button_list();

        assert!(btns.contains(&"重试"), "{btns:?}");
        assert!(btns.contains(&"重新选择"), "{btns:?}");
    }

    #[test]
    fn dash_button_yields_empty() {
        let c = catalog();
        let m = c.require("import.fail.unsupported_format").unwrap();
        let btns = m.button_list();
        assert_eq!(btns, vec!["知道了"]);
    }

    // ------------------------------------------------------------------------
    // 键查询
    // ------------------------------------------------------------------------

    #[test]
    fn require_missing_key_errors() {
        let c = catalog();
        let r = c.require("nonexistent.key");
        assert!(matches!(r, Err(CatalogError::KeyNotFound(_))), "{r:?}");
    }

    #[test]
    fn by_level_filters_correctly() {
        let c = catalog();
        let errors = c.by_level(Level::Error);
        assert!(!errors.is_empty());
        assert!(errors.iter().all(|(_, m)| m.level == Level::Error));
    }

    #[test]
    fn by_section_filters_correctly() {
        let c = catalog();
        let depcheck = c.by_section("10.1 依赖自检与组件降级（P0，新增）");
        assert_eq!(depcheck.len(), 13, "依赖自检应 13 条");
    }

    #[test]
    fn keys_are_sorted() {
        let c = catalog();
        let keys: Vec<&String> = c.keys().collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted, "BTreeMap 键应有序");
    }

    // ------------------------------------------------------------------------
    // 解析异常
    // ------------------------------------------------------------------------

    #[test]
    fn invalid_toml_errors() {
        let r = Catalog::from_toml_str("这不是 TOML");
        assert!(matches!(r, Err(CatalogError::Load(_))), "{r:?}");
    }

    #[test]
    fn validation_detects_bad_total() {
        let bad = format!(
            "{}\n[meta]\nversion=\"1.0\"\nsource=\"x\"\ntotal=9999\n",
            "[messages.a]\ntrigger=\"t\"\ntext=\"**发生了什么**：x<br>**可以做什么**：y\"\nbuttons=\"知道了\"\nlevel=\"error\"\nsection=\"s\""
        );
        let c = Catalog::from_toml_str(&bad).unwrap();
        let r = c.validate();
        assert!(
            matches!(r, Err(CatalogError::Validation(_))),
            "total 不一致应被检出：{r:?}"
        );
    }

    #[test]
    fn validation_detects_missing_two_parts() {
        let bad = "[meta]\nversion=\"1.0\"\nsource=\"x\"\ntotal=1\n\
                   [messages.bad]\ntrigger=\"t\"\ntext=\"只有一句话\"\n\
                   buttons=\"知道了\"\nlevel=\"error\"\nsection=\"s\"\n";
        let c = Catalog::from_toml_str(bad).unwrap();
        let r = c.validate();
        assert!(
            matches!(r, Err(CatalogError::Validation(_))),
            "缺两段结构应被检出：{r:?}"
        );
    }

    #[test]
    fn validation_detects_forbidden_word() {
        let bad = "[meta]\nversion=\"1.0\"\nsource=\"x\"\ntotal=1\n\
                   [messages.bad]\ntrigger=\"t\"\n\
                   text=\"**发生了什么**：请填写面试评价<br>**可以做什么**：补充内容\"\n\
                   buttons=\"知道了\"\nlevel=\"error\"\nsection=\"s\"\n";
        let c = Catalog::from_toml_str(bad).unwrap();
        let r = c.validate();
        assert!(
            matches!(r, Err(CatalogError::Validation(_))),
            "禁用词应被检出：{r:?}"
        );
    }
}
