/**
 * 方寸阁应用外壳。
 *
 * 需求依据：SRS V0.5.24 FR-001①（左侧导航）、AC-61。
 *
 * 约束：
 * - 左侧纵向导航（FR-001① 明确要求，与飞书顶部横向导航不同）
 * - 未实现的 P1 功能不展示入口（FR-001③、AC-70）
 */

import { useEffect, useState } from 'react';
import { getAppInfo } from '../api';
import type { AppInfo } from '../types';
import { ImportPage } from '../pages/ImportPage';
import { TaskPage } from '../pages/TaskPage';
import { SearchPage } from '../pages/SearchPage';

type Tab = 'import' | 'tasks' | 'search';

/** 导航项（仅 P0 已实现功能）。 */
const NAV: Array<{ key: Tab; label: string; icon: string }> = [
  { key: 'import', label: '简历导入', icon: '↥' },
  { key: 'tasks', label: '导入历史', icon: '☰' },
  { key: 'search', label: '简历检索', icon: '⌕' },
];

export function App() {
  const [tab, setTab] = useState<Tab>('import');
  const [info, setInfo] = useState<AppInfo | null>(null);

  useEffect(() => {
    getAppInfo()
      .then(setInfo)
      .catch(() => undefined);
  }, []);

  return (
    <div className="app">
      <header className="app-header">
        <div className="app-brand">
          <span className="app-brand-mark">方</span>
          方寸阁
        </div>
        <div className="app-header-spacer" />
        {info && (
          <span className="app-version">
            v{info.version} · 数据模式 v{info.schema_version}
          </span>
        )}
      </header>

      <div className="app-body">
        <nav className="app-nav">
          {NAV.map((n) => (
            <button
              key={n.key}
              className={`nav-item ${tab === n.key ? 'active' : ''}`}
              onClick={() => setTab(n.key)}
            >
              <span className="nav-item-icon">{n.icon}</span>
              {n.label}
            </button>
          ))}
        </nav>

        <main className="app-main">
          {tab === 'import' && <ImportPage />}
          {tab === 'tasks' && <TaskPage />}
          {tab === 'search' && <SearchPage />}
        </main>
      </div>
    </div>
  );
}
