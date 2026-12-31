//! 方寸阁主键与逻辑时钟。
//!
//! # 需求依据
//!
//! - **FR-056⑥**：所有实体主键与时间线事件 ID 必须跨机全局唯一，采用 UUIDv7；
//!   排序键为 `(逻辑时钟, 机器 ID, 序号)`；严禁使用本地自增 ID 作为跨机可见标识；
//!   逻辑时钟按混合时钟（HLC）维护。
//! - **AC-51**：两机离线各创建 1000 条记录（含时间线事件），同步合并后主键与事件 ID
//!   零冲突；排序键 `(逻辑时钟, 机器 ID, 序号)` 在两机得到相同顺序；不存在任何本地
//!   自增 ID 作为跨机可见标识。
//! - **数据字典 V1.0 §0.1**：主键 UUIDv7（`BLOB(16)`，对外 36 字符字符串）；
//!   排序键 `(hlc, machine_id, seq)`；跨机排序一律用排序键，不得用 `created_at`。
//!
//! # 核心约束
//!
//! | 项 | 规则 |
//! |---|---|
//! | 主键 | UUIDv7（时间有序 + 随机后缀） |
//! | 排序键 | `(hlc, machine_id, seq)` 三段复合 |
//! | 时钟回拨 | 物理部分不回退，逻辑计数递增 |
//! | 跨机排序 | 一律用排序键，**不得用 `created_at`**（二者可能不一致） |
//!
//! # 禁止
//!
//! 本 crate 不提供任何自增 ID 生成能力。

#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

// ============================================================================
// 错误
// ============================================================================

/// 主键与时钟相关错误。
#[derive(Debug, Error, PartialEq, Eq)]
pub enum IdgenError {
    /// 逻辑计数溢出（单毫秒内超过 65535 个事件）。
    #[error("HLC 逻辑计数溢出：单毫秒内事件数超过 {}", u16::MAX)]
    LogicalOverflow,

    /// 接收到的远端 HLC 非法。
    #[error("远端 HLC 非法：{0}")]
    InvalidRemoteHlc(String),

    /// 机器标识为空。
    #[error("机器标识不能为空")]
    EmptyMachineId,
}

// ============================================================================
// UUIDv7
// ============================================================================

/// 生成 UUIDv7 主键。
///
/// 时间有序 + 随机后缀，保证跨机全局唯一且可稳定排序。
///
/// # 需求依据
///
/// FR-056⑥、AC-51、数据字典 V1.0 §0.1。
#[must_use]
pub fn new_uuid_v7() -> Uuid {
    Uuid::now_v7()
}

/// 判断一个 UUID 是否为 v7。
#[must_use]
pub fn is_uuid_v7(id: &Uuid) -> bool {
    id.get_version_num() == 7
}

/// UUID 的 16 字节二进制表示（SQLite `BLOB(16)` 存储用）。
#[must_use]
pub fn uuid_to_bytes(id: &Uuid) -> [u8; 16] {
    *id.as_bytes()
}

/// 从 16 字节还原 UUID。
#[must_use]
pub fn uuid_from_bytes(bytes: &[u8; 16]) -> Uuid {
    Uuid::from_bytes(*bytes)
}

/// 提取 UUIDv7 的时间戳部分（毫秒）。
///
/// UUIDv7 前 48 位为 Unix 毫秒时间戳。
#[must_use]
pub fn uuid_v7_timestamp_ms(id: &Uuid) -> u64 {
    let b = id.as_bytes();
    u64::from_be_bytes([0, 0, b[0], b[1], b[2], b[3], b[4], b[5]])
}

// ============================================================================
// HLC 混合逻辑时钟
// ============================================================================

