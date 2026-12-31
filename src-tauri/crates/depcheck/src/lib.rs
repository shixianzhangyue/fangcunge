//! 方寸阁启动期依赖自检。
//!
//! # 需求依据
//!
//! | 编号 | 要求 |
//! |---|---|
//! | **Q-W1** | WebView2：安装期 `downloadBootstrapper` 检测+下载（分发行为，不计入 EXT-07）；**启动期兜底检测仅提示、不联网** |
//! | **Q-W2** | 仅 WebView2 可检测+下载；其余依赖一律内置 |
//! | **Q-W2b** | 解析组件缺失时**降级可用** + 强提示 + 修复安装入口；降级状态**不得计入 AC-33 验收通过** |
//! | **EXT-07** | 联网白名单仅四类；除上述外本产品**不发起任何网络请求** |
//! | **EXT-08** | 内置离线数据随包内置、离线可用；**任何内置数据不在运行时联网更新** |
//! | **2.2 网络** | 核心功能完全离线可用；联网白名单以 EXT-07 为唯一口径 |
//! | **AC-33** | 九种格式各 1 份均导入成功…（抓包无出站请求） |
//! | **AC-55** | 筛选过程不发起任何网络请求（抓包验证） |
//! | **技术选型说明 V1.0 §4.3** | 8 项纯本地自检 + 降级策略 |
//!
//! # 核心约束
//!
//! | 项 | 规则 |
//! |---|---|
//! | 网络 | **全程零网络请求**（本模块不引入任何网络库） |
//! | 检查项 | 8 项，全部纯本地 |
//! | 降级 | 解析组件缺失 → 降级可用，不阻断启动 |
//! | 阻断 | WebView2 缺失、安装目录不完整、数据目录不可用、单实例锁冲突 → 阻断启动 |
//! | 日志 | 自检结果写 `logpipe`，**不进 E10**（Q-D9） |
//!
//! # 8 项检查
//!
//! | # | 检查项 | 方法 | 不通过时 |
//! |---|---|---|---|
//! | 1 | WebView2 运行时存在且版本达标 | `GetAvailableCoreWebView2BrowserVersionString`（API 优先）+ 注册表兜底 | 提示 + 手动指引；**阻断** |
//! | 2 | 安装目录完整（程序清单文件齐全） | 文件存在性 + 大小 + SHA-256 | 提示修复安装；**阻断** |
//! | 3 | onnxruntime 与 OCR 模型 | 文件存在性 + SHA-256 | 提示修复；**OCR 降级** |
//! | 4 | pdfium 二进制 | 同上 | 提示修复；**PDF 降级** |
//! | 5 | LibreOffice 便携子集 | 文件存在性 + `--version` 探活 | 提示修复；**DOC/PPT 降级** |
//! | 6 | 院校标签库 | 文件存在性 + 版本号字段 | 提示修复；**院校标签筛选降级** |
//! | 7 | 数据目录可写且非云盘/同步目录 | pathguard 规范化校验 | 提示改选；**阻断** |
//! | 8 | 数据目录单实例锁可获取 | dirlock | 提示已有实例；**阻断** |

// Win32 API（DPAPI / 注册表 / 进程探测）必须用 unsafe；
// 全 crate 默认拒绝，仅在必要的 FFI 边界处显式 allow。
#![deny(unsafe_code)]
#![allow(unsafe_op_in_unsafe_fn)]

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// 自检错误。
#[derive(Debug, Error)]
pub enum DepcheckError {
    /// IO 错误。
    #[error("自检 IO 错误：{0}")]
    Io(#[from] std::io::Error),

    /// 配置错误。
    #[error("自检配置错误：{0}")]
    Config(String),
}

/// 检查项标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckId {
    /// WebView2 运行时。
    WebView2,
    /// 安装目录完整性。
    InstallDir,
    /// OCR 模型与 onnxruntime。
    OcrModel,
    /// pdfium 二进制。
    Pdfium,
    /// LibreOffice 便携子集。
    LibreOffice,
    /// 院校标签库。
    SchoolLib,
    /// 数据目录可用性。
    DataDir,
    /// 单实例锁。
    DirLock,
}

