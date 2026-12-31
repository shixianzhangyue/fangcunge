//! 方寸阁简历结构化抽取（规则引擎）。
//!
//! 需求依据：SRS V0.5.24 FR-007、FR-008③、FR-005⑨、AC-02、AC-03。
//!
//! ## 硬约束
//!
//! | 约束 | 实现 |
//! |---|---|
//! | **不设准确率下限、不编造**（FR-007②） | 抽不出就留空，绝不猜测填充 |
//! | 支持中英文（FR-007④） | 双语标签词表 |
//! | 不联网、不调云端 API（FR-007⑤、FR-008②） | 纯规则，无模型 |
//! | 1.3.2 禁止 AI 推荐/匹配 | 规则引擎可解释、可测 |
//!
//! ## 设计取向
//!
//! AC-02 测**标准版式中文 Word 简历**（字段标签明确），AC-03 测**手机截图**
//! （OCR 质量差，允许留空）。二者不矛盾：本引擎对标准版式要求准确，
//! 对噪声输入宁可留空也不编造。

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

/// 学历（0.6 学历枚举，有序）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Degree {
    #[default]
    Unknown,
    BelowHighSchool,
    HighSchool,
    Associate,
    Bachelor,
    Master,
    Phd,
}

impl Degree {
    /// 存储值。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Degree::Unknown => "unknown",
            Degree::BelowHighSchool => "below_high_school",
            Degree::HighSchool => "high_school",
            Degree::Associate => "associate",
            Degree::Bachelor => "bachelor",
            Degree::Master => "master",
            Degree::Phd => "phd",
        }
    }

    /// 顺序值（筛选「本科及以上」= ≥ 4）。
    #[must_use]
    pub fn rank(self) -> u8 {
        match self {
            Degree::Unknown => 0,
            Degree::BelowHighSchool => 1,
            Degree::HighSchool => 2,
            Degree::Associate => 3,
            Degree::Bachelor => 4,
            Degree::Master => 5,
            Degree::Phd => 6,
        }
    }

    /// 从中文/英文文本识别学历。
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let t = s.to_lowercase();
        // 顺序敏感：先匹配高学历（"博士" 可能出现在 "硕士" 之后）
        if t.contains("博士") || t.contains("phd") || t.contains("doctor") || t.contains("dphil") {
            return Some(Degree::Phd);
        }
        if t.contains("硕士") || t.contains("研究生") || t.contains("master") || t.contains("mba")
            || t.contains("msc") || t.contains("ma ")
        {
            return Some(Degree::Master);
        }
        if t.contains("本科") || t.contains("学士") || t.contains("bachelor") || t.contains("ba ")
            || t.contains("bsc") || t.contains("b.s")
        {
            return Some(Degree::Bachelor);
        }
        if t.contains("大专") || t.contains("专科") || t.contains("associate") || t.contains("diploma")
        {
            return Some(Degree::Associate);
        }
        if t.contains("高中") || t.contains("high school") || t.contains("secondary") {
            return Some(Degree::HighSchool);
        }
        if t.contains("初中") || t.contains("小学") || t.contains("middle school") {
            return Some(Degree::BelowHighSchool);
        }
        None
    }
}

/// 性别（4.3 第 12 条：男/女/未知）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Gender {
    Male,
    Female,
    #[default]
    Unknown,
}

impl Gender {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Gender::Male => "male",
            Gender::Female => "female",
            Gender::Unknown => "unknown",
        }
    }
}

/// 基本信息（E05 `basic_info`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BasicInfo {
    pub name: Option<String>,
    pub gender: Gender,
    pub birth_date: Option<String>,
    pub age: Option<u32>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub city: Option<String>,
    pub years_of_experience: Option<u32>,
}

/// 求职意向（E05 `job_intent`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct JobIntent {
    pub expect_position: Option<String>,
    pub expect_city: Option<String>,
    pub expect_salary_min: Option<i64>,
    pub expect_salary_max: Option<i64>,
    pub expect_salary_negotiable: bool,
    pub available_date: Option<String>,
    pub work_type: Option<String>,
}

/// 教育经历条目。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Education {
    pub school: Option<String>,
    pub degree: Degree,
    pub major: Option<String>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub is_full_time: Option<bool>,
    pub description: Option<String>,
}

/// 工作经历条目。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Work {
    pub company: Option<String>,
    pub position: Option<String>,
    pub department: Option<String>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub description: Option<String>,
}

/// 项目经历条目。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Project {
    pub name: Option<String>,
    pub role: Option<String>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub description: Option<String>,
}

/// 技能/证书条目。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Skill {
    pub name: String,
    pub level: Option<String>,
}

/// 语言能力条目。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Language {
    pub name: String,
    pub level: Option<String>,
}

/// 字段置信度（OCR 低置信度高亮用，FR-008①）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FieldConfidence {
    /// 字段路径 → 置信度（0-1）。
    pub values: std::collections::BTreeMap<String, f32>,
}

impl FieldConfidence {
    /// 记录字段置信度。
    pub fn set(&mut self, field: impl Into<String>, conf: f32) {
        self.values.insert(field.into(), conf);
    }

    /// 读取字段置信度。
    #[must_use]
    pub fn get(&self, field: &str) -> Option<f32> {
        self.values.get(field).copied()
    }

    /// 低置信度字段列表。
    #[must_use]
    pub fn low_confidence_fields(&self, threshold: f32) -> Vec<String> {
        self.values
            .iter()
            .filter(|(_, &v)| v < threshold)
            .map(|(k, _)| k.clone())
            .collect()
    }
}

/// 结构化抽取结果（E05）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StructuredResume {
    pub basic_info: BasicInfo,
    pub job_intent: JobIntent,
    pub educations: Vec<Education>,
    pub works: Vec<Work>,
    pub projects: Vec<Project>,
    pub skills: Vec<Skill>,
    pub languages: Vec<Language>,
    pub summary: Option<String>,
    /// 字段置信度（仅 OCR 来源有值）。
    pub confidence: FieldConfidence,
}

