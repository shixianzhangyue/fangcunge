//! 云盘同步目录检测。
//!
//! # 需求依据
//!
//! - **2.3 第 11 条**：「数据目录不得位于多机同步目录或**系统检测到/用户标记的**
//!   云盘同步目录」「系统无法识别且用户未标记的目录视为本地目录，用户可在设置中
//!   手动标记云盘同步目录」。
//! - **AC-71**：「数据目录位于云盘目录被直接拦截且无知情放行」。
//! - **技术选型说明 V1.0 §2.3**：已知 Known Folder 与环境变量（OneDrive、
//!   Dropbox、坚果云、iCloud Drive、百度网盘同步目录等）+ 用户手动标记。

use std::path::{Path, PathBuf};

use crate::normalize::{normalize_path, NormalizedPath};

/// 已知云盘同步目录的识别特征。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownCloudRoot {
    /// Microsoft OneDrive。
    OneDrive,
    /// Microsoft OneDrive（企业版）。
    OneDriveBusiness,
    /// Dropbox。
    Dropbox,
    /// 坚果云。
    Nutstore,
    /// Apple iCloud Drive。
    ICloudDrive,
    /// 百度网盘同步目录。
    BaiduNetdisk,
    /// 腾讯微云。
    Weiyun,
    /// Google Drive。
    GoogleDrive,
    /// Box。
    Box,
    /// Nextcloud / ownCloud。
    Nextcloud,
    /// 阿里云盘。
    AliyunDrive,
}

impl KnownCloudRoot {
    /// 显示名。
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::OneDrive => "OneDrive",
            Self::OneDriveBusiness => "OneDrive（企业版）",
            Self::Dropbox => "Dropbox",
            Self::Nutstore => "坚果云",
            Self::ICloudDrive => "iCloud Drive",
            Self::BaiduNetdisk => "百度网盘",
            Self::Weiyun => "腾讯微云",
            Self::GoogleDrive => "Google Drive",
            Self::Box => "Box",
            Self::Nextcloud => "Nextcloud",
            Self::AliyunDrive => "阿里云盘",
        }
    }

    /// 相关环境变量名（用于检测根目录）。
    #[must_use]
    pub const fn env_vars(self) -> &'static [&'static str] {
        match self {
            Self::OneDrive => &["OneDrive", "OneDriveConsumer"],
            Self::OneDriveBusiness => &["OneDriveCommercial", "OneDriveEnterprise"],
            Self::Dropbox => &["Dropbox", "DROPBOX_PATH"],
            Self::Nutstore => &["NUTSTORE_HOME", "Nutstore"],
            Self::ICloudDrive => &["ICLOUD_DRIVE", "iCloudDrive"],
            Self::BaiduNetdisk => &["BAIDU_NETDISK", "BaiduNetdisk"],
            Self::Weiyun => &["WEIYUN_HOME"],
            Self::GoogleDrive => &["GOOGLE_DRIVE"],
            Self::Box => &["BOX_HOME"],
            Self::Nextcloud => &["NEXTCLOUD_HOME"],
            Self::AliyunDrive => &["ALIYUN_DRIVE"],
        }
    }

    /// 目录名关键字（用于兜底识别）。
    #[must_use]
    pub const fn dir_keywords(self) -> &'static [&'static str] {
        match self {
            Self::OneDrive => &["onedrive"],
            Self::OneDriveBusiness => &["onedrive - "],
            Self::Dropbox => &["dropbox"],
            Self::Nutstore => &["坚果云", "nutstore"],
            Self::ICloudDrive => &["icloud drive", "iclouddrive"],
            Self::BaiduNetdisk => &["百度网盘", "baidunetdisk", "baidu"],
            Self::Weiyun => &["微云", "weiyun"],
            Self::GoogleDrive => &["google drive", "googledrive"],
            Self::Box => &["box"],
            Self::Nextcloud => &["nextcloud", "owncloud"],
            Self::AliyunDrive => &["阿里云盘", "aliyundrive"],
        }
    }

    /// 全部已知云盘。
    #[must_use]
    pub const fn all() -> &'static [Self] {
        &[
            Self::OneDrive,
            Self::OneDriveBusiness,
            Self::Dropbox,
            Self::Nutstore,
            Self::ICloudDrive,
            Self::BaiduNetdisk,
            Self::Weiyun,
            Self::GoogleDrive,
            Self::Box,
            Self::Nextcloud,
            Self::AliyunDrive,
        ]
    }
}

/// 已识别的云盘目录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudDir {
    /// 规范化路径。
    pub path: NormalizedPath,
    /// 识别来源。
    pub source: CloudSource,
    /// 云盘名称（若识别出）。
    pub provider: Option<KnownCloudRoot>,
}

/// 云盘目录识别来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudSource {
    /// 环境变量。
    EnvVar,
    /// 已知 Known Folder。
    KnownFolder,
    /// 目录名关键字。
    DirName,
    /// 用户手动标记。
    UserMarked,
}

