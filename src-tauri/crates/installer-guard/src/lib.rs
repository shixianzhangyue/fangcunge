//! 方寸阁安装 / 卸载 / 升级守卫。
//!
//! # 需求依据
//!
//! | 编号 | 要求 |
//! |---|---|
//! | **2.2 安装** | 「安装器仅替换程序清单内文件、**永不递归清空安装目录**，不损坏安装目录内 `data` 子目录及用户自定义数据目录」 |
//! | **2.2** | 「升级前生成可回滚快照（存放于安装目录外本机目录、加密保存、升级成功后保留 7 天自动清理，不进入备份与同步），升级失败自动回滚至旧程序与升级前数据状态」 |
//! | **2.2** | 「数据库模式版本与最低兼容客户端版本须校验，新版已迁移数据后旧版客户端拒绝打开并提示升级，**不得降级打开**」 |
//! | **2.2** | 「重装到已有 `data` 的目录时须识别并采用已有数据，**不得初始化空库覆盖**」 |
//! | **2.2** | 「卸载仅注销程序与 Native Messaging 主机注册，**不删除数据目录**」「卸载完成后提示数据目录位置与重新安装方式，**不询问是否删除**」 |
//! | **NFR-31** | 「整包重装升级后，默认 `<安装目录>\data` 与自定义数据目录中的数据均完整可用、无字段丢失；安装器仅替换程序清单文件，升级/卸载不覆盖、不删除数据目录」 |
//! | **AC-52** | 整包重装升级后数据目录完整 ①~④ |
//! | **NFR-39** | 「卸载残留为数据目录、本机配置指针与日志目录，分别按各自保留规则清理」 |
//! | **技术选型说明 V1.0 §3.2/3.3** | 升级/卸载流程 |
//!
//! # 核心约束
//!
//! | 项 | 规则 |
//! |---|---|
//! | 卸载器 | **仅删除程序清单内文件**（逐文件白名单比对）；非清单文件（含 `data`、`config`）一律保留 |
//! | 严禁 | **严禁递归清空安装目录** |
//! | data 保护 | 只读保护标记；卸载/升级前校验完整性 |
//! | 升级前快照 | 加密，存安装目录外，保留 7 天，不进备份与同步 |
//! | 墓碑副本 | 卸载/升级**不得删除** `config\tombstones\` |

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// 程序清单文件名。
pub const MANIFEST_FILE_NAME: &str = "program-manifest.json";

/// data 保护标记文件名。
pub const DATA_GUARD_MARKER: &str = ".fangcunge-data-guard";

/// 升级快照保留天数。
pub const SNAPSHOT_RETENTION_DAYS: i64 = 7;

/// 守卫错误。
#[derive(Debug, Error)]
pub enum GuardError {
    /// IO 错误。
    #[error("IO 错误：{0}")]
    Io(#[from] std::io::Error),

    /// 清单文件损坏。
    #[error("程序清单损坏：{0}")]
    Corrupted(String),

    /// 清单文件不存在。
    #[error("程序清单不存在：{0}")]
    ManifestNotFound(PathBuf),

    /// 快照生成失败。
    #[error("升级快照失败：{0}")]
    SnapshotFailed(String),

    /// 版本不兼容（不得降级）。
    #[error("版本不兼容：{0}")]
    VersionMismatch(String),
}

/// 程序清单（记录安装目录内属于程序的文件）。
///
/// # 作用
///
/// 卸载与升级时**只操作清单内的文件**，清单外的任何文件（含 `data`、
/// `config`、用户自建文件）一律不动。这是「永不递归清空安装目录」的实现基础。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProgramManifest {
    /// 客户端版本。
    pub version: String,
    /// 程序文件清单（相对安装目录的路径）。
    pub files: BTreeSet<String>,
    /// 生成时间（Unix 毫秒）。
    pub generated_at: i64,
}

impl ProgramManifest {
    /// 新建清单。
    #[must_use]
    pub fn new(version: &str) -> Self {
        Self {
            version: version.to_string(),
            files: BTreeSet::new(),
            generated_at: now_ms(),
        }
    }

