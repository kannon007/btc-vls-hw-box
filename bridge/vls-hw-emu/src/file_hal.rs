//! File-backed persistent HAL implementations for `vls-hw-emu`.
//!
//! Models the physical storage separation of BTC VLS Hardware Box:
//! - `fram.bin` (128 KiB, FM25V10-GTR SPI FRAM)
//! - `nor_flash.bin` (8 MiB, W25Q64JV QSPI NOR Flash with 4 KiB sector erase & NOR bit-AND program)
//! - `atecc608b_se.json` (Separate Secure Element monotonic counter + HMAC secret — restoring an
//!   older snapshot of `fram.bin` + `nor_flash.bin` leaves the SE counter ahead and triggers genuine
//!   hardware anti-rollback HALT!)
//! - Controllable virtual 4-button input, 3-position hardware mode switch, ST7789 display capture,
//!   and VBAT RTC clock with programmable time-advance for watchdog/Sybil testing.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use hmac::{Hmac, Mac};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vls_hw_core::{
    ApprovalPrompt, ButtonEvent, ButtonInputHal, DashboardState, DisplayUiHal, EntropyHal, FramHal,
    HalError, IndicatorState, ModeSwitchHal, NorFlashHal, OperatingMode, RtcClockHal, SeCounterHal,
    SecurityAlarm,
};

type HmacSha256 = Hmac<Sha256>;

/// FM25V10-GTR SPI FRAM capacity: 128 KiB.
pub const FRAM_CAPACITY_BYTES: usize = 128 * 1024;
/// W25Q64JV QSPI NOR Flash capacity: 8 MiB.
pub const NOR_CAPACITY_BYTES: usize = 8 * 1024 * 1024;
/// W25Q64JV sector erase granularity: 4 KiB.
pub const NOR_SECTOR_SIZE_BYTES: usize = 4096;

/// File-backed 128 KiB SPI FRAM (`fram.bin`).
pub struct FileFramHal {
    file: File,
    capacity: usize,
}

impl FileFramHal {
    pub fn open_or_create(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .with_context(|| format!("failed to open FRAM image {}", path.display()))?;
        let meta = file.metadata()?;
        if meta.len() == 0 {
            let zeros = vec![0u8; FRAM_CAPACITY_BYTES];
            file.write_all(&zeros)?;
            file.sync_all()?;
        } else if (meta.len() as usize) != FRAM_CAPACITY_BYTES {
            file.set_len(FRAM_CAPACITY_BYTES as u64)?;
            file.sync_all()?;
        }
        Ok(Self { file, capacity: FRAM_CAPACITY_BYTES })
    }
}

impl FramHal for FileFramHal {
    fn capacity(&self) -> usize {
        self.capacity
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), HalError> {
        let end = offset.checked_add(buf.len()).ok_or(HalError::OutOfBounds)?;
        if end > self.capacity {
            return Err(HalError::OutOfBounds);
        }
        self.file
            .seek(SeekFrom::Start(offset as u64))
            .map_err(|_| HalError::Io("fram seek"))?;
        self.file
            .read_exact(buf)
            .map_err(|_| HalError::Io("fram read"))?;
        Ok(())
    }

    fn write(&mut self, offset: usize, data: &[u8]) -> Result<(), HalError> {
        let end = offset.checked_add(data.len()).ok_or(HalError::OutOfBounds)?;
        if end > self.capacity {
            return Err(HalError::OutOfBounds);
        }
        self.file
            .seek(SeekFrom::Start(offset as u64))
            .map_err(|_| HalError::Io("fram seek"))?;
        self.file
            .write_all(data)
            .map_err(|_| HalError::Io("fram write"))?;
        Ok(())
    }

    fn sync(&mut self) -> Result<(), HalError> {
        self.file.sync_all().map_err(|_| HalError::Io("fram sync"))
    }
}

/// File-backed 8 MiB QSPI NOR Flash (`nor_flash.bin`) enforcing 4 KiB sector erase (`0xFF`)
/// and authentic NOR flash bit-AND programming (`stored &= data`).
pub struct FileNorFlashHal {
    file: File,
    capacity: usize,
    sector_size: usize,
}

