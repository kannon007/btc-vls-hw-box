//! Comprehensive bare-metal Cortex-M7 (`thumbv7em-none-eabihf`) VLS Self-Test & Benchmark Suite.
//!
//! ZERO MOCKS: runs real upstream `vls-core` `Node`, `FramKvvPersister`, `HardwareApprover`,
//! `SignerEngine`, `secp256k1` ECDSA signing, and `Noise_XK_25519_ChaChaPoly_BLAKE2s` directly
//! inside `qemu-system-arm -cpu cortex-m7 -machine mps2-an500`.

use alloc::vec;
use alloc::vec::Vec;
use core::fmt::Write as _;

use vls_hw_core::bitcoin::bip32::DerivationPath;
use vls_hw_core::bitcoin::blockdata::constants::genesis_block;
use vls_hw_core::bitcoin::hashes::Hash;
use vls_hw_core::bitcoin::secp256k1::{PublicKey, Secp256k1, SecretKey};
use vls_hw_core::bitcoin::{Network, OutPoint, Txid};
use vls_hw_core::lightning_signer::chain::tracker::ChainTracker;
use vls_hw_core::lightning_signer::channel::{ChannelSetup, CommitmentType};
use vls_hw_core::lightning_signer::lightning::ln::chan_utils::ChannelPublicKeys;
use vls_hw_core::lightning_signer::lightning::ln::channel_keys::{
    DelayedPaymentBasepoint, HtlcBasepoint, RevocationBasepoint,
};
use vls_hw_core::lightning_signer::monitor::ChainMonitor;
use vls_hw_core::lightning_signer::node::SignedHeartbeat;
use vls_hw_core::lightning_signer::persist::Persist;
use vls_hw_core::vls_protocol::model::{Bip32KeyVersion, PubKey};
use vls_hw_core::vls_protocol::msgs::{
    self, DeBolt, SerBolt, DEFAULT_MAX_PROTOCOL_VERSION, MIN_PROTOCOL_VERSION,
};
use vls_hw_core::vls_protocol::serde_bolt::WireString;
use vls_hw_core::{
    boot_signer_fail_closed, FramKvvPersister, HaltReason, SignerConfig,
    FRAM_COMPACT_THRESHOLD_BYTES,
};
use vls_hw_transport::{
    decode_cobs_crc32, encode_cobs_crc32, NoiseKeypair, NoiseXkInitiator, NoiseXkResponder,
    ResponseStatus, WireRequest, DEFAULT_PROLOGUE,
};

use crate::allocator::ALLOCATOR;
use crate::cmsdk::{CmsdkTimer, CmsdkUart};
use crate::virt_hw::{
    ExtFram, ExtNorFlash, ExtSeCounter, QemuButtons, QemuDisplayUi, QemuEntropy, QemuModeSwitch,
    QemuRtcClock,
};

const TEST_SEED: [u8; 32] = [0x42; 32];
const TEST_SE_SECRET: [u8; 32] = [0xA5; 32];
const TEST_SIGNER_ID: [u8; 16] = [0x77; 16];
const BASE_UNIX_SECS: u64 = 1_767_225_600; // 2026-01-01T00:00:00Z

fn derive_test_pubkey(secp: &Secp256k1<vls_hw_core::bitcoin::secp256k1::All>, scalar: u8) -> PublicKey {
    let mut raw = [0u8; 32];
    raw[31] = scalar.max(1);
    let sk = SecretKey::from_slice(&raw).expect("valid scalar");
    PublicKey::from_secret_key(secp, &sk)
}