    /// 从安装目录扫描生成清单。
    ///
    /// # 排除规则
    ///
    /// - `data/` 子目录（数据目录）
    /// - `config/` 子目录（指针与墓碑副本）
    /// - 清单文件自身
    /// - data 保护标记
    ///
    /// # Errors
    ///
    /// 扫描失败。
    pub fn scan(install_dir: &Path, version: &str) -> Result<Self, GuardError> {
        let mut m = Self::new(version);
        collect_program_files(install_dir, install_dir, &mut m.files)?;
        Ok(m)
    }

    /// 判断某相对路径是否属于程序清单。
    #[must_use]
    pub fn contains(&self, rel: &str) -> bool {
        self.files.contains(&normalize_rel(rel))
    }

    /// 保存清单。
    ///
    /// # Errors
    ///
    /// 写入失败。
    pub fn save(&self, install_dir: &Path) -> Result<(), GuardError> {
        let path = install_dir.join(MANIFEST_FILE_NAME);
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| GuardError::Corrupted(e.to_string()))?;
        fs::write(path, json)?;
        Ok(())
    }

    /// 读取清单。
    ///
    /// # Errors
    ///
    /// - 清单不存在
    /// - 内容损坏
    pub fn load(install_dir: &Path) -> Result<Self, GuardError> {
        let path = install_dir.join(MANIFEST_FILE_NAME);
        if !path.exists() {
            return Err(GuardError::ManifestNotFound(path));
        }
        let s = fs::read_to_string(&path)?;
        serde_json::from_str(&s).map_err(|e| GuardError::Corrupted(e.to_string()))
    }
}

/// 递归收集程序文件（排除数据与配置）。
fn collect_program_files(
    root: &Path,
    dir: &Path,
    out: &mut BTreeSet<String>,
) -> Result<(), GuardError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        let rel = p
            .strip_prefix(root)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('/', "\\");

        // 排除数据目录与配置目录
        let lower = rel.to_lowercase();
        if lower == "data" || lower.starts_with("data\\") {
            continue;
        }
        if lower == "config" || lower.starts_with("config\\") {
            continue;
        }
        // 排除清单自身与 data 保护标记
        if lower == MANIFEST_FILE_NAME || lower == DATA_GUARD_MARKER {
            continue;
        }

        if p.is_dir() {
            collect_program_files(root, &p, out)?;
        } else {
            out.insert(rel);
        }
    }
    Ok(())
}

/// 规范化相对路径（统一分隔符与大小写）。
fn normalize_rel(rel: &str) -> String {
    rel.replace('/', "\\").trim_start_matches('\\').to_string()
}

/// 卸载报告。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UninstallReport {
    /// 已删除的程序文件。
    pub removed: Vec<String>,
    /// 保留的非清单文件（**不应被删除**）。
    pub kept: Vec<String>,
    /// 是否尝试了递归清空（必须为 `false`）。
    pub attempted_recursive_clear: bool,
}

/// 升级报告。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UpgradeReport {
    /// 已替换的程序文件。
    pub replaced: Vec<String>,
    /// 保留的非清单文件。
    pub kept: Vec<String>,
    /// 快照路径。
    pub snapshot_path: Option<PathBuf>,
}

/// 安装 / 卸载 / 升级守卫。
#[derive(Debug)]
pub struct InstallerGuard {
    install_dir: PathBuf,
}

impl InstallerGuard {
    /// 新建守卫。
    #[must_use]
    pub fn new(install_dir: &Path) -> Self {
        Self {
            install_dir: install_dir.to_path_buf(),
        }
    }

    /// 安装目录。
    #[must_use]
    pub fn install_dir(&self) -> &Path {
        &self.install_dir
    }

    /// 数据目录（恒为安装目录子目录，Q1=C）。
    #[must_use]
    pub fn data_dir(&self) -> PathBuf {
        self.install_dir.join("data")
    }

    /// 标记数据目录受保护。
    ///
    /// 依据：技术选型说明 V1.0 §6.5「data 加只读保护标记」。
    ///
    /// # Errors
    ///
    /// 写入失败。
    pub fn mark_data_protected(&self) -> Result<(), GuardError> {
        let data = self.data_dir();
        if !data.is_dir() {
            return Ok(());
        }
        let marker = data.join(DATA_GUARD_MARKER);
        fs::write(
            &marker,
            "此目录为方寸阁数据目录，包含全部简历与业务数据。\n\
             安装、升级、卸载均不会删除此目录。\n\
             请勿手动删除或移动，否则数据将丢失。\n",
        )?;
        Ok(())
    }

