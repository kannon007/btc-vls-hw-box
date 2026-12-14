//! Virtual external hardware peripherals placed in `.ext_storage` (`0x2010_0000`, 3 MiB)
//! so external SPI FRAM (128 KiB) and QSPI NOR Flash (2 MiB covering Ping-Pong cold slots A & B)
//! NEVER consume any bytes of the 1 MiB STM32H743-faithful internal `RAM` region!
//!
//! Implements all `vls_hw_core::hal` traits directly on bare-metal Cortex-M7.

use core::cell::Cell;
use core::fmt::Write as _;
use critical_section::Mutex;
use hmac::{Hmac, Mac};
use rand_core::{CryptoRng, RngCore};
use sha2::{Digest, Sha256};

use vls_hw_core::hal::{
    ApprovalPrompt, ButtonEvent, ButtonInputHal, DashboardState, DisplayUiHal, EntropyHal, FramHal,
    HalError, IndicatorState, ModeSwitchHal, NorFlashHal, OperatingMode, RtcClockHal, SeCounterHal,
    SecurityAlarm,
};

use crate::cmsdk::{CmsdkTimer, CmsdkUart, UART1_BASE};

type HmacSha256 = Hmac<Sha256>;

pub const EXT_FRAM_SIZE: usize = 128 * 1024;
pub const EXT_NOR_SIZE: usize = 2 * 1024 * 1024;
pub const EXT_NOR_SECTOR: usize = 4 * 1024;

#[link_section = ".ext_storage"]
static mut EXT_FRAM_MEM: [u8; EXT_FRAM_SIZE] = [0xFFu8; EXT_FRAM_SIZE];

#[link_section = ".ext_storage"]
static mut EXT_FRAM_SNAPSHOT: [u8; EXT_FRAM_SIZE] = [0xFFu8; EXT_FRAM_SIZE];

#[link_section = ".ext_storage"]
static mut EXT_NOR_MEM: [u8; EXT_NOR_SIZE] = [0xFFu8; EXT_NOR_SIZE];

/// Virtual FM25V10 128 KiB SPI FRAM in `.ext_storage` with byte-level tearing & rollback hooks.
pub struct ExtFram {
    tear_remaining: Option<usize>,
    total_bytes_written: usize,
}

impl ExtFram {
    /// Erase virtual FRAM to factory `0xFF` state.
    pub fn new_erased() -> Self {
        unsafe {
            (*core::ptr::addr_of_mut!(EXT_FRAM_MEM)).fill(0xFF);
        }
        Self {
            tear_remaining: None,
            total_bytes_written: 0,
        }
    }

    /// Re-attach to existing FRAM contents across a simulated cold reboot.
    pub fn attach_existing() -> Self {
        Self {
            tear_remaining: None,
            total_bytes_written: 0,
        }
    }

    /// Arm byte-exact power-loss tearing after `max_bytes` are written.
    pub fn arm_tear_after(&mut self, max_bytes: usize) {
        self.tear_remaining = Some(max_bytes);
    }

    pub fn disarm_tear(&mut self) {
        self.tear_remaining = None;
    }

    pub fn total_bytes_written(&self) -> usize {
        self.total_bytes_written
    }

    /// Snapshot current raw 128 KiB FRAM bytes into `.ext_storage` snapshot buffer.
    pub fn save_snapshot() {
        unsafe {
            let src = &*core::ptr::addr_of!(EXT_FRAM_MEM);
            let dst = &mut *core::ptr::addr_of_mut!(EXT_FRAM_SNAPSHOT);
            dst.copy_from_slice(src);
        }
    }

    /// Overwrite live FRAM with older snapshot (simulates physical SPI FRAM rollback attack).
    pub fn restore_snapshot() {
        unsafe {
            let src = &*core::ptr::addr_of!(EXT_FRAM_SNAPSHOT);
            let dst = &mut *core::ptr::addr_of_mut!(EXT_FRAM_MEM);
            dst.copy_from_slice(src);
        }
    }
}

impl FramHal for ExtFram {
    fn capacity(&self) -> usize {
        EXT_FRAM_SIZE
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), HalError> {
        let end = offset.checked_add(buf.len()).ok_or(HalError::OutOfBounds)?;
        if end > EXT_FRAM_SIZE {
            return Err(HalError::OutOfBounds);
        }
        unsafe {
            let mem = &*core::ptr::addr_of!(EXT_FRAM_MEM);
            buf.copy_from_slice(&mem[offset..end]);
        }
        Ok(())
    }

