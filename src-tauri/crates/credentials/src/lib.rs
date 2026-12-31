//! 方寸阁凭据存储（Windows DPAPI，CurrentUser 范围）。
//!
//! # 需求依据
//!
//! | 编号 | 要求 |
//! |---|---|
//! | **2.3 第 13 条** | 「邮箱授权凭据/令牌仅存本机，必须采用 Windows 当前用户账户的凭据保护（DPAPI 或等效系统凭据存储）保存；如另行本地加密，密钥亦须由当前 Windows 用户保护，不得与密文同目录明文存放，不展示明文、不写入日志、不上传、**不进入数据目录**」 |
//! | **NFR-08** | 「邮箱凭据/令牌与插件配对令牌加密存储且不写日志、不上传、**不进入数据目录**」 |
//! | **FR-052** | 「不纳入备份与同步：邮箱授权凭据/令牌、浏览器插件配对令牌（仅存本机凭据存储，不进入数据目录）。恢复后需重新完成邮箱授权与插件配对」 |
//! | **AC-29 / AC-54** | 备份不含凭据，恢复后需重新授权/配对 |
//! | **4.1 E23 / E25** | 「凭据引用（仅保存引用标识；凭据/令牌本体存于本机凭据存储，不进入数据目录、不纳入备份与同步）」 |
//! | **NFR-09** | 「不做启动口令，依赖本机账户安全」 |
//! | **技术选型说明 V1.0 §12.3** | 凭据存储 |
//!
//! # 核心约束
//!
//! | 项 | 规则 |
//! |---|---|
//! | 存储 | Windows DPAPI（`CryptProtectData` / `CryptUnprotectData`，**CurrentUser** 范围） |
//! | 范围 | 邮箱授权凭据/令牌、插件配对令牌、设备密钥 |
//! | 禁止 | **不入 data 目录、不进备份与同步、不写日志、不展示明文、不上传** |
//! | 引用 | 业务表只存**引用标识**（`CredentialRef`），不存凭据本体 |
//! | 保护强度 | 无启动口令下等同本机账户安全——SRS 已接受该风险 |
//!
//! # 引用标识
//!
//! 业务实体（E23 邮箱账户、E25 插件配对）只保存 [`CredentialRef`]，
//! 凭据本体经 DPAPI 加密后存于**配置目录之外**的独立凭据区。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// 凭据错误。
#[derive(Debug, Error)]
pub enum CredentialError {
    /// IO 错误。
    #[error("凭据 IO 错误：{0}")]
    Io(#[from] std::io::Error),

    /// 凭据不存在。
    #[error("凭据不存在：{0}")]
    NotFound(String),

    /// DPAPI 加解密失败。
    #[error("DPAPI 加解密失败：{0}")]
    Crypto(String),

    /// 凭据区位于禁止位置（data 目录 / 云盘）。
    #[error("凭据区位置非法：{0}")]
    InvalidLocation(PathBuf),

    /// 凭据格式错误。
    #[error("凭据格式错误：{0}")]
    Malformed(String),
}

/// 凭据引用标识。
///
/// 业务表**只存此引用**，不存凭据本体（4.1 E23 / E25）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CredentialRef(Uuid);

impl CredentialRef {
    /// 生成新引用。
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }

    /// 从 UUID 构造。
    #[must_use]
    pub const fn from_uuid(id: Uuid) -> Self {
        Self(id)
    }

    /// 底层 UUID。
    #[must_use]
    pub const fn as_uuid(&self) -> Uuid {
        self.0
    }

    /// 字符串形式（用于存储键）。
    #[must_use]
    pub fn as_key(&self) -> String {
        self.0.to_string()
    }
}

impl Default for CredentialRef {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for CredentialRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// 凭据用途分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    /// 邮箱授权凭据/令牌（FR-057，P1）。
    EmailAuth,
    /// 浏览器插件配对令牌（FR-058，P1）。
    PluginPairing,
    /// 设备密钥（FR-056 同步 / FR-052 备份）。
    DeviceKey,
    /// 离线恢复密钥的派生材料。
    RecoveryKeyMaterial,
}

