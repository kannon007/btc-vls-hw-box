//! BTC VLS Hardware Box — Bare-Metal Cortex-M7 QEMU MPS2-AN500 Firmware.
//!
//! Compiles for `thumbv7em-none-eabihf` and executes inside:
//! `qemu-system-arm -cpu cortex-m7 -machine mps2-an500 -nographic -semihosting-config enable=on,target=native -kernel <elf>`
//!
//! Modes:
//! - `--features selftest` (default): Real VLS `Node` + `FramKvvPersister` + `HardwareApprover`
//!   + ECDSA signing + 10/50/100 channel heap benchmark + anti-rollback + power-loss tearing + Noise XK.
//! - `--no-default-features --features uart_daemon`: Real Noise XK + COBS-CRC32 VLS daemon on UART0.

#![no_std]
#![no_main]

extern crate alloc;

pub mod allocator;
pub mod cmsdk;
#[cfg(not(feature = "uart_daemon"))]
pub mod selftest;
#[cfg(feature = "uart_daemon")]
pub mod uart_daemon;
pub mod virt_hw;

use core::fmt::Write as _;
use core::panic::PanicInfo;
use cortex_m_rt::entry;
use cortex_m_semihosting::debug;

use crate::allocator::ALLOCATOR;
use crate::cmsdk::{CmsdkTimer, CmsdkUart, UART0_BASE, UART1_BASE};

#[entry]
fn main() -> ! {
    // Anchor compile-time log/tracing release stripping (zero runtime cost).
    let _ = (log::STATIC_MAX_LEVEL, tracing::level_filters::STATIC_MAX_LEVEL);

    // 1. Initialize 768 KiB tracking heap inside STM32H743-faithful 1 MiB RAM region.
    unsafe {
        ALLOCATOR.init();
    }

    #[cfg_attr(feature = "uart_daemon", allow(unused_mut))]
    let mut uart0 = unsafe { CmsdkUart::new(UART0_BASE) };
    #[cfg_attr(not(feature = "uart_daemon"), allow(unused_mut))]
    let mut uart1 = unsafe { CmsdkUart::new(UART1_BASE) };
    uart0.init();
    uart1.init();

    let timer = unsafe { CmsdkTimer::timer0() };
    timer.start();

    #[cfg(feature = "uart_daemon")]
    {
        uart_daemon::run_forever(&mut uart1, &timer);
    }

    #[cfg(not(feature = "uart_daemon"))]
    {
        let ok = selftest::run_all(&mut uart0, &timer);
        if ok {
            debug::exit(debug::EXIT_SUCCESS);
        } else {
            debug::exit(debug::EXIT_FAILURE);
        }
        loop {
            cortex_m::asm::wfi();
        }
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    let mut uart0 = unsafe { CmsdkUart::new(UART0_BASE) };
    let _ = writeln!(uart0, "\n[PANIC] {}", info);
    debug::exit(debug::EXIT_FAILURE);
    loop {
        cortex_m::asm::wfi();
    }
}
