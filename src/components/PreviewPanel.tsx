/**
 * 解析预览与校正对照视图。
 *
 * 需求依据：SRS V0.5.24 FR-009（原文 vs 结构化字段对照、逐字段修正、确认入库）、
 * FR-008①（OCR 低置信度高亮）、AC-32（未确认前不落库）。
 *
 * 硬约束：
 * - 全部字段可编辑，含增删经历条目（FR-009④）
 * - 预览校正不记时间线（FR-009⑤）
 * - 关闭预览即丢弃，不留任何数据（AC-32）
 */

import { useState } from 'react';
import type {
  Education,
  PreviewView,
  Project,
  StructuredResume,
  Work,
} from '../types';
import { Notice } from './ui';
import { useMessages } from '../api/useMessages';

interface Props {
  preview: PreviewView;
  busy: boolean;
  onCorrect: (s: StructuredResume) => void;
  onConfirm: () => void;
  onDiscard: () => void;
}

/** 预览面板用到的全部文案键（NFR-37：禁止硬编码）。 */
const PREVIEW_KEYS = [
  'import.preview.incomplete_notice',
  'import.preview.dedup_limited_notice',
  'import.preview.low_confidence_notice',
  'import.preview.source_unavailable_notice',
  'import.preview.unnamed_hint',
  'import.preview.date_hint',
  'import.preview.date_until_now_hint',
  'import.preview.no_education',
  'import.preview.no_work',
  'import.preview.no_project',
  'import.preview.footer_note',
  'import.preview.raw_pane',
  'import.preview.form_pane',
  'import.preview.group_basic',
  'import.preview.group_intent',
  'import.preview.group_education',
  'import.preview.group_work',
  'import.preview.group_project',
  'import.preview.group_summary',
  'import.preview.field_name',
  'import.preview.field_gender',
  'import.preview.field_age',
  'import.preview.field_phone',
  'import.preview.field_email',
  'import.preview.field_city',
  'import.preview.field_years',
  'import.preview.field_expect_position',
  'import.preview.field_expect_city',
  'import.preview.field_salary_min',
  'import.preview.field_salary_max',
  'import.preview.field_school',
  'import.preview.field_degree',
  'import.preview.field_major',
  'import.preview.field_start',
  'import.preview.field_end',
  'import.preview.field_company',
  'import.preview.field_position',
  'import.preview.field_project_name',
  'import.preview.field_role',
  'import.preview.btn_add',
  'import.preview.btn_remove',
  'import.preview.btn_discard',
  'import.preview.btn_confirm',
  'import.preview.entry_nth',
  'import.preview.low_conf_hint',
  'import.preview.gender_male',
  'import.preview.gender_female',
  'import.preview.gender_unknown',
  'import.degree.unknown',
  'import.degree.below_high_school',
  'import.degree.high_school',
  'import.degree.associate',
  'import.degree.bachelor',
  'import.degree.master',
  'import.degree.phd',
];

/** 空教育经历。 */
const emptyEdu = (): Education => ({
  school: null,
  degree: 'unknown',
  major: null,
  start_date: null,
  end_date: null,
  is_full_time: null,
  description: null,
});

/** 空工作经历。 */
const emptyWork = (): Work => ({
  company: null,
  position: null,
  department: null,
  start_date: null,
  end_date: null,
  description: null,
});

/** 空项目经历。 */
const emptyProject = (): Project => ({
  name: null,
  role: null,
  start_date: null,
  end_date: null,
  description: null,
});

/** 学历枚举值（0.6 学历枚举）；显示文案取自 msgcatalog。 */
const DEGREE_VALUES = [
  'unknown',
  'below_high_school',
  'high_school',
  'associate',
  'bachelor',
  'master',
  'phd',
] as const;

