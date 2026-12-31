//! 方寸阁数据目录指针与发现流程。
//!
//! # 需求依据
//!
//! | 编号 | 要求 |
//! |---|---|
//! | **2.2 数据目录** | 「数据目录指针（默认目录与自定义目录均记录实际路径）保存在本机用户配置（`%LOCALAPPDATA%\方寸阁\config`，不随安装目录删除、卸载时保留）；重装后优先按指针发现数据，指针丢失或指向不可用时，首次启动须让用户选择新建空库、采用已有数据目录、从备份恢复或加入同步，**不得静默初始化空库**。」 |
//! | **2.2** | 「指针为用户级最近指针与安装实例映射表并存：多份安装副本各自记录数据目录互不覆盖，重装到新安装目录时先查映射、未命中回退用户级最近指针并提示用户确认采用该目录后使用」 |
//! | **2.2** | 「更换数据目录为迁移操作：复制校验后切换指针，失败回滚至原目录；目标已有方寸阁数据时须提示冲突并由用户选择采用目标或取消，**不得自动合并**。」 |
//! | **2.2** | 「外接盘断开、盘符变化或目录被移动时提示重新定位，**不得新建空库**。」 |
//! | **AC-52** | 整包重装升级后数据目录完整 ①~④ |
//! | **Q1=C** | data 恒为 `<安装目录>\data`，不单独迁移；安装位置可选 |
//! | **Q4=C3** | 重装到不同安装目录时三选一（迁移/指向旧目录/新建空库） |
//! | **Q5=D2** | 允许多份安装但强制共用一份 data |
//! | **Q8=G2** | 指针在 `%LOCALAPPDATA%\方寸阁\config\`（**安装目录之外**） |
//!
//! # 结构
//!
//! | 项 | 内容 |
//! |---|---|
//! | 安装实例映射表 | 安装目录真实路径 → data 真实路径（多份安装副本各自记录，互不覆盖） |
//! | 用户级最近指针 | 最近一次成功打开的 data 真实路径 |
//! | E29 墓碑本机副本 | `tombstones\` |
//! | 各目录默认落点配置 | 导出/备份/日志/回滚/同步目录路径 |
//!
//! # 发现顺序
//!
//! 1. 当前安装目录真实路径在映射表中命中 → 采用对应 data
//! 2. 未命中 → 查用户级最近指针，**提示用户确认后采用**
//! 3. 指针丢失或指向不可用 → 首启**四选一**（新建空库/采用已有/从备份恢复/加入同步）
//! 4. 检测到多份安装指向不同 data → **强制统一到一份**（Q5=D2）

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// 配置文件名。
pub const POINTER_FILE_NAME: &str = "dataptr.json";

/// 墓碑副本子目录名。
pub const TOMBSTONE_SUBDIR: &str = "tombstones";

/// 指针错误。
#[derive(Debug, Error)]
pub enum DataPtrError {
    /// IO 错误。
    #[error("指针 IO 错误：{0}")]
    Io(#[from] std::io::Error),

    /// 配置文件损坏。
    #[error("指针配置损坏：{0}")]
    Corrupted(String),

    /// 数据目录不可用（外接盘断开、盘符变化、目录被移动）。
    #[error("数据目录不可用：{0}")]
    DataDirUnavailable(PathBuf),

    /// 迁移失败。
    #[error("迁移失败：{0}")]
    MigrationFailed(String),

    /// 目标已有方寸阁数据（冲突）。
    #[error("目标位置已存在方寸阁数据：{0}")]
    TargetHasData(PathBuf),
}

/// 数据目录指针配置（持久化）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DataPtrConfig {
    /// 安装实例映射表：安装目录真实路径 → data 真实路径。
    ///
    /// 多份安装副本各自记录，互不覆盖（2.2）。
    #[serde(default)]
    pub install_map: BTreeMap<String, String>,

    /// 用户级最近指针：最近一次成功打开的 data 真实路径。
    #[serde(default)]
    pub recent_data_dir: Option<String>,

    /// 各目录落点配置。
    #[serde(default)]
    pub dirs: DirLocations,
}