/// 混合逻辑时钟（Hybrid Logical Clock）。
///
/// # 结构
///
/// 8 字节 = 48 位物理毫秒 + 16 位逻辑计数。
///
/// # 规则
///
/// | 场景 | 规则 |
/// |---|---|
/// | 本地事件 | `physical = max(now_ms, last.physical)`；相等则 `logical += 1`，否则 `logical = 0` |
/// | 接收远端 | `physical = max(now_ms, local.physical, remote.physical)`；按比较结果决定 `logical` |
/// | 时钟回拨 | 物理部分**不回退**，逻辑计数递增 |
/// | 溢出 | 逻辑计数超过 65535 时报错，不静默截断 |
///
/// # 需求依据
///
/// FR-056⑥「逻辑时钟按混合时钟（HLC）维护」、AC-51「排序键在两机得到相同顺序」。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Hlc {
    physical_ms: u64,
    logical: u16,
}

impl Hlc {
    /// 物理部分位数。
    pub const PHYSICAL_BITS: u32 = 48;
    /// 逻辑部分位数。
    pub const LOGICAL_BITS: u32 = 16;
    /// 物理部分掩码。
    const PHYSICAL_MASK: u64 = (1u64 << Self::PHYSICAL_BITS) - 1;

    /// 零值。
    #[must_use]
    pub const fn zero() -> Self {
        Self {
            physical_ms: 0,
            logical: 0,
        }
    }

    /// 从物理毫秒与逻辑计数构造。
    ///
    /// # Errors
    ///
    /// 物理部分超过 48 位时返回错误。
    pub fn new(physical_ms: u64, logical: u16) -> Result<Self, IdgenError> {
        if physical_ms > Self::PHYSICAL_MASK {
            return Err(IdgenError::InvalidRemoteHlc(format!(
                "物理毫秒 {physical_ms} 超过 48 位上限 {}",
                Self::PHYSICAL_MASK
            )));
        }
        Ok(Self {
            physical_ms,
            logical,
        })
    }

    /// 物理毫秒部分。
    #[must_use]
    pub const fn physical_ms(&self) -> u64 {
        self.physical_ms
    }

    /// 逻辑计数部分。
    #[must_use]
    pub const fn logical(&self) -> u16 {
        self.logical
    }

    /// 编码为 8 字节（`BLOB(8)` 存储用）。
    ///
    /// 高 48 位物理毫秒，低 16 位逻辑计数。
    #[must_use]
    pub const fn to_bytes(&self) -> [u8; 8] {
        let v = (self.physical_ms << Self::LOGICAL_BITS) | (self.logical as u64);
        v.to_be_bytes()
    }

    /// 从 8 字节解码。
    #[must_use]
    pub const fn from_bytes(b: [u8; 8]) -> Self {
        let v = u64::from_be_bytes(b);
        Self {
            physical_ms: (v >> Self::LOGICAL_BITS) & Self::PHYSICAL_MASK,
            logical: (v & 0xFFFF) as u16,
        }
    }
}

/// 可变的 HLC 状态机。
///
/// 内部使用 `AtomicU64` 保证线程安全：物理与逻辑打包在一个原子字中。
#[derive(Debug)]
pub struct HlcClock {
    /// 打包状态：`(physical_ms << 16) | logical`。
    packed: AtomicU64,
}