export function PreviewPanel({ preview, busy, onCorrect, onConfirm, onDiscard }: Props) {
  const [data, setData] = useState<StructuredResume>(preview.structured);
  const { t } = useMessages(PREVIEW_KEYS);

  /** 提交校正。 */
  const commit = (next: StructuredResume) => {
    setData(next);
    onCorrect(next);
  };

  const lowConf = new Set(preview.low_confidence_fields);
  const isLow = (field: string) =>
    lowConf.has(field) || [...lowConf].some((f) => f.includes(field));

  // ---- 基本信息 ----
  const setBasic = (key: keyof StructuredResume['basic_info'], v: string) => {
    commit({
      ...data,
      basic_info: {
        ...data.basic_info,
        [key]: v === '' ? null : key === 'age' || key === 'years_of_experience' ? Number(v) : v,
      },
    });
  };

  // ---- 求职意向 ----
  const setIntent = (
    key: keyof StructuredResume['job_intent'],
    v: string | number | boolean,
  ) => {
    commit({
      ...data,
      job_intent: { ...data.job_intent, [key]: v === '' ? null : v },
    });
  };

  // ---- 列表增删改 ----
  const updateList = <T,>(key: 'educations' | 'works' | 'projects', idx: number, patch: Partial<T>) => {
    const list = [...(data[key] as unknown as T[])];
    list[idx] = { ...list[idx], ...patch };
    commit({ ...data, [key]: list });
  };

  const addItem = (key: 'educations' | 'works' | 'projects') => {
    const mk = key === 'educations' ? emptyEdu : key === 'works' ? emptyWork : emptyProject;
    commit({ ...data, [key]: [...(data[key] as unknown[]), mk()] });
  };

  const removeItem = (key: 'educations' | 'works' | 'projects', idx: number) => {
    const list = [...(data[key] as unknown[])];
    list.splice(idx, 1);
    commit({ ...data, [key]: list });
  };

  const b = data.basic_info;
  const j = data.job_intent;

  return (
    <>
      {/* 判定提示 */}
      {preview.verdict.status === 'incomplete' && (
        <Notice level="warn" title={t('import.preview.incomplete_notice')}>
          {t('import.preview.incomplete_notice', {
            field: preview.verdict.reasons.join('；'),
          })}
        </Notice>
      )}
      {preview.verdict.dedup_limited && (
        <Notice level="warn">{t('import.preview.dedup_limited_notice')}</Notice>
      )}
      {preview.low_confidence_fields.length > 0 && (
        <Notice level="info">
          {t('import.preview.low_confidence_notice', {
            field:
              preview.low_confidence_fields.slice(0, 6).join('、') +
              (preview.low_confidence_fields.length > 6 ? ' …' : ''),
          })}
        </Notice>
      )}
      {!preview.source_available && (
        <Notice level="err">{t('import.preview.source_unavailable_notice')}</Notice>
      )}

      <div className="preview-grid">
        {/* 左：原文 */}
        <div className="preview-pane">
          <div className="preview-pane-head">
            {t('import.preview.raw_pane')}（{preview.format_display}）
          </div>
          <div className="preview-raw">{preview.raw_text || '（未提取到正文）'}</div>
        </div>

        {/* 右：结构化字段 */}
        <div className="preview-pane">
          <div className="preview-pane-head">{t('import.preview.form_pane')}</div>
          <div className="preview-form">
            {/* 基本信息 */}
            <div className="field-group">
              <h4 className="field-group-title">基本信息</h4>
              <div className="field-grid">
                <div className={`field ${isLow('name') ? 'low-confidence' : ''}`}>
                  <label>{t('import.preview.field_name')}</label>
                  <input
                    value={b.name ?? ''}
                    placeholder={t('import.preview.unnamed_hint')}
                    onChange={(e) => setBasic('name', e.target.value)}
                  />
                  {isLow('name') && <span className="field-hint">{t('import.preview.low_conf_hint')}</span>}
                </div>
                <div className="field">
                  <label>{t('import.preview.field_gender')}</label>
                  <select
                    value={b.gender}
                    onChange={(e) => setBasic('gender', e.target.value)}
                  >
                    <option value="unknown">{t('import.preview.gender_unknown')}</option>
                    <option value="male">{t('import.preview.gender_male')}</option>
                    <option value="female">{t('import.preview.gender_female')}</option>
                  </select>
                </div>
                <div className="field">
                  <label>{t('import.preview.field_age')}</label>
                  <input
                    type="number"
                    value={b.age ?? ''}
                    onChange={(e) => setBasic('age', e.target.value)}
                  />
                </div>
                <div className={`field ${isLow('phone') ? 'low-confidence' : ''}`}>
                  <label>{t('import.preview.field_phone')}</label>
                  <input
                    value={b.phone ?? ''}
                    onChange={(e) => setBasic('phone', e.target.value)}
                  />
                  {isLow('phone') && <span className="field-hint">{t('import.preview.low_conf_hint')}</span>}
                </div>
                <div className={`field ${isLow('email') ? 'low-confidence' : ''}`}>
                  <label>{t('import.preview.field_email')}</label>
                  <input
                    value={b.email ?? ''}
                    onChange={(e) => setBasic('email', e.target.value)}
                  />
                  {isLow('email') && <span className="field-hint">{t('import.preview.low_conf_hint')}</span>}
                </div>
                <div className="field">
                  <label>{t('import.preview.field_city')}</label>
                  <input
                    value={b.city ?? ''}
                    onChange={(e) => setBasic('city', e.target.value)}
                  />
                </div>
                <div className="field">
                  <label>{t('import.preview.field_years')}</label>
                  <input
                    type="number"
                    value={b.years_of_experience ?? ''}
                    onChange={(e) => setBasic('years_of_experience', e.target.value)}
                  />
                </div>
              </div>
            </div>

            {/* 求职意向 */}
            <div className="field-group">
              <h4 className="field-group-title">求职意向</h4>
              <div className="field-grid">
                <div className="field">
                  <label>{t('import.preview.field_expect_position')}</label>
                  <input
                    value={j.expect_position ?? ''}
                    onChange={(e) => setIntent('expect_position', e.target.value)}
                  />
                </div>
                <div className="field">
                  <label>{t('import.preview.field_expect_city')}</label>
                  <input
                    value={j.expect_city ?? ''}
                    onChange={(e) => setIntent('expect_city', e.target.value)}
                  />
                </div>
                <div className="field">
                  <label>{t('import.preview.field_salary_min')}</label>
                  <input
                    type="number"
                    value={j.expect_salary_min ?? ''}
                    onChange={(e) =>
                      setIntent(
                        'expect_salary_min',
                        e.target.value === '' ? '' : Number(e.target.value),
                      )
                    }
                  />
                </div>
                <div className="field">
                  <label>{t('import.preview.field_salary_max')}</label>
                  <input
                    type="number"
                    value={j.expect_salary_max ?? ''}
                    onChange={(e) =>
                      setIntent(
                        'expect_salary_max',
                        e.target.value === '' ? '' : Number(e.target.value),
                      )
                    }
                  />
                </div>
              </div>
            </div>

            {/* 教育经历 */}
            <div className="field-group">
              <div className="flex-between">
                <h4 className="field-group-title mb-0">{t('import.preview.group_education')}（{data.educations.length}）</h4>
                <button className="btn btn-sm btn-ghost" onClick={() => addItem('educations')}>
                  {t('import.preview.btn_add')}
                </button>
              </div>
              <div className="entry-list mt-8">
                {data.educations.map((e, i) => (
                  <div className="entry" key={i}>
                    <div className="entry-head">
                      <span>{t('import.preview.entry_nth', { count: String(i + 1) })}</span>
                      <button
                        className="btn btn-sm btn-ghost"
                        onClick={() => removeItem('educations', i)}
                      >
                        {t('import.preview.btn_remove')}
                      </button>
                    </div>
                    <div className="field-grid">
                      <div className="field">
                        <label>{t('import.preview.field_school')}</label>
                        <input
                          value={e.school ?? ''}
                          onChange={(ev) =>
                            updateList<Education>('educations', i, {
                              school: ev.target.value || null,
                            })
                          }
                        />
                      </div>
                      <div className="field">
                        <label>{t('import.preview.field_degree')}</label>
                        <select
                          value={e.degree}
                          onChange={(ev) =>
                            updateList<Education>('educations', i, { degree: ev.target.value })
                          }
                        >
                          {DEGREE_VALUES.map((v) => (
                            <option key={v} value={v}>
                              {t(`import.degree.${v}`)}
                            </option>
                          ))}
                        </select>
                      </div>
                      <div className="field">
                        <label>{t('import.preview.field_major')}</label>
                        <input
                          value={e.major ?? ''}
                          onChange={(ev) =>
                            updateList<Education>('educations', i, {
                              major: ev.target.value || null,
                            })
                          }
                        />
                      </div>
                      <div className="field">
                        <label>{t('import.preview.field_start')}</label>
                        <input
                          value={e.start_date ?? ''}
                          placeholder={t('import.preview.date_hint')}
                          onChange={(ev) =>
                            updateList<Education>('educations', i, {
                              start_date: ev.target.value || null,
                            })
                          }
                        />
                      </div>
                      <div className="field">
                        <label>{t('import.preview.field_end')}</label>
                        <input
                          value={e.end_date ?? ''}
                          placeholder={t('import.preview.date_until_now_hint')}
                          onChange={(ev) =>
                            updateList<Education>('educations', i, {
                              end_date: ev.target.value || null,
                            })
                          }
                        />
                      </div>
                    </div>
                  </div>
                ))}
                {data.educations.length === 0 && (
                  <div className="muted" style={{ fontSize: 12 }}>
                    {t('import.preview.no_education')}
                  </div>
                )}
              </div>
            </div>

            {/* 工作经历 */}
            <div className="field-group">
              <div className="flex-between">
                <h4 className="field-group-title mb-0">{t('import.preview.group_work')}（{data.works.length}）</h4>
                <button className="btn btn-sm btn-ghost" onClick={() => addItem('works')}>
                  {t('import.preview.btn_add')}
                </button>
              </div>
              <div className="entry-list mt-8">
                {data.works.map((w, i) => (
                  <div className="entry" key={i}>
                    <div className="entry-head">
                      <span>{t('import.preview.entry_nth', { count: String(i + 1) })}</span>
                      <button
                        className="btn btn-sm btn-ghost"
                        onClick={() => removeItem('works', i)}
                      >
                        {t('import.preview.btn_remove')}
                      </button>
                    </div>
                    <div className="field-grid">
                      <div className="field">
                        <label>{t('import.preview.field_company')}</label>
                        <input
                          value={w.company ?? ''}
                          onChange={(ev) =>
                            updateList<Work>('works', i, { company: ev.target.value || null })
                          }
                        />
                      </div>
                      <div className="field">
                        <label>{t('import.preview.field_position')}</label>
                        <input
                          value={w.position ?? ''}
                          onChange={(ev) =>
                            updateList<Work>('works', i, { position: ev.target.value || null })
                          }
                        />
                      </div>
                      <div className="field">
                        <label>{t('import.preview.field_start')}</label>
                        <input
                          value={w.start_date ?? ''}
                          placeholder={t('import.preview.date_hint')}
                          onChange={(ev) =>
                            updateList<Work>('works', i, { start_date: ev.target.value || null })
                          }
                        />
                      </div>
                      <div className="field">
                        <label>{t('import.preview.field_end')}</label>
                        <input
                          value={w.end_date ?? ''}
                          placeholder={t('import.preview.date_until_now_hint')}
                          onChange={(ev) =>
                            updateList<Work>('works', i, { end_date: ev.target.value || null })
                          }
                        />
                      </div>
                    </div>
                  </div>
                ))}
                {data.works.length === 0 && (
                  <div className="muted" style={{ fontSize: 12 }}>
                    {t('import.preview.no_work')}
                  </div>
                )}
              </div>
            </div>

            {/* 项目经历 */}
            <div className="field-group">
              <div className="flex-between">
                <h4 className="field-group-title mb-0">{t('import.preview.group_project')}（{data.projects.length}）</h4>
                <button className="btn btn-sm btn-ghost" onClick={() => addItem('projects')}>
                  {t('import.preview.btn_add')}
                </button>
              </div>
              <div className="entry-list mt-8">
                {data.projects.map((p, i) => (
                  <div className="entry" key={i}>
                    <div className="entry-head">
                      <span>{t('import.preview.entry_nth', { count: String(i + 1) })}</span>
                      <button
                        className="btn btn-sm btn-ghost"
                        onClick={() => removeItem('projects', i)}
                      >
                        {t('import.preview.btn_remove')}
                      </button>
                    </div>
                    <div className="field-grid">
                      <div className="field">
                        <label>{t('import.preview.field_project_name')}</label>
                        <input
                          value={p.name ?? ''}
                          onChange={(ev) =>
                            updateList<Project>('projects', i, { name: ev.target.value || null })
                          }
                        />
                      </div>
                      <div className="field">
                        <label>{t('import.preview.field_role')}</label>
                        <input
                          value={p.role ?? ''}
                          onChange={(ev) =>
                            updateList<Project>('projects', i, { role: ev.target.value || null })
                          }
                        />
                      </div>
                    </div>
                  </div>
                ))}
                {data.projects.length === 0 && (
                  <div className="muted" style={{ fontSize: 12 }}>
                    {t('import.preview.no_project')}
                  </div>
                )}
              </div>
            </div>

            {/* 个人总结 */}
            <div className="field-group">
              <h4 className="field-group-title">个人总结</h4>
              <div className="field">
                <textarea
                  value={data.summary ?? ''}
                  onChange={(e) => commit({ ...data, summary: e.target.value || null })}
                />
              </div>
            </div>
          </div>
        </div>
      </div>

      {/* 操作栏 */}
      <div className="card mt-16">
        <div className="card-body">
          <div className="flex-between">
            <div className="muted" style={{ fontSize: 13 }}>
              {t('import.preview.footer_note')}
            </div>
            <div className="btn-row">
              <button className="btn" onClick={onDiscard} disabled={busy}>
                {t('import.preview.btn_discard')}
              </button>
              <button
                className="btn btn-primary"
                onClick={onConfirm}
                disabled={busy || !preview.source_available}
              >
                {t('import.preview.btn_confirm')}
              </button>
            </div>
          </div>
        </div>
      </div>
    </>
  );
}
