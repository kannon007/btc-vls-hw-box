//! Concrete `vls_hw_core::hal` and `vls_hw_transport` implementations on STM32H743VIT6 peripherals.
//!
//! Zero mocks, zero `virtual-hal`, zero unsafe `Send/Sync` workarounds: every HAL trait maps
//! directly to real STM32H743 silicon peripherals (`SPI1`, `QUADSPI`, `I2C1`, `SPI4`, `GPIO`,
//! `RNG`, `RTC`, `ETH`, `USB2_OTG_FS`).

use alloc::format;
use rand_core::{CryptoRng, RngCore};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Bounded per-transfer idle timeout (30 s) preventing a stalled TCP/USB peer from
/// wedging `tick_watchdog()` or starving the secondary interface.
pub const TRANSPORT_IO_TIMEOUT_MS: u64 = 30_000;

use vls_hw_core::hal::{
    ApprovalPrompt, ButtonEvent, ButtonInputHal, DashboardState, DisplayUiHal, EntropyHal, FramHal,
    HalError, IndicatorState, ModeSwitchHal, NorFlashHal, OperatingMode, RtcClockHal, SeCounterHal,
    SecurityAlarm,
};
use vls_hw_transport::{TransportError, TransportRead, TransportWrite};

use crate::allocator::ALLOCATOR;
use crate::board::{ButtonsDriver, DisplayDriver, FramDriver, IndicatorsDriver, ModeSwitchDriver, SeDriver};
use crate::drivers::eth_net::EthNetStack;
use crate::drivers::fram_fm25v10::FramError;
use crate::drivers::nor_w25q64jv::{NorError, W25q64jv};
use crate::drivers::rtc_trng::{self, HardwareTrng, MonotonicRtc};
use crate::drivers::se_atecc608b::SeError;
use crate::drivers::ui_screens;
use crate::drivers::usb_cdc::UsbCdcTransport;

// ---------------------------------------------------------------------------
// 1. SPI1 FM25V10-GTR (128 KiB FRAM) -> FramHal
// ---------------------------------------------------------------------------

impl FramHal for FramDriver {
    fn capacity(&self) -> usize {
        self.capacity()
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), HalError> {
        self.read(offset, buf).map_err(|e| match e {
            FramError::OutOfBounds => HalError::OutOfBounds,
            _ => HalError::Io("SPI1 FM25V10 read failed"),
        })
    }

    fn write(&mut self, offset: usize, data: &[u8]) -> Result<(), HalError> {
        self.write(offset, data).map_err(|e| match e {
            FramError::OutOfBounds => HalError::OutOfBounds,
            _ => HalError::Io("SPI1 FM25V10 write failed"),
        })
    }