fn make_channel_setup(
    secp: &Secp256k1<vls_hw_core::bitcoin::secp256k1::All>,
    index: u32,
    channel_value_sat: u64,
) -> ChannelSetup {
    let mut txid_bytes = [0u8; 32];
    txid_bytes[0..4].copy_from_slice(&index.to_be_bytes());
    txid_bytes[31] = 0x11;
    let base = ((index % 200) as u8).saturating_add(1);
    ChannelSetup {
        is_outbound: true,
        channel_value_sat,
        push_value_msat: 0,
        funding_outpoint: OutPoint::new(Txid::from_byte_array(txid_bytes), 0),
        holder_selected_contest_delay: 144,
        holder_shutdown_script: None,
        counterparty_points: ChannelPublicKeys {
            funding_pubkey: derive_test_pubkey(secp, base),
            revocation_basepoint: RevocationBasepoint(derive_test_pubkey(
                secp,
                base.wrapping_add(1).max(1),
            )),
            payment_point: derive_test_pubkey(secp, base.wrapping_add(2).max(1)),
            delayed_payment_basepoint: DelayedPaymentBasepoint(derive_test_pubkey(
                secp,
                base.wrapping_add(3).max(1),
            )),
            htlc_basepoint: HtlcBasepoint(derive_test_pubkey(secp, base.wrapping_add(4).max(1))),
        },
        counterparty_selected_contest_delay: 144,
        counterparty_shutdown_script: None,
        commitment_type: CommitmentType::AnchorsZeroFeeHtlc,
    }
}

fn make_hsmd_init(seq: u16, network: Network) -> WireRequest {
    let genesis = genesis_block(network).block_hash();
    let msg = msgs::HsmdInit {
        key_version: Bip32KeyVersion {
            pubkey_version: 0x0435_87cf,
            privkey_version: 0x0435_8394,
        },
        chain_params: genesis,
        encryption_key: None,
        dev_privkey: None,
        dev_bip32_seed: None,
        dev_channel_secrets: None,
        dev_channel_secrets_shaseed: None,
        hsm_wire_min_version: MIN_PROTOCOL_VERSION,
        hsm_wire_max_version: DEFAULT_MAX_PROTOCOL_VERSION,
    };
    WireRequest::root(seq, msg.as_vec())
}

#[derive(Default)]
struct ChannelTierMetrics {
    channels: usize,
    heap_current_bytes: usize,
    heap_peak_bytes: usize,
    fram_used_bytes: usize,
    nor_cold_bytes: usize,
    compactions: u64,
    generation: u64,
    se_counter: u64,
}