impl FileNorFlashHal {
    pub fn open_or_create(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .with_context(|| format!("failed to open NOR flash image {}", path.display()))?;
        let meta = file.metadata()?;
        if meta.len() == 0 {
            let erased = vec![0xFFu8; NOR_CAPACITY_BYTES];
            file.write_all(&erased)?;
            file.sync_all()?;
        } else if (meta.len() as usize) != NOR_CAPACITY_BYTES {
            file.set_len(NOR_CAPACITY_BYTES as u64)?;
            file.sync_all()?;
        }
        Ok(Self {
            file,
            capacity: NOR_CAPACITY_BYTES,
            sector_size: NOR_SECTOR_SIZE_BYTES,
        })
    }
}

impl NorFlashHal for FileNorFlashHal {
    fn capacity(&self) -> usize {
        self.capacity
    }

    fn sector_size(&self) -> usize {
        self.sector_size
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), HalError> {
        let end = offset.checked_add(buf.len()).ok_or(HalError::OutOfBounds)?;
        if end > self.capacity {
            return Err(HalError::OutOfBounds);
        }
        self.file
            .seek(SeekFrom::Start(offset as u64))
            .map_err(|_| HalError::Io("nor seek"))?;
        self.file
            .read_exact(buf)
            .map_err(|_| HalError::Io("nor read"))?;
        Ok(())
    }

    fn erase_sector(&mut self, sector_offset: usize) -> Result<(), HalError> {
        if sector_offset % self.sector_size != 0 {
            return Err(HalError::Unaligned);
        }
        let end = sector_offset
            .checked_add(self.sector_size)
            .ok_or(HalError::OutOfBounds)?;
        if end > self.capacity {
            return Err(HalError::OutOfBounds);
        }
        let erased = vec![0xFFu8; self.sector_size];
        self.file
            .seek(SeekFrom::Start(sector_offset as u64))
            .map_err(|_| HalError::Io("nor erase seek"))?;
        self.file
            .write_all(&erased)
            .map_err(|_| HalError::Io("nor erase write"))?;
        Ok(())
    }

    fn program(&mut self, offset: usize, data: &[u8]) -> Result<(), HalError> {
        let end = offset.checked_add(data.len()).ok_or(HalError::OutOfBounds)?;
        if end > self.capacity {
            return Err(HalError::OutOfBounds);
        }
        let mut existing = vec![0u8; data.len()];
        self.file
            .seek(SeekFrom::Start(offset as u64))
            .map_err(|_| HalError::Io("nor program read seek"))?;
        self.file
            .read_exact(&mut existing)
            .map_err(|_| HalError::Io("nor program read"))?;
        for (slot, &b) in existing.iter_mut().zip(data.iter()) {
            *slot &= b;
        }
        self.file
            .seek(SeekFrom::Start(offset as u64))
            .map_err(|_| HalError::Io("nor program write seek"))?;
        self.file
            .write_all(&existing)
            .map_err(|_| HalError::Io("nor program write"))?;
        Ok(())
    }

