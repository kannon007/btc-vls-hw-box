//! STM32H743 Hardware TRNG + VBAT-backed Hardware RTC (32.768 kHz LSE) + Backup SRAM Watermark.
//!
//! Ensures the signer NEVER relies on `timeless_workaround`:
//! 1. Backup power domain (`PWR.CR1.DBP`, `PWR.CR2.BREN`) and Backup SRAM AHB4 clock
//!    (`RCC.AHB4ENR.BKPRAMEN`) are explicitly enabled BEFORE accessing `.bkpsram` (`0x3880_0000`),
//!    preventing STM32H743 BusFault/HardFault on boot.
//! 2. External 32.768 kHz LSE crystal (`PC14`/`PC15`) clocks the STM32H743 hardware `RTC`
//!    across VBAT power cycles (with bounded LSI fallback if unpopulated on a bench unit).
//! 3. Live hardware `RTC` calendar (`TR`/`DR`) is read and monotonically floored against the
//!    VBAT Backup SRAM watermark (`BKP_CLOCK`) and validated Bitcoin block header timestamps.

use core::cell::Cell;
use critical_section::Mutex;
use stm32h7xx_hal::pac::{RCC, RTC};
use stm32h7xx_hal::rng::Rng;

/// Safe firmware release floor (2026-01-01T00:00:00Z) if VBAT coin cell was freshly installed.
pub const DEFAULT_GENESIS_FLOOR_SECS: u64 = 1_767_225_600;

/// VBAT Backup SRAM (`0x3880_0000`) persistent RTC watermark structure.
#[repr(C)]
struct BackupClockWatermark {
    magic: u32,
    floor_unix_secs: u64,
    checksum: u32,
}

const BACKUP_MAGIC: u32 = 0x564C_5354; // "VLST"

#[link_section = ".bkpsram"]
static mut BKP_CLOCK: BackupClockWatermark = BackupClockWatermark {
    magic: 0,
    floor_unix_secs: 0,
    checksum: 0,
};

/// Monotonic millisecond tick counter incremented by SysTick (1 kHz).
static UPTIME_MS: Mutex<Cell<u64>> = Mutex::new(Cell::new(0));

#[inline]
pub fn on_systick_1ms() {
    critical_section::with(|cs| {
        let c = UPTIME_MS.borrow(cs);
        c.set(c.get().wrapping_add(1));
    });
}

#[inline]
pub fn uptime_ms() -> u64 {
    critical_section::with(|cs| UPTIME_MS.borrow(cs).get())
}

/// STM32H743 Hardware True Random Number Generator wrapper.
pub struct HardwareTrng {
    rng: Rng,
}

impl HardwareTrng {
    pub fn new(rng: Rng) -> Self {
        Self { rng }
    }

    /// Fill `dest` with verified hardware TRNG entropy from STM32H743 RNG peripheral.
    pub fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), ()> {
        let mut idx = 0;
        while idx < dest.len() {
            let word: u32 = self.rng.value().map_err(|_| ())?;
            let bytes = word.to_le_bytes();
            let take = core::cmp::min(4, dest.len() - idx);
            dest[idx..idx + take].copy_from_slice(&bytes[..take]);
            idx += take;
        }
        Ok(())
    }
}

/// Monotonic VBAT-backed Real-Time Clock driven by STM32H743 hardware `RTC` (32.768 kHz LSE)
/// and clamped against VBAT Backup SRAM (`0x3880_0000`) + validated chain-tip timestamps.
pub struct MonotonicRtc {
    rtc: RTC,
    floor_unix_secs: u64,
    boot_fallback_secs: u64,
}

