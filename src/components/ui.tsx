/**
 * 通用组件：提示条、统计卡、空状态、加载。
 */

import React from 'react';

/** 提示级别。 */
export type NoticeLevel = 'info' | 'warn' | 'err' | 'ok';

const NOTICE_ICON: Record<NoticeLevel, string> = {
  info: 'i',
  warn: '!',
  err: '×',
  ok: '✓',
};

/** 提示条。 */
export function Notice({
  level,
  title,
  children,
}: {
  level: NoticeLevel;
  title?: string;
  children?: React.ReactNode;
}) {
  return (
    <div className={`notice ${level}`}>
      <span className="notice-icon">{NOTICE_ICON[level]}</span>
      <div className="notice-body">
        {title && <div className="notice-title">{title}</div>}
        {children}
      </div>
    </div>
  );
}

/** 统计卡片。 */
export function Stat({
  value,
  label,
  tone,
}: {
  value: number | string;
  label: string;
  tone?: NoticeLevel;
}) {
  return (
    <div className={`stat ${tone ?? ''}`}>
      <div className="stat-value">{value}</div>
      <div className="stat-label">{label}</div>
    </div>
  );
}

/** 空状态。 */
export function Empty({ title, children }: { title: string; children?: React.ReactNode }) {
  return (
    <div className="empty">
      <div className="empty-title">{title}</div>
      {children}
    </div>
  );
}

/** 加载中。 */
export function Loading({ text = '处理中…' }: { text?: string }) {
  return (
    <span className="loading">
      <span className="spinner" />
      {text}
    </span>
  );
}

/** 守恒等式展示（AC-68）。 */
export function Conservation({
  total,
  parts,
  diff,
}: {
  total: number;
  parts: Array<{ label: string; value: number }>;
  diff: number;
}) {
  const ok = diff === 0;
  const expr = parts.map((p) => `${p.label} ${p.value}`).join(' + ');
  return (
    <div className={`conservation ${ok ? 'ok' : 'err'}`}>
      <span>{ok ? '✓' : '×'}</span>
      <span>
        总份数 {total} = {expr}
        {ok ? '（差额 0）' : `（差额 ${diff}，违反 AC-68）`}
      </span>
    </div>
  );
}

/** 字节格式化。 */
export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(2)} MB`;
}

/** 时间戳格式化（本机时区）。 */
export function formatTime(ms: number): string {
  const d = new Date(ms);
  const pad = (v: number) => String(v).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(
    d.getHours(),
  )}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

/** 结果标签。 */
export function ResultTag({ result }: { result: string }) {
  const map: Record<string, { tone: string; label: string }> = {
    success: { tone: 'ok', label: '成功' },
    failed: { tone: 'err', label: '失败' },
    duplicate: { tone: 'warn', label: '重复' },
    pending: { tone: 'info', label: '待处理' },
    cancelled: { tone: 'muted', label: '取消' },
    not_executed: { tone: 'muted', label: '未执行' },
  };
  const m = map[result] ?? { tone: 'muted', label: result };
  return <span className={`tag ${m.tone}`}>{m.label}</span>;
}
