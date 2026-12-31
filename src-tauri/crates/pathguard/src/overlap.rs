//! 五类目录与重叠判定。
//!
//! # 需求依据
//!
//! 2.3 第 11 条：「安装目录、数据目录、备份目录、导出目录、多机同步目录
//! 须做规范化真实路径校验」。

use std::collections::BTreeMap;

use crate::normalize::NormalizedPath;

/// 五类目录。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DirKind {
    /// 安装目录。
    Install,
    /// 数据目录（恒为安装目录子目录，Q1=C）。
    Data,
    /// 备份目录（FR-052，P1）。
    Backup,
    /// 导出目录。
    Export,
    /// 多机同步目录（FR-056，P1）。
    Sync,
}

impl DirKind {
    /// 显示名。
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Install => "安装目录",
            Self::Data => "数据目录",
            Self::Backup => "备份目录",
            Self::Export => "导出目录",
            Self::Sync => "多机同步目录",
        }
    }

    /// 全部类型。
    #[must_use]
    pub const fn all() -> &'static [Self] {
        &[
            Self::Install,
            Self::Data,
            Self::Backup,
            Self::Export,
            Self::Sync,
        ]
    }

    /// 是否允许「知情导出」放行。
    ///
    /// 依据：2.3 第 11 条「全部导出入口与备份目标位于同步/云盘目录时
    /// 按"知情导出"双轨处理」。
    /// - 导出目录、备份目录：允许知情放行
    /// - 数据目录、安装目录：**不允许**（直接拦截）
    /// - 同步目录：不适用（它本身是拦截源）
    #[must_use]
    pub const fn allows_informed_export(self) -> bool {
        matches!(self, Self::Export | Self::Backup)
    }
}

/// 两路径的重叠类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlapKind {
    /// 相等。
    Equal,
    /// 前者是后者的祖先（父子）。
    Ancestor,
    /// 后者是前者的祖先。
    Descendant,
}

impl OverlapKind {
    /// 描述。
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Equal => "相等",
            Self::Ancestor => "前者是后者的父目录",
            Self::Descendant => "后者是前者的父目录",
        }
    }
}

/// 五类目录集合。
#[derive(Debug, Default, Clone)]
pub struct PathSet {
    dirs: BTreeMap<DirKind, NormalizedPath>,
}

impl PathSet {
    /// 新建空集合。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 设置某类目录。
    pub fn set(&mut self, kind: DirKind, path: NormalizedPath) {
        self.dirs.insert(kind, path);
    }

    /// 获取某类目录。
    #[must_use]
    pub fn get(&self, kind: DirKind) -> Option<&NormalizedPath> {
        self.dirs.get(&kind)
    }

    /// 移除某类目录。
    pub fn remove(&mut self, kind: DirKind) -> Option<NormalizedPath> {
        self.dirs.remove(&kind)
    }

    /// 已设置的目录类型。
    #[must_use]
    pub fn kinds(&self) -> Vec<DirKind> {
        self.dirs.keys().copied().collect()
    }

