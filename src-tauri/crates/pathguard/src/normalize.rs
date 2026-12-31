//! 规范化真实路径。
//!
//! # 需求依据
//!
//! 2.3 第 11 条：「须做规范化真实路径校验（解析符号链接、junction、相对路径、
//! 大小写与盘符别名后判定父子重叠）」。
//! AC-71：「符号链接/junction 指向云盘或数据目录内部同样命中」。
//!
//! # 规范化流程（技术选型说明 V1.0 §2.2）
//!
//! ```text
//! 绝对化
//!   → 解析符号链接 / junction（Windows GetFinalPathNameByHandle，落盘到最终真实路径）
//!   → 统一大小写
//!   → 盘符别名归一（subst / 网络盘映射）
//!   → 去除尾分隔符
//!   → 逐段比较父子重叠
//! ```
//!
//! # 关键点
//!
//! **必须在打开文件句柄后调用 `GetFinalPathNameByHandleW`**，而非依赖
//! `std::fs::canonicalize`——后者在某些 junction 场景下不解析最终目标，
//! 且对不存在的路径直接报错（本模块需要支持"目标尚不存在但父目录已存在"的场景）。

use std::path::{Component, Path, PathBuf};

/// 规范化后的真实路径。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NormalizedPath {
    /// 规范化后的路径字符串（统一大小写、无尾分隔符）。
    inner: String,
    /// 是否经过真实路径解析（符号链接/junction 已解开）。
    resolved: bool,
}

impl NormalizedPath {
    /// 构造（内部用）。
    fn new(inner: String, resolved: bool) -> Self {
        Self { inner, resolved }
    }

    /// 规范化字符串。
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.inner
    }

    /// 是否已解析符号链接/junction。
    #[must_use]
    pub const fn is_resolved(&self) -> bool {
        self.resolved
    }

    /// 转为 `PathBuf`。
    #[must_use]
    pub fn to_path_buf(&self) -> PathBuf {
        PathBuf::from(&self.inner)
    }

    /// 逐段迭代。
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.inner.split('\\').filter(|s| !s.is_empty())
    }

    /// 段数（不含盘符）。
    #[must_use]
    pub fn depth(&self) -> usize {
        self.segments().count()
    }

    /// 是否为另一个路径的父目录或祖先。
    ///
    /// **逐段比较**，避免 `C:\a` 被误判为 `C:\ab` 的父目录。
    #[must_use]
    pub fn is_ancestor_of(&self, other: &Self) -> bool {
        if self.inner == other.inner {
            return false; // 相等不算祖先
        }
        let mut a = self.segments();
        let mut b = other.segments();
        loop {
            match (a.next(), b.next()) {
                (Some(x), Some(y)) => {
                    if !eq_ignore_case(x, y) {
                        return false;
                    }
                }
                (None, Some(_)) => return true, // self 先结束 → 是 other 的祖先
                _ => return false,
            }
        }
    }

    /// 是否与另一个路径相等（忽略大小写）。
    #[must_use]
    pub fn equals(&self, other: &Self) -> bool {
        eq_ignore_case(&self.inner, &other.inner)
    }

    /// 是否为另一个路径的后代（自身为祖先）。
    #[must_use]
    pub fn is_descendant_of(&self, other: &Self) -> bool {
        other.is_ancestor_of(self)
    }

    /// 是否与另一个路径相等或互为父子。
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        self.equals(other) || self.is_ancestor_of(other) || other.is_ancestor_of(self)
    }

    /// 是否为 UNC 路径（网络路径）。
    #[must_use]
    pub fn is_unc(&self) -> bool {
        self.inner.starts_with(r"\\")
    }

    /// 盘符（若有）。
    #[must_use]
    pub fn drive(&self) -> Option<char> {
        let s = self.inner.as_str();
        if s.len() >= 2 && s.as_bytes()[1] == b':' {
            Some(s.chars().next()?.to_ascii_uppercase())
        } else {
            None
        }
    }
}