/// 云盘目录检测器。
#[derive(Debug, Default)]
pub struct CloudDirDetector {
    /// 系统检测到的云盘目录。
    system_dirs: Vec<CloudDir>,
    /// 用户手动标记的云盘目录。
    user_marked: Vec<NormalizedPath>,
}

impl CloudDirDetector {
    /// 新建检测器并执行系统检测。
    #[must_use]
    pub fn new() -> Self {
        let mut d = Self::default();
        d.refresh_system_dirs();
        d
    }

    /// 重新扫描系统云盘目录。
    pub fn refresh_system_dirs(&mut self) {
        self.system_dirs = detect_cloud_dirs();
    }

    /// 用户手动标记云盘同步目录。
    ///
    /// 依据：2.3 第 11 条「用户可在设置中手动标记云盘同步目录」。
    pub fn mark_user(&mut self, path: &Path, base: &Path) {
        let np = normalize_path(path, base);
        if !self.user_marked.iter().any(|p| p.equals(&np)) {
            self.user_marked.push(np);
        }
    }

    /// 取消用户标记。
    pub fn unmark_user(&mut self, path: &Path, base: &Path) {
        let np = normalize_path(path, base);
        self.user_marked.retain(|p| !p.equals(&np));
    }

    /// 用户标记列表。
    #[must_use]
    pub fn user_marked(&self) -> &[NormalizedPath] {
        &self.user_marked
    }

    /// 系统检测列表。
    #[must_use]
    pub fn system_dirs(&self) -> &[CloudDir] {
        &self.system_dirs
    }

    /// 判断路径是否位于云盘同步目录内。
    ///
    /// 依据：2.3 第 11 条「数据目录不得位于多机同步目录或系统检测到/用户标记的
    /// 云盘同步目录」。
    ///
    /// # 返回
    ///
    /// 命中时返回 [`CloudDir`]（含来源与云盘名）。
    #[must_use]
    pub fn detect(&self, path: &Path, base: &Path) -> Option<CloudDir> {
        let np = normalize_path(path, base);

        // 1. 用户标记优先（最明确）
        for marked in &self.user_marked {
            if marked.equals(&np) || marked.is_ancestor_of(&np) {
                return Some(CloudDir {
                    path: marked.clone(),
                    source: CloudSource::UserMarked,
                    provider: None,
                });
            }
        }

        // 2. 系统检测
        for dir in &self.system_dirs {
            if dir.path.equals(&np) || dir.path.is_ancestor_of(&np) {
                return Some(dir.clone());
            }
        }

        None
    }

    /// 判断路径**本身**是否为云盘目录（不是其子目录）。
    #[must_use]
    pub fn is_cloud_root(&self, path: &Path, base: &Path) -> bool {
        let np = normalize_path(path, base);
        self.user_marked.iter().any(|p| p.equals(&np))
            || self.system_dirs.iter().any(|d| d.path.equals(&np))
    }
}