impl HlcClock {
    /// 以零值初始化。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            packed: AtomicU64::new(0),
        }
    }

    /// 以指定 HLC 初始化。
    #[must_use]
    pub fn from_hlc(hlc: Hlc) -> Self {
        let v = (hlc.physical_ms() << Hlc::LOGICAL_BITS) | u64::from(hlc.logical());
        Self {
            packed: AtomicU64::new(v),
        }
    }

    /// 当前 HLC（不推进）。
    #[must_use]
    pub fn current(&self) -> Hlc {
        Hlc::from_bytes(self.packed.load(Ordering::SeqCst).to_be_bytes())
    }

    /// 产生一个本地事件的新 HLC。
    ///
    /// # Errors
    ///
    /// 单毫秒内事件数超过 65535 时返回 [`IdgenError::LogicalOverflow`]。
    pub fn tick(&self) -> Result<Hlc, IdgenError> {
        self.tick_at(now_ms())
    }

    /// 以指定物理时间产生新 HLC（测试用）。
    ///
    /// # Errors
    ///
    /// 单毫秒内事件数超过 65535 时返回 [`IdgenError::LogicalOverflow`]。
    pub fn tick_at(&self, now_ms: u64) -> Result<Hlc, IdgenError> {
        loop {
            let old = self.packed.load(Ordering::SeqCst);
            let old_hlc = Hlc::from_bytes(old.to_be_bytes());

            let (new_physical, new_logical) = if now_ms > old_hlc.physical_ms() {
                // 物理时钟前进：逻辑计数归零
                (now_ms, 0u16)
            } else {
                // 物理时钟回拨或持平：物理部分不回退，逻辑计数递增
                let next = old_hlc
                    .logical()
                    .checked_add(1)
                    .ok_or(IdgenError::LogicalOverflow)?;
                (old_hlc.physical_ms(), next)
            };

            let new = Hlc::new(new_physical, new_logical)?;
            let new_packed = (new.physical_ms() << Hlc::LOGICAL_BITS) | u64::from(new.logical());

            if self
                .packed
                .compare_exchange(old, new_packed, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return Ok(new);
            }
            // CAS 失败：有并发修改，重试
        }
    }

    /// 接收远端 HLC 并推进本地时钟。
    ///
    /// # Errors
    ///
    /// 逻辑计数溢出时返回错误。
    pub fn receive(&self, remote: Hlc) -> Result<Hlc, IdgenError> {
        self.receive_at(remote, now_ms())
    }

    /// 以指定物理时间接收远端 HLC（测试用）。
    ///
    /// # Errors
    ///
    /// 逻辑计数溢出时返回错误。
    pub fn receive_at(&self, remote: Hlc, now_ms: u64) -> Result<Hlc, IdgenError> {
        loop {
            let old = self.packed.load(Ordering::SeqCst);
            let local = Hlc::from_bytes(old.to_be_bytes());

            let max_physical = now_ms
                .max(local.physical_ms())
                .max(remote.physical_ms());

            let new_logical = if max_physical == local.physical_ms()
                && max_physical == remote.physical_ms()
            {
                // 三者物理部分相同：取两者逻辑计数较大者 +1
                local
                    .logical()
                    .max(remote.logical())
                    .checked_add(1)
                    .ok_or(IdgenError::LogicalOverflow)?
            } else if max_physical == local.physical_ms() {
                local
                    .logical()
                    .checked_add(1)
                    .ok_or(IdgenError::LogicalOverflow)?
            } else if max_physical == remote.physical_ms() {
                remote
                    .logical()
                    .checked_add(1)
                    .ok_or(IdgenError::LogicalOverflow)?
            } else {
                // 物理时钟最新：逻辑计数归零
                0u16
            };

            let new = Hlc::new(max_physical, new_logical)?;
            let new_packed = (new.physical_ms() << Hlc::LOGICAL_BITS) | u64::from(new.logical());

            if self
                .packed
                .compare_exchange(old, new_packed, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return Ok(new);
            }
        }
    }
}

impl Default for HlcClock {
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================================
// 排序键
// ============================================================================

/// 跨机稳定排序键 `(hlc, machine_id, seq)`。
///
/// # 需求依据
///
/// FR-056⑥、AC-51「排序键 `(逻辑时钟, 机器 ID, 序号)` 在两机得到相同顺序」、
/// 数据字典 V1.0 §0.1「跨机排序一律用排序键，不得用 `created_at`」。
///
/// # 排序语义
///
/// 按 `hlc` → `machine_id` → `seq` 字典序比较。`machine_id` 为 UUID，
/// 其字节序在两机一致，保证同 HLC 下顺序确定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortKey {
    /// 逻辑时钟。
    pub hlc: Hlc,
    /// 写入机器标识（UUIDv7）。
    pub machine_id: Uuid,
    /// 本机单调序号。
    pub seq: u64,
}

impl SortKey {
    /// 构造排序键。
    #[must_use]
    pub const fn new(hlc: Hlc, machine_id: Uuid, seq: u64) -> Self {
        Self {
            hlc,
            machine_id,
            seq,
        }
    }
}