impl StructuredResume {
    /// 全部结构化字段是否均为空（FR-007③ 判定用）。
    #[must_use]
    pub fn all_empty(&self) -> bool {
        self.basic_info.name.is_none()
            && self.basic_info.phone.is_none()
            && self.basic_info.email.is_none()
            && self.basic_info.city.is_none()
            && self.educations.is_empty()
            && self.works.is_empty()
            && self.projects.is_empty()
            && self.skills.is_empty()
            && self.languages.is_empty()
            && self.summary.is_none()
            && self.job_intent.expect_position.is_none()
            && self.job_intent.expect_city.is_none()
    }

    /// 转换为 E05 各列的 JSON 字符串。
    #[must_use]
    pub fn to_e05_columns(&self) -> E05Columns {
        E05Columns {
            basic_info: serde_json::to_string(&self.basic_info).unwrap_or_else(|_| "{}".into()),
            job_intent: serde_json::to_string(&self.job_intent).unwrap_or_else(|_| "{}".into()),
            educations: serde_json::to_string(&self.educations).unwrap_or_else(|_| "[]".into()),
            works: serde_json::to_string(&self.works).unwrap_or_else(|_| "[]".into()),
            projects: serde_json::to_string(&self.projects).unwrap_or_else(|_| "[]".into()),
            skills: serde_json::to_string(&self.skills).unwrap_or_else(|_| "[]".into()),
            languages: serde_json::to_string(&self.languages).unwrap_or_else(|_| "[]".into()),
            summary: self.summary.clone(),
        }
    }

    /// 计算派生字段（E02 `derived_*` 投影，FR-021）。
    #[must_use]
    pub fn derive(&self) -> DerivedFields {
        // 最高学历
        let derived_degree = self
            .educations
            .iter()
            .map(|e| e.degree)
            .max_by_key(|d| d.rank())
            .filter(|d| *d != Degree::Unknown);

        // 毕业院校（最高学历对应学校）
        let derived_school = self
            .educations
            .iter()
            .max_by_key(|e| e.degree.rank())
            .and_then(|e| e.school.clone());

        let derived_major = self
            .educations
            .iter()
            .max_by_key(|e| e.degree.rank())
            .and_then(|e| e.major.clone());

        // 最近公司/职位（按起始时间倒序，取最晚）
        let latest_work = self
            .works
            .iter()
            .max_by_key(|w| w.start_date.as_deref().unwrap_or(""));

        let derived_company = latest_work.and_then(|w| w.company.clone());
        let derived_title = latest_work.and_then(|w| w.position.clone());

        // 首次工作年月（最早起始）
        let derived_first_work_ym = self
            .works
            .iter()
            .filter_map(|w| w.start_date.as_deref())
            .min()
            .and_then(normalize_ym);

        DerivedFields {
            derived_city: self
                .basic_info
                .city
                .clone()
                .or_else(|| self.job_intent.expect_city.clone()),
            derived_degree: derived_degree.map(|d| d.as_str().to_string()),
            derived_school,
            derived_major,
            derived_company,
            derived_title,
            derived_first_work_ym,
        }
    }
}

/// E05 各列的 JSON 字符串。
#[derive(Debug, Clone)]
pub struct E05Columns {
    pub basic_info: String,
    pub job_intent: String,
    pub educations: String,
    pub works: String,
    pub projects: String,
    pub skills: String,
    pub languages: String,
    pub summary: Option<String>,
}

/// E02 派生投影字段。
#[derive(Debug, Clone, Default)]
pub struct DerivedFields {
    pub derived_city: Option<String>,
    pub derived_degree: Option<String>,
    pub derived_school: Option<String>,
    pub derived_major: Option<String>,
    pub derived_company: Option<String>,
    pub derived_title: Option<String>,
    pub derived_first_work_ym: Option<String>,
}

// ---------------------------------------------------------------------------
// 章节识别
// ---------------------------------------------------------------------------

/// 章节类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Basic,
    Intent,
    Education,
    Work,
    Project,
    Skill,
    Language,
    Summary,
}

/// 章节标题关键词（中英文）。
const SECTION_KEYWORDS: &[(Section, &[&str])] = &[
    (
        Section::Education,
        &[
            "教育经历", "教育背景", "学历", "教育", "education", "academic", "education background",
        ],
    ),
    (
        Section::Work,
        &[
            "工作经历", "工作经验", "工作履历", "职业经历", "任职经历", "work experience",
            "employment", "professional experience", "work history",
        ],
    ),
    (
        Section::Project,
        &[
            "项目经历", "项目经验", "项目", "projects", "project experience",
        ],
    ),
    (
        Section::Skill,
        &[
            "专业技能", "技能", "技术栈", "证书", "技能证书", "skills", "technical skills",
            "certifications", "competencies",
        ],
    ),
    (
        Section::Language,
        &["语言能力", "语言", "外语", "languages", "language skills"],
    ),
    (
        Section::Summary,
        &[
            "个人总结", "自我评价", "个人优势", "个人简介", "简介", "summary", "profile", "about me",
            "objective",
        ],
    ),
    (
        Section::Intent,
        &[
            "求职意向", "求职目标", "职业目标", "期望职位", "job objective", "career objective",
        ],
    ),
];

/// 判断一行是否为章节标题。
fn detect_section(line: &str) -> Option<Section> {
    let t = line.trim();
    if t.is_empty() || t.chars().count() > 24 {
        return None;
    }
    let lower = t.to_lowercase();
    // 标题行通常不含长句
    if t.contains('。') || t.contains('，') && t.chars().count() > 12 {
        return None;
    }
    for (sec, kws) in SECTION_KEYWORDS {
        for kw in *kws {
            if lower == *kw || lower.starts_with(kw) || lower.ends_with(kw) {
                return Some(*sec);
            }
        }
    }
    None
}