/// 扫描系统云盘同步目录。
///
/// # 检测方式
///
/// 1. **环境变量**：OneDrive、Dropbox 等提供的根目录环境变量
/// 2. **已知 Known Folder**：`%USERPROFILE%\OneDrive`、`%USERPROFILE%\Dropbox` 等
/// 3. **目录名关键字**：兜底识别（仅当路径确实存在时）
///
/// # 说明
///
/// 系统无法识别且用户未标记的目录**视为本地目录**（2.3 第 11 条）。
#[must_use]
pub fn detect_cloud_dirs() -> Vec<CloudDir> {
    let mut out: Vec<CloudDir> = Vec::new();
    let mut seen: Vec<NormalizedPath> = Vec::new();
    let base = PathBuf::from(r"C:\");

    let push = |p: PathBuf, source: CloudSource, provider: KnownCloudRoot, out: &mut Vec<CloudDir>, seen: &mut Vec<NormalizedPath>| {
        if !p.exists() {
            return;
        }
        let np = normalize_path(&p, &base);
        if seen.iter().any(|s| s.equals(&np)) {
            return;
        }
        seen.push(np.clone());
        out.push(CloudDir {
            path: np,
            source,
            provider: Some(provider),
        });
    };

    for provider in KnownCloudRoot::all() {
        // 1. 环境变量
        for var in provider.env_vars() {
            if let Ok(v) = std::env::var(var) {
                if !v.is_empty() {
                    push(PathBuf::from(v), CloudSource::EnvVar, *provider, &mut out, &mut seen);
                }
            }
        }

        // 2. 已知 Known Folder
        if let Ok(userprofile) = std::env::var("USERPROFILE") {
            let up = PathBuf::from(&userprofile);
            for kw in provider.dir_keywords() {
                let candidate = up.join(kw);
                push(candidate, CloudSource::KnownFolder, *provider, &mut out, &mut seen);
            }
        }

        // 3. 目录名关键字（仅常见位置）
        for root_var in ["LOCALAPPDATA", "APPDATA", "USERPROFILE"] {
            if let Ok(root) = std::env::var(root_var) {
                let rp = PathBuf::from(&root);
                for kw in provider.dir_keywords() {
                    let candidate = rp.join(kw);
                    push(candidate, CloudSource::DirName, *provider, &mut out, &mut seen);
                }
            }
        }
    }

    out
}

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> PathBuf {
        PathBuf::from(r"C:\")
    }

    // ------------------------------------------------------------------------
    // 用户标记
    // ------------------------------------------------------------------------

    #[test]
    fn user_marked_dir_detected() {
        let dir = tempfile::tempdir().unwrap();
        let cloud = dir.path().join("my_cloud");
        std::fs::create_dir_all(&cloud).unwrap();

        let mut det = CloudDirDetector::default();
        det.mark_user(&cloud, dir.path());

        let hit = det.detect(&cloud, dir.path());
        assert!(hit.is_some(), "用户标记目录应被识别");
        assert_eq!(hit.unwrap().source, CloudSource::UserMarked);
    }

    /// **AC-71**：用户标记目录的**子目录**同样命中。
    #[test]
    fn subdir_of_user_marked_detected() {
        let dir = tempfile::tempdir().unwrap();
        let cloud = dir.path().join("cloud_root");
        let sub = cloud.join("sub").join("deep");
        std::fs::create_dir_all(&sub).unwrap();

        let mut det = CloudDirDetector::default();
        det.mark_user(&cloud, dir.path());

        assert!(
            det.detect(&sub, dir.path()).is_some(),
            "标记目录的子目录应命中"
        );
    }

    #[test]
    fn unmarked_dir_not_detected() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("plain_local");
        std::fs::create_dir_all(&local).unwrap();

        let det = CloudDirDetector::default();
        assert!(
            det.detect(&local, dir.path()).is_none(),
            "未标记且系统未识别的目录应视为本地目录（2.3 第 11 条）"
        );
    }

    #[test]
    fn unmark_removes_detection() {
        let dir = tempfile::tempdir().unwrap();
        let cloud = dir.path().join("c");
        std::fs::create_dir_all(&cloud).unwrap();

        let mut det = CloudDirDetector::default();
        det.mark_user(&cloud, dir.path());
        assert!(det.detect(&cloud, dir.path()).is_some());

        det.unmark_user(&cloud, dir.path());
        assert!(
            det.detect(&cloud, dir.path()).is_none(),
            "取消标记后应不再命中"
        );
    }

    #[test]
    fn mark_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let cloud = dir.path().join("c");
        std::fs::create_dir_all(&cloud).unwrap();

        let mut det = CloudDirDetector::default();
        det.mark_user(&cloud, dir.path());
        det.mark_user(&cloud, dir.path());
        assert_eq!(det.user_marked().len(), 1, "重复标记不应新增");
    }

    #[test]
    fn is_cloud_root_distinguishes_root_from_subdir() {
        let dir = tempfile::tempdir().unwrap();
        let cloud = dir.path().join("c");
        let sub = cloud.join("s");
        std::fs::create_dir_all(&sub).unwrap();

        let mut det = CloudDirDetector::default();
        det.mark_user(&cloud, dir.path());

        assert!(det.is_cloud_root(&cloud, dir.path()), "根本身是云盘根");
        assert!(!det.is_cloud_root(&sub, dir.path()), "子目录不是根");
        assert!(det.detect(&sub, dir.path()).is_some(), "但子目录仍命中");
    }

    // ------------------------------------------------------------------------
    // 系统检测
    // ------------------------------------------------------------------------

    #[test]
    fn detect_cloud_dirs_does_not_panic() {
        let dirs = detect_cloud_dirs();
        // 结果数量取决于本机环境，只验证不崩溃且结构正确
        for d in &dirs {
            assert!(!d.path.as_str().is_empty());
            assert!(d.provider.is_some());
        }
    }

    #[test]
    fn known_cloud_root_metadata() {
        for p in KnownCloudRoot::all() {
            assert!(!p.display_name().is_empty());
            assert!(!p.env_vars().is_empty(), "{} 应有环境变量", p.display_name());
            assert!(!p.dir_keywords().is_empty(), "{} 应有关键字", p.display_name());
        }
    }

    #[test]
    fn one_drive_keywords_present() {
        let od = KnownCloudRoot::OneDrive;
        assert!(od.dir_keywords().contains(&"onedrive"));
        assert!(od.env_vars().contains(&"OneDrive"));
    }

    // ------------------------------------------------------------------------
    // 优先级
    // ------------------------------------------------------------------------

    /// 用户标记优先于系统检测。
    #[test]
    fn user_marked_takes_priority() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x");
        std::fs::create_dir_all(&p).unwrap();

        let mut det = CloudDirDetector::default();
        det.mark_user(&p, dir.path());

        let hit = det.detect(&p, dir.path()).unwrap();
        assert_eq!(hit.source, CloudSource::UserMarked);
    }
}