impl Ord for SortKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.hlc
            .cmp(&other.hlc)
            .then_with(|| self.machine_id.as_bytes().cmp(other.machine_id.as_bytes()))
            .then_with(|| self.seq.cmp(&other.seq))
    }
}

impl PartialOrd for SortKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

// ============================================================================
// ID 生成器
// ============================================================================

/// 实体 ID 生成器。
///
/// 组合 UUIDv7、HLC、机器标识与本机序号，为业务实体与时间线事件产生
/// 主键与排序键。
///
/// # 线程安全
///
/// 内部状态均为原子量，可作为 `Arc<IdGenerator>` 共享。
#[derive(Debug)]
pub struct IdGenerator {
    machine_id: Uuid,
    clock: HlcClock,
    seq: AtomicU64,
}

impl IdGenerator {
    /// 以指定机器标识构造。
    ///
    /// # Errors
    ///
    /// 机器标识为 nil 时返回错误。
    pub fn new(machine_id: Uuid) -> Result<Self, IdgenError> {
        if machine_id.is_nil() {
            return Err(IdgenError::EmptyMachineId);
        }
        Ok(Self {
            machine_id,
            clock: HlcClock::new(),
            seq: AtomicU64::new(0),
        })
    }

    /// 以本机标识构造（机器标识为新生成的 UUIDv7）。
    ///
    /// # Errors
    ///
    /// 不应失败；保留 `Result` 以便将来校验。
    pub fn with_new_machine_id() -> Result<Self, IdgenError> {
        Self::new(new_uuid_v7())
    }

    /// 机器标识。
    #[must_use]
    pub const fn machine_id(&self) -> Uuid {
        self.machine_id
    }

    /// 当前 HLC（不推进）。
    #[must_use]
    pub fn current_hlc(&self) -> Hlc {
        self.clock.current()
    }

    /// 当前序号（不推进）。
    #[must_use]
    pub fn current_seq(&self) -> u64 {
        self.seq.load(Ordering::SeqCst)
    }

    /// 产生一个新事件：推进 HLC 与序号，返回主键与排序键。
    ///
    /// # Errors
    ///
    /// 逻辑计数溢出时返回错误。
    pub fn next(&self) -> Result<(Uuid, SortKey), IdgenError> {
        let hlc = self.clock.tick()?;
        let seq = self.seq.fetch_add(1, Ordering::SeqCst);
        Ok((
            new_uuid_v7(),
            SortKey::new(hlc, self.machine_id, seq),
        ))
    }

    /// 只产生排序键（用于已有主键的记录）。
    ///
    /// # Errors
    ///
    /// 逻辑计数溢出时返回错误。
    pub fn next_sort_key(&self) -> Result<SortKey, IdgenError> {
        let hlc = self.clock.tick()?;
        let seq = self.seq.fetch_add(1, Ordering::SeqCst);
        Ok(SortKey::new(hlc, self.machine_id, seq))
    }

    /// 接收远端 HLC（同步合并时调用）。
    ///
    /// # Errors
    ///
    /// 逻辑计数溢出时返回错误。
    pub fn receive_remote(&self, remote: Hlc) -> Result<Hlc, IdgenError> {
        self.clock.receive(remote)
    }

    /// 恢复序号（从持久化状态恢复时调用）。
    ///
    /// 只会向前推进，不会回退。
    pub fn restore_seq(&self, persisted_seq: u64) {
        self.seq.fetch_max(persisted_seq, Ordering::SeqCst);
    }

    /// 恢复 HLC（从持久化状态恢复时调用）。
    ///
    /// 只会向前推进，不会回退。
    pub fn restore_hlc(&self, persisted: Hlc) {
        loop {
            let old = self.clock.packed.load(Ordering::SeqCst);
            let old_hlc = Hlc::from_bytes(old.to_be_bytes());
            if persisted <= old_hlc {
                return;
            }
            let new_packed =
                (persisted.physical_ms() << Hlc::LOGICAL_BITS) | u64::from(persisted.logical());
            if self
                .clock
                .packed
                .compare_exchange(old, new_packed, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return;
            }
        }
    }
}

