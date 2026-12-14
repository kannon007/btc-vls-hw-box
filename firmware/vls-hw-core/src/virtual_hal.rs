//! Virtual in-memory HAL backends for `no_std` Cortex-M7 QEMU (`vls-hw-qemu`),
//! host emulator (`bridge/vls-hw-emu`), and unit/fuzz/adversarial tests.
//!
//! Never compiled into production STM32H743 builds (gated behind `#[cfg(any(test, feature = "virtual-hal"))]`).

use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::hal::{
    ApprovalPrompt, ButtonEvent, ButtonInputHal, DashboardState, DisplayUiHal, EntropyHal, FramHal,
    HalError, IndicatorState, ModeSwitchHal, NorFlashHal, OperatingMode, RtcClockHal, SeCounterHal,
    SecurityAlarm,
};

type HmacSha256 = Hmac<Sha256>;

/// Default FM25V10 FRAM capacity (128 KiB).
pub const DEFAULT_FRAM_CAPACITY: usize = 128 * 1024;
/// Default W25Q64JV QSPI NOR Flash capacity (8 MiB).
pub const DEFAULT_NOR_CAPACITY: usize = 8 * 1024 * 1024;
/// Default W25Q64JV erase sector size (4 KiB).
pub const DEFAULT_NOR_SECTOR_SIZE: usize = 4096;

/// In-RAM virtual SPI FRAM with optional byte-exact power-loss tearing fault injector.
#[derive(Clone)]
pub struct MemFram {
    data: Vec<u8>,
    /// If `Some(n)`, the FRAM cuts power after writing `n` more bytes (returning `HalError::Io`).
    tear_after_bytes: Option<usize>,
    total_bytes_written: usize,
}

impl MemFram {
    /// Allocate a blank FRAM image initialized to `0xFF`.
    pub fn new(capacity: usize) -> Self {
        Self { data: vec![0xFF; capacity], tear_after_bytes: None, total_bytes_written: 0 }
    }

    /// Allocate a 128 KiB virtual FM25V10 FRAM.
    pub fn new_fm25v10() -> Self {
        Self::new(DEFAULT_FRAM_CAPACITY)
    }

    /// Clone raw FRAM bytes (for snapshotting / rollback attack simulation).
    pub fn snapshot(&self) -> Vec<u8> {
        self.data.clone()
    }

    /// Construct from an existing raw FRAM byte image.
    pub fn from_snapshot(data: Vec<u8>) -> Self {
        Self { data, tear_after_bytes: None, total_bytes_written: 0 }
    }

    /// Arm a deterministic power-loss tear after `remaining_bytes` bytes are written.
    pub fn arm_power_loss_after(&mut self, remaining_bytes: usize) {
        self.tear_after_bytes = Some(remaining_bytes);
    }

    /// Disarm power-loss fault injection.
    pub fn disarm_power_loss(&mut self) {
        self.tear_after_bytes = None;
    }

    /// Return total cumulative bytes written (useful for tearing fuzz sweep).
    pub fn total_bytes_written(&self) -> usize {
        self.total_bytes_written
    }

    /// Corrupt a specific byte directly (for tamper testing).
    pub fn corrupt_byte(&mut self, offset: usize) {
        self.data[offset] ^= 0xFF;
    }
}

impl FramHal for MemFram {
    fn capacity(&self) -> usize {
        self.data.len()
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), HalError> {
        let end = offset.checked_add(buf.len()).ok_or(HalError::OutOfBounds)?;
        if end > self.data.len() {
            return Err(HalError::OutOfBounds);
        }
        buf.copy_from_slice(&self.data[offset..end]);
        Ok(())
    }

    fn write(&mut self, offset: usize, data: &[u8]) -> Result<(), HalError> {
        let end = offset.checked_add(data.len()).ok_or(HalError::OutOfBounds)?;
        if end > self.data.len() {
            return Err(HalError::OutOfBounds);
        }
        if let Some(limit) = self.tear_after_bytes {
            if data.len() > limit {
                // Write ONLY `limit` bytes before power cuts mid-SPI transfer!
                self.data[offset..offset + limit].copy_from_slice(&data[..limit]);
                self.total_bytes_written += limit;
                self.tear_after_bytes = Some(0);
                return Err(HalError::Io("injected power-loss tear"));
            }
            self.tear_after_bytes = Some(limit - data.len());
        }
        self.data[offset..end].copy_from_slice(data);
        self.total_bytes_written += data.len();
        Ok(())
    }

    fn sync(&mut self) -> Result<(), HalError> {
        Ok(())
    }
}

/// In-RAM virtual W25Q64JV QSPI NOR Flash enforcing sector erase & AND-only bit programming.
#[derive(Clone)]
pub struct MemNorFlash {
    data: Vec<u8>,
    sector_size: usize,
    tear_after_bytes: Option<usize>,
}

impl MemNorFlash {
    /// Allocate a blank NOR Flash image (`0xFF` erased state).
    pub fn new(capacity: usize, sector_size: usize) -> Self {
        Self { data: vec![0xFF; capacity], sector_size, tear_after_bytes: None }
    }