    fn write(&mut self, offset: usize, data: &[u8]) -> Result<(), HalError> {
        let end = offset.checked_add(data.len()).ok_or(HalError::OutOfBounds)?;
        if end > EXT_FRAM_SIZE {
            return Err(HalError::OutOfBounds);
        }
        unsafe {
            let mem = &mut *core::ptr::addr_of_mut!(EXT_FRAM_MEM);
            if let Some(limit) = self.tear_remaining {
                if data.len() > limit {
                    mem[offset..offset + limit].copy_from_slice(&data[..limit]);
                    self.total_bytes_written += limit;
                    self.tear_remaining = Some(0);
                    return Err(HalError::Io("injected Cortex-M7 FRAM power-loss tear"));
                }
                self.tear_remaining = Some(limit - data.len());
            }
            mem[offset..end].copy_from_slice(data);
            self.total_bytes_written += data.len();
        }
        Ok(())
    }

    fn sync(&mut self) -> Result<(), HalError> {
        Ok(())
    }
}

/// Virtual W25Q64JV QSPI NOR Flash (2 MiB window covering Ping-Pong cold slots A & B)
/// in `.ext_storage`, enforcing authentic 4 KiB sector erase and `1 -> 0` bit programming.
pub struct ExtNorFlash;

impl ExtNorFlash {
    pub fn new_erased() -> Self {
        unsafe {
            (*core::ptr::addr_of_mut!(EXT_NOR_MEM)).fill(0xFF);
        }
        Self
    }

    pub fn attach_existing() -> Self {
        Self
    }
}

impl NorFlashHal for ExtNorFlash {
    fn capacity(&self) -> usize {
        EXT_NOR_SIZE
    }

    fn sector_size(&self) -> usize {
        EXT_NOR_SECTOR
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), HalError> {
        let end = offset.checked_add(buf.len()).ok_or(HalError::OutOfBounds)?;
        if end > EXT_NOR_SIZE {
            return Err(HalError::OutOfBounds);
        }
        unsafe {
            let mem = &*core::ptr::addr_of!(EXT_NOR_MEM);
            buf.copy_from_slice(&mem[offset..end]);
        }
        Ok(())
    }

    fn erase_sector(&mut self, sector_offset: usize) -> Result<(), HalError> {
        if sector_offset % EXT_NOR_SECTOR != 0 {
            return Err(HalError::Unaligned);
        }
        let end = sector_offset.checked_add(EXT_NOR_SECTOR).ok_or(HalError::OutOfBounds)?;
        if end > EXT_NOR_SIZE {
            return Err(HalError::OutOfBounds);
        }
        unsafe {
            let mem = &mut *core::ptr::addr_of_mut!(EXT_NOR_MEM);
            mem[sector_offset..end].fill(0xFF);
        }
        Ok(())
    }

    fn program(&mut self, offset: usize, data: &[u8]) -> Result<(), HalError> {
        let end = offset.checked_add(data.len()).ok_or(HalError::OutOfBounds)?;
        if end > EXT_NOR_SIZE {
            return Err(HalError::OutOfBounds);
        }
        unsafe {
            let mem = &mut *core::ptr::addr_of_mut!(EXT_NOR_MEM);
            for (dst, &src) in mem[offset..end].iter_mut().zip(data.iter()) {
                *dst &= src;
            }
        }
        Ok(())
    }

    fn sync(&mut self) -> Result<(), HalError> {
        Ok(())
    }
}

/// Persistent static ATECC608B monotonic counter surviving simulated reboots.
static SE_HARDWARE_COUNTER: Mutex<Cell<u64>> = Mutex::new(Cell::new(0));

/// Virtual ATECC608B Secure Element implementing `SeCounterHal`.
pub struct ExtSeCounter {
    master_secret: [u8; 32],
}

impl ExtSeCounter {
    pub fn reset_fresh(master_secret: [u8; 32]) -> Self {
        critical_section::with(|cs| SE_HARDWARE_COUNTER.borrow(cs).set(0));
        Self { master_secret }
    }

    pub fn attach_existing(master_secret: [u8; 32]) -> Self {
        Self { master_secret }
    }

    pub fn current_counter() -> u64 {
        critical_section::with(|cs| SE_HARDWARE_COUNTER.borrow(cs).get())
    }
}

impl SeCounterHal for ExtSeCounter {
    fn read_counter(&mut self) -> Result<u64, HalError> {
        Ok(Self::current_counter())
    }

