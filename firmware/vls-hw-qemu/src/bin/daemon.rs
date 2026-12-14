//! Dedicated bare-metal Cortex-M7 UART0 Noise XK VLS Daemon binary (`vls-hw-qemu-daemon`).
//!
//! Build with:
//! `cargo build --release --target thumbv7em-none-eabihf --no-default-features --features uart_daemon --bin vls-hw-qemu-daemon`

#![no_std]
#![no_main]

extern crate alloc;

#[path = "../allocator.rs"]
pub mod allocator;
#[path = "../cmsdk.rs"]
pub mod cmsdk;
#[path = "../uart_daemon.rs"]
pub mod uart_daemon;
#[path = "../virt_hw.rs"]
pub mod virt_hw;

use core::fmt::Write as _;
use core::panic::PanicInfo;
use cortex_m_rt::entry;
use cortex_m_semihosting::debug;

use crate::allocator::ALLOCATOR;
use crate::cmsdk::{CmsdkTimer, CmsdkUart, UART0_BASE, UART1_BASE};

#[entry]
fn main() -> ! {
    let _ = (log::STATIC_MAX_LEVEL, tracing::level_filters::STATIC_MAX_LEVEL);

    unsafe {
        ALLOCATOR.init();
    }

    let uart0 = unsafe { CmsdkUart::new(UART0_BASE) };
    let mut uart1 = unsafe { CmsdkUart::new(UART1_BASE) };
    uart0.init();
    uart1.init();

    let timer = unsafe { CmsdkTimer::timer0() };
    timer.start();

    uart_daemon::run_forever(&mut uart1, &timer);
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    let mut uart1 = unsafe { CmsdkUart::new(UART1_BASE) };
    let _ = writeln!(uart1, "\n[DAEMON PANIC] {}", info);
    debug::exit(debug::EXIT_FAILURE);
    loop {
        cortex_m::asm::wfi();
    }
}