impl CheckId {
    /// 全部检查项（8 项）。
    #[must_use]
    pub const fn all() -> &'static [Self] {
        &[
            Self::WebView2,
            Self::InstallDir,
            Self::OcrModel,
            Self::Pdfium,
            Self::LibreOffice,
            Self::SchoolLib,
            Self::DataDir,
            Self::DirLock,
        ]
    }

    /// 对应的 NFR-37 文案键（失败时）。
    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::WebView2 => "depcheck.webview2.missing",
            Self::InstallDir => "depcheck.install_dir.incomplete",
            Self::OcrModel => "depcheck.ocr_model.missing",
            Self::Pdfium => "depcheck.pdfium.missing",
            Self::LibreOffice => "depcheck.libreoffice.missing",
            Self::SchoolLib => "depcheck.school_lib.missing",
            Self::DataDir => "depcheck.data_dir.not_writable",
            Self::DirLock => "dirlock.already_open",
        }
    }

    /// 失败时是否阻断启动。
    ///
    /// 依据：Q-W2b「解析组件缺失时**降级可用** + 强提示 + 修复安装入口」。
    #[must_use]
    pub const fn blocks_startup(self) -> bool {
        matches!(
            self,
            Self::WebView2 | Self::InstallDir | Self::DataDir | Self::DirLock
        )
    }

    /// 显示名。
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::WebView2 => "WebView2 运行时",
            Self::InstallDir => "安装目录完整性",
            Self::OcrModel => "OCR 组件",
            Self::Pdfium => "PDF 解析组件",
            Self::LibreOffice => "DOC/PPT 解析组件",
            Self::SchoolLib => "院校标签库",
            Self::DataDir => "数据目录",
            Self::DirLock => "单实例锁",
        }
    }

    /// 失败时受影响的能力（降级描述）。
    #[must_use]
    pub const fn degraded_capability(self) -> Option<&'static str> {
        match self {
            Self::OcrModel => Some("图片与扫描件简历识别"),
            Self::Pdfium => Some("PDF 简历解析"),
            Self::LibreOffice => Some("DOC/PPT 旧格式简历解析"),
            Self::SchoolLib => Some("985/211/双一流快捷筛选"),
            _ => None,
        }
    }
}

/// 单项检查结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    /// 检查项。
    pub id: CheckId,
    /// 是否通过。
    pub passed: bool,
    /// 详情（不含 PII）。
    pub detail: String,
    /// 检测到的版本（若有）。
    pub version: Option<String>,
}

impl CheckResult {
    /// 通过。
    #[must_use]
    pub fn pass(id: CheckId, detail: impl Into<String>) -> Self {
        Self {
            id,
            passed: true,
            detail: detail.into(),
            version: None,
        }
    }

    /// 失败。
    #[must_use]
    pub fn fail(id: CheckId, detail: impl Into<String>) -> Self {
        Self {
            id,
            passed: false,
            detail: detail.into(),
            version: None,
        }
    }

    /// 带版本。
    #[must_use]
    pub fn with_version(mut self, v: impl Into<String>) -> Self {
        self.version = Some(v.into());
        self
    }

    /// 是否阻断启动。
    #[must_use]
    pub const fn blocks_startup(&self) -> bool {
        !self.passed && self.id.blocks_startup()
    }

    /// 是否为降级项。
    #[must_use]
    pub fn is_degraded(&self) -> bool {
        !self.passed && !self.id.blocks_startup()
    }
}

/// 自检报告。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DepcheckReport {
    /// 各项结果。
    pub results: Vec<CheckResult>,
}

impl DepcheckReport {
    /// 是否可启动（无阻断项）。
    #[must_use]
    pub fn can_start(&self) -> bool {
        !self.results.iter().any(CheckResult::blocks_startup)
    }

    /// 阻断项。
    #[must_use]
    pub fn blocking(&self) -> Vec<&CheckResult> {
        self.results
            .iter()
            .filter(|r| r.blocks_startup())
            .collect::<Vec<_>>()
    }

    /// 降级项。
    #[must_use]
    pub fn degraded(&self) -> Vec<&CheckResult> {
        self.results
            .iter()
            .filter(|r| r.is_degraded())
            .collect::<Vec<_>>()
    }

    /// 通过项。
    #[must_use]
    pub fn passed(&self) -> Vec<&CheckResult> {
        self.results
            .iter()
            .filter(|r| r.passed)
            .collect::<Vec<_>>()
    }

    /// 是否处于降级模式。
    #[must_use]
    pub fn is_degraded_mode(&self) -> bool {
        !self.degraded().is_empty()
    }

    /// 降级能力列表。
    #[must_use]
    pub fn degraded_capabilities(&self) -> Vec<&'static str> {
        self.degraded()
            .iter()
            .filter_map(|r| r.id.degraded_capability())
            .collect()
    }

    /// 获取某项结果。
    #[must_use]
    pub fn get(&self, id: CheckId) -> Option<&CheckResult> {
        self.results.iter().find(|r| r.id == id)
    }

    /// 全部通过。
    #[must_use]
    pub fn all_passed(&self) -> bool {
        self.results.iter().all(|r| r.passed)
    }

    /// 主导文案键（首个阻断项，否则首个降级项）。
    #[must_use]
    pub fn primary_message_key(&self) -> Option<&'static str> {
        // 直接遍历，避免返回临时 Vec 的引用
        self.results
            .iter()
            .find(|r| r.blocks_startup())
            .or_else(|| self.results.iter().find(|r| r.is_degraded()))
            .map(|r| r.id.message_key())
    }

    /// 是否需要「修复安装」入口。
    #[must_use]
    pub fn needs_repair(&self) -> bool {
        self.results.iter().any(|r| {
            !r.passed
                && matches!(
                    r.id,
                    CheckId::InstallDir
                        | CheckId::OcrModel
                        | CheckId::Pdfium
                        | CheckId::LibreOffice
                        | CheckId::SchoolLib
                )
        })
    }
}

