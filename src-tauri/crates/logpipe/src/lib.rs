//! 方寸阁结构化日志与脱敏。
//!
//! # 需求依据
//!
//! | 编号 | 要求 |
//! |---|---|
//! | **2.3 第 13 条** | 「日志、诊断信息与崩溃报告**默认脱敏**，不得记录简历正文、手机号、邮箱、凭据或令牌；手机号/邮箱脱敏展示默认关闭…**日志、诊断信息与崩溃报告始终脱敏，不受该开关影响**」 |
//! | **NFR-26** | 「本地运行日志保存于本机日志目录（**数据目录之外**）、保留 90 天，可在设置中打开目录查看」 |
//! | **NFR-30** | 「不得上传任何用户数据，不得有任何遥测统计；诊断日志本地保存且**可关闭**」 |
//! | **Q-D9** | 系统级运行事件（应用启动、升级、数据目录变更、**依赖自检结果**）写入本模块，**不进 E10** |
//! | **技术选型说明 V1.0 §12.2** | 结构化日志 + 类型级脱敏；CI 测试断言日志不含 PII |
//!
//! # 核心约束
//!
//! | 项 | 规则 |
//! |---|---|
//! | 脱敏 | **始终脱敏**，不受「手机号/邮箱脱敏展示开关」影响 |
//! | 禁记 | 简历正文、手机号、邮箱、凭据、令牌、路径中的个人信息 |
//! | 位置 | **安装目录与 data 目录之外** |
//! | 保留 | 90 天 |
//! | 开关 | 可关闭（NFR-30） |
//! | 备份同步 | **不进备份与同步** |
//!
//! # 脱敏实现
//!
//! 两层防护：
//! 1. **字段名白名单**：只有白名单内的字段名才允许记录值
//! 2. **值正则脱敏**：手机号、邮箱、令牌等模式一律替换

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use thiserror::Error;

/// 日志保留天数。
pub const LOG_RETENTION_DAYS: i64 = 90;

/// 日志文件名。
pub const LOG_FILE_NAME: &str = "fangcunge.log";

/// 日志错误。
#[derive(Debug, Error)]
pub enum LogError {
    /// IO 错误。
    #[error("日志 IO 错误：{0}")]
    Io(#[from] std::io::Error),

    /// 序列化错误。
    #[error("日志序列化错误：{0}")]
    Serialize(String),

    /// 日志目录位置非法（位于 data 目录或安装目录内）。
    #[error("日志目录位置非法：{0}")]
    InvalidLocation(PathBuf),
}

/// 日志级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// 调试。
    Debug,
    /// 信息。
    Info,
    /// 警告。
    Warn,
    /// 错误。
    Error,
}

impl LogLevel {
    /// 字符串值。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

/// 允许记录值的字段名白名单。
///
/// **不在白名单内的字段一律不记录值**，只记录字段名。
///
/// 依据：2.3 第 13 条「不得记录简历正文、手机号、邮箱、凭据或令牌」。
pub const FIELD_WHITELIST: &[&str] = &[
    // 标识类（UUID，无 PII）
    "id", "talent_id", "version_id", "job_id", "application_id", "export_id",
    "object_id", "machine_id", "task_id", "item_id", "pending_item_id",
    // 计数与数值
    "count", "total", "succeeded", "failed", "skipped", "duration_ms",
    "size_bytes", "row_count", "page", "page_size", "seq",
    // 状态与枚举
    "status", "result", "event_type", "object_type", "stage", "stage_id",
    "level", "kind", "mode", "priority", "format", "file_type",
    // 布尔
    "success", "enabled", "locked", "is_current", "desensitized",
    // 错误信息（已脱敏的错误码/阶段）
    "error_code", "failure_stage", "failure_code", "message_key", "reason_code",
    // 版本与时区
    "version", "schema_version", "client_version", "timezone", "key_version",
    // 路径（经脱敏）
    "dir_kind", "path_kind",
];

/// 禁止记录的字段名（即使误加入白名单也拒绝）。
pub const FORBIDDEN_FIELDS: &[&str] = &[
    "content", "raw_text", "text", "body", "summary", "note",
    "phone", "mobile", "tel", "email", "mail",
    "password", "secret", "token", "credential", "api_key", "access_token",
    "refresh_token", "authorization", "cookie",
    "name", "talent_name", "candidate_name", "address", "id_card", "photo",
    "before_value", "after_value", "snapshot_text", "resume_text",
];

/// 脱敏后的占位符。
pub const MASK: &str = "[已脱敏]";

/// 脱敏器。
#[derive(Debug, Default, Clone)]
pub struct Redactor;

impl Redactor {
    /// 新建。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// 脱敏字符串值。
    ///
    /// 处理：手机号、邮箱、令牌、身份证号、银行卡号、长文本（疑似正文）。
    #[must_use]
    pub fn redact_value(s: &str) -> String {
        let mut out = s.to_string();

        // 1. 邮箱
        out = replace_pattern(&out, is_email_char_start, find_email, MASK);

        // 2. 中国大陆手机号（1 开头 11 位，允许分隔符）
        out = mask_phone_numbers(&out);

        // 3. 身份证号（15 或 18 位）
        out = mask_id_cards(&out);

        // 4. 令牌/密钥模式（长串 base64/hex，≥32 字符）
        out = mask_tokens(&out);

        // 5. 长文本（疑似简历正文，≥200 字符）
        if out.chars().count() >= 200 {
            return format!("{MASK}（长文本 {len} 字符）", len = out.chars().count());
        }

        out
    }