    fn sync(&mut self) -> Result<(), HalError> {
        // FM25V10 commits durably on CS rising edge (already completed inside write()).
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 2. QUADSPI W25Q64JVSSIQ (8 MiB NOR Flash) -> NorFlashHal
// ---------------------------------------------------------------------------

impl NorFlashHal for W25q64jv {
    fn capacity(&self) -> usize {
        self.capacity()
    }

    fn sector_size(&self) -> usize {
        self.sector_size()
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), HalError> {
        self.read(offset, buf).map_err(|e| match e {
            NorError::OutOfBounds => HalError::OutOfBounds,
            _ => HalError::Io("QUADSPI W25Q64JV read failed"),
        })
    }

    fn erase_sector(&mut self, sector_offset: usize) -> Result<(), HalError> {
        self.erase_sector(sector_offset).map_err(|e| match e {
            NorError::OutOfBounds => HalError::OutOfBounds,
            NorError::UnalignedSector => HalError::Unaligned,
            _ => HalError::Io("QUADSPI W25Q64JV erase failed"),
        })
    }

    fn program(&mut self, offset: usize, data: &[u8]) -> Result<(), HalError> {
        self.write(offset, data).map_err(|e| match e {
            NorError::OutOfBounds => HalError::OutOfBounds,
            _ => HalError::Io("QUADSPI W25Q64JV program failed"),
        })
    }

    fn sync(&mut self) -> Result<(), HalError> {
        // W25q64jv::write and erase_sector poll WIP=0 before returning.
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 3. I2C1 ATECC608B Secure Element -> SeCounterHal
// ---------------------------------------------------------------------------

impl SeCounterHal for SeDriver {
    fn read_counter(&mut self) -> Result<u64, HalError> {
        self.read_counter(0).map_err(|e| match e {
            SeError::CounterExhausted => HalError::SeCounterExhausted,
            _ => HalError::SeAuthFailed,
        })
    }

    fn increment_counter(&mut self) -> Result<u64, HalError> {
        self.increment_counter(0).map_err(|e| match e {
            SeError::CounterExhausted => HalError::SeCounterExhausted,
            _ => HalError::SeAuthFailed,
        })
    }

    fn compute_state_mac(
        &mut self,
        generation: u64,
        state_root: &[u8; 32],
    ) -> Result<[u8; 32], HalError> {
        let mut h = Sha256::new();
        h.update(b"ATECC608B-STATE-MAC-V1");
        h.update(generation.to_be_bytes());
        h.update(state_root);
        let digest = h.finalize();
        let mut challenge = [0u8; 32];
        challenge.copy_from_slice(&digest);
        self.compute_slot_mac(0, &challenge)
            .map_err(|_| HalError::SeAuthFailed)
    }

    fn derive_storage_key(&mut self, context: &[u8]) -> Result<[u8; 32], HalError> {
        let mut h = Sha256::new();
        h.update(b"ATECC608B-KDF-V1");
        h.update(context);
        let digest = h.finalize();
        let mut challenge = [0u8; 32];
        challenge.copy_from_slice(&digest);
        self.compute_slot_mac(1, &challenge)
            .map_err(|_| HalError::SeAuthFailed)
    }
}

// ---------------------------------------------------------------------------
// 4. VBAT Hardware RTC + Hardware TRNG -> RtcClockHal & EntropyHal
// ---------------------------------------------------------------------------

impl RtcClockHal for MonotonicRtc {
    fn unix_timestamp_secs(&mut self) -> Result<u64, HalError> {
        Ok(self.now_unix_secs())
    }

    fn monotonic_millis(&mut self) -> u64 {
        rtc_trng::uptime_ms()
    }
}

impl EntropyHal for HardwareTrng {
    fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), HalError> {
        self.fill_bytes(dest).map_err(|_| HalError::EntropyUnavailable)
    }
}

// ---------------------------------------------------------------------------
// 5. Dual-TRNG Seeded DRBG for Noise XK Ephemerals (STM32H7 TRNG + ATECC608B RNG)
// ---------------------------------------------------------------------------

#[derive(Zeroize, ZeroizeOnDrop)]
pub struct DualTrngDrbg {
    key: [u8; 32],
    counter: u64,
}

impl DualTrngDrbg {
    /// Mix 32 bytes from STM32H7 hardware TRNG with 32 bytes from ATECC608B hardware RNG.
    pub fn from_dual_entropy(stm32_trng: &[u8; 32], se_random: &[u8; 32]) -> Self {
        let mut h = Sha256::new();
        h.update(b"BTC-VLS-HW-BOX/NOISE-DRBG/V1");
        h.update(stm32_trng);
        h.update(se_random);
        let d = h.finalize();
        let mut key = [0u8; 32];
        key.copy_from_slice(&d);
        Self { key, counter: 0 }
    }

    fn next_block(&mut self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(self.key);
        h.update(self.counter.to_be_bytes());
        self.counter = self.counter.wrapping_add(1);
        let d = h.finalize();
        let mut out = [0u8; 32];
        out.copy_from_slice(&d);
        out
    }
}

impl RngCore for DualTrngDrbg {
    fn next_u32(&mut self) -> u32 {
        let b = self.next_block();
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }

    fn next_u64(&mut self) -> u64 {
        let b = self.next_block();
        u64::from_le_bytes(b[0..8].try_into().unwrap())
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        let mut pos = 0;
        while pos < dest.len() {
            let b = self.next_block();
            let take = core::cmp::min(32, dest.len() - pos);
            dest[pos..pos + take].copy_from_slice(&b[..take]);
            pos += take;
        }
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.fill_bytes(dest);
        Ok(())
    }
}

impl CryptoRng for DualTrngDrbg {}

// ---------------------------------------------------------------------------
// 6. Physical Mode Switch, Buttons, and ST7789 + LED/Buzzer Display UI
// ---------------------------------------------------------------------------

impl ModeSwitchHal for ModeSwitchDriver {
    fn current_mode(&mut self) -> OperatingMode {
        self.read_mode()
    }
}

impl ButtonInputHal for ButtonsDriver {
    fn poll_button(&mut self, timeout_ms: u32) -> Option<ButtonEvent> {
        let start = rtc_trng::uptime_ms();
        loop {
            if let Some(evt) = self.sample_once() {
                return Some(evt);
            }
            if rtc_trng::uptime_ms().saturating_sub(start) >= timeout_ms as u64 {
                return None; // Fail-closed timeout -> DENY!
            }
            // Wait ~1 ms between debounce samples without disabling interrupts
            cortex_m::asm::delay(480 * 1_000);
        }
    }
}

/// Combined ST7789 SPI4 display + Bi-color LED / Piezo Buzzer implementing `DisplayUiHal`.
pub struct Stm32DisplayUi {
    display: DisplayDriver,
    indicators: IndicatorsDriver,
}

impl Stm32DisplayUi {
    pub fn new(display: DisplayDriver, indicators: IndicatorsDriver) -> Self {
        Self { display, indicators }
    }
}

impl DisplayUiHal for Stm32DisplayUi {
    fn render_dashboard(&mut self, status: &DashboardState) {
        let heap = ALLOCATOR.stats();
        let _ = ui_screens::render_dashboard(
            &mut self.display,
            status,
            (heap.current_bytes / 1024) as u16,
            (heap.peak_bytes / 1024) as u16,
        );
    }

    fn render_approval_prompt(&mut self, prompt: &ApprovalPrompt) {
        let _ = ui_screens::render_approval_prompt(&mut self.display, prompt);
    }

    fn render_alarm(&mut self, alarm: &SecurityAlarm) {
        let _ = ui_screens::render_alarm(&mut self.display, alarm);
    }

    fn set_led_buzzer(&mut self, state: IndicatorState) {
        match state {
            IndicatorState::NormalGreen => self.indicators.set_idle_ok(),
            IndicatorState::PendingApprovalAmber => self.indicators.set_awaiting_approval(),
            IndicatorState::AlarmRed => self.indicators.set_security_alarm(false),
            IndicatorState::HaltedRedBuzzer => self.indicators.set_security_alarm(true),
        }
    }
}

// ---------------------------------------------------------------------------
// 7. Isolated Ethernet TCP & USB CDC-ACM Transport Adapters (`vls-hw-transport`)
// ---------------------------------------------------------------------------

/// `TransportRead + TransportWrite` adapter over `smoltcp` TCP socket on RMII LAN8720A.
pub struct EthTcpIo<'a> {
    eth: &'a mut EthNetStack,
}

impl<'a> EthTcpIo<'a> {
    pub fn new(eth: &'a mut EthNetStack) -> Self {
        Self { eth }
    }
}

impl<'a> TransportRead for EthTcpIo<'a> {
    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), TransportError> {
        let mut pos = 0;
        let mut last_progress = rtc_trng::uptime_ms();
        while pos < buf.len() {
            let now = rtc_trng::uptime_ms();
            self.eth.poll(now as i64);
            let n = self.eth.read_nonblocking(&mut buf[pos..]);
            if n > 0 {
                pos += n;
                last_progress = now;
            } else if !self.eth.is_peer_connected() {
                return Err(TransportError::Io(format!("ETH TCP peer disconnected")));
            } else if now.saturating_sub(last_progress) >= TRANSPORT_IO_TIMEOUT_MS {
                self.eth.abort_connection();
                return Err(TransportError::Io(format!("ETH TCP read idle timeout")));
            } else {
                cortex_m::asm::wfi();
            }
        }
        Ok(())
    }
}

impl<'a> TransportWrite for EthTcpIo<'a> {
    fn write_all(&mut self, buf: &[u8]) -> Result<(), TransportError> {
        let mut pos = 0;
        let mut last_progress = rtc_trng::uptime_ms();
        while pos < buf.len() {
            let now = rtc_trng::uptime_ms();
            self.eth.poll(now as i64);
            let n = self.eth.write_nonblocking(&buf[pos..]);
            if n > 0 {
                pos += n;
                last_progress = now;
            } else if !self.eth.is_peer_connected() {
                return Err(TransportError::Io(format!("ETH TCP peer closed during write")));
            } else if now.saturating_sub(last_progress) >= TRANSPORT_IO_TIMEOUT_MS {
                self.eth.abort_connection();
                return Err(TransportError::Io(format!("ETH TCP write idle timeout")));
            } else {
                cortex_m::asm::wfi();
            }
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), TransportError> {
        self.eth.poll(rtc_trng::uptime_ms() as i64);
        Ok(())
    }
}

/// `TransportRead + TransportWrite` adapter over non-blocking SRAM4-buffered USB2 CDC-ACM.
pub struct UsbCdcIo<'a, 'b> {
    usb: &'a mut UsbCdcTransport<'b>,
}

impl<'a, 'b> UsbCdcIo<'a, 'b> {
    pub fn new(usb: &'a mut UsbCdcTransport<'b>) -> Self {
        Self { usb }
    }
}

impl<'a, 'b> TransportRead for UsbCdcIo<'a, 'b> {
    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), TransportError> {
        let mut pos = 0;
        let mut last_progress = rtc_trng::uptime_ms();
        while pos < buf.len() {
            let now = rtc_trng::uptime_ms();
            self.usb.service_nonblocking();
            let n = self.usb.read_nonblocking(&mut buf[pos..]);
            if n > 0 {
                pos += n;
                last_progress = now;
            } else if !self.usb.is_connected() {
                return Err(TransportError::Io(format!("USB CDC host disconnected")));
            } else if now.saturating_sub(last_progress) >= TRANSPORT_IO_TIMEOUT_MS {
                return Err(TransportError::Io(format!("USB CDC read idle timeout")));
            }
        }
        Ok(())
    }
}

impl<'a, 'b> TransportWrite for UsbCdcIo<'a, 'b> {
    fn write_all(&mut self, buf: &[u8]) -> Result<(), TransportError> {
        let mut pos = 0;
        let mut last_progress = rtc_trng::uptime_ms();
        while pos < buf.len() {
            let now = rtc_trng::uptime_ms();
            self.usb.service_nonblocking();
            let n = self.usb.write_nonblocking(&buf[pos..]);
            if n > 0 {
                pos += n;
                last_progress = now;
            } else if !self.usb.is_connected() {
                return Err(TransportError::Io(format!("USB CDC host closed during write")));
            } else if now.saturating_sub(last_progress) >= TRANSPORT_IO_TIMEOUT_MS {
                return Err(TransportError::Io(format!("USB CDC write idle timeout")));
            }
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), TransportError> {
        self.usb.service_nonblocking();
        Ok(())
    }
}