/// 按章节切分文本块。
#[derive(Debug, Clone, Default)]
struct Sections {
    basic: Vec<String>,
    intent: Vec<String>,
    education: Vec<String>,
    work: Vec<String>,
    project: Vec<String>,
    skill: Vec<String>,
    language: Vec<String>,
    summary: Vec<String>,
}

fn split_sections(text: &str) -> Sections {
    let mut s = Sections::default();
    let mut cur = Section::Basic;

    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if let Some(sec) = detect_section(t) {
            // **标题后置处理**：PDF 分栏排版时，章节标题常出现在其内容**之后**。
            // 实测案例：「教育经历」标题在第 85 行，教育内容（台湾世新大学…）在第 84 行，
            // 且该标题位于「项目经历」章节内部 —— 故回溯须对**任意当前章节**生效，
            // 不能只在 cur == Basic 时触发。
            if sec != Section::Basic && sec != cur {
                // 取出当前章节尾部若干行作为回溯候选
                let (matched, remainder) = {
                    let src = section_bucket(&mut s, cur);
                    let take = src.len().min(6);
                    let tail: Vec<String> = src.drain(src.len() - take..).collect();
                    let mut matched = Vec::new();
                    let mut remainder = Vec::new();
                    for line in tail {
                        if looks_like_section_content(sec, &line) {
                            matched.push(line);
                        } else {
                            remainder.push(line);
                        }
                    }
                    (matched, remainder)
                };
                // 不属于新章节的行放回原章节
                if !remainder.is_empty() {
                    section_bucket(&mut s, cur).extend(remainder);
                }
                // 属于新章节的行移入
                if !matched.is_empty() {
                    section_bucket(&mut s, sec).extend(matched);
                }
            }
            cur = sec;
            continue; // 标题行本身不计入内容
        }
        section_bucket(&mut s, cur).push(t.to_string());
    }
    s
}

fn section_bucket<'a>(s: &'a mut Sections, sec: Section) -> &'a mut Vec<String> {
    match sec {
        Section::Basic => &mut s.basic,
        Section::Intent => &mut s.intent,
        Section::Education => &mut s.education,
        Section::Work => &mut s.work,
        Section::Project => &mut s.project,
        Section::Skill => &mut s.skill,
        Section::Language => &mut s.language,
        Section::Summary => &mut s.summary,
    }
}

