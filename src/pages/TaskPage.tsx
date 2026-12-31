/**
 * 导入任务历史页。
 *
 * 需求依据：SRS V0.5.24 FR-005⑥（任务历史可回看）、AC-68（守恒三处一致）。
 */

import { useEffect, useState } from 'react';
import { listTasks, taskDetail } from '../api';
import type { ItemView, TaskView } from '../types';
import { Conservation, Empty, Loading, Notice, ResultTag, formatBytes, formatTime } from '../components/ui';
import { useMessages } from '../api/useMessages';

/** 导入方式键（显示文案取自 msgcatalog）。 */
const MODE_KEYS: Record<string, string> = {
  single_upload: 'task.mode.single_upload',
  multi_select: 'task.mode.multi_select',
  drag_drop: 'task.mode.drag_drop',
  folder: 'task.mode.folder',
};

/** 任务状态配置（tone + 文案键）。 */
const STATUS_CFG: Record<string, { tone: string; key: string }> = {
  running: { tone: 'info', key: 'task.status.running' },
  completed: { tone: 'ok', key: 'task.status.completed' },
  partially_succeeded: { tone: 'warn', key: 'task.status.partially_succeeded' },
  cancelled: { tone: 'muted', key: 'task.status.cancelled' },
  interrupted: { tone: 'err', key: 'task.status.interrupted' },
};

/** 任务页用到的全部文案键（NFR-37：禁止硬编码）。 */
const TASK_KEYS = [
  'task.page.title',
  'task.page.subtitle',
  'task.page.refresh',
  'task.page.list_title',
  'task.page.detail_title',
  'task.page.collapse',
  'task.page.btn_detail',
  'task.page.empty_title',
  'task.page.empty_desc',
  'task.page.empty_items',
  'task.page.retry_notice',
  'task.mode.single_upload',
  'task.mode.multi_select',
  'task.mode.drag_drop',
  'task.mode.folder',
  'task.status.running',
  'task.status.completed',
  'task.status.partially_succeeded',
  'task.status.cancelled',
  'task.status.interrupted',
  'task.col.started_at',
  'task.col.mode',
  'task.col.status',
  'task.col.conservation',
  'task.col.failure_code',
  'task.col.failure_stage',
  'task.conservation.ok',
  'task.conservation.err',
  'import.label.total',
  'import.label.success',
  'import.label.failed',
  'import.label.duplicate',
  'import.label.pending',
  'import.label.cancelled',
  'import.label.not_executed',
  'import.result.col_file',
  'import.result.col_size',
  'import.result.col_result',
  'ui.loading',
  'ui.empty.dash',
];

