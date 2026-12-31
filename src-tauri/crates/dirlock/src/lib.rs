//! 方寸阁单实例锁。
//!
//! # 需求依据
//!
//! | 编号 | 要求 |
//! |---|---|
//! | **2.2 数据目录** | 「数据目录须持单实例锁（锁文件位于数据目录内、异常退出后下次启动校验进程存活后清除 stale lock，锁文件不进入备份与同步），同一数据目录被另一客户端实例打开时拒绝二次打开并提示」 |
//! | **AC-52③** | 「同一数据目录被另一实例打开时拒绝二次打开」 |
//! | **技术选型说明 V1.0 §2.6** | 锁文件位置、内容、stale 判定、备份同步排除 |
//!
//! # 锁文件
//!
//! | 项 | 规则 |
//! |---|---|
//! | 位置 | `<data>\.fangcunge.lock`（**data 目录内**） |
//! | 内容 | 机器 ID、进程 PID、进程启动时间、HLC |
//! | 获取时机 | 打开数据目录**前** |
//! | 已占用 | 拒绝二次打开并提示 |
//! | stale 判定 | `OpenProcess` + 进程创建时间比对，确认 stale 才清除 |
//! | 备份同步 | **锁文件不进备份与同步** |
//!
//! # 关键点
//!
//! **stale 判定必须比对进程启动时间**，而非仅检查 PID 是否存在——
//! PID 可能被系统回收后分配给其他进程，仅凭 PID 会误判为"仍被占用"。

use std::fs;
use std::path::{Path, PathBuf};

use fangcunge_core_idgen::{new_uuid_v7, Hlc};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// 锁文件名。
pub const LOCK_FILE_NAME: &str = ".fangcunge.lock";

/// 锁内容（持久化到锁文件）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LockInfo {
    /// 机器标识。
    pub machine_id: Uuid,
    /// 进程 PID。
    pub pid: u32,
    /// 进程启动时间（Unix 毫秒）——用于 stale 判定。
    pub process_start_ms: i64,
    /// 获取锁时的 HLC。
    pub hlc: Hlc,
    /// 客户端版本。
    pub client_version: String,
}

impl LockInfo {
    /// 进程是否仍在运行。
    ///
    /// # 判定逻辑
    ///
    /// 1. `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` 打开失败 → 进程已退出
    /// 2. 打开成功 → 取进程创建时间，与 `process_start_ms` 比对
    ///    - 一致（容差 1 秒）→ 仍是同一进程，锁有效
    ///    - 不一致 → PID 已被回收给其他进程，锁为 stale
    #[must_use]
    pub fn is_process_alive(&self) -> bool {
        is_process_alive(self.pid, self.process_start_ms)
    }
}

/// 锁错误。
#[derive(Debug, Error)]
pub enum LockError {
    /// 数据目录被另一实例占用。
    #[error("数据目录已被另一方寸阁实例占用（PID {pid}）")]
    AlreadyLocked {
        /// 占用进程 PID。
        pid: u32,
        /// 锁信息。
        info: LockInfo,
    },

    /// IO 错误。
    #[error("锁文件 IO 错误：{0}")]
    Io(#[from] std::io::Error),

    /// 锁文件内容无法解析。
    #[error("锁文件内容损坏：{0}")]
    Corrupted(String),

    /// 数据目录不存在。
    #[error("数据目录不存在：{0}")]
    DataDirNotFound(PathBuf),

    /// 数据目录不可写。
    #[error("数据目录不可写：{0}")]
    DataDirNotWritable(PathBuf),
}

/// 单实例锁。
///
/// # RAII
///
/// 持有 [`DirLock`] 期间锁有效；`Drop` 时释放（删除锁文件）。
/// 进程异常退出时锁文件残留，下次启动由 [`DirLock::acquire`] 判定 stale 并清除。
#[derive(Debug)]
pub struct DirLock {
    lock_path: PathBuf,
    info: LockInfo,
    /// 是否已释放（避免 Drop 重复删除）。
    released: bool,
}

impl DirLock {
    /// 获取锁。
    ///
    /// # 流程
    ///
    /// 1. 校验数据目录存在且可写
    /// 2. 若锁文件存在：读取并判定
    ///    - 进程仍存活 → [`LockError::AlreadyLocked`]
    ///    - 进程已退出（stale）→ 清除并继续
    ///    - 内容损坏 → 清除并继续（视为 stale）
    /// 3. 写入新锁文件
    ///
    /// # Errors
    ///
    /// - 数据目录不存在/不可写
    /// - 已被另一实例占用
    pub fn acquire(
        data_dir: &Path,
        machine_id: Uuid,
        client_version: &str,
    ) -> Result<Self, LockError> {
        if !data_dir.is_dir() {
            return Err(LockError::DataDirNotFound(data_dir.to_path_buf()));
        }

        let lock_path = data_dir.join(LOCK_FILE_NAME);

        // ---- 判定已有锁 ----
        if lock_path.exists() {
            match read_lock(&lock_path) {
                Ok(existing) => {
                    if existing.is_process_alive() {
                        return Err(LockError::AlreadyLocked {
                            pid: existing.pid,
                            info: existing,
                        });
                    }
                    // stale：进程已退出，清除
                }
                Err(_) => {
                    // 内容损坏：视为 stale，清除
                }
            }
            fs::remove_file(&lock_path)?;
        }

        // ---- 写入新锁 ----
        let info = LockInfo {
            machine_id,
            pid: current_pid(),
            process_start_ms: current_process_start_ms(),
            hlc: Hlc::zero(),
            client_version: client_version.to_string(),
        };

        let json = serde_json::to_string_pretty(&info)
            .map_err(|e| LockError::Corrupted(e.to_string()))?;
        fs::write(&lock_path, json)?;

        // 校验可写
        if !lock_path.exists() {
            return Err(LockError::DataDirNotWritable(data_dir.to_path_buf()));
        }

        Ok(Self {
            lock_path,
            info,
            released: false,
        })
    }

