//! BTC VLS Hardware Box — Bare-Metal STM32H743VIT6 Production Firmware.
//!
//! Architecture:
//! - STM32H743VIT6 (LQFP-100, Cortex-M7 @ 480 MHz, 2 MiB ECC Flash, 1 MiB SRAM):
//!   DTCM (128 KiB) stack/.data/.bss, AXI SRAM (512 KiB) VLS heap, D2 SRAM1/2 (256 KiB)
//!   `smoltcp` TCP buffers, D2 SRAM3 (32 KiB, MPU non-cacheable) ETH DMA rings,
//!   D3 SRAM4 (64 KiB) USB CDC-ACM lock-free ring buffers, Backup SRAM (4 KiB) RTC floor.
//! - Real upstream VLS (`vls-core`, `vls-protocol`, `vls-protocol-signer`, `vls-persist`, `txoo`)
//!   wired via `vls-hw-core` and `vls-hw-transport` with ZERO forbidden workarounds:
//!   no `secp-lowmemory`, no `tracker_size_workaround` (`MAX_REORG_SIZE == 100`),
//!   no `timeless_workaround` (VBAT RTC + chain-tip monotonic floor), no developer/permissive mode.
//! - Pinout locked 100% pin-for-pin to `hardware/PINOUT_AND_POWER.md`.

#![no_std]
#![no_main]

extern crate alloc;

pub mod allocator;
pub mod board;
pub mod drivers;
pub mod vls_bridge;

use alloc::string::ToString;
use alloc::vec::Vec;
use core::fmt::Write as _;
use core::panic::PanicInfo;
use cortex_m_rt::{entry, exception};
use sha2::{Digest, Sha256};
use smoltcp::iface::SocketStorage;
use stm32h7xx_hal::pac::{CorePeripherals, Peripherals};
use zeroize::Zeroize;

use vls_hw_core::bitcoin::Network;
use vls_hw_core::hal::{DisplayUiHal, IndicatorState, OperatingMode, SecurityAlarm};
use vls_hw_core::{boot_signer_fail_closed, SignerConfig};
use vls_hw_transport::{CobsNoiseChannel, NoiseKeypair, NoiseStream, DEFAULT_PROLOGUE};

use crate::allocator::ALLOCATOR;
use crate::board::Board;
use crate::drivers::eth_net::{EthNetStack, DEFAULT_IPV4};
use crate::drivers::rtc_trng;
use crate::drivers::usb_cdc::UsbCdcTransport;
use crate::vls_bridge::{DualTrngDrbg, EthTcpIo, Stm32DisplayUi, UsbCdcIo};