/// 各目录落点配置。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DirLocations {
    /// 导出目录。
    pub export_dir: Option<String>,
    /// 备份目录（FR-052 P1）。
    pub backup_dir: Option<String>,
    /// 日志目录。
    pub log_dir: Option<String>,
    /// 升级回滚快照目录。
    pub rollback_dir: Option<String>,
    /// 多机同步目录（FR-056 P1）。
    pub sync_dir: Option<String>,
}

/// 数据目录发现结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Discovery {
    /// 映射表命中，直接采用。
    Mapped {
        /// 数据目录。
        data_dir: PathBuf,
    },
    /// 回退到用户级最近指针，**须用户确认**。
    RecentNeedsConfirm {
        /// 候选数据目录。
        data_dir: PathBuf,
    },
    /// 指针丢失或指向不可用，须首启四选一。
    FirstLaunchChoice {
        /// 原因。
        reason: FirstLaunchReason,
    },
    /// 检测到多份安装指向不同 data，须强制统一（Q5=D2）。
    MultiInstallConflict {
        /// 各安装对应的 data。
        candidates: Vec<(PathBuf, PathBuf)>,
    },
}

/// 首启四选一的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirstLaunchReason {
    /// 指针配置不存在（首次安装）。
    NoConfig,
    /// 指针丢失（配置存在但无任何指针）。
    NoPointer,
    /// 指针指向的数据目录不可用。
    PointerUnavailable {
        /// 指针记录的路径。
        recorded: PathBuf,
    },
}

/// 重装到不同安装目录时的处置选项（Q4=C3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReinstallChoice {
    /// 迁移到新安装目录（默认推荐）。
    Migrate,
    /// 指向旧目录（data 留在原处）。
    PointToOld,
    /// 新建空库。
    NewEmpty,
}

/// 数据目录指针管理器。
#[derive(Debug)]
pub struct DataPtr {
    /// 配置目录（`%LOCALAPPDATA%\方寸阁\config`）。
    config_dir: PathBuf,
    /// 配置内容。
    config: DataPtrConfig,
}

impl DataPtr {
    /// 打开指针配置。
    ///
    /// # Errors
    ///
    /// 配置文件损坏。
    pub fn open(config_dir: &Path) -> Result<Self, DataPtrError> {
        fs::create_dir_all(config_dir)?;
        let cfg_path = config_dir.join(POINTER_FILE_NAME);

        let config = if cfg_path.exists() {
            let s = fs::read_to_string(&cfg_path)?;
            serde_json::from_str(&s).map_err(|e| DataPtrError::Corrupted(e.to_string()))?
        } else {
            DataPtrConfig::default()
        };

        Ok(Self {
            config_dir: config_dir.to_path_buf(),
            config,
        })
    }

    /// 配置目录。
    #[must_use]
    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    /// 墓碑副本目录。
    #[must_use]
    pub fn tombstone_dir(&self) -> PathBuf {
        self.config_dir.join(TOMBSTONE_SUBDIR)
    }

    /// 配置内容（只读）。
    #[must_use]
    pub const fn config(&self) -> &DataPtrConfig {
        &self.config
    }