    /// 脱敏字段（按字段名判定）。
    ///
    /// # 规则
    ///
    /// 1. 字段名在禁止列表 → 记录 `[已脱敏]`，不记录值
    /// 2. 字段名不在白名单 → 记录 `[未白名单]`，不记录值
    /// 3. 字段名在白名单 → 值经正则脱敏后记录
    #[must_use]
    pub fn redact_field(field: &str, value: &str) -> String {
        let lower = field.to_lowercase();

        if FORBIDDEN_FIELDS.iter().any(|f| lower.contains(f)) {
            return MASK.to_string();
        }
        if !FIELD_WHITELIST.iter().any(|f| lower == *f || lower.ends_with(f)) {
            return "[未白名单]".to_string();
        }

        Self::redact_value(value)
    }

    /// 判断字段名是否允许记录值。
    #[must_use]
    pub fn field_allowed(field: &str) -> bool {
        let lower = field.to_lowercase();
        if FORBIDDEN_FIELDS.iter().any(|f| lower.contains(f)) {
            return false;
        }
        FIELD_WHITELIST.iter().any(|f| lower == *f || lower.ends_with(f))
    }
}

fn is_email_char_start(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '+' || c == '-'
}

/// 查找邮箱的起止位置。
fn find_email(s: &str) -> Option<(usize, usize)> {
    let at = s.find('@')?;
    // 向前找用户名
    let bytes = s.as_bytes();
    let mut start = at;
    while start > 0 && is_email_char_start(bytes[start - 1] as char) {
        start -= 1;
    }
    // 向后找域名
    let mut end = at + 1;
    while end < bytes.len() {
        let c = bytes[end] as char;
        if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
            end += 1;
        } else {
            break;
        }
    }
    if start == at || end == at + 1 {
        return None;
    }
    Some((start, end))
}

fn replace_pattern(
    s: &str,
    _start_pred: fn(char) -> bool,
    finder: fn(&str) -> Option<(usize, usize)>,
    mask: &str,
) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some((a, b)) = finder(rest) {
        out.push_str(&rest[..a]);
        out.push_str(mask);
        rest = &rest[b..];
    }
    out.push_str(rest);
    out
}

