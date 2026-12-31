/**
 * 文案 Hook（React）。
 *
 * 需求依据：SRS V0.5.24 NFR-37（文案集中管理，禁止硬编码）。
 *
 * 用法：
 * ```tsx
 * const t = useMessages(['import.page.title', 'import.label.success']);
 * return <h1>{t('import.page.title')}</h1>;
 * ```
 *
 * 约束：前端**不得**硬编码面向用户的中文文案，一律通过本 Hook 取键。
 */

import { useCallback, useEffect, useRef, useState } from 'react';
import { getMessage } from '../api';
import type { MessageView } from '../types';

/** 文案取值函数。 */
export type TFunc = (key: string, vars?: Record<string, string>) => string;

/** 文案 Hook 返回值。 */
export interface UseMessages {
  /** 取文案（未加载时返回空串）。 */
  t: TFunc;
  /** 取完整文案视图（含按钮、两段结构）。 */
  view: (key: string) => MessageView | undefined;
  /** 是否加载完成。 */
  ready: boolean;
}

/**
 * 预加载并提供文案取值。
 *
 * @param keys 需要用到的文案键（组件内全部面向用户的键）
 */
export function useMessages(keys: string[]): UseMessages {
  const [map, setMap] = useState<Record<string, MessageView>>({});
  const [ready, setReady] = useState(false);
  const keysRef = useRef(keys.join('|'));

  useEffect(() => {
    let alive = true;
    const uniq = Array.from(new Set(keys));

    Promise.all(
      uniq.map(async (k) => {
        try {
          return [k, await getMessage(k)] as const;
        } catch {
          return null;
        }
      }),
    ).then((list) => {
      if (!alive) return;
      const next: Record<string, MessageView> = {};
      for (const item of list) {
        if (item) next[item[0]] = item[1];
      }
      setMap(next);
      setReady(true);
    });

    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [keysRef.current]);

  const t = useCallback<TFunc>(
    (key, vars) => {
      const m = map[key];
      if (!m) return '';
      if (!vars) return m.text;
      // 简单变量替换（文案正文中的 {var}）
      let out = m.text;
      for (const [k, v] of Object.entries(vars)) {
        out = out.split(`{${k}}`).join(v);
      }
      return out;
    },
    [map],
  );

  const view = useCallback((key: string) => map[key], [map]);

  return { t, view, ready };
}