    /// 持久化配置。
    ///
    /// # Errors
    ///
    /// 写入失败。
    pub fn save(&self) -> Result<(), DataPtrError> {
        fs::create_dir_all(&self.config_dir)?;
        let path = self.config_dir.join(POINTER_FILE_NAME);
        let json = serde_json::to_string_pretty(&self.config)
            .map_err(|e| DataPtrError::Corrupted(e.to_string()))?;
        // 原子替换：先写临时文件再改名
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// 记录安装实例映射。
    ///
    /// 依据：2.2「多份安装副本各自记录数据目录互不覆盖」。
    pub fn record_install(&mut self, install_dir: &Path, data_dir: &Path) {
        self.config.install_map.insert(
            key(install_dir),
            data_dir.to_string_lossy().to_string(),
        );
    }

    /// 记录用户级最近指针。
    pub fn record_recent(&mut self, data_dir: &Path) {
        self.config.recent_data_dir = Some(data_dir.to_string_lossy().to_string());
    }

    /// 移除安装实例映射。
    pub fn remove_install(&mut self, install_dir: &Path) {
        self.config.install_map.remove(&key(install_dir));
    }

    /// 查询某安装目录的映射。
    #[must_use]
    pub fn lookup_install(&self, install_dir: &Path) -> Option<PathBuf> {
        self.config
            .install_map
            .get(&key(install_dir))
            .map(PathBuf::from)
    }

    /// 用户级最近指针。
    #[must_use]
    pub fn recent(&self) -> Option<PathBuf> {
        self.config.recent_data_dir.as_ref().map(PathBuf::from)
    }

    /// 已记录的安装数量。
    #[must_use]
    pub fn install_count(&self) -> usize {
        self.config.install_map.len()
    }

    // ========================================================================
    // 发现流程
    // ========================================================================

    /// **发现数据目录**。
    ///
    /// # 流程（2.2）
    ///
    /// 1. 安装实例映射命中 → [`Discovery::Mapped`]
    /// 2. 未命中 → 用户级最近指针（**须确认**）→ [`Discovery::RecentNeedsConfirm`]
    /// 3. 指针丢失/不可用 → 首启四选一 → [`Discovery::FirstLaunchChoice`]
    /// 4. 多份安装指向不同 data → 强制统一 → [`Discovery::MultiInstallConflict`]
    ///
    /// # Errors
    ///
    /// IO 错误。
    pub fn discover(&self, install_dir: &Path) -> Result<Discovery, DataPtrError> {
        // ---- 4. 多份安装冲突检测（优先，Q5=D2）----
        let distinct: Vec<PathBuf> = {
            let mut v: Vec<PathBuf> = self
                .config
                .install_map
                .values()
                .map(PathBuf::from)
                .collect();
            v.sort();
            v.dedup();
            v
        };
        if distinct.len() > 1 {
            let candidates: Vec<(PathBuf, PathBuf)> = self
                .config
                .install_map
                .iter()
                .map(|(k, v)| (PathBuf::from(k), PathBuf::from(v)))
                .collect();
            return Ok(Discovery::MultiInstallConflict { candidates });
        }

        // ---- 1. 映射表命中 ----
        if let Some(data) = self.lookup_install(install_dir) {
            if data.is_dir() {
                return Ok(Discovery::Mapped { data_dir: data });
            }
            // 映射存在但目录不可用
            return Ok(Discovery::FirstLaunchChoice {
                reason: FirstLaunchReason::PointerUnavailable { recorded: data },
            });
        }

        // ---- 2. 用户级最近指针 ----
        if let Some(recent) = self.recent() {
            if recent.is_dir() {
                return Ok(Discovery::RecentNeedsConfirm { data_dir: recent });
            }
            return Ok(Discovery::FirstLaunchChoice {
                reason: FirstLaunchReason::PointerUnavailable { recorded: recent },
            });
        }

        // ---- 3. 无任何指针 ----
        if self.config.install_map.is_empty() && self.config.recent_data_dir.is_none() {
            // 配置文件存在但无指针 vs 完全无配置
            let cfg_path = self.config_dir.join(POINTER_FILE_NAME);
            return Ok(Discovery::FirstLaunchChoice {
                reason: if cfg_path.exists() {
                    FirstLaunchReason::NoPointer
                } else {
                    FirstLaunchReason::NoConfig
                },
            });
        }

        Ok(Discovery::FirstLaunchChoice {
            reason: FirstLaunchReason::NoPointer,
        })
    }

    /// **强制统一多份安装到一份 data**（Q5=D2）。
    ///
    /// 保留 `keep` 指定的 data，其余安装的映射改为指向它。
    pub fn unify_to(&mut self, keep: &Path) {
        let keep_s = keep.to_string_lossy().to_string();
        for v in self.config.install_map.values_mut() {
            *v = keep_s.clone();
        }
        self.config.recent_data_dir = Some(keep_s);
    }

    // ========================================================================
    // 迁移
    // ========================================================================

    /// **更换安装位置**（= 迁移程序 + data，Q1=C）。
    ///
    /// 依据：2.2「更换数据目录为迁移操作：复制校验后切换指针，失败回滚至原目录；
    /// 目标已有方寸阁数据时须提示冲突并由用户选择采用目标或取消，不得自动合并。」
    ///
    /// # 流程
    ///
    /// 1. 目标已有方寸阁数据 → [`DataPtrError::TargetHasData`]（须用户裁决）
    /// 2. 复制 data 到目标
    /// 3. 校验（逐文件大小 + 数量）
    /// 4. 切换指针（失败回滚）
    ///
    /// # Errors
    ///
    /// - 目标已有数据
    /// - 复制/校验失败（已回滚）
    pub fn migrate(&mut self, src_data: &Path, dst_data: &Path) -> Result<(), DataPtrError> {
        if !src_data.is_dir() {
            return Err(DataPtrError::DataDirUnavailable(src_data.to_path_buf()));
        }

        // 1. 目标冲突检测
        if dst_data.exists() && has_fangcunge_data(dst_data) {
            return Err(DataPtrError::TargetHasData(dst_data.to_path_buf()));
        }

        // 2. 复制
        if let Err(e) = copy_dir_recursive(src_data, dst_data) {
            // 回滚：删除已复制的部分
            let _ = fs::remove_dir_all(dst_data);
            return Err(DataPtrError::MigrationFailed(format!(
                "复制失败已回滚：{e}"
            )));
        }

        // 3. 校验
        if let Err(e) = verify_copy(src_data, dst_data) {
            let _ = fs::remove_dir_all(dst_data);
            return Err(DataPtrError::MigrationFailed(format!(
                "校验失败已回滚：{e}"
            )));
        }

        // 4. 切换指针（此步失败不影响数据，返回错误由调用方处理）
        self.record_recent(dst_data);
        Ok(())
    }
}

/// 规范化映射键（统一大小写、去尾分隔符）。
fn key(p: &Path) -> String {
    let s = p.to_string_lossy().to_lowercase().replace('/', "\\");
    s.trim_end_matches('\\').to_string()
}

/// 目录是否含方寸阁数据。
#[must_use]
pub fn has_fangcunge_data(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    // 判定标志：存在 app.db / app_meta 相关文件，或存在 .fangcunge.lock
    for name in ["app.db", "fangcunge.db", ".fangcunge.lock"] {
        if dir.join(name).exists() {
            return true;
        }
    }
    // 或存在任何 .db 文件
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().extension().is_some_and(|x| x == "db") {
                return true;
            }
        }
    }
    false
}

