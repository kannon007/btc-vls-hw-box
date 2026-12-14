//! ARM MPS2-AN500 (Cortex-M7) CMSDK APB UART & Timer MMIO drivers for QEMU.
//!
//! Reference: ARM Application Note AN500 / QEMU `hw/arm/mps2.c`
//! - CMSDK Timer0 : `0x4000_0000` (25 MHz clock, 32-bit down-counter)
//! - CMSDK UART0  : `0x4000_4000` (mapped to QEMU `-serial` #0: binary VLS wire or selftest stdout)
//! - CMSDK UART1  : `0x4000_5000` (mapped to QEMU `-serial` #1: human-readable diagnostic log)

use core::fmt;
use core::ptr::{read_volatile, write_volatile};

/// Base addresses on ARM MPS2-AN500.
pub const TIMER0_BASE: usize = 0x4000_0000;
pub const UART0_BASE: usize = 0x4000_4000;
pub const UART1_BASE: usize = 0x4000_5000;

/// MPS2-AN500 APB peripheral clock frequency (25 MHz in QEMU `mps2-an500`).
pub const APB_CLOCK_HZ: u64 = 25_000_000;

/// CMSDK APB UART register offsets.
mod uart_reg {
    pub const DATA: usize = 0x00;
    pub const STATE: usize = 0x04;
    pub const CTRL: usize = 0x08;
    pub const BAUDDIV: usize = 0x10;

    pub const STATE_TX_FULL: u32 = 1 << 0;
    pub const STATE_RX_FULL: u32 = 1 << 1;
    pub const CTRL_TX_EN: u32 = 1 << 0;
    pub const CTRL_RX_EN: u32 = 1 << 1;
}

/// CMSDK APB Timer register offsets.
mod timer_reg {
    pub const CTRL: usize = 0x00;
    pub const VALUE: usize = 0x04;
    pub const RELOAD: usize = 0x08;

    pub const CTRL_ENABLE: u32 = 1 << 0;
}

/// Bare-metal CMSDK APB UART driver (zero dynamic allocation).
pub struct CmsdkUart {
    base: usize,
}

impl CmsdkUart {
    pub const unsafe fn new(base: usize) -> Self {
        Self { base }
    }

    /// Initialize UART TX + RX with valid CMSDK BAUDDIV (>= 16).
    pub fn init(&self) {
        unsafe {
            write_volatile((self.base + uart_reg::BAUDDIV) as *mut u32, 16);
            write_volatile(
                (self.base + uart_reg::CTRL) as *mut u32,
                uart_reg::CTRL_TX_EN | uart_reg::CTRL_RX_EN,
            );
        }
    }

    /// Blocking single-byte write.
    #[inline]
    pub fn write_byte(&self, byte: u8) {
        unsafe {
            while (read_volatile((self.base + uart_reg::STATE) as *const u32)
                & uart_reg::STATE_TX_FULL)
                != 0
            {}
            write_volatile((self.base + uart_reg::DATA) as *mut u32, byte as u32);
        }
    }

    /// Write a full byte slice over UART.
    pub fn write_all(&self, bytes: &[u8]) {
        for &b in bytes {
            self.write_byte(b);
        }
    }

    /// Non-blocking single-byte read.
    #[inline]
    pub fn try_read_byte(&self) -> Option<u8> {
        unsafe {
            if (read_volatile((self.base + uart_reg::STATE) as *const u32)
                & uart_reg::STATE_RX_FULL)
                != 0
            {
                Some((read_volatile((self.base + uart_reg::DATA) as *const u32) & 0xFF) as u8)
            } else {
                None
            }
        }
    }

    /// Blocking single-byte read.
    #[inline]
    pub fn read_byte(&self) -> u8 {
        loop {
            if let Some(b) = self.try_read_byte() {
                return b;
            }
        }
    }

    /// Read exact length of bytes (blocking).
    pub fn read_exact(&self, buf: &mut [u8]) {
        for slot in buf.iter_mut() {
            *slot = self.read_byte();
        }
    }
}

impl fmt::Write for CmsdkUart {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for &b in s.as_bytes() {
            self.write_byte(b);
        }
        Ok(())
    }
}

impl vls_hw_transport::TransportRead for CmsdkUart {
    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), vls_hw_transport::TransportError> {
        CmsdkUart::read_exact(self, buf);
        Ok(())
    }
}

impl vls_hw_transport::TransportWrite for CmsdkUart {
    fn write_all(&mut self, buf: &[u8]) -> Result<(), vls_hw_transport::TransportError> {
        CmsdkUart::write_all(self, buf);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), vls_hw_transport::TransportError> {
        Ok(())
    }
}

/// Free-running 32-bit CMSDK Timer0 at 25 MHz for exact microsecond / cycle benchmarking in QEMU.
pub struct CmsdkTimer {
    base: usize,
}

impl CmsdkTimer {
    pub const unsafe fn timer0() -> Self {
        Self { base: TIMER0_BASE }
    }

    /// Start free-running 32-bit down-counter from `0xFFFF_FFFF`.
    pub fn start(&self) {
        unsafe {
            write_volatile((self.base + timer_reg::CTRL) as *mut u32, 0);
            write_volatile((self.base + timer_reg::RELOAD) as *mut u32, 0xFFFF_FFFF);
            write_volatile((self.base + timer_reg::VALUE) as *mut u32, 0xFFFF_FFFF);
            write_volatile(
                (self.base + timer_reg::CTRL) as *mut u32,
                timer_reg::CTRL_ENABLE,
            );
        }
    }

    /// Read raw 32-bit down-counter value.
    #[inline]
    pub fn raw_value(&self) -> u32 {
        unsafe { read_volatile((self.base + timer_reg::VALUE) as *const u32) }
    }

    /// Compute elapsed 25 MHz ticks since `start_val` (handles 32-bit wrap-around cleanly).
    #[inline]
    pub fn elapsed_ticks(&self, start_val: u32) -> u32 {
        start_val.wrapping_sub(self.raw_value())
    }

    /// Convert 25 MHz timer ticks to microseconds.
    #[inline]
    pub fn ticks_to_us(ticks: u32) -> u64 {
        (ticks as u64) * 1_000_000 / APB_CLOCK_HZ
    }

    /// Project equivalent STM32H743 480 MHz wall-time microseconds from cycle count.
    /// Note: QEMU `mps2-an500` timer ticks at wall-clock 25 MHz, so actual QEMU elapsed time
    /// is reported alongside raw ticks.
    #[inline]
    pub fn ticks_to_ms_tenths(ticks: u32) -> (u64, u64) {
        let us = Self::ticks_to_us(ticks);
        (us / 1000, (us % 1000) / 100)
    }
}