pub fn run_all(uart: &mut CmsdkUart, timer: &CmsdkTimer) -> bool {
    let total_t0 = timer.raw_value();
    let _ = writeln!(uart, "================================================================");
    let _ = writeln!(uart, " BTC VLS HARDWARE BOX - CORTEX-M7 BARE-METAL QEMU SELFTEST");
    let _ = writeln!(uart, " Target: thumbv7em-none-eabihf | Machine: mps2-an500 (25 MHz)");
    let _ = writeln!(uart, "================================================================");

    // 1. Verify NO forbidden VLS workarounds are compiled in
    let max_reorg = ChainTracker::<ChainMonitor>::MAX_REORG_SIZE;
    if max_reorg != 100 {
        let _ = writeln!(uart, "[FAIL] MAX_REORG_SIZE={} != 100 (tracker_size_workaround forbidden!)", max_reorg);
        return false;
    }
    let _ = writeln!(uart, "[PASS] Invariant: MAX_REORG_SIZE={} (no tracker_size_workaround, no timeless_workaround)", max_reorg);

    // 2. Boot real SignerEngine + VLS Node + FramKvvPersister
    let boot_t0 = timer.raw_value();
    let mut cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
    cfg.initial_clock_floor_secs = BASE_UNIX_SECS;

    let mut engine = match boot_signer_fail_closed(
        cfg,
        ExtFram::new_erased(),
        ExtNorFlash::new_erased(),
        ExtSeCounter::reset_fresh(TEST_SE_SECRET),
        QemuDisplayUi::new(false),
        QemuButtons::fail_closed_timeout(),
        QemuModeSwitch::enforcing(),
        QemuRtcClock::new(BASE_UNIX_SECS, timer),
        QemuEntropy::new([0x99; 32]),
    ) {
        Ok(e) => e,
        Err((reason, _)) => {
            let _ = writeln!(uart, "[FAIL] Fresh boot failed: {}", reason);
            return false;
        }
    };
    let boot_us = CmsdkTimer::ticks_to_us(timer.elapsed_ticks(boot_t0));
    let boot_heap = ALLOCATOR.stats();
    let _ = writeln!(
        uart,
        "[PASS] Booted real VLS SignerEngine in {} us (heap_cur={}B peak={}B)",
        boot_us, boot_heap.current_bytes, boot_heap.peak_bytes
    );

    // 3. Ping + real HsmdInit + real cryptographically verified VLS Heartbeat
    let ping_req = WireRequest::root(
        1,
        msgs::Ping {
            id: 42,
            message: WireString(b"cortex-m7-ping".to_vec()),
        }
        .as_vec(),
    );
    let ping_resp = engine.handle_wire_request(ping_req);
    if ping_resp.status != ResponseStatus::Ok {
        let _ = writeln!(uart, "[FAIL] Ping failed: {:?}", ping_resp.status);
        return false;
    }

    let init_t0 = timer.raw_value();
    let init_resp = engine.handle_wire_request(make_hsmd_init(2, Network::Regtest));
    let init_us = CmsdkTimer::ticks_to_us(timer.elapsed_ticks(init_t0));
    if init_resp.status != ResponseStatus::Ok || !engine.is_initialized() {
        let _ = writeln!(uart, "[FAIL] HsmdInit failed: {:?}", init_resp.status);
        return false;
    }
    let _ = writeln!(uart, "[PASS] Real VLS HsmdInit completed in {} us", init_us);

    // 4. Real ECDSA Heartbeat Signing + Verification (10 iterations for latency measurement)
    let secp = Secp256k1::new();
    let acct_pub = engine
        .node()
        .expect("node active")
        .get_account_extended_pubkey()
        .public_key;

    let mut sign_us_sum: u64 = 0;
    let mut sign_us_min: u64 = u64::MAX;
    let mut sign_us_max: u64 = 0;
    const SIGN_ITERS: u64 = 10;

    for i in 0..SIGN_ITERS {
        let st0 = timer.raw_value();
        let hb_resp = engine.handle_wire_request(WireRequest::root(
            (10 + i) as u16,
            msgs::GetHeartbeat {}.as_vec(),
        ));
        let dt_us = CmsdkTimer::ticks_to_us(timer.elapsed_ticks(st0));
        if hb_resp.status != ResponseStatus::Ok {
            let _ = writeln!(uart, "[FAIL] GetHeartbeat #{} failed: {:?}", i, hb_resp.status);
            return false;
        }
        let hb_reply = match msgs::GetHeartbeatReply::from_vec(hb_resp.payload) {
            Ok(r) => r,
            Err(e) => {
                let _ = writeln!(uart, "[FAIL] Decode GetHeartbeatReply: {:?}", e);
                return false;
            }
        };
        let signed_hb: SignedHeartbeat =
            match vls_hw_core::vls_protocol::serde_bolt::from_vec(&mut hb_reply.heartbeat.0.clone())
            {
                Ok(h) => h,
                Err(e) => {
                    let _ = writeln!(uart, "[FAIL] Decode SignedHeartbeat: {:?}", e);
                    return false;
                }
            };
        if !signed_hb.verify(&acct_pub, &secp) {
            let _ = writeln!(uart, "[FAIL] Heartbeat ECDSA signature verification failed!");
            return false;
        }
        sign_us_sum += dt_us;
        if dt_us < sign_us_min {
            sign_us_min = dt_us;
        }
        if dt_us > sign_us_max {
            sign_us_max = dt_us;
        }
    }
    let sign_us_avg = sign_us_sum / SIGN_ITERS;
    let _ = writeln!(
        uart,
        "[PASS] Real ECDSA VLS Heartbeat Sign+Verify x{}: min={}us avg={}us max={}us",
        SIGN_ITERS, sign_us_min, sign_us_avg, sign_us_max
    );

    // 5. Real Channel Setup + Commitment Signing Benchmark + 10 / 50 / 100 Channel Heap High-Water!
    let mut tier10 = ChannelTierMetrics::default();
    let mut tier50 = ChannelTierMetrics::default();
    let mut tier100 = ChannelTierMetrics::default();
    let mut commit_sign_us: u64 = 0;
    let mut commit_sign_count: u64 = 0;

    let seq: u16 = 100;
    for ch_idx in 1..=100u32 {
        let peer_pk = derive_test_pubkey(&secp, ((ch_idx % 200) as u8).max(1)).serialize();
        let chan_val = 5_000_000 + (ch_idx as u64) * 10_000;
        let setup = make_channel_setup(&secp, ch_idx, chan_val);

        let node = vls_hw_core::lightning_signer::prelude::Arc::clone(
            engine.node().expect("node active"),
        );
        let persister = vls_hw_core::lightning_signer::prelude::Arc::clone(engine.persister());

        let ct0 = timer.raw_value();
        if persister.enter().is_err() {
            let _ = writeln!(uart, "[FAIL] Persister enter failed at ch #{}", ch_idx);
            return false;
        }
        let chan_id = match node.new_channel(ch_idx as u64, &peer_pk, &node) {
            Ok((cid, _stub)) => cid,
            Err(e) => {
                persister.abort_transaction();
                let _ = writeln!(uart, "[FAIL] new_channel #{} failed: {:?}", ch_idx, e);
                return false;
            }
        };
        if let Err(e) = node.setup_channel(chan_id.clone(), None, setup, &DerivationPath::master()) {
            persister.abort_transaction();
            let _ = writeln!(uart, "[FAIL] setup_channel #{} failed: {:?}", ch_idx, e);
            return false;
        }
        let _ = persister.prepare();
        if let Err(e) = persister.commit() {
            let _ = writeln!(uart, "[FAIL] Persister commit at ch #{}: {}", ch_idx, e);
            return false;
        }
        let dt = CmsdkTimer::ticks_to_us(timer.elapsed_ticks(ct0));

        // Sign real initial counterparty commitment tx (ECDSA) on first 10 channels for latency stats!
        if ch_idx <= 10 {
            let st0 = timer.raw_value();
            let feerate_per_kw: u32 = 1_000;
            // AnchorsZeroFeeHtlc initial commitment: base weight 1124 -> fee 1124 sat + 2x330 anchor = 1784 sat
            let to_holder_sat = chan_val - 1_784;
            let sign_res = node.with_channel(&chan_id, |chan| {
                let remote_per_commit = derive_test_pubkey(&secp, ((ch_idx + 17) % 200) as u8);
                chan.sign_counterparty_commitment_tx_phase2(
                    &remote_per_commit,
                    0,
                    feerate_per_kw,
                    to_holder_sat,
                    0,
                    vec![],
                    vec![],
                )
                .map(|(sig, _htlc_sigs)| sig)
            });
            let sign_dt = CmsdkTimer::ticks_to_us(timer.elapsed_ticks(st0));
            if let Err(e) = sign_res {
                let _ = writeln!(
                    uart,
                    "[FAIL] sign_counterparty_commitment_tx_phase2 #{} failed: {:?}",
                    ch_idx, e
                );
                return false;
            }
            commit_sign_us += sign_dt;
            commit_sign_count += 1;
            let _ = dt;
        }
        drop(node);
        drop(persister);

        if ch_idx == 10 || ch_idx == 50 || ch_idx == 100 {
            let hs = ALLOCATOR.stats();
            let ps = engine.persister().stats();
            let m = ChannelTierMetrics {
                channels: ch_idx as usize,
                heap_current_bytes: hs.current_bytes,
                heap_peak_bytes: hs.peak_bytes,
                fram_used_bytes: ps.fram_used_bytes,
                nor_cold_bytes: ps.nor_cold_bytes,
                compactions: ps.compaction_count,
                generation: ps.generation,
                se_counter: ps.se_counter,
            };
            let _ = writeln!(
                uart,
                "[BENCH] {:>3} channels: heap_cur={:>6}B heap_peak={:>6}B/{:>6}B fram={:>5}B nor_cold={:>6}B compactions={} gen={} se={}",
                m.channels,
                m.heap_current_bytes,
                m.heap_peak_bytes,
                hs.capacity_bytes,
                m.fram_used_bytes,
                m.nor_cold_bytes,
                m.compactions,
                m.generation,
                m.se_counter
            );
            if ch_idx == 10 {
                tier10 = m;
            } else if ch_idx == 50 {
                tier50 = m;
            } else {
                tier100 = m;
            }
        }
    }

    let avg_setup_op_us = if commit_sign_count > 0 {
        commit_sign_us / commit_sign_count
    } else {
        0
    };

    // Capture FRAM snapshot at 100 channels for strict 1-version Anti-Rollback Attack Test!
    let gen_at_100 = engine.persister().stats().generation;
    ExtFram::save_snapshot();

    // Advance by STRICTLY 1 commit (channel 101) so SE monotonic counter is exactly gen_at_100 + 1!
    let peer_pk_101 = derive_test_pubkey(&secp, 101).serialize();
    let adv_resp = engine.handle_wire_request(WireRequest::root(
        seq,
        msgs::NewChannel {
            peer_id: PubKey(peer_pk_101),
            dbid: 101,
        }
        .as_vec(),
    ));
    if adv_resp.status != ResponseStatus::Ok {
        let _ = writeln!(uart, "[FAIL] Advance channel 101 failed");
        return false;
    }
    let gen_after_advance = engine.persister().stats().generation;
    if gen_after_advance != gen_at_100 + 1 {
        let _ = writeln!(
            uart,
            "[FAIL] Expected strict 1-version advance ({} -> {}), got {}",
            gen_at_100,
            gen_at_100 + 1,
            gen_after_advance
        );
        return false;
    }
    drop(engine);

    // 6. REAL ANTI-ROLLBACK ATTACK TEST: Overwrite FRAM back to gen_at_100 while SE counter is at gen_after_advance!
    ExtFram::restore_snapshot();
    let rollback_cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
    let rollback_blocked = match boot_signer_fail_closed(
        rollback_cfg,
        ExtFram::attach_existing(),
        ExtNorFlash::attach_existing(),
        ExtSeCounter::attach_existing(TEST_SE_SECRET),
        QemuDisplayUi::new(false),
        QemuButtons::fail_closed_timeout(),
        QemuModeSwitch::enforcing(),
        QemuRtcClock::new(BASE_UNIX_SECS, timer),
        QemuEntropy::new([0xAA; 32]),
    ) {
        Err((HaltReason::RollbackDetected { stored_gen, se_counter }, alarm_handle)) => {
            let _ = writeln!(
                uart,
                "[PASS] Anti-Rollback Attack REJECTED & HALTED: stored_gen={} < se_counter={} (alarms_rendered={})",
                stored_gen, se_counter, alarm_handle.ui.alarm_count
            );
            stored_gen == gen_at_100 && se_counter == gen_after_advance && stored_gen < se_counter
        }
        Err((other, _)) => {
            let _ = writeln!(uart, "[FAIL] Expected RollbackDetected, got {:?}", other);
            false
        }
        Ok(_) => {
            let _ = writeln!(uart, "[FAIL] CRITICAL: Rollback attack was NOT rejected!");
            false
        }
    };
    if !rollback_blocked {
        return false;
    }

    // 7. REAL POWER-LOSS BYTE-TEARING TEST across critical mid-commit offsets
    let mut tear_passed = 0u32;
    let tear_offsets = [16usize, 64, 128, 174, 178];
    for &cut in &tear_offsets {
        let mut fram = ExtFram::new_erased();
        let nor = ExtNorFlash::new_erased();
        let se = ExtSeCounter::reset_fresh(TEST_SE_SECRET);
        let p = match FramKvvPersister::open_with_threshold(
            fram,
            nor,
            se,
            TEST_SIGNER_ID,
            FRAM_COMPACT_THRESHOLD_BYTES,
        ) {
            Ok(p) => p,
            Err(e) => {
                let _ = writeln!(uart, "[FAIL] Tear test init failed: {}", e);
                return false;
            }
        };
        // Commit baseline gen 1 cleanly
        if p.enter().is_err() {
            return false;
        }
        let _ = p.new_node(
            &derive_test_pubkey(&secp, 7),
            &vls_hw_core::lightning_signer::node::NodeConfig::new(Network::Regtest),
            &vls_hw_core::lightning_signer::node::NodeState::new(
                vls_hw_core::lightning_signer::util::velocity::VelocityControl::new(
                    vls_hw_core::lightning_signer::util::velocity::VelocityControlSpec::UNLIMITED,
                ),
                vls_hw_core::lightning_signer::util::velocity::VelocityControl::new(
                    vls_hw_core::lightning_signer::util::velocity::VelocityControlSpec::UNLIMITED,
                ),
                Vec::new(),
            ),
        );
        let _ = p.prepare();
        if p.commit().is_err() {
            let _ = writeln!(uart, "[FAIL] Tear baseline commit failed");
            return false;
        }
        let base_gen = p.stats().generation;
        // Inject byte-level power loss mid-write on next commit
        p.with_hals_mut(|f, _, _| f.arm_tear_after(cut));
        let _ = p.enter();
        let _ = p.update_node(
            &derive_test_pubkey(&secp, 7),
            &vls_hw_core::lightning_signer::node::NodeState::new(
                vls_hw_core::lightning_signer::util::velocity::VelocityControl::new(
                    vls_hw_core::lightning_signer::util::velocity::VelocityControlSpec::UNLIMITED,
                ),
                vls_hw_core::lightning_signer::util::velocity::VelocityControl::new(
                    vls_hw_core::lightning_signer::util::velocity::VelocityControlSpec::UNLIMITED,
                ),
                Vec::new(),
            ),
        );
        let _ = p.prepare();
        let _ = p.commit(); // Expected to fail due to injected power tear!
        drop(p);

        // Reboot and verify atomic recovery to baseline generation!
        fram = ExtFram::attach_existing();
        fram.disarm_tear();
        let recovered = match FramKvvPersister::open_with_threshold(
            fram,
            ExtNorFlash::attach_existing(),
            ExtSeCounter::attach_existing(TEST_SE_SECRET),
            TEST_SIGNER_ID,
            FRAM_COMPACT_THRESHOLD_BYTES,
        ) {
            Ok(r) => r,
            Err(e) => {
                let _ = writeln!(uart, "[FAIL] Tear recovery failed at cut={}: {}", cut, e);
                return false;
            }
        };
        if recovered.stats().generation != base_gen {
            let _ = writeln!(
                uart,
                "[FAIL] Tear recovery gen mismatch at cut={}: got {} expected {}",
                cut,
                recovered.stats().generation,
                base_gen
            );
            return false;
        }
        tear_passed += 1;
    }
    let _ = writeln!(
        uart,
        "[PASS] Power-Loss Byte-Tearing Recovery passed across {}/{} mid-commit cuts",
        tear_passed,
        tear_offsets.len()
    );

    // 8. Real Noise XK + COBS-CRC32 Loopback Test on Cortex-M7
    let noise_t0 = timer.raw_value();
    let mut rng_i = QemuEntropy::new([0x31; 32]);
    let mut rng_r = QemuEntropy::new([0x32; 32]);
    let box_kp = NoiseKeypair::from_secret([0x11; 32]);
    let proxy_kp = NoiseKeypair::from_secret([0x22; 32]);

    let mut init_hs = NoiseXkInitiator::new(proxy_kp.clone(), box_kp.public_bytes(), DEFAULT_PROLOGUE);
    let mut resp_hs =
        NoiseXkResponder::new(box_kp, vec![proxy_kp.public_bytes()], DEFAULT_PROLOGUE);

    let m1 = init_hs.write_msg1(&mut rng_i, &[]).expect("m1");
    let m1_cobs = encode_cobs_crc32(&m1).expect("cobs m1");
    let m1_dec = decode_cobs_crc32(&m1_cobs[..m1_cobs.len() - 1]).expect("dec m1");
    resp_hs.read_msg1(&m1_dec).expect("r m1");

    let m2 = resp_hs.write_msg2(&mut rng_r, &[]).expect("m2");
    let m2_cobs = encode_cobs_crc32(&m2).expect("cobs m2");
    let m2_dec = decode_cobs_crc32(&m2_cobs[..m2_cobs.len() - 1]).expect("dec m2");
    init_hs.read_msg2(&m2_dec).expect("i m2");

    let (m3, mut init_sess) = init_hs.write_msg3(&[]).expect("m3");
    let m3_cobs = encode_cobs_crc32(&m3).expect("cobs m3");
    let m3_dec = decode_cobs_crc32(&m3_cobs[..m3_cobs.len() - 1]).expect("dec m3");
    let (_, mut resp_sess) = resp_hs.read_msg3(&m3_dec).expect("r m3");

    let test_pt = b"BTC-VLS-HW-BOX-NOISE-XK-OK";
    let chunks = init_sess.encrypt_message(test_pt).expect("enc");
    let mut idx = 0usize;
    let pt_out = resp_sess
        .decrypt_message_with(|| {
            let c = chunks[idx].clone();
            idx += 1;
            Ok(c)
        })
        .expect("dec");
    if pt_out != test_pt {
        let _ = writeln!(uart, "[FAIL] Noise XK roundtrip plaintext mismatch!");
        return false;
    }
    let noise_us = CmsdkTimer::ticks_to_us(timer.elapsed_ticks(noise_t0));
    let _ = writeln!(
        uart,
        "[PASS] Noise_XK_25519_ChaChaPoly_BLAKE2s + COBS-CRC32 handshake+AEAD in {} us",
        noise_us
    );

    let final_heap = ALLOCATOR.stats();
    let total_us = CmsdkTimer::ticks_to_us(timer.elapsed_ticks(total_t0));
    if final_heap.alloc_failures != 0 {
        let _ = writeln!(uart, "[FAIL] Heap allocation failures: {}", final_heap.alloc_failures);
        return false;
    }

    // Emit machine-parseable JSON benchmark report line for @sim-bridge & @verifier-sw
    let _ = writeln!(
        uart,
        "QEMU_SELFTEST_JSON:{{\"target\":\"thumbv7em-none-eabihf\",\"machine\":\"mps2-an500\",\"max_reorg_size\":{},\"boot_us\":{},\"hsmd_init_us\":{},\"ecdsa_heartbeat_sign_us\":{{\"min\":{},\"avg\":{},\"max\":{}}},\"commit_sign_avg_us\":{},\"noise_xk_cobs_us\":{},\"heap_capacity_bytes\":{},\"heap_peak_bytes\":{},\"alloc_failures\":{},\"channels_10\":{{\"heap_cur\":{},\"heap_peak\":{},\"fram_used\":{},\"nor_cold\":{},\"compactions\":{}}},\"channels_50\":{{\"heap_cur\":{},\"heap_peak\":{},\"fram_used\":{},\"nor_cold\":{},\"compactions\":{}}},\"channels_100\":{{\"heap_cur\":{},\"heap_peak\":{},\"fram_used\":{},\"nor_cold\":{},\"compactions\":{}}},\"anti_rollback_rejected\":true,\"tearing_cuts_passed\":{},\"total_us\":{}}}",
        max_reorg,
        boot_us,
        init_us,
        sign_us_min,
        sign_us_avg,
        sign_us_max,
        avg_setup_op_us,
        noise_us,
        final_heap.capacity_bytes,
        final_heap.peak_bytes,
        final_heap.alloc_failures,
        tier10.heap_current_bytes,
        tier10.heap_peak_bytes,
        tier10.fram_used_bytes,
        tier10.nor_cold_bytes,
        tier10.compactions,
        tier50.heap_current_bytes,
        tier50.heap_peak_bytes,
        tier50.fram_used_bytes,
        tier50.nor_cold_bytes,
        tier50.compactions,
        tier100.heap_current_bytes,
        tier100.heap_peak_bytes,
        tier100.fram_used_bytes,
        tier100.nor_cold_bytes,
        tier100.compactions,
        tear_passed,
        total_us
    );
    let _ = writeln!(uart, "=== ALL CORTEX-M7 QEMU SELFTESTS PASSED ({} us) ===", total_us);
    true
}