    /// Allocate a virtual 8 MiB W25Q64JV NOR Flash (4 KiB sectors).
    pub fn new_w25q64jv() -> Self {
        Self::new(DEFAULT_NOR_CAPACITY, DEFAULT_NOR_SECTOR_SIZE)
    }

    /// Allocate a compact virtual NOR Flash (e.g. 256 KiB for tight-SRAM QEMU tests).
    pub fn new_compact(capacity: usize) -> Self {
        Self::new(capacity, DEFAULT_NOR_SECTOR_SIZE)
    }

    pub fn snapshot(&self) -> Vec<u8> {
        self.data.clone()
    }

    pub fn from_snapshot(data: Vec<u8>, sector_size: usize) -> Self {
        Self { data, sector_size, tear_after_bytes: None }
    }

    pub fn arm_power_loss_after(&mut self, remaining_bytes: usize) {
        self.tear_after_bytes = Some(remaining_bytes);
    }

    pub fn corrupt_byte(&mut self, offset: usize) {
        self.data[offset] ^= 0x5A;
    }
}

impl NorFlashHal for MemNorFlash {
    fn capacity(&self) -> usize {
        self.data.len()
    }

    fn sector_size(&self) -> usize {
        self.sector_size
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), HalError> {
        let end = offset.checked_add(buf.len()).ok_or(HalError::OutOfBounds)?;
        if end > self.data.len() {
            return Err(HalError::OutOfBounds);
        }
        buf.copy_from_slice(&self.data[offset..end]);
        Ok(())
    }

    fn erase_sector(&mut self, sector_offset: usize) -> Result<(), HalError> {
        if sector_offset % self.sector_size != 0 {
            return Err(HalError::Unaligned);
        }
        let end = sector_offset.checked_add(self.sector_size).ok_or(HalError::OutOfBounds)?;
        if end > self.data.len() {
            return Err(HalError::OutOfBounds);
        }
        self.data[sector_offset..end].fill(0xFF);
        Ok(())
    }

    fn program(&mut self, offset: usize, data: &[u8]) -> Result<(), HalError> {
        let end = offset.checked_add(data.len()).ok_or(HalError::OutOfBounds)?;
        if end > self.data.len() {
            return Err(HalError::OutOfBounds);
        }
        let write_len = if let Some(limit) = self.tear_after_bytes {
            if data.len() > limit {
                for (dst, &src) in self.data[offset..offset + limit].iter_mut().zip(data.iter()) {
                    *dst &= src;
                }
                self.tear_after_bytes = Some(0);
                return Err(HalError::Io("injected NOR power-loss tear"));
            }
            self.tear_after_bytes = Some(limit - data.len());
            data.len()
        } else {
            data.len()
        };
        // Real NOR flash programming can only clear bits (1 -> 0).
        for (dst, &src) in self.data[offset..offset + write_len].iter_mut().zip(data.iter()) {
            *dst &= src;
        }
        Ok(())
    }

    fn sync(&mut self) -> Result<(), HalError> {
        Ok(())
    }
}

/// Virtual ATECC608B Secure Element monotonic counter + HMAC-SHA256 slot simulator.
#[derive(Clone)]
pub struct SoftSeCounter {
    counter: u64,
    master_secret: [u8; 32],
    fail_next_increment: bool,
}

impl SoftSeCounter {
    /// Create a virtual SE initialized at counter `0` with a 32-byte internal slot secret.
    pub fn new(master_secret: [u8; 32]) -> Self {
        Self { counter: 0, master_secret, fail_next_increment: false }
    }

    /// Create at a specific counter value (for restoring across virtual reboots).
    pub fn with_counter(master_secret: [u8; 32], counter: u64) -> Self {
        Self { counter, master_secret, fail_next_increment: false }
    }

    /// Read current counter value directly.
    pub fn counter(&self) -> u64 {
        self.counter
    }

    /// Simulate power loss right before SE counter increment completes.
    pub fn fail_next_increment(&mut self) {
        self.fail_next_increment = true;
    }
}

impl SeCounterHal for SoftSeCounter {
    fn read_counter(&mut self) -> Result<u64, HalError> {
        Ok(self.counter)
    }

    fn increment_counter(&mut self) -> Result<u64, HalError> {
        if self.fail_next_increment {
            self.fail_next_increment = false;
            return Err(HalError::Io("injected power loss before SE increment"));
        }
        self.counter = self.counter.checked_add(1).ok_or(HalError::SeCounterExhausted)?;
        Ok(self.counter)
    }

    fn compute_state_mac(
        &mut self,
        generation: u64,
        state_root: &[u8; 32],
    ) -> Result<[u8; 32], HalError> {
        let mut mac = <HmacSha256 as Mac>::new_from_slice(&self.master_secret)
            .map_err(|_| HalError::SeAuthFailed)?;
        mac.update(b"ATECC608B-STATE-MAC-V1");
        mac.update(&generation.to_be_bytes());
        mac.update(state_root);
        let res = mac.finalize().into_bytes();
        let mut out = [0u8; 32];
        out.copy_from_slice(&res);
        Ok(out)
    }