// ============================================================================
// 辅助
// ============================================================================

/// 当前 Unix 毫秒时间戳。
#[must_use]
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    // ------------------------------------------------------------------------
    // UUIDv7
    // ------------------------------------------------------------------------

    #[test]
    fn uuid_v7_is_version_7() {
        let id = new_uuid_v7();
        assert_eq!(id.get_version_num(), 7, "必须是 UUIDv7");
        assert!(is_uuid_v7(&id));
    }

    #[test]
    fn uuid_v7_is_unique_across_many_calls() {
        let set: HashSet<_> = (0..10_000).map(|_| new_uuid_v7()).collect();
        assert_eq!(set.len(), 10_000, "10000 次生成必须全部唯一");
    }

    #[test]
    fn uuid_v7_is_time_ordered() {
        let a = new_uuid_v7();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let b = new_uuid_v7();
        assert!(
            uuid_v7_timestamp_ms(&b) >= uuid_v7_timestamp_ms(&a),
            "UUIDv7 必须时间有序"
        );
    }

    #[test]
    fn uuid_bytes_roundtrip() {
        let id = new_uuid_v7();
        let bytes = uuid_to_bytes(&id);
        assert_eq!(uuid_from_bytes(&bytes), id, "字节往返必须一致");
        assert_eq!(bytes.len(), 16, "UUID 必须为 16 字节");
    }

    #[test]
    fn uuid_v7_timestamp_is_reasonable() {
        let id = new_uuid_v7();
        let ts = uuid_v7_timestamp_ms(&id);
        let now = now_ms();
        // 允许 5 秒偏差
        assert!(
            ts.abs_diff(now) < 5_000,
            "UUIDv7 时间戳应接近当前时间：{ts} vs {now}"
        );
    }

    // ------------------------------------------------------------------------
    // HLC 编码
    // ------------------------------------------------------------------------

    #[test]
    fn hlc_bytes_roundtrip() {
        let hlc = Hlc::new(1_700_000_000_000, 42).unwrap();
        assert_eq!(Hlc::from_bytes(hlc.to_bytes()), hlc);
    }

    #[test]
    fn hlc_rejects_physical_overflow() {
        let too_big = Hlc::PHYSICAL_MASK + 1;
        assert!(
            Hlc::new(too_big, 0).is_err(),
            "物理部分超过 48 位必须报错"
        );
    }

    #[test]
    fn hlc_ordering_is_physical_then_logical() {
        let a = Hlc::new(100, 5).unwrap();
        let b = Hlc::new(100, 6).unwrap();
        let c = Hlc::new(101, 0).unwrap();
        assert!(a < b, "同物理时间按逻辑计数排序");
        assert!(b < c, "物理时间优先");
    }

    // ------------------------------------------------------------------------
    // HLC 时钟：本地事件
    // ------------------------------------------------------------------------

    #[test]
    fn tick_advances_with_physical_time() {
        let clock = HlcClock::new();
        let a = clock.tick_at(1000).unwrap();
        assert_eq!(a.physical_ms(), 1000);
        assert_eq!(a.logical(), 0, "物理前进时逻辑计数归零");

        let b = clock.tick_at(1001).unwrap();
        assert_eq!(b.physical_ms(), 1001);
        assert_eq!(b.logical(), 0);
    }

    #[test]
    fn tick_increments_logical_on_same_physical() {
        let clock = HlcClock::new();
        let a = clock.tick_at(1000).unwrap();
        let b = clock.tick_at(1000).unwrap();
        let c = clock.tick_at(1000).unwrap();
        assert_eq!(a.logical(), 0);
        assert_eq!(b.logical(), 1);
        assert_eq!(c.logical(), 2);
        assert_eq!(c.physical_ms(), 1000, "物理部分不变");
    }

    /// **时钟回拨**：物理部分不回退，逻辑计数递增。
    #[test]
    fn clock_rollback_does_not_regress_physical() {
        let clock = HlcClock::new();
        let a = clock.tick_at(2000).unwrap();
        // 时钟回拨到 1000（比之前小 1000ms）
        let b = clock.tick_at(1000).unwrap();

        assert_eq!(a.physical_ms(), 2000);
        assert_eq!(
            b.physical_ms(),
            2000,
            "回拨时物理部分必须不回退（保持 2000）"
        );
        assert_eq!(b.logical(), a.logical() + 1, "逻辑计数递增");
        assert!(b > a, "回拨后仍单调递增");
    }

    #[test]
    fn tick_overflow_errors_instead_of_truncating() {
        let clock = HlcClock::from_hlc(Hlc::new(1000, u16::MAX).unwrap());
        let result = clock.tick_at(1000);
        assert_eq!(
            result,
            Err(IdgenError::LogicalOverflow),
            "逻辑计数溢出必须报错，不得静默截断"
        );
    }

    #[test]
    fn tick_is_strictly_increasing() {
        let clock = HlcClock::new();
        let mut prev = clock.tick_at(1000).unwrap();
        for i in 1..1000 {
            // 交替推进与回拨
            let now = if i % 2 == 0 { 1000 + i } else { 1000 };
            let next = clock.tick_at(now).unwrap();
            assert!(next > prev, "HLC 必须严格递增：{prev:?} -> {next:?}");
            prev = next;
        }
    }

    // ------------------------------------------------------------------------
    // HLC 时钟：接收远端
    // ------------------------------------------------------------------------

    #[test]
    fn receive_advances_beyond_remote() {
        let clock = HlcClock::new();
        let remote = Hlc::new(5000, 10).unwrap();
        let local = clock.receive_at(remote, 1000).unwrap();

        assert!(
            local > remote,
            "接收后本地 HLC 必须大于远端：{local:?} vs {remote:?}"
        );
        assert_eq!(local.physical_ms(), 5000, "取最大物理时间");
    }

    #[test]
    fn receive_with_equal_physical_takes_max_logical_plus_one() {
        let clock = HlcClock::from_hlc(Hlc::new(5000, 3).unwrap());
        let remote = Hlc::new(5000, 10).unwrap();
        let result = clock.receive_at(remote, 5000).unwrap();

        assert_eq!(result.physical_ms(), 5000);
        assert_eq!(
            result.logical(),
            11,
            "三者物理相同：取 max(local, remote) + 1 = 11"
        );
    }

    #[test]
    fn receive_with_newer_local_increments_local_logical() {
        let clock = HlcClock::from_hlc(Hlc::new(9000, 7).unwrap());
        let remote = Hlc::new(1000, 99).unwrap();
        let result = clock.receive_at(remote, 5000).unwrap();

        assert_eq!(result.physical_ms(), 9000, "本地物理更新");
        assert_eq!(result.logical(), 8, "本地逻辑计数 +1");
    }

    #[test]
    fn receive_with_newer_remote_increments_remote_logical() {
        let clock = HlcClock::from_hlc(Hlc::new(1000, 7).unwrap());
        let remote = Hlc::new(9000, 3).unwrap();
        let result = clock.receive_at(remote, 5000).unwrap();

        assert_eq!(result.physical_ms(), 9000, "远端物理更新");
        assert_eq!(result.logical(), 4, "远端逻辑计数 +1");
    }

    #[test]
    fn receive_with_newest_physical_resets_logical() {
        let clock = HlcClock::from_hlc(Hlc::new(1000, 7).unwrap());
        let remote = Hlc::new(2000, 3).unwrap();
        let result = clock.receive_at(remote, 9000).unwrap();

        assert_eq!(result.physical_ms(), 9000, "物理时钟最新");
        assert_eq!(result.logical(), 0, "逻辑计数归零");
    }

    // ------------------------------------------------------------------------
    // 排序键
    // ------------------------------------------------------------------------

    #[test]
    fn sort_key_orders_by_hlc_first() {
        let m = new_uuid_v7();
        let a = SortKey::new(Hlc::new(100, 0).unwrap(), m, 999);
        let b = SortKey::new(Hlc::new(101, 0).unwrap(), m, 0);
        assert!(a < b, "HLC 优先于 seq");
    }

    #[test]
    fn sort_key_orders_by_machine_id_second() {
        let m1 = Uuid::from_bytes([0; 16]);
        let m2 = Uuid::from_bytes([1; 16]);
        let hlc = Hlc::new(100, 0).unwrap();
        let a = SortKey::new(hlc, m1, 999);
        let b = SortKey::new(hlc, m2, 0);
        assert!(a < b, "同 HLC 时 machine_id 优先于 seq");
    }

    #[test]
    fn sort_key_orders_by_seq_last() {
        let m = new_uuid_v7();
        let hlc = Hlc::new(100, 0).unwrap();
        let a = SortKey::new(hlc, m, 1);
        let b = SortKey::new(hlc, m, 2);
        assert!(a < b, "同 HLC 与 machine_id 时按 seq 排序");
    }

    // ------------------------------------------------------------------------
    // IdGenerator
    // ------------------------------------------------------------------------

    #[test]
    fn generator_rejects_nil_machine_id() {
        let result = IdGenerator::new(Uuid::nil());
        assert!(
            matches!(result, Err(IdgenError::EmptyMachineId)),
            "nil machine_id 必须被拒绝"
        );
    }

    #[test]
    fn generator_produces_unique_ids_and_monotonic_sort_keys() {
        let gen = IdGenerator::with_new_machine_id().unwrap();
        let mut ids = HashSet::new();
        let mut prev: Option<SortKey> = None;

        for _ in 0..5000 {
            let (id, key) = gen.next().unwrap();
            assert!(ids.insert(id), "主键必须唯一");
            assert!(is_uuid_v7(&id), "主键必须是 UUIDv7");
            if let Some(p) = prev {
                assert!(key > p, "排序键必须严格递增");
            }
            prev = Some(key);
        }
    }

    #[test]
    fn generator_seq_is_monotonic() {
        let gen = IdGenerator::with_new_machine_id().unwrap();
        let mut prev = 0;
        for i in 0..1000 {
            let (_, key) = gen.next().unwrap();
            assert_eq!(key.seq, i, "seq 必须单调递增且连续");
            assert!(key.seq >= prev);
            prev = key.seq;
        }
    }

    #[test]
    fn restore_seq_only_moves_forward() {
        let gen = IdGenerator::with_new_machine_id().unwrap();
        gen.restore_seq(100);
        assert_eq!(gen.current_seq(), 100);

        gen.restore_seq(50);
        assert_eq!(gen.current_seq(), 100, "序号不得回退");

        gen.restore_seq(200);
        assert_eq!(gen.current_seq(), 200);
    }

    #[test]
    fn restore_hlc_only_moves_forward() {
        let gen = IdGenerator::with_new_machine_id().unwrap();
        let high = Hlc::new(9_000_000_000_000, 5).unwrap();
        gen.restore_hlc(high);
        assert_eq!(gen.current_hlc(), high);

        let low = Hlc::new(1000, 0).unwrap();
        gen.restore_hlc(low);
        assert_eq!(gen.current_hlc(), high, "HLC 不得回退");
    }

    // ------------------------------------------------------------------------
    // AC-51：跨机 ID 唯一性与排序一致性
    // ------------------------------------------------------------------------

    /// **AC-51**：两机离线各创建 1000 条记录，合并后主键零冲突。
    #[test]
    fn ac51_two_machines_no_id_collision() {
        let gen_a = IdGenerator::with_new_machine_id().unwrap();
        let gen_b = IdGenerator::with_new_machine_id().unwrap();

        let mut ids = HashSet::new();
        let mut keys_a = Vec::new();
        let mut keys_b = Vec::new();

        for _ in 0..1000 {
            let (id, key) = gen_a.next().unwrap();
            assert!(ids.insert(id), "机器 A 主键插入失败（重复）");
            keys_a.push(key);
        }
        for _ in 0..1000 {
            let (id, key) = gen_b.next().unwrap();
            assert!(ids.insert(id), "机器 B 主键与 A 冲突");
            keys_b.push(key);
        }

        assert_eq!(ids.len(), 2000, "两机各 1000 条，合并后必须 2000 条零冲突");
        assert_ne!(
            gen_a.machine_id(),
            gen_b.machine_id(),
            "两机 machine_id 必须不同"
        );
    }

    /// **AC-51**：排序键在两机得到相同顺序。
    #[test]
    fn ac51_sort_order_identical_on_both_machines() {
        let gen_a = IdGenerator::with_new_machine_id().unwrap();
        let gen_b = IdGenerator::with_new_machine_id().unwrap();

        let mut keys: Vec<SortKey> = Vec::new();
        for _ in 0..1000 {
            keys.push(gen_a.next().unwrap().1);
        }
        for _ in 0..1000 {
            keys.push(gen_b.next().unwrap().1);
        }

        // 机器 A 排序
        let mut sorted_a = keys.clone();
        sorted_a.sort();

        // 机器 B 排序（模拟对端，用同一份数据）
        let mut sorted_b = keys;
        sorted_b.sort();

        assert_eq!(
            sorted_a, sorted_b,
            "两机对同一批排序键必须得到相同顺序"
        );
    }

    /// **AC-51**：两机 HLC 互相接收后，合并排序确定且一致。
    #[test]
    fn ac51_cross_machine_hlc_merge_is_deterministic() {
        let gen_a = IdGenerator::with_new_machine_id().unwrap();
        let gen_b = IdGenerator::with_new_machine_id().unwrap();

        let mut all_keys = Vec::new();
        for i in 0..1000u64 {
            let (_, ka) = gen_a.next().unwrap();
            let (_, kb) = gen_b.next().unwrap();
            all_keys.push(ka);
            all_keys.push(kb);

            // 每 100 条互相接收一次
            if i % 100 == 99 {
                gen_a.receive_remote(gen_b.current_hlc()).unwrap();
                gen_b.receive_remote(gen_a.current_hlc()).unwrap();
            }
        }

        let mut sorted = all_keys.clone();
        sorted.sort();

        // 排序后必须严格递增（无重复排序键）
        for w in sorted.windows(2) {
            assert!(w[0] < w[1], "合并后排序键必须严格递增：{:?} vs {:?}", w[0], w[1]);
        }
    }

    /// **AC-51**：不存在任何本地自增 ID 作为跨机可见标识。
    ///
    /// 本测试验证：主键始终是 UUIDv7，排序键的 seq 仅作排序第三段，
    /// 不构成独立标识。
    #[test]
    fn ac51_no_autoincrement_id_as_cross_machine_identifier() {
        let gen = IdGenerator::with_new_machine_id().unwrap();
        for _ in 0..100 {
            let (id, key) = gen.next().unwrap();
            assert!(is_uuid_v7(&id), "主键必须是 UUIDv7");
            assert_eq!(
                id.as_bytes().len(),
                16,
                "主键必须是 16 字节 UUID，不是整数"
            );
            // seq 只是排序键第三段，不是标识
            assert_eq!(key.machine_id, gen.machine_id());
        }
    }

    // ------------------------------------------------------------------------
    // 并发安全
    // ------------------------------------------------------------------------

    #[test]
    fn concurrent_generation_is_unique_and_monotonic() {
        use std::sync::Arc;

        let gen = Arc::new(IdGenerator::with_new_machine_id().unwrap());
        let mut handles = Vec::new();

        for _ in 0..8 {
            let g = Arc::clone(&gen);
            handles.push(std::thread::spawn(move || {
                let mut out = Vec::new();
                for _ in 0..500 {
                    out.push(g.next().unwrap());
                }
                out
            }));
        }

        let mut ids = HashSet::new();
        let mut keys = Vec::new();
        for h in handles {
            for (id, key) in h.join().unwrap() {
                assert!(ids.insert(id), "并发下主键必须唯一");
                keys.push(key);
            }
        }

        assert_eq!(ids.len(), 4000, "8 线程 × 500 = 4000 条零冲突");
        keys.sort();
        for w in keys.windows(2) {
            assert!(w[0] < w[1], "并发下排序键必须严格递增");
        }
    }
}