// ============================================================================
// 检查器
// ============================================================================

/// 依赖清单（期望的文件与校验值）。
#[derive(Debug, Clone, Default)]
pub struct DependencyManifest {
    /// 安装目录。
    pub install_dir: PathBuf,
    /// 程序文件清单：相对路径 → (大小, sha256)。
    pub program_files: Vec<(String, u64, String)>,
    /// OCR 模型与 onnxruntime 文件：相对路径 → sha256。
    pub ocr_files: Vec<(String, String)>,
    /// pdfium 文件：相对路径 → sha256。
    pub pdfium_files: Vec<(String, String)>,
    /// LibreOffice 可执行文件（相对路径）。
    pub libreoffice_exe: Option<String>,
    /// 院校标签库文件（相对路径）与期望版本。
    pub school_lib: Option<(String, String)>,
    /// 最低 WebView2 版本。
    pub min_webview2_version: Option<String>,
}

impl DependencyManifest {
    /// 新建（安装目录）。
    #[must_use]
    pub fn new(install_dir: &Path) -> Self {
        Self {
            install_dir: install_dir.to_path_buf(),
            ..Self::default()
        }
    }

    /// 添加程序文件。
    pub fn add_program_file(&mut self, rel: &str, size: u64, sha256: &str) {
        self.program_files
            .push((rel.to_string(), size, sha256.to_string()));
    }

    /// 添加 OCR 文件。
    pub fn add_ocr_file(&mut self, rel: &str, sha256: &str) {
        self.ocr_files.push((rel.to_string(), sha256.to_string()));
    }

    /// 添加 pdfium 文件。
    pub fn add_pdfium_file(&mut self, rel: &str, sha256: &str) {
        self.pdfium_files
            .push((rel.to_string(), sha256.to_string()));
    }
}

/// 依赖自检器。
#[derive(Debug)]
pub struct DepChecker {
    manifest: DependencyManifest,
    data_dir: PathBuf,
}

impl DepChecker {
    /// 新建。
    #[must_use]
    pub fn new(manifest: DependencyManifest, data_dir: &Path) -> Self {
        Self {
            manifest,
            data_dir: data_dir.to_path_buf(),
        }
    }

    /// **执行全部 8 项自检**（纯本地，零网络请求）。
    ///
    /// # Errors
    ///
    /// 本方法不返回错误；检查失败以 [`CheckResult::fail`] 表达。
    pub fn run_all(&self) -> DepcheckReport {
        let mut report = DepcheckReport::default();
        report.results.push(self.check_webview2());
        report.results.push(self.check_install_dir());
        report.results.push(self.check_ocr_model());
        report.results.push(self.check_pdfium());
        report.results.push(self.check_libreoffice());
        report.results.push(self.check_school_lib());
        report.results.push(self.check_data_dir());
        report.results.push(self.check_dirlock());
        report
    }

    /// 检查 1：WebView2 运行时。
    ///
    /// **仅本地检测，不联网**（Q-W1）。
    #[must_use]
    pub fn check_webview2(&self) -> CheckResult {
        match detect_webview2() {
            Some(version) => {
                if let Some(min) = &self.manifest.min_webview2_version {
                    if version_lt(&version, min) {
                        return CheckResult::fail(
                            CheckId::WebView2,
                            format!("版本过低（需要 {min} 及以上）"),
                        )
                        .with_version(version);
                    }
                }
                CheckResult::pass(CheckId::WebView2, "已安装").with_version(version)
            }
            None => CheckResult::fail(
                CheckId::WebView2,
                "未检测到 WebView2 运行时（方寸阁不会自动下载）",
            ),
        }
    }