impl MonotonicRtc {
    /// Enable Backup SRAM AHB4 clock, configure 32.768 kHz LSE + hardware `RTC` (preserving
    /// already-running VBAT calendar across power cycles), and load the BKPSRAM watermark.
    ///
    /// # Safety
    /// Caller must have already enabled backup domain write access (`PWR.CR1.DBP = 1`) and
    /// backup regulator (`PWR.CR2.BREN = 1`, `BRRDY = 1`) via `pwr.backup_regulator().freeze()`.
    pub unsafe fn init_hardware(rtc: RTC) -> Self {
        let rcc = &*RCC::ptr();

        // 1. Enable Backup SRAM AHB4 clock BEFORE any read/write to 0x3880_0000 (prevents BusFault!).
        rcc.ahb4enr.modify(|_, w| w.bkpramen().set_bit());
        cortex_m::asm::dsb();
        cortex_m::asm::isb();

        // 2. Enable APB4 RTC clock so CPU can access RTC registers.
        rcc.apb4enr.modify(|_, w| w.rtcapben().set_bit());
        cortex_m::asm::dsb();

        // 3. Configure 32.768 kHz LSE oscillator + RTC clock source if RTC is not yet running.
        if rcc.bdcr.read().rtcen().bit_is_clear() {
            // Attempt external 32.768 kHz LSE crystal (PC14/PC15) with bounded startup timeout.
            rcc.bdcr.modify(|_, w| w.lseon().on());
            let mut lse_ready = false;
            for _ in 0..2_000_000u32 {
                if rcc.bdcr.read().lserdy().is_ready() {
                    lse_ready = true;
                    break;
                }
                cortex_m::asm::nop();
            }

            if lse_ready {
                // RTCSEL = 0b01 (LSE 32.768 kHz)
                rcc.bdcr.modify(|_, w| w.rtcsel().lse().rtcen().enabled());
            } else {
                // Fallback to LSI (~32 kHz) if bench unit lacks LSE crystal populated.
                rcc.csr.modify(|_, w| w.lsion().on());
                for _ in 0..500_000u32 {
                    if rcc.csr.read().lsirdy().is_ready() {
                        break;
                    }
                }
                rcc.bdcr.modify(|_, w| w.rtcsel().lsi().rtcen().enabled());
            }
            cortex_m::asm::dsb();
        }

        // 4. Initialize RTC 1 Hz prescaler & baseline calendar ONLY if VBAT calendar not yet initialized.
        if rtc.isr.read().inits().bit_is_clear() {
            rtc.wpr.write(|w| w.bits(0xCA));
            rtc.wpr.write(|w| w.bits(0x53));

            rtc.isr.modify(|_, w| w.init().set_bit());
            for _ in 0..500_000u32 {
                if rtc.isr.read().initf().bit_is_set() {
                    break;
                }
            }

            // Enable shadow register bypass for deterministic direct calendar reads
            rtc.cr.modify(|_, w| w.bypshad().set_bit());
            // 32,768 Hz / ((127 + 1) * (255 + 1)) = 1.000 Hz exact
            rtc.prer
                .write(|w| w.prediv_s().bits(255).prediv_a().bits(127));
            // Seed initial calendar to 2026-01-01 00:00:00 UTC (Thursday = 4)
            rtc.tr.write(|w| {
                w.pm()
                    .clear_bit()
                    .ht()
                    .bits(0)
                    .hu()
                    .bits(0)
                    .mnt()
                    .bits(0)
                    .mnu()
                    .bits(0)
                    .st()
                    .bits(0)
                    .su()
                    .bits(0)
            });
            rtc.dr.write(|w| {
                w.yt()
                    .bits(2)
                    .yu()
                    .bits(6)
                    .wdu()
                    .bits(4)
                    .mt()
                    .clear_bit()
                    .mu()
                    .bits(1)
                    .dt()
                    .bits(0)
                    .du()
                    .bits(1)
            });

            rtc.isr.modify(|_, w| w.init().clear_bit());
            rtc.wpr.write(|w| w.bits(0xFF));
        }

        // 5. Read persisted VBAT Backup SRAM monotonic floor (safe now that BKPRAMEN=1 & BREN=1!).
        let bkp = &*core::ptr::addr_of!(BKP_CLOCK);
        let stored_floor = if bkp.magic == BACKUP_MAGIC
            && bkp.checksum == Self::compute_crc(bkp.floor_unix_secs)
        {
            bkp.floor_unix_secs
        } else {
            DEFAULT_GENESIS_FLOOR_SECS
        };

        let hw_now = Self::read_rtc_unix_secs(&rtc).unwrap_or(DEFAULT_GENESIS_FLOOR_SECS);
        let effective = core::cmp::max(core::cmp::max(hw_now, stored_floor), DEFAULT_GENESIS_FLOOR_SECS);

        let mut me = Self {
            rtc,
            floor_unix_secs: effective,
            boot_fallback_secs: effective,
        };
        me.persist_floor(effective);
        me
    }