/// 判断一行是否像某章节的内容（用于标题后置回填）。
fn looks_like_section_content(sec: Section, line: &str) -> bool {
    let lower = line.to_lowercase();
    // 排除描述句：含句号/逗号的长句不是结构化条目行
    // （实测：「大学期间，在台湾实习，评估该文学作品…」被误判为教育条目）
    if line.contains('。') || line.contains('，') || line.contains('；') {
        return false;
    }
    match sec {
        Section::Education => {
            // 学校名须为独立短片段
            let n = line.chars().count();
            if n > 60 {
                return false;
            }
            line.contains("大学")
                || line.contains("学院")
                || line.contains("学校")
                || lower.contains("university")
                || lower.contains("college")
                || Degree::parse(line).is_some()
        }
        Section::Work => {
            line.contains("公司")
                || line.contains("集团")
                || lower.contains("inc")
                || lower.contains("ltd")
        }
        Section::Project => line.contains("项目") || lower.contains("project"),
        Section::Skill => {
            line.contains("技能") || line.contains("证书") || lower.contains("skill")
        }
        Section::Language => line.contains("语") || lower.contains("language"),
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// 字段抽取
// ---------------------------------------------------------------------------

/// 从全文抽取结构化内容。
///
/// # 参数
///
/// - `text`：解析出的原始全文
/// - `ocr_confidence`：OCR 行置信度（`行文本 → 置信度`），文本型解析传 `None`
#[must_use]
pub fn extract(text: &str, ocr_confidence: Option<&std::collections::HashMap<String, f32>>) -> StructuredResume {
    let sections = split_sections(text);
    let mut r = StructuredResume::default();

    // 基本信息从「基础区」+ 全文兜底抽取
    let basic_source: String = sections
        .basic
        .iter()
        .chain(sections.summary.iter())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    r.basic_info = extract_basic(&basic_source, text, ocr_confidence);

    r.job_intent = extract_intent(&sections.intent.join("\n"), text);
    r.educations = extract_educations(&sections.education);
    r.works = extract_works(&sections.work);
    r.projects = extract_projects(&sections.project);
    r.skills = extract_skills(&sections.skill);
    r.languages = extract_languages(&sections.language);

    if !sections.summary.is_empty() {
        r.summary = Some(sections.summary.join("\n"));
    }

    // OCR 置信度映射
    if let Some(conf) = ocr_confidence {
        if let Some(v) = r.basic_info.phone.as_ref().and_then(|p| conf.get(p)) {
            r.confidence.set("basic_info.phone", *v);
        }
        if let Some(v) = r.basic_info.email.as_ref().and_then(|e| conf.get(e)) {
            r.confidence.set("basic_info.email", *v);
        }
        if let Some(v) = r.basic_info.name.as_ref().and_then(|n| conf.get(n)) {
            r.confidence.set("basic_info.name", *v);
        }
    }

    r
}

// ---- 基本信息 ----

/// 手机号正则（宽松匹配，抽取后由判重模块归一化）。
fn find_phone(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        // 找连续 11 位数字（允许中间有分隔符）
        if chars[i].is_ascii_digit() {
            let mut digits = String::new();
            let mut j = i;
            let mut raw = String::new();
            while j < chars.len() && digits.len() < 11 {
                let c = chars[j];
                if c.is_ascii_digit() {
                    digits.push(c);
                    raw.push(c);
                    j += 1;
                } else if (c == '-' || c == ' ' || c == '+' || c == '(' || c == ')')
                    && !digits.is_empty()
                {
                    raw.push(c);
                    j += 1;
                } else {
                    break;
                }
            }
            // 中国大陆手机号：1 开头 11 位
            if digits.len() == 11 && digits.starts_with('1') {
                // 排除后面紧跟数字的情况
                if j >= chars.len() || !chars[j].is_ascii_digit() {
                    return Some(digits);
                }
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    None
}

/// 邮箱抽取。
///
/// 需剥离标签前缀（实测 PDF 常把「邮箱：」与地址连在一起）。
fn find_email(text: &str) -> Option<String> {
    for token in text.split_whitespace() {
        let t = token.trim_matches(|c: char| {
            !c.is_alphanumeric() && c != '@' && c != '.' && c != '_' && c != '-' && c != '+'
        });
        if let Some(at) = t.find('@') {
            let (local, domain) = t.split_at(at);
            let domain = &domain[1..];
            if !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && domain.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-')
            {
                // 剥离标签前缀：取最后一个 '@' 之前的纯地址部分
                let cleaned = strip_email_label(t);
                return Some(cleaned);
            }
        }
    }
    None
}

/// 剥离邮箱前的标签前缀（如「邮箱：」「Email:」「E-mail：」）。
fn strip_email_label(raw: &str) -> String {
    let t = raw.trim();
    for label in ["邮箱：", "邮箱:", "email:", "e-mail:", "邮件：", "邮件:", "Email:", "E-mail:"] {
        if let Some(rest) = t.strip_prefix(label) {
            return rest.trim().to_string();
        }
    }
    // 兜底：从最后一个非地址字符处截断
    if let Some(at) = t.find('@') {
        let head = &t[..at];
        // 邮箱本地部分只含字母数字与 ._-+；遇到其他字符则截断
        if let Some(pos) = head
            .char_indices()
            .rev()
            .find(|(_, c)| !(c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '+')))
            .map(|(i, c)| i + c.len_utf8())
        {
            return t[pos..].to_string();
        }
    }
    t.to_string()
}

/// 姓名抽取。
///
/// 优先「姓名：XXX」标签式，其次取首行（中文 2-4 字且非章节标题）。
fn find_name(basic: &str, full: &str) -> Option<String> {
    // 标签式
    for label in ["姓名", "名字", "name"] {
        if let Some(pos) = basic.to_lowercase().find(label) {
            let rest = &basic[pos + label.len()..];
            let rest = rest.trim_start_matches([':', '：', ' ', '\t']);
            let name: String = rest
                .chars()
                .take_while(|c| !matches!(c, '|' | '｜' | '\n' | ' ' | '\t' | '，' | ','))
                .collect();
            // 去除姓名中间空白（PDF 抽取常在字间插入空格，如「扶 麟」）
            let name: String = name.trim().chars().filter(|c| !c.is_whitespace()).collect();
            if (2..=20).contains(&name.chars().count()) {
                return Some(name);
            }
        }
    }

    // 首行启发：2-4 个中文字符，或英文 2-3 词
    for line in full.lines().take(5) {
        let t = line.trim();
        if t.is_empty() || detect_section(t).is_some() {
            continue;
        }
        let cjk_count = t.chars().filter(|c| ('\u{4E00}'..='\u{9FFF}').contains(c)).count();
        // 允许字间空白：统计时排除空白
        let non_ws = t.chars().filter(|c| !c.is_whitespace()).count();
        if (2..=4).contains(&cjk_count) && non_ws == cjk_count {
            return Some(t.chars().filter(|c| !c.is_whitespace()).collect());
        }
        // 英文名：2-3 个词，全字母
        let words: Vec<&str> = t.split_whitespace().collect();
        if (2..=3).contains(&words.len())
            && words.iter().all(|w| w.chars().all(|c| c.is_alphabetic()))
            && t.chars().count() <= 40
        {
            return Some(t.to_string());
        }
    }
    None
}

/// 性别抽取。
fn find_gender(text: &str) -> Gender {
    let lower = text.to_lowercase();
    // 优先标签式
    for label in ["性别", "gender", "sex"] {
        if let Some(pos) = lower.find(label) {
            let rest = &text[pos + label.len()..];
            let rest = rest.trim_start_matches([':', '：', ' ', '\t']);
            let seg: String = rest.chars().take(6).collect();
            if seg.contains('男') || seg.to_lowercase().contains("male") {
                return Gender::Male;
            }
            if seg.contains('女') || seg.to_lowercase().contains("female") {
                return Gender::Female;
            }
        }
    }
    // 独立字符（男/女 单独出现，常见于 "男 | 32岁"）
    for line in text.lines().take(8) {
        let t = line.trim();
        if t.starts_with('男') || t.contains("| 男") || t.contains("｜男") {
            return Gender::Male;
        }
        if t.starts_with('女') || t.contains("| 女") || t.contains("｜女") {
            return Gender::Female;
        }
    }
    Gender::Unknown
}

/// 年龄抽取。
fn find_age(text: &str) -> Option<u32> {
    for line in text.lines().take(10) {
        // "32岁" / "32 岁" / "age 32"
        let t = line.trim();
        let mut chars = t.chars().peekable();
        let mut buf = String::new();
        while let Some(c) = chars.next() {
            if c.is_ascii_digit() {
                buf.push(c);
            } else if (c == '岁' || c == '歲') && !buf.is_empty() {
                if let Ok(v) = buf.parse::<u32>() {
                    if (14..=80).contains(&v) {
                        return Some(v);
                    }
                }
                buf.clear();
            } else if !buf.is_empty() && !c.is_whitespace() {
                buf.clear();
            }
        }
    }
    None
}

/// 城市抽取。
fn find_city(text: &str) -> Option<String> {
    for label in ["所在城市", "城市", "现居", "所在地", "city", "location"] {
        let lower = text.to_lowercase();
        if let Some(pos) = lower.find(label) {
            let rest = &text[pos + label.len()..];
            let rest = rest.trim_start_matches([':', '：', ' ', '\t']);
            let city: String = rest
                .chars()
                .take_while(|c| !matches!(c, '|' | '｜' | '\n' | '，' | ',' | ' ' | '。'))
                .collect();
            let city = city.trim().to_string();
            // 排除区县级复合串（如「广州·海珠-广」）：含 · 或 - 的多为地址片段，
            // 只取首段城市名
            let city = city
                .split(['·', '-', '—'])
                .next()
                .unwrap_or(&city)
                .trim()
                .to_string();
            if (2..=10).contains(&city.chars().count()) {
                return Some(city);
            }
        }
    }
    None
}

/// 工作年限抽取。
fn find_years_of_experience(text: &str) -> Option<u32> {
    for line in text.lines().take(10) {
        let t = line.trim();
        // "9年工作经验" / "9 年经验"
        if let Some(pos) = t.find('年') {
            let before: String = t[..pos]
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            let digits: String = before.chars().rev().collect();
            if let Ok(v) = digits.parse::<u32>() {
                if (0..=60).contains(&v) {
                    return Some(v);
                }
            }
        }
    }
    None
}

fn extract_basic(
    basic: &str,
    full: &str,
    _ocr_conf: Option<&std::collections::HashMap<String, f32>>,
) -> BasicInfo {
    // 手机/邮箱从全文找（可能不在基础区）
    let phone = find_phone(full);
    let email = find_email(full);

    BasicInfo {
        name: find_name(basic, full),
        gender: find_gender(full),
        birth_date: None, // 需明确日期格式才填，否则留空不编造
        age: find_age(full),
        phone,
        email,
        city: find_city(full),
        years_of_experience: find_years_of_experience(full),
    }
}

// ---- 求职意向 ----

fn extract_intent(intent: &str, full: &str) -> JobIntent {
    let mut j = JobIntent::default();

    // 期望薪资（"20-24K" / "15-25K" / "20k-24k"）
    for src in [intent, full] {
        if j.expect_salary_min.is_some() {
            break;
        }
        if let Some((min, max)) = find_salary_range(src) {
            j.expect_salary_min = Some(min);
            j.expect_salary_max = Some(max);
        } else if let Some(v) = find_salary_single(src) {
            j.expect_salary_min = Some(v);
            j.expect_salary_max = Some(v);
        }
    }

    if intent.contains("面议") || full.contains("薪资面议") {
        j.expect_salary_negotiable = true;
    }

    // 期望城市
    for label in ["期望城市", "期望地点", "意向城市", "期望工作地点", "expect city"] {
        let lower = intent.to_lowercase();
        if let Some(pos) = lower.find(label) {
            let rest = &intent[pos + label.len()..];
            let rest = rest.trim_start_matches([':', '：', ' ', '\t']);
            let city: String = rest
                .chars()
                .take_while(|c| !matches!(c, '|' | '｜' | '\n' | '，' | ',' | ' ' | '。'))
                .collect();
            let city = city.trim().to_string();
            if (2..=16).contains(&city.chars().count()) {
                j.expect_city = Some(city);
                break;
            }
        }
    }

    // 期望职位
    for label in ["期望职位", "意向职位", "应聘职位", "期望岗位", "expect position"] {
        let lower = intent.to_lowercase();
        if let Some(pos) = lower.find(label) {
            let rest = &intent[pos + label.len()..];
            let rest = rest.trim_start_matches([':', '：', ' ', '\t']);
            let pos_str: String = rest
                .chars()
                .take_while(|c| !matches!(c, '|' | '｜' | '\n' | '，' | ',' | '。'))
                .collect();
            let pos_str = pos_str.trim().to_string();
            if (2..=32).contains(&pos_str.chars().count()) {
                j.expect_position = Some(pos_str);
                break;
            }
        }
    }

    j
}

/// 薪资区间抽取（返回人民币元/月）。
///
/// **必须带单位**（K/k/万/w）或紧邻薪资关键词。
/// 否则「2020-2024」这类年份区间会被误判为薪资（实测踩坑）。
fn find_salary_range(text: &str) -> Option<(i64, i64)> {
    let chars: Vec<char> = text.chars().collect();
    for i in 0..chars.len() {
        if !chars[i].is_ascii_digit() {
            continue;
        }
        // 取第一个数字串
        let mut a = String::new();
        let mut j = i;
        while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
            a.push(chars[j]);
            j += 1;
        }
        // 分隔符
        if j >= chars.len() {
            break;
        }
        let sep = chars[j];
        if !matches!(sep, '-' | '~' | '—' | '–' | '到' | '至') {
            continue;
        }
        j += 1;
        let mut b = String::new();
        while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
            b.push(chars[j]);
            j += 1;
        }
        if a.is_empty() || b.is_empty() {
            continue;
        }
        // 单位：**必须存在**，否则视为年份区间而非薪资
        let unit = if j < chars.len() {
            match chars[j] {
                'k' | 'K' => 1000,
                'w' | 'W' | '万' => 10000,
                _ => continue, // 无单位 → 不是薪资
            }
        } else {
            continue;
        };
        let lo: f64 = a.parse().ok()?;
        let hi: f64 = b.parse().ok()?;
        // 合理性：月薪 1k~500k
        let lo_v = (lo * unit as f64) as i64;
        let hi_v = (hi * unit as f64) as i64;
        if (1000..=500_000).contains(&lo_v) && lo_v <= hi_v {
            return Some((lo_v, hi_v));
        }
    }
    None
}

fn find_salary_single(text: &str) -> Option<i64> {
    if let Some((lo, _)) = find_salary_range(text) {
        return Some(lo);
    }
    None
}

// ---- 教育经历 ----

/// 日期区间抽取（返回 (start, end)）。
fn find_date_range(line: &str) -> (Option<String>, Option<String>) {
    // 形式：2015.09-2019.06 / 2015-2019 / 2015/09 - 2019/06 / 2015年9月-2019年6月
    let norm = line
        .replace('年', ".")
        .replace('月', "")
        .replace('/', ".")
        .replace(' ', "");
    let parts: Vec<&str> = norm.split(['-', '~', '—', '–', '至']).collect();
    if parts.len() < 2 {
        return (None, None);
    }
    let start = normalize_date(parts[0]);
    let end_raw = parts[1];
    let end = if end_raw.contains("至今") || end_raw.contains("现在") || end_raw.to_lowercase().contains("present")
        || end_raw.to_lowercase().contains("current")
    {
        None
    } else {
        normalize_date(end_raw)
    };
    (start, end)
}

/// 归一化日期为 `YYYY-MM` 或 `YYYY-MM-DD`。
fn normalize_date(s: &str) -> Option<String> {
    let t = s.trim().trim_matches('.');
    if t.is_empty() {
        return None;
    }
    let segs: Vec<&str> = t.split('.').filter(|x| !x.is_empty()).collect();
    match segs.len() {
        1 => {
            let y: u32 = segs[0].parse().ok()?;
            if (1950..=2100).contains(&y) {
                Some(format!("{y:04}"))
            } else {
                None
            }
        }
        2 => {
            let y: u32 = segs[0].parse().ok()?;
            let m: u32 = segs[1].parse().ok()?;
            if (1950..=2100).contains(&y) && (1..=12).contains(&m) {
                Some(format!("{y:04}-{m:02}"))
            } else {
                None
            }
        }
        3 => {
            let y: u32 = segs[0].parse().ok()?;
            let m: u32 = segs[1].parse().ok()?;
            let d: u32 = segs[2].parse().ok()?;
            if (1950..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) {
                Some(format!("{y:04}-{m:02}-{d:02}"))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// 归一化为 `YYYY-MM`（用于 `derived_first_work_ym`）。
fn normalize_ym(s: &str) -> Option<String> {
    let d = normalize_date(s)?;
    if d.len() >= 7 {
        Some(d[..7].to_string())
    } else {
        Some(format!("{d}-01"))
    }
}

/// 教育经历抽取。
///
/// 与工作经历同构：以**学校名行**为条目锚点，日期区间按起始时间倒序配对
/// （分离式版式下日期块与内容块可能被拆开）。
fn extract_educations(lines: &[String]) -> Vec<Education> {
    // 收集日期区间（倒序：最新在前）
    let mut dates: Vec<(Option<String>, Option<String>)> = Vec::new();
    for line in lines {
        if line.chars().count() < 30 {
            let (s, e) = find_date_range(line);
            if s.is_some() {
                dates.push((s, e));
            }
        }
    }
    dates.sort_by(|a, b| b.0.cmp(&a.0));

    let mut out: Vec<Education> = Vec::new();
    let mut cur: Option<Education> = None;
    let mut date_idx = 0usize;

    for line in lines {
        let (start, end) = find_date_range(line);
        let degree = Degree::parse(line);
        let school = extract_school(line);
        let major = extract_major(line);

        // 锚点：有学校名
        let is_anchor = school.is_some();
        let is_date_only = start.is_some() && school.is_none() && major.is_none();

        if is_date_only {
            continue;
        }

        if is_anchor {
            if let Some(e) = cur.take() {
                out.push(e);
            }
            let (s, e_date) = if start.is_some() {
                (start, end)
            } else if date_idx < dates.len() {
                let d = dates[date_idx].clone();
                date_idx += 1;
                d
            } else {
                (None, None)
            };
            cur = Some(Education {
                school,
                major,
                degree: degree.unwrap_or(Degree::Unknown),
                start_date: s,
                end_date: e_date,
                is_full_time: None,
                description: Some(line.clone()),
            });
        } else if let Some(e) = cur.as_mut() {
            if e.degree == Degree::Unknown {
                if let Some(d) = degree {
                    e.degree = d;
                }
            }
            if e.major.is_none() {
                e.major = major;
            }
            if let Some(d) = &mut e.description {
                d.push('\n');
                d.push_str(line);
            }
        }
    }
    if let Some(e) = cur {
        out.push(e);
    }

    // 清理：学校/专业/学历均缺失的条目丢弃（不编造）
    out.retain(|e| {
        e.school.is_some() || e.major.is_some() || e.degree != Degree::Unknown
    });
    out
}

/// 学校名抽取。
///
/// 须排除获奖/赛事条目（实测「第九届全国大学生未来设计师大赛」含「大学生」
/// 被误判为学校）。
fn extract_school(line: &str) -> Option<String> {
    const NOT_SCHOOL: &[&str] = &[
        "大赛", "比赛", "竞赛", "奖项", "获奖", "一等奖", "二等奖", "三等奖", "证书",
        "奖学金", "荣誉", "称号", "活动", "实习", "期间",
    ];
    if NOT_SCHOOL.iter().any(|w| line.contains(w)) {
        return None;
    }
    // 取含学校特征词的片段
    let segs: Vec<&str> = line.split(['|', '｜', '·', ' ']).collect();
    for seg in &segs {
        let t = seg.trim();
        if t.contains("大学")
            || t.contains("学院")
            || t.to_lowercase().contains("university")
            || t.to_lowercase().contains("college")
            || t.to_lowercase().contains("institute")
        {
            // 去掉日期部分
            let cleaned = strip_dates(t);
            if (2..=40).contains(&cleaned.chars().count()) {
                return Some(cleaned);
            }
        }
    }
    None
}

fn extract_major(line: &str) -> Option<String> {
    // 专业特征：XX工程 / XX技术 / XX学 / XX管理
    let segs: Vec<&str> = line.split(['|', '｜', '·', ' ', '，', ',']).collect();
    for seg in &segs {
        let t = seg.trim();
        if t.ends_with("工程")
            || t.ends_with("技术")
            || t.ends_with("科学")
            || t.ends_with("管理")
            || t.ends_with("设计")
            || t.ends_with("学")
        {
            let cleaned = strip_dates(t);
            if (2..=20).contains(&cleaned.chars().count())
                && !cleaned.contains("大学")
                && !cleaned.contains("学院")
                && !Degree::parse(&cleaned).is_some()
            {
                return Some(cleaned);
            }
        }
    }
    None
}

fn strip_dates(s: &str) -> String {
    let mut out = String::new();
    let mut in_num = false;
    for c in s.chars() {
        if c.is_ascii_digit() {
            in_num = true;
            continue;
        }
        if in_num && matches!(c, '.' | '-' | '~' | '/' | '年' | '月') {
            continue;
        }
        in_num = false;
        out.push(c);
    }
    out.trim().to_string()
}

// ---- 工作经历 ----

/// 工作经历抽取。
///
/// ## 版式现状（实测）
///
/// pdfium 抽取 PDF 时，分栏排版会把「日期列」与「内容列」拆到不同文本块，
/// 出现两种版式：
///
/// | 版式 | 样例 | 特征 |
/// |---|---|---|
/// | **同行式** | `2020.04-2024.05 字节跳动 高级工程师` | 日期 + 公司同行 |
/// | **分离式** | 日期集中在顶部（`2017.09-2018.09`），公司名单独成行（`九洲音像出版公司 执行制片人`） | 日期与公司不同行 |
///
/// **锚点策略**：以「公司名 + 职位」行作为**条目锚点**（比日期行可靠），
/// 日期区间按出现顺序与锚点配对。纯描述行归入当前条目。
fn extract_works(lines: &[String]) -> Vec<Work> {
    // 第一遍：收集全部日期区间。
    // 简历惯例为**倒序**（最新经历在前），而分离式版式中日期块常整体出现在
    // 内容块之前或之后。按起始时间**倒序**排列后与锚点顺序配对，比按出现
    // 顺序配对更符合实际（实测：出现顺序配对会整体错位）。
    let mut dates: Vec<(Option<String>, Option<String>)> = Vec::new();
    for line in lines {
        if line.chars().count() < 30 {
            let (s, e) = find_date_range(line);
            if s.is_some() {
                dates.push((s, e));
            }
        }
    }
    dates.sort_by(|a, b| b.0.cmp(&a.0));

    let mut out: Vec<Work> = Vec::new();
    let mut cur: Option<Work> = None;
    let mut date_idx = 0usize;

    for line in lines {
        let (start, end) = find_date_range(line);
        let company = extract_company(line);
        let position = extract_position(line);

        // 锚点判定：有公司名，或（有日期 + 有职位）
        let is_anchor = company.is_some() || (start.is_some() && position.is_some());
        // 纯日期行（不作为锚点，日期已收集）
        let is_date_only = start.is_some() && company.is_none() && position.is_none();

        if is_date_only {
            continue;
        }

        if is_anchor {
            if let Some(w) = cur.take() {
                out.push(w);
            }
            // 同行日期优先；否则按序消费收集到的日期
            let (s, e) = if start.is_some() {
                (start, end)
            } else if date_idx < dates.len() {
                let d = dates[date_idx].clone();
                date_idx += 1;
                d
            } else {
                (None, None)
            };

            cur = Some(Work {
                company,
                position,
                start_date: s,
                end_date: e,
                department: None,
                description: Some(line.clone()),
            });
        } else if let Some(w) = cur.as_mut() {
            // 续行：补全缺失字段，累积描述
            if w.position.is_none() {
                w.position = position;
            }
            if let Some(d) = &mut w.description {
                d.push('\n');
                d.push_str(line);
            }
        }
    }
    if let Some(w) = cur {
        out.push(w);
    }

    out.retain(|w| w.company.is_some() || w.position.is_some());
    out
}

fn extract_company(line: &str) -> Option<String> {
    // 公司名须为**独立短片段**。描述句常含「公司」二字（如"与多家 IP 公司合作"），
    // 必须靠长度与标点排除，否则会把描述当成公司。
    let segs: Vec<&str> = line.split(['|', '｜', '·', ' ', '：', ':']).collect();
    for seg in &segs {
        let t = seg.trim();
        let lower = t.to_lowercase();
        if !(t.contains("公司")
            || t.contains("集团")
            || t.contains("有限")
            || t.contains("股份")
            || lower.contains("inc")
            || lower.contains("ltd")
            || lower.contains("corp")
            || lower.contains("company"))
        {
            continue;
        }
        // 排除描述句特征
        if t.contains('。') || t.contains('，') || t.contains('、') || t.contains('（') {
            continue;
        }
        let cleaned = dedup_company_suffix(&strip_dates(t));
        let n = cleaned.chars().count();
        // 公司名 2~24 字符
        if !(2..=24).contains(&n) {
            continue;
        }
        // **排除含「公司」但实为业务短语**（如「公司运营」「公司管理」「公司内部」）
        const NOT_COMPANY: &[&str] = &[
            "公司运营", "公司管理", "公司内部", "公司整体", "公司已有", "公司制度", "公司文化",
            "本公司", "各公司", "家公司", "该公司", "公司合作",
        ];
        if NOT_COMPANY.iter().any(|w| cleaned.contains(w)) {
            continue;
        }
        // 企业名须以企业后缀结尾，或为纯英文企业名
        const CORP_SUFFIX: &[&str] = &[
            "有限公司", "股份有限公司", "有限责任公司", "集团", "公司", "企业", "工作室",
            "inc", "ltd", "llc", "corp", "corporation", "company",
        ];
        let lower_c = cleaned.to_lowercase();
        if CORP_SUFFIX.iter().any(|w| lower_c.ends_with(w)) {
            return Some(cleaned);
        }
    }
    None
}

/// 去除重复的公司后缀（如「XX有限公司有限公司」→「XX有限公司」）。
///
/// PDF 抽取时「公司名」与「公司类型」可能被拼到一起。
fn dedup_company_suffix(name: &str) -> String {
    const SUFFIXES: &[&str] = &[
        "有限公司", "股份有限公司", "有限责任公司", "集团有限公司", "集团",
    ];
    let mut out = name.trim().to_string();
    for _ in 0..3 {
        let mut changed = false;
        for suffix in SUFFIXES {
            if out.len() > suffix.len() * 2 && out.ends_with(&format!("{suffix}{suffix}")) {
                let keep = out.len() - suffix.len();
                out.truncate(keep);
                changed = true;
                break;
            }
        }
        if !changed {
            break;
        }
    }
    out
}

fn extract_position(line: &str) -> Option<String> {
    const POSITION_WORDS: &[&str] = &[
        "工程师", "经理", "总监", "主管", "专员", "顾问", "分析师", "设计师", "研究员", "负责人",
        "制片人", "导演", "编剧", "运营", "产品", "开发", "测试", "架构师", "策划", "执行制片人",
        "CTO", "CEO", "VP", "engineer", "manager", "director", "developer", "designer", "analyst",
        "lead", "specialist",
    ];

    // 职位须为**独立短片段**（≤16 字符），避免把含职位词的描述句整体当职位
    let segs: Vec<&str> = line.split(['|', '｜', '·', ' ', '，', ',', '：', ':']).collect();
    for seg in &segs {
        let t = seg.trim();
        let lower = t.to_lowercase();
        if !POSITION_WORDS.iter().any(|w| lower.contains(w)) {
            continue;
        }
        let cleaned = strip_dates(t);
        let n = cleaned.chars().count();
        // 职位名通常 ≤16 字符；描述句远超此长度
        if (2..=16).contains(&n) && !cleaned.contains('。') {
            return Some(cleaned);
        }
    }
    None
}

// ---- 项目经历 ----

fn extract_projects(lines: &[String]) -> Vec<Project> {
    let mut out: Vec<Project> = Vec::new();
    let mut cur: Option<Project> = None;

    for line in lines {
        let (start, end) = find_date_range(line);
        let is_title = line.ends_with("项目")
            || line.contains("项目名称")
            || (start.is_some() && line.chars().count() < 60);

        if is_title || start.is_some() {
            if let Some(p) = cur.take() {
                out.push(p);
            }
            let mut p = Project {
                start_date: start,
                end_date: end,
                ..Default::default()
            };
            p.name = extract_project_name(line);
            p.description = Some(line.clone());
            cur = Some(p);
        } else if let Some(p) = cur.as_mut() {
            if p.role.is_none() {
                p.role = extract_position(line);
            }
            if let Some(d) = &mut p.description {
                d.push('\n');
                d.push_str(line);
            }
        }
    }
    if let Some(p) = cur {
        out.push(p);
    }

    out.retain(|p| p.name.is_some());
    out
}

fn extract_project_name(line: &str) -> Option<String> {
    for label in ["项目名称", "项目", "project"] {
        let lower = line.to_lowercase();
        if let Some(pos) = lower.find(label) {
            let rest = &line[pos + label.len()..];
            let rest = rest.trim_start_matches([':', '：', ' ', '\t']);
            let name: String = rest
                .chars()
                .take_while(|c| !matches!(c, '|' | '｜' | '\n' | '，' | ',' | '。'))
                .collect();
            let name = strip_dates(name.trim());
            if (2..=40).contains(&name.chars().count()) {
                return Some(name);
            }
        }
    }
    // 无标签：取首个片段
    let segs: Vec<&str> = line.split(['|', '｜', '·']).collect();
    let first = strip_dates(segs.first()?.trim());
    if (2..=40).contains(&first.chars().count()) {
        Some(first)
    } else {
        None
    }
}

// ---- 技能与语言 ----

fn extract_skills(lines: &[String]) -> Vec<Skill> {
    let mut out = Vec::new();
    for line in lines {
        // 分割多种分隔符
        let items: Vec<&str> = line.split(['、', '，', ',', ';', '；', '|', '｜', '/']).collect();
        for item in items {
            let t = item.trim();
            if t.is_empty() || t.chars().count() > 40 {
                continue;
            }
            // 跳过纯描述句
            if t.contains('。') || t.chars().count() > 30 {
                continue;
            }
            // 提取「熟练/精通/了解」等级
            let mut name = t.to_string();
            let mut level = None;
            for lv in ["精通", "熟练", "掌握", "了解", "熟悉", "proficient", "expert", "familiar"] {
                if let Some(p) = t.find(lv) {
                    level = Some(lv.to_string());
                    name = t.replace(lv, "").trim().to_string();
                    let _ = p;
                    break;
                }
            }
            let name = name.trim_matches([':', '：', ' ', '-']).to_string();
            if name.chars().count() >= 2 {
                out.push(Skill { name, level });
            }
        }
    }
    out
}

fn extract_languages(lines: &[String]) -> Vec<Language> {
    const LANGS: &[&str] = &[
        "英语", "日语", "韩语", "法语", "德语", "西班牙语", "俄语", "中文", "普通话", "粤语",
        "english", "japanese", "korean", "french", "german", "spanish", "russian", "chinese",
        "mandarin", "cantonese",
    ];
    let mut out = Vec::new();
    for line in lines {
        let lower = line.to_lowercase();
        for lang in LANGS {
            if lower.contains(lang) {
                let level = ["母语", "精通", "流利", "熟练", "良好", "一般", "CET-6", "CET-4", "专八", "专四", "native", "fluent"]
                    .iter()
                    .find(|l| lower.contains(*l))
                    .map(|s| (*s).to_string());
                out.push(Language {
                    name: lang.to_string(),
                    level,
                });
            }
        }
    }
    out.dedup_by(|a, b| a.name == b.name);
    out
}
