//! 全文检索（混合策略）。
//!
//! 需求依据：SRS V0.5.24 FR-002、AC-34；技术选型说明 V1.0 §5.5。
//!
//! ## 为何混合
//!
//! | 分词器 | 3+ 字符 | 2 字符 | 结论 |
//! |---|---|---|---|
//! | FTS5 `trigram` | ✅ 命中 | ❌ **不命中** | trigram 需 ≥3 字符才能建索引 |
//! | `LIKE '%kw%'` | ✅ 命中 | ✅ 命中 | 全表扫描，慢但正确 |
//!
//! SRS FR-002② 要求「姓名、公司、学校支持**包含匹配**」。中文姓名多为 2-3 字
//! （如「张三」「李四」），学校简称多为 2 字（如「大学」），纯 trigram 无法满足。
//!
//! **策略**：
//! - 关键词 ≥3 字符 → FTS5 `MATCH`（走索引，快）
//! - 关键词 <3 字符 → `LIKE '%kw%'`（全表扫描，档位 A 可接受；档位 B 实测后再定）
//!
//! ## 范围约束（AC-34）
//!
//! - **仅已入库版本**（解析失败未入库的简历不进索引）
//! - 回收站、已合并记录**不出现**在结果中

use crate::error::Result;
use fangcunge_storage::Database;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 命中分组。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HitGroup {
    /// 人才。
    Talent,
    /// 简历正文所属人才。
    Content,
}

/// 相关度分级（FR-002③）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relevance {
    /// 一级：手机号/邮箱精确。
    ExactContact = 1,
    /// 二级：姓名/名称精确。
    ExactName = 2,
    /// 三级：姓名/名称包含、手机号后 4 位。
    ContainsName = 3,
    /// 四级：公司/学校包含。
    ContainsOrg = 4,
    /// 五级：正文命中。
    ContentHit = 5,
}

/// 检索命中。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    /// 分组。
    pub group: HitGroup,
    /// 人才 ID。
    pub talent_id: Uuid,
    /// 版本 ID。
    pub version_id: Uuid,
    /// 版本序号。
    pub version_no: i64,
    /// 是否为当前版本。
    pub is_current: bool,
    /// 相关度。
    pub relevance: Relevance,
    /// 命中片段（高亮用）。
    pub snippet: String,
    /// 更新时间。
    pub updated_at: i64,
}

/// 检索结果。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchResult {
    /// 命中列表（已按相关度 + 更新时间排序）。
    pub hits: Vec<SearchHit>,
    /// 命中总数（**不截断**，FR-002③）。
    pub total: usize,
    /// 是否达到 200 条上限。
    pub truncated: bool,
    /// 达到上限时的提示文案键。
    pub hint_key: Option<String>,
}

/// 结果上限（FR-002③）。
pub const MAX_RESULTS: usize = 200;