    fn derive_storage_key(&mut self, context: &[u8]) -> Result<[u8; 32], HalError> {
        let mut mac = <HmacSha256 as Mac>::new_from_slice(&self.master_secret)
            .map_err(|_| HalError::SeAuthFailed)?;
        mac.update(b"ATECC608B-KDF-V1");
        mac.update(context);
        let res = mac.finalize().into_bytes();
        let mut out = [0u8; 32];
        out.copy_from_slice(&res);
        Ok(out)
    }
}

/// Controllable virtual VBAT RTC clock.
#[derive(Clone)]
pub struct VirtualClock {
    unix_secs: u64,
    uptime_ms: u64,
}

impl VirtualClock {
    pub fn new(unix_secs: u64) -> Self {
        Self { unix_secs, uptime_ms: 0 }
    }

    pub fn advance_secs(&mut self, secs: u64) {
        self.unix_secs = self.unix_secs.saturating_add(secs);
        self.uptime_ms = self.uptime_ms.saturating_add(secs.saturating_mul(1000));
    }

    /// Deliberately regress raw RTC time (tests that `HardwareClock` refuses regression!).
    pub fn set_raw_unix_secs(&mut self, unix_secs: u64) {
        self.unix_secs = unix_secs;
    }
}

impl RtcClockHal for VirtualClock {
    fn unix_timestamp_secs(&mut self) -> Result<u64, HalError> {
        Ok(self.unix_secs)
    }

    fn monotonic_millis(&mut self) -> u64 {
        self.uptime_ms
    }
}

/// Deterministic SHA-256 CTR PRNG implementing `EntropyHal` (for reproducible QEMU/host tests only).
#[derive(Clone)]
pub struct VirtualEntropy {
    seed: [u8; 32],
    counter: u64,
}

impl VirtualEntropy {
    pub fn new(seed: [u8; 32]) -> Self {
        Self { seed, counter: 0 }
    }
}

impl EntropyHal for VirtualEntropy {
    fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), HalError> {
        let mut offset = 0usize;
        while offset < dest.len() {
            let mut h = Sha256::new();
            h.update(self.seed);
            h.update(self.counter.to_be_bytes());
            let block = h.finalize();
            self.counter += 1;
            let take = (dest.len() - offset).min(32);
            dest[offset..offset + take].copy_from_slice(&block[..take]);
            offset += take;
        }
        Ok(())
    }
}

/// Virtual physical mode switch.
#[derive(Clone)]
pub struct VirtualModeSwitch {
    pub mode: OperatingMode,
}

impl VirtualModeSwitch {
    pub fn new(mode: OperatingMode) -> Self {
        Self { mode }
    }
}

impl ModeSwitchHal for VirtualModeSwitch {
    fn current_mode(&mut self) -> OperatingMode {
        self.mode
    }
}

/// Scriptable virtual 4-button input driver.
#[derive(Clone)]
pub struct VirtualButtons {
    queue: VecDeque<Option<ButtonEvent>>,
    default_event: Option<ButtonEvent>,
}

impl VirtualButtons {
    /// Default fail-closed (returns `None` = timeout when queue is empty).
    pub fn new_timeout_default() -> Self {
        Self { queue: VecDeque::new(), default_event: None }
    }

    /// Always return `default_event` when queue is empty.
    pub fn new_with_default(default_event: Option<ButtonEvent>) -> Self {
        Self { queue: VecDeque::new(), default_event }
    }

    /// Enqueue a specific next button press (`None` simulates timeout).
    pub fn push(&mut self, evt: Option<ButtonEvent>) {
        self.queue.push_back(evt);
    }

    /// Change default response when queue is empty.
    pub fn set_default(&mut self, default_event: Option<ButtonEvent>) {
        self.default_event = default_event;
    }
}

impl ButtonInputHal for VirtualButtons {
    fn poll_button(&mut self, _timeout_ms: u32) -> Option<ButtonEvent> {
        if let Some(evt) = self.queue.pop_front() {
            evt
        } else {
            self.default_event
        }
    }
}

/// Recording virtual ST7789 display + LED + buzzer driver.
#[derive(Clone, Default)]
pub struct VirtualDisplayUi {
    pub dashboards: Vec<DashboardState>,
    pub prompts: Vec<ApprovalPrompt>,
    pub alarms: Vec<SecurityAlarm>,
    pub indicator: Option<IndicatorState>,
}

impl DisplayUiHal for VirtualDisplayUi {
    fn render_dashboard(&mut self, status: &DashboardState) {
        self.dashboards.push(status.clone());
    }

    fn render_approval_prompt(&mut self, prompt: &ApprovalPrompt) {
        self.prompts.push(prompt.clone());
    }

    fn render_alarm(&mut self, alarm: &SecurityAlarm) {
        self.alarms.push(alarm.clone());
    }

    fn set_led_buzzer(&mut self, state: IndicatorState) {
        self.indicator = Some(state);
    }
}