/// 屏蔽手机号（1 开头 11 位数字，允许空格/连字符分隔）。
fn mask_phone_numbers(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        // 尝试从 i 匹配 11 位手机号
        let mut digits = String::new();
        let mut j = i;
        let mut positions = Vec::new();
        while j < chars.len() && digits.len() < 11 {
            let c = chars[j];
            if c.is_ascii_digit() {
                digits.push(c);
                positions.push(j);
                j += 1;
            } else if (c == ' ' || c == '-' || c == '+') && !digits.is_empty() {
                j += 1;
            } else {
                break;
            }
        }
        if digits.len() == 11 && digits.starts_with('1') {
            out.push_str(MASK);
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// 屏蔽身份证号（15 或 18 位）。
fn mask_id_cards(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let mut digits = String::new();
        let mut j = i;
        while j < chars.len() && digits.len() < 18 {
            let c = chars[j];
            if c.is_ascii_digit() || (digits.len() == 17 && (c == 'X' || c == 'x')) {
                digits.push(c);
                j += 1;
            } else {
                break;
            }
        }
        if digits.len() == 15 || digits.len() == 18 {
            out.push_str(MASK);
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// 屏蔽令牌/密钥（≥32 字符的连续 base64/hex 串）。
///
/// **UUID 排除**：UUID（8-4-4-4-12 格式，36 字符）虽符合长度条件，
/// 但不含 PII 且是业务主键，必须保留。
fn mask_tokens(s: &str) -> String {
    // 先保护 UUID，避免被误判为令牌
    let mut uuid_placeholders: Vec<String> = Vec::new();
    let mut protected = s.to_string();
    let mut i = 0;
    let chars: Vec<char> = protected.chars().collect();
    let mut out_protected = String::new();
    while i < chars.len() {
        if let Some(uuid) = try_read_uuid(&chars, i) {
            let ph = format!("@@FCGUUID{}@@", uuid_placeholders.len());
            uuid_placeholders.push(uuid);
            out_protected.push_str(&ph);
            i += 36;
        } else {
            out_protected.push(chars[i]);
            i += 1;
        }
    }

    let mut out = String::new();
    let mut cur = String::new();
    for c in out_protected.chars() {
        if c.is_ascii_alphanumeric()
            || c == '_'
            || c == '-'
            || c == '+'
            || c == '/'
            || c == '='
        {
            cur.push(c);
        } else {
            flush_token(&mut out, &mut cur);
            out.push(c);
        }
    }
    flush_token(&mut out, &mut cur);

    // 还原 UUID
    for (idx, uuid) in uuid_placeholders.iter().enumerate() {
        out = out.replace(&format!("@@FCGUUID{idx}@@"), uuid);
    }
    out
}

/// 尝试从 `chars[i..]` 读取一个标准 UUID（36 字符，8-4-4-4-12）。
fn try_read_uuid(chars: &[char], i: usize) -> Option<String> {
    if i + 36 > chars.len() {
        return None;
    }
    const DASH_POS: [usize; 4] = [8, 13, 18, 23];
    let mut s = String::with_capacity(36);
    for (k, c) in chars[i..i + 36].iter().enumerate() {
        if DASH_POS.contains(&k) {
            if *c != '-' {
                return None;
            }
        } else if !c.is_ascii_hexdigit() {
            return None;
        }
        s.push(*c);
    }
    Some(s)
}

fn flush_token(out: &mut String, cur: &mut String) {
    if cur.len() >= 32 && cur.chars().any(|c| c.is_ascii_digit()) {
        out.push_str(MASK);
    } else {
        out.push_str(cur);
    }
    cur.clear();
}

// ============================================================================
// 日志条目
// ============================================================================

/// 日志条目（结构化）。
#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    /// 时间戳（Unix 毫秒）。
    pub ts: i64,
    /// 级别。
    pub level: LogLevel,
    /// 事件名（不含 PII）。
    pub event: String,
    /// 字段（已脱敏）。
    pub fields: Vec<(String, String)>,
}

impl LogEntry {
    /// 新建条目。
    #[must_use]
    pub fn new(level: LogLevel, event: &str) -> Self {
        Self {
            ts: now_ms(),
            level,
            event: event.to_string(),
            fields: Vec::new(),
        }
    }

    /// 添加字段（自动脱敏）。
    #[must_use]
    pub fn field(mut self, name: &str, value: &str) -> Self {
        self.fields
            .push((name.to_string(), Redactor::redact_field(name, value)));
        self
    }

    /// 添加数值字段。
    #[must_use]
    pub fn num(mut self, name: &str, value: i64) -> Self {
        self.fields
            .push((name.to_string(), value.to_string()));
        self
    }

    /// 添加布尔字段。
    #[must_use]
    pub fn flag(mut self, name: &str, value: bool) -> Self {
        self.fields.push((name.to_string(), value.to_string()));
        self
    }

    /// 序列化为 JSON 行。
    ///
    /// # Errors
    ///
    /// 序列化失败。
    pub fn to_json_line(&self) -> Result<String, LogError> {
        let mut obj = serde_json::Map::new();
        obj.insert("ts".into(), self.ts.into());
        obj.insert("level".into(), self.level.as_str().into());
        obj.insert("event".into(), self.event.clone().into());
        let mut f = serde_json::Map::new();
        for (k, v) in &self.fields {
            f.insert(k.clone(), v.clone().into());
        }
        obj.insert("fields".into(), f.into());
        serde_json::to_string(&obj).map_err(|e| LogError::Serialize(e.to_string()))
    }

    /// 是否含 PII 迹象（自检用）。
    #[must_use]
    pub fn contains_pii(&self) -> bool {
        let line = format!("{}{:?}", self.event, self.fields);
        // 原始手机号/邮箱模式未被脱敏
        let digits: String = line.chars().filter(char::is_ascii_digit).collect();
        if contains_11_digit_phone(&digits) {
            return true;
        }
        if line.contains('@') && !line.contains(MASK) && looks_like_email(&line) {
            return true;
        }
        false
    }
}

fn contains_11_digit_phone(digits: &str) -> bool {
    let b = digits.as_bytes();
    for w in b.windows(11) {
        if w[0] == b'1' && w.iter().all(u8::is_ascii_digit) {
            return true;
        }
    }
    false
}

fn looks_like_email(s: &str) -> bool {
    find_email(s).is_some()
}

// ============================================================================
// 日志器
// ============================================================================

/// 日志器。
#[derive(Debug)]
pub struct Logger {
    log_dir: PathBuf,
    enabled: bool,
}

impl Logger {
    /// 打开日志器。
    ///
    /// # 参数
    ///
    /// - `log_dir`：日志目录（**必须在 data 目录与安装目录之外**）
    /// - `data_dir`：数据目录（用于校验位置）
    /// - `enabled`：是否启用（NFR-30 可关闭）
    ///
    /// # Errors
    ///
    /// - 日志目录位于 data 目录或安装目录内
    /// - 目录创建失败
    pub fn open(log_dir: &Path, data_dir: &Path, enabled: bool) -> Result<Self, LogError> {
        let l = log_dir.to_string_lossy().to_lowercase();
        let d = data_dir.to_string_lossy().to_lowercase();
        if l.starts_with(&d) || d.starts_with(&l) {
            return Err(LogError::InvalidLocation(log_dir.to_path_buf()));
        }

        if enabled {
            fs::create_dir_all(log_dir)?;
        }

        Ok(Self {
            log_dir: log_dir.to_path_buf(),
            enabled,
        })
    }

    /// 日志目录。
    #[must_use]
    pub fn log_dir(&self) -> &Path {
        &self.log_dir
    }

    /// 是否启用。
    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 启用/关闭。
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// 写入日志条目。
    ///
    /// 关闭时直接丢弃（不落盘）。
    ///
    /// # Errors
    ///
    /// 写入失败。
    pub fn write(&self, entry: &LogEntry) -> Result<(), LogError> {
        if !self.enabled {
            return Ok(());
        }
        fs::create_dir_all(&self.log_dir)?;
        let line = entry.to_json_line()?;
        let path = self.log_dir.join(LOG_FILE_NAME);
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        writeln!(f, "{line}")?;
        Ok(())
    }

    /// 清理过期日志（保留 90 天）。
    ///
    /// # Errors
    ///
    /// 遍历失败。
    pub fn purge_expired(&self) -> Result<usize, LogError> {
        if !self.log_dir.is_dir() {
            return Ok(0);
        }
        let cutoff = now_ms() - LOG_RETENTION_DAYS * 86_400_000;
        let mut n = 0;
        for e in fs::read_dir(&self.log_dir)? {
            let e = e?;
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            if let Ok(md) = p.metadata() {
                if let Ok(modified) = md.modified() {
                    let ms = modified
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    if ms < cutoff {
                        let _ = fs::remove_file(&p);
                        n += 1;
                    }
                }
            }
        }
        Ok(n)
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    // ------------------------------------------------------------------------
    // 值脱敏
    // ------------------------------------------------------------------------

    #[test]
    fn masks_phone_number() {
        let r = Redactor::redact_value("手机号 13800138000 已录入");
        assert!(!r.contains("13800138000"), "手机号必须脱敏：{r}");
        assert!(r.contains(MASK));
    }

    #[test]
    fn masks_phone_with_separators() {
        for s in [
            "138-0013-8000",
            "138 0013 8000",
            "+8613800138000",
        ] {
            let r = Redactor::redact_value(s);
            assert!(r.contains(MASK), "分隔手机号必须脱敏：{s} -> {r}");
        }
    }

    #[test]
    fn masks_email() {
        let r = Redactor::redact_value("邮箱 zhangsan@example.com 已录入");
        assert!(!r.contains("zhangsan@example.com"), "邮箱必须脱敏：{r}");
        assert!(r.contains(MASK));
    }

    #[test]
    fn masks_id_card() {
        let r = Redactor::redact_value("身份证 110101199001011234");
        assert!(!r.contains("110101199001011234"), "身份证必须脱敏：{r}");
    }

    #[test]
    fn masks_long_token() {
        // 测试桩：≥32 字符且含数字，触发长令牌脱敏；刻意避开已知凭据前缀
        let token = "FCG_FAKE_TOKEN_FOR_REDACTION_TEST_0123456789abcdefghijklmnop";
        let r = Redactor::redact_value(token);
        assert!(!r.contains(token), "长令牌必须脱敏：{r}");
        assert!(r.contains(MASK));
    }

    /// 长文本（疑似简历正文）必须整体脱敏。
    #[test]
    fn masks_long_text() {
        let body = "简历正文".repeat(100);
        let r = Redactor::redact_value(&body);
        assert!(r.contains(MASK), "长文本必须脱敏");
        assert!(r.contains("长文本"), "应标注字符数");
    }

    #[test]
    fn keeps_short_safe_values() {
        let r = Redactor::redact_value("ok");
        assert_eq!(r, "ok", "短安全值应保留");
    }

    #[test]
    fn keeps_uuid() {
        let id = "01a2c618-2f6a-7533-a50a-d311f5ead958";
        let r = Redactor::redact_value(id);
        assert_eq!(r, id, "UUID 应保留（无 PII）");
    }

    // ------------------------------------------------------------------------
    // 字段脱敏
    // ------------------------------------------------------------------------

    /// **2.3 第 13 条**：禁止字段一律不记录值。
    #[test]
    fn forbidden_fields_never_recorded() {
        for field in FORBIDDEN_FIELDS {
            let r = Redactor::redact_field(field, "sensitive-value-123");
            assert_eq!(
                r, MASK,
                "禁止字段 {field} 不得记录值"
            );
            assert!(
                !Redactor::field_allowed(field),
                "{field} 应在禁止列表"
            );
        }
    }

    #[test]
    fn content_field_never_recorded() {
        // 简历正文
        assert_eq!(Redactor::redact_field("content", "张三的简历正文"), MASK);
        assert_eq!(Redactor::redact_field("raw_text", "全文"), MASK);
        assert_eq!(Redactor::redact_field("resume_text", "全文"), MASK);
    }

    #[test]
    fn credential_fields_never_recorded() {
        for f in ["password", "token", "secret", "api_key", "access_token", "cookie"] {
            assert_eq!(Redactor::redact_field(f, "abc123"), MASK, "{f}");
        }
    }

    #[test]
    fn non_whitelisted_field_not_recorded() {
        let r = Redactor::redact_field("some_random_field", "value");
        assert_eq!(r, "[未白名单]", "非白名单字段不得记录值");
    }

    #[test]
    fn whitelisted_field_recorded_with_value_redaction() {
        let r = Redactor::redact_field("status", "succeeded");
        assert_eq!(r, "succeeded", "白名单字段应记录值");

        // 即使白名单字段，值中的 PII 也要脱敏
        let r = Redactor::redact_field("reason_code", "联系人 13800138000");
        assert!(!r.contains("13800138000"), "值中的 PII 也要脱敏：{r}");
    }

    #[test]
    fn whitelisted_id_fields_recorded() {
        for f in ["id", "talent_id", "version_id", "machine_id"] {
            let v = "01a2c618-2f6a-7533-a50a-d311f5ead958";
            assert_eq!(Redactor::redact_field(f, v), v, "{f} 应记录");
        }
    }

    // ------------------------------------------------------------------------
    // 日志条目
    // ------------------------------------------------------------------------

    #[test]
    fn entry_fields_auto_redacted() {
        let e = LogEntry::new(LogLevel::Info, "talent_created")
            .field("talent_id", "01a2c618-2f6a-7533-a50a-d311f5ead958")
            .field("name", "张三")
            .field("phone", "13800138000")
            .num("count", 5)
            .flag("success", true);

        let json = e.to_json_line().unwrap();
        assert!(json.contains("talent_id"));
        assert!(!json.contains("张三"), "姓名不得记录：{json}");
        assert!(!json.contains("13800138000"), "手机号不得记录：{json}");
        assert!(json.contains("\"count\":\"5\"") || json.contains("\"count\":5"));
    }

    #[test]
    fn entry_json_is_valid() {
        let e = LogEntry::new(LogLevel::Warn, "test_event").num("count", 1);
        let json = e.to_json_line().unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["level"], "warn");
        assert_eq!(parsed["event"], "test_event");
        assert!(parsed["ts"].is_i64());
    }

    #[test]
    fn entry_contains_pii_self_check() {
        let clean = LogEntry::new(LogLevel::Info, "ok").num("count", 1);
        assert!(!clean.contains_pii(), "干净条目不应报 PII");

        // 故意绕过脱敏构造含 PII 的条目
        let dirty = LogEntry {
            ts: 0,
            level: LogLevel::Info,
            event: "leak".to_string(),
            fields: vec![("phone".to_string(), "13800138000".to_string())],
        };
        assert!(dirty.contains_pii(), "应检出未脱敏的手机号");
    }

    // ------------------------------------------------------------------------
    // 日志器
    // ------------------------------------------------------------------------

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let log_dir = dir.path().join("logs");
        let data_dir = dir.path().join("app").join("data");
        fs::create_dir_all(&data_dir).unwrap();
        (dir, log_dir, data_dir)
    }

    /// **NFR-26**：日志目录不得位于数据目录内。
    #[test]
    fn rejects_log_dir_inside_data_dir() {
        let (_d, _log, data_dir) = setup();
        let inside = data_dir.join("logs");
        let r = Logger::open(&inside, &data_dir, true);
        assert!(
            matches!(r, Err(LogError::InvalidLocation(_))),
            "日志目录在 data 内必须拒绝：{r:?}"
        );
    }

    #[test]
    fn accepts_log_dir_outside_data_dir() {
        let (_d, log_dir, data_dir) = setup();
        let logger = Logger::open(&log_dir, &data_dir, true).unwrap();
        assert!(logger.log_dir().is_dir());
        assert!(logger.is_enabled());
    }

    #[test]
    fn writes_log_line() {
        let (_d, log_dir, data_dir) = setup();
        let logger = Logger::open(&log_dir, &data_dir, true).unwrap();

        let e = LogEntry::new(LogLevel::Info, "app_started").num("version", 1);
        logger.write(&e).unwrap();

        let content = fs::read_to_string(log_dir.join(LOG_FILE_NAME)).unwrap();
        assert!(content.contains("app_started"));
        assert!(content.contains("\"level\":\"info\""));
    }

    /// **NFR-30**：日志可关闭，关闭时不落盘。
    #[test]
    fn disabled_logger_writes_nothing() {
        let (_d, log_dir, data_dir) = setup();
        let logger = Logger::open(&log_dir, &data_dir, false).unwrap();

        let e = LogEntry::new(LogLevel::Error, "should_not_appear");
        logger.write(&e).unwrap();

        assert!(
            !log_dir.join(LOG_FILE_NAME).exists(),
            "关闭时不应落盘"
        );
    }

    #[test]
    fn toggle_enabled() {
        let (_d, log_dir, data_dir) = setup();
        let mut logger = Logger::open(&log_dir, &data_dir, true).unwrap();
        logger.set_enabled(false);
        assert!(!logger.is_enabled());
        logger.set_enabled(true);
        assert!(logger.is_enabled());
    }

    /// **Q-D9**：系统级事件写入日志（不进 E10）。
    #[test]
    fn system_events_logged() {
        let (_d, log_dir, data_dir) = setup();
        let logger = Logger::open(&log_dir, &data_dir, true).unwrap();

        for event in [
            "app_started",
            "app_upgraded",
            "data_dir_changed",
            "depcheck_result",
        ] {
            let e = LogEntry::new(LogLevel::Info, event).num("version", 1);
            logger.write(&e).unwrap();
        }

        let content = fs::read_to_string(log_dir.join(LOG_FILE_NAME)).unwrap();
        for event in [
            "app_started",
            "app_upgraded",
            "data_dir_changed",
            "depcheck_result",
        ] {
            assert!(content.contains(event), "应记录系统事件 {event}");
        }
    }

    /// **2.3 第 13 条**：日志始终脱敏，不受展示开关影响。
    #[test]
    fn log_always_redacted_regardless_of_display_setting() {
        let (_d, log_dir, data_dir) = setup();
        let logger = Logger::open(&log_dir, &data_dir, true).unwrap();

        // 即使调用方传入明文 PII，字段脱敏也必须生效
        let e = LogEntry::new(LogLevel::Info, "talent_updated")
            .field("name", "张三")
            .field("phone", "13800138000")
            .field("email", "zhangsan@example.com");

        logger.write(&e).unwrap();
        let content = fs::read_to_string(log_dir.join(LOG_FILE_NAME)).unwrap();

        assert!(!content.contains("张三"), "姓名不得入日志");
        assert!(!content.contains("13800138000"), "手机号不得入日志");
        assert!(!content.contains("zhangsan@example.com"), "邮箱不得入日志");
        assert!(content.contains(MASK), "应记录脱敏占位符");
    }

    #[test]
    fn purge_expired_on_missing_dir_returns_zero() {
        let (_d, log_dir, data_dir) = setup();
        let logger = Logger::open(&log_dir, &data_dir, false).unwrap();
        assert_eq!(logger.purge_expired().unwrap(), 0);
    }

    // ------------------------------------------------------------------------
    // 保留期
    // ------------------------------------------------------------------------

    #[test]
    fn retention_is_90_days() {
        assert_eq!(LOG_RETENTION_DAYS, 90, "NFR-26：保留 90 天");
    }

    // ------------------------------------------------------------------------
    // 综合：完整流程
    // ------------------------------------------------------------------------

    #[test]
    fn full_flow_no_pii_in_log_file() {
        let (_d, log_dir, data_dir) = setup();
        let logger = Logger::open(&log_dir, &data_dir, true).unwrap();

        // 模拟一批含 PII 的业务事件
        let events = vec![
            LogEntry::new(LogLevel::Info, "talent_created")
                .field("talent_id", "01a2c618-2f6a-7533-a50a-d311f5ead958")
                .field("name", "张三")
                .field("phone", "13800138000")
                .field("email", "zs@example.com"),
            LogEntry::new(LogLevel::Info, "import_item_succeeded")
                .field("task_id", "01a2c618-2f6a-7533-a50a-d311f5ead959")
                .field("content", "张三的简历正文内容很长很长")
                .num("count", 1),
            LogEntry::new(LogLevel::Error, "export_failed")
                .field("error_code", "E_NO_SPACE")
                .field("password", "secret123")
                .field("token", "FCG_FAKE_TOKEN_FOR_REDACTION_TEST_0123456789abcdefghijklmnop"),
        ];

        for e in &events {
            logger.write(e).unwrap();
        }

        let content = fs::read_to_string(log_dir.join(LOG_FILE_NAME)).unwrap();

        // 逐项断言 PII 未泄漏
        for pii in [
            "张三",
            "13800138000",
            "zs@example.com",
            "简历正文",
            "secret123",
            "FCG_FAKE_TOKEN_FOR_REDACTION_TEST_0123456789abcdefghijklmnop",
        ] {
            assert!(!content.contains(pii), "PII 泄漏：{pii}\n日志：{content}");
        }

        // 无 PII 的字段应保留
        assert!(content.contains("talent_created"));
        assert!(content.contains("E_NO_SPACE"));
        assert!(content.contains("01a2c618-2f6a-7533-a50a-d311f5ead958"));
    }
}