impl CredentialKind {
    /// 存储子目录名。
    #[must_use]
    pub const fn dir_name(self) -> &'static str {
        match self {
            Self::EmailAuth => "email",
            Self::PluginPairing => "plugin",
            Self::DeviceKey => "device",
            Self::RecoveryKeyMaterial => "recovery",
        }
    }

    /// 显示名。
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::EmailAuth => "邮箱授权凭据",
            Self::PluginPairing => "插件配对令牌",
            Self::DeviceKey => "设备密钥",
            Self::RecoveryKeyMaterial => "恢复密钥材料",
        }
    }
}

/// 凭据存储。
///
/// # 位置约束
///
/// 凭据区**必须**位于：
/// - 数据目录**之外**（NFR-08、2.3 第 13 条）
/// - 云盘/同步目录**之外**
/// - 备份与同步**范围之外**
///
/// 推荐位置：`%LOCALAPPDATA%\方寸阁凭据\`（与安装目录、配置目录平级）。
#[derive(Debug)]
pub struct CredentialStore {
    root: PathBuf,
}

impl CredentialStore {
    /// 打开凭据存储。
    ///
    /// # Errors
    ///
    /// - 位置非法（位于 data 目录内）
    /// - 目录创建失败
    pub fn open(root: &Path, data_dir: &Path) -> Result<Self, CredentialError> {
        // 凭据区不得位于数据目录内
        let r = root.to_string_lossy().to_lowercase();
        let d = data_dir.to_string_lossy().to_lowercase();
        if r.starts_with(&d) || d.starts_with(&r) {
            return Err(CredentialError::InvalidLocation(root.to_path_buf()));
        }

        std::fs::create_dir_all(root)?;
        Ok(Self {
            root: root.to_path_buf(),
        })
    }

    /// 凭据区根目录。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 某类凭据的目录。
    #[must_use]
    pub fn kind_dir(&self, kind: CredentialKind) -> PathBuf {
        self.root.join(kind.dir_name())
    }

    /// 凭据文件路径。
    #[must_use]
    pub fn file_path(&self, kind: CredentialKind, r: CredentialRef) -> PathBuf {
        self.kind_dir(kind).join(format!("{}.dpapi", r.as_key()))
    }

    /// **存入凭据**（DPAPI 加密）。
    ///
    /// # Errors
    ///
    /// - DPAPI 加密失败
    /// - 写入失败
    pub fn store(
        &self,
        kind: CredentialKind,
        r: CredentialRef,
        secret: &[u8],
    ) -> Result<(), CredentialError> {
        let dir = self.kind_dir(kind);
        std::fs::create_dir_all(&dir)?;

        let encrypted = dpapi_protect(secret)?;
        std::fs::write(self.file_path(kind, r), encrypted)?;
        Ok(())
    }

    /// **取出凭据**（DPAPI 解密）。
    ///
    /// # Errors
    ///
    /// - 凭据不存在
    /// - DPAPI 解密失败
    pub fn load(&self, kind: CredentialKind, r: CredentialRef) -> Result<Vec<u8>, CredentialError> {
        let path = self.file_path(kind, r);
        if !path.exists() {
            return Err(CredentialError::NotFound(r.to_string()));
        }
        let encrypted = std::fs::read(&path)?;
        dpapi_unprotect(&encrypted)
    }

    /// 凭据是否存在。
    #[must_use]
    pub fn exists(&self, kind: CredentialKind, r: CredentialRef) -> bool {
        self.file_path(kind, r).exists()
    }

    /// **删除凭据**。
    ///
    /// 依据：2.2「解绑邮箱时凭据立即删除」。
    ///
    /// # Errors
    ///
    /// 删除失败。
    pub fn remove(&self, kind: CredentialKind, r: CredentialRef) -> Result<(), CredentialError> {
        let path = self.file_path(kind, r);
        if path.exists() {
            std::fs::remove_file(&path)?;
        }
        Ok(())
    }

