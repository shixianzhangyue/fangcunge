//! 路径治理判定规则。
//!
//! # 需求依据
//!
//! **2.3 第 11 条**判定规则：
//!
//! | 场景 | 处置 |
//! |---|---|
//! | 数据目录（含默认 `<安装目录>\data`，即安装目录本身）位于同步/云盘目录 | **直接拦截，无知情放行** |
//! | 五类目录两两相等或互为父子 | **直接拦截，无知情放行**（唯一例外：默认数据目录为安装目录子目录） |
//! | 导出/备份目标与同步/云盘目录重叠 | **知情导出**二次确认 + 永久留痕 |
//! | 系统无法识别且用户未标记的目录 | 视为本地目录 |
//!
//! **AC-71**：数据目录位于云盘目录被直接拦截且无知情放行；备份/导出/同步目录
//! 与数据目录、安装目录相等或互为父子被直接拦截；符号链接/junction 指向云盘
//! 或数据目录内部同样命中。
//!
//! **AC-48**：导出与备份目标、原件下载均受路径拦截（知情放行适用于导出/备份目标
//! 与原件下载）；P0/P1 拆分判定：导出/原件下载为 P0、备份目标为 P1。

use std::path::Path;

use crate::cloud::{CloudDirDetector, CloudSource};
use crate::normalize::{normalize_path, NormalizedPath};
use crate::overlap::{DirKind, OverlapKind, PathSet};

/// 路径治理决策。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// 允许。
    Allow,
    /// 拦截，无知情放行（数据目录命中云盘、五类目录非法重叠）。
    Block {
        /// 违规原因。
        reason: PathViolation,
    },
    /// 拦截，但可通过「知情导出」放行（导出/备份目标命中同步或云盘目录）。
    ///
    /// 依据：AC-48「勾选'我已知晓该文件可能离开本机'并二次确认后放行，
    /// 且导出记录与时间线永久留痕并标注'知情导出'」。
    InformedExportRequired {
        /// 违规原因。
        reason: PathViolation,
        /// 命中位置。
        hit: String,
    },
}

impl Decision {
    /// 是否允许直接放行。
    #[must_use]
    pub const fn is_allow(&self) -> bool {
        matches!(self, Self::Allow)
    }

    /// 是否为无知情放行的硬拦截。
    #[must_use]
    pub const fn is_hard_block(&self) -> bool {
        matches!(self, Self::Block { .. })
    }

    /// 是否可通过知情导出放行。
    #[must_use]
    pub const fn allows_informed_export(&self) -> bool {
        matches!(self, Self::InformedExportRequired { .. })
    }

    /// 违规原因。
    #[must_use]
    pub const fn violation(&self) -> Option<&PathViolation> {
        match self {
            Self::Allow => None,
            Self::Block { reason } | Self::InformedExportRequired { reason, .. } => Some(reason),
        }
    }
}

/// 路径违规原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathViolation {
    /// 数据目录位于云盘/同步目录（**无知情放行**）。
    DataDirInCloud {
        /// 云盘目录。
        cloud_dir: String,
        /// 识别来源。
        source: CloudSource,
    },
    /// 安装目录位于云盘/同步目录（**无知情放行**）。
    ///
    /// 依据：2.3 第 11 条「数据目录（含默认 `<安装目录>\data`，即安装目录本身）
    /// 不得位于多机同步目录或系统检测到/用户标记的云盘同步目录」。
    InstallDirInCloud {
        /// 云盘目录。
        cloud_dir: String,
        /// 识别来源。
        source: CloudSource,
    },
    /// 五类目录非法重叠（相等或互为父子，例外①除外）。
    IllegalOverlap {
        /// 目录类型 A。
        a: DirKind,
        /// 目录类型 B。
        b: DirKind,
        /// 重叠类型。
        kind: OverlapKind,
        /// 路径 A。
        path_a: String,
        /// 路径 B。
        path_b: String,
    },
    /// 导出/备份目标位于多机同步目录（可知情导出）。
    TargetInSyncDir {
        /// 同步目录。
        sync_dir: String,
        /// 目标类型。
        target_kind: DirKind,
    },
    /// 导出/备份目标位于云盘目录（可知情导出）。
    TargetInCloudDir {
        /// 云盘目录。
        cloud_dir: String,
        /// 识别来源。
        source: CloudSource,
        /// 目标类型。
        target_kind: DirKind,
    },
    /// 路径无法解析真实位置（无法确认是否含链接或权限不足）。
    CannotResolve {
        /// 原始路径。
        path: String,
    },
}