    fn sync(&mut self) -> Result<(), HalError> {
        self.file.sync_all().map_err(|_| HalError::Io("nor sync"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedSeState {
    counter: u64,
    secret_hex: String,
}

/// Separate file-backed ATECC608B Secure Element monotonic counter + keyed MAC (`atecc608b_se.json`).
pub struct FileSeCounterHal {
    path: PathBuf,
    counter: u64,
    secret: [u8; 32],
}

impl FileSeCounterHal {
    pub fn open_or_create(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        if path.exists() {
            let raw = fs::read_to_string(path)?;
            let st: PersistedSeState = serde_json::from_str(&raw)?;
            let secret_bytes = hex::decode(&st.secret_hex)?;
            let mut secret = [0u8; 32];
            secret.copy_from_slice(&secret_bytes);
            Ok(Self { path: path.to_path_buf(), counter: st.counter, secret })
        } else {
            let mut secret = [0u8; 32];
            OsRng.fill_bytes(&mut secret);
            let me = Self { path: path.to_path_buf(), counter: 0, secret };
            me.persist().map_err(|e| anyhow::anyhow!("{}", e))?;
            Ok(me)
        }
    }

    fn persist(&self) -> Result<(), HalError> {
        let st = PersistedSeState {
            counter: self.counter,
            secret_hex: hex::encode(self.secret),
        };
        let body = serde_json::to_string_pretty(&st).map_err(|_| HalError::Io("se serialize"))?;
        let tmp = self.path.with_extension("json.tmp");
        let mut f = File::create(&tmp).map_err(|_| HalError::Io("se create tmp"))?;
        f.write_all(body.as_bytes()).map_err(|_| HalError::Io("se write tmp"))?;
        f.sync_all().map_err(|_| HalError::Io("se sync tmp"))?;
        fs::rename(&tmp, &self.path).map_err(|_| HalError::Io("se rename"))?;
        Ok(())
    }
}

impl SeCounterHal for FileSeCounterHal {
    fn read_counter(&mut self) -> Result<u64, HalError> {
        Ok(self.counter)
    }

    fn increment_counter(&mut self) -> Result<u64, HalError> {
        self.counter = self.counter.checked_add(1).ok_or(HalError::SeCounterExhausted)?;
        self.persist()?;
        Ok(self.counter)
    }

    fn compute_state_mac(
        &mut self,
        generation: u64,
        state_root: &[u8; 32],
    ) -> Result<[u8; 32], HalError> {
        let mut mac = <HmacSha256 as Mac>::new_from_slice(&self.secret)
            .map_err(|_| HalError::SeAuthFailed)?;
        mac.update(b"btc-vls-hw-box/atecc608b-mac/v1");
        mac.update(&generation.to_le_bytes());
        mac.update(state_root);
        let bytes = mac.finalize().into_bytes();
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        Ok(out)
    }

    fn derive_storage_key(&mut self, context: &[u8]) -> Result<[u8; 32], HalError> {
        let mut h = Sha256::new();
        h.update(b"btc-vls-hw-box/atecc608b-kdf/v1");
        h.update(self.secret);
        h.update(context);
        let digest = h.finalize();
        let mut out = [0u8; 32];
        out.copy_from_slice(&digest);
        Ok(out)
    }
}

/// Shared observable screen, alarm, and LED state captured from `HardwareApprover`.
#[derive(Debug, Clone, Default)]
pub struct DisplayCapture {
    pub last_dashboard: Option<DashboardState>,
    pub last_prompt: Option<ApprovalPrompt>,
    pub last_alarm: Option<SecurityAlarm>,
    pub indicator: Option<IndicatorState>,
    pub prompt_count: u64,
    pub alarm_count: u64,
}

/// Virtual ST7789 display + LED/buzzer HAL writing live screen snapshots.
pub struct VirtualDisplayUi {
    capture: Arc<Mutex<DisplayCapture>>,
    state_file: Option<PathBuf>,
}

impl VirtualDisplayUi {
    pub fn new(capture: Arc<Mutex<DisplayCapture>>, state_file: Option<PathBuf>) -> Self {
        Self { capture, state_file }
    }

    fn dump_summary(&self, label: &str) {
        if let Some(ref path) = self.state_file {
            let cap = self.capture.lock().unwrap();
            let val = serde_json::json!({
                "last_event": label,
                "indicator": format!("{:?}", cap.indicator),
                "active_alarm": cap.last_alarm.as_ref().map(|a| format!("{:?}", a)),
                "prompt_count": cap.prompt_count,
                "alarm_count": cap.alarm_count,
                "last_prompt": cap.last_prompt.as_ref().map(|p| format!("{:?}", p)),
            });
            let _ = fs::write(path, serde_json::to_string_pretty(&val).unwrap_or_default());
        }
    }
}

impl DisplayUiHal for VirtualDisplayUi {
    fn render_dashboard(&mut self, status: &DashboardState) {
        {
            let mut cap = self.capture.lock().unwrap();
            cap.last_dashboard = Some(status.clone());
            if let Some(ref alarm) = status.active_alarm {
                cap.last_alarm = Some(alarm.clone());
            }
        }
        self.dump_summary("dashboard");
    }

    fn render_approval_prompt(&mut self, prompt: &ApprovalPrompt) {
        {
            let mut cap = self.capture.lock().unwrap();
            cap.last_prompt = Some(prompt.clone());
            cap.prompt_count += 1;
        }
        self.dump_summary("approval_prompt");
    }

    fn render_alarm(&mut self, alarm: &SecurityAlarm) {
        {
            let mut cap = self.capture.lock().unwrap();
            cap.last_alarm = Some(alarm.clone());
            cap.alarm_count += 1;
        }
        self.dump_summary("security_alarm");
    }

    fn set_led_buzzer(&mut self, state: IndicatorState) {
        self.capture.lock().unwrap().indicator = Some(state);
    }
}

/// Default physical button policy when no explicit button press is queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultButtonPolicy {
    /// Fail closed: reject immediately (default safe behavior for unattended emulator).
    Reject,
    /// Simulate operator walking away (return `None` -> fail-closed timeout deny).
    Timeout,
    /// Approve automatically (ONLY when explicitly enabled by a test simulating operator Confirm).
    Confirm,
}

#[derive(Debug)]
pub struct ButtonController {
    pub queue: VecDeque<Option<ButtonEvent>>,
    pub default_policy: DefaultButtonPolicy,
}

impl Default for ButtonController {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            default_policy: DefaultButtonPolicy::Reject,
        }
    }
}

/// Controllable virtual 4-button input HAL.
pub struct ControllableButtonHal {
    ctrl: Arc<Mutex<ButtonController>>,
}

impl ControllableButtonHal {
    pub fn new(ctrl: Arc<Mutex<ButtonController>>) -> Self {
        Self { ctrl }
    }
}

impl ButtonInputHal for ControllableButtonHal {
    fn poll_button(&mut self, _timeout_ms: u32) -> Option<ButtonEvent> {
        let mut ctrl = self.ctrl.lock().unwrap();
        if let Some(next) = ctrl.queue.pop_front() {
            return next;
        }
        match ctrl.default_policy {
            DefaultButtonPolicy::Reject => Some(ButtonEvent::Reject),
            DefaultButtonPolicy::Timeout => None,
            DefaultButtonPolicy::Confirm => Some(ButtonEvent::Confirm),
        }
    }
}

/// Controllable virtual 3-position hardware mode switch HAL.
pub struct ControllableModeSwitchHal {
    mode: Arc<Mutex<OperatingMode>>,
}

impl ControllableModeSwitchHal {
    pub fn new(mode: Arc<Mutex<OperatingMode>>) -> Self {
        Self { mode }
    }
}

impl ModeSwitchHal for ControllableModeSwitchHal {
    fn current_mode(&mut self) -> OperatingMode {
        *self.mode.lock().unwrap()
    }
}

/// Controllable virtual VBAT RTC clock with programmable time-advance offset.
pub struct ControllableRtcClockHal {
    boot_instant: Instant,
    offset_secs: Arc<Mutex<u64>>,
}

impl ControllableRtcClockHal {
    pub fn new(offset_secs: Arc<Mutex<u64>>) -> Self {
        Self { boot_instant: Instant::now(), offset_secs }
    }
}

impl RtcClockHal for ControllableRtcClockHal {
    fn unix_timestamp_secs(&mut self) -> Result<u64, HalError> {
        let real_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| HalError::ClockUnavailable)?
            .as_secs();
        let offset = *self.offset_secs.lock().unwrap();
        Ok(real_secs.saturating_add(offset))
    }

    fn monotonic_millis(&mut self) -> u64 {
        self.boot_instant.elapsed().as_millis() as u64
    }
}

/// Cryptographically strong OS TRNG entropy HAL.
pub struct OsEntropyHal;

impl EntropyHal for OsEntropyHal {
    fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), HalError> {
        OsRng.fill_bytes(dest);
        Ok(())
    }
}
