//! `vls-hw-core`: 100% `no_std + alloc` core firmware library for BTC VLS Hardware Box.
//!
//! Integrates real upstream Validating Lightning Signer (`vls-core`, `vls-protocol`,
//! `vls-protocol-signer`, `vls-persist`, `txoo`) with:
//! - [`persist::FramKvvPersister`]: compact `postcard` binary serialization, Ping-Pong A/B
//!   atomic FRAM Superblocks with CRC32 + monotonic `u64` generation, ATECC608B hardware
//!   anti-rollback counter + MAC binding, and ChaCha20-Poly1305 encrypted NOR Flash cold spill.
//! - [`approver::HardwareApprover`]: strictly enforcing `SimplePolicy` + `VelocityControl` +
//!   `TXOO` + physical ST7789 screen & Confirm/Reject button hard gate (including `SignAnchorspend`).
//! - [`watchdog::ChainWatchdog`]: out-of-band stalled-block and >= 25% hashrate-drop Sybil alarm.
//! - [`engine::SignerEngine`]: atomic `enter() -> handle() -> prepare() -> commit()` VLS driver.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod approver;
pub mod engine;
pub mod hal;
pub mod persist;
#[cfg(any(feature = "std", feature = "virtual-hal"))]
pub mod virtual_hal;
pub mod watchdog;

pub use approver::{
    build_enforcing_validator_factory, ApprovalAuditEntry, ApprovalContext, ApprovalDecision,
    ApproverConfig, HardwareApprover, HardwarePolicyConfig,
};
pub use engine::{
    boot_signer_fail_closed, BootSignerResult, DisplayUiHalAlarmHandle, SignerConfig, SignerEngine,
    SignerHardware,
};
pub use hal::{
    ApprovalPrompt, ButtonEvent, ButtonInputHal, DashboardState, DisplayUiHal, EntropyHal, FramHal,
    HalError, HalSendSync, HardwareClock, HardwareStartingTimeFactory, IndicatorState,
    ModeSwitchHal, NorFlashHal, OnchainOutputSummary, OperatingMode, RtcClockHal, SeCounterHal,
    SecurityAlarm,
};
pub use persist::{
    FramKvvPersister, HaltReason, PersistenceStats, FRAM_COMPACT_THRESHOLD_BYTES,
    FRAM_HOT_LOG_OFFSET, FRAM_SUPERBLOCK_A_OFFSET, FRAM_SUPERBLOCK_B_OFFSET,
    NOR_COLD_SLOT_A_OFFSET, NOR_COLD_SLOT_B_OFFSET, SUPERBLOCK_LEN,
};
pub use watchdog::{ChainWatchdog, WatchdogConfig};

// Re-export real upstream VLS crates so downstream board crates (`vls-hw-stm32h7`, `vls-hw-qemu`,
// `bridge/`) pin to the exact same VLS version and feature set.
pub use bitcoin;
pub use lightning_signer;
pub use txoo;
pub use vls_hw_transport;
pub use vls_persist;
pub use vls_protocol;
pub use vls_protocol_signer;