impl PathViolation {
    /// 是否允许知情导出放行。
    #[must_use]
    pub const fn allows_informed_export(&self) -> bool {
        matches!(
            self,
            Self::TargetInSyncDir { .. } | Self::TargetInCloudDir { .. }
        )
    }

    /// 面向用户的处置建议（对应 NFR-37 文案表键）。
    #[must_use]
    pub const fn message_key(&self) -> &'static str {
        match self {
            Self::DataDirInCloud { .. } => "path.data_dir.cloud_blocked",
            Self::InstallDirInCloud { .. } => "path.data_dir.cloud_blocked_install",
            Self::IllegalOverlap { .. } => "path.overlap.blocked",
            Self::TargetInSyncDir { .. } => "path.export.sync_dir_blocked",
            Self::TargetInCloudDir { .. } => "path.export.cloud_dir_blocked",
            Self::CannotResolve { .. } => "path.verify.failed",
        }
    }
}

/// 路径治理器。
#[derive(Debug)]
pub struct PathGuard {
    /// 五类目录。
    dirs: PathSet,
    /// 云盘检测器。
    cloud: CloudDirDetector,
    /// 基准目录（用于相对路径解析）。
    base: NormalizedPath,
}

impl PathGuard {
    /// 新建治理器。
    ///
    /// `base` 通常为安装目录或当前工作目录。
    #[must_use]
    pub fn new(base: &Path) -> Self {
        Self {
            dirs: PathSet::new(),
            cloud: CloudDirDetector::new(),
            base: normalize_path(base, Path::new(r"C:\")),
        }
    }

    /// 基准目录。
    #[must_use]
    pub const fn base(&self) -> &NormalizedPath {
        &self.base
    }

    /// 五类目录。
    #[must_use]
    pub const fn dirs(&self) -> &PathSet {
        &self.dirs
    }

    /// 云盘检测器。
    #[must_use]
    pub const fn cloud(&self) -> &CloudDirDetector {
        &self.cloud
    }

    /// 云盘检测器（可变）。
    pub fn cloud_mut(&mut self) -> &mut CloudDirDetector {
        &mut self.cloud
    }

    /// 设置某类目录（规范化后）。
    pub fn set_dir(&mut self, kind: DirKind, path: &Path) {
        let np = normalize_path(path, &self.base.to_path_buf());
        self.dirs.set(kind, np);
    }

    /// 用户手动标记云盘同步目录。
    pub fn mark_cloud_dir(&mut self, path: &Path) {
        self.cloud.mark_user(path, &self.base.to_path_buf());
    }

    /// 取消用户标记。
    pub fn unmark_cloud_dir(&mut self, path: &Path) {
        self.cloud.unmark_user(path, &self.base.to_path_buf());
    }

    // ========================================================================
    // 校验
    // ========================================================================

    /// **校验五类目录配置**（安装期与运行期均调用）。
    ///
    /// 依据：2.3 第 11 条、AC-71。
    ///
    /// # 校验项
    ///
    /// 1. 数据目录不得位于云盘/同步目录（**无知情放行**）
    /// 2. 安装目录不得位于云盘/同步目录（**无知情放行**）
    /// 3. 五类目录两两不得相等或互为父子（例外：默认数据目录为安装目录子目录）
    ///
    /// # Errors
    ///
    /// 本方法不返回 `Err`；违规以 [`Decision::Block`] 表达。
    #[must_use]
    pub fn validate_dirs(&self) -> Decision {
        // ---- 1. 安装目录与数据目录不得位于云盘/同步目录 ----
        for kind in [DirKind::Install, DirKind::Data] {
            if let Some(p) = self.dirs.get(kind) {
                if let Some(cloud) = self.cloud.detect(&p.to_path_buf(), &self.base.to_path_buf())
                {
                    let cloud_dir = cloud.path.as_str().to_string();
                    let source = cloud.source;
                    return Decision::Block {
                        reason: if kind == DirKind::Data {
                            PathViolation::DataDirInCloud { cloud_dir, source }
                        } else {
                            PathViolation::InstallDirInCloud { cloud_dir, source }
                        },
                    };
                }
            }
        }

        // ---- 2. 数据目录不得位于多机同步目录 ----
        if let (Some(data), Some(sync)) =
            (self.dirs.get(DirKind::Data), self.dirs.get(DirKind::Sync))
        {
            if sync.equals(data) || sync.is_ancestor_of(data) {
                return Decision::Block {
                    reason: PathViolation::DataDirInCloud {
                        cloud_dir: sync.as_str().to_string(),
                        source: CloudSource::UserMarked,
                    },
                };
            }
        }

        // ---- 3. 五类目录两两不得相等或互为父子 ----
        for (a, b, kind) in self.dirs.find_overlaps() {
            // 唯一例外：默认数据目录为安装目录子目录
            if self.dirs.is_default_data_under_install(a, b) {
                continue;
            }
            return Decision::Block {
                reason: PathViolation::IllegalOverlap {
                    a,
                    b,
                    kind,
                    path_a: self.dirs.get(a).map(|p| p.as_str().to_string()).unwrap_or_default(),
                    path_b: self.dirs.get(b).map(|p| p.as_str().to_string()).unwrap_or_default(),
                },
            };
        }

        Decision::Allow
    }

    /// **校验导出/备份目标路径**。
    ///
    /// 依据：AC-48、2.3 第 11 条「全部导出入口与备份目标位于同步/云盘目录时
    /// 按'知情导出'双轨处理」。
    ///
    /// # 参数
    ///
    /// - `target`：目标路径
    /// - `kind`：目标类型（仅 [`DirKind::Export`] / [`DirKind::Backup`] 允许知情放行）
    ///
    /// # 判定
    ///
    /// | 场景 | 决策 |
    /// |---|---|
    /// | 目标与数据/安装目录重叠 | `Block`（**无知情放行**） |
    /// | 目标位于多机同步目录 | `InformedExportRequired` |
    /// | 目标位于云盘目录 | `InformedExportRequired` |
    /// | 其他 | `Allow` |
    #[must_use]
    pub fn validate_target(&self, target: &Path, kind: DirKind) -> Decision {
        let np = normalize_path(target, &self.base.to_path_buf());

        // ---- 1. 与数据/安装目录重叠：硬拦截 ----
        for hard in [DirKind::Install, DirKind::Data] {
            if let Some(p) = self.dirs.get(hard) {
                if p.equals(&np) || p.is_ancestor_of(&np) || np.is_ancestor_of(p) {
                    return Decision::Block {
                        reason: PathViolation::IllegalOverlap {
                            a: hard,
                            b: kind,
                            kind: if p.equals(&np) {
                                OverlapKind::Equal
                            } else if p.is_ancestor_of(&np) {
                                OverlapKind::Ancestor
                            } else {
                                OverlapKind::Descendant
                            },
                            path_a: p.as_str().to_string(),
                            path_b: np.as_str().to_string(),
                        },
                    };
                }
            }
        }

        // ---- 2. 位于多机同步目录：知情导出 ----
        if let Some(sync) = self.dirs.get(DirKind::Sync) {
            if sync.equals(&np) || sync.is_ancestor_of(&np) {
                return Decision::InformedExportRequired {
                    reason: PathViolation::TargetInSyncDir {
                        sync_dir: sync.as_str().to_string(),
                        target_kind: kind,
                    },
                    hit: sync.as_str().to_string(),
                };
            }
        }

        // ---- 3. 位于云盘目录：知情导出 ----
        if let Some(cloud) = self.cloud.detect(&np.to_path_buf(), &self.base.to_path_buf()) {
            return Decision::InformedExportRequired {
                reason: PathViolation::TargetInCloudDir {
                    cloud_dir: cloud.path.as_str().to_string(),
                    source: cloud.source,
                    target_kind: kind,
                },
                hit: cloud.path.as_str().to_string(),
            };
        }

        Decision::Allow
    }

    /// **安装期校验**。
    ///
    /// 依据：技术选型说明 V1.0 §2.4、AC-71、Q6。
    ///
    /// # 校验项
    ///
    /// 1. 安装位置位于云盘/同步目录 → 拒绝安装
    /// 2. 安装位置位于 `%TEMP%` 等易被清理位置 → 拒绝安装
    /// 3. 安装位置无写权限 → 拒绝安装
    #[must_use]
    pub fn validate_install_location(&self, install_dir: &Path) -> Decision {
        let np = normalize_path(install_dir, &self.base.to_path_buf());

        // 1. 云盘/同步目录
        if let Some(cloud) = self.cloud.detect(&np.to_path_buf(), &self.base.to_path_buf()) {
            return Decision::Block {
                reason: PathViolation::InstallDirInCloud {
                    cloud_dir: cloud.path.as_str().to_string(),
                    source: cloud.source,
                },
            };
        }

        // 2. 易被清理的位置
        if is_ephemeral_location(&np) {
            return Decision::Block {
                reason: PathViolation::CannotResolve {
                    path: np.as_str().to_string(),
                },
            };
        }

        // 3. 写权限
        if !has_write_permission(&np) {
            return Decision::Block {
                reason: PathViolation::CannotResolve {
                    path: np.as_str().to_string(),
                },
            };
        }

        Decision::Allow
    }
}

/// 判断路径是否位于易被清理的位置（`%TEMP%`、回收站等）。
fn is_ephemeral_location(p: &NormalizedPath) -> bool {
    let s = p.as_str();
    for kw in ["\\temp\\", "\\tmp\\", "\\appdata\\local\\temp", "\\$recycle.bin"] {
        if s.contains(kw) {
            return true;
        }
    }
    false
}

/// 判断路径（及其最近祖先）是否可写。
fn has_write_permission(p: &NormalizedPath) -> bool {
    let path = p.to_path_buf();
    let mut probe = path.as_path();
    loop {
        if probe.exists() {
            // 尝试在目录内创建临时文件
            if probe.is_dir() {
                let test = probe.join(".fangcunge_write_probe");
                match std::fs::write(&test, b"") {
                    Ok(()) => {
                        let _ = std::fs::remove_file(&test);
                        return true;
                    }
                    Err(_) => return false,
                }
            }
            return false;
        }
        match probe.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => probe = parent,
            _ => return false,
        }
    }
}

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> std::path::PathBuf {
        std::path::PathBuf::from(r"C:\")
    }

    // ------------------------------------------------------------------------
    // Decision
    // ------------------------------------------------------------------------

    #[test]
    fn decision_classification() {
        assert!(Decision::Allow.is_allow());
        assert!(!Decision::Allow.is_hard_block());
        assert!(!Decision::Allow.allows_informed_export());

        let block = Decision::Block {
            reason: PathViolation::DataDirInCloud {
                cloud_dir: "x".into(),
                source: CloudSource::UserMarked,
            },
        };
        assert!(block.is_hard_block());
        assert!(!block.allows_informed_export(), "硬拦截不允许知情放行");

        let informed = Decision::InformedExportRequired {
            reason: PathViolation::TargetInCloudDir {
                cloud_dir: "x".into(),
                source: CloudSource::UserMarked,
                target_kind: DirKind::Export,
            },
            hit: "x".into(),
        };
        assert!(informed.allows_informed_export());
        assert!(!informed.is_hard_block());
    }

    // ------------------------------------------------------------------------
    // validate_dirs：数据目录命中云盘（AC-71）
    // ------------------------------------------------------------------------

    /// **AC-71**：数据目录位于云盘目录被直接拦截且**无知情放行**。
    #[test]
    fn ac71_data_dir_in_cloud_hard_blocked() {
        let dir = tempfile::tempdir().unwrap();
        let cloud = dir.path().join("cloud");
        let data = cloud.join("data");
        std::fs::create_dir_all(&data).unwrap();

        let mut g = PathGuard::new(dir.path());
        g.mark_cloud_dir(&cloud);
        g.set_dir(DirKind::Data, &data);

        let d = g.validate_dirs();
        assert!(d.is_hard_block(), "必须硬拦截：{d:?}");
        assert!(
            !d.allows_informed_export(),
            "数据目录命中云盘**不提供知情放行**"
        );
        assert!(matches!(
            d.violation(),
            Some(PathViolation::DataDirInCloud { .. })
        ));
    }

    /// **AC-71**：安装目录位于云盘目录同样硬拦截。
    #[test]
    fn ac71_install_dir_in_cloud_hard_blocked() {
        let dir = tempfile::tempdir().unwrap();
        let cloud = dir.path().join("cloud");
        let install = cloud.join("app");
        std::fs::create_dir_all(&install).unwrap();

        let mut g = PathGuard::new(dir.path());
        g.mark_cloud_dir(&cloud);
        g.set_dir(DirKind::Install, &install);

        let d = g.validate_dirs();
        assert!(d.is_hard_block());
        assert!(matches!(
            d.violation(),
            Some(PathViolation::InstallDirInCloud { .. })
        ));
    }

    /// **AC-71**：junction 指向云盘目录同样命中。
    #[test]
    fn ac71_junction_to_cloud_detected() {
        let dir = tempfile::tempdir().unwrap();
        let cloud = dir.path().join("cloud");
        let real = cloud.join("real");
        std::fs::create_dir_all(&real).unwrap();

        let link = dir.path().join("link_data");
        if create_junction(&real, &link).is_err() {
            eprintln!("跳过：无法创建 junction");
            return;
        }

        let mut g = PathGuard::new(dir.path());
        g.mark_cloud_dir(&cloud);
        g.set_dir(DirKind::Data, &link);

        let d = g.validate_dirs();
        assert!(d.is_hard_block(), "junction 指向云盘必须命中：{d:?}");
    }

    // ------------------------------------------------------------------------
    // validate_dirs：五类目录重叠（AC-71）
    // ------------------------------------------------------------------------

    /// **AC-71**：备份/导出/同步目录与数据目录、安装目录相等或互为父子被直接拦截。
    #[test]
    fn ac71_illegal_overlap_hard_blocked() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("app");
        let data = install.join("data");
        std::fs::create_dir_all(&data).unwrap();

        let mut g = PathGuard::new(dir.path());
        g.set_dir(DirKind::Install, &install);
        g.set_dir(DirKind::Data, &data);
        // 备份目录放在安装目录内 → 非法父子
        g.set_dir(DirKind::Backup, &install.join("backup"));

        let d = g.validate_dirs();
        assert!(d.is_hard_block(), "导出/备份在安装目录内必须拦截：{d:?}");
        assert!(matches!(
            d.violation(),
            Some(PathViolation::IllegalOverlap { .. })
        ));
    }