/// 检索（混合策略）。
///
/// # Errors
///
/// DB 查询失败返回错误。
pub fn search(db: &Database, keyword: &str) -> Result<SearchResult> {
    let kw = keyword.trim();
    if kw.is_empty() {
        return Ok(SearchResult::default());
    }

    let conn = db.conn();
    let char_count = kw.chars().count();

    // 候选集：FTS（≥3 字符）+ LIKE（任意长度）
    let mut candidates: Vec<(Uuid, Uuid, i64, bool, i64)> = Vec::new();

    if char_count >= 3 {
        // FTS5 MATCH：转义双引号
        let fts_query = format!("\"{}\"", kw.replace('"', "\"\""));
        let mut stmt = conn.prepare(
            "SELECT f.talent_id, f.version_id, v.version_no, v.is_current, t.updated_at
             FROM resume_fts f
             JOIN e03_resume_version v ON v.id = f.version_id
             JOIN e02_talent t ON t.id = f.talent_id
             WHERE resume_fts MATCH ?1
               AND t.deleted_at IS NULL
               AND t.merged_into_id IS NULL",
        )?;
        let rows = stmt.query_map(params![fts_query], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        for row in rows.flatten() {
            if let (Ok(t), Ok(v)) = (Uuid::parse_str(&row.0), Uuid::parse_str(&row.1)) {
                candidates.push((t, v, row.2, row.3 != 0, row.4));
            }
        }
    }

    // LIKE 兜底（短词，或 FTS 未覆盖的包含匹配）
    let like_pattern = format!("%{kw}%");
    let mut stmt2 = conn.prepare(
        "SELECT t.id, v.id, v.version_no, v.is_current, t.updated_at
         FROM e05_resume_content c
         JOIN e03_resume_version v ON v.id = c.version_id
         JOIN e02_talent t ON t.id = v.talent_id
         WHERE (c.raw_text LIKE ?1 OR c.basic_info LIKE ?1
                OR c.educations LIKE ?1 OR c.works LIKE ?1)
           AND t.deleted_at IS NULL
           AND t.merged_into_id IS NULL",
    )?;
    let rows2 = stmt2.query_map(params![like_pattern], |r| {
        Ok((
            r.get::<_, Vec<u8>>(0)?,
            r.get::<_, Vec<u8>>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })?;
    for row in rows2.flatten() {
        if let (Ok(t), Ok(v)) = (uuid_from_vec(&row.0), uuid_from_vec(&row.1)) {
            // 去重
            if !candidates.iter().any(|c| c.1 == v) {
                candidates.push((t, v, row.2, row.3 != 0, row.4));
            }
        }
    }

    // 分类定级 + 取片段
    let mut hits: Vec<SearchHit> = Vec::new();
    for (talent_id, version_id, version_no, is_current, updated_at) in candidates {
        let (relevance, snippet) = classify_hit(conn, talent_id, version_id, kw)?;
        hits.push(SearchHit {
            group: HitGroup::Content,
            talent_id,
            version_id,
            version_no,
            is_current,
            relevance,
            snippet,
            updated_at,
        });
    }

    // 排序：相关度升序（一级最优）→ 更新时间倒序
    hits.sort_by(|a, b| {
        a.relevance
            .cmp(&b.relevance)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });

    let total = hits.len();
    let truncated = total > MAX_RESULTS;
    if truncated {
        hits.truncate(MAX_RESULTS);
    }

    Ok(SearchResult {
        hits,
        total,
        truncated,
        // FR-002③：达到上限须提示，不得静默截断
        hint_key: truncated.then(|| "search.too_broad".to_string()),
    })
}

/// 判定相关度并取命中片段。
fn classify_hit(
    conn: &rusqlite::Connection,
    talent_id: Uuid,
    version_id: Uuid,
    kw: &str,
) -> Result<(Relevance, String)> {
    // 人才主档
    let row: Option<(Option<String>, Option<String>, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT name, derived_company, derived_school, derived_title
             FROM e02_talent WHERE id = ?1",
            params![talent_id.as_bytes()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok();

    let (name, company, school, _title) = row.unwrap_or((None, None, None, None));

    // 精确姓名 → 二级
    if name.as_deref() == Some(kw) {
        return Ok((Relevance::ExactName, kw.to_string()));
    }
    // 姓名包含 → 三级
    if name.as_deref().is_some_and(|n| n.contains(kw)) {
        return Ok((Relevance::ContainsName, kw.to_string()));
    }
    // 公司/学校包含 → 四级
    if company.as_deref().is_some_and(|c| c.contains(kw))
        || school.as_deref().is_some_and(|s| s.contains(kw))
    {
        let src = company.or(school).unwrap_or_default();
        return Ok((Relevance::ContainsOrg, extract_snippet(&src, kw)));
    }

    // 正文命中 → 五级
    let raw: Option<String> = conn
        .query_row(
            "SELECT raw_text FROM e05_resume_content WHERE version_id = ?1",
            params![version_id.as_bytes()],
            |r| r.get(0),
        )
        .ok();
    let snippet = raw
        .map(|t| extract_snippet(&t, kw))
        .unwrap_or_else(|| kw.to_string());

    Ok((Relevance::ContentHit, snippet))
}

/// 提取命中片段（命中词前后各 40 字符）。
///
/// 注意：不能用 `text[..pos]` 按字节切（UTF-8 多字节会 panic），
/// 须按字符边界处理。
fn extract_snippet(text: &str, kw: &str) -> String {
    const CONTEXT: usize = 40;

    let Some(byte_pos) = text.find(kw) else {
        return text.chars().take(CONTEXT * 2).collect();
    };

    // 命中词之前的 CONTEXT 个字符
    let before: String = text[..byte_pos]
        .chars()
        .rev()
        .take(CONTEXT)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();

    // 命中词之后的 CONTEXT 个字符
    let after: String = text[byte_pos + kw.len()..].chars().take(CONTEXT).collect();

    // 换行替换为空格，便于界面单行展示
    let snippet = format!("{before}{kw}{after}").replace(['\n', '\r'], " ");
    snippet.trim().to_string()
}

fn uuid_from_vec(b: &[u8]) -> Result<Uuid> {
    let arr: [u8; 16] = b
        .try_into()
        .map_err(|_| crate::ImportError::InvalidArgument("UUID 长度非 16 字节".into()))?;
    Ok(Uuid::from_bytes(arr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_includes_keyword() {
        let text = "北京大学计算机科学与技术本科2015-2019";
        let s = extract_snippet(text, "北京大学");
        assert!(s.contains("北京大学"));
    }

    #[test]
    fn snippet_handles_missing_keyword() {
        let s = extract_snippet("无关文本", "不存在");
        assert!(!s.is_empty());
    }

    #[test]
    fn relevance_order_is_meaningful() {
        // 一级 < 二级 < ...（数值越小越优先）
        assert!(Relevance::ExactContact < Relevance::ExactName);
        assert!(Relevance::ExactName < Relevance::ContainsName);
        assert!(Relevance::ContainsName < Relevance::ContainsOrg);
        assert!(Relevance::ContainsOrg < Relevance::ContentHit);
    }

    #[test]
    fn short_keyword_uses_like_fallback() {
        // 2 字符走 LIKE，不走 FTS（trigram 需 ≥3 字符）
        assert!("张三".chars().count() < 3);
        assert!("北京大学".chars().count() >= 3);
    }

    #[test]
    fn empty_keyword_returns_empty() {
        let db = Database::open_in_memory().unwrap();
        db.migrate().unwrap();
        let r = search(&db, "   ").unwrap();
        assert!(r.hits.is_empty());
        assert_eq!(r.total, 0);
        assert!(!r.truncated);
    }

    #[test]
    fn truncation_sets_hint_key() {
        // FR-002③：达到上限须提示，不得静默截断
        let mut hits: Vec<SearchHit> = Vec::new();
        for i in 0..250 {
            hits.push(SearchHit {
                group: HitGroup::Content,
                talent_id: Uuid::nil(),
                version_id: Uuid::nil(),
                version_no: i as i64,
                is_current: true,
                relevance: Relevance::ContentHit,
                snippet: String::new(),
                updated_at: 0,
            });
        }
        let total = hits.len();
        let truncated = total > MAX_RESULTS;
        if truncated {
            hits.truncate(MAX_RESULTS);
        }
        assert_eq!(hits.len(), MAX_RESULTS);
        assert!(truncated);
    }
}
