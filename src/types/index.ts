/**
 * 方寸阁前端类型定义。
 *
 * 与 src-tauri/crates/commands/src/lib.rs 的视图结构一一对应。
 * 需求依据：SRS V0.5.24 FR-005 ~ FR-011。
 */

/** 解析判定（FR-007③）。 */
export interface Verdict {
  status: 'ok' | 'incomplete' | 'failed';
  reasons: string[];
  /** 手机号与邮箱均缺失（去重能力受限）。 */
  dedup_limited: boolean;
  /** 是否进入待补全清单。 */
  needs_supplement: boolean;
}

/** 基本信息。 */
export interface BasicInfo {
  name: string | null;
  gender: 'male' | 'female' | 'unknown';
  birth_date: string | null;
  age: number | null;
  phone: string | null;
  email: string | null;
  city: string | null;
  years_of_experience: number | null;
}

/** 求职意向。 */
export interface JobIntent {
  expect_position: string | null;
  expect_city: string | null;
  expect_salary_min: number | null;
  expect_salary_max: number | null;
  expect_salary_negotiable: boolean;
  available_date: string | null;
  work_type: string | null;
}

/** 教育经历。 */
export interface Education {
  school: string | null;
  degree: string;
  major: string | null;
  start_date: string | null;
  end_date: string | null;
  is_full_time: boolean | null;
  description: string | null;
}

/** 工作经历。 */
export interface Work {
  company: string | null;
  position: string | null;
  department: string | null;
  start_date: string | null;
  end_date: string | null;
  description: string | null;
}

/** 项目经历。 */
export interface Project {
  name: string | null;
  role: string | null;
  start_date: string | null;
  end_date: string | null;
  description: string | null;
}

/** 技能。 */
export interface Skill {
  name: string;
  level: string | null;
}

/** 语言能力。 */
export interface Language {
  name: string;
  level: string | null;
}

/** 结构化简历（E05）。 */
export interface StructuredResume {
  basic_info: BasicInfo;
  job_intent: JobIntent;
  educations: Education[];
  works: Work[];
  projects: Project[];
  skills: Skill[];
  languages: Language[];
  summary: string | null;
}

/** 预览会话视图（AC-32：仅内存，不落库）。 */
export interface PreviewView {
  session_id: string;
  file_name: string;
  file_size: number;
  format: string;
  format_display: string;
  raw_text: string;
  structured: StructuredResume;
  verdict: Verdict;
  /** OCR 低置信度字段（FR-008① 高亮提示核对）。 */
  low_confidence_fields: string[];
  used_ocr: boolean;
  source_available: boolean;
}

/** 确认入库结果。 */
export interface ConfirmResult {
  talent_id: string | null;
  version_id: string | null;
}

/** 导入方式（FR-005）。 */
export type ImportMode = 'single_upload' | 'multi_select' | 'drag_drop' | 'folder';

/** 条目结果。 */
export interface ItemView {
  item_seq: number;
  file_name: string;
  file_path: string;
  file_size: number;
  result: 'success' | 'failed' | 'duplicate' | 'pending' | 'cancelled' | 'not_executed';
  failure_code: string | null;
  failure_stage: string | null;
  /** NFR-37 文案键（前端禁止硬编码文案）。 */
  failure_message_key: string | null;
  talent_id: string | null;
  version_id: string | null;
}

/** 批量导入结果（AC-68 守恒）。 */
export interface BatchResult {
  task_id: string;
  total: number;
  success: number;
  failed: number;
  duplicate: number;
  pending: number;
  cancelled: number;
  not_executed: number;
  /** 守恒差额（必须为 0）。 */
  diff: number;
  items: ItemView[];
}

/** 任务视图。 */
export interface TaskView {
  id: string;
  mode: string;
  started_at: number;
  ended_at: number | null;
  status: string;
  total: number;
  success: number;
  failed: number;
  duplicate: number;
  pending: number;
  cancelled: number;
  not_executed: number;
  diff: number;
  retry_of_task_id: string | null;
}

/** 检索命中（FR-002）。 */
export interface SearchHit {
  group: 'talent' | 'content';
  talent_id: string;
  version_id: string;
  version_no: number;
  is_current: boolean;
  relevance: 'exact_contact' | 'exact_name' | 'contains_name' | 'contains_org' | 'content_hit';
  snippet: string;
  updated_at: number;
}

/** 检索结果。 */
export interface SearchResult {
  hits: SearchHit[];
  total: number;
  truncated: boolean;
  /** 达到 200 条上限时的提示文案键。 */
  hint_key: string | null;
}

/** 文案视图（NFR-37）。 */
export interface MessageView {
  key: string;
  text: string;
  buttons: string[];
  level: string;
  what_happened: string | null;
  what_to_do: string | null;
}

/** 应用信息。 */
export interface AppInfo {
  version: string;
  schema_version: number;
  min_client_version: string;
  originals_root: string;
  message_count: number;
}

/** 命令错误。 */
export interface CmdError {
  code: string;
  message_key: string;
  detail: string | null;
}