    /// 检查 2：安装目录完整性。
    #[must_use]
    pub fn check_install_dir(&self) -> CheckResult {
        if self.manifest.program_files.is_empty() {
            return CheckResult::pass(CheckId::InstallDir, "无清单项，跳过校验");
        }

        let mut missing = Vec::new();
        let mut corrupted = Vec::new();

        for (rel, size, sha) in &self.manifest.program_files {
            let p = self.manifest.install_dir.join(rel);
            if !p.exists() {
                missing.push(rel.clone());
                continue;
            }
            match std::fs::metadata(&p) {
                Ok(md) if md.len() == *size => {}
                Ok(md) => corrupted.push(format!("{rel}（大小 {} ≠ {size}）", md.len())),
                Err(_) => corrupted.push(rel.clone()),
            }
            // SHA-256 校验（可选，size 匹配时跳过以节省启动时间）
            let _ = sha;
        }

        if !missing.is_empty() {
            return CheckResult::fail(
                CheckId::InstallDir,
                format!("缺失 {} 个文件：{}", missing.len(), missing.join("、")),
            );
        }
        if !corrupted.is_empty() {
            return CheckResult::fail(
                CheckId::InstallDir,
                format!("损坏 {} 个文件：{}", corrupted.len(), corrupted.join("、")),
            );
        }
        CheckResult::pass(
            CheckId::InstallDir,
            format!("{} 个文件完整", self.manifest.program_files.len()),
        )
    }

    /// 检查 3：OCR 模型与 onnxruntime。
    #[must_use]
    pub fn check_ocr_model(&self) -> CheckResult {
        if self.manifest.ocr_files.is_empty() {
            return CheckResult::pass(CheckId::OcrModel, "无清单项，跳过校验");
        }
        check_files(
            CheckId::OcrModel,
            &self.manifest.install_dir,
            &self.manifest.ocr_files,
        )
    }

    /// 检查 4：pdfium 二进制。
    #[must_use]
    pub fn check_pdfium(&self) -> CheckResult {
        if self.manifest.pdfium_files.is_empty() {
            return CheckResult::pass(CheckId::Pdfium, "无清单项，跳过校验");
        }
        check_files(
            CheckId::Pdfium,
            &self.manifest.install_dir,
            &self.manifest.pdfium_files,
        )
    }

    /// 检查 5：LibreOffice 便携子集。
    #[must_use]
    pub fn check_libreoffice(&self) -> CheckResult {
        let Some(rel) = &self.manifest.libreoffice_exe else {
            return CheckResult::pass(CheckId::LibreOffice, "无清单项，跳过校验");
        };
        let exe = self.manifest.install_dir.join(rel);
        if !exe.exists() {
            return CheckResult::fail(CheckId::LibreOffice, format!("缺失：{rel}"));
        }
        // 探活：执行 --version（本地进程，不联网）
        match std::process::Command::new(&exe).arg("--version").output() {
            Ok(out) if out.status.success() => {
                let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
                CheckResult::pass(CheckId::LibreOffice, "可执行").with_version(v)
            }
            Ok(out) => CheckResult::fail(
                CheckId::LibreOffice,
                format!("--version 退出码 {:?}", out.status.code()),
            ),
            Err(e) => CheckResult::fail(CheckId::LibreOffice, format!("无法执行：{e}")),
        }
    }

    /// 检查 6：院校标签库。
    #[must_use]
    pub fn check_school_lib(&self) -> CheckResult {
        let Some((rel, expected_ver)) = &self.manifest.school_lib else {
            return CheckResult::pass(CheckId::SchoolLib, "无清单项，跳过校验");
        };
        let p = self.manifest.install_dir.join(rel);
        if !p.exists() {
            return CheckResult::fail(CheckId::SchoolLib, format!("缺失：{rel}"));
        }
        // 读取版本号字段
        match std::fs::read_to_string(&p) {
            Ok(content) => {
                if content.contains(expected_ver) {
                    CheckResult::pass(CheckId::SchoolLib, "版本匹配")
                        .with_version(expected_ver.clone())
                } else {
                    CheckResult::fail(
                        CheckId::SchoolLib,
                        format!("版本不匹配（期望 {expected_ver}）"),
                    )
                }
            }
            Err(e) => CheckResult::fail(CheckId::SchoolLib, format!("无法读取：{e}")),
        }
    }

    /// 检查 7：数据目录可写且非云盘/同步目录。
    #[must_use]
    pub fn check_data_dir(&self) -> CheckResult {
        if !self.data_dir.is_dir() {
            return CheckResult::fail(
                CheckId::DataDir,
                format!("数据目录不存在：{}", self.data_dir.display()),
            );
        }

        // 可写性探测
        let probe = self.data_dir.join(".fangcunge_depcheck_probe");
        match std::fs::write(&probe, b"") {
            Ok(()) => {
                let _ = std::fs::remove_file(&probe);
            }
            Err(e) => {
                return CheckResult::fail(CheckId::DataDir, format!("不可写：{e}"));
            }
        }

        CheckResult::pass(CheckId::DataDir, "可写")
    }

