/**
 * 方寸阁 API 封装。
 *
 * 需求依据：SRS V0.5.24 FR-005 ~ FR-011；技术选型说明 V1.0 §11（IPC 契约）。
 *
 * 约束：
 * - 文案一律走 `getMessage`（NFR-37，禁止硬编码）
 * - 预览态不落库（AC-32）
 */

import { invoke } from '@tauri-apps/api/core';
import type {
  AppInfo,
  BatchResult,
  CmdError,
  ConfirmResult,
  ImportMode,
  ItemView,
  MessageView,
  PreviewView,
  SearchResult,
  StructuredResume,
  TaskView,
} from '../types';

/** 判断是否为命令错误。 */
export function isCmdError(e: unknown): e is CmdError {
  return typeof e === 'object' && e !== null && 'message_key' in e;
}

/** 把异常规范化为 CmdError。 */
export function toCmdError(e: unknown): CmdError {
  if (isCmdError(e)) return e;
  return {
    code: 'unknown',
    message_key: 'validation.internal_error',
    detail: e instanceof Error ? e.message : String(e),
  };
}

// ---------------------------------------------------------------------------
// 预览（手动上传单份，AC-32）
// ---------------------------------------------------------------------------

/**
 * 解析单份简历进入预览态。
 *
 * **不落库**：预览数据仅存在于当前会话内存，关闭即丢弃。
 */
export async function previewResume(filePath: string): Promise<PreviewView> {
  return invoke<PreviewView>('import_preview', { filePath });
}

/** 校正预览内容（FR-009④；预览校正不记时间线）。 */
export async function correctPreview(
  sessionId: string,
  structured: StructuredResume,
): Promise<PreviewView> {
  return invoke<PreviewView>('import_preview_correct', { sessionId, structured });
}

/** 确认入库（AC-32：点击后才写入人才库）。 */
export async function confirmPreview(sessionId: string): Promise<ConfirmResult> {
  return invoke<ConfirmResult>('import_confirm', { sessionId });
}

/** 丢弃预览（关闭即丢弃，不留任何数据）。 */
export async function discardPreview(sessionId: string): Promise<boolean> {
  return invoke<boolean>('import_discard', { sessionId });
}

// ---------------------------------------------------------------------------
// 批量导入
// ---------------------------------------------------------------------------

/** 批量导入（多选/拖拽/文件夹，直接入库）。 */
export async function importBatch(
  filePaths: string[],
  mode: Exclude<ImportMode, 'single_upload'>,
): Promise<BatchResult> {
  return invoke<BatchResult>('import_batch', {
    request: { filePaths, mode },
  });
}

/**
 * 失败重试。
 *
 * 生成新任务并关联原任务，**原任务计数不变**（NFR-04）。
 * 源文件已移动/删除时明确提示，不静默失败（FR-005⑤）。
 */
export async function retryFailed(
  originalTaskId: string,
  filePaths: string[],
): Promise<BatchResult> {
  return invoke<BatchResult>('import_retry', { originalTaskId, filePaths });
}

/** 文件夹递归收集（FR-005⑧：递归含子文件夹，不静默跳过）。 */
export async function collectFolder(root: string): Promise<string[]> {
  return invoke<string[]>('import_collect_folder', { root });
}

// ---------------------------------------------------------------------------
// 任务历史
// ---------------------------------------------------------------------------

/** 任务列表（FR-005⑥ 可回看）。 */
export async function listTasks(limit = 50): Promise<TaskView[]> {
  return invoke<TaskView[]>('task_list', { limit });
}

/** 任务明细（逐文件清单）。 */
export async function taskDetail(taskId: string): Promise<ItemView[]> {
  return invoke<ItemView[]>('task_detail', { taskId });
}

// ---------------------------------------------------------------------------
// 检索
// ---------------------------------------------------------------------------

/** 全文检索（FR-002、AC-34）。 */
export async function searchResume(keyword: string): Promise<SearchResult> {
  return invoke<SearchResult>('search_resume', { keyword });
}

// ---------------------------------------------------------------------------
// 文案（NFR-37 唯一来源）
// ---------------------------------------------------------------------------

/** 文案缓存。 */
const messageCache = new Map<string, MessageView>();

/**
 * 取文案。
 *
 * **前端禁止硬编码面向用户的文案**（NFR-37）。
 */
export async function getMessage(
  key: string,
  variables?: Record<string, string>,
): Promise<MessageView> {
  const cacheKey = variables ? `${key}:${JSON.stringify(variables)}` : key;
  const cached = messageCache.get(cacheKey);
  if (cached) return cached;

  const msg = await invoke<MessageView>('message_get', { key, variables });
  messageCache.set(cacheKey, msg);
  return msg;
}

/** 全部文案键（预加载用）。 */
export async function getMessageKeys(): Promise<string[]> {
  return invoke<string[]>('message_keys');
}

// ---------------------------------------------------------------------------
// 环境
// ---------------------------------------------------------------------------

/** 应用信息。 */
export async function getAppInfo(): Promise<AppInfo> {
  return invoke<AppInfo>('app_info');
}