    /// 列出某类凭据的引用。
    ///
    /// # Errors
    ///
    /// 遍历失败。
    pub fn list(&self, kind: CredentialKind) -> Result<Vec<CredentialRef>, CredentialError> {
        let dir = self.kind_dir(kind);
        let mut out = Vec::new();
        if !dir.is_dir() {
            return Ok(out);
        }
        for e in std::fs::read_dir(&dir)? {
            let e = e?;
            let p = e.path();
            if p.extension().is_some_and(|x| x == "dpapi") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    if let Ok(id) = Uuid::parse_str(stem) {
                        out.push(CredentialRef::from_uuid(id));
                    }
                }
            }
        }
        out.sort_by_key(|r| r.as_uuid());
        Ok(out)
    }

    /// 清空某类凭据。
    ///
    /// # Errors
    ///
    /// 删除失败。
    pub fn clear_kind(&self, kind: CredentialKind) -> Result<usize, CredentialError> {
        let refs = self.list(kind)?;
        for r in &refs {
            self.remove(kind, *r)?;
        }
        Ok(refs.len())
    }
}

// ============================================================================
// DPAPI
// ============================================================================

/// DPAPI 加密（CurrentUser 范围）。
///
/// # 依据
///
/// 2.3 第 13 条「必须采用 Windows 当前用户账户的凭据保护（DPAPI 或等效系统凭据存储）」。
///
/// # 附加熵
///
/// 使用固定应用标识作为附加熵，防止其他进程用同一用户身份解密。
#[cfg(windows)]
fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, CredentialError> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    /// 应用标识（附加熵）。
    const ENTROPY: &[u8] = b"FangCunGe.Credential.v1";

    let mut data_in = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut entropy = CRYPT_INTEGER_BLOB {
        cbData: ENTROPY.len() as u32,
        pbData: ENTROPY.as_ptr() as *mut u8,
    };
    let mut data_out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };

    let ok = unsafe {
        CryptProtectData(
            &mut data_in,
            std::ptr::null(),
            &mut entropy,
            std::ptr::null_mut(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut data_out,
        )
    };

    if ok == 0 {
        return Err(CredentialError::Crypto(format!(
            "CryptProtectData 失败：{}",
            std::io::Error::last_os_error()
        )));
    }

    let out = unsafe {
        std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize).to_vec()
    };
    unsafe { LocalFree(data_out.pbData as _) };

    Ok(out)
}

/// DPAPI 解密（CurrentUser 范围）。
#[cfg(windows)]
fn dpapi_unprotect(cipher: &[u8]) -> Result<Vec<u8>, CredentialError> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    const ENTROPY: &[u8] = b"FangCunGe.Credential.v1";

    let mut data_in = CRYPT_INTEGER_BLOB {
        cbData: cipher.len() as u32,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let mut entropy = CRYPT_INTEGER_BLOB {
        cbData: ENTROPY.len() as u32,
        pbData: ENTROPY.as_ptr() as *mut u8,
    };
    let mut data_out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };

    let ok = unsafe {
        CryptUnprotectData(
            &mut data_in,
            std::ptr::null_mut(),
            &mut entropy,
            std::ptr::null_mut(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut data_out,
        )
    };

    if ok == 0 {
        return Err(CredentialError::Crypto(format!(
            "CryptUnprotectData 失败：{}",
            std::io::Error::last_os_error()
        )));
    }

    let out = unsafe {
        std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize).to_vec()
    };
    unsafe { LocalFree(data_out.pbData as _) };

    Ok(out)
}

/// 非 Windows：仅编译兼容（本项目仅支持 Windows，NFR-21）。
#[cfg(not(windows))]
fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, CredentialError> {
    Err(CredentialError::Crypto(
        "DPAPI 仅在 Windows 可用（NFR-21：仅支持 Windows 10/11）".to_string(),
    ))
}