    /// 是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.dirs.is_empty()
    }

    /// 目录数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.dirs.len()
    }

    /// 迭代。
    pub fn iter(&self) -> impl Iterator<Item = (&DirKind, &NormalizedPath)> {
        self.dirs.iter()
    }

    /// 找出所有重叠对。
    ///
    /// # 返回
    ///
    /// `(类型A, 类型B, 重叠类型)`，A < B（按 [`DirKind`] 排序）。
    #[must_use]
    pub fn find_overlaps(&self) -> Vec<(DirKind, DirKind, OverlapKind)> {
        let mut out = Vec::new();
        let kinds: Vec<DirKind> = self.dirs.keys().copied().collect();

        for i in 0..kinds.len() {
            for j in (i + 1)..kinds.len() {
                let ka = kinds[i];
                let kb = kinds[j];
                let pa = &self.dirs[&ka];
                let pb = &self.dirs[&kb];

                if pa.equals(pb) {
                    out.push((ka, kb, OverlapKind::Equal));
                } else if pa.is_ancestor_of(pb) {
                    out.push((ka, kb, OverlapKind::Ancestor));
                } else if pb.is_ancestor_of(pa) {
                    out.push((ka, kb, OverlapKind::Descendant));
                }
            }
        }
        out
    }

    /// 判断某路径与哪些目录重叠。
    #[must_use]
    pub fn overlaps_with(&self, path: &NormalizedPath) -> Vec<(DirKind, OverlapKind)> {
        let mut out = Vec::new();
        for (kind, p) in &self.dirs {
            if p.equals(path) {
                out.push((*kind, OverlapKind::Equal));
            } else if p.is_ancestor_of(path) {
                out.push((*kind, OverlapKind::Ancestor));
            } else if path.is_ancestor_of(p) {
                out.push((*kind, OverlapKind::Descendant));
            }
        }
        out
    }

    /// 校验唯一例外：默认数据目录为安装目录子目录。
    ///
    /// 依据：2.3 第 11 条「默认数据目录为安装目录子目录」为唯一合法父子关系。
    #[must_use]
    pub fn is_default_data_under_install(&self, a: DirKind, b: DirKind) -> bool {
        matches!(
            (a, b),
            (DirKind::Install, DirKind::Data) | (DirKind::Data, DirKind::Install)
        )
    }
}

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::normalize::normalize_path;
    use std::path::Path;

    fn np(s: &str) -> NormalizedPath {
        normalize_path(Path::new(s), Path::new(r"C:\"))
    }

    // ------------------------------------------------------------------------
    // DirKind
    // ------------------------------------------------------------------------

    #[test]
    fn all_kinds_counted() {
        assert_eq!(DirKind::all().len(), 5, "必须是五类目录");
    }

    #[test]
    fn only_export_and_backup_allow_informed_export() {
        assert!(DirKind::Export.allows_informed_export());
        assert!(DirKind::Backup.allows_informed_export());
        assert!(!DirKind::Data.allows_informed_export(), "数据目录不允许知情放行");
        assert!(!DirKind::Install.allows_informed_export(), "安装目录不允许知情放行");
        assert!(!DirKind::Sync.allows_informed_export());
    }

    // ------------------------------------------------------------------------
    // PathSet 基础
    // ------------------------------------------------------------------------

    #[test]
    fn path_set_set_get_remove() {
        let mut ps = PathSet::new();
        assert!(ps.is_empty());

        ps.set(DirKind::Data, np(r"C:\data"));
        assert_eq!(ps.len(), 1);
        assert!(ps.get(DirKind::Data).is_some());

        ps.remove(DirKind::Data);
        assert!(ps.is_empty());
    }

    // ------------------------------------------------------------------------
    // 重叠判定
    // ------------------------------------------------------------------------

    /// **AC-71**：两两相等或互为父子必须被检出。
    #[test]
    fn detects_equal_dirs() {
        let mut ps = PathSet::new();
        ps.set(DirKind::Backup, np(r"C:\x"));
        ps.set(DirKind::Export, np(r"C:\X"));

        let overlaps = ps.find_overlaps();
        assert_eq!(overlaps.len(), 1);
        assert_eq!(overlaps[0].2, OverlapKind::Equal, "大小写不同但应判为相等");
    }

    #[test]
    fn detects_parent_child() {
        let mut ps = PathSet::new();
        ps.set(DirKind::Backup, np(r"C:\parent"));
        ps.set(DirKind::Export, np(r"C:\parent\child"));

        let overlaps = ps.find_overlaps();
        assert_eq!(overlaps.len(), 1);
        // BTreeMap 按 DirKind 排序：Backup < Data < Export < Install < Sync
        assert_eq!(overlaps[0].0, DirKind::Backup);
        assert_eq!(overlaps[0].1, DirKind::Export);
        assert_eq!(overlaps[0].2, OverlapKind::Ancestor);
    }

    #[test]
    fn sibling_dirs_no_overlap() {
        let mut ps = PathSet::new();
        ps.set(DirKind::Backup, np(r"C:\a"));
        ps.set(DirKind::Export, np(r"C:\b"));

        assert!(ps.find_overlaps().is_empty(), "兄弟目录不重叠");
    }

    #[test]
    fn prefix_names_no_overlap() {
        let mut ps = PathSet::new();
        ps.set(DirKind::Backup, np(r"C:\data"));
        ps.set(DirKind::Export, np(r"C:\database"));

        assert!(
            ps.find_overlaps().is_empty(),
            "C:\\data 与 C:\\database 不构成父子"
        );
    }

    #[test]
    fn different_drives_no_overlap() {
        let mut ps = PathSet::new();
        ps.set(DirKind::Backup, np(r"C:\x"));
        ps.set(DirKind::Export, np(r"D:\x"));

        assert!(ps.find_overlaps().is_empty(), "不同盘符不重叠");
    }

    /// **合法例外**：默认数据目录为安装目录子目录。
    #[test]
    fn default_data_under_install_is_recognized() {
        let mut ps = PathSet::new();
        ps.set(DirKind::Install, np(r"C:\app"));
        ps.set(DirKind::Data, np(r"C:\app\data"));

        let overlaps = ps.find_overlaps();
        assert_eq!(overlaps.len(), 1, "应检出父子关系");
        assert!(
            ps.is_default_data_under_install(overlaps[0].0, overlaps[0].1),
            "应识别为合法例外①"
        );
    }

    #[test]
    fn non_data_under_install_is_not_exception() {
        assert!(!ps_default_check(DirKind::Install, DirKind::Backup));
        assert!(!ps_default_check(DirKind::Install, DirKind::Export));
        assert!(!ps_default_check(DirKind::Backup, DirKind::Data));
    }

    fn ps_default_check(a: DirKind, b: DirKind) -> bool {
        let ps = PathSet::new();
        ps.is_default_data_under_install(a, b)
    }

    // ------------------------------------------------------------------------
    // overlaps_with
    // ------------------------------------------------------------------------

    #[test]
    fn overlaps_with_finds_all_relations() {
        let mut ps = PathSet::new();
        ps.set(DirKind::Install, np(r"C:\app"));
        ps.set(DirKind::Data, np(r"C:\app\data"));

        // 路径在数据目录内
        let hits = ps.overlaps_with(&np(r"C:\app\data\sub"));
        assert_eq!(hits.len(), 2, "应同时命中安装目录与数据目录");
        assert!(hits.iter().any(|(k, _)| *k == DirKind::Data));
        assert!(hits.iter().any(|(k, _)| *k == DirKind::Install));

        // 路径为数据目录的祖先
        let hits = ps.overlaps_with(&np(r"C:\app"));
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().any(|(_, o)| *o == OverlapKind::Equal));
    }

    #[test]
    fn overlaps_with_unrelated_path() {
        let mut ps = PathSet::new();
        ps.set(DirKind::Data, np(r"C:\data"));

        assert!(ps.overlaps_with(&np(r"D:\other")).is_empty());
    }

    // ------------------------------------------------------------------------
    // 完整五类场景
    // ------------------------------------------------------------------------

    /// **技术选型说明 V1.0 §2.1**：默认落点全部合法（无非法重叠）。
    #[test]
    fn default_layout_has_no_illegal_overlap() {
        let mut ps = PathSet::new();
        ps.set(DirKind::Install, np(r"C:\Users\u\AppData\Local\方寸阁\app"));
        ps.set(
            DirKind::Data,
            np(r"C:\Users\u\AppData\Local\方寸阁\app\data"),
        );
        ps.set(
            DirKind::Export,
            np(r"C:\Users\u\AppData\Local\方寸阁数据\导出"),
        );
        ps.set(
            DirKind::Backup,
            np(r"C:\Users\u\AppData\Local\方寸阁数据\备份"),
        );
        ps.set(DirKind::Sync, np(r"D:\网盘\方寸阁同步"));

        let overlaps = ps.find_overlaps();
        assert_eq!(overlaps.len(), 1, "应只有安装-数据一处父子关系");

        let (a, b, _) = overlaps[0];
        assert!(
            ps.is_default_data_under_install(a, b),
            "唯一重叠必须是合法例外①"
        );
    }

    /// 导出目录放在安装目录内 → 非法父子。
    #[test]
    fn export_under_install_is_illegal() {
        let mut ps = PathSet::new();
        ps.set(DirKind::Install, np(r"C:\app"));
        ps.set(DirKind::Export, np(r"C:\app\exports"));

        let overlaps = ps.find_overlaps();
        assert_eq!(overlaps.len(), 1);
        assert!(
            !ps.is_default_data_under_install(overlaps[0].0, overlaps[0].1),
            "导出目录在安装目录内不是合法例外，必须拦截"
        );
    }

    /// 备份目录与数据目录相等 → 非法。
    #[test]
    fn backup_equal_data_is_illegal() {
        let mut ps = PathSet::new();
        ps.set(DirKind::Data, np(r"C:\app\data"));
        ps.set(DirKind::Backup, np(r"C:\app\DATA"));

        let overlaps = ps.find_overlaps();
        assert_eq!(overlaps.len(), 1);
        assert_eq!(overlaps[0].2, OverlapKind::Equal);
        assert!(
            !ps.is_default_data_under_install(overlaps[0].0, overlaps[0].1),
            "备份=数据不是合法例外"
        );
    }
}
