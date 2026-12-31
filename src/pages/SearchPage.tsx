/**
 * 全文检索页。
 *
 * 需求依据：SRS V0.5.24 FR-002、AC-34。
 *
 * 约束：
 * - 检索范围仅限已入库版本（解析失败未入库的简历不进索引）
 * - 回收站、已合并记录不出现
 * - 达到 200 条上限须提示，不得静默截断
 */

import React, { useState } from 'react';
import { getMessage, searchResume } from '../api';
import type { MessageView, SearchResult } from '../types';
import { Empty, Loading, Notice } from '../components/ui';
import { useMessages } from '../api/useMessages';

/** 相关度键（显示文案取自 msgcatalog）。 */
const RELEVANCE_KEYS: Record<string, string> = {
  exact_contact: 'search.relevance.exact_contact',
  exact_name: 'search.relevance.exact_name',
  contains_name: 'search.relevance.contains_name',
  contains_org: 'search.relevance.contains_org',
  content_hit: 'search.relevance.content_hit',
};

/** 检索页用到的全部文案键（NFR-37：禁止硬编码）。 */
const SEARCH_KEYS = [
  'search.page.title',
  'search.page.subtitle',
  'search.page.placeholder',
  'search.page.btn',
  'search.page.searching',
  'search.page.hint',
  'search.page.result_title',
  'search.page.result_truncated',
  'search.page.empty_title',
  'search.page.empty_desc',
  'search.tag.not_current',
  'search.relevance.exact_contact',
  'search.relevance.exact_name',
  'search.relevance.contains_name',
  'search.relevance.contains_org',
  'search.relevance.content_hit',
  'ui.loading',
];

export function SearchPage() {
  const [kw, setKw] = useState('');
  const [result, setResult] = useState<SearchResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [hint, setHint] = useState<MessageView | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const { t } = useMessages(SEARCH_KEYS);

  const run = async () => {
    if (!kw.trim()) return;
    setBusy(true);
    setErr(null);
    setHint(null);
    try {
      const r = await searchResume(kw);
      setResult(r);
      if (r.hint_key) {
        // 达到上限的提示（文案取自 NFR-37）
        setHint(await getMessage(r.hint_key));
      }
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  /** 高亮命中词。 */
  const highlight = (text: string) => {
    if (!kw) return text;
    const parts = text.split(kw);
    return parts.map((p, i) => (
      <React.Fragment key={i}>
        {p}
        {i < parts.length - 1 && <mark>{kw}</mark>}
      </React.Fragment>
    ));
  };

  return (
    <>
      <div className="page-head">
        <div>
          <h1 className="page-title">{t('search.page.title')}</h1>
          <p className="page-sub">{t('search.page.subtitle')}</p>
        </div>
      </div>

      <div className="card">
        <div className="card-body">
          <div className="gap-8">
            <input
              style={{
                flex: 1,
                height: 36,
                padding: '0 12px',
                border: '1px solid var(--border)',
                borderRadius: 'var(--radius)',
                font: 'inherit',
                outline: 'none',
              }}
              placeholder={t('search.page.placeholder')}
              value={kw}
              onChange={(e) => setKw(e.target.value)}
              onKeyDown={(e) => e.key === 'Enter' && void run()}
            />
            <button className="btn btn-primary" onClick={run} disabled={busy || !kw.trim()}>
              {busy ? t('search.page.searching') : t('search.page.btn')}
            </button>
          </div>
          <div className="muted mt-8" style={{ fontSize: 12 }}>
            {t('search.page.hint')}
          </div>
        </div>
      </div>

      {err && <Notice level="err">{err}</Notice>}
      {busy && <Loading text={t('search.page.searching')} />}
      {hint && (
        <Notice level="warn" title={hint.what_happened ?? '条件过宽'}>
          {hint.what_to_do ?? hint.text}
        </Notice>
      )}

      {result && !busy && (
        <div className="card">
          <div className="card-head">
            <h2 className="card-title">
              {result.truncated
                ? t('search.page.result_truncated', {
                    total: String(result.total),
                    count: String(result.hits.length),
                  })
                : t('search.page.result_title', { count: String(result.total) })}
            </h2>
          </div>
          <div className="card-body tight">
            {result.hits.length === 0 ? (
              <Empty title={t('search.page.empty_title')}>{t('search.page.empty_desc')}</Empty>
            ) : (
              result.hits.map((h) => (
                <div className="hit" key={`${h.version_id}-${h.snippet.length}`}>
                  <div className="hit-head">
                    <span className="tag info">
                      {t(RELEVANCE_KEYS[h.relevance] ?? h.relevance)}
                    </span>
                    <span className="tag muted">v{h.version_no}</span>
                    {!h.is_current && (
                      <span className="tag warn">{t('search.tag.not_current')}</span>
                    )}
                    <span className="mono muted" style={{ fontSize: 11 }}>
                      人才 {h.talent_id.slice(0, 8)}
                    </span>
                  </div>
                  <div className="hit-snippet">{highlight(h.snippet)}</div>
                </div>
              ))
            )}
          </div>
        </div>
      )}
    </>
  );
}