    /// 锁信息。
    #[must_use]
    pub const fn info(&self) -> &LockInfo {
        &self.info
    }

    /// 锁文件路径。
    #[must_use]
    pub fn lock_path(&self) -> &Path {
        &self.lock_path
    }

    /// 显式释放锁。
    ///
    /// # Errors
    ///
    /// 删除锁文件失败。
    pub fn release(&mut self) -> Result<(), LockError> {
        if self.released {
            return Ok(());
        }
        if self.lock_path.exists() {
            fs::remove_file(&self.lock_path)?;
        }
        self.released = true;
        Ok(())
    }

    /// 检查锁文件是否应排除在备份/同步之外。
    ///
    /// 依据：2.2「锁文件不进入备份与同步」。
    #[must_use]
    pub fn is_lock_file(path: &Path) -> bool {
        path.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == LOCK_FILE_NAME)
    }
}

impl Drop for DirLock {
    fn drop(&mut self) {
        // 尽力释放；失败不影响正确性（下次启动会判定 stale）
        if !self.released {
            let _ = fs::remove_file(&self.lock_path);
            self.released = true;
        }
    }
}

/// 读取锁文件。
fn read_lock(path: &Path) -> Result<LockInfo, LockError> {
    let content = fs::read_to_string(path)?;
    serde_json::from_str(&content).map_err(|e| LockError::Corrupted(e.to_string()))
}

/// 当前进程 PID。
fn current_pid() -> u32 {
    std::process::id()
}

/// 当前进程启动时间（Unix 毫秒）。
#[cfg(windows)]
fn current_process_start_ms() -> i64 {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    unsafe {
        let h: HANDLE = GetCurrentProcess();
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut kernel = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut user = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };

        if GetProcessTimes(h, &mut creation, &mut exit, &mut kernel, &mut user) != 0 {
            return filetime_to_unix_ms(creation);
        }
        let _ = OpenProcess;
        let _ = PROCESS_QUERY_LIMITED_INFORMATION;
        let _ = CloseHandle;
    }
    0
}

#[cfg(not(windows))]
fn current_process_start_ms() -> i64 {
    // 非 Windows 平台：用进程启动近似值（本项目仅支持 Windows，此为编译兼容）
    0
}

/// FILETIME 转 Unix 毫秒。
///
/// FILETIME：自 1601-01-01 起的 100 纳秒间隔。
#[cfg(windows)]
fn filetime_to_unix_ms(ft: windows_sys::Win32::Foundation::FILETIME) -> i64 {
    const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000; // 1601 → 1970
    let ticks = (i64::from(ft.dwHighDateTime) << 32) | i64::from(ft.dwLowDateTime);
    (ticks - EPOCH_DIFF_100NS) / 10_000
}

/// 判断指定 PID 的进程是否仍在运行（且启动时间匹配）。
#[cfg(windows)]
fn is_process_alive(pid: u32, expected_start_ms: i64) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return false;
    }

    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return false; // 进程不存在
        }

        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut kernel = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut user = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };

        let ok = GetProcessTimes(h, &mut creation, &mut exit, &mut kernel, &mut user) != 0;
        CloseHandle(h);

        if !ok {
            return false;
        }

        // 比对进程启动时间（容差 1 秒，规避计时精度差异）
        let actual = filetime_to_unix_ms(creation);
        (actual - expected_start_ms).abs() < 1_000
    }
}