#[cfg(not(windows))]
fn dpapi_unprotect(_cipher: &[u8]) -> Result<Vec<u8>, CredentialError> {
    Err(CredentialError::Crypto(
        "DPAPI 仅在 Windows 可用（NFR-21：仅支持 Windows 10/11）".to_string(),
    ))
}

// ============================================================================
// 凭据引用表（业务侧只存引用）
// ============================================================================

/// 凭据引用映射（业务实体 → 凭据引用）。
///
/// 依据：4.1 E23「凭据引用（仅保存引用标识；凭据/令牌本体存于本机凭据存储，
/// 不进入数据目录、不纳入备份与同步）」。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CredentialRefMap {
    /// 主体 ID → 凭据引用。
    refs: BTreeMap<String, CredentialRef>,
}

impl CredentialRefMap {
    /// 新建。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 绑定引用。
    pub fn bind(&mut self, owner_id: &str, r: CredentialRef) {
        self.refs.insert(owner_id.to_string(), r);
    }

    /// 解除绑定。
    pub fn unbind(&mut self, owner_id: &str) -> Option<CredentialRef> {
        self.refs.remove(owner_id)
    }

    /// 查询引用。
    #[must_use]
    pub fn get(&self, owner_id: &str) -> Option<CredentialRef> {
        self.refs.get(owner_id).copied()
    }