    fn increment_counter(&mut self) -> Result<u64, HalError> {
        critical_section::with(|cs| {
            let cell = SE_HARDWARE_COUNTER.borrow(cs);
            let next = cell.get().checked_add(1).ok_or(HalError::SeCounterExhausted)?;
            cell.set(next);
            Ok(next)
        })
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

/// Real CMSDK Timer0-backed monotonic VBAT RTC clock for QEMU Cortex-M7.
pub struct QemuRtcClock {
    base_unix_secs: u64,
    start_tick: u32,
}

impl QemuRtcClock {
    pub fn new(base_unix_secs: u64, timer: &CmsdkTimer) -> Self {
        Self {
            base_unix_secs,
            start_tick: timer.raw_value(),
        }
    }
}

impl RtcClockHal for QemuRtcClock {
    fn unix_timestamp_secs(&mut self) -> Result<u64, HalError> {
        let timer = unsafe { CmsdkTimer::timer0() };
        let us = CmsdkTimer::ticks_to_us(timer.elapsed_ticks(self.start_tick));
        Ok(self.base_unix_secs.saturating_add(us / 1_000_000))
    }

    fn monotonic_millis(&mut self) -> u64 {
        let timer = unsafe { CmsdkTimer::timer0() };
        CmsdkTimer::ticks_to_us(timer.elapsed_ticks(self.start_tick)) / 1000
    }
}

/// Deterministic SHA-256 CTR PRNG implementing `EntropyHal` + `RngCore + CryptoRng`
/// for reproducible QEMU Cortex-M7 tests and Noise XK handshakes.
pub struct QemuEntropy {
    seed: [u8; 32],
    counter: u64,
}

impl QemuEntropy {
    pub fn new(seed: [u8; 32]) -> Self {
        Self { seed, counter: 0 }
    }

    fn next_block(&mut self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(self.seed);
        h.update(self.counter.to_be_bytes());
        self.counter = self.counter.wrapping_add(1);
        let digest = h.finalize();
        let mut out = [0u8; 32];
        out.copy_from_slice(&digest);
        out
    }
}

impl EntropyHal for QemuEntropy {
    fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), HalError> {
        RngCore::fill_bytes(self, dest);
        Ok(())
    }
}

impl RngCore for QemuEntropy {
    fn next_u32(&mut self) -> u32 {
        let blk = self.next_block();
        u32::from_le_bytes([blk[0], blk[1], blk[2], blk[3]])
    }

    fn next_u64(&mut self) -> u64 {
        let blk = self.next_block();
        u64::from_le_bytes(blk[0..8].try_into().unwrap())
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        let mut pos = 0;
        while pos < dest.len() {
            let blk = self.next_block();
            let take = core::cmp::min(32, dest.len() - pos);
            dest[pos..pos + take].copy_from_slice(&blk[..take]);
            pos += take;
        }
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        RngCore::fill_bytes(self, dest);
        Ok(())
    }
}

impl CryptoRng for QemuEntropy {}

/// Virtual SP3T hardware mode switch.
pub struct QemuModeSwitch {
    pub mode: OperatingMode,
}

impl QemuModeSwitch {
    pub fn enforcing() -> Self {
        Self {
            mode: OperatingMode::Enforcing,
        }
    }
}

impl ModeSwitchHal for QemuModeSwitch {
    fn current_mode(&mut self) -> OperatingMode {
        self.mode
    }
}

/// Virtual physical buttons (fail-closed `None` timeout by default).
pub struct QemuButtons {
    pub default_event: Option<ButtonEvent>,
}

impl QemuButtons {
    pub fn fail_closed_timeout() -> Self {
        Self {
            default_event: None,
        }
    }
}

impl ButtonInputHal for QemuButtons {
    fn poll_button(&mut self, _timeout_ms: u32) -> Option<ButtonEvent> {
        self.default_event
    }
}

/// Virtual ST7789 + LED/Buzzer UI streaming telemetry to UART1 (`0x4000_5000`) when verbose.
pub struct QemuDisplayUi {
    verbose_uart1: bool,
    pub last_indicator: IndicatorState,
    pub alarm_count: u32,
}

impl QemuDisplayUi {
    pub fn new(verbose_uart1: bool) -> Self {
        Self {
            verbose_uart1,
            last_indicator: IndicatorState::NormalGreen,
            alarm_count: 0,
        }
    }
}

impl DisplayUiHal for QemuDisplayUi {
    fn render_dashboard(&mut self, status: &DashboardState) {
        if self.verbose_uart1 {
            let mut u1 = unsafe { CmsdkUart::new(UART1_BASE) };
            let _ = writeln!(
                u1,
                "[UI] mode={:?} h={} ch={} gen={} fram={}/{} last={}",
                status.mode,
                status.chain_height,
                status.channel_count,
                status.generation,
                status.fram_used_bytes,
                status.fram_capacity_bytes,
                status.last_action
            );
        }
    }

    fn render_approval_prompt(&mut self, prompt: &ApprovalPrompt) {
        if self.verbose_uart1 {
            let mut u1 = unsafe { CmsdkUart::new(UART1_BASE) };
            let _ = writeln!(u1, "[UI-PROMPT] {:?}", prompt);
        }
    }

    fn render_alarm(&mut self, alarm: &SecurityAlarm) {
        self.alarm_count += 1;
        if self.verbose_uart1 {
            let mut u1 = unsafe { CmsdkUart::new(UART1_BASE) };
            let _ = writeln!(u1, "[UI-ALARM] {:?}", alarm);
        }
    }

    fn set_led_buzzer(&mut self, state: IndicatorState) {
        self.last_indicator = state;
    }
}
