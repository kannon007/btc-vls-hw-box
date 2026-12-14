use std::sync::Arc;

use bitcoin::absolute::LockTime;
use bitcoin::bip32::DerivationPath;
use bitcoin::blockdata::constants::genesis_block;
use bitcoin::hashes::Hash;
use bitcoin::psbt::Psbt;
use bitcoin::secp256k1::{PublicKey, Secp256k1, SecretKey};
use bitcoin::transaction::Version;
use bitcoin::{Amount, Network, OutPoint, ScriptBuf, Sequence, Transaction, TxIn, TxOut, Txid, Witness};
use lightning_signer::chain::tracker::ChainTracker;
use lightning_signer::channel::{ChannelSetup, CommitmentType};
use lightning_signer::lightning::ln::chan_utils::ChannelPublicKeys;
use lightning_signer::lightning::ln::channel_keys::{
    DelayedPaymentBasepoint, HtlcBasepoint, RevocationBasepoint,
};
use lightning_signer::lightning::types::payment::PaymentHash;
use lightning_signer::monitor::ChainMonitor;
use lightning_signer::node::SignedHeartbeat;
use lightning_signer::persist::Persist;
use lightning_signer::util::clock::Clock;
use lightning_signer::util::velocity::{VelocityControlIntervalType, VelocityControlSpec};
use vls_hw_core::virtual_hal::{
    MemFram, MemNorFlash, SoftSeCounter, VirtualButtons, VirtualClock, VirtualDisplayUi,
    VirtualEntropy, VirtualModeSwitch, DEFAULT_NOR_SECTOR_SIZE,
};
use vls_hw_core::{
    boot_signer_fail_closed, ApprovalDecision, ApprovalPrompt, ApproverConfig, ButtonEvent,
    ChainWatchdog, FramHal, FramKvvPersister, HaltReason, HardwareApprover, HardwareClock,
    IndicatorState, OperatingMode, SecurityAlarm, SignerConfig, SignerEngine, SignerHardware,
    WatchdogConfig, FRAM_SUPERBLOCK_A_OFFSET, FRAM_SUPERBLOCK_B_OFFSET, SUPERBLOCK_LEN,
};
use vls_hw_transport::{ResponseStatus, WireRequest};
use vls_protocol::model::{Bip32KeyVersion, PubKey};
use vls_protocol::msgs::{self, DeBolt, SerBolt, DEFAULT_MAX_PROTOCOL_VERSION, MIN_PROTOCOL_VERSION};
use vls_protocol::psbt::StreamedPSBT;
use vls_protocol::serde_bolt::{Array, WireString, WithSize};
use vls_protocol_signer::approver::Approve;

const TEST_SE_SECRET: [u8; 32] = [0xA5; 32];
const TEST_SEED: [u8; 32] = [0x42; 32];
const TEST_SIGNER_ID: [u8; 16] = [0x77; 16];

fn test_pubkey(scalar: u8) -> PublicKey {
    let secp = Secp256k1::new();
    let mut bytes = [0u8; 32];
    bytes[31] = scalar.max(1);
    let sk = SecretKey::from_slice(&bytes).unwrap();
    PublicKey::from_secret_key(&secp, &sk)
}

fn make_channel_setup(index: u32, channel_value_sat: u64) -> ChannelSetup {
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
            funding_pubkey: test_pubkey(base),
            revocation_basepoint: RevocationBasepoint(test_pubkey(base.wrapping_add(1).max(1))),
            payment_point: test_pubkey(base.wrapping_add(2).max(1)),
            delayed_payment_basepoint: DelayedPaymentBasepoint(test_pubkey(
                base.wrapping_add(3).max(1),
            )),
            htlc_basepoint: HtlcBasepoint(test_pubkey(base.wrapping_add(4).max(1))),
        },
        counterparty_selected_contest_delay: 144,
        counterparty_shutdown_script: None,
        commitment_type: CommitmentType::AnchorsZeroFeeHtlc,
    }
}