    /// 数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.refs.len()
    }

    /// 是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.refs.is_empty()
    }

    /// 全部引用。
    #[must_use]
    pub fn all_refs(&self) -> Vec<CredentialRef> {
        self.refs.values().copied().collect()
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
        let cred_root = dir.path().join("credentials");
        let data_dir = dir.path().join("app").join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        (dir, cred_root, data_dir)
    }

    // ------------------------------------------------------------------------
    // 引用标识
    // ------------------------------------------------------------------------

    #[test]
    fn credential_ref_is_unique() {
        let a = CredentialRef::new();
        let b = CredentialRef::new();
        assert_ne!(a, b);
    }

    #[test]
    fn credential_ref_roundtrip() {
        let r = CredentialRef::new();
        let id = r.as_uuid();
        assert_eq!(CredentialRef::from_uuid(id), r);
        assert_eq!(r.as_key(), id.to_string());
    }

    #[test]
    fn credential_ref_display_is_uuid() {
        let r = CredentialRef::new();
        assert_eq!(format!("{r}"), r.as_uuid().to_string());
    }

    // ------------------------------------------------------------------------
    // 位置约束
    // ------------------------------------------------------------------------

    /// **NFR-08 / 2.3 第 13 条**：凭据区不得位于数据目录内。
    #[test]
    fn rejects_credential_root_inside_data_dir() {
        let (_d, _cred, data_dir) = setup();
        let inside = data_dir.join("credentials");
        let r = CredentialStore::open(&inside, &data_dir);
        assert!(
            matches!(r, Err(CredentialError::InvalidLocation(_))),
            "凭据区在 data 目录内必须拒绝：{r:?}"
        );
    }

    #[test]
    fn rejects_data_dir_inside_credential_root() {
        let (_d, cred, _data) = setup();
        // 反向：data 在凭据区内
        let r = CredentialStore::open(&cred, &cred.join("data"));
        assert!(
            matches!(r, Err(CredentialError::InvalidLocation(_))),
            "data 在凭据区内必须拒绝：{r:?}"
        );
    }

    #[test]
    fn accepts_credential_root_outside_data_dir() {
        let (_d, cred, data) = setup();
        let store = CredentialStore::open(&cred, &data).unwrap();
        assert!(store.root().is_dir());
    }

    // ------------------------------------------------------------------------
    // 存取（Windows DPAPI）
    // ------------------------------------------------------------------------

    #[cfg(windows)]
    #[test]
    fn store_and_load_roundtrip() {
        let (_d, cred, data) = setup();
        let store = CredentialStore::open(&cred, &data).unwrap();
        let r = CredentialRef::new();
        let secret = b"my-secret-token-12345";

        store.store(CredentialKind::EmailAuth, r, secret).unwrap();
        let loaded = store.load(CredentialKind::EmailAuth, r).unwrap();

        assert_eq!(loaded, secret, "DPAPI 往返必须一致");
    }

    #[cfg(windows)]
    #[test]
    fn stored_file_is_encrypted() {
        let (_d, cred, data) = setup();
        let store = CredentialStore::open(&cred, &data).unwrap();
        let r = CredentialRef::new();
        let secret = b"PLAINTEXT-SECRET-VALUE";

        store.store(CredentialKind::EmailAuth, r, secret).unwrap();

        let raw = std::fs::read(store.file_path(CredentialKind::EmailAuth, r)).unwrap();
        assert_ne!(raw, secret, "落盘内容不得是明文");
        assert!(
            !raw.windows(secret.len()).any(|w| w == secret),
            "落盘内容不得包含明文片段"
        );
    }

    #[cfg(windows)]
    #[test]
    fn load_missing_credential_errors() {
        let (_d, cred, data) = setup();
        let store = CredentialStore::open(&cred, &data).unwrap();
        let r = CredentialRef::new();

        let result = store.load(CredentialKind::EmailAuth, r);
        assert!(
            matches!(result, Err(CredentialError::NotFound(_))),
            "{result:?}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn remove_deletes_credential() {
        let (_d, cred, data) = setup();
        let store = CredentialStore::open(&cred, &data).unwrap();
        let r = CredentialRef::new();

        store
            .store(CredentialKind::PluginPairing, r, b"token")
            .unwrap();
        assert!(store.exists(CredentialKind::PluginPairing, r));

        store.remove(CredentialKind::PluginPairing, r).unwrap();
        assert!(!store.exists(CredentialKind::PluginPairing, r));
    }

    /// **2.2**：解绑邮箱时凭据立即删除。
    #[cfg(windows)]
    #[test]
    fn unbind_removes_credential_immediately() {
        let (_d, cred, data) = setup();
        let store = CredentialStore::open(&cred, &data).unwrap();
        let r = CredentialRef::new();

        store.store(CredentialKind::EmailAuth, r, b"auth").unwrap();
        store.remove(CredentialKind::EmailAuth, r).unwrap();

        assert!(
            !store.exists(CredentialKind::EmailAuth, r),
            "解绑后凭据必须立即删除"
        );
        assert!(store.load(CredentialKind::EmailAuth, r).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn remove_nonexistent_is_ok() {
        let (_d, cred, data) = setup();
        let store = CredentialStore::open(&cred, &data).unwrap();
        // 删除不存在的凭据不应报错
        store.remove(CredentialKind::EmailAuth, CredentialRef::new()).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn list_returns_stored_refs() {
        let (_d, cred, data) = setup();
        let store = CredentialStore::open(&cred, &data).unwrap();

        let r1 = CredentialRef::new();
        let r2 = CredentialRef::new();
        store.store(CredentialKind::EmailAuth, r1, b"a").unwrap();
        store.store(CredentialKind::EmailAuth, r2, b"b").unwrap();

        let refs = store.list(CredentialKind::EmailAuth).unwrap();
        assert_eq!(refs.len(), 2);
        assert!(refs.contains(&r1));
        assert!(refs.contains(&r2));
    }

    #[cfg(windows)]
    #[test]
    fn kinds_are_isolated() {
        let (_d, cred, data) = setup();
        let store = CredentialStore::open(&cred, &data).unwrap();
        let r = CredentialRef::new();

        store.store(CredentialKind::EmailAuth, r, b"email").unwrap();

        assert!(store.exists(CredentialKind::EmailAuth, r));
        assert!(
            !store.exists(CredentialKind::PluginPairing, r),
            "不同用途的凭据应隔离"
        );
    }

    #[cfg(windows)]
    #[test]
    fn clear_kind_removes_all() {
        let (_d, cred, data) = setup();
        let store = CredentialStore::open(&cred, &data).unwrap();

        for _ in 0..3 {
            store
                .store(CredentialKind::PluginPairing, CredentialRef::new(), b"t")
                .unwrap();
        }
        assert_eq!(store.list(CredentialKind::PluginPairing).unwrap().len(), 3);

        let n = store.clear_kind(CredentialKind::PluginPairing).unwrap();
        assert_eq!(n, 3);
        assert_eq!(store.list(CredentialKind::PluginPairing).unwrap().len(), 0);
    }

    #[test]
    fn list_on_missing_dir_returns_empty() {
        let (_d, cred, data) = setup();
        let store = CredentialStore::open(&cred, &data).unwrap();
        assert!(store.list(CredentialKind::DeviceKey).unwrap().is_empty());
    }

    // ------------------------------------------------------------------------
    // 凭据用途
    // ------------------------------------------------------------------------

    #[test]
    fn credential_kinds_have_distinct_dirs() {
        let kinds = [
            CredentialKind::EmailAuth,
            CredentialKind::PluginPairing,
            CredentialKind::DeviceKey,
            CredentialKind::RecoveryKeyMaterial,
        ];
        let mut dirs: Vec<&str> = kinds.iter().map(|k| k.dir_name()).collect();
        dirs.sort_unstable();
        dirs.dedup();
        assert_eq!(dirs.len(), 4, "各用途目录名必须互不相同");
    }

    // ------------------------------------------------------------------------
    // 引用映射
    // ------------------------------------------------------------------------

    #[test]
    fn ref_map_bind_and_unbind() {
        let mut m = CredentialRefMap::new();
        let r = CredentialRef::new();

        m.bind("email-account-1", r);
        assert_eq!(m.get("email-account-1"), Some(r));
        assert_eq!(m.len(), 1);

        assert_eq!(m.unbind("email-account-1"), Some(r));
        assert!(m.is_empty());
    }

    #[test]
    fn ref_map_unbind_missing_returns_none() {
        let mut m = CredentialRefMap::new();
        assert_eq!(m.unbind("nonexistent"), None);
    }

    #[test]
    fn ref_map_all_refs() {
        let mut m = CredentialRefMap::new();
        let r1 = CredentialRef::new();
        let r2 = CredentialRef::new();
        m.bind("a", r1);
        m.bind("b", r2);

        let all = m.all_refs();
        assert_eq!(all.len(), 2);
        assert!(all.contains(&r1));
        assert!(all.contains(&r2));
    }

    /// **4.1 E23**：业务表只存引用标识，不存凭据本体。
    #[test]
    fn ref_map_serializes_only_refs() {
        let mut m = CredentialRefMap::new();
        m.bind("owner", CredentialRef::new());

        let json = serde_json::to_string(&m).unwrap();
        // 序列化结果只含 UUID，不含任何凭据明文
        assert!(json.contains("refs"));
        assert!(!json.contains("password"), "不得含凭据明文");
        assert!(!json.contains("token"), "不得含凭据明文");

        let back: CredentialRefMap = serde_json::from_str(&json).unwrap();
        assert_eq!(back, m);
    }

    // ------------------------------------------------------------------------
    // 凭据不落入 data 目录
    // ------------------------------------------------------------------------

    #[cfg(windows)]
    #[test]
    fn credentials_never_written_to_data_dir() {
        let (_d, cred, data) = setup();
        let store = CredentialStore::open(&cred, &data).unwrap();
        let r = CredentialRef::new();

        store.store(CredentialKind::EmailAuth, r, b"secret").unwrap();

        // data 目录内不得出现任何凭据文件
        let mut found = Vec::new();
        for e in std::fs::read_dir(&data).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "dpapi") {
                found.push(p);
            }
        }
        assert!(found.is_empty(), "data 目录不得含凭据文件：{found:?}");
    }
}