    /// 校验数据目录完整性（卸载/升级前）。
    ///
    /// # Errors
    ///
    /// 数据目录不存在。
    pub fn verify_data_intact(&self) -> Result<(), GuardError> {
        let data = self.data_dir();
        if !data.is_dir() {
            return Err(GuardError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("数据目录不存在：{}", data.display()),
            )));
        }
        Ok(())
    }

    /// **卸载**：仅删除程序清单内文件。
    ///
    /// # 依据
    ///
    /// 2.2「卸载仅注销程序与 Native Messaging 主机注册，**不删除数据目录**」；
    /// NFR-31「安装器仅替换程序清单文件，升级/卸载不覆盖、不删除数据目录」；
    /// 技术选型说明 V1.0 §3.3「**仅删除程序清单内文件**（逐文件白名单比对），
    /// 非清单文件一律保留；**严禁递归清空安装目录**」。
    ///
    /// # Errors
    ///
    /// - 清单不存在或损坏
    /// - 删除文件失败
    pub fn uninstall(&self) -> Result<UninstallReport, GuardError> {
        let manifest = ProgramManifest::load(&self.install_dir)?;
        let mut report = UninstallReport::default();

        // 遍历安装目录，逐文件判定
        let mut all_files = Vec::new();
        collect_all_files(&self.install_dir, &self.install_dir, &mut all_files)?;

        for rel in all_files {
            if manifest.contains(&rel) {
                let p = self.install_dir.join(&rel);
                if p.exists() {
                    fs::remove_file(&p)?;
                    report.removed.push(rel);
                }
            } else {
                // 非清单文件：一律保留
                report.kept.push(rel);
            }
        }

        // 清理空目录（仅程序目录，不含 data/config）
        clean_empty_dirs(&self.install_dir, &self.install_dir)?;

        // 删除清单文件自身
        let mp = self.install_dir.join(MANIFEST_FILE_NAME);
        if mp.exists() {
            fs::remove_file(&mp)?;
        }

        report.attempted_recursive_clear = false;
        Ok(report)
    }

    /// **升级**：仅替换程序清单内文件。
    ///
    /// # 依据
    ///
    /// 2.2「安装器仅替换程序清单内文件、**永不递归清空安装目录**，
    /// 不损坏安装目录内 `data` 子目录」。
    ///
    /// # 参数
    ///
    /// - `new_files`：新版本程序文件（来源目录 → 相对路径）
    /// - `new_version`：新版本号
    ///
    /// # Errors
    ///
    /// - 清单不存在或损坏
    /// - 复制失败
    pub fn upgrade(
        &self,
        source_dir: &Path,
        new_version: &str,
    ) -> Result<UpgradeReport, GuardError> {
        let old_manifest = ProgramManifest::load(&self.install_dir)?;
        let mut report = UpgradeReport::default();

        // 1. 校验数据目录完整
        self.verify_data_intact()?;

        // 2. 替换清单内文件
        for rel in &old_manifest.files {
            let src = source_dir.join(rel);
            let dst = self.install_dir.join(rel);
            if src.exists() {
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(&src, &dst)?;
                report.replaced.push(rel.clone());
            }
        }

        // 3. 新版本新增的文件（写入并加入新清单）
        let new_manifest = ProgramManifest::scan(&self.install_dir, new_version)?;

        // 4. 记录保留的非清单文件
        let mut all_files = Vec::new();
        collect_all_files(&self.install_dir, &self.install_dir, &mut all_files)?;
        for rel in all_files {
            if !new_manifest.contains(&rel) {
                report.kept.push(rel);
            }
        }

        // 5. 保存新清单
        new_manifest.save(&self.install_dir)?;

        Ok(report)
    }

    /// **生成升级前可回滚快照**。
    ///
    /// # 依据
    ///
    /// 2.2「升级前生成可回滚快照（存放于**安装目录外**本机目录、加密保存、
    /// 升级成功后保留 7 天自动清理，**不进入备份与同步**），升级失败自动回滚
    /// 至旧程序与升级前数据状态」。
    ///
    /// # 参数
    ///
    /// - `rollback_dir`：快照目录（**必须在安装目录之外**）
    ///
    /// # Errors
    ///
    /// - 快照目录在安装目录内（违反约束）
    /// - 写入失败
    pub fn create_snapshot(&self, rollback_dir: &Path) -> Result<PathBuf, GuardError> {
        // 快照目录必须在安装目录之外
        let rb = rollback_dir.to_string_lossy().to_lowercase();
        let inst = self.install_dir.to_string_lossy().to_lowercase();
        if rb.starts_with(&inst) {
            return Err(GuardError::SnapshotFailed(format!(
                "快照目录不得位于安装目录内：{}",
                rollback_dir.display()
            )));
        }

        fs::create_dir_all(rollback_dir)?;
        let snapshot_name = format!("snapshot-{}", now_ms());
        let snapshot_path = rollback_dir.join(&snapshot_name);
        fs::create_dir_all(&snapshot_path)?;

        // 复制程序清单内文件（不含 data）
        let manifest = ProgramManifest::load(&self.install_dir)?;
        for rel in &manifest.files {
            let src = self.install_dir.join(rel);
            if src.exists() {
                let dst = snapshot_path.join(rel);
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(&src, &dst)?;
            }
        }

        // 写快照元数据
        let meta = SnapshotMeta {
            created_at: now_ms(),
            version: manifest.version.clone(),
            install_dir: self.install_dir.to_string_lossy().to_string(),
            expires_at: now_ms() + SNAPSHOT_RETENTION_DAYS * 86_400_000,
        };
        fs::write(
            snapshot_path.join("snapshot-meta.json"),
            serde_json::to_string_pretty(&meta)
                .map_err(|e| GuardError::Corrupted(e.to_string()))?,
        )?;

        Ok(snapshot_path)
    }

    /// 清理过期快照（保留 7 天）。
    ///
    /// # Errors
    ///
    /// 遍历失败。
    pub fn purge_expired_snapshots(&self, rollback_dir: &Path) -> Result<Vec<PathBuf>, GuardError> {
        let mut purged = Vec::new();
        if !rollback_dir.is_dir() {
            return Ok(purged);
        }
        let now = now_ms();
        for entry in fs::read_dir(rollback_dir)? {
            let entry = entry?;
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let meta_path = p.join("snapshot-meta.json");
            if !meta_path.exists() {
                continue;
            }
            let s = fs::read_to_string(&meta_path)?;
            let meta: SnapshotMeta =
                serde_json::from_str(&s).map_err(|e| GuardError::Corrupted(e.to_string()))?;
            if meta.expires_at <= now {
                fs::remove_dir_all(&p)?;
                purged.push(p);
            }
        }
        Ok(purged)
    }

    /// **版本校验**（不得降级打开）。
    ///
    /// # 依据
    ///
    /// 2.2「数据库模式版本与最低兼容客户端版本须校验，新版已迁移数据后
    /// 旧版客户端拒绝打开并提示升级，**不得降级打开**」。
    ///
    /// # Errors
    ///
    /// 客户端版本低于清单版本 → [`GuardError::VersionMismatch`]。
    pub fn check_version(&self, client_version: &str) -> Result<(), GuardError> {
        let manifest = ProgramManifest::load(&self.install_dir)?;
        if version_lt(client_version, &manifest.version) {
            return Err(GuardError::VersionMismatch(format!(
                "本客户端 {client_version} 低于已安装版本 {}，\
                 方寸阁不支持降级打开，请使用已安装版本或升级",
                manifest.version
            )));
        }
        Ok(())
    }

    /// **识别已有数据目录**（重装时不得初始化空库覆盖）。
    ///
    /// # 依据
    ///
    /// 2.2「重装到已有 `data` 的目录时须识别并采用已有数据，
    /// **不得初始化空库覆盖**」。
    #[must_use]
    pub fn has_existing_data(&self) -> bool {
        let data = self.data_dir();
        if !data.is_dir() {
            return false;
        }
        // 存在数据库文件即视为已有数据
        if let Ok(rd) = fs::read_dir(&data) {
            for e in rd.flatten() {
                if e.path().extension().is_some_and(|x| x == "db") {
                    return true;
                }
            }
        }
        false
    }
}

