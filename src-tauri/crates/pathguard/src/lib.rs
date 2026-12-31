//! 方寸阁路径治理：五类目录规范化真实路径校验 + 云盘检测 + 安装期校验。
//!
//! # 需求依据
//!
//! | 编号 | 要求 |
//! |---|---|
//! | **2.3 第 11 条** | 五类目录须做规范化真实路径校验（解析符号链接、junction、相对路径、大小写与盘符别名后判定父子重叠）。数据目录不得位于多机同步目录或云盘同步目录，命中时**直接拦截、不提供知情放行**。 |
//! | **AC-71** | 数据目录位于云盘目录被直接拦截且无知情放行；备份/导出/同步目录与数据目录、安装目录相等或互为父子被直接拦截；符号链接/junction 指向云盘或数据目录内部同样命中。 |
//! | **AC-48** | 导出与备份目标、原件下载均受路径拦截；知情放行适用于导出/备份目标与原件下载。 |
//! | **技术选型说明 V1.0 §2.2/2.3/2.4** | 规范化流程、判定规则、安装期校验。 |
//!
//! # 两项例外
//!
//! 1. **默认数据目录为安装目录子目录**（`<安装目录>\data`）——合法。
//! 2. **导出/备份目标与同步/云盘目录重叠**——走「知情导出」二次确认并永久留痕。
//!
//! 其余重叠**直接拦截、不提供知情放行**。
//!
//! # 模块
//!
//! - [`normalize`]：规范化真实路径（符号链接/junction/大小写/盘符别名）
//! - [`cloud`]：云盘同步目录检测（Known Folder + 环境变量 + 用户标记）
//! - [`overlap`]：五类目录与重叠判定
//! - [`rule`]：判定规则与决策

mod cloud;
mod normalize;
mod overlap;
mod rule;

pub use cloud::{detect_cloud_dirs, CloudDirDetector, KnownCloudRoot};
pub use normalize::{normalize_path, NormalizedPath};
pub use overlap::{DirKind, OverlapKind, PathSet};
pub use rule::{Decision, PathGuard, PathViolation};

/// 常用目录默认落点（技术选型说明 V1.0 §2.1）。
pub mod defaults {
    /// 安装目录默认位置（用户级，免管理员）。
    pub const INSTALL_DIR: &str = r"%LOCALAPPDATA%\方寸阁\app";
    /// 数据目录子目录名（恒为安装目录子目录，Q1=C）。
    pub const DATA_SUBDIR: &str = "data";
    /// 附属目录根（与安装目录平级，避免父子重叠，Q7=F2）。
    pub const AUX_ROOT: &str = r"%LOCALAPPDATA%\方寸阁数据";
    /// 指针与配置目录（与安装目录平级，Q8=G2）。
    pub const CONFIG_DIR: &str = r"%LOCALAPPDATA%\方寸阁\config";
}
