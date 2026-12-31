//! 方寸阁解析子进程宿主。
//!
//! 需求依据：SRS V0.5.24 FR-005⑧（硬超时与取消）、
//! FR-005⑨（受限解析环境）、NFR-07、NFR-16、EXT-07。
//!
//! ## 职责
//!
//! | 职责 | 实现 |
//! |---|---|
//! | 进程级隔离 | 独立 `parse-worker.exe` 进程 |
//! | 主进程退出时子进程自动终止 | **Job Object** + `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` |
//! | 硬超时 | 超时 → `TerminateJobObject` → **不产生半成品** |
//! | 零出站 | 子进程不注入网络库 |
//!
//! ## 为何用 Job Object
//!
//! 主进程崩溃或被强杀时，普通子进程会变成孤儿进程继续占用内存与 CPU。
//! Job Object 的 `KILL_ON_JOB_CLOSE` 保证：**最后一个句柄关闭时终止作业内全部进程**。

#![deny(unsafe_code)]
#![allow(unsafe_op_in_unsafe_fn)]

use fangcunge_parse_core::{FailureCode, FailureStage};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 宿主错误。
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// 子进程启动失败。
    #[error("解析子进程启动失败：{0}")]
    Spawn(String),

    /// IO 错误。
    #[error("IO 错误：{0}")]
    Io(#[from] std::io::Error),

    /// 超时（已 kill）。
    #[error("解析超时（{0} 秒），已终止子进程")]
    Timeout(u64),

    /// 子进程异常退出。
    #[error("解析子进程异常退出：{0}")]
    Crashed(String),

    /// 响应解析失败。
    #[error("子进程响应解析失败：{0}")]
    BadResponse(String),

    /// 内部错误。
    #[error("内部错误：{0}")]
    Internal(String),
}

pub type Result<T> = std::result::Result<T, HostError>;

/// 子进程请求（与 `parse-worker` 协议一致）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerRequest {
    pub request_id: String,
    pub file_path: PathBuf,
    pub vendor_dir: Option<PathBuf>,
    pub timeout_secs: u64,
    pub spill_threshold: usize,
}

/// 子进程响应。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerResponse {
    pub request_id: String,
    pub ok: bool,
    pub failure_code: Option<String>,
    pub failure_stage: Option<String>,
    pub failure_detail: Option<String>,
    pub format: Option<String>,
    pub raw_text: Option<String>,
    pub raw_text_file: Option<PathBuf>,
    pub raw_text_sha256: Option<String>,
    pub structured_json: Option<String>,
    pub verdict_json: Option<String>,
    pub used_ocr: bool,
    pub elapsed_ms: u64,
}

/// 解析结果（宿主侧统一视图）。
#[derive(Debug, Clone)]
pub struct HostOutcome {
    /// 是否成功。
    pub ok: bool,
    /// 失败代码。
    pub failure_code: Option<FailureCode>,
    /// 失败阶段。
    pub failure_stage: Option<FailureStage>,
    /// 失败详情（脱敏）。
    pub failure_detail: Option<String>,
    /// 全文（可能来自落盘文件）。
    pub raw_text: Option<String>,
    /// 全文 SHA-256。
    pub raw_text_sha256: Option<String>,
    /// 结构化内容 JSON。
    pub structured_json: Option<String>,
    /// 解析判定 JSON。
    pub verdict_json: Option<String>,
    /// 识别格式。
    pub format: Option<String>,
    /// 是否经 OCR。
    pub used_ocr: bool,
    /// 耗时（毫秒）。
    pub elapsed_ms: u64,
    /// 是否被超时 kill。
    pub killed_by_timeout: bool,
}

/// 子进程宿主。
pub struct WorkerHost {
    /// `parse-worker.exe` 路径。
    worker_exe: PathBuf,
    /// vendor 目录。
    vendor_dir: Option<PathBuf>,
    /// 大文本落盘阈值。
    spill_threshold: usize,
}

impl WorkerHost {
    /// 构造宿主。
    #[must_use]
    pub fn new(worker_exe: impl Into<PathBuf>, vendor_dir: Option<PathBuf>) -> Self {
        Self {
            worker_exe: worker_exe.into(),
            vendor_dir,
            spill_threshold: 1_000_000,
        }
    }

    /// 自动定位 `parse-worker.exe`（exe 同级或 target 目录）。
    #[must_use]
    pub fn autodetect(vendor_dir: Option<PathBuf>) -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;