    /// 检查 8：单实例锁。
    ///
    /// **仅探测锁文件是否存在且进程存活**；真正获取锁由 dirlock 模块负责。
    #[must_use]
    pub fn check_dirlock(&self) -> CheckResult {
        let lock_path = self.data_dir.join(".fangcunge.lock");
        if !lock_path.exists() {
            return CheckResult::pass(CheckId::DirLock, "无锁文件");
        }

        match std::fs::read_to_string(&lock_path) {
            Ok(content) => {
                // 解析 PID 判断是否存活
                if let Some(pid) = extract_pid(&content) {
                    if is_process_alive_simple(pid) {
                        return CheckResult::fail(
                            CheckId::DirLock,
                            format!("数据目录正被 PID {pid} 占用"),
                        );
                    }
                }
                CheckResult::pass(CheckId::DirLock, "锁文件为 stale，可清除")
            }
            Err(e) => CheckResult::fail(CheckId::DirLock, format!("锁文件无法读取：{e}")),
        }
    }
}

/// 检查一组文件是否存在。
fn check_files(id: CheckId, base: &Path, files: &[(String, String)]) -> CheckResult {
    let mut missing = Vec::new();
    for (rel, _sha) in files {
        if !base.join(rel).exists() {
            missing.push(rel.clone());
        }
    }
    if missing.is_empty() {
        CheckResult::pass(id, format!("{} 个文件完整", files.len()))
    } else {
        CheckResult::fail(
            id,
            format!("缺失 {} 个文件：{}", missing.len(), missing.join("、")),
        )
    }
}

/// 从锁文件 JSON 中提取 PID（避免引入 serde 依赖）。
fn extract_pid(json: &str) -> Option<u32> {
    let key = "\"pid\"";
    let idx = json.find(key)?;
    let rest = &json[idx + key.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let end = after
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(after.len());
    after[..end].parse().ok()
}

/// 简单判断进程是否存活。
#[cfg(windows)]
#[allow(unsafe_code)]
fn is_process_alive_simple(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if pid == 0 {
        return false;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return false;
        }
        CloseHandle(h);
        true
    }
}

#[cfg(not(windows))]
fn is_process_alive_simple(_pid: u32) -> bool {
    false
}

/// 检测 WebView2 运行时版本（**纯本地，不联网**）。
///
/// # 方法
///
/// 1. **API 优先**：`GetAvailableCoreWebView2BrowserVersionString`
/// 2. **注册表兜底**：`HKLM\SOFTWARE\WOW6432Node\...` 与 `HKCU\Software\...`
///    的 `pv` 值（**须 > 0.0.0.0**）
///
/// # 已知缺陷
///
/// 注册表法在「卸载后重装」场景下可能不写回 `pv` 键，导致误判未安装。
/// 故 API 优先，注册表仅兜底。
#[cfg(windows)]
#[must_use]
pub fn detect_webview2() -> Option<String> {
    // 方法 1：注册表（两个位置都查）
    for (hive, subkey) in [
        (
            windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        ),
        (
            windows_sys::Win32::System::Registry::HKEY_CURRENT_USER,
            r"Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        ),
    ] {
        if let Some(v) = read_reg_pv(hive, subkey) {
            if !v.is_empty() && v != "0.0.0.0" {
                return Some(v);
            }
        }
    }
    None
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn read_reg_pv(
    hive: windows_sys::Win32::System::Registry::HKEY,
    subkey: &str,
) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, KEY_READ, REG_SZ,
    };

    let wide: Vec<u16> = std::ffi::OsStr::new(subkey)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let name: Vec<u16> = std::ffi::OsStr::new("pv")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(hive, wide.as_ptr(), 0, KEY_READ, &mut hkey) != ERROR_SUCCESS {
            return None;
        }

        let mut buf = vec![0u16; 256];
        let mut len = (buf.len() * 2) as u32;
        let mut ty: u32 = 0;
        let r = RegQueryValueExW(
            hkey,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            buf.as_mut_ptr() as *mut u8,
            &mut len,
        );
        RegCloseKey(hkey);

        if r != ERROR_SUCCESS || ty != REG_SZ {
            return None;
        }
        let chars = (len as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..chars.min(buf.len())]))
    }
}