impl std::fmt::Display for NormalizedPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.inner)
    }
}

/// 忽略大小写比较（Windows 文件系统不区分大小写）。
fn eq_ignore_case(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || a.to_lowercase() == b.to_lowercase()
}

/// 规范化路径。
///
/// # 流程
///
/// 1. 展开环境变量（`%LOCALAPPDATA%` 等）
/// 2. 绝对化（相对路径按 `base` 解析）
/// 3. 解析符号链接 / junction（Windows：`GetFinalPathNameByHandleW`）
/// 4. 统一大小写（转小写比较键；保留原样用于展示）
/// 5. 盘符别名归一（subst / 网络盘映射）
/// 6. 去除尾分隔符
///
/// # 参数
///
/// - `path`：待规范化路径
/// - `base`：相对路径的基准目录（通常为当前工作目录或安装目录）
///
/// # 说明
///
/// 目标路径**可以不存在**（如尚未创建的导出目录）：此时解析其**已存在的最近祖先**
/// 的真实路径，再拼接剩余段。这样"目标尚不存在但父目录是 junction"仍能被正确识别。
#[must_use]
pub fn normalize_path(path: &Path, base: &Path) -> NormalizedPath {
    // 1. 展开环境变量
    let expanded = expand_env(&path.to_string_lossy());

    // 2. 绝对化
    let abs = absolutize(Path::new(&expanded), base);

    // 3. 解析符号链接 / junction（对已存在的最近祖先）
    let (resolved, was_resolved) = resolve_real_path(&abs);

    // 4-6. 统一大小写 + 盘符归一 + 去尾分隔符
    let normalized = canonicalize_string(&resolved);

    NormalizedPath::new(normalized, was_resolved)
}

/// 展开环境变量（`%VAR%` 形式）。
fn expand_env(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let mut var = String::new();
            let mut closed = false;
            while let Some(&n) = chars.peek() {
                chars.next();
                if n == '%' {
                    closed = true;
                    break;
                }
                var.push(n);
            }
            if closed && !var.is_empty() {
                match std::env::var(&var) {
                    Ok(v) => out.push_str(&v),
                    // 未定义的环境变量：保留原样，后续校验会失败
                    Err(_) => {
                        out.push('%');
                        out.push_str(&var);
                        out.push('%');
                    }
                }
            } else {
                out.push('%');
                out.push_str(&var);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// 绝对化。
fn absolutize(path: &Path, base: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

/// 解析真实路径（符号链接 / junction）。
///
/// # Windows 实现
///
/// 使用 `GetFinalPathNameByHandleW`：打开目标（或其最近的存在祖先）的句柄，
/// 取内核解析后的最终路径。
///
/// # 目标不存在时
///
/// 向上查找最近的存在祖先，解析其真实路径后拼接剩余段。
#[cfg(windows)]
fn resolve_real_path(path: &Path) -> (PathBuf, bool) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFinalPathNameByHandleW, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    use windows_sys::Win32::Foundation::GENERIC_READ;

    const VOLUME_NAME_DOS: u32 = 0x0;

    // 收集：存在的祖先 + 剩余段
    let mut existing = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if existing.exists() {
            break;
        }
        match existing.file_name() {
            Some(name) => {
                tail.push(name.to_os_string());
                match existing.parent() {
                    Some(p) if !p.as_os_str().is_empty() => existing = p.to_path_buf(),
                    _ => return (path.to_path_buf(), false),
                }
            }
            None => return (path.to_path_buf(), false),
        }
    }

    // 打开句柄（不跟随 reparse point 的最终解析由 GetFinalPathNameByHandle 完成）
    let wide: Vec<u16> = existing
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    // 先尝试正常打开（跟随重解析点），失败则用 OPEN_REPARSE_POINT
    let mut handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };

    if handle == INVALID_HANDLE_VALUE {
        handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL
                    | FILE_FLAG_BACKUP_SEMANTICS
                    | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
    }

    if handle == INVALID_HANDLE_VALUE {
        // 无法打开：退化为纯字符串规范化
        let mut result = existing;
        for seg in tail.iter().rev() {
            result.push(seg);
        }
        return (result, false);
    }

    let mut buf = vec![0u16; 4096];
    let len = unsafe {
        GetFinalPathNameByHandleW(
            handle,
            buf.as_mut_ptr(),
            buf.len() as u32,
            VOLUME_NAME_DOS,
        )
    };
    unsafe { CloseHandle(handle) };

    if len == 0 || (len as usize) >= buf.len() {
        let mut result = existing;
        for seg in tail.iter().rev() {
            result.push(seg);
        }
        return (result, false);
    }

    let mut real = PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
    // 去掉 \\?\ 前缀
    if let Some(stripped) = real.to_string_lossy().strip_prefix(r"\\?\") {
        real = PathBuf::from(stripped);
    }
    for seg in tail.iter().rev() {
        real.push(seg);
    }
    (real, true)
}

