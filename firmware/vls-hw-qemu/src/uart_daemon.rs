//! Real Bare-Metal Cortex-M7 UART0 Noise XK VLS Daemon (`--no-default-features --features uart_daemon`).
//!
//! Serves real framed VLS protocol (`WireRequest` / `WireResponse`) encrypted with
//! `Noise_XK_25519_ChaChaPoly_BLAKE2s` over COBS-CRC32 on CMSDK UART0 (`0x4000_4000`),
//! while streaming human-readable diagnostics and UI prompts to CMSDK UART1 (`0x4000_5000`).
//!
//! Connect from host proxy (`bridge/vls-hw-proxy`) via QEMU TCP serial socket:
//! ```text
//! qemu-system-arm -cpu cortex-m7 -machine mps2-an500 -nographic -monitor none \
//!     -serial tcp:127.0.0.1:7701,server,nowait -serial stdio \
//!     -kernel target/thumbv7em-none-eabihf/release/vls-hw-qemu
//! ```

use alloc::vec;
use core::fmt::Write as _;

use vls_hw_core::bitcoin::Network;
use vls_hw_core::{boot_signer_fail_closed, SignerConfig};
use vls_hw_transport::{CobsNoiseChannel, NoiseKeypair, DEFAULT_PROLOGUE};

use crate::allocator::ALLOCATOR;
use crate::cmsdk::{CmsdkTimer, CmsdkUart, UART0_BASE};
use crate::virt_hw::{
    ExtFram, ExtNorFlash, ExtSeCounter, QemuButtons, QemuDisplayUi, QemuEntropy, QemuModeSwitch,
    QemuRtcClock,
};

/// Deterministic Regtest simulation key material shared with `@sim-bridge` QEMU E2E harness.
/// NEVER used on production STM32H743 hardware (which derives keys from TRNG + ATECC608B).
pub const QEMU_DEV_VLS_SEED: [u8; 32] = [0x42; 32];
pub const QEMU_DEV_SE_SECRET: [u8; 32] = [0xA5; 32];
pub const QEMU_DEV_SIGNER_ID: [u8; 16] = [0x77; 16];
pub const QEMU_DEV_BOX_NOISE_SECRET: [u8; 32] = [0x11; 32];
pub const QEMU_DEV_PROXY_NOISE_SECRET: [u8; 32] = [0x22; 32];
const BASE_UNIX_SECS: u64 = 1_767_225_600;

pub fn run_forever(uart1: &mut CmsdkUart, timer: &CmsdkTimer) -> ! {
    let _ = writeln!(
        uart1,
        "[VLS-QEMU-DAEMON] Booting real VLS SignerEngine on Cortex-M7 (Regtest, Enforcing)..."
    );

    let mut cfg = SignerConfig::new(Network::Regtest, QEMU_DEV_VLS_SEED, QEMU_DEV_SIGNER_ID);
    cfg.initial_clock_floor_secs = BASE_UNIX_SECS;

    let mut engine = match boot_signer_fail_closed(
        cfg,
        ExtFram::new_erased(),
        ExtNorFlash::new_erased(),
        ExtSeCounter::reset_fresh(QEMU_DEV_SE_SECRET),
        QemuDisplayUi::new(true),
        QemuButtons::fail_closed_timeout(),
        QemuModeSwitch::enforcing(),
        QemuRtcClock::new(BASE_UNIX_SECS, timer),
        QemuEntropy::new([0x99; 32]),
    ) {
        Ok(e) => e,
        Err((reason, _)) => {
            let _ = writeln!(uart1, "[VLS-QEMU-DAEMON] BOOT HALTED: {}", reason);
            loop {
                cortex_m::asm::wfi();
            }
        }
    };

    let box_kp = NoiseKeypair::from_secret(QEMU_DEV_BOX_NOISE_SECRET);
    let proxy_kp = NoiseKeypair::from_secret(QEMU_DEV_PROXY_NOISE_SECRET);
    let mut noise_rng = QemuEntropy::new([0x55; 32]);

    let _ = writeln!(
        uart1,
        "[VLS-QEMU-DAEMON] Ready on UART0 (COBS-CRC32 + Noise_XK_25519_ChaChaPoly_BLAKE2s)"
    );

    let mut req_count: u64 = 0;

    loop {
        let uart0 = unsafe { CmsdkUart::new(UART0_BASE) };
        let _ = writeln!(uart1, "[VLS-QEMU-DAEMON] Waiting for Noise XK initiator handshake on UART0...");

        let mut chan = match CobsNoiseChannel::handshake_responder(
            uart0,
            box_kp.clone(),
            vec![proxy_kp.public_bytes()],
            DEFAULT_PROLOGUE,
            &mut noise_rng,
        ) {
            Ok(c) => c,
            Err(e) => {
                let _ = writeln!(uart1, "[VLS-QEMU-DAEMON] Noise handshake error: {:?}", e);
                continue;
            }
        };

        let h = chan.session().handshake_hash();
        let sas = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) % 1_000_000;
        let _ = writeln!(
            uart1,
            "[VLS-QEMU-DAEMON] Noise XK peer authenticated! SAS={:06}",
            sas
        );

        loop {
            let req = match chan.recv_request() {
                Ok(r) => r,
                Err(e) => {
                    let _ = writeln!(uart1, "[VLS-QEMU-DAEMON] Session closed / recv err: {:?}", e);
                    break;
                }
            };

            let t0 = timer.raw_value();
            let seq = req.sequence;
            let dbid = req.dbid;
            let resp = engine.handle_wire_request(req);
            let dt_us = CmsdkTimer::ticks_to_us(timer.elapsed_ticks(t0));
            req_count += 1;

            let _ = writeln!(
                uart1,
                "[VLS-QEMU-DAEMON] req#{} seq={} dbid={} status={:?} latency={}us heap_peak={}B",
                req_count,
                seq,
                dbid,
                resp.status,
                dt_us,
                ALLOCATOR.stats().peak_bytes
            );

            if let Err(e) = chan.send_response(&resp) {
                let _ = writeln!(uart1, "[VLS-QEMU-DAEMON] send_response err: {:?}", e);
                break;
            }

            let _ = engine.tick_watchdog();
        }
    }
}
