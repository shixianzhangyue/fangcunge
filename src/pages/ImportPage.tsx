/**
 * 简历导入页。
 *
 * 需求依据：SRS V0.5.24 FR-005 ~ FR-011、AC-01/32/33/68。
 *
 * 关键口径：
 * - **确认路径按入口动作判定，不按文件数量判定**（FR-005⑦）
 * - 仅「手动上传单份」进入人工确认；拖拽/文件夹/批量即使只有 1 份也自动入库
 * - 界面须在执行前明示该差异
 */

import { useEffect, useRef, useState } from 'react';
import {
  collectFolder,
  confirmPreview,
  correctPreview,
  discardPreview,
  getMessage,
  importBatch,
  previewResume,
  toCmdError,
} from '../api';
import type { BatchResult, ImportMode, MessageView, PreviewView, StructuredResume } from '../types';
import { PreviewPanel } from '../components/PreviewPanel';
import { Conservation, Empty, Loading, Notice, ResultTag, Stat, formatBytes } from '../components/ui';
import { useMessages } from '../api/useMessages';

/** 导入方式配置（显示文案取自 msgcatalog）。 */
const MODES: Array<{
  mode: ImportMode;
  titleKey: string;
  descKey: string;
  confirm: boolean;
}> = [
  {
    mode: 'single_upload',
    titleKey: 'import.mode.single_upload_title',
    descKey: 'import.mode.single_upload_desc',
    confirm: true,
  },
  {
    mode: 'multi_select',
    titleKey: 'import.mode.multi_select_title',
    descKey: 'import.mode.multi_select_desc',
    confirm: false,
  },
  {
    mode: 'drag_drop',
    titleKey: 'import.mode.drag_drop_title',
    descKey: 'import.mode.drag_drop_desc',
    confirm: false,
  },
  {
    mode: 'folder',
    titleKey: 'import.mode.folder_title',
    descKey: 'import.mode.folder_desc',
    confirm: false,
  },
];

/** 导入页用到的全部文案键（NFR-37：禁止硬编码）。 */
const IMPORT_KEYS = [
  'import.page.title',
  'import.page.subtitle',
  'import.page.select_mode_title',
  'import.page.reselect',
  'import.page.select_single',
  'import.page.select_multi',
  'import.page.select_folder',
  'import.page.pending_files',
  'import.page.start_import',
  'import.page.importing',
  'import.page.continue_import',
  'import.page.preview_discarded',
  'import.page.preview_confirmed',
  'import.page.more_than_200',
  'import.mode.confirm_path_note',
  'import.mode.single_upload_title',
  'import.mode.multi_select_title',
  'import.mode.drag_drop_title',
  'import.mode.folder_title',
  'import.mode.single_upload_desc',
  'import.mode.multi_select_desc',
  'import.mode.drag_drop_desc',
  'import.mode.folder_desc',
  'import.mode.tag_confirm',
  'import.mode.tag_direct',
  'import.mode.need_confirm_notice',
  'import.mode.direct_notice',
  'import.label.total',
  'import.label.success',
  'import.label.failed',
  'import.label.duplicate',
  'import.label.pending',
  'import.label.cancelled',
  'import.label.not_executed',
  'import.result.title',
  'import.result.items_title',
  'import.result.col_file',
  'import.result.col_size',
  'import.result.col_result',
  'import.result.col_reason',
];