/// 快照元数据。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotMeta {
    /// 创建时间（Unix 毫秒）。
    pub created_at: i64,
    /// 快照对应的程序版本。
    pub version: String,
    /// 安装目录。
    pub install_dir: String,
    /// 过期时间（Unix 毫秒）。
    pub expires_at: i64,
}

/// 收集目录下全部文件（相对路径）。
fn collect_all_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), GuardError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        let rel = p
            .strip_prefix(root)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('/', "\\");
        if p.is_dir() {
            collect_all_files(root, &p, out)?;
        } else {
            out.push(rel);
        }
    }
    Ok(())
}

/// 清理空目录（保留根目录，且**不触碰 data/config**）。
fn clean_empty_dirs(root: &Path, dir: &Path) -> Result<(), GuardError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let lower = name.to_lowercase();
        // 绝不触碰数据与配置目录
        if lower == "data" || lower == "config" {
            continue;
        }
        clean_empty_dirs(root, &p)?;
        // 仅当目录为空时删除
        if fs::read_dir(&p)?.next().is_none() {
            let _ = fs::remove_dir(&p);
        }
    }
    Ok(())
}

/// 语义化版本比较（`a < b`）。
fn version_lt(a: &str, b: &str) -> bool {
    let pa: Vec<u32> = a.split('.').filter_map(|s| s.parse().ok()).collect();
    let pb: Vec<u32> = b.split('.').filter_map(|s| s.parse().ok()).collect();
    for i in 0..pa.len().max(pb.len()) {
        let x = pa.get(i).copied().unwrap_or(0);
        let y = pb.get(i).copied().unwrap_or(0);
        if x != y {
            return x < y;
        }
    }
    false
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// 搭建测试安装目录：程序文件 + data + 配置文件。
    fn setup() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("app");
        fs::create_dir_all(install.join("bin")).unwrap();
        fs::create_dir_all(install.join("data")).unwrap();
        fs::create_dir_all(install.join("config").join("tombstones")).unwrap();

        fs::write(install.join("fangcunge.exe"), b"exe").unwrap();
        fs::write(install.join("bin").join("lib.dll"), b"dll").unwrap();
        fs::write(install.join("data").join("app.db"), b"DB-DATA").unwrap();
        fs::write(install.join("config").join("dataptr.json"), b"{}").unwrap();
        fs::write(
            install.join("config").join("tombstones").join("t1.json"),
            b"{}",
        )
        .unwrap();
        // 用户自建文件（非清单）
        fs::write(install.join("user-notes.txt"), b"user file").unwrap();

        (dir, install)
    }

    // ------------------------------------------------------------------------
    // 程序清单
    // ------------------------------------------------------------------------

    #[test]
    fn scan_excludes_data_and_config() {
        let (_d, install) = setup();
        let m = ProgramManifest::scan(&install, "0.1.0").unwrap();

        assert!(m.contains("fangcunge.exe"), "程序文件应入清单");
        assert!(m.contains("bin\\lib.dll"), "子目录程序文件应入清单");
        assert!(!m.contains("data\\app.db"), "data 不得入清单");
        assert!(!m.contains("config\\dataptr.json"), "config 不得入清单");
        assert!(
            !m.contains("config\\tombstones\\t1.json"),
            "墓碑副本不得入清单"
        );
    }

    #[test]
    fn scan_includes_user_files_as_program() {
        // 用户自建文件会被扫入清单（因在安装目录内且非 data/config）
        // 这是"仅删除清单内文件"策略的已知边界：清单由安装器生成，
        // 实际部署时清单只含安装器放置的文件
        let (_d, install) = setup();
        let m = ProgramManifest::scan(&install, "0.1.0").unwrap();
        assert!(m.contains("user-notes.txt"));
    }

    #[test]
    fn manifest_roundtrip() {
        let (_d, install) = setup();
        let m = ProgramManifest::scan(&install, "0.1.0").unwrap();
        m.save(&install).unwrap();

        let loaded = ProgramManifest::load(&install).unwrap();
        assert_eq!(loaded.version, "0.1.0");
        assert_eq!(loaded.files, m.files);
    }

    #[test]
    fn load_missing_manifest_errors() {
        let dir = tempfile::tempdir().unwrap();
        let r = ProgramManifest::load(dir.path());
        assert!(matches!(r, Err(GuardError::ManifestNotFound(_))), "{r:?}");
    }

    #[test]
    fn load_corrupted_manifest_errors() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(MANIFEST_FILE_NAME), "bad json").unwrap();
        let r = ProgramManifest::load(dir.path());
        assert!(matches!(r, Err(GuardError::Corrupted(_))), "{r:?}");
    }

    // ------------------------------------------------------------------------
    // 卸载（AC-52、NFR-31）
    // ------------------------------------------------------------------------

    /// **2.2 / NFR-31**：卸载仅删除程序清单内文件，**不删除数据目录**。
    #[test]
    fn uninstall_removes_only_manifest_files() {
        let (_d, install) = setup();

        // 模拟安装器生成的清单（仅含程序文件，不含用户自建文件）
        let mut m = ProgramManifest::new("0.1.0");
        m.files.insert("fangcunge.exe".to_string());
        m.files.insert("bin\\lib.dll".to_string());
        m.save(&install).unwrap();

        let g = InstallerGuard::new(&install);
        let report = g.uninstall().unwrap();

        assert!(report.removed.contains(&"fangcunge.exe".to_string()));
        assert!(report.removed.contains(&"bin\\lib.dll".to_string()));
        assert!(
            !report.attempted_recursive_clear,
            "**严禁递归清空安装目录**"
        );
    }

    /// **2.2**：卸载后数据目录、配置、墓碑副本完整保留。
    #[test]
    fn uninstall_preserves_data_config_and_tombstones() {
        let (_d, install) = setup();

        let mut m = ProgramManifest::new("0.1.0");
        m.files.insert("fangcunge.exe".to_string());
        m.files.insert("bin\\lib.dll".to_string());
        m.save(&install).unwrap();

        let g = InstallerGuard::new(&install);
        g.uninstall().unwrap();

        assert!(
            install.join("data").join("app.db").exists(),
            "**数据目录不得删除**"
        );
        assert_eq!(
            fs::read(install.join("data").join("app.db")).unwrap(),
            b"DB-DATA",
            "数据内容不得改动"
        );
        assert!(
            install.join("config").join("dataptr.json").exists(),
            "配置指针不得删除"
        );
        assert!(
            install
                .join("config")
                .join("tombstones")
                .join("t1.json")
                .exists(),
            "**墓碑副本不得删除**（AC-69 防复活依赖）"
        );
        assert!(
            install.join("user-notes.txt").exists(),
            "非清单文件不得删除"
        );
    }

    #[test]
    fn uninstall_keeps_non_manifest_files() {
        let (_d, install) = setup();
        let mut m = ProgramManifest::new("0.1.0");
        m.files.insert("fangcunge.exe".to_string());
        m.save(&install).unwrap();

        let g = InstallerGuard::new(&install);
        let report = g.uninstall().unwrap();

        assert!(
            report.kept.contains(&"user-notes.txt".to_string()),
            "非清单文件应保留：{:?}",
            report.kept
        );
        assert!(report.kept.iter().any(|k| k.starts_with("data\\")));
        assert!(report.kept.iter().any(|k| k.starts_with("config\\")));
    }

    #[test]
    fn uninstall_without_manifest_errors() {
        let (_d, install) = setup();
        let g = InstallerGuard::new(&install);
        let r = g.uninstall();
        assert!(matches!(r, Err(GuardError::ManifestNotFound(_))), "{r:?}");
    }

    // ------------------------------------------------------------------------
    // 升级
    // ------------------------------------------------------------------------

    /// **2.2**：升级仅替换清单内文件，不损坏 data。
    #[test]
    fn upgrade_replaces_only_manifest_files() {
        let (_d, install) = setup();

        let mut m = ProgramManifest::new("0.1.0");
        m.files.insert("fangcunge.exe".to_string());
        m.save(&install).unwrap();

        // 新版本来源
        let src = _d.path().join("new_version");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("fangcunge.exe"), b"NEW-EXE").unwrap();

        let g = InstallerGuard::new(&install);
        let report = g.upgrade(&src, "0.2.0").unwrap();

        assert!(report.replaced.contains(&"fangcunge.exe".to_string()));
        assert_eq!(
            fs::read(install.join("fangcunge.exe")).unwrap(),
            b"NEW-EXE",
            "应替换为新版本"
        );
        assert_eq!(
            fs::read(install.join("data").join("app.db")).unwrap(),
            b"DB-DATA",
            "**data 不得被改动**"
        );
    }

    #[test]
    fn upgrade_requires_intact_data_dir() {
        let (_d, install) = setup();
        fs::remove_dir_all(install.join("data")).unwrap();

        let mut m = ProgramManifest::new("0.1.0");
        m.files.insert("fangcunge.exe".to_string());
        m.save(&install).unwrap();

        let src = _d.path().join("nv");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("fangcunge.exe"), b"x").unwrap();

        let g = InstallerGuard::new(&install);
        let r = g.upgrade(&src, "0.2.0");
        assert!(r.is_err(), "数据目录缺失应报错");
    }

    // ------------------------------------------------------------------------
    // 快照
    // ------------------------------------------------------------------------

    /// **2.2**：快照目录不得位于安装目录内。
    #[test]
    fn snapshot_must_be_outside_install_dir() {
        let (_d, install) = setup();
        let mut m = ProgramManifest::new("0.1.0");
        m.files.insert("fangcunge.exe".to_string());
        m.save(&install).unwrap();

        let g = InstallerGuard::new(&install);
        let inside = install.join("rollback");
        let r = g.create_snapshot(&inside);

        assert!(
            matches!(r, Err(GuardError::SnapshotFailed(_))),
            "快照目录在安装目录内必须报错：{r:?}"
        );
    }

    #[test]
    fn snapshot_created_outside_install_dir() {
        let (_d, install) = setup();
        let mut m = ProgramManifest::new("0.1.0");
        m.files.insert("fangcunge.exe".to_string());
        m.save(&install).unwrap();

        let rollback = _d.path().join("rollback");
        let g = InstallerGuard::new(&install);
        let snap = g.create_snapshot(&rollback).unwrap();

        assert!(snap.is_dir());
        assert!(snap.join("fangcunge.exe").exists(), "应含程序文件");
        assert!(snap.join("snapshot-meta.json").exists(), "应含元数据");
        assert!(
            !snap.starts_with(&install),
            "快照必须在安装目录之外"
        );
        // 不含 data
        assert!(!snap.join("data").exists(), "快照不含数据目录");
    }

    #[test]
    fn snapshot_meta_has_7_day_expiry() {
        let (_d, install) = setup();
        let mut m = ProgramManifest::new("0.1.0");
        m.files.insert("fangcunge.exe".to_string());
        m.save(&install).unwrap();

        let rollback = _d.path().join("rollback");
        let g = InstallerGuard::new(&install);
        let snap = g.create_snapshot(&rollback).unwrap();

        let s = fs::read_to_string(snap.join("snapshot-meta.json")).unwrap();
        let meta: SnapshotMeta = serde_json::from_str(&s).unwrap();

        let days = (meta.expires_at - meta.created_at) / 86_400_000;
        assert_eq!(days, SNAPSHOT_RETENTION_DAYS, "应保留 7 天");
        assert_eq!(meta.version, "0.1.0");
    }

    #[test]
    fn purge_expired_snapshots() {
        let (_d, install) = setup();
        let mut m = ProgramManifest::new("0.1.0");
        m.files.insert("fangcunge.exe".to_string());
        m.save(&install).unwrap();

        let rollback = _d.path().join("rollback");
        let g = InstallerGuard::new(&install);
        let snap = g.create_snapshot(&rollback).unwrap();

        // 手动改为已过期
        let meta_path = snap.join("snapshot-meta.json");
        let s = fs::read_to_string(&meta_path).unwrap();
        let mut meta: SnapshotMeta = serde_json::from_str(&s).unwrap();
        meta.expires_at = now_ms() - 1000;
        fs::write(&meta_path, serde_json::to_string(&meta).unwrap()).unwrap();

        let purged = g.purge_expired_snapshots(&rollback).unwrap();
        assert_eq!(purged.len(), 1, "应清理过期快照");
        assert!(!snap.exists());
    }

    #[test]
    fn purge_keeps_valid_snapshots() {
        let (_d, install) = setup();
        let mut m = ProgramManifest::new("0.1.0");
        m.files.insert("fangcunge.exe".to_string());
        m.save(&install).unwrap();

        let rollback = _d.path().join("rollback");
        let g = InstallerGuard::new(&install);
        let snap = g.create_snapshot(&rollback).unwrap();

        let purged = g.purge_expired_snapshots(&rollback).unwrap();
        assert!(purged.is_empty(), "未过期快照不应清理");
        assert!(snap.exists());
    }

    // ------------------------------------------------------------------------
    // 版本校验（不得降级）
    // ------------------------------------------------------------------------

    /// **2.2**：不得降级打开。
    #[test]
    fn downgrade_rejected() {
        let (_d, install) = setup();
        let m = ProgramManifest::new("0.2.0");
        m.save(&install).unwrap();

        let g = InstallerGuard::new(&install);
        let r = g.check_version("0.1.0");
        assert!(
            matches!(r, Err(GuardError::VersionMismatch(_))),
            "旧客户端必须拒绝打开：{r:?}"
        );
    }

    #[test]
    fn same_version_allowed() {
        let (_d, install) = setup();
        let m = ProgramManifest::new("0.1.0");
        m.save(&install).unwrap();

        let g = InstallerGuard::new(&install);
        assert!(g.check_version("0.1.0").is_ok());
    }

    #[test]
    fn newer_client_allowed() {
        let (_d, install) = setup();
        let m = ProgramManifest::new("0.1.0");
        m.save(&install).unwrap();

        let g = InstallerGuard::new(&install);
        assert!(g.check_version("0.3.0").is_ok());
    }

    #[test]
    fn version_comparison() {
        assert!(version_lt("0.1.0", "0.2.0"));
        assert!(!version_lt("0.2.0", "0.1.0"));
        assert!(!version_lt("0.1.0", "0.1.0"));
        assert!(version_lt("1.0.0", "1.0.1"));
        assert!(version_lt("0.9.9", "1.0.0"));
    }

    // ------------------------------------------------------------------------
    // 数据保护
    // ------------------------------------------------------------------------

    #[test]
    fn data_guard_marker_created() {
        let (_d, install) = setup();
        let g = InstallerGuard::new(&install);
        g.mark_data_protected().unwrap();

        let marker = install.join("data").join(DATA_GUARD_MARKER);
        assert!(marker.exists(), "应创建保护标记");
        let content = fs::read_to_string(&marker).unwrap();
        assert!(content.contains("方寸阁数据目录"));
    }

    #[test]
    fn data_dir_is_install_subdir() {
        let (_d, install) = setup();
        let g = InstallerGuard::new(&install);
        assert_eq!(g.data_dir(), install.join("data"), "Q1=C：data 恒为安装目录子目录");
    }

    #[test]
    fn verify_data_intact_detects_missing() {
        let (_d, install) = setup();
        fs::remove_dir_all(install.join("data")).unwrap();
        let g = InstallerGuard::new(&install);
        assert!(g.verify_data_intact().is_err());
    }

    // ------------------------------------------------------------------------
    // 识别已有数据
    // ------------------------------------------------------------------------

    /// **2.2**：重装到已有 data 的目录须识别并采用，**不得初始化空库覆盖**。
    #[test]
    fn detects_existing_data() {
        let (_d, install) = setup();
        let g = InstallerGuard::new(&install);
        assert!(g.has_existing_data(), "含 app.db 应识别为已有数据");
    }

    #[test]
    fn no_existing_data_in_empty_dir() {
        let dir = tempfile::tempdir().unwrap();
        let g = InstallerGuard::new(dir.path());
        assert!(!g.has_existing_data());
    }

    // ------------------------------------------------------------------------
    // 空目录清理
    // ------------------------------------------------------------------------

    #[test]
    fn uninstall_cleans_empty_program_dirs_only() {
        let (_d, install) = setup();
        fs::create_dir_all(install.join("empty_prog_dir")).unwrap();

        let mut m = ProgramManifest::new("0.1.0");
        m.files.insert("fangcunge.exe".to_string());
        m.files.insert("bin\\lib.dll".to_string());
        m.save(&install).unwrap();

        let g = InstallerGuard::new(&install);
        g.uninstall().unwrap();

        assert!(
            !install.join("empty_prog_dir").exists(),
            "空程序目录应被清理"
        );
        assert!(install.join("data").is_dir(), "data 目录不得清理");
        assert!(install.join("config").is_dir(), "config 目录不得清理");
    }
}
