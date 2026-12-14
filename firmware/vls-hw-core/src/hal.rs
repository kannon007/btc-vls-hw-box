use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Display, Formatter};
use core::time::Duration;

use lightning_signer::prelude::Mutex;
use lightning_signer::signer::StartingTimeFactory;
use lightning_signer::util::clock::Clock;
use lightning_signer::SendSync;

/// Conditional `Send + Sync` bound matching upstream `vls-core::SendSync`.
///
/// - With `feature = "std"` (host tests, `vls-hw-emu`, `vls-hw-proxy`): requires `Send + Sync`.
/// - Without `feature = "std"` (bare-metal single-core STM32H743 / QEMU): no `Send + Sync`
///   requirement so `stm32h7xx-hal` peripheral handles work directly without `unsafe`.
#[cfg(feature = "std")]
pub trait HalSendSync: Send + Sync {}

#[cfg(feature = "std")]
impl<T: Send + Sync> HalSendSync for T {}

#[cfg(not(feature = "std"))]
pub trait HalSendSync {}

#[cfg(not(feature = "std"))]
impl<T> HalSendSync for T {}

/// Hardware Abstraction Layer errors returned by board drivers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HalError {
    /// Peripheral bus or I/O error (SPI / QSPI / I2C).
    Io(&'static str),
    /// Requested offset + length exceeds storage capacity.
    OutOfBounds,
    /// Erase or program operation violated flash alignment requirements.
    Unaligned,
    /// Secure Element authentication, MAC, or key slot failure.
    SeAuthFailed,
    /// Secure Element hardware monotonic counter reached exhaustion.
    SeCounterExhausted,
    /// VBAT Hardware RTC is not initialized or failed to read.
    ClockUnavailable,
    /// Hardware TRNG health check failed.
    EntropyUnavailable,
}

impl Display for HalError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "HAL I/O error: {}", msg),
            Self::OutOfBounds => write!(f, "HAL address out of bounds"),
            Self::Unaligned => write!(f, "HAL flash address unaligned"),
            Self::SeAuthFailed => write!(f, "Secure Element auth/MAC failed"),
            Self::SeCounterExhausted => write!(f, "Secure Element monotonic counter exhausted"),
            Self::ClockUnavailable => write!(f, "VBAT RTC clock unavailable"),
            Self::EntropyUnavailable => write!(f, "Hardware TRNG unavailable"),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for HalError {}

/// Byte-addressable high-endurance SPI FRAM driver trait (FM25V10-GTR, 128 KiB).
pub trait FramHal: HalSendSync {
    /// Total FRAM capacity in bytes (131,072 for FM25V10).
    fn capacity(&self) -> usize;

    /// Read `buf.len()` bytes starting at `offset`.
    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), HalError>;

    /// Write `data` starting at `offset` (byte-granular, zero erase delay).
    fn write(&mut self, offset: usize, data: &[u8]) -> Result<(), HalError>;

    /// Ensure all pending SPI FRAM writes are committed and CS is deasserted.
    fn sync(&mut self) -> Result<(), HalError>;
}

/// Sector-erased QSPI NOR Flash driver trait (W25Q64JV, 64 Mbit / 8 MiB).
///
/// Used exclusively for ChaCha20-Poly1305 authenticated encrypted cold snapshots.
pub trait NorFlashHal: HalSendSync {
    /// Total flash capacity in bytes (8,388,608 for W25Q64JV).
    fn capacity(&self) -> usize;

    /// Minimum erase sector size in bytes (4,096 for W25Q64JV).
    fn sector_size(&self) -> usize;

    /// Read `buf.len()` bytes starting at `offset`.
    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), HalError>;

    /// Erase the sector aligned at `sector_offset`.
    fn erase_sector(&mut self, sector_offset: usize) -> Result<(), HalError>;

    /// Program `data` starting at `offset` (caller ensures target sectors are erased).
    fn program(&mut self, offset: usize, data: &[u8]) -> Result<(), HalError>;

    /// Wait for flash WIP=0 and flush any caches.
    fn sync(&mut self) -> Result<(), HalError>;
}

/// Hardware Secure Element monotonic counter and key-bound MAC trait (ATECC608B I2C).
pub trait SeCounterHal: HalSendSync {
    /// Read the current hardware monotonic counter value.
    fn read_counter(&mut self) -> Result<u64, HalError>;

    /// Atomically increment the hardware monotonic counter and return the new value.
    ///
    /// Hardware guarantees this counter can NEVER decrement.
    fn increment_counter(&mut self) -> Result<u64, HalError>;

    /// Compute a hardware-keyed 32-byte MAC binding `(generation, state_root)`.
    ///
    /// Prevents offline forgery of FRAM Superblocks even if an attacker has raw SPI access.
    fn compute_state_mac(
        &mut self,
        generation: u64,
        state_root: &[u8; 32],
    ) -> Result<[u8; 32], HalError>;

    /// Derive a 256-bit symmetric key for encrypting NOR Flash cold snapshots.
    fn derive_storage_key(&mut self, context: &[u8]) -> Result<[u8; 32], HalError>;
}