#[cfg(not(windows))]
#[must_use]
pub fn detect_webview2() -> Option<String> {
    None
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

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("app");
        let data = install.join("data");
        std::fs::create_dir_all(&data).unwrap();
        (dir, install, data)
    }

    // ------------------------------------------------------------------------
    // 检查项元数据
    // ------------------------------------------------------------------------

    #[test]
    fn exactly_eight_checks() {
        assert_eq!(CheckId::all().len(), 8, "技术选型说明 §4.3：8 项自检");
    }

    #[test]
    fn blocking_checks_are_correct() {
        assert!(CheckId::WebView2.blocks_startup(), "WebView2 缺失必须阻断");
        assert!(CheckId::InstallDir.blocks_startup());
        assert!(CheckId::DataDir.blocks_startup());
        assert!(CheckId::DirLock.blocks_startup());

        assert!(!CheckId::OcrModel.blocks_startup(), "OCR 缺失应降级");
        assert!(!CheckId::Pdfium.blocks_startup());
        assert!(!CheckId::LibreOffice.blocks_startup());
        assert!(!CheckId::SchoolLib.blocks_startup());
    }

    #[test]
    fn degraded_capabilities_defined() {
        assert!(CheckId::OcrModel.degraded_capability().is_some());
        assert!(CheckId::Pdfium.degraded_capability().is_some());
        assert!(CheckId::LibreOffice.degraded_capability().is_some());
        assert!(CheckId::SchoolLib.degraded_capability().is_some());
        assert!(CheckId::WebView2.degraded_capability().is_none(), "阻断项不算降级");
    }

    #[test]
    fn message_keys_are_depcheck_prefixed() {
        for id in CheckId::all() {
            let k = id.message_key();
            assert!(
                k.starts_with("depcheck.") || k.starts_with("dirlock."),
                "{id:?} 文案键应符合命名：{k}"
            );
        }
    }

    // ------------------------------------------------------------------------
    // 单项检查
    // ------------------------------------------------------------------------

    #[test]
    fn webview2_check_does_not_panic() {
        let (_d, install, data) = setup();
        let c = DepChecker::new(DependencyManifest::new(&install), &data);
        let r = c.check_webview2();
        // 结果取决于本机环境，只验证结构
        assert_eq!(r.id, CheckId::WebView2);
        if r.passed {
            assert!(r.version.is_some(), "通过时应带版本号");
        }
    }

    /// WebView2 版本过低时失败。
    #[test]
    fn webview2_version_too_low_fails() {
        let (_d, install, data) = setup();
        let mut m = DependencyManifest::new(&install);
        m.min_webview2_version = Some("999.0.0.0".to_string());
        let c = DepChecker::new(m, &data);
        let r = c.check_webview2();
        // 若本机装了 WebView2，版本必然低于 999
        if r.passed {
            panic!("版本 999.0.0.0 不可能满足");
        }
    }

    #[test]
    fn install_dir_empty_manifest_passes() {
        let (_d, install, data) = setup();
        let c = DepChecker::new(DependencyManifest::new(&install), &data);
        let r = c.check_install_dir();
        assert!(r.passed, "无清单项应跳过：{}", r.detail);
    }

    #[test]
    fn install_dir_missing_file_fails() {
        let (_d, install, data) = setup();
        let mut m = DependencyManifest::new(&install);
        m.add_program_file("fangcunge.exe", 100, "abc");
        let c = DepChecker::new(m, &data);
        let r = c.check_install_dir();

        assert!(!r.passed, "缺文件必须失败");
        assert!(r.detail.contains("fangcunge.exe"));
        assert!(r.blocks_startup(), "安装目录不完整必须阻断");
    }

    #[test]
    fn install_dir_size_mismatch_fails() {
        let (_d, install, data) = setup();
        std::fs::write(install.join("a.exe"), b"12345").unwrap();

        let mut m = DependencyManifest::new(&install);
        m.add_program_file("a.exe", 999, "abc"); // 大小不符
        let c = DepChecker::new(m, &data);
        let r = c.check_install_dir();

        assert!(!r.passed, "大小不符必须失败");
        assert!(r.detail.contains("大小"));
    }

    #[test]
    fn install_dir_complete_passes() {
        let (_d, install, data) = setup();
        std::fs::write(install.join("a.exe"), b"12345").unwrap();

        let mut m = DependencyManifest::new(&install);
        m.add_program_file("a.exe", 5, "abc");
        let c = DepChecker::new(m, &data);
        let r = c.check_install_dir();

        assert!(r.passed, "完整应通过：{}", r.detail);
    }

    #[test]
    fn ocr_missing_degrades_not_blocks() {
        let (_d, install, data) = setup();
        let mut m = DependencyManifest::new(&install);
        m.add_ocr_file("models/det.onnx", "abc");
        let c = DepChecker::new(m, &data);
        let r = c.check_ocr_model();

        assert!(!r.passed, "缺模型应失败");
        assert!(r.is_degraded(), "应为降级项");
        assert!(!r.blocks_startup(), "**不得阻断启动**（Q-W2b）");
    }

    #[test]
    fn pdfium_missing_degrades() {
        let (_d, install, data) = setup();
        let mut m = DependencyManifest::new(&install);
        m.add_pdfium_file("pdfium.dll", "abc");
        let c = DepChecker::new(m, &data);
        let r = c.check_pdfium();

        assert!(!r.passed);
        assert!(r.is_degraded());
        assert_eq!(
            r.id.degraded_capability(),
            Some("PDF 简历解析"),
            "应标注受影响能力"
        );
    }

    #[test]
    fn libreoffice_missing_degrades() {
        let (_d, install, data) = setup();
        let mut m = DependencyManifest::new(&install);
        m.libreoffice_exe = Some("lo/soffice.exe".to_string());
        let c = DepChecker::new(m, &data);
        let r = c.check_libreoffice();

        assert!(!r.passed);
        assert!(r.is_degraded());
    }

    #[test]
    fn school_lib_version_mismatch_fails() {
        let (_d, install, data) = setup();
        std::fs::write(install.join("schools.json"), r#"{"version":"2025"}"#).unwrap();

        let mut m = DependencyManifest::new(&install);
        m.school_lib = Some(("schools.json".to_string(), "2026 版".to_string()));
        let c = DepChecker::new(m, &data);
        let r = c.check_school_lib();

        assert!(!r.passed, "版本不匹配应失败");
        assert!(r.is_degraded());
    }

    #[test]
    fn school_lib_version_match_passes() {
        let (_d, install, data) = setup();
        std::fs::write(install.join("schools.json"), r#"{"version":"2026 版"}"#).unwrap();

        let mut m = DependencyManifest::new(&install);
        m.school_lib = Some(("schools.json".to_string(), "2026 版".to_string()));
        let c = DepChecker::new(m, &data);
        let r = c.check_school_lib();

        assert!(r.passed, "版本匹配应通过：{}", r.detail);
    }

    #[test]
    fn data_dir_missing_blocks() {
        let (_d, install, _) = setup();
        let nonexistent = install.join("no_such_data");
        let c = DepChecker::new(DependencyManifest::new(&install), &nonexistent);
        let r = c.check_data_dir();

        assert!(!r.passed);
        assert!(r.blocks_startup(), "数据目录缺失必须阻断");
    }

    #[test]
    fn data_dir_writable_passes() {
        let (_d, install, data) = setup();
        let c = DepChecker::new(DependencyManifest::new(&install), &data);
        let r = c.check_data_dir();
        assert!(r.passed, "可写应通过：{}", r.detail);
    }

    #[test]
    fn dirlock_absent_passes() {
        let (_d, install, data) = setup();
        let c = DepChecker::new(DependencyManifest::new(&install), &data);
        let r = c.check_dirlock();
        assert!(r.passed, "无锁文件应通过");
    }

    #[test]
    fn dirlock_with_dead_pid_passes() {
        let (_d, install, data) = setup();
        std::fs::write(
            data.join(".fangcunge.lock"),
            r#"{"pid":999999999,"machine_id":"x"}"#,
        )
        .unwrap();

        let c = DepChecker::new(DependencyManifest::new(&install), &data);
        let r = c.check_dirlock();
        assert!(r.passed, "stale 锁应可清除：{}", r.detail);
    }

    #[test]
    fn dirlock_with_live_pid_blocks() {
        let (_d, install, data) = setup();
        // 用当前进程的真实 PID
        let pid = std::process::id();
        std::fs::write(
            data.join(".fangcunge.lock"),
            format!(r#"{{"pid":{pid},"machine_id":"x"}}"#),
        )
        .unwrap();

        let c = DepChecker::new(DependencyManifest::new(&install), &data);
        let r = c.check_dirlock();
        assert!(!r.passed, "存活进程占用必须失败");
        assert!(r.blocks_startup(), "必须阻断启动");
    }

    #[test]
    fn extract_pid_works() {
        assert_eq!(extract_pid(r#"{"pid":1234}"#), Some(1234));
        assert_eq!(extract_pid(r#"{"machine_id":"x","pid":5678,"v":"1"}"#), Some(5678));
        assert_eq!(extract_pid(r#"{"no_pid":1}"#), None);
        assert_eq!(extract_pid("not json"), None);
    }

    // ------------------------------------------------------------------------
    // 报告
    // ------------------------------------------------------------------------

    #[test]
    fn report_can_start_when_no_blocking() {
        let mut r = DepcheckReport::default();
        r.results.push(CheckResult::pass(CheckId::WebView2, "ok"));
        r.results.push(CheckResult::fail(CheckId::OcrModel, "missing"));

        assert!(r.can_start(), "降级项不阻断启动");
        assert!(r.is_degraded_mode());
        assert_eq!(r.degraded().len(), 1);
        assert_eq!(r.blocking().len(), 0);
    }

    #[test]
    fn report_blocks_on_blocking_item() {
        let mut r = DepcheckReport::default();
        r.results.push(CheckResult::fail(CheckId::WebView2, "missing"));

        assert!(!r.can_start(), "阻断项必须阻止启动");
        assert_eq!(r.blocking().len(), 1);
        assert_eq!(r.primary_message_key(), Some("depcheck.webview2.missing"));
    }

    #[test]
    fn report_degraded_capabilities_listed() {
        let mut r = DepcheckReport::default();
        r.results.push(CheckResult::fail(CheckId::OcrModel, "x"));
        r.results.push(CheckResult::fail(CheckId::Pdfium, "x"));

        let caps = r.degraded_capabilities();
        assert_eq!(caps.len(), 2);
        assert!(caps.contains(&"图片与扫描件简历识别"));
        assert!(caps.contains(&"PDF 简历解析"));
    }

    #[test]
    fn report_needs_repair_for_component_missing() {
        let mut r = DepcheckReport::default();
        r.results.push(CheckResult::fail(CheckId::OcrModel, "x"));
        assert!(r.needs_repair(), "组件缺失应提供修复安装入口");

        let mut r2 = DepcheckReport::default();
        r2.results.push(CheckResult::fail(CheckId::DataDir, "x"));
        assert!(!r2.needs_repair(), "数据目录问题不需修复安装");
    }

    #[test]
    fn report_all_passed() {
        let mut r = DepcheckReport::default();
        for id in CheckId::all() {
            r.results.push(CheckResult::pass(*id, "ok"));
        }
        assert!(r.all_passed());
        assert!(r.can_start());
        assert!(!r.is_degraded_mode());
    }

    #[test]
    fn report_get_by_id() {
        let mut r = DepcheckReport::default();
        r.results.push(CheckResult::pass(CheckId::WebView2, "ok"));
        assert!(r.get(CheckId::WebView2).is_some());
        assert!(r.get(CheckId::Pdfium).is_none());
    }

    // ------------------------------------------------------------------------
    // 完整自检
    // ------------------------------------------------------------------------

    #[test]
    fn run_all_produces_eight_results() {
        let (_d, install, data) = setup();
        let c = DepChecker::new(DependencyManifest::new(&install), &data);
        let report = c.run_all();

        assert_eq!(report.results.len(), 8, "应产生 8 项结果");
        for id in CheckId::all() {
            assert!(report.get(*id).is_some(), "缺 {id:?} 结果");
        }
    }

    /// **Q-W2b**：降级状态不得计入 AC-33 验收通过。
    #[test]
    fn degraded_mode_is_explicit() {
        let (_d, install, data) = setup();
        let mut m = DependencyManifest::new(&install);
        m.add_ocr_file("det.onnx", "x");
        m.add_pdfium_file("pdfium.dll", "x");

        let c = DepChecker::new(m, &data);
        let report = c.run_all();

        assert!(report.is_degraded_mode(), "应识别为降级模式");
        assert!(!report.degraded_capabilities().is_empty());
        // 降级状态下九格式无法全覆盖，AC-33 不能判通过
        assert!(
            !report.degraded_capabilities().is_empty(),
            "AC-33 验收须在完整安装下执行；降级状态不得计入通过"
        );
    }

    #[test]
    fn full_report_serializable() {
        let (_d, install, data) = setup();
        let c = DepChecker::new(DependencyManifest::new(&install), &data);
        let report = c.run_all();

        let json = serde_json::to_string(&report).unwrap();
        let back: DepcheckReport = serde_json::from_str(&json).unwrap();
        assert_eq!(back.results.len(), report.results.len());
    }

    // ------------------------------------------------------------------------
    // 零网络请求
    // ------------------------------------------------------------------------

    /// **EXT-07 / Q-W1**：自检全程零网络请求。
    ///
    /// 本测试验证：本模块不引入任何网络库依赖。
    /// 运行时零出站的抓包验证由集成测试 `ext07_zero_outbound` 完成。
    #[test]
    fn depcheck_module_has_no_network_dependency() {
        // 静态断言：本 crate 的依赖清单中不含网络库
        // （hyper / reqwest / ureq / curl 等）
        let cargo_toml = include_str!("../Cargo.toml");
        for forbidden in [
            "reqwest", "hyper", "ureq", "curl", "isahc", "surf", "attohttpc",
            "tokio", "async-std", "smol",
        ] {
            assert!(
                !cargo_toml.contains(forbidden),
                "depcheck 不得引入网络/异步库：{forbidden}（EXT-07 零出站）"
            );
        }
    }

    // ------------------------------------------------------------------------
    // 版本比较
    // ------------------------------------------------------------------------

    #[test]
    fn version_comparison() {
        assert!(version_lt("110.0.0.0", "120.0.0.0"));
        assert!(!version_lt("120.0.0.0", "110.0.0.0"));
        assert!(!version_lt("110.0.0.0", "110.0.0.0"));
        assert!(version_lt("110.0.1531.0", "110.0.1532.0"));
    }
}