export function TaskPage() {
  const [tasks, setTasks] = useState<TaskView[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [items, setItems] = useState<ItemView[]>([]);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const { t } = useMessages(TASK_KEYS);

  const load = async () => {
    setBusy(true);
    setErr(null);
    try {
      setTasks(await listTasks(100));
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const openDetail = async (id: string) => {
    setSelected(id);
    setBusy(true);
    try {
      setItems(await taskDetail(id));
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const current = tasks.find((t) => t.id === selected);

  return (
    <>
      <div className="page-head">
        <div>
          <h1 className="page-title">{t('task.page.title')}</h1>
          <p className="page-sub">{t('task.page.subtitle')}</p>
        </div>
        <button className="btn btn-ghost" onClick={load} disabled={busy}>
          {t('task.page.refresh')}
        </button>
      </div>

      {err && <Notice level="err">{err}</Notice>}
      {busy && <Loading />}

      <div className="card">
        <div className="card-head">
          <h2 className="card-title">{t('task.page.list_title')}</h2>
        </div>
        <div className="card-body tight">
          {tasks.length === 0 ? (
            <Empty title={t('task.page.empty_title')}>{t('task.page.empty_desc')}</Empty>
          ) : (
            <div className="table-wrap">
              <table className="table">
                <thead>
                  <tr>
                    <th>{t('task.col.started_at')}</th>
                    <th>{t('task.col.mode')}</th>
                    <th>{t('task.col.status')}</th>
                    <th className="num">总份数</th>
                    <th className="num">成功</th>
                    <th className="num">失败</th>
                    <th className="num">重复</th>
                    <th className="num">待处理</th>
                    <th className="num">取消</th>
                    <th className="num">未执行</th>
                    <th>{t('task.col.conservation')}</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {tasks.map((task) => {
                    const st = STATUS_CFG[task.status] ?? { tone: 'muted', key: task.status };
                    return (
                      <tr key={task.id}>
                        <td className="nowrap">{formatTime(task.started_at)}</td>
                        <td>{t(MODE_KEYS[task.mode] ?? task.mode)}</td>
                        <td>
                          <span className={`tag ${st.tone}`}>{t(st.key)}</span>
                        </td>
                        <td className="num">{task.total}</td>
                        <td className="num">{task.success}</td>
                        <td className="num">{task.failed}</td>
                        <td className="num">{task.duplicate}</td>
                        <td className="num">{task.pending}</td>
                        <td className="num">{task.cancelled}</td>
                        <td className="num">{task.not_executed}</td>
                        <td>
                          <span className={`tag ${task.diff === 0 ? 'ok' : 'err'}`}>
                            {task.diff === 0
                              ? t('task.conservation.ok')
                              : t('task.conservation.err', { count: String(task.diff) })}
                          </span>
                        </td>
                        <td>
                          <button className="btn btn-sm btn-ghost" onClick={() => openDetail(task.id)}>
                            {t('task.page.btn_detail')}
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </div>
      </div>

      {current && (
        <div className="card">
          <div className="card-head">
            <h2 className="card-title">
              {t('task.page.detail_title', { time: formatTime(current.started_at) })}
            </h2>
            <button className="btn btn-sm btn-ghost" onClick={() => setSelected(null)}>
              {t('task.page.collapse')}
            </button>
          </div>
          <div className="card-body">
            <Conservation
              total={current.total}
              diff={current.diff}
              parts={[
                { label: t('import.label.success'), value: current.success },
                { label: t('import.label.failed'), value: current.failed },
                { label: t('import.label.duplicate'), value: current.duplicate },
                { label: t('import.label.pending'), value: current.pending },
                { label: t('import.label.cancelled'), value: current.cancelled },
                { label: t('import.label.not_executed'), value: current.not_executed },
              ]}
            />
            {current.retry_of_task_id && (
              <Notice level="info">
                {t('task.page.retry_notice', {
                  task_id: current.retry_of_task_id.slice(0, 8),
                })}
              </Notice>
            )}
          </div>
          <div className="card-body tight">
            {items.length === 0 ? (
              <Empty title={t('task.page.empty_items')} />
            ) : (
              <div className="table-wrap">
                <table className="table">
                  <thead>
                    <tr>
                      <th style={{ width: 50 }}>#</th>
                      <th>{t('import.result.col_file')}</th>
                      <th style={{ width: 90 }}>{t('import.result.col_size')}</th>
                      <th style={{ width: 90 }}>{t('import.result.col_result')}</th>
                      <th>{t('task.col.failure_code')}</th>
                      <th>{t('task.col.failure_stage')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {items.map((it) => (
                      <tr key={it.item_seq}>
                        <td className="num">{it.item_seq + 1}</td>
                        <td className="cell-clip" title={it.file_path}>
                          {it.file_name}
                        </td>
                        <td className="num nowrap">{formatBytes(it.file_size)}</td>
                        <td>
                          <ResultTag result={it.result} />
                        </td>
                        <td className="mono">{it.failure_code ?? t('ui.empty.dash')}</td>
                        <td className="mono">{it.failure_stage ?? t('ui.empty.dash')}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
        </div>
      )}
    </>
  );
}