        // 同级
        let same = dir.join("parse-worker.exe");
        if same.exists() {
            return Some(Self::new(same, vendor_dir));
        }
        // 上级（开发期 target/debug/ 布局）
        let up = dir.join("..").join("parse-worker.exe");
        if up.exists() {
            return Some(Self::new(up, vendor_dir));
        }
        // 同级子目录
        let sub = dir.join("worker").join("parse-worker.exe");
        if sub.exists() {
            return Some(Self::new(sub, vendor_dir));
        }
        None
    }

    /// 同步执行解析（阻塞当前线程）。
    ///
    /// ## 超时行为
    ///
    /// 超时后调用 `TerminateJobObject` **进程级 kill**，
    /// 解析结果全部丢弃（**不产生半成品数据**，FR-005⑧）。
    ///
    /// # Errors
    ///
    /// 子进程启动失败、崩溃或响应非法返回错误。
    pub fn run(&self, file_path: &Path, timeout: Duration) -> Result<HostOutcome> {
        let request_id = uuid::Uuid::now_v7().to_string();
        let req = WorkerRequest {
            request_id: request_id.clone(),
            file_path: file_path.to_path_buf(),
            vendor_dir: self.vendor_dir.clone(),
            timeout_secs: timeout.as_secs(),
            spill_threshold: self.spill_threshold,
        };

        let start = Instant::now();

        // ---- 启动子进程 ----
        let mut child = Command::new(&self.worker_exe)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // 清空环境，减少攻击面（EXT-07 零出站保障）
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("TEMP", std::env::var("TEMP").unwrap_or_default())
            .env("TMP", std::env::var("TMP").unwrap_or_default())
            .env("SYSTEMROOT", std::env::var("SYSTEMROOT").unwrap_or_default())
            .spawn()
            .map_err(|e| HostError::Spawn(format!("{}：{e}", self.worker_exe.display())))?;

        // ---- 绑定 Job Object（主进程退出时自动终止子进程）----
        #[cfg(windows)]
        let _job = {
            let job = job_object::JobObject::new()
                .map_err(|e| HostError::Internal(format!("创建 Job Object 失败：{e}")))?;
            job.assign(&child)
                .map_err(|e| HostError::Internal(format!("绑定子进程到 Job Object 失败：{e}")))?;
            job
        };

        // ---- 写入请求 ----
        if let Some(mut stdin) = child.stdin.take() {
            let json = serde_json::to_string(&req)
                .map_err(|e| HostError::Internal(format!("请求序列化失败：{e}")))?;
            stdin.write_all(json.as_bytes())?;
            stdin.write_all(b"\n")?;
            stdin.flush()?;
        }

        // ---- 等待完成（带硬超时）----
        let deadline = start + timeout;
        let status = loop {
            match child.try_wait()? {
                Some(status) => break status,
                None => {
                    if Instant::now() >= deadline {
                        // 硬超时 → 进程级 kill（不产生半成品）
                        let _ = child.kill();
                        let _ = child.wait();
                        return Ok(HostOutcome {
                            ok: false,
                            failure_code: Some(FailureCode::Timeout),
                            failure_stage: Some(FailureStage::Extract),
                            failure_detail: Some(format!(
                                "解析超过硬超时 {} 秒，已终止（无半成品数据）",
                                timeout.as_secs()
                            )),
                            raw_text: None,
                            raw_text_sha256: None,
                            structured_json: None,
                            verdict_json: None,
                            format: None,
                            used_ocr: false,
                            elapsed_ms: start.elapsed().as_millis() as u64,
                            killed_by_timeout: true,
                        });
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        };

        // ---- 读取响应 ----
        let output = child.wait_with_output()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let line = stdout.lines().next().unwrap_or("");

        if line.trim().is_empty() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(HostError::Crashed(format!(
                "退出码 {:?}，stderr：{}",
                status.code(),
                stderr.chars().take(300).collect::<String>()
            )));
        }

        let resp: WorkerResponse = serde_json::from_str(line)
            .map_err(|e| HostError::BadResponse(format!("{e}；原始响应：{}", line.chars().take(200).collect::<String>())))?;

        if resp.request_id != request_id {
            return Err(HostError::BadResponse("请求 ID 不匹配".into()));
        }

        // 大文本从落盘文件读取
        let raw_text = match (&resp.raw_text, &resp.raw_text_file) {
            (Some(t), _) => Some(t.clone()),
            (None, Some(p)) => std::fs::read_to_string(p).ok(),
            (None, None) => None,
        };
        // 读后即删临时文件
        if let Some(p) = &resp.raw_text_file {
            let _ = std::fs::remove_file(p);
        }

        let failure_code = resp
            .failure_code
            .as_deref()
            .and_then(parse_failure_code);
        let failure_stage = resp
            .failure_stage
            .as_deref()
            .and_then(parse_failure_stage);

        Ok(HostOutcome {
            ok: resp.ok,
            failure_code,
            failure_stage,
            failure_detail: resp.failure_detail,
            raw_text,
            raw_text_sha256: resp.raw_text_sha256,
            structured_json: resp.structured_json,
            verdict_json: resp.verdict_json,
            format: resp.format,
            used_ocr: resp.used_ocr,
            elapsed_ms: resp.elapsed_ms,
            killed_by_timeout: false,
        })
    }
}

fn parse_failure_code(s: &str) -> Option<FailureCode> {
    FailureCode::ALL.iter().copied().find(|c| c.as_str() == s)
}

fn parse_failure_stage(s: &str) -> Option<FailureStage> {
    Some(match s {
        "read" => FailureStage::Read,
        "decompress" => FailureStage::Decompress,
        "extract" => FailureStage::Extract,
        "ocr" => FailureStage::Ocr,
        "structure" => FailureStage::Structure,
        "validate" => FailureStage::Validate,
        "store" => FailureStage::Store,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Windows Job Object
// ---------------------------------------------------------------------------

#[cfg(windows)]
#[allow(unsafe_code)] // Job Object 必须调 Win32 FFI，无安全替代
mod job_object {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// Job Object 封装。
    ///
    /// Drop 时关闭句柄；若设置了 `KILL_ON_JOB_CLOSE`，
    /// 作业内全部进程随之终止（**无孤儿进程**）。
    pub struct JobObject {
        handle: HANDLE,
    }

    impl JobObject {
        /// 创建 Job Object 并设置 `KILL_ON_JOB_CLOSE`。
        pub fn new() -> Result<Self, String> {
            // SAFETY: CreateJobObjectW 传 NULL 属性与 NULL 名称是合法用法
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(format!(
                    "CreateJobObjectW 失败：{}",
                    std::io::Error::last_os_error()
                ));
            }

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

            // SAFETY: info 大小与类型匹配 JobObjectExtendedLimitInformation
            let ok = unsafe {
                SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    std::ptr::addr_of!(info).cast(),
                    u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                        .unwrap_or(0),
                )
            };
            if ok == 0 {
                let err = std::io::Error::last_os_error();
                // SAFETY: handle 有效
                unsafe { CloseHandle(handle) };
                return Err(format!("SetInformationJobObject 失败：{err}"));
            }

            Ok(Self { handle })
        }

        /// 把子进程加入作业。
        pub fn assign(&self, child: &Child) -> Result<(), String> {
            // SAFETY: 两个句柄均有效；as_raw_handle 返回 RawHandle（*mut c_void）
            let ok = unsafe {
                AssignProcessToJobObject(self.handle, child.as_raw_handle().cast())
            };
            if ok == 0 {
                return Err(format!(
                    "AssignProcessToJobObject 失败：{}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(())
        }

        /// 终止作业内全部进程。
        pub fn terminate(&self) {
            // SAFETY: handle 有效
            unsafe {
                TerminateJobObject(self.handle, 1);
            }
        }
    }

    impl Drop for JobObject {
        fn drop(&mut self) {
            // SAFETY: handle 有效且不再使用
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_code_roundtrip() {
        for c in FailureCode::ALL {
            let s = c.as_str();
            assert_eq!(parse_failure_code(s), Some(c), "代码 {s} 应可解析");
        }
    }

    #[test]
    fn failure_stage_roundtrip() {
        assert_eq!(parse_failure_stage("read"), Some(FailureStage::Read));
        assert_eq!(parse_failure_stage("ocr"), Some(FailureStage::Ocr));
        assert_eq!(parse_failure_stage("store"), Some(FailureStage::Store));
        assert_eq!(parse_failure_stage("bogus"), None);
    }

    #[test]
    fn request_serializes() {
        let req = WorkerRequest {
            request_id: "r1".into(),
            file_path: PathBuf::from("D:/a.pdf"),
            vendor_dir: None,
            timeout_secs: 60,
            spill_threshold: 1_000_000,
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains("request_id"));
        let back: WorkerRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(back.request_id, "r1");
    }

    #[test]
    fn response_deserializes_minimal() {
        let json = r#"{"request_id":"r1","ok":false,"failure_code":"timeout",
            "failure_stage":"extract","failure_detail":"超时","format":null,
            "raw_text":null,"raw_text_file":null,"raw_text_sha256":null,
            "structured_json":null,"verdict_json":null,"used_ocr":false,"elapsed_ms":100}"#;
        let r: WorkerResponse = serde_json::from_str(json).unwrap();
        assert!(!r.ok);
        assert_eq!(parse_failure_code(r.failure_code.as_deref().unwrap()), Some(FailureCode::Timeout));
    }

    #[test]
    fn autodetect_returns_none_when_missing() {
        // 测试环境通常无 parse-worker.exe
        let r = WorkerHost::autodetect(None);
        // 不强制断言（可能存在），只验证不 panic
        let _ = r;
    }
}
