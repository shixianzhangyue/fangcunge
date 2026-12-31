//! 方寸阁导入引擎。
//!
//! 需求依据：SRS V0.5.24 FR-005 ~ FR-011（P0，7 项）、
//! AC-01/02/03/26/32/33/68/53。
//!
//! ## 核心职责
//!
//! | 职责 | 依据 |
//! |---|---|
//! | 任务/条目状态机 | FR-005⑥ |
//! | 六类计数守恒 | AC-68 |
//! | 条目级幂等键（中断恢复不重复处理） | FR-005⑤ |
//! | 文件级判重 + 批次内判重 | FR-025、FR-005⑧ |
//! | 队列暂停/继续/取消 | FR-005⑤⑧ |
//! | 手动单份确认入库（预览态不落库） | AC-32 |
//! | 失败不落库、不生成草稿 | FR-010、AC-32 |
//! | 原件只读留存 | AC-26 |
//!
//! ## 硬约束
//!
//! - **严禁自动合并**（项目红线、AC-36）：疑似重复只进 E28 待人工裁决
//! - **空值不参与判重**（4.3 第 1 条）
//! - 解析失败**不落库、不保留解析结果、不生成草稿**（FR-010）

#![forbid(unsafe_code)]

pub mod error;
pub mod flow;
pub mod parse;
pub mod preview;
pub mod search;
pub mod store;
pub mod task;

pub use error::{ImportError, Result};
pub use flow::{ImportProgress, Importer, ItemOutcome};
pub use parse::{parse_file, ParseOutcome};
pub use preview::{PreviewSession, PreviewStore};
pub use search::{search, SearchHit, SearchResult};
pub use store::{ImportStore, OriginalStore};
pub use task::{ImportItem, ImportMode, ImportTask, ItemResult, TaskCounts, TaskStatus};