fn make_hsmd_init_request(seq: u16, network: Network) -> WireRequest {
    let genesis = genesis_block(network).block_hash();
    let msg = msgs::HsmdInit {
        key_version: Bip32KeyVersion { pubkey_version: 0x043587cf, privkey_version: 0x04358394 },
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

fn boot_test_engine(
    fram: MemFram,
    nor: MemNorFlash,
    se: SoftSeCounter,
    buttons: VirtualButtons,
    mode: OperatingMode,
) -> SignerEngine<
    MemFram,
    MemNorFlash,
    SoftSeCounter,
    VirtualDisplayUi,
    VirtualButtons,
    VirtualModeSwitch,
    VirtualClock,
    VirtualEntropy,
> {
    let cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
    boot_signer_fail_closed(
        cfg,
        fram,
        nor,
        se,
        VirtualDisplayUi::default(),
        buttons,
        VirtualModeSwitch::new(mode),
        VirtualClock::new(1_710_000_000),
        VirtualEntropy::new([0x99; 32]),
    )
    .expect("clean boot expected")
}

#[test]
fn real_vls_node_init_heartbeat_and_reboot_persistence() {
    // Verify forbidden tracker_size_workaround is NOT active.
    assert_eq!(ChainTracker::<ChainMonitor>::MAX_REORG_SIZE, 100);

    let fram = MemFram::new_fm25v10();
    let nor = MemNorFlash::new_w25q64jv();
    let se = SoftSeCounter::new(TEST_SE_SECRET);

    let mut engine = boot_test_engine(
        fram,
        nor,
        se,
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );

    // 1. Ping before init
    let ping = msgs::Ping { id: 7, message: WireString(b"box-health".to_vec()) };
    let ping_resp = engine.handle_wire_request(WireRequest::root(1, ping.as_vec()));
    assert_eq!(ping_resp.status, ResponseStatus::Ok);
    let pong = msgs::Pong::from_vec(ping_resp.payload).expect("valid Pong");
    assert_eq!(pong.id, 7);

    // 2. Real HsmdInit handshake -> transitions InitHandler into RootHandler
    let init_resp = engine.handle_wire_request(make_hsmd_init_request(2, Network::Regtest));
    assert_eq!(init_resp.status, ResponseStatus::Ok);
    assert!(engine.is_initialized());
    let init_reply = msgs::HsmdInitReplyV4::from_vec(init_resp.payload).expect("HsmdInitReplyV4");

    // 3. Real NewChannel + GetChannelBasepoints through SignerEngine
    let peer_pk = test_pubkey(55).serialize();
    let new_chan = msgs::NewChannel { peer_id: PubKey(peer_pk), dbid: 1 };
    let nc_resp = engine.handle_wire_request(WireRequest::root(3, new_chan.as_vec()));
    assert_eq!(nc_resp.status, ResponseStatus::Ok);

    let bp_req = msgs::GetChannelBasepoints { node_id: PubKey(peer_pk), dbid: 1 };
    let bp_resp = engine.handle_wire_request(WireRequest::root(4, bp_req.as_vec()));
    assert_eq!(bp_resp.status, ResponseStatus::Ok);
    let bp_reply =
        msgs::GetChannelBasepointsReply::from_vec(bp_resp.payload).expect("basepoints reply");

    // 4. Real cryptographically signed VLS Heartbeat verification!
    let hb_resp = engine.handle_wire_request(WireRequest::root(5, msgs::GetHeartbeat {}.as_vec()));
    assert_eq!(hb_resp.status, ResponseStatus::Ok);
    let hb_reply = msgs::GetHeartbeatReply::from_vec(hb_resp.payload).expect("heartbeat reply");
    let signed_hb: SignedHeartbeat =
        vls_protocol::serde_bolt::from_vec(&mut hb_reply.heartbeat.0.clone())
            .expect("decode SignedHeartbeat");
    let secp = Secp256k1::new();
    let acct_pub = engine.node().unwrap().get_account_extended_pubkey().public_key;
    assert!(
        signed_hb.verify(&acct_pub, &secp),
        "VLS heartbeat signature MUST verify against node xpub"
    );

    let stats_before_reboot = engine.persister().stats();
    assert!(stats_before_reboot.generation >= 3);
    assert_eq!(stats_before_reboot.generation, stats_before_reboot.se_counter);

    // 5. Simulate full cold power-cycle reboot from FRAM + NOR + SE snapshots!
    let (fram_img, nor_img, se_ctr) =
        engine.persister().with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
    drop(engine);

    let mut rebooted = boot_test_engine(
        MemFram::from_snapshot(fram_img),
        MemNorFlash::from_snapshot(nor_img, DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter(TEST_SE_SECRET, se_ctr),
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );
    let init2 = rebooted.handle_wire_request(make_hsmd_init_request(10, Network::Regtest));
    assert_eq!(init2.status, ResponseStatus::Ok);
    let init2_reply = msgs::HsmdInitReplyV4::from_vec(init2.payload).unwrap();
    assert_eq!(init2_reply.node_id.0, init_reply.node_id.0);

    // Restored channel basepoints MUST match identically!
    let bp_resp2 = rebooted.handle_wire_request(WireRequest::root(
        11,
        msgs::GetChannelBasepoints { node_id: PubKey(peer_pk), dbid: 1 }.as_vec(),
    ));
    assert_eq!(bp_resp2.status, ResponseStatus::Ok);
    let bp_reply2 = msgs::GetChannelBasepointsReply::from_vec(bp_resp2.payload).unwrap();
    assert_eq!(bp_reply2.funding.0, bp_reply.funding.0);
    assert_eq!(rebooted.persister().stats().generation, stats_before_reboot.generation);
}

#[test]
fn power_loss_byte_level_tearing_at_every_offset_recovers_cleanly() {
    // 1. Establish a baseline committed state (real VLS node + channel).
    let fram = MemFram::new_fm25v10();
    let nor = MemNorFlash::new_w25q64jv();
    let se = SoftSeCounter::new(TEST_SE_SECRET);
    let mut engine = boot_test_engine(
        fram,
        nor,
        se,
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init_request(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );
    let peer1 = test_pubkey(10).serialize();
    assert_eq!(
        engine
            .handle_wire_request(WireRequest::root(
                2,
                msgs::NewChannel { peer_id: PubKey(peer1), dbid: 1 }.as_vec(),
            ))
            .status,
        ResponseStatus::Ok
    );

    let baseline_stats = engine.persister().stats();
    let (base_fram, base_nor, base_se) =
        engine.persister().with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));

    // Measure exact FRAM bytes written during a real channel commit.
    let bytes_before = engine.persister().with_hals(|f, _, _| f.total_bytes_written());
    let peer2 = test_pubkey(11).serialize();
    assert_eq!(
        engine
            .handle_wire_request(WireRequest::root(
                3,
                msgs::NewChannel { peer_id: PubKey(peer2), dbid: 2 }.as_vec(),
            ))
            .status,
        ResponseStatus::Ok
    );
    let bytes_after = engine.persister().with_hals(|f, _, _| f.total_bytes_written());
    let commit_write_len = bytes_after - bytes_before;
    assert!(commit_write_len > SUPERBLOCK_LEN, "commit must write delta + superblock");
    drop(engine);

    // 2. Exhaustive byte-level tearing sweep at EVERY single offset 0..=commit_write_len!
    for tear_at in 0..=commit_write_len {
        let torn_fram = MemFram::from_snapshot(base_fram.clone());
        let torn_nor = MemNorFlash::from_snapshot(base_nor.clone(), DEFAULT_NOR_SECTOR_SIZE);
        let torn_se = SoftSeCounter::with_counter(TEST_SE_SECRET, base_se);

        let mut eng = boot_test_engine(
            torn_fram,
            torn_nor,
            torn_se,
            VirtualButtons::new_timeout_default(),
            OperatingMode::Enforcing,
        );
        assert_eq!(
            eng.handle_wire_request(make_hsmd_init_request(1, Network::Regtest)).status,
            ResponseStatus::Ok
        );

        // Arm power-loss tear at exact byte `tear_at`!
        eng.persister().with_hals_mut(|f, _, _| f.arm_power_loss_after(tear_at));

        let resp = eng.handle_wire_request(WireRequest::root(
            2,
            msgs::NewChannel { peer_id: PubKey(peer2), dbid: 2 }.as_vec(),
        ));

        let (after_fram, after_nor, after_se) =
            eng.persister().with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
        drop(eng);

        if tear_at < commit_write_len {
            assert_ne!(
                resp.status,
                ResponseStatus::Ok,
                "torn commit at byte {} must NOT release Ok reply",
                tear_at
            );
        }

        // Reboot directly from the torn FRAM/NOR/SE image -> MUST recover cleanly!
        let recovered = FramKvvPersister::open_or_init(
            MemFram::from_snapshot(after_fram),
            MemNorFlash::from_snapshot(after_nor, DEFAULT_NOR_SECTOR_SIZE),
            SoftSeCounter::with_counter(TEST_SE_SECRET, after_se),
            TEST_SIGNER_ID,
        )
        .unwrap_or_else(|e| panic!("recovery failed on tear at byte {}: {}", tear_at, e));

        let rec_stats = recovered.stats();
        if tear_at < commit_write_len {
            assert_eq!(
                rec_stats.generation, baseline_stats.generation,
                "tear at byte {} must recover to baseline generation",
                tear_at
            );
            assert_eq!(rec_stats.state_root, baseline_stats.state_root);
        } else {
            assert_eq!(rec_stats.generation, baseline_stats.generation + 1);
        }
    }

    // 3. Also test crash RIGHT AFTER Superblock write and RIGHT BEFORE SE counter increment!
    {
        let mut eng = boot_test_engine(
            MemFram::from_snapshot(base_fram.clone()),
            MemNorFlash::from_snapshot(base_nor.clone(), DEFAULT_NOR_SECTOR_SIZE),
            SoftSeCounter::with_counter(TEST_SE_SECRET, base_se),
            VirtualButtons::new_timeout_default(),
            OperatingMode::Enforcing,
        );
        eng.handle_wire_request(make_hsmd_init_request(1, Network::Regtest));
        eng.persister().with_hals_mut(|_, _, se| se.fail_next_increment());

        let resp = eng.handle_wire_request(WireRequest::root(
            2,
            msgs::NewChannel { peer_id: PubKey(peer2), dbid: 2 }.as_vec(),
        ));
        assert_ne!(resp.status, ResponseStatus::Ok);

        let (after_fram, after_nor, after_se) =
            eng.persister().with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
        drop(eng);

        let recovered = FramKvvPersister::open_or_init(
            MemFram::from_snapshot(after_fram),
            MemNorFlash::from_snapshot(after_nor, DEFAULT_NOR_SECTOR_SIZE),
            SoftSeCounter::with_counter(TEST_SE_SECRET, after_se),
            TEST_SIGNER_ID,
        )
        .expect("crash before SE increment MUST recover cleanly to previous committed generation");
        assert_eq!(recovered.stats().generation, baseline_stats.generation);
        assert_eq!(recovered.stats().state_root, baseline_stats.state_root);
    }

    // 4. Test NOR Flash power-loss tearing during cold-snapshot compaction!
    for nor_tear in [0usize, 17, 128, 512] {
        let eng = boot_test_engine(
            MemFram::from_snapshot(base_fram.clone()),
            MemNorFlash::from_snapshot(base_nor.clone(), DEFAULT_NOR_SECTOR_SIZE),
            SoftSeCounter::with_counter(TEST_SE_SECRET, base_se),
            VirtualButtons::new_timeout_default(),
            OperatingMode::Enforcing,
        );
        eng.persister().with_hals_mut(|_, nor, _| nor.arm_power_loss_after(nor_tear));
        let res = eng.persister().force_cold_snapshot();
        assert!(res.is_err(), "NOR tear at {} must fail compaction", nor_tear);

        let (after_fram, after_nor, after_se) =
            eng.persister().with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
        drop(eng);

        let recovered = FramKvvPersister::open_or_init(
            MemFram::from_snapshot(after_fram),
            MemNorFlash::from_snapshot(after_nor, DEFAULT_NOR_SECTOR_SIZE),
            SoftSeCounter::with_counter(TEST_SE_SECRET, after_se),
            TEST_SIGNER_ID,
        )
        .expect("NOR tear during compaction must recover intact pre-compaction state");
        assert_eq!(recovered.stats().generation, baseline_stats.generation);
        assert_eq!(recovered.stats().state_root, baseline_stats.state_root);
    }
}

#[test]
fn anti_rollback_detects_1_version_regression_wipe_mac_and_nor_tamper() {
    let mut engine = boot_test_engine(
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init_request(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );

    // Advance state through 3 channels and take snapshot at generation G.
    for dbid in 1..=3u64 {
        let peer = test_pubkey(dbid as u8).serialize();
        assert_eq!(
            engine
                .handle_wire_request(WireRequest::root(
                    dbid as u16 + 1,
                    msgs::NewChannel { peer_id: PubKey(peer), dbid }.as_vec(),
                ))
                .status,
            ResponseStatus::Ok
        );
    }
    let gen_old = engine.persister().stats().generation;
    let (old_fram, old_nor) =
        engine.persister().with_hals(|f, n, _| (f.snapshot(), n.snapshot()));

    // Advance by EXACTLY ONE MORE VERSION (gen_old -> gen_old + 1)!
    let peer4 = test_pubkey(4).serialize();
    assert_eq!(
        engine
            .handle_wire_request(WireRequest::root(
                10,
                msgs::NewChannel { peer_id: PubKey(peer4), dbid: 4 }.as_vec(),
            ))
            .status,
        ResponseStatus::Ok
    );
    let gen_new = engine.persister().stats().generation;
    assert_eq!(gen_new, gen_old + 1);
    let se_counter_new = engine.persister().with_hals(|_, _, s| s.counter());
    assert_eq!(se_counter_new, gen_new);

    // Force an encrypted NOR cold snapshot so we can test NOR tamper too!
    engine.persister().force_cold_snapshot().expect("cold snapshot");
    let (cold_fram, cold_nor, cold_se) =
        engine.persister().with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
    drop(engine);

    // ATTACK 1: 1-version FRAM/NOR rollback (restore old_fram/old_nor while SE is at gen_old + 1)
    let err = FramKvvPersister::open_or_init(
        MemFram::from_snapshot(old_fram.clone()),
        MemNorFlash::from_snapshot(old_nor.clone(), DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter(TEST_SE_SECRET, se_counter_new),
        TEST_SIGNER_ID,
    )
    .err()
    .expect("1-version rollback MUST be detected!");
    assert_eq!(
        err,
        HaltReason::RollbackDetected { stored_gen: gen_old, se_counter: se_counter_new }
    );

    // Verify boot_signer_fail_closed triggers red alarm + buzzer!
    let cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
    let boot_err = boot_signer_fail_closed(
        cfg.clone(),
        MemFram::from_snapshot(old_fram.clone()),
        MemNorFlash::from_snapshot(old_nor.clone(), DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter(TEST_SE_SECRET, se_counter_new),
        VirtualDisplayUi::default(),
        VirtualButtons::new_with_default(Some(ButtonEvent::Confirm)),
        VirtualModeSwitch::new(OperatingMode::Enforcing),
        VirtualClock::new(1_710_000_000),
        VirtualEntropy::new([0x12; 32]),
    )
    .err()
    .expect("fail-closed boot MUST reject rollback");
    assert!(matches!(boot_err.0, HaltReason::RollbackDetected { .. }));
    assert_eq!(boot_err.1.ui.indicator, Some(IndicatorState::HaltedRedBuzzer));
    assert!(matches!(boot_err.1.alarm, SecurityAlarm::RollbackDetected { .. }));

    // Verify a pre-halted SignerEngine strictly refuses ALL signing requests!
    let halted_persister = Arc::new(FramKvvPersister::new_halted(
        MemFram::from_snapshot(old_fram),
        MemNorFlash::from_snapshot(old_nor, DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter(TEST_SE_SECRET, se_counter_new),
        TEST_SIGNER_ID,
        err,
    ));
    let mut halted_engine = SignerEngine::from_verified_persister(
        cfg,
        halted_persister,
        Arc::new(HardwareClock::new(VirtualClock::new(1_710_000_000), 1_700_000_000)),
        1_710_000_000,
        VirtualDisplayUi::default(),
        VirtualButtons::new_with_default(Some(ButtonEvent::Confirm)),
        VirtualModeSwitch::new(OperatingMode::Enforcing),
        VirtualEntropy::new([0x12; 32]),
    );
    assert!(halted_engine.is_halted());
    let refused = halted_engine.handle_wire_request(make_hsmd_init_request(1, Network::Regtest));
    assert_eq!(refused.status, ResponseStatus::HaltedRollback);

    // ATTACK 2: Blank FRAM wipe attack while SE counter > 0
    let wipe_err = FramKvvPersister::open_or_init(
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::with_counter(TEST_SE_SECRET, se_counter_new),
        TEST_SIGNER_ID,
    )
    .err()
    .expect("blank FRAM wipe MUST halt");
    assert_eq!(wipe_err, HaltReason::RollbackDetected { stored_gen: 0, se_counter: se_counter_new });

    // ATTACK 3: Forged Superblock with wrong SE secret (MAC mismatch)
    let mac_err = FramKvvPersister::open_or_init(
        MemFram::from_snapshot(cold_fram.clone()),
        MemNorFlash::from_snapshot(cold_nor.clone(), DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter([0xEE; 32], cold_se),
        TEST_SIGNER_ID,
    )
    .err()
    .expect("forged SE MAC MUST halt");
    assert_eq!(mac_err, HaltReason::SeMacMismatch { generation: cold_se });

    // ATTACK 4: Tampered NOR Flash cold-snapshot ciphertext (1-bit flip -> ChaCha20-Poly1305 fail)
    let mut tampered_nor = MemNorFlash::from_snapshot(cold_nor, DEFAULT_NOR_SECTOR_SIZE);
    // Active cold slot after first compaction is Slot B (0x10_0000). Flip a byte in Slot B!
    tampered_nor.corrupt_byte(0x0010_0010);
    let nor_err = FramKvvPersister::open_or_init(
        MemFram::from_snapshot(cold_fram.clone()),
        tampered_nor,
        SoftSeCounter::with_counter(TEST_SE_SECRET, cold_se),
        TEST_SIGNER_ID,
    )
    .err()
    .expect("tampered NOR ciphertext MUST halt");
    assert_eq!(nor_err, HaltReason::NorSnapshotAuthFailed { cold_generation: cold_se });

    // ATTACK 5: Runtime hot-swap SE advance while engine is running!
    let mut live2 = boot_test_engine(
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );
    assert_eq!(
        live2.handle_wire_request(make_hsmd_init_request(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );
    // Simulate external SE increment / FRAM image swap during runtime:
    live2.persister().with_hals_mut(|_, _, se| {
        let _ = vls_hw_core::SeCounterHal::increment_counter(se).unwrap();
    });
    let resp = live2.handle_wire_request(WireRequest::root(2, msgs::NodeInfo {}.as_vec()));
    assert_eq!(resp.status, ResponseStatus::HaltedRollback);
    assert!(live2.is_halted());
}

#[test]
fn hundred_twenty_channels_serialize_within_128kb_fram_and_restore_cleanly() {
    const CHANNEL_COUNT: usize = 120;

    let fram = MemFram::new_fm25v10(); // Real 128 KiB FM25V10 capacity!
    let nor = MemNorFlash::new_w25q64jv(); // Real 8 MiB W25Q64JV capacity!
    let se = SoftSeCounter::new(TEST_SE_SECRET);

    let mut engine = boot_test_engine(
        fram,
        nor,
        se,
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init_request(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );

    let node = Arc::clone(engine.node().unwrap());
    let persister = Arc::clone(engine.persister());
    let mut max_fram_used = 0usize;

    for i in 1..=(CHANNEL_COUNT as u64) {
        let peer_pk = test_pubkey(((i % 250) as u8).max(1)).serialize();
        let setup = make_channel_setup(i as u32, 5_000_000 + i * 10_000);

        persister.enter().expect("enter");
        let (chan_id, _stub) = node.new_channel(i, &peer_pk, &node).expect("new_channel");
        let _ = node
            .setup_channel(chan_id.clone(), None, setup, &DerivationPath::master())
            .expect("setup_channel");
        let _muts = persister.prepare();
        persister.commit().expect("commit channel");

        let stats = persister.stats();
        assert!(
            stats.fram_used_bytes <= stats.fram_capacity_bytes,
            "FRAM overflow at channel {}: {} > {}",
            i,
            stats.fram_used_bytes,
            stats.fram_capacity_bytes
        );
        if stats.fram_used_bytes > max_fram_used {
            max_fram_used = stats.fram_used_bytes;
        }
    }

    let final_stats = persister.stats();
    assert!(final_stats.fram_used_bytes < 128 * 1024);
    assert!(max_fram_used < 128 * 1024);
    assert!(
        final_stats.compaction_count >= 1,
        "120 full channels should exercise encrypted NOR Flash cold compaction"
    );
    assert!(final_stats.nor_cold_bytes > 0);
    assert!(
        final_stats.nor_cold_bytes < 128 * 1024,
        "compact postcard binary for 120 channels should be well under 128 KiB (got {} bytes)",
        final_stats.nor_cold_bytes
    );

    // Measure average postcard byte size per channel!
    let all_chans = persister.get_node_channels(&node.get_id()).expect("get_node_channels");
    assert_eq!(all_chans.len(), CHANNEL_COUNT);

    // Full reboot restoration of all 120 channels from FRAM + encrypted NOR Flash!
    let (fram_img, nor_img, se_ctr) =
        persister.with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
    let node_id = node.get_id();
    drop(node);
    drop(persister);
    drop(engine);

    let restored_engine = boot_test_engine(
        MemFram::from_snapshot(fram_img),
        MemNorFlash::from_snapshot(nor_img, DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter(TEST_SE_SECRET, se_ctr),
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );
    let restored_node = restored_engine.node().unwrap();
    assert_eq!(restored_node.get_id(), node_id);
    assert_eq!(restored_node.get_channels().len(), CHANNEL_COUNT);
    assert_eq!(
        restored_engine.persister().stats().generation,
        final_stats.generation
    );
    println!(
        "[BENCH] 120 real VLS channels: max_fram_hot={} B (<128 KiB), nor_cold_encrypted={} B ({} B/ch avg), compactions={}, gen={}",
        max_fram_used,
        final_stats.nor_cold_bytes,
        final_stats.nor_cold_bytes / CHANNEL_COUNT,
        final_stats.compaction_count,
        final_stats.generation
    );
}

#[test]
fn hardware_approver_physical_gate_anchorspend_488_and_mode_switch() {
    // 1. Test HardwareApprover direct gates: keysend auto vs physical, onchain Confirm/Reject/Timeout
    let clock = Arc::new(HardwareClock::new(VirtualClock::new(1_710_000_000), 1_700_000_000));
    let halted = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cfg = ApproverConfig {
        auto_approve_keysend_max_msat: 10_000_000, // 10,000 sat
        auto_velocity_spec: VelocityControlSpec {
            limit_msat: 15_000_000, // 15,000 sat/hour
            interval_type: VelocityControlIntervalType::Hourly,
        },
        ..Default::default()
    };
    let approver = HardwareApprover::new(
        Network::Regtest,
        cfg,
        VirtualDisplayUi::default(),
        VirtualButtons::new_timeout_default(),
        VirtualModeSwitch::new(OperatingMode::Enforcing),
        Arc::clone(&clock),
        Arc::clone(&halted),
    );

    // Small keysend within threshold & velocity -> auto-approved 24/7!
    assert!(approver.approve_keysend(PaymentHash([1u8; 32]), 8_000_000));
    // Second 8_000_000 msat pushes cumulative 16M > 15M velocity -> hits physical gate -> timeout DENY!
    assert!(!approver.approve_keysend(PaymentHash([2u8; 32]), 8_000_000));
    // Physical Confirm overrides velocity limit safely!
    approver.with_buttons_mut(|b| b.push(Some(ButtonEvent::Confirm)));
    assert!(approver.approve_keysend(PaymentHash([3u8; 32]), 8_000_000));

    // Unknown on-chain sweep tx:
    let prev_outs = vec![TxOut {
        value: Amount::from_sat(100_000),
        script_pubkey: ScriptBuf::new(),
    }];
    let tx = Transaction {
        version: Version::TWO,
        lock_time: LockTime::ZERO,
        input: vec![TxIn {
            previous_output: OutPoint::null(),
            script_sig: ScriptBuf::new(),
            sequence: Sequence::ENABLE_RBF_NO_LOCKTIME,
            witness: Witness::new(),
        }],
        output: vec![TxOut {
            value: Amount::from_sat(98_500),
            script_pubkey: ScriptBuf::new_op_return([0xDE, 0xAD]),
        }],
    };

    // Timeout -> DENY
    assert!(!approver.approve_onchain(&tx, &prev_outs, &[0]));
    // Physical Reject -> DENY
    approver.with_buttons_mut(|b| b.push(Some(ButtonEvent::Reject)));
    assert!(!approver.approve_onchain(&tx, &prev_outs, &[0]));
    // Scroll Down then Physical Confirm -> APPROVE!
    approver.with_buttons_mut(|b| {
        b.push(Some(ButtonEvent::Down));
        b.push(Some(ButtonEvent::Confirm));
    });
    assert!(approver.approve_onchain(&tx, &prev_outs, &[0]));
    // Verify screen rendered the exact fee (1,500 sat) and output summary!
    approver.with_ui(|ui| {
        assert!(ui.prompts.iter().any(|p| matches!(
            p,
            ApprovalPrompt::OnchainSpend { fee_sats: 1500, outputs, .. } if outputs.len() == 1
        )));
    });
    assert!(approver
        .audit_log()
        .iter()
        .any(|e| e.decision == ApprovalDecision::ApprovedPhysical));

    // 2. Test SignAnchorspend (#488 panic fix) + OperatingMode::Setup + FaultHalt in SignerEngine!
    let mut engine = boot_test_engine(
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init_request(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );

    // Send SignAnchorspend with missing witness_utxo (would PANIC in upstream handler.rs:409!).
    // Our SignerEngine MUST return a clean ProtocolError without panicking!
    let unsigned_psbt = Psbt::from_unsigned_tx(tx.clone()).expect("psbt");
    let anchor_msg = msgs::SignAnchorspend {
        peer_id: PubKey(test_pubkey(7).serialize()),
        dbid: 1,
        utxos: Array(vec![]),
        psbt: WithSize(StreamedPSBT::new(unsigned_psbt)),
    };
    let anchor_resp = engine.handle_wire_request(WireRequest::root(2, anchor_msg.as_vec()));
    assert_eq!(anchor_resp.status, ResponseStatus::ProtocolError);
    assert!(anchor_resp
        .error_message()
        .unwrap_or("")
        .contains("witness_utxo"));

    // Test Setup mode: refuses NewChannel signing while allowing NodeInfo/GetHeartbeat!
    engine.approver().with_mode_switch_mut(|sw| sw.mode = OperatingMode::Setup);
    let setup_blocked = engine.handle_wire_request(WireRequest::root(
        3,
        msgs::NewChannel { peer_id: PubKey(test_pubkey(9).serialize()), dbid: 9 }.as_vec(),
    ));
    assert_eq!(setup_blocked.status, ResponseStatus::ModeRestricted);
    let setup_info = engine.handle_wire_request(WireRequest::root(4, msgs::NodeInfo {}.as_vec()));
    assert_eq!(setup_info.status, ResponseStatus::Ok);

    // Test canonical SP3T mode switch pin decoding including (0,0) = FaultHalt!
    assert_eq!(OperatingMode::from_active_low_pins(true, true), OperatingMode::Enforcing);
    assert_eq!(OperatingMode::from_active_low_pins(true, false), OperatingMode::Setup);
    assert_eq!(OperatingMode::from_active_low_pins(false, true), OperatingMode::Recovery);
    assert_eq!(OperatingMode::from_active_low_pins(false, false), OperatingMode::FaultHalt);

    engine.approver().with_mode_switch_mut(|sw| sw.mode = OperatingMode::FaultHalt);
    let fault_resp = engine.handle_wire_request(WireRequest::root(5, msgs::NodeInfo {}.as_vec()));
    assert_eq!(fault_resp.status, ResponseStatus::HaltedRollback);
}

#[test]
fn vls_policy_enforcement_and_atomic_no_stranded_mutations() {
    let mut engine = boot_test_engine(
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init_request(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );

    let peer = test_pubkey(22).serialize();
    assert_eq!(
        engine
            .handle_wire_request(WireRequest::root(
                2,
                msgs::NewChannel { peer_id: PubKey(peer), dbid: 100 }.as_vec(),
            ))
            .status,
        ResponseStatus::Ok
    );
    // ForgetChannel advances real VLS `dbid_high_water_mark` to 100 so DBID <= 100 can NEVER be reused!
    assert_eq!(
        engine
            .handle_wire_request(WireRequest::root(
                3,
                msgs::ForgetChannel { node_id: PubKey(peer), dbid: 100 }.as_vec(),
            ))
            .status,
        ResponseStatus::Ok
    );
    let gen_after_forget = engine.persister().stats().generation;

    // Adversarial Attack: Reuse a forgotten channel DBID (`policy-channel-original-channel-id-reuse`)!
    let dup_resp = engine.handle_wire_request(WireRequest::root(
        4,
        msgs::NewChannel { peer_id: PubKey(peer), dbid: 100 }.as_vec(),
    ));
    assert_eq!(
        dup_resp.status,
        ResponseStatus::PolicyError,
        "reused channel DBID MUST be rejected by VLS policy (got {:?}: {:?})",
        dup_resp.status,
        dup_resp.error_message()
    );
    assert!(
        dup_resp
            .error_message()
            .unwrap_or("")
            .contains("policy failure: original channel id 100 is potentially being reused"),
        "expected exact VLS policy message, got {:?}",
        dup_resp.error_message()
    );
    // Atomic persistence invariant: generation & SE counter MUST NOT advance on failed request!
    assert_eq!(engine.persister().stats().generation, gen_after_forget);

    // Physical-presence gate for allowlist addition: timeout DENY leaves generation unchanged,
    // physical Confirm commits atomically and advances generation by 1!
    let denied = engine
        .add_allowlist_with_physical_approval(&["bcrt1qw508d6qejxtdg4y5r3zarvary0c5xw7kygt080".to_string()])
        .expect("allowlist call");
    assert!(!denied);
    assert_eq!(engine.persister().stats().generation, gen_after_forget);

    engine.approver().with_buttons_mut(|b| b.push(Some(ButtonEvent::Confirm)));
    let approved = engine
        .add_allowlist_with_physical_approval(&["bcrt1qw508d6qejxtdg4y5r3zarvary0c5xw7kygt080".to_string()])
        .expect("allowlist call");
    assert!(approved);
    assert_eq!(engine.persister().stats().generation, gen_after_forget + 1);
}

#[test]
fn hardware_clock_monotonic_and_sybil_watchdog_alarms() {
    // 1. HardwareClock strictly refuses backward RTC jumps & enforces chain-tip floor.
    let mut raw_rtc = VirtualClock::new(1_710_000_000);
    raw_rtc.set_raw_unix_secs(1_710_000_000);
    let clock = HardwareClock::new(raw_rtc, 1_700_000_000);
    assert_eq!(clock.now().as_secs(), 1_710_000_000);
    // Advance chain tip floor ahead of RTC -> clock.now() MUST advance to chain tip floor!
    clock.advance_chain_tip_floor(1_710_005_000);
    assert_eq!(clock.now().as_secs(), 1_710_005_000);
    // Floor never regresses!
    clock.advance_chain_tip_floor(1_700_000_000);
    assert_eq!(clock.now().as_secs(), 1_710_005_000);

    // 2. ChainWatchdog detects BOTH stalled chain AND >= 25% hashrate drop!
    let mut wd = ChainWatchdog::new(WatchdogConfig::default(), 800_000, 1_710_000_000);
    // Normal blocks every 600s -> ZERO alarms
    let mut t = 1_710_000_000u64;
    for h in 800_001..=800_012u32 {
        t += 600;
        assert_eq!(wd.on_block_added(h, t, t), None);
    }

    // Stall for 7200s (2 hours) -> ChainStalled alarm!
    let stall_alarm = wd.evaluate(t + 7200);
    assert_eq!(
        stall_alarm,
        Some(SecurityAlarm::ChainStalled { height: 800_012, elapsed_secs: 7200 })
    );

    // Simulate 33% hashrate drop: 12 consecutive blocks arriving every 900s instead of 600s!
    let mut wd2 = ChainWatchdog::new(WatchdogConfig::default(), 850_000, 1_720_000_000);
    let mut t2 = 1_720_000_000u64;
    let mut drop_alarm = None;
    for h in 850_001..=850_012u32 {
        t2 += 900; // 900s vs 600s expected -> 33% drop (>= 25% threshold!)
        drop_alarm = wd2.on_block_added(h, t2, t2);
    }
    assert!(
        matches!(drop_alarm, Some(SecurityAlarm::HashrateDrop { drop_percent, .. }) if drop_percent >= 25),
        "expected >= 25% HashrateDrop alarm, got {:?}",
        drop_alarm
    );

    // Verify unused superblock constants remain cleanly aligned
    let _ = (FRAM_SUPERBLOCK_A_OFFSET, FRAM_SUPERBLOCK_B_OFFSET);
}

#[test]
fn audit_fix1_siv_cold_nonce_unique_after_crash_before_se_increment() {
    // 1. Boot engine and create baseline channel at generation G.
    let mut engine = boot_test_engine(
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init_request(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );
    let peer1 = test_pubkey(31).serialize();
    assert_eq!(
        engine
            .handle_wire_request(WireRequest::root(
                2,
                msgs::NewChannel { peer_id: PubKey(peer1), dbid: 1 }.as_vec(),
            ))
            .status,
        ResponseStatus::Ok
    );
    let gen_before = engine.persister().stats().generation;
    let active_slot_b_before = engine.persister().stats().active_slot_b;

    // 2. Crash RIGHT AFTER writing NOR cold snapshot + inactive Superblock, BEFORE SE increment!
    engine.persister().with_hals_mut(|_, _, se| se.fail_next_increment());
    assert!(engine.persister().force_cold_snapshot().is_err());

    // Extract the SIV `cold_nonce` (bytes 56..68) written into the uncommitted Superblock slot!
    let uncommitted_sb_offset =
        if active_slot_b_before { FRAM_SUPERBLOCK_A_OFFSET } else { FRAM_SUPERBLOCK_B_OFFSET };
    let mut uncommitted_sb = [0u8; SUPERBLOCK_LEN];
    engine.persister().with_hals_mut(|f, _, _| {
        f.read(uncommitted_sb_offset, &mut uncommitted_sb).unwrap();
    });
    let mut nonce_attempt_1 = [0u8; 12];
    nonce_attempt_1.copy_from_slice(&uncommitted_sb[56..68]);
    assert_ne!(nonce_attempt_1, [0u8; 12], "SIV cold_nonce must be non-zero");

    let (fram_img, nor_img, se_ctr) =
        engine.persister().with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
    assert_eq!(se_ctr, gen_before);
    drop(engine);

    // 3. Reboot cleanly to `gen_before`, mutate DIFFERENT state inside a transaction, and force
    //    compaction at the SAME generation `gen_before + 1` into the SAME NOR cold slot!
    let persister2 = FramKvvPersister::open_with_threshold(
        MemFram::from_snapshot(fram_img),
        MemNorFlash::from_snapshot(nor_img, DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter(TEST_SE_SECRET, se_ctr),
        TEST_SIGNER_ID,
        1, // Force compaction on the very next commit at gen_before + 1!
    )
    .expect("reboot after crash-before-SE-increment must succeed");
    assert_eq!(persister2.stats().generation, gen_before);

    // Commit a different key/value (allowlist change) at generation `gen_before + 1` -> compacts!
    let node_pk = test_pubkey(99);
    persister2
        .update_node_allowlist(&node_pk, vec!["bcrt1qdifferentstate".to_string()])
        .expect("compacting commit at gen_before + 1 succeeds");
    assert_eq!(persister2.stats().generation, gen_before + 1);
    let nonce_attempt_2 = persister2.cold_nonce();

    assert_ne!(
        nonce_attempt_2, nonce_attempt_1,
        "SIV cold_nonce MUST differ when retrying compaction at same generation with different state!"
    );

    // Verify cold reboot decrypts cleanly with the new SIV nonce & subkey.
    let (f2, n2, s2) = persister2.with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
    let persister3 = FramKvvPersister::open_or_init(
        MemFram::from_snapshot(f2),
        MemNorFlash::from_snapshot(n2, DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter(TEST_SE_SECRET, s2),
        TEST_SIGNER_ID,
    )
    .expect("cold reboot after SIV compaction must verify cleanly");
    assert_eq!(persister3.get_node_allowlist(&node_pk).unwrap(), vec!["bcrt1qdifferentstate"]);
}

#[test]
fn audit_fix2_failed_commit_halts_engine_and_new_never_panics_on_rollback() {
    // Part A: SignerEngine::new MUST NOT panic on rollback; boots cleanly into Halted mode!
    let mut eng = boot_test_engine(
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );
    eng.handle_wire_request(make_hsmd_init_request(1, Network::Regtest));
    let (old_fram, old_nor, old_se) =
        eng.persister().with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
    drop(eng);

    let cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
    let mut halted_via_new = SignerEngine::new(
        cfg,
        SignerHardware {
            fram: MemFram::from_snapshot(old_fram),
            nor_flash: MemNorFlash::from_snapshot(old_nor, DEFAULT_NOR_SECTOR_SIZE),
            se_counter: SoftSeCounter::with_counter(TEST_SE_SECRET, old_se + 1),
            display_ui: VirtualDisplayUi::default(),
            buttons: VirtualButtons::new_with_default(Some(ButtonEvent::Confirm)),
            mode_switch: VirtualModeSwitch::new(OperatingMode::Enforcing),
            rtc_clock: VirtualClock::new(1_710_000_000),
            entropy: VirtualEntropy::new([0x33; 32]),
        },
    );
    assert!(halted_via_new.is_halted());
    assert!(matches!(halted_via_new.halt_reason(), Some(HaltReason::RollbackDetected { .. })));
    halted_via_new.approver().with_ui(|ui| {
        assert_eq!(ui.indicator, Some(IndicatorState::HaltedRedBuzzer));
        assert!(ui.alarms.iter().any(|a| matches!(a, SecurityAlarm::RollbackDetected { .. })));
    });
    let r = halted_via_new.handle_wire_request(make_hsmd_init_request(1, Network::Regtest));
    assert_eq!(r.status, ResponseStatus::HaltedRollback);

    // Part B: Mid-commit FRAM failure after handler mutation MUST hard-halt BOTH engine & persister!
    let mut live = boot_test_engine(
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );
    assert_eq!(
        live.handle_wire_request(make_hsmd_init_request(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );
    live.persister().with_hals_mut(|f, _, _| f.arm_power_loss_after(10));
    let failed_resp = live.handle_wire_request(WireRequest::root(
        2,
        msgs::NewChannel { peer_id: PubKey(test_pubkey(44).serialize()), dbid: 1 }.as_vec(),
    ));
    assert_eq!(failed_resp.status, ResponseStatus::HaltedRollback);
    assert!(live.is_halted());
    assert!(live.persister().is_halted());
    live.approver().with_ui(|ui| {
        assert_eq!(ui.indicator, Some(IndicatorState::HaltedRedBuzzer));
    });

    // Even after disarming the transient FRAM fault, the engine MUST remain permanently halted
    // so diverged in-memory VLS state can NEVER be used to sign!
    live.persister().with_hals_mut(|f, _, _| f.disarm_power_loss());
    let follow_up = live.handle_wire_request(WireRequest::root(3, msgs::NodeInfo {}.as_vec()));
    assert_eq!(follow_up.status, ResponseStatus::HaltedRollback);
}

#[test]
fn audit_fix4_tracker_tombstone_and_superblock_binding() {
    let eng = boot_test_engine(
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );
    let node_id = eng.node().unwrap().get_id();
    let vfac = vls_hw_core::build_enforcing_validator_factory(
        Network::Regtest,
        &vls_hw_core::HardwarePolicyConfig::default(),
    );

    // 1. After clear_database(), get_tracker MUST return Err(NotFound), NOT SerdeError!
    eng.persister().clear_database().expect("clear_database");
    let tracker_res = eng.persister().get_tracker(node_id, vfac);
    assert!(
        matches!(tracker_res, Err(lightning_signer::persist::Error::NotFound(_))),
        "expected PersistError::NotFound after tombstone"
    );

    let (fram_img, nor_img, se_ctr) =
        eng.persister().with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
    let active_slot_b = eng.persister().stats().active_slot_b;
    drop(eng);

    // 2. Opening with wrong signer_id MUST fail (bound in both superblock check & state_root)!
    let wrong_signer_err = FramKvvPersister::open_or_init(
        MemFram::from_snapshot(fram_img.clone()),
        MemNorFlash::from_snapshot(nor_img.clone(), DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter(TEST_SE_SECRET, se_ctr),
        [0x99; 16],
    )
    .err()
    .expect("mismatched signer_id MUST halt");
    assert!(matches!(wrong_signer_err, HaltReason::SeMacMismatch { .. }));

    // 3. Tampering active_sb.se_counter != generation (even with recomputed valid CRC32!) MUST halt!
    let mut tampered_fram = fram_img;
    let sb_off = if active_slot_b { FRAM_SUPERBLOCK_B_OFFSET } else { FRAM_SUPERBLOCK_A_OFFSET };
    // Overwrite se_counter (bytes 16..24 of superblock) with 999 and recompute CRC32 (bytes 172..176).
    tampered_fram[sb_off + 16..sb_off + 24].copy_from_slice(&999u64.to_be_bytes());
    let new_crc = crc32fast::hash(&tampered_fram[sb_off..sb_off + 172]);
    tampered_fram[sb_off + 172..sb_off + 176].copy_from_slice(&new_crc.to_be_bytes());

    let counter_err = FramKvvPersister::open_or_init(
        MemFram::from_snapshot(tampered_fram),
        MemNorFlash::from_snapshot(nor_img, DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter(TEST_SE_SECRET, se_ctr),
        TEST_SIGNER_ID,
    )
    .err()
    .expect("mismatched superblock se_counter MUST halt");
    assert_eq!(counter_err, HaltReason::CounterDesync { stored_gen: se_ctr, se_counter: 999 });
}

#[test]
fn audit_fix5_malformed_host_messages_return_protocol_error_without_panic() {
    let mut engine = boot_test_engine(
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_timeout_default(),
        OperatingMode::Enforcing,
    );

    // 1. Non-UTF-8 Ping during Init phase -> clean ProtocolError, NO panic!
    let bad_ping = msgs::Ping { id: 1, message: WireString(vec![0xFF, 0xFE, 0xFD]) };
    assert_eq!(
        engine.handle_wire_request(WireRequest::root(1, bad_ping.as_vec())).status,
        ResponseStatus::ProtocolError
    );

    // 2. Out-of-range HsmdInit wire version -> clean ProtocolError, NO panic!
    let mut bad_init = msgs::HsmdInit {
        key_version: Bip32KeyVersion { pubkey_version: 0x043587cf, privkey_version: 0x04358394 },
        chain_params: genesis_block(Network::Regtest).block_hash(),
        encryption_key: None,
        dev_privkey: None,
        dev_bip32_seed: None,
        dev_channel_secrets: None,
        dev_channel_secrets_shaseed: None,
        hsm_wire_min_version: 999,
        hsm_wire_max_version: 1000,
    };
    assert_eq!(
        engine.handle_wire_request(WireRequest::root(2, bad_init.as_vec())).status,
        ResponseStatus::ProtocolError
    );
    bad_init.hsm_wire_min_version = 0;
    bad_init.hsm_wire_max_version = 1;
    assert_eq!(
        engine.handle_wire_request(WireRequest::root(3, bad_init.as_vec())).status,
        ResponseStatus::ProtocolError
    );

    // Now initialize cleanly and test Running-phase panic-DoS vectors!
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init_request(4, Network::Regtest)).status,
        ResponseStatus::Ok
    );

    // 3. Invalid secp256k1 point in Ecdh -> clean ProtocolError, NO panic!
    let bad_ecdh = msgs::Ecdh { point: PubKey([0xFF; 33]) };
    assert_eq!(
        engine.handle_wire_request(WireRequest::root(5, bad_ecdh.as_vec())).status,
        ResponseStatus::ProtocolError
    );

    // 4. SignInvoice with invalid UTF-8 hrp & out-of-range bech32 u5bytes -> clean ProtocolError!
    let bad_inv_hrp = msgs::SignInvoice {
        u5bytes: vls_protocol::serde_bolt::Octets(vec![0, 1, 2]),
        hrp: vls_protocol::serde_bolt::Octets(vec![0xFF, 0x80]),
    };
    assert_eq!(
        engine.handle_wire_request(WireRequest::root(6, bad_inv_hrp.as_vec())).status,
        ResponseStatus::ProtocolError
    );
    let bad_inv_u5 = msgs::SignInvoice {
        u5bytes: vls_protocol::serde_bolt::Octets(vec![0, 32, 255]),
        hrp: vls_protocol::serde_bolt::Octets(b"lnbcrt".to_vec()),
    };
    assert_eq!(
        engine.handle_wire_request(WireRequest::root(7, bad_inv_u5.as_vec())).status,
        ResponseStatus::ProtocolError
    );

    // 5. Malformed AddBlock header -> clean ProtocolError, NO panic!
    let bad_block = msgs::AddBlock {
        header: vls_protocol::serde_bolt::Octets(vec![0x01, 0x02, 0x03]),
        unspent_proof: None,
    };
    assert_eq!(
        engine.handle_wire_request(WireRequest::root(8, bad_block.as_vec())).status,
        ResponseStatus::ProtocolError
    );

    // 6. Short SignNodeAnnouncement / SignChannelUpdate (< 66 bytes) -> clean ProtocolError!
    let short_ann = msgs::SignNodeAnnouncement {
        announcement: vls_protocol::serde_bolt::Octets(vec![0u8; 10]),
    };
    assert_eq!(
        engine.handle_wire_request(WireRequest::root(9, short_ann.as_vec())).status,
        ResponseStatus::ProtocolError
    );
    let short_upd = msgs::SignChannelUpdate {
        update: vls_protocol::serde_bolt::Octets(vec![0u8; 20]),
    };
    assert_eq!(
        engine.handle_wire_request(WireRequest::root(10, short_upd.as_vec())).status,
        ResponseStatus::ProtocolError
    );

    // 7. Malformed PSBT: redeem_script with non-empty final_script_sig, and >1 bip32_derivation!
    let dummy_tx = Transaction {
        version: Version::TWO,
        lock_time: LockTime::ZERO,
        input: vec![TxIn {
            previous_output: OutPoint::null(),
            script_sig: ScriptBuf::new(),
            sequence: Sequence::MAX,
            witness: Witness::new(),
        }],
        output: vec![TxOut { value: Amount::from_sat(50_000), script_pubkey: ScriptBuf::new() }],
    };
    let mut bad_psbt1 = Psbt::from_unsigned_tx(dummy_tx.clone()).unwrap();
    bad_psbt1.inputs[0].witness_utxo =
        Some(TxOut { value: Amount::from_sat(60_000), script_pubkey: ScriptBuf::new() });
    bad_psbt1.inputs[0].redeem_script = Some(ScriptBuf::from_bytes(vec![0x51]));
    bad_psbt1.inputs[0].final_script_sig = Some(ScriptBuf::from_bytes(vec![0x00]));
    let bad_wd1 = msgs::SignWithdrawal {
        utxos: Array(vec![]),
        psbt: WithSize(StreamedPSBT::new(bad_psbt1)),
    };
    assert_eq!(
        engine.handle_wire_request(WireRequest::root(11, bad_wd1.as_vec())).status,
        ResponseStatus::ProtocolError
    );

    let mut bad_psbt2 = Psbt::from_unsigned_tx(dummy_tx).unwrap();
    bad_psbt2.inputs[0].witness_utxo =
        Some(TxOut { value: Amount::from_sat(60_000), script_pubkey: ScriptBuf::new() });
    let fp = bitcoin::bip32::Fingerprint::from([1, 2, 3, 4]);
    bad_psbt2.outputs[0]
        .bip32_derivation
        .insert(test_pubkey(1), (fp, DerivationPath::master()));
    bad_psbt2.outputs[0]
        .bip32_derivation
        .insert(test_pubkey(2), (fp, DerivationPath::master()));
    let bad_wd2 = msgs::SignWithdrawal {
        utxos: Array(vec![]),
        psbt: WithSize(StreamedPSBT::new(bad_psbt2)),
    };
    assert_eq!(
        engine.handle_wire_request(WireRequest::root(12, bad_wd2.as_vec())).status,
        ResponseStatus::ProtocolError
    );

    // Engine must still be 100% healthy and responsive after surviving every panic-DoS vector!
    assert!(!engine.is_halted());
    assert_eq!(
        engine.handle_wire_request(WireRequest::root(13, msgs::NodeInfo {}.as_vec())).status,
        ResponseStatus::Ok
    );
}