/// VBAT-backed Hardware Real-Time Clock trait (STM32H7 32.768 kHz LSE RTC + SysTick).
pub trait RtcClockHal: HalSendSync {
    /// Current UNIX timestamp in seconds from VBAT RTC.
    fn unix_timestamp_secs(&mut self) -> Result<u64, HalError>;

    /// Monotonic uptime in milliseconds (for UI button timeout and watchdog intervals).
    fn monotonic_millis(&mut self) -> u64;
}

/// Hardware True Random Number Generator trait (STM32H7 TRNG + ATECC608B RNG mixing).
pub trait EntropyHal: HalSendSync {
    /// Fill `dest` with cryptographically strong random bytes.
    fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), HalError>;
}

/// Physical 3-position / 2-pin fail-safe hardware mode lock switch positions.
///
/// Matches canonical PCB truth table `(MODE_REC_N, MODE_SETUP_N)` (active-low on PE5/PE4):
/// - `(true,  true)  => Enforcing` (fail-safe default when neither active-low pin is asserted)
/// - `(true,  false) => Setup`
/// - `(false, true)  => Recovery`
/// - `(false, false) => FaultHalt` (hardware short / tamper -> halt all signing!)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatingMode {
    /// Normal 24/7 production routing mode: strict VLS policy + physical button gate on sweeps.
    Enforcing,
    /// Recovery mode: allows physically-confirmed on-chain recovery sweeps with warning banner.
    Recovery,
    /// Setup / pairing mode: refuses all Lightning/Bitcoin signing; allows pairing & policy config.
    Setup,
    /// Impossible active-low short `(MODE_REC_N=0, MODE_SETUP_N=0)`: hardware tamper/fault halt!
    FaultHalt,
}

impl OperatingMode {
    /// Decode the canonical active-low GPIO pin pair `(mode_rec_n_high, mode_setup_n_high)`.
    #[inline]
    pub const fn from_active_low_pins(mode_rec_n_high: bool, mode_setup_n_high: bool) -> Self {
        match (mode_rec_n_high, mode_setup_n_high) {
            (true, true) => Self::Enforcing,
            (true, false) => Self::Setup,
            (false, true) => Self::Recovery,
            (false, false) => Self::FaultHalt,
        }
    }
}

/// Hardware Mode Lock Switch driver trait.
pub trait ModeSwitchHal: HalSendSync {
    /// Sample the physical hardware mode switch GPIO pins.
    fn current_mode(&mut self) -> OperatingMode;
}

/// Debounced physical button events from the 4 mechanical switches on the enclosure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonEvent {
    /// Physical Confirm / Approve button.
    Confirm,
    /// Physical Reject / Cancel button.
    Reject,
    /// Physical Scroll Up button.
    Up,
    /// Physical Scroll Down button.
    Down,
}

/// Physical 4-button input driver trait.
pub trait ButtonInputHal: HalSendSync {
    /// Block/poll up to `timeout_ms` for a debounced physical button press.
    ///
    /// Returning `None` indicates timeout -> callers MUST fail closed (DENY).
    fn poll_button(&mut self, timeout_ms: u32) -> Option<ButtonEvent>;
}

/// Bi-color status LED + alarm buzzer indicator state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndicatorState {
    /// Healthy 24/7 enforcing operation (solid green LED, buzzer off).
    NormalGreen,
    /// Waiting for physical operator button press (blinking amber LED, single beep).
    PendingApprovalAmber,
    /// Chain stall / Sybil / hashrate drop warning (blinking red LED, periodic chirp).
    AlarmRed,
    /// Hard security halt: rollback or tamper detected (solid red LED, continuous alarm).
    HaltedRedBuzzer,
}

/// Dashboard telemetry rendered on the 2.0" ST7789 240x320 IPS screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DashboardState {
    pub mode: OperatingMode,
    pub chain_height: u32,
    pub channel_count: u32,
    pub claimable_sats: u64,
    pub offered_htlc_count: u32,
    pub offered_htlc_sats: u64,
    pub received_htlc_count: u32,
    pub received_htlc_sats: u64,
    pub generation: u64,
    pub fram_used_bytes: usize,
    pub fram_capacity_bytes: usize,
    pub active_alarm: Option<SecurityAlarm>,
    pub last_action: String,
}

/// Structured on-screen physical approval request rendered on ST7789.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalPrompt {
    /// Unknown on-chain sweep or withdrawal destination(s).
    OnchainSpend {
        mode: OperatingMode,
        outputs: Vec<OnchainOutputSummary>,
        fee_sats: u64,
        timeout_secs: u32,
    },
    /// CPFP anchor spend transaction (`SignAnchorspend`, fixes upstream #488 cleanly).
    AnchorSpend {
        mode: OperatingMode,
        dbid: u64,
        outputs: Vec<OnchainOutputSummary>,
        fee_sats: u64,
        timeout_secs: u32,
    },
    /// Lightning BOLT11/BOLT12 invoice exceeding auto-approve threshold or velocity budget.
    Invoice {
        amount_msat: u64,
        payee_hex: String,
        payment_hash_hex: String,
        description: String,
        timeout_secs: u32,
    },
    /// Keysend exceeding auto-approve threshold or velocity budget.
    Keysend {
        amount_msat: u64,
        payment_hash_hex: String,
        timeout_secs: u32,
    },
    /// Security-critical allowlist or velocity limit modification.
    PolicyChange {
        summary: String,
        timeout_secs: u32,
    },
}