    /// Read live BCD calendar registers from STM32H743 hardware `RTC` (`TR` + `DR`) and
    /// convert to Unix seconds (2000..=2099). Performs double-read coherency check per RM0433.
    fn read_rtc_unix_secs(rtc: &RTC) -> Option<u64> {
        if rtc.isr.read().inits().bit_is_clear() {
            return None;
        }
        let mut tr1 = rtc.tr.read();
        let mut dr1 = rtc.dr.read();
        for _ in 0..4 {
            let tr2 = rtc.tr.read();
            let dr2 = rtc.dr.read();
            if tr1.bits() == tr2.bits() && dr1.bits() == dr2.bits() {
                break;
            }
            tr1 = tr2;
            dr1 = dr2;
        }

        let year = 2000u32 + (dr1.yt().bits() as u32) * 10 + (dr1.yu().bits() as u32);
        let month = (if dr1.mt().bit() { 10u32 } else { 0u32 }) + (dr1.mu().bits() as u32);
        let day = (dr1.dt().bits() as u32) * 10 + (dr1.du().bits() as u32);
        let hour = (tr1.ht().bits() as u32) * 10 + (tr1.hu().bits() as u32);
        let min = (tr1.mnt().bits() as u32) * 10 + (tr1.mnu().bits() as u32);
        let sec = (tr1.st().bits() as u32) * 10 + (tr1.su().bits() as u32);

        if !(1..=12).contains(&month)
            || !(1..=31).contains(&day)
            || hour > 23
            || min > 59
            || sec > 59
        {
            return None;
        }
        let days = days_from_civil(year as i64, month as u64, day as u64);
        if days < 0 {
            return None;
        }
        Some((days as u64) * 86_400 + (hour as u64) * 3_600 + (min as u64) * 60 + (sec as u64))
    }

    #[inline]
    fn compute_crc(ts: u64) -> u32 {
        let lo = ts as u32;
        let hi = (ts >> 32) as u32;
        lo.wrapping_mul(0x9E37_79B9) ^ hi.rotate_left(13) ^ BACKUP_MAGIC
    }

    fn persist_floor(&mut self, ts: u64) {
        if ts > self.floor_unix_secs {
            self.floor_unix_secs = ts;
        }
        unsafe {
            let bkp = &mut *core::ptr::addr_of_mut!(BKP_CLOCK);
            bkp.magic = BACKUP_MAGIC;
            bkp.floor_unix_secs = self.floor_unix_secs;
            bkp.checksum = Self::compute_crc(self.floor_unix_secs);
        }
    }

    /// Advance the monotonic floor when a validated Bitcoin block header timestamp is observed.
    pub fn observe_chain_tip_time(&mut self, block_unix_secs: u64) {
        if block_unix_secs > self.floor_unix_secs {
            self.persist_floor(block_unix_secs);
        }
    }

    /// Return current monotonic Unix timestamp in seconds from hardware LSE RTC + SysTick,
    /// strictly floored by VBAT Backup SRAM watermark.
    pub fn now_unix_secs(&mut self) -> u64 {
        let hw_secs = Self::read_rtc_unix_secs(&self.rtc).unwrap_or(0);
        let systick_secs = self.boot_fallback_secs.saturating_add(uptime_ms() / 1000);
        let candidate = core::cmp::max(hw_secs, systick_secs);
        if candidate > self.floor_unix_secs {
            self.persist_floor(candidate);
            candidate
        } else {
            self.floor_unix_secs
        }
    }
}

/// Howard Hinnant's exact civil-date to days-since-1970-01-01 algorithm (leap-year exact).
fn days_from_civil(year: i64, month: u64, day: u64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m_adj = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m_adj + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}