/// 递归复制目录。
fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let s = entry.path();
        let d = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&s, &d)?;
        } else {
            fs::copy(&s, &d)?;
        }
    }
    Ok(())
}

/// 校验复制结果（逐文件大小）。
fn verify_copy(src: &Path, dst: &Path) -> Result<(), String> {
    let mut src_files = Vec::new();
    let mut dst_files = Vec::new();
    collect_files(src, src, &mut src_files);
    collect_files(dst, dst, &mut dst_files);
    src_files.sort();
    dst_files.sort();

    if src_files.len() != dst_files.len() {
        return Err(format!(
            "文件数不一致：源 {} 个，目标 {} 个",
            src_files.len(),
            dst_files.len()
        ));
    }

    for (rel, s_size) in &src_files {
        match dst_files.iter().find(|(r, _)| r == rel) {
            Some((_, d_size)) if d_size == s_size => {}
            Some((_, d_size)) => {
                return Err(format!(
                    "文件大小不一致：{rel}（源 {s_size}，目标 {d_size}）"
                ));
            }
            None => return Err(format!("目标缺文件：{rel}")),
        }
    }
    Ok(())
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, u64)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_files(root, &p, out);
        } else if let Ok(md) = p.metadata() {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .to_string();
            out.push((rel, md.len()));
        }
    }
}

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let install = dir.path().join("app");
        fs::create_dir_all(&config).unwrap();
        fs::create_dir_all(&install).unwrap();
        (dir, config, install)
    }

    // ------------------------------------------------------------------------
    // 配置读写
    // ------------------------------------------------------------------------

    #[test]
    fn open_creates_config_dir() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("nested").join("config");
        let ptr = DataPtr::open(&cfg).unwrap();
        assert!(cfg.is_dir(), "应创建配置目录");
        assert_eq!(ptr.install_count(), 0);
    }

    #[test]
    fn save_and_reopen_roundtrip() {
        let (_d, config, install) = setup();
        let data = install.join("data");
        fs::create_dir_all(&data).unwrap();

        let mut ptr = DataPtr::open(&config).unwrap();
        ptr.record_install(&install, &data);
        ptr.record_recent(&data);
        ptr.save().unwrap();

        let ptr2 = DataPtr::open(&config).unwrap();
        assert_eq!(ptr2.lookup_install(&install), Some(data.clone()));
        assert_eq!(ptr2.recent(), Some(data));
    }

    #[test]
    fn tombstone_dir_is_under_config() {
        let (_d, config, _) = setup();
        let ptr = DataPtr::open(&config).unwrap();
        assert_eq!(ptr.tombstone_dir(), config.join(TOMBSTONE_SUBDIR));
        assert!(
            ptr.tombstone_dir().starts_with(&config),
            "墓碑副本应在配置目录内"
        );
    }

    #[test]
    fn corrupted_config_errors() {
        let (_d, config, _) = setup();
        fs::write(config.join(POINTER_FILE_NAME), "不是 JSON").unwrap();
        let r = DataPtr::open(&config);
        assert!(matches!(r, Err(DataPtrError::Corrupted(_))), "{r:?}");
    }

    // ------------------------------------------------------------------------
    // 安装实例映射
    // ------------------------------------------------------------------------

    /// **2.2**：多份安装副本各自记录数据目录互不覆盖。
    #[test]
    fn multiple_installs_recorded_separately() {
        let (_d, config, install1) = setup();
        let install2 = install1.parent().unwrap().join("app2");
        fs::create_dir_all(&install2).unwrap();
        let data1 = install1.join("data");
        let data2 = install2.join("data");
        fs::create_dir_all(&data1).unwrap();
        fs::create_dir_all(&data2).unwrap();

        let mut ptr = DataPtr::open(&config).unwrap();
        ptr.record_install(&install1, &data1);
        ptr.record_install(&install2, &data2);

        assert_eq!(ptr.install_count(), 2);
        assert_eq!(ptr.lookup_install(&install1), Some(data1));
        assert_eq!(ptr.lookup_install(&install2), Some(data2));
    }

    #[test]
    fn install_key_is_case_insensitive() {
        let (_d, config, install) = setup();
        let data = install.join("data");
        fs::create_dir_all(&data).unwrap();

        let mut ptr = DataPtr::open(&config).unwrap();
        ptr.record_install(&install, &data);

        let upper = PathBuf::from(install.to_string_lossy().to_uppercase());
        assert_eq!(
            ptr.lookup_install(&upper),
            Some(data),
            "映射键应忽略大小写"
        );
    }

    #[test]
    fn remove_install_mapping() {
        let (_d, config, install) = setup();
        let data = install.join("data");
        fs::create_dir_all(&data).unwrap();

        let mut ptr = DataPtr::open(&config).unwrap();
        ptr.record_install(&install, &data);
        ptr.remove_install(&install);
        assert_eq!(ptr.install_count(), 0);
        assert!(ptr.lookup_install(&install).is_none());
    }

    // ------------------------------------------------------------------------
    // 发现流程
    // ------------------------------------------------------------------------

    /// 映射命中 → 直接采用。
    #[test]
    fn discover_mapped() {
        let (_d, config, install) = setup();
        let data = install.join("data");
        fs::create_dir_all(&data).unwrap();

        let mut ptr = DataPtr::open(&config).unwrap();
        ptr.record_install(&install, &data);

        match ptr.discover(&install).unwrap() {
            Discovery::Mapped { data_dir } => assert_eq!(data_dir, data),
            other => panic!("应为 Mapped，实际：{other:?}"),
        }
    }

    /// 映射未命中 → 回退最近指针，**须确认**。
    #[test]
    fn discover_recent_needs_confirm() {
        let (_d, config, install) = setup();
        let other_install = install.parent().unwrap().join("other_app");
        fs::create_dir_all(&other_install).unwrap();
        let data = other_install.join("data");
        fs::create_dir_all(&data).unwrap();

        let mut ptr = DataPtr::open(&config).unwrap();
        ptr.record_install(&other_install, &data);
        ptr.record_recent(&data);

        match ptr.discover(&install).unwrap() {
            Discovery::RecentNeedsConfirm { data_dir } => assert_eq!(data_dir, data),
            other => panic!("应为 RecentNeedsConfirm，实际：{other:?}"),
        }
    }

    /// 指针丢失 → 首启四选一，**不得静默初始化空库**。
    #[test]
    fn discover_no_pointer_requires_choice() {
        let (_d, config, install) = setup();
        let ptr = DataPtr::open(&config).unwrap();

        match ptr.discover(&install).unwrap() {
            Discovery::FirstLaunchChoice { reason } => {
                assert_eq!(reason, FirstLaunchReason::NoConfig);
            }
            other => panic!("应为 FirstLaunchChoice，实际：{other:?}"),
        }
    }

    /// 指针指向不可用目录（外接盘断开/目录被移动）→ 提示重新定位，**不得新建空库**。
    #[test]
    fn discover_unavailable_pointer_requires_relocate() {
        let (_d, config, install) = setup();
        let gone = install.join("data_gone");
        fs::create_dir_all(&gone).unwrap();

        let mut ptr = DataPtr::open(&config).unwrap();
        ptr.record_install(&install, &gone);
        fs::remove_dir_all(&gone).unwrap(); // 目录消失

        match ptr.discover(&install).unwrap() {
            Discovery::FirstLaunchChoice {
                reason: FirstLaunchReason::PointerUnavailable { recorded },
            } => assert_eq!(recorded, gone),
            other => panic!("应为 PointerUnavailable，实际：{other:?}"),
        }
    }

    /// **Q5=D2**：多份安装指向不同 data → 强制统一。
    #[test]
    fn discover_multi_install_conflict() {
        let (_d, config, install1) = setup();
        let install2 = install1.parent().unwrap().join("app2");
        fs::create_dir_all(&install2).unwrap();
        let data1 = install1.join("data");
        let data2 = install2.join("data");
        fs::create_dir_all(&data1).unwrap();
        fs::create_dir_all(&data2).unwrap();

        let mut ptr = DataPtr::open(&config).unwrap();
        ptr.record_install(&install1, &data1);
        ptr.record_install(&install2, &data2);

        match ptr.discover(&install1).unwrap() {
            Discovery::MultiInstallConflict { candidates } => {
                assert_eq!(candidates.len(), 2, "应列出两处安装");
            }
            other => panic!("应为 MultiInstallConflict，实际：{other:?}"),
        }
    }

    /// 多份安装指向**同一** data → 不算冲突。
    #[test]
    fn multiple_installs_same_data_no_conflict() {
        let (_d, config, install1) = setup();
        let install2 = install1.parent().unwrap().join("app2");
        fs::create_dir_all(&install2).unwrap();
        let data = install1.join("data");
        fs::create_dir_all(&data).unwrap();

        let mut ptr = DataPtr::open(&config).unwrap();
        ptr.record_install(&install1, &data);
        ptr.record_install(&install2, &data);

        assert!(
            !matches!(
                ptr.discover(&install1).unwrap(),
                Discovery::MultiInstallConflict { .. }
            ),
            "指向同一 data 不应算冲突"
        );
    }

    #[test]
    fn unify_to_single_data() {
        let (_d, config, install1) = setup();
        let install2 = install1.parent().unwrap().join("app2");
        fs::create_dir_all(&install2).unwrap();
        let data1 = install1.join("data");
        let data2 = install2.join("data");
        fs::create_dir_all(&data1).unwrap();
        fs::create_dir_all(&data2).unwrap();

        let mut ptr = DataPtr::open(&config).unwrap();
        ptr.record_install(&install1, &data1);
        ptr.record_install(&install2, &data2);

        ptr.unify_to(&data1);

        assert_eq!(ptr.lookup_install(&install1), Some(data1.clone()));
        assert_eq!(ptr.lookup_install(&install2), Some(data1.clone()));
        assert_eq!(ptr.recent(), Some(data1));
        assert!(
            !matches!(
                ptr.discover(&install1).unwrap(),
                Discovery::MultiInstallConflict { .. }
            ),
            "统一后不应再冲突"
        );
    }

    // ------------------------------------------------------------------------
    // 迁移
    // ------------------------------------------------------------------------

    #[test]
    fn migrate_copies_and_switches_pointer() {
        let (_d, config, install) = setup();
        let src = install.join("data");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("app.db"), b"db-content").unwrap();
        fs::write(src.join("sub").join("f.txt"), b"x").unwrap();

        let dst = install.parent().unwrap().join("new_install").join("data");

        let mut ptr = DataPtr::open(&config).unwrap();
        ptr.migrate(&src, &dst).unwrap();

        assert!(dst.join("app.db").exists(), "应复制文件");
        assert!(dst.join("sub").join("f.txt").exists(), "应复制子目录");
        assert_eq!(ptr.recent(), Some(dst), "应切换指针");
    }

    /// 目标已有方寸阁数据 → 冲突，**不得自动合并**。
    #[test]
    fn migrate_to_dir_with_existing_data_conflicts() {
        let (_d, config, install) = setup();
        let src = install.join("data");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("app.db"), b"src").unwrap();

        let dst = install.parent().unwrap().join("target").join("data");
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("app.db"), b"dst").unwrap();

        let mut ptr = DataPtr::open(&config).unwrap();
        let r = ptr.migrate(&src, &dst);

        assert!(
            matches!(r, Err(DataPtrError::TargetHasData(_))),
            "目标已有数据必须报冲突：{r:?}"
        );
        // 目标内容未被改动
        assert_eq!(fs::read(dst.join("app.db")).unwrap(), b"dst");
    }

    #[test]
    fn migrate_from_missing_source_errors() {
        let (_d, config, install) = setup();
        let mut ptr = DataPtr::open(&config).unwrap();
        let r = ptr.migrate(
            &install.join("nonexistent"),
            &install.parent().unwrap().join("d"),
        );
        assert!(
            matches!(r, Err(DataPtrError::DataDirUnavailable(_))),
            "{r:?}"
        );
    }

    // ------------------------------------------------------------------------
    // has_fangcunge_data
    // ------------------------------------------------------------------------

    #[test]
    fn detects_fangcunge_data() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!has_fangcunge_data(dir.path()), "空目录不算");

        fs::write(dir.path().join("app.db"), b"x").unwrap();
        assert!(has_fangcunge_data(dir.path()), "含 app.db 应识别");
    }

    #[test]
    fn detects_lock_file_as_data() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".fangcunge.lock"), b"{}").unwrap();
        assert!(has_fangcunge_data(dir.path()));
    }

    #[test]
    fn detects_any_db_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("other.db"), b"x").unwrap();
        assert!(has_fangcunge_data(dir.path()));
    }

    #[test]
    fn non_data_dir_not_detected() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("readme.txt"), b"x").unwrap();
        assert!(!has_fangcunge_data(dir.path()));
    }

    // ------------------------------------------------------------------------
    // 序列化
    // ------------------------------------------------------------------------

    #[test]
    fn config_serializes_with_defaults() {
        let cfg = DataPtrConfig::default();
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains("install_map"));
        assert!(json.contains("recent_data_dir"));

        let back: DataPtrConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back, cfg);
    }

    #[test]
    fn dir_locations_roundtrip() {
        let dirs = DirLocations {
            export_dir: Some(r"D:\out".to_string()),
            backup_dir: None,
            log_dir: Some(r"D:\logs".to_string()),
            rollback_dir: None,
            sync_dir: None,
        };
        let json = serde_json::to_string(&dirs).unwrap();
        let back: DirLocations = serde_json::from_str(&json).unwrap();
        assert_eq!(back, dirs);
    }
}