/// Static `smoltcp` socket storage placed in D2 SRAM1/2.
#[link_section = ".sram12"]
static mut SOCKET_STORAGE: [SocketStorage<'static>; 2] = [SocketStorage::EMPTY; 2];

#[entry]
fn main() -> ! {
    // Anchor compile-time log/tracing release stripping (zero runtime cost).
    let _ = (log::STATIC_MAX_LEVEL, tracing::level_filters::STATIC_MAX_LEVEL);

    // 1. Initialize 696 KiB dual-region tracking heap (504 KiB AXI + 192 KiB SRAM1/2).
    unsafe {
        ALLOCATOR.init_axisram();
    }

    // 2. Initialize STM32H743VIT6 MPU, I/D-Cache, 480 MHz PLL, and locked LQFP-100 peripherals.
    let cp = CorePeripherals::take().expect("CorePeripherals");
    let dp = Peripherals::take().expect("DevicePeripherals");
    let mut board = unsafe { Board::init(cp, dp) };

    let _ = board.display.init();
    let _ = writeln!(board.bench_uart, "[VLS-H743] BTC VLS Hardware Box booting (480 MHz)...");

    // 3. Hardware self-test: FM25V10 FRAM, W25Q64JV NOR, ATECC608B SE + dual-TRNG seeding.
    let fram_ok = board.fram.verify_device().is_ok() && board.fram.clear_block_protect().is_ok();
    let nor_ok = board.nor.verify_device().is_ok();
    let se_wake_ok = board.se.wake().is_ok();

    let mut ui = Stm32DisplayUi::new(board.display, board.indicators);

    if !fram_ok || !nor_ok || !se_wake_ok {
        let reason = if !se_wake_ok {
            "ATECC608B I2C1 Secure Element unreachable"
        } else if !fram_ok {
            "FM25V10 SPI1 FRAM JEDEC ID check failed"
        } else {
            "W25Q64JV QSPI NOR JEDEC ID check failed"
        };
        ui.render_alarm(&SecurityAlarm::TamperDetected {
            reason: reason.to_string(),
        });
        ui.set_led_buzzer(IndicatorState::HaltedRedBuzzer);
        halt_secure();
    }

    // Fail-closed hardware SP3T mode switch tamper check at boot:
    // (MODE_REC_N=0, MODE_SETUP_N=0) => FaultHalt!
    if board.mode_switch.read_mode() == OperatingMode::FaultHalt {
        ui.render_alarm(&SecurityAlarm::TamperDetected {
            reason: "SP3T hardware mode switch tamper/short (PE4=0, PE5=0)".to_string(),
        });
        ui.set_led_buzzer(IndicatorState::HaltedRedBuzzer);
        halt_secure();
    }

    // Mix dual independent silicon entropy sources (STM32H7 TRNG + ATECC608B RNG)
    // for Noise XK static/ephemeral cryptography before moving TRNG/SE into SignerEngine.
    let mut stm32_entropy = [0u8; 32];
    if board.trng.fill_bytes(&mut stm32_entropy).is_err() {
        ui.render_alarm(&SecurityAlarm::TamperDetected {
            reason: "STM32H7 hardware TRNG fault".to_string(),
        });
        ui.set_led_buzzer(IndicatorState::HaltedRedBuzzer);
        halt_secure();
    }
    let mut se_entropy = match board.se.read_random() {
        Ok(r) => r,
        Err(_) => {
            stm32_entropy.zeroize();
            ui.render_alarm(&SecurityAlarm::TamperDetected {
                reason: "ATECC608B hardware RNG fault".to_string(),
            });
            ui.set_led_buzzer(IndicatorState::HaltedRedBuzzer);
            halt_secure();
        }
    };
    let mut noise_rng = DualTrngDrbg::from_dual_entropy(&stm32_entropy, &se_entropy);
    stm32_entropy.zeroize();
    se_entropy.zeroize();

    // Deterministically unwrap persistent device-unique VLS node seed & Noise XK static key
    // from dedicated ATECC608B hardware slots (Slots 2 & 3; Slots 0 & 1 stay strictly reserved
    // for `SeCounterHal::compute_state_mac` and `derive_storage_key`) using SHA-256 domain
    // challenges. Never stores raw root key material in MCU Flash or external FRAM!
    let seed_challenge: [u8; 32] = Sha256::digest(b"BTC-VLS-HW-BOX/NODE-SEED-UNWRAP/V1").into();
    let noise_challenge: [u8; 32] = Sha256::digest(b"BTC-VLS-HW-BOX/NOISE-STATIC-KEY/V1").into();

    let mut node_seed = match board.se.compute_slot_mac(2, &seed_challenge) {
        Ok(s) => s,
        Err(_) => {
            ui.render_alarm(&SecurityAlarm::TamperDetected {
                reason: "ATECC608B slot 2 seed unwrap failed".to_string(),
            });
            ui.set_led_buzzer(IndicatorState::HaltedRedBuzzer);
            halt_secure();
        }
    };
    let mut noise_secret = match board.se.compute_slot_mac(3, &noise_challenge) {
        Ok(k) => k,
        Err(_) => {
            node_seed.zeroize();
            ui.render_alarm(&SecurityAlarm::TamperDetected {
                reason: "ATECC608B slot 3 Noise static key unwrap failed".to_string(),
            });
            ui.set_led_buzzer(IndicatorState::HaltedRedBuzzer);
            halt_secure();
        }
    };
    let box_noise_kp = NoiseKeypair::from_secret(noise_secret);
    noise_secret.zeroize();

    // Derive non-sensitive 16-byte `signer_id` via one-way domain-separated SHA-256 so zero
    // bits of raw `node_seed` ever appear in plaintext inside external FRAM Superblocks or NOR AAD!
    let mut sid_hasher = Sha256::new();
    sid_hasher.update(b"BTC-VLS-HW-BOX/SIGNER-ID-V1");
    sid_hasher.update(&node_seed);
    let mut sid_digest: [u8; 32] = sid_hasher.finalize().into();
    let signer_id: [u8; 16] = sid_digest[0..16].try_into().expect("16-byte signer_id");
    sid_digest.zeroize();

    // 4. Boot REAL VLS SignerEngine with strict anti-rollback verification (`boot_signer_fail_closed`)!
    let mut config = SignerConfig::new(Network::Bitcoin, node_seed, signer_id);
    node_seed.zeroize();
    config.initial_clock_floor_secs = board.rtc.now_unix_secs();

    let mut engine = match boot_signer_fail_closed(
        config,
        board.fram,
        board.nor,
        board.se,
        ui,
        board.buttons,
        board.mode_switch,
        board.rtc,
        board.trng,
    ) {
        Ok(engine) => engine,
        Err((halt_reason, _alarm_handle)) => {
            // Red alarm screen + continuous buzzer already activated by `boot_signer_fail_closed`.
            let _ = writeln!(board.bench_uart, "[VLS-H743] SECURITY HALT: {}", halt_reason);
            halt_secure();
        }
    };

    let _ = writeln!(
        board.bench_uart,
        "[VLS-H743] SignerEngine booted cleanly (FRAM gen={}, AXI heap peak={} B)",
        engine.persister().stats().generation,
        ALLOCATOR.stats().peak_bytes
    );

    // 5. Bring up isolated RMII Ethernet TCP (`LAN8720A` + `smoltcp`) & non-blocking USB2 CDC-ACM
    let mut eth = unsafe {
        EthNetStack::new(
            board.eth_dma,
            board.mac_addr,
            DEFAULT_IPV4,
            &mut *core::ptr::addr_of_mut!(SOCKET_STORAGE),
        )
    };
    let mut usb = UsbCdcTransport::new(&board.usb_bus);

    // Authorized host proxy Noise XK peer public keys (populated during Setup pairing).
    let authorized_peers: Vec<[u8; 32]> = Vec::new();
    let mut last_watchdog_ms: u64 = 0;

    // 6. Main 24/7 Enforcing Signer Superloop
    loop {
        let now_ms = rtc_trng::uptime_ms();

        // Service Ethernet PHY/TCP stack and non-blocking USB CDC-ACM ring buffers
        eth.poll(now_ms as i64);
        usb.service_nonblocking();

        // Check out-of-band Chain / Heartbeat Sybil Watchdog every 5 seconds
        if now_ms.saturating_sub(last_watchdog_ms) >= 5_000 {
            last_watchdog_ms = now_ms;
            let _ = engine.tick_watchdog();
            let _link_up = board.eth_phy.is_link_up(&mut board.eth_mac);
        }

        // Primary Interface: Isolated RMII Ethernet TCP (Noise XK over TCP port 7700)
        if eth.is_peer_connected() {
            let io = EthTcpIo::new(&mut eth);
            if let Ok(mut stream) = NoiseStream::handshake_responder(
                io,
                box_noise_kp.clone(),
                authorized_peers.clone(),
                DEFAULT_PROLOGUE,
                &mut noise_rng,
            ) {
                while let Ok(req) = stream.recv_request() {
                    let resp = engine.handle_wire_request(req);
                    if stream.send_response(&resp).is_err() {
                        break;
                    }
                    let _ = engine.tick_watchdog();
                }
            }
        }

        // Secondary Interface: Optional ADuM3160 Isolated USB-C CDC-ACM (COBS-CRC32 + Noise XK)
        // Uses non-destructive `has_rx_data()` peek so the first COBS handshake byte is preserved!
        if usb.is_connected() && usb.has_rx_data() {
            let io = UsbCdcIo::new(&mut usb);
            if let Ok(mut chan) = CobsNoiseChannel::handshake_responder(
                io,
                box_noise_kp.clone(),
                authorized_peers.clone(),
                DEFAULT_PROLOGUE,
                &mut noise_rng,
            ) {
                while let Ok(req) = chan.recv_request() {
                    let resp = engine.handle_wire_request(req);
                    if chan.send_response(&resp).is_err() {
                        break;
                    }
                    let _ = engine.tick_watchdog();
                }
            }
        }
    }
}

/// SysTick 1 kHz interrupt handler feeding monotonic uptime ticks.
#[exception]
fn SysTick() {
    rtc_trng::on_systick_1ms();
}

/// Fail-closed halt state (interrupts disabled, WFE spin — refuses all further signing).
fn halt_secure() -> ! {
    cortex_m::interrupt::disable();
    loop {
        cortex_m::asm::wfe();
    }
}

/// Fail-closed panic handler: disables interrupts immediately and halts all signing.
#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    halt_secure()
}