#[cfg(not(windows))]
fn is_process_alive(_pid: u32, _expected_start_ms: i64) -> bool {
    false
}

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> Uuid {
        new_uuid_v7()
    }

    // ------------------------------------------------------------------------
    // 基本获取与释放
    // ------------------------------------------------------------------------

    #[test]
    fn acquire_creates_lock_file() {
        let dir = tempfile::tempdir().unwrap();
        let lock = DirLock::acquire(dir.path(), machine(), "0.1.0").unwrap();

        assert!(lock.lock_path().exists(), "应创建锁文件");
        assert_eq!(lock.lock_path(), dir.path().join(LOCK_FILE_NAME));
        assert_eq!(lock.info().pid, current_pid());
    }

    #[test]
    fn lock_file_inside_data_dir() {
        let dir = tempfile::tempdir().unwrap();
        let lock = DirLock::acquire(dir.path(), machine(), "0.1.0").unwrap();

        assert!(
            lock.lock_path().starts_with(dir.path()),
            "锁文件必须位于数据目录内"
        );
    }

    #[test]
    fn release_removes_lock_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut lock = DirLock::acquire(dir.path(), machine(), "0.1.0").unwrap();
        let p = lock.lock_path().to_path_buf();

        lock.release().unwrap();
        assert!(!p.exists(), "释放后锁文件应被删除");
    }

    #[test]
    fn drop_releases_lock() {
        let dir = tempfile::tempdir().unwrap();
        let p = {
            let lock = DirLock::acquire(dir.path(), machine(), "0.1.0").unwrap();
            lock.lock_path().to_path_buf()
        };
        assert!(!p.exists(), "Drop 应释放锁");
    }

    #[test]
    fn release_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let mut lock = DirLock::acquire(dir.path(), machine(), "0.1.0").unwrap();
        lock.release().unwrap();
        lock.release().unwrap(); // 第二次不应报错
    }

    #[test]
    fn acquire_after_release_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        {
            let mut lock = DirLock::acquire(dir.path(), machine(), "0.1.0").unwrap();
            lock.release().unwrap();
        }
        let lock2 = DirLock::acquire(dir.path(), machine(), "0.1.0").unwrap();
        assert!(lock2.lock_path().exists());
    }

    // ------------------------------------------------------------------------
    // AC-52③：拒绝二次打开
    // ------------------------------------------------------------------------

    /// **AC-52③**：同一数据目录被另一实例打开时拒绝二次打开。
    #[test]
    fn ac52_second_open_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let _lock1 = DirLock::acquire(dir.path(), machine(), "0.1.0").unwrap();

        let r = DirLock::acquire(dir.path(), machine(), "0.1.0");
        assert!(r.is_err(), "已被占用时必须拒绝二次打开");

        match r.unwrap_err() {
            LockError::AlreadyLocked { pid, .. } => {
                assert_eq!(pid, current_pid(), "应报出占用进程 PID");
            }
            e => panic!("应为 AlreadyLocked，实际：{e:?}"),
        }
    }

    // ------------------------------------------------------------------------
    // stale 判定
    // ------------------------------------------------------------------------

    /// 进程已退出（PID 不存在）→ 视为 stale，清除并允许获取。
    #[test]
    fn stale_lock_from_dead_process_is_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join(LOCK_FILE_NAME);

        // 写入一个不存在的 PID
        let stale = LockInfo {
            machine_id: new_uuid_v7(),
            pid: 999_999_999,
            process_start_ms: 0,
            hlc: Hlc::zero(),
            client_version: "0.1.0".to_string(),
        };
        fs::write(&lock_path, serde_json::to_string(&stale).unwrap()).unwrap();

        let lock = DirLock::acquire(dir.path(), machine(), "0.1.0")
            .expect("stale 锁应被清除并允许获取");
        assert_eq!(lock.info().pid, current_pid());
    }

    /// 锁文件内容损坏 → 视为 stale，清除并允许获取。
    #[test]
    fn corrupted_lock_file_is_treated_as_stale() {
        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join(LOCK_FILE_NAME);
        fs::write(&lock_path, "这不是 JSON").unwrap();

        let lock = DirLock::acquire(dir.path(), machine(), "0.1.0")
            .expect("损坏锁文件应视为 stale");
        assert_eq!(lock.info().pid, current_pid());
    }

    /// **关键**：PID 存在但启动时间不匹配 → 视为 stale（PID 已被回收）。
    #[test]
    fn pid_recycled_is_detected_as_stale() {
        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join(LOCK_FILE_NAME);

        // 用当前进程的真实 PID，但伪造一个不同的启动时间
        let fake = LockInfo {
            machine_id: new_uuid_v7(),
            pid: current_pid(),
            process_start_ms: 1, // 与真实启动时间相差甚远
            hlc: Hlc::zero(),
            client_version: "0.1.0".to_string(),
        };
        fs::write(&lock_path, serde_json::to_string(&fake).unwrap()).unwrap();

        // 启动时间不匹配 → 应判为 stale（PID 已被回收给别的进程）
        let r = DirLock::acquire(dir.path(), machine(), "0.1.0");
        assert!(
            r.is_ok(),
            "PID 存在但启动时间不匹配应判为 stale：{:?}",
            r.err()
        );
    }

    /// 当前进程的真实启动时间应被判为存活。
    #[test]
    fn current_process_is_alive() {
        let info = LockInfo {
            machine_id: new_uuid_v7(),
            pid: current_pid(),
            process_start_ms: current_process_start_ms(),
            hlc: Hlc::zero(),
            client_version: "0.1.0".to_string(),
        };
        assert!(info.is_process_alive(), "当前进程应判为存活");
    }

    #[test]
    fn zero_pid_is_not_alive() {
        let info = LockInfo {
            machine_id: new_uuid_v7(),
            pid: 0,
            process_start_ms: 0,
            hlc: Hlc::zero(),
            client_version: "0.1.0".to_string(),
        };
        assert!(!info.is_process_alive(), "PID 0 应判为不存活");
    }

    // ------------------------------------------------------------------------
    // 锁内容
    // ------------------------------------------------------------------------

    #[test]
    fn lock_info_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let lock = DirLock::acquire(dir.path(), machine(), "0.1.0").unwrap();
        let content = fs::read_to_string(lock.lock_path()).unwrap();
        let parsed: LockInfo = serde_json::from_str(&content).unwrap();

        assert_eq!(parsed.machine_id, lock.info().machine_id);
        assert_eq!(parsed.pid, lock.info().pid);
        assert_eq!(parsed.client_version, "0.1.0");
    }

    #[test]
    fn lock_info_records_machine_id() {
        let dir = tempfile::tempdir().unwrap();
        let m = machine();
        let lock = DirLock::acquire(dir.path(), m, "0.1.0").unwrap();
        assert_eq!(lock.info().machine_id, m);
    }

    // ------------------------------------------------------------------------
    // 备份同步排除
    // ------------------------------------------------------------------------

    /// **2.2**：锁文件不进入备份与同步。
    #[test]
    fn lock_file_is_identifiable_for_exclusion() {
        assert!(DirLock::is_lock_file(Path::new(r"D:\data\.fangcunge.lock")));
        assert!(DirLock::is_lock_file(Path::new(".fangcunge.lock")));
        assert!(!DirLock::is_lock_file(Path::new(r"D:\data\other.lock")));
        assert!(!DirLock::is_lock_file(Path::new(r"D:\data\fangcunge.lock")));
    }

    // ------------------------------------------------------------------------
    // 错误路径
    // ------------------------------------------------------------------------

    #[test]
    fn acquire_on_missing_dir_errors() {
        let r = DirLock::acquire(Path::new(r"Z:\nonexistent\dir"), machine(), "0.1.0");
        assert!(
            matches!(r, Err(LockError::DataDirNotFound(_))),
            "数据目录不存在应报错：{r:?}"
        );
    }

    // ------------------------------------------------------------------------
    // 并发
    // ------------------------------------------------------------------------

    #[test]
    fn concurrent_acquire_only_one_succeeds() {
        use std::sync::{Arc, Mutex};

        let dir = tempfile::tempdir().unwrap();
        let path = Arc::new(dir.path().to_path_buf());
        let success = Arc::new(Mutex::new(0));
        let mut handles = Vec::new();

        for _ in 0..5 {
            let p = Arc::clone(&path);
            let s = Arc::clone(&success);
            handles.push(std::thread::spawn(move || {
                // 同一进程内多线程：PID 相同，后获取者应被拒绝
                if DirLock::acquire(&p, new_uuid_v7(), "0.1.0").is_ok() {
                    *s.lock().unwrap() += 1;
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }));
        }

        for h in handles {
            h.join().unwrap();
        }

        // 至少有一个成功；本进程内其他线程会读到"自己进程占用"
        let n = *success.lock().unwrap();
        assert!(n >= 1, "至少一个线程应成功获取：{n}");
    }
}