    #[test]
    fn ac71_backup_equal_data_hard_blocked() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("app");
        let data = install.join("data");
        std::fs::create_dir_all(&data).unwrap();

        let mut g = PathGuard::new(dir.path());
        g.set_dir(DirKind::Install, &install);
        g.set_dir(DirKind::Data, &data);
        g.set_dir(DirKind::Backup, &data); // 与数据目录相等

        let d = g.validate_dirs();
        assert!(d.is_hard_block(), "备份=数据必须拦截");
    }

    /// 合法例外①：默认数据目录为安装目录子目录。
    #[test]
    fn default_data_under_install_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("app");
        let data = install.join("data");
        std::fs::create_dir_all(&data).unwrap();

        let mut g = PathGuard::new(dir.path());
        g.set_dir(DirKind::Install, &install);
        g.set_dir(DirKind::Data, &data);

        assert!(
            g.validate_dirs().is_allow(),
            "默认数据目录为安装目录子目录应合法"
        );
    }

    /// 默认布局（技术选型说明 V1.0 §2.1）全部合法。
    #[test]
    fn default_layout_valid() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("方寸阁");
        let install = root.join("app");
        let data = install.join("data");
        let aux = dir.path().join("方寸阁数据");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(aux.join("导出")).unwrap();
        std::fs::create_dir_all(aux.join("备份")).unwrap();

        let mut g = PathGuard::new(dir.path());
        g.set_dir(DirKind::Install, &install);
        g.set_dir(DirKind::Data, &data);
        g.set_dir(DirKind::Export, &aux.join("导出"));
        g.set_dir(DirKind::Backup, &aux.join("备份"));

        assert!(
            g.validate_dirs().is_allow(),
            "默认布局应全部合法：{:?}",
            g.validate_dirs()
        );
    }

    #[test]
    fn data_dir_in_sync_dir_hard_blocked() {
        let dir = tempfile::tempdir().unwrap();
        let sync = dir.path().join("sync");
        let data = sync.join("data");
        std::fs::create_dir_all(&data).unwrap();

        let mut g = PathGuard::new(dir.path());
        g.set_dir(DirKind::Sync, &sync);
        g.set_dir(DirKind::Data, &data);

        let d = g.validate_dirs();
        assert!(d.is_hard_block(), "数据目录在同步目录内必须拦截");
    }

    // ------------------------------------------------------------------------
    // validate_target：导出/备份目标（AC-48）
    // ------------------------------------------------------------------------

    /// **AC-48**：导出目标位于多机同步目录 → 拦截但可知情导出。
    #[test]
    fn ac48_export_to_sync_dir_requires_informed() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("app");
        let data = install.join("data");
        let sync = dir.path().join("sync");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&sync).unwrap();

        let mut g = PathGuard::new(dir.path());
        g.set_dir(DirKind::Install, &install);
        g.set_dir(DirKind::Data, &data);
        g.set_dir(DirKind::Sync, &sync);

        let d = g.validate_target(&sync.join("out.xlsx"), DirKind::Export);
        assert!(
            d.allows_informed_export(),
            "导出到同步目录应可知情导出：{d:?}"
        );
        assert!(!d.is_hard_block());
        assert!(matches!(
            d.violation(),
            Some(PathViolation::TargetInSyncDir { .. })
        ));
    }

    /// **AC-48**：导出目标位于云盘目录 → 拦截但可知情导出。
    #[test]
    fn ac48_export_to_cloud_dir_requires_informed() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("app");
        let data = install.join("data");
        let cloud = dir.path().join("cloud");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&cloud).unwrap();

        let mut g = PathGuard::new(dir.path());
        g.set_dir(DirKind::Install, &install);
        g.set_dir(DirKind::Data, &data);
        g.mark_cloud_dir(&cloud);

        let d = g.validate_target(&cloud.join("out.xlsx"), DirKind::Export);
        assert!(d.allows_informed_export(), "应可知情导出：{d:?}");
        assert!(matches!(
            d.violation(),
            Some(PathViolation::TargetInCloudDir { .. })
        ));
    }

    /// **AC-48**：导出目标与数据目录重叠 → 硬拦截，**无知情放行**。
    #[test]
    fn ac48_export_into_data_dir_hard_blocked() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("app");
        let data = install.join("data");
        std::fs::create_dir_all(&data).unwrap();

        let mut g = PathGuard::new(dir.path());
        g.set_dir(DirKind::Install, &install);
        g.set_dir(DirKind::Data, &data);

        let d = g.validate_target(&data.join("out.xlsx"), DirKind::Export);
        assert!(d.is_hard_block(), "导出到数据目录内必须硬拦截：{d:?}");
        assert!(!d.allows_informed_export(), "**不提供知情放行**");
    }

    #[test]
    fn export_to_local_dir_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("app");
        let data = install.join("data");
        let local = dir.path().join("local_out");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&local).unwrap();

        let mut g = PathGuard::new(dir.path());
        g.set_dir(DirKind::Install, &install);
        g.set_dir(DirKind::Data, &data);

        assert!(
            g.validate_target(&local.join("out.xlsx"), DirKind::Export)
                .is_allow(),
            "导出到本地非同步目录应允许"
        );
    }

    // ------------------------------------------------------------------------
    // validate_install_location
    // ------------------------------------------------------------------------

    #[test]
    fn install_in_cloud_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let cloud = dir.path().join("cloud");
        let install = cloud.join("app");
        std::fs::create_dir_all(&install).unwrap();

        let mut g = PathGuard::new(dir.path());
        g.mark_cloud_dir(&cloud);

        let d = g.validate_install_location(&install);
        assert!(d.is_hard_block(), "安装位置在云盘内必须拒绝");
    }

    #[test]
    fn install_in_temp_rejected() {
        let g = PathGuard::new(&base());
        let d = g.validate_install_location(Path::new(r"C:\Users\u\AppData\Local\Temp\app"));
        assert!(d.is_hard_block(), "安装位置在 TEMP 内必须拒绝");
    }

    /// 临时目录必须被拒绝（`is_ephemeral_location` 命中）。
    ///
    /// 注意：`tempfile::tempdir()` 建在 `%TEMP%` 下，**本就该被拒绝**。
    #[test]
    fn install_in_tempdir_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("app");
        std::fs::create_dir_all(&install).unwrap();

        let g = PathGuard::new(dir.path());
        let d = g.validate_install_location(&install);
        assert!(
            d.is_hard_block(),
            "%TEMP% 下的目录必须拒绝安装：{d:?}"
        );
    }

    /// 本地可写、且非临时目录 → 允许安装。
    #[test]
    fn install_in_local_writable_dir_allowed() {
        // 用当前工作目录（仓库，D 盘）下的子目录，避开 %TEMP%
        let cwd = std::env::current_dir().unwrap();
        let install = cwd.join(".fangcunge_install_probe");
        std::fs::create_dir_all(&install).unwrap();

        let g = PathGuard::new(&cwd);
        let d = g.validate_install_location(&install);
        let _ = std::fs::remove_dir_all(&install);

        assert!(d.is_allow(), "本地可写非临时目录应允许安装：{d:?}");
    }

    #[test]
    fn ephemeral_location_detection() {
        let mk = |s: &str| normalize_path(Path::new(s), Path::new(r"C:\"));
        assert!(is_ephemeral_location(&mk(r"C:\Users\u\AppData\Local\Temp\x")));
        assert!(is_ephemeral_location(&mk(r"C:\tmp\x")));
        assert!(is_ephemeral_location(&mk(r"C:\$Recycle.Bin\x")));
        assert!(!is_ephemeral_location(&mk(r"C:\Program Files\app")));
        assert!(!is_ephemeral_location(&mk(r"D:\fangcunge\app")));
        // 注意：不能误判含 temp 子串的正常路径
        assert!(
            !is_ephemeral_location(&mk(r"D:\template\app")),
            "template 不应被误判为 temp"
        );
    }

    // ------------------------------------------------------------------------
    // 文案键映射
    // ------------------------------------------------------------------------

    #[test]
    fn message_keys_are_defined() {
        let vs = [
            PathViolation::DataDirInCloud {
                cloud_dir: "x".into(),
                source: CloudSource::UserMarked,
            },
            PathViolation::InstallDirInCloud {
                cloud_dir: "x".into(),
                source: CloudSource::UserMarked,
            },
            PathViolation::IllegalOverlap {
                a: DirKind::Backup,
                b: DirKind::Data,
                kind: OverlapKind::Equal,
                path_a: "a".into(),
                path_b: "b".into(),
            },
            PathViolation::TargetInSyncDir {
                sync_dir: "x".into(),
                target_kind: DirKind::Export,
            },
            PathViolation::TargetInCloudDir {
                cloud_dir: "x".into(),
                source: CloudSource::UserMarked,
                target_kind: DirKind::Export,
            },
            PathViolation::CannotResolve { path: "x".into() },
        ];

        for v in &vs {
            let key = v.message_key();
            assert!(key.starts_with("path."), "文案键应以 path. 开头：{key}");
            assert!(!key.is_empty());
        }
    }

    #[test]
    fn only_target_violations_allow_informed_export() {
        assert!(!PathViolation::DataDirInCloud {
            cloud_dir: "x".into(),
            source: CloudSource::UserMarked
        }
        .allows_informed_export());
        assert!(!PathViolation::InstallDirInCloud {
            cloud_dir: "x".into(),
            source: CloudSource::UserMarked
        }
        .allows_informed_export());
        assert!(!PathViolation::IllegalOverlap {
            a: DirKind::Backup,
            b: DirKind::Data,
            kind: OverlapKind::Equal,
            path_a: "a".into(),
            path_b: "b".into()
        }
        .allows_informed_export());
        assert!(PathViolation::TargetInSyncDir {
            sync_dir: "x".into(),
            target_kind: DirKind::Export
        }
        .allows_informed_export());
        assert!(PathViolation::TargetInCloudDir {
            cloud_dir: "x".into(),
            source: CloudSource::UserMarked,
            target_kind: DirKind::Export
        }
        .allows_informed_export());
    }

    // ------------------------------------------------------------------------
    // 辅助
    // ------------------------------------------------------------------------

    #[cfg(windows)]
    fn create_junction(target: &Path, link: &Path) -> std::io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            CreateSymbolicLinkW, SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE,
            SYMBOLIC_LINK_FLAG_DIRECTORY,
        };
        let t: Vec<u16> = target
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let l: Vec<u16> = link
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let r = unsafe {
            CreateSymbolicLinkW(
                l.as_ptr(),
                t.as_ptr(),
                SYMBOLIC_LINK_FLAG_DIRECTORY | SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE,
            )
        };
        if r == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    #[cfg(not(windows))]
    fn create_junction(target: &Path, link: &Path) -> std::io::Result<()> {
        std::os::unix::fs::symlink(target, link)
    }
}