/// Human-readable summary of a single unknown on-chain transaction output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnchainOutputSummary {
    pub output_index: usize,
    pub address: String,
    pub amount_sats: u64,
}

/// High-severity hardware or blockchain security alarms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecurityAlarm {
    /// FRAM/NOR generation is behind ATECC608B monotonic counter!
    RollbackDetected { stored_gen: u64, se_counter: u64 },
    /// FRAM Superblock MAC, state root, or NOR Flash AEAD authentication failed!
    TamperDetected { reason: String },
    /// No valid Bitcoin block header received within the watchdog threshold (Sybil/eclipse risk).
    ChainStalled { height: u32, elapsed_secs: u64 },
    /// Observed network block rate dropped >= 25% below target (Sybil/eclipse or severe hashrate drop).
    HashrateDrop { height: u32, drop_percent: u8 },
    /// Trusted TXOO oracle proof missing or stale.
    OracleStale { height: u32 },
}

/// ST7789 240x320 IPS display + LED + buzzer UI trait.
pub trait DisplayUiHal: HalSendSync {
    /// Render the live 24/7 routing dashboard screen.
    fn render_dashboard(&mut self, status: &DashboardState);

    /// Render a blocking physical confirmation screen for high-risk signing.
    fn render_approval_prompt(&mut self, prompt: &ApprovalPrompt);

    /// Render a full-screen red security alarm / halt screen.
    fn render_alarm(&mut self, alarm: &SecurityAlarm);

    /// Drive the physical status LED and alarm buzzer.
    fn set_led_buzzer(&mut self, state: IndicatorState);
}

/// Monotonic VBAT RTC + chain-tip-floored implementation of VLS [`Clock`].
///
/// Strictly replaces upstream `timeless_workaround`: time is sourced from the hardware VBAT RTC
/// (`RtcClockHal`), never regresses below any previously observed RTC reading, and never regresses
/// below the validated Bitcoin chain-tip header timestamp floor.
pub struct HardwareClock<R: RtcClockHal> {
    rtc: Mutex<R>,
    monotonic_floor_secs: Mutex<u64>,
}

impl<R: RtcClockHal> SendSync for HardwareClock<R> {}

impl<R: RtcClockHal> HardwareClock<R> {
    /// Create a new hardware clock with an initial floor timestamp (e.g. build/genesis floor).
    pub fn new(rtc: R, initial_floor_secs: u64) -> Self {
        Self { rtc: Mutex::new(rtc), monotonic_floor_secs: Mutex::new(initial_floor_secs) }
    }

    /// Raise the monotonic floor to at least `chain_tip_unix_secs` after a validated block header.
    pub fn advance_chain_tip_floor(&self, chain_tip_unix_secs: u64) {
        let mut floor = self.monotonic_floor_secs.lock().unwrap();
        if chain_tip_unix_secs > *floor {
            *floor = chain_tip_unix_secs;
        }
    }

    /// Return current monotonic uptime in milliseconds from the underlying RTC/SysTick HAL.
    pub fn monotonic_millis(&self) -> u64 {
        self.rtc.lock().unwrap().monotonic_millis()
    }

    /// Return the current monotonic floor in UNIX seconds.
    pub fn current_floor_secs(&self) -> u64 {
        *self.monotonic_floor_secs.lock().unwrap()
    }
}

impl<R: RtcClockHal> Clock for HardwareClock<R> {
    fn now(&self) -> Duration {
        let rtc_secs = self.rtc.lock().unwrap().unix_timestamp_secs().unwrap_or(0);
        let mut floor = self.monotonic_floor_secs.lock().unwrap();
        let effective = if rtc_secs > *floor {
            *floor = rtc_secs;
            rtc_secs
        } else {
            *floor
        };
        Duration::from_secs(effective)
    }
}

/// Hardware TRNG-backed implementation of VLS [`StartingTimeFactory`].
pub struct HardwareStartingTimeFactory<E: EntropyHal> {
    entropy: Mutex<E>,
}

impl<E: EntropyHal> SendSync for HardwareStartingTimeFactory<E> {}

impl<E: EntropyHal> HardwareStartingTimeFactory<E> {
    /// Wrap a hardware TRNG driver.
    pub fn new(entropy: E) -> Self {
        Self { entropy: Mutex::new(entropy) }
    }
}

impl<E: EntropyHal> StartingTimeFactory for HardwareStartingTimeFactory<E> {
    fn starting_time(&self) -> (u64, u32) {
        let mut buf = [0u8; 12];
        self.entropy
            .lock()
            .unwrap()
            .fill_bytes(&mut buf)
            .expect("hardware TRNG starting_time entropy failure");
        let secs = u64::from_le_bytes(buf[0..8].try_into().unwrap());
        let nanos = u32::from_le_bytes(buf[8..12].try_into().unwrap());
        (secs, nanos)
    }
}