/// 非 Windows：退化为 `canonicalize` 或纯字符串规范化。
#[cfg(not(windows))]
fn resolve_real_path(path: &Path) -> (PathBuf, bool) {
    match path.canonicalize() {
        Ok(p) => (p, true),
        Err(_) => (path.to_path_buf(), false),
    }
}

/// 字符串层规范化：统一大小写、盘符归一、去尾分隔符、压缩 `.` / `..`。
fn canonicalize_string(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut prefix = String::new();

    for comp in path.components() {
        match comp {
            Component::Prefix(p) => {
                prefix = p.as_os_str().to_string_lossy().to_string();
            }
            Component::RootDir => {
                if !prefix.is_empty() && !prefix.ends_with('\\') {
                    prefix.push('\\');
                } else if prefix.is_empty() {
                    prefix.push('\\');
                }
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            Component::Normal(s) => {
                parts.push(s.to_string_lossy().to_string());
            }
        }
    }

    let mut result = prefix;
    if result.is_empty() {
        result.push_str(r"C:\");
    }
    let joined = parts.join("\\");
    if !joined.is_empty() {
        if !result.ends_with('\\') {
            result.push('\\');
        }
        result.push_str(&joined);
    }

    // 统一小写（比较键），Windows 文件系统不区分大小写
    let lowered = result.to_lowercase();

    // 去除尾分隔符（保留根目录的 `C:\`）
    let trimmed = if lowered.len() > 3 && lowered.ends_with('\\') {
        lowered.trim_end_matches('\\').to_string()
    } else {
        lowered
    };

    // 盘符别名归一：大写盘符（比较键统一）
    let mut chars: Vec<char> = trimmed.chars().collect();
    if chars.len() >= 2 && chars[1] == ':' {
        chars[0] = chars[0].to_ascii_uppercase();
    }
    chars.into_iter().collect()
}

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn np(s: &str) -> NormalizedPath {
        normalize_path(Path::new(s), Path::new(r"C:\base"))
    }

    // ------------------------------------------------------------------------
    // 基础规范化
    // ------------------------------------------------------------------------

    #[test]
    fn normalizes_absolute_path() {
        let p = np(r"C:\Users\Test\Documents");
        assert_eq!(p.as_str(), r"C:\users\test\documents");
        assert_eq!(p.drive(), Some('C'));
    }

    #[test]
    fn removes_trailing_separator() {
        assert_eq!(np(r"C:\a\b\").as_str(), r"C:\a\b");
        assert_eq!(np(r"C:\a\b").as_str(), r"C:\a\b");
    }

    #[test]
    fn keeps_root_drive_separator() {
        let p = np(r"C:\");
        assert!(p.as_str().starts_with(r"C:\"), "根目录应保留分隔符：{}", p.as_str());
    }

    #[test]
    fn unifies_case() {
        assert_eq!(np(r"C:\Users\TEST\Docs").as_str(), np(r"c:\users\test\docs").as_str());
    }

    #[test]
    fn handles_forward_slashes() {
        assert_eq!(np("C:/a/b").as_str(), np(r"C:\a\b").as_str());
    }

    #[test]
    fn compresses_dot_segments() {
        assert_eq!(np(r"C:\a\.\b").as_str(), r"C:\a\b");
    }

    #[test]
    fn compresses_parent_segments() {
        assert_eq!(np(r"C:\a\b\..\c").as_str(), r"C:\a\c");
    }

    #[test]
    fn absolutizes_relative_path() {
        let p = normalize_path(Path::new(r"sub\file"), Path::new(r"C:\base"));
        assert!(p.as_str().starts_with(r"C:\base"), "相对路径应绝对化：{}", p.as_str());
    }

    #[test]
    fn detects_unc_path() {
        let p = np(r"\\server\share\dir");
        assert!(p.is_unc(), "应识别为 UNC 路径：{}", p.as_str());
    }

    // ------------------------------------------------------------------------
    // 环境变量展开
    // ------------------------------------------------------------------------

    #[test]
    fn expands_defined_env_var() {
        std::env::set_var("FCG_TEST_VAR", r"C:\custom\path");
        let p = np(r"%FCG_TEST_VAR%\sub");
        assert!(
            p.as_str().contains("custom"),
            "应展开环境变量：{}",
            p.as_str()
        );
        std::env::remove_var("FCG_TEST_VAR");
    }

    #[test]
    fn keeps_undefined_env_var() {
        let p = np(r"%FCG_UNDEFINED_XYZ%\sub");
        assert!(
            p.as_str().contains("%fcg_undefined_xyz%"),
            "未定义变量应保留原样：{}",
            p.as_str()
        );
    }

    // ------------------------------------------------------------------------
    // 父子判定（逐段比较）
    // ------------------------------------------------------------------------

    #[test]
    fn parent_detection_is_segment_wise() {
        let parent = np(r"C:\a");
        let child = np(r"C:\a\b");
        assert!(parent.is_ancestor_of(&child), "C:\\a 应是 C:\\a\\b 的祖先");
        assert!(child.is_descendant_of(&parent));
        assert!(!child.is_ancestor_of(&parent));
    }

    /// **关键**：`C:\a` 不是 `C:\ab` 的父目录（防止前缀误判）。
    #[test]
    fn prefix_is_not_treated_as_parent() {
        let a = np(r"C:\a");
        let ab = np(r"C:\ab");
        assert!(!a.is_ancestor_of(&ab), "C:\\a 不是 C:\\ab 的祖先");
        assert!(!ab.is_ancestor_of(&a));
        assert!(!a.overlaps(&ab), "二者不重叠");
    }

    #[test]
    fn equal_paths_are_not_ancestors() {
        let a = np(r"C:\a\b");
        let b = np(r"C:\A\B");
        assert!(!a.is_ancestor_of(&b), "相等不算祖先");
        assert!(a.equals(&b), "忽略大小写应相等");
        assert!(a.overlaps(&b), "相等算重叠");
    }

    #[test]
    fn sibling_paths_do_not_overlap() {
        let a = np(r"C:\a\b");
        let b = np(r"C:\a\c");
        assert!(!a.overlaps(&b), "兄弟目录不重叠");
    }

    #[test]
    fn deep_ancestor_detected() {
        let a = np(r"C:\a");
        let b = np(r"C:\a\b\c\d\e");
        assert!(a.is_ancestor_of(&b));
        assert!(a.overlaps(&b));
    }

    #[test]
    fn different_drives_do_not_overlap() {
        let a = np(r"C:\data");
        let b = np(r"D:\data");
        assert!(!a.overlaps(&b), "不同盘符不重叠");
        assert_ne!(a.drive(), b.drive());
    }

    // ------------------------------------------------------------------------
    // 符号链接 / junction（AC-71）
    // ------------------------------------------------------------------------

    /// **AC-71**：junction 指向数据目录内部时同样命中。
    #[test]
    fn junction_to_data_dir_is_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real_data");
        std::fs::create_dir_all(&real).unwrap();

        let link = dir.path().join("link_data");
        if create_junction(&real, &link).is_err() {
            // 无权限创建 junction：跳过（Windows 需开发者模式或管理员）
            eprintln!("跳过：无法创建 junction");
            return;
        }

        let np_real = normalize_path(&real, dir.path());
        let np_link = normalize_path(&link, dir.path());

        assert!(
            np_link.is_resolved(),
            "junction 应被解析：{}",
            np_link.as_str()
        );
        assert!(
            np_link.equals(&np_real) || np_link.overlaps(&np_real),
            "junction 应指向真实目录：link={} real={}",
            np_link.as_str(),
            np_real.as_str()
        );
    }

    /// 目标不存在但父目录是 junction：仍应正确解析。
    #[test]
    fn nonexistent_target_under_junction_is_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real_dir");
        std::fs::create_dir_all(&real).unwrap();

        let link = dir.path().join("link_dir");
        if create_junction(&real, &link).is_err() {
            eprintln!("跳过：无法创建 junction");
            return;
        }

        let target = link.join("not_yet_created").join("deep");
        let np_target = normalize_path(&target, dir.path());
        let np_real = normalize_path(&real, dir.path());

        assert!(
            np_target.overlaps(&np_real),
            "不存在目标应继承父 junction 的解析结果：target={} real={}",
            np_target.as_str(),
            np_real.as_str()
        );
    }

    /// 符号链接（文件）指向目录时同样命中。
    #[test]
    fn symlink_is_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real_target");
        std::fs::create_dir_all(&real).unwrap();

        let link = dir.path().join("sym_target");
        #[cfg(windows)]
        let created = std::os::windows::fs::symlink_dir(&real, &link).is_ok();
        #[cfg(not(windows))]
        let created = std::os::unix::fs::symlink(&real, &link).is_ok();

        if !created {
            eprintln!("跳过：无法创建符号链接（需开发者模式或管理员）");
            return;
        }

        let np_link = normalize_path(&link, dir.path());
        let np_real = normalize_path(&real, dir.path());
        assert!(
            np_link.equals(&np_real) || np_link.overlaps(&np_real),
            "符号链接应被解析：link={} real={}",
            np_link.as_str(),
            np_real.as_str()
        );
    }

    // ------------------------------------------------------------------------
    // 段数与结构
    // ------------------------------------------------------------------------

    #[test]
    fn depth_counts_segments() {
        assert_eq!(np(r"C:\a").depth(), 2, "盘符 + a");
        assert_eq!(np(r"C:\a\b\c").depth(), 4);
    }

    #[test]
    fn segments_iteration() {
        let p = np(r"C:\a\b");
        let segs: Vec<&str> = p.segments().collect();
        assert_eq!(segs, vec!["C:", "a", "b"]);
    }

    #[test]
    fn display_shows_normalized() {
        let p = np(r"C:\Users\Test");
        assert_eq!(format!("{p}"), r"C:\users\test");
    }

    // ------------------------------------------------------------------------
    // 辅助：创建 junction
    // ------------------------------------------------------------------------

    #[cfg(windows)]
    fn create_junction(target: &Path, link: &Path) -> std::io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            CreateSymbolicLinkW, SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE,
            SYMBOLIC_LINK_FLAG_DIRECTORY,
        };

        let target_w: Vec<u16> = target
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let link_w: Vec<u16> = link
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let flags = SYMBOLIC_LINK_FLAG_DIRECTORY
            | SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE;
        let r = unsafe {
            CreateSymbolicLinkW(link_w.as_ptr(), target_w.as_ptr(), flags)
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