export function ImportPage() {
  const [mode, setMode] = useState<ImportMode | null>(null);
  const [files, setFiles] = useState<string[]>([]);
  const [preview, setPreview] = useState<PreviewView | null>(null);
  const [result, setResult] = useState<BatchResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<MessageView | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const { t } = useMessages(IMPORT_KEYS);
  const fileInput = useRef<HTMLInputElement>(null);
  const folderInput = useRef<HTMLInputElement>(null);

  /** 展示错误（文案取自 NFR-37）。 */
  const showError = async (e: unknown) => {
    const ce = toCmdError(e);
    try {
      const msg = await getMessage(ce.message_key);
      setError(msg);
    } catch {
      setError({
        key: ce.message_key,
        text: ce.detail ?? '处理失败',
        buttons: [],
        level: 'error',
        what_happened: null,
        what_to_do: null,
      });
    }
  };

  /** 选择方式。 */
  const pickMode = (m: ImportMode) => {
    setMode(m);
    setFiles([]);
    setResult(null);
    setPreview(null);
    setError(null);
    setDone(null);
  };

  /** 处理文件选择。 */
  const onFiles = async (list: FileList | null) => {
    if (!list || list.length === 0) return;
    setError(null);
    setBusy(true);
    try {
      if (mode === 'single_upload') {
        // 只取第一份
        const f = list[0];
        const path = (f as File & { path?: string }).path ?? f.name;
        const pv = await previewResume(path);
        setPreview(pv);
        setFiles([path]);
      } else {
        const paths = Array.from(list).map((f) => (f as File & { path?: string }).path ?? f.name);
        setFiles(paths);
      }
    } catch (e) {
      await showError(e);
    } finally {
      setBusy(false);
    }
  };

  /** 文件夹导入。 */
  const onFolder = async () => {
    if (!folderInput.current) return;
    folderInput.current.click();
  };

  const onFolderFiles = async (list: FileList | null) => {
    if (!list || list.length === 0) return;
    setError(null);
    setBusy(true);
    try {
      // 浏览器选择文件夹时无法直接拿路径，走 Rust 侧递归
      const first = list[0] as File & { path?: string };
      const root = first.path ? first.path.replace(/[/\\][^/\\]*$/, '') : null;
      if (root) {
        const paths = await collectFolder(root);
        setFiles(paths);
      } else {
        setFiles(Array.from(list).map((f) => (f as File & { path?: string }).path ?? f.name));
      }
    } catch (e) {
      await showError(e);
    } finally {
      setBusy(false);
    }
  };

  /** 执行批量导入。 */
  const runBatch = async () => {
    if (!mode || mode === 'single_upload' || files.length === 0) return;
    setBusy(true);
    setError(null);
    setDone(null);
    try {
      const r = await importBatch(files, mode);
      setResult(r);
    } catch (e) {
      await showError(e);
    } finally {
      setBusy(false);
    }
  };

  /** 校正预览。 */
  const onCorrect = async (s: StructuredResume) => {
    if (!preview) return;
    try {
      const next = await correctPreview(preview.session_id, s);
      setPreview(next);
    } catch (e) {
      await showError(e);
    }
  };

  /** 确认入库。 */
  const onConfirm = async () => {
    if (!preview) return;
    setBusy(true);
    setError(null);
    try {
      const r = await confirmPreview(preview.session_id);
      setPreview(null);
      setDone(t('import.page.preview_confirmed'));
      void r;
      setFiles([]);
    } catch (e) {
      await showError(e);
    } finally {
      setBusy(false);
    }
  };

  /** 丢弃预览。 */
  const onDiscard = async () => {
    if (!preview) return;
    try {
      await discardPreview(preview.session_id);
      setPreview(null);
      setFiles([]);
      setDone(t('import.page.preview_discarded'));
    } catch (e) {
      await showError(e);
    }
  };

  /** 重置。 */
  const reset = () => {
    setMode(null);
    setFiles([]);
    setPreview(null);
    setResult(null);
    setError(null);
    setDone(null);
  };

  useEffect(() => {
    // 组件卸载时丢弃残留预览会话（AC-32：关闭即丢弃）
    return () => {
      if (preview) {
        void discardPreview(preview.session_id).catch(() => undefined);
      }
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <>
      <div className="page-head">
        <div>
          <h1 className="page-title">{t('import.page.title')}</h1>
          <p className="page-sub">{t('import.page.subtitle')}</p>
        </div>
        {mode && (
          <button className="btn btn-ghost" onClick={reset} disabled={busy}>
            {t('import.page.reselect')}
          </button>
        )}
      </div>

      {error && (
        <Notice level="err" title={error.what_happened ?? '处理失败'}>
          {error.what_to_do ?? error.text}
        </Notice>
      )}
      {done && <Notice level="ok">{done}</Notice>}

      {/* 方式选择 */}
      {!mode && (
        <div className="card">
          <div className="card-head">
            <h2 className="card-title">{t('import.page.select_mode_title')}</h2>
          </div>
          <div className="card-body">
            <Notice level="info">{t('import.mode.confirm_path_note')}</Notice>
            <div className="mode-grid">
              {MODES.map((m) => (
                <button key={m.mode} className="mode-card" onClick={() => pickMode(m.mode)}>
                  <span className="mode-card-title">{t(m.titleKey)}</span>
                  <span className="mode-card-desc">{t(m.descKey)}</span>
                  <span className={`mode-card-tag ${m.confirm ? 'confirm' : ''}`}>
                    {t(m.confirm ? 'import.mode.tag_confirm' : 'import.mode.tag_direct')}
                  </span>
                </button>
              ))}
            </div>
          </div>
        </div>
      )}

      {/* 已选方式：文件选择 */}
      {mode && !preview && !result && (
        <div className="card">
          <div className="card-head">
            <h2 className="card-title">
              {t(MODES.find((m) => m.mode === mode)?.titleKey ?? '')}
            </h2>
            {busy && <Loading />}
          </div>
          <div className="card-body">
            {mode === 'single_upload' ? (
              <Notice level="warn">{t('import.mode.need_confirm_notice')}</Notice>
            ) : (
              <Notice level="info">{t('import.mode.direct_notice')}</Notice>
            )}

            <div className="btn-row mt-12">
              {mode !== 'folder' ? (
                <>
                  <button
                    className="btn btn-primary"
                    onClick={() => fileInput.current?.click()}
                    disabled={busy}
                  >
                    {t(mode === 'single_upload' ? 'import.page.select_single' : 'import.page.select_multi')}
                  </button>
                  <input
                    ref={fileInput}
                    type="file"
                    multiple={mode !== 'single_upload'}
                    accept=".pdf,.doc,.docx,.ppt,.pptx,.png,.jpg,.jpeg,.html,.htm"
                    style={{ display: 'none' }}
                    onChange={(e) => onFiles(e.target.files)}
                  />
                </>
              ) : (
                <>
                  <button className="btn btn-primary" onClick={onFolder} disabled={busy}>
                    {t('import.page.select_folder')}
                  </button>
                  <input
                    ref={folderInput}
                    type="file"
                    // @ts-expect-error webkitdirectory 为非标准属性但 Chromium 支持
                    webkitdirectory=""
                    multiple
                    style={{ display: 'none' }}
                    onChange={(e) => onFolderFiles(e.target.files)}
                  />
                </>
              )}
            </div>

            {files.length > 0 && (
              <>
                <div className="mt-16">
                  <div className="flex-between">
                    <strong style={{ fontSize: 13 }}>
                      {t('import.page.pending_files', { count: String(files.length) })}
                    </strong>
                    {mode !== 'single_upload' && (
                      <button className="btn btn-primary" onClick={runBatch} disabled={busy}>
                        {busy
                          ? t('import.page.importing')
                          : t('import.page.start_import', { count: String(files.length) })}
                      </button>
                    )}
                  </div>
                  <div className="table-wrap mt-8">
                    <table className="table">
                      <thead>
                        <tr>
                          <th style={{ width: 50 }}>#</th>
                          <th>文件</th>
                        </tr>
                      </thead>
                      <tbody>
                        {files.slice(0, 200).map((f, i) => (
                          <tr key={i}>
                            <td className="num">{i + 1}</td>
                            <td className="cell-clip mono">{f}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                  {files.length > 200 && (
                    <div className="muted mt-8" style={{ fontSize: 12 }}>
                      {t('import.page.more_than_200', { count: String(files.length) })}
                    </div>
                  )}
                </div>
              </>
            )}
          </div>
        </div>
      )}

      {/* 预览校正 */}
      {preview && (
        <PreviewPanel
          preview={preview}
          busy={busy}
          onCorrect={onCorrect}
          onConfirm={onConfirm}
          onDiscard={onDiscard}
        />
      )}

      {/* 导入结果 */}
      {result && (
        <>
          <div className="card">
            <div className="card-head">
              <h2 className="card-title">{t('import.result.title')}</h2>
              <button className="btn btn-sm btn-ghost" onClick={reset}>
                {t('import.page.continue_import')}
              </button>
            </div>
            <div className="card-body">
              <div className="stat-row">
                <Stat value={result.total} label={t('import.label.total')} tone="info" />
                <Stat value={result.success} label={t('import.label.success')} tone="ok" />
                <Stat
                  value={result.failed}
                  label={t('import.label.failed')}
                  tone={result.failed > 0 ? 'err' : undefined}
                />
                <Stat
                  value={result.duplicate}
                  label={t('import.label.duplicate')}
                  tone={result.duplicate > 0 ? 'warn' : undefined}
                />
                <Stat value={result.pending} label={t('import.label.pending')} />
                <Stat value={result.cancelled} label={t('import.label.cancelled')} />
                <Stat value={result.not_executed} label={t('import.label.not_executed')} />
              </div>

              <Conservation
                total={result.total}
                diff={result.diff}
                parts={[
                  { label: t('import.label.success'), value: result.success },
                  { label: t('import.label.failed'), value: result.failed },
                  { label: t('import.label.duplicate'), value: result.duplicate },
                  { label: t('import.label.pending'), value: result.pending },
                  { label: t('import.label.cancelled'), value: result.cancelled },
                  { label: t('import.label.not_executed'), value: result.not_executed },
                ]}
              />
            </div>
          </div>

          <div className="card">
            <div className="card-head">
              <h2 className="card-title">{t('import.result.items_title')}</h2>
            </div>
            <div className="card-body tight">
              {result.items.length === 0 ? (
                <Empty title={t('import.result.items_title')} />
              ) : (
                <div className="table-wrap">
                  <table className="table">
                    <thead>
                      <tr>
                        <th style={{ width: 50 }}>#</th>
                        <th>{t('import.result.col_file')}</th>
                        <th style={{ width: 90 }}>{t('import.result.col_size')}</th>
                        <th style={{ width: 90 }}>{t('import.result.col_result')}</th>
                        <th>{t('import.result.col_reason')}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {result.items.map((it) => (
                        <tr key={it.item_seq}>
                          <td className="num">{it.item_seq + 1}</td>
                          <td className="cell-clip" title={it.file_path}>
                            {it.file_name}
                          </td>
                          <td className="num nowrap">{formatBytes(it.file_size)}</td>
                          <td>
                            <ResultTag result={it.result} />
                          </td>
                          <td>
                            {it.failure_message_key ? (
                              <FailureReason messageKey={it.failure_message_key} />
                            ) : (
                              <span className="muted">—</span>
                            )}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          </div>
        </>
      )}
    </>
  );
}

/** 失败原因（文案取自 NFR-37，禁止硬编码）。 */
function FailureReason({ messageKey }: { messageKey: string }) {
  const [msg, setMsg] = useState<MessageView | null>(null);

  useEffect(() => {
    let alive = true;
    getMessage(messageKey)
      .then((m) => alive && setMsg(m))
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, [messageKey]);

  if (!msg) return <span className="muted">加载中…</span>;
  return (
    <span title={msg.text}>
      {msg.what_happened ?? msg.text}
    </span>
  );
}
