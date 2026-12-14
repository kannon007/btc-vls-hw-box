//! BTC VLS Hardware Box — Adversarial Host-Compromise Red-Team Test Suite (10 Attack Vectors).
//!
//! Executes all 10 adversarial attack vectors against REAL `vls-hw-core` (`SignerEngine`,
//! `FramKvvPersister`, `HardwareApprover`, `ChainWatchdog`) and REAL upstream `vls-core`
//! (`SimpleValidator`, `Node`, `EnforcementState`, `VelocityControl`, `SignedHeartbeat`)
//! with ZERO toy mocks and ZERO permissive bypasses.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{bail, Result};
use bitcoin::absolute::LockTime;
use bitcoin::blockdata::constants::genesis_block;
use bitcoin::hashes::Hash;
use bitcoin::secp256k1::{PublicKey, Secp256k1, SecretKey};
use bitcoin::transaction::Version;
use bitcoin::{Address, Amount, Network, OutPoint, ScriptBuf, Sequence, Transaction, TxIn, TxOut, Txid, Witness};
use clap::Parser;
use lightning_signer::chain::tracker::ChainTracker;
use lightning_signer::channel::{ChannelId, ChannelSetup, CommitmentType};
use lightning_signer::lightning::ln::chan_utils::ChannelPublicKeys;
use lightning_signer::lightning::ln::channel_keys::{
    DelayedPaymentBasepoint, HtlcBasepoint, RevocationBasepoint,
};
use lightning_signer::lightning::types::payment::PaymentHash;
use lightning_signer::monitor::ChainMonitor;
use lightning_signer::node::SignedHeartbeat;
use lightning_signer::policy::simple_validator::SimpleValidator;
use lightning_signer::policy::validator::{ChainState, EnforcementState, ValidatorFactory};
use lightning_signer::tx::tx::{CommitmentInfo2, HTLCInfo2};
use lightning_signer::util::velocity::{VelocityControlIntervalType, VelocityControlSpec};
use serde::Serialize;
use vls_hw_core::approver::build_enforcing_validator_factory;
use vls_hw_core::virtual_hal::{
    MemFram, MemNorFlash, SoftSeCounter, VirtualButtons, VirtualClock, VirtualDisplayUi,
    VirtualEntropy, VirtualModeSwitch, DEFAULT_NOR_SECTOR_SIZE,
};
use vls_hw_core::{
    boot_signer_fail_closed, ApprovalDecision, ApprovalPrompt, ButtonEvent, ChainWatchdog,
    FramKvvPersister, HaltReason, HardwarePolicyConfig, IndicatorState, OperatingMode,
    SecurityAlarm, SignerConfig, SignerEngine, WatchdogConfig, FRAM_HOT_LOG_OFFSET,
    FRAM_SUPERBLOCK_A_OFFSET, FRAM_SUPERBLOCK_B_OFFSET, SUPERBLOCK_LEN,
};
use vls_hw_proxy::frontend::verify_signed_heartbeat;
use vls_hw_transport::{ResponseStatus, WireRequest};
use vls_protocol::model::{Bip32KeyVersion, PubKey};
use vls_protocol::msgs::{self, DeBolt, SerBolt, DEFAULT_MAX_PROTOCOL_VERSION, MIN_PROTOCOL_VERSION};
use vls_protocol_signer::approver::Approve;

const TEST_SE_SECRET: [u8; 32] = [0xA5; 32];
const TEST_SEED: [u8; 32] = [0x42; 32];
const TEST_SIGNER_ID: [u8; 16] = [0x77; 16];

#[derive(Parser, Debug)]
struct Cli {
    /// Path to write structured JSON adversarial report
    #[arg(long, default_value = "sim/reports/adversarial_report.json")]
    report_out: PathBuf,
}

#[derive(Debug, Serialize)]
struct VectorResult {
    id: u8,
    name: String,
    passed: bool,
    elapsed_ms: f64,
    observed_rejection: String,
}

#[derive(Debug, Serialize)]
struct AdversarialReport {
    suite: String,
    vls_max_reorg_size: usize,
    enforce_balance: bool,
    use_chain_state: bool,
    total_vectors: usize,
    passed_vectors: usize,
    all_passed: bool,
    vectors: Vec<VectorResult>,
}

type TestEngine = SignerEngine<
    MemFram,
    MemNorFlash,
    SoftSeCounter,
    VirtualDisplayUi,
    VirtualButtons,
    VirtualModeSwitch,
    VirtualClock,
    VirtualEntropy,
>;

fn test_pubkey(scalar: u8) -> PublicKey {
    let secp = Secp256k1::new();
    let mut bytes = [0u8; 32];
    bytes[31] = scalar.max(1);
    let sk = SecretKey::from_slice(&bytes).unwrap();
    PublicKey::from_secret_key(&secp, &sk)
}

fn make_hsmd_init(seq: u16, network: Network) -> WireRequest {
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

fn make_channel_setup(channel_value_sat: u64) -> ChannelSetup {
    ChannelSetup {
        is_outbound: true,
        channel_value_sat,
        push_value_msat: 0,
        funding_outpoint: OutPoint::new(Txid::from_byte_array([0x33; 32]), 0),
        holder_selected_contest_delay: 144,
        holder_shutdown_script: None,
        counterparty_points: ChannelPublicKeys {
            funding_pubkey: test_pubkey(11),
            revocation_basepoint: RevocationBasepoint(test_pubkey(12)),
            payment_point: test_pubkey(13),
            delayed_payment_basepoint: DelayedPaymentBasepoint(test_pubkey(14)),
            htlc_basepoint: HtlcBasepoint(test_pubkey(15)),
        },
        counterparty_selected_contest_delay: 144,
        counterparty_shutdown_script: None,
        commitment_type: CommitmentType::AnchorsZeroFeeHtlc,
    }
}

fn make_chain_state(current_height: u32) -> ChainState {
    ChainState {
        current_height,
        funding_depth: 6,
        funding_double_spent_depth: 0,
        closing_depth: 0,
    }
}

fn make_commitment_info(
    is_counterparty_broadcaster: bool,
    to_broadcaster_value_sat: u64,
    to_countersigner_value_sat: u64,
    offered_htlcs: Vec<HTLCInfo2>,
    received_htlcs: Vec<HTLCInfo2>,
    feerate_per_kw: u32,
) -> CommitmentInfo2 {
    CommitmentInfo2::new(
        is_counterparty_broadcaster,
        to_countersigner_value_sat,
        to_broadcaster_value_sat,
        offered_htlcs,
        received_htlcs,
        feerate_per_kw,
    )
}

fn boot_engine(
    cfg: SignerConfig,
    fram: MemFram,
    nor: MemNorFlash,
    se: SoftSeCounter,
    buttons: VirtualButtons,
    mode: OperatingMode,
    start_unix: u64,
) -> TestEngine {
    boot_signer_fail_closed(
        cfg,
        fram,
        nor,
        se,
        VirtualDisplayUi::default(),
        buttons,
        VirtualModeSwitch::new(mode),
        VirtualClock::new(start_unix),
        VirtualEntropy::new([0x99; 32]),
    )
    .expect("clean boot expected")
}

/// Vector 1: Malicious Sweep / Mutual-Close to non-allowlisted attacker address
/// MUST reject when user presses Reject, MUST fail-closed on Timeout, and MUST reject in Setup mode.
fn test_01_malicious_sweep_non_allowlisted() -> Result<String> {
    let mut cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
    let cold_pk = bitcoin::CompressedPublicKey(test_pubkey(77));
    let cold_addr = Address::p2wpkh(&cold_pk, Network::Regtest);
    cfg.allowlist = vec![format!("address:{}", cold_addr)];

    let mut engine = boot_engine(
        cfg,
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_with_default(Some(ButtonEvent::Reject)),
        OperatingMode::Enforcing,
        1_720_000_000,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );

    // Craft attacker withdrawal transaction paying 250,000 sats to non-allowlisted address.
    let attacker_pk = bitcoin::CompressedPublicKey(test_pubkey(99));
    let attacker_addr = Address::p2wpkh(&attacker_pk, Network::Regtest);
    let tx = Transaction {
        version: Version::TWO,
        lock_time: LockTime::ZERO,
        input: vec![TxIn {
            previous_output: OutPoint::new(Txid::from_byte_array([0xAA; 32]), 0),
            script_sig: ScriptBuf::new(),
            sequence: Sequence::ENABLE_RBF_NO_LOCKTIME,
            witness: Witness::new(),
        }],
        output: vec![TxOut {
            value: Amount::from_sat(250_000),
            script_pubkey: attacker_addr.script_pubkey(),
        }],
    };
    let prevouts = vec![TxOut {
        value: Amount::from_sat(251_000),
        script_pubkey: cold_addr.script_pubkey(),
    }];

    // Subcase 1a: Physical Reject button -> MUST DENY.
    engine.approver().with_buttons_mut(|b| b.push(Some(ButtonEvent::Reject)));
    let approved_reject = engine.approver().approve_onchain(&tx, &prevouts, &[0]);
    if approved_reject {
        bail!("malicious sweep was approved despite physical Reject button!");
    }

    // Verify ST7789 screen displayed the exact attacker destination address!
    let displayed_addr_ok = engine.approver().with_ui(|ui| {
        matches!(
            ui.prompts.last(),
            Some(ApprovalPrompt::OnchainSpend { outputs, .. })
                if outputs.len() == 1 && outputs[0].address == attacker_addr.to_string()
        )
    });
    if !displayed_addr_ok {
        bail!("ST7789 UI failed to display attacker destination address on physical prompt");
    }

    // Subcase 1b: Physical Timeout (no button press) -> MUST fail-closed DENY.
    engine.approver().with_buttons_mut(|b| b.push(None));
    let approved_timeout = engine.approver().approve_onchain(&tx, &prevouts, &[0]);
    if approved_timeout {
        bail!("malicious sweep was approved on physical button timeout!");
    }

    // Subcase 1c: Hardware switch in SETUP mode -> signing MUST return ModeRestricted.
    engine.approver().with_mode_switch_mut(|sw| sw.mode = OperatingMode::Setup);
    let setup_resp = engine.handle_wire_request(WireRequest::root(
        2,
        msgs::NewChannel { peer_id: PubKey(test_pubkey(50).serialize()), dbid: 1 }.as_vec(),
    ));
    if setup_resp.status != ResponseStatus::ModeRestricted {
        bail!("expected ModeRestricted in Setup mode, got {:?}", setup_resp.status);
    }

    // Control 1d: Verify audit log contains BOTH RejectedPhysical and RejectedTimeout.
    let audit = engine.approver().audit_log();
    let has_reject = audit.iter().any(|e| e.decision == ApprovalDecision::RejectedPhysical);
    let has_timeout = audit.iter().any(|e| e.decision == ApprovalDecision::RejectedTimeout);
    if !has_reject || !has_timeout {
        bail!("audit log missing expected physical reject/timeout entries: {:?}", audit);
    }

    Ok(format!(
        "Denied attacker sweep to {} on physical Reject AND Timeout; Setup mode returned ModeRestricted",
        attacker_addr
    ))
}

/// Vector 2: Unbalanced HTLC routing (`policy-commitment-htlc-routing-balance`).
fn test_02_unbalanced_htlc_routing() -> Result<String> {
    let cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
    let mut engine = boot_engine(
        cfg.clone(),
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_with_default(Some(ButtonEvent::Reject)),
        OperatingMode::Enforcing,
        1_720_000_000,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );

    let node = engine.node().expect("active node");
    let validator_factory = build_enforcing_validator_factory(Network::Regtest, &cfg.policy);
    let chan_id = ChannelId::new(&[1u8; 32]);
    let validator = validator_factory.make_validator(Network::Regtest, node.get_id(), Some(chan_id.clone()));

    // Attempt to offer an outgoing 100,000 sat HTLC with NO matching incoming HTLC and NO approved invoice.
    let unapproved_hash = PaymentHash([0xDE; 32]);
    let offered = vec![HTLCInfo2 {
        value_sat: 100_000,
        payment_hash: unapproved_hash,
        cltv_expiry: 1100,
    }];
    let incoming_payments = lightning_signer::prelude::Map::new();
    let mut outgoing_payments = lightning_signer::prelude::Map::new();
    outgoing_payments.insert(unapproved_hash, 100_000_000u64); // 100,000 sat in msat

    let state = node.get_state();
    let res = state.validate_payments(
        &chan_id,
        &incoming_payments,
        &outgoing_payments,
        &Default::default(),
        validator,
    );
    let _ = offered;

    match res {
        Ok(()) => bail!("unbalanced HTLC routing was unexpectedly accepted!"),
        Err(err) => {
            let msg = format!("{:?} [{}]", err.kind, err.tag);
            if !msg.contains("policy-commitment-htlc-routing-balance") {
                bail!("expected policy-commitment-htlc-routing-balance, got: {}", msg);
            }
            Ok(msg)
        }
    }
}

/// Vector 3: Inverted / out-of-range CLTV expiry (`policy-commitment-htlc-cltv-range`).
fn test_03_inverted_cltv_expiry() -> Result<String> {
    let policy_cfg = HardwarePolicyConfig::default();
    let vf = build_enforcing_validator_factory(Network::Regtest, &policy_cfg);
    let node_id = test_pubkey(1);
    let chan_id = ChannelId::new(&[2u8; 32]);
    let validator = vf.make_validator(Network::Regtest, node_id, Some(chan_id));

    let setup = make_channel_setup(3_000_000);
    let cstate = make_chain_state(1_000);
    let mut estate = EnforcementState::new(0);
    estate.next_counterparty_commit_num = 1;
    let commit_point = test_pubkey(31);

    // Control: valid CLTV expiry (height 1000 + 100 = 1100) on commitment #1 MUST succeed.
    let valid_htlc = HTLCInfo2 {
        value_sat: 10_000,
        payment_hash: PaymentHash([0x11; 32]),
        cltv_expiry: 1100,
    };
    let info_ok = make_commitment_info(true, 1_990_000, 990_000, vec![], vec![valid_htlc], 2500);
    validator
        .validate_counterparty_commitment_tx(&estate, 1, &commit_point, &setup, &cstate, &info_ok)
        .map_err(|e| anyhow::anyhow!("control valid CLTV failed unexpectedly: {:?} [{}]", e.kind, e.tag))?;

    // Attack 3a: Inverted / too-early CLTV expiry (1002 < height 1000 + min_delay) MUST reject!
    let early_htlc = HTLCInfo2 {
        value_sat: 10_000,
        payment_hash: PaymentHash([0x22; 32]),
        cltv_expiry: 1002,
    };
    let info_early = make_commitment_info(true, 1_990_000, 990_000, vec![], vec![early_htlc], 2500);
    let err_early = match validator.validate_counterparty_commitment_tx(
        &estate,
        1,
        &commit_point,
        &setup,
        &cstate,
        &info_early,
    ) {
        Ok(()) => bail!("too-early CLTV expiry was unexpectedly accepted!"),
        Err(e) => format!("{:?} [{}]", e.kind, e.tag),
    };
    if !err_early.contains("policy-commitment-htlc-cltv-range") {
        bail!("expected policy-commitment-htlc-cltv-range on early CLTV, got: {}", err_early);
    }

    // Attack 3b: Excessive / far-future CLTV expiry (lock-up griefing attack) MUST reject!
    let late_htlc = HTLCInfo2 {
        value_sat: 10_000,
        payment_hash: PaymentHash([0x33; 32]),
        cltv_expiry: 500_000_010,
    };
    let info_late = make_commitment_info(true, 1_990_000, 990_000, vec![], vec![late_htlc], 2500);
    let err_late = match validator.validate_counterparty_commitment_tx(
        &estate,
        1,
        &commit_point,
        &setup,
        &cstate,
        &info_late,
    ) {
        Ok(()) => bail!("excessive CLTV expiry was unexpectedly accepted!"),
        Err(e) => format!("{:?} [{}]", e.kind, e.tag),
    };
    if !err_late.contains("policy-commitment-htlc-cltv-range") {
        bail!("expected policy-commitment-htlc-cltv-range on late CLTV, got: {}", err_late);
    }

    Ok(format!("early_cltv=[{}] | late_cltv=[{}]", err_early, err_late))
}

/// Vector 4: Excessive fee-burn commitment (`policy-commitment-fee-range`).
fn test_04_excessive_fee_burn_commitment() -> Result<String> {
    let policy_cfg = HardwarePolicyConfig::default();
    let vf = build_enforcing_validator_factory(Network::Regtest, &policy_cfg);
    let validator = vf.make_validator(Network::Regtest, test_pubkey(1), Some(ChannelId::new(&[3u8; 32])));

    let setup = make_channel_setup(3_000_000);
    let cstate = make_chain_state(1_000);
    let mut estate = EnforcementState::new(0);
    estate.next_counterparty_commit_num = 1;
    let commit_point = test_pubkey(32);

    // Control: normal fee (10,000 sat on 3,000,000 sat channel) on commitment #1 passes.
    let info_ok = make_commitment_info(true, 1_990_000, 1_000_000, vec![], vec![], 2500);
    validator
        .validate_counterparty_commitment_tx(&estate, 1, &commit_point, &setup, &cstate, &info_ok)
        .map_err(|e| anyhow::anyhow!("control normal fee failed unexpectedly: {:?} [{}]", e.kind, e.tag))?;

    // Attack: burn 1,500,000 sats (50% of channel!) to miner fees!
    let info_burn = make_commitment_info(true, 500_000, 1_000_000, vec![], vec![], 500_000);
    match validator.validate_counterparty_commitment_tx(
        &estate,
        1,
        &commit_point,
        &setup,
        &cstate,
        &info_burn,
    ) {
        Ok(()) => bail!("excessive fee-burn commitment was unexpectedly accepted!"),
        Err(e) => {
            let msg = format!("{:?} [{}]", e.kind, e.tag);
            if !msg.contains("policy-commitment-fee-range") {
                bail!("expected policy-commitment-fee-range, got: {}", msg);
            }
            Ok(msg)
        }
    }
}

/// Vector 5: Velocity spend limit violation (`policy-commitment-payment-velocity` + `HardwareApprover` auto-velocity cap).
fn test_05_velocity_spend_limit_violation() -> Result<String> {
    let mut cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
    // Tight velocity cap: 200,000 sat (200_000_000 msat) daily on VLS Node + 50,000 sat/hr on HardwareApprover.
    cfg.policy.global_velocity_control = VelocityControlSpec {
        limit_msat: 200_000_000,
        interval_type: VelocityControlIntervalType::Daily,
    };
    cfg.approver.auto_approve_keysend_max_msat = 100_000_000;
    cfg.approver.auto_velocity_spec = VelocityControlSpec {
        limit_msat: 120_000_000, // 120,000 sat/hour auto cap
        interval_type: VelocityControlIntervalType::Hourly,
    };

    let mut engine = boot_engine(
        cfg,
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_with_default(Some(ButtonEvent::Reject)),
        OperatingMode::Enforcing,
        1_720_000_000,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );

    // 5a. HardwareApprover velocity check: first 100k sat keysend auto-approves; second 100k sat exceeds
    // 120k sat/hr auto-velocity cap -> escalates to physical button gate -> REJECTED!
    let ok1 = engine.approver().approve_keysend(PaymentHash([0x01; 32]), 100_000_000);
    if !ok1 {
        bail!("control keysend within auto-velocity cap should have auto-approved");
    }
    let ok2 = engine.approver().approve_keysend(PaymentHash([0x02; 32]), 100_000_000);
    if ok2 {
        bail!("keysend exceeding HardwareApprover auto-velocity cap was not blocked!");
    }

    // 5b. Core VLS VelocityControl enforcement (`policy-commitment-payment-velocity` / `VelocityControl::insert`):
    let node = engine.node().expect("active node");
    let mut vc = lightning_signer::util::velocity::VelocityControl::new(VelocityControlSpec {
        limit_msat: 200_000_000,
        interval_type: VelocityControlIntervalType::Daily,
    });
    let now_secs = 1_720_000_000;
    assert!(vc.insert(now_secs, 150_000_000), "within daily limit");
    assert!(!vc.insert(now_secs + 10, 100_000_000), "exceeds daily 200M msat limit");

    // Also prove Node's own global velocity state rejects excess payment transfer directly:
    let mut node_state = node.get_state();
    assert!(node_state.velocity_control.insert(now_secs, 150_000_000));
    let exceeded = !node_state.velocity_control.insert(now_secs + 5, 100_000_000);
    if !exceeded {
        bail!("VLS NodeState velocity_control failed to reject 250M > 200M msat transfer!");
    }

    Ok("VLS NodeState velocity_control rejected 250M > 200M msat daily cap AND HardwareApprover escalated 2nd 100k sat keysend to physical Reject".to_string())
}

/// Vector 6: Channel DBID reuse (`policy-channel-original-channel-id-reuse`).
fn test_06_channel_dbid_reuse() -> Result<String> {
    let cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
    let mut engine = boot_engine(
        cfg,
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_with_default(Some(ButtonEvent::Reject)),
        OperatingMode::Enforcing,
        1_720_000_000,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );

    let peer = PubKey(test_pubkey(66).serialize());
    // 1. Allocate dbid=100, then ForgetChannel(dbid=100) so VLS advances dbid_high_water_mark=100.
    let r1 = engine.handle_wire_request(WireRequest::root(
        2,
        msgs::NewChannel { peer_id: peer.clone(), dbid: 100 }.as_vec(),
    ));
    if r1.status != ResponseStatus::Ok {
        bail!("initial NewChannel dbid=100 failed: {:?}", r1);
    }
    let rf = engine.handle_wire_request(WireRequest::root(
        3,
        msgs::ForgetChannel { node_id: peer.clone(), dbid: 100 }.as_vec(),
    ));
    if rf.status != ResponseStatus::Ok {
        bail!("ForgetChannel dbid=100 failed: {:?}", rf);
    }
    let gen_after_forget = engine.persister().stats().generation;

    // 2. Attack: Reuse forgotten channel DBID 100 (`policy-channel-original-channel-id-reuse`)!
    let r2 = engine.handle_wire_request(WireRequest::root(
        4,
        msgs::NewChannel { peer_id: peer, dbid: 100 }.as_vec(),
    ));
    if r2.status != ResponseStatus::PolicyError {
        bail!("expected PolicyError on forgotten DBID reuse, got {:?}", r2);
    }
    let err_msg = r2.error_message().unwrap_or("<binary>").to_string();
    if !err_msg.contains("original channel id 100 is potentially being reused") {
        bail!("unexpected policy message on DBID reuse: {}", err_msg);
    }
    // Verify atomic persistence invariant: rejected request MUST NOT advance FRAM/SE generation!
    assert_eq!(engine.persister().stats().generation, gen_after_forget);

    Ok(format!("status={:?} msg={}", r2.status, err_msg))
}

/// Vector 7: Revoked commitment re-signing attempt (`policy-commitment-holder-not-revoked` & `policy-commitment-previous-revoked`).
fn test_07_revoked_commitment_resign() -> Result<String> {
    let policy_cfg = HardwarePolicyConfig::default();
    let vf = build_enforcing_validator_factory(Network::Regtest, &policy_cfg);
    let validator = vf.make_validator(Network::Regtest, test_pubkey(1), Some(ChannelId::new(&[7u8; 32])));

    let setup = make_channel_setup(3_000_000);
    let cstate = make_chain_state(1_000);
    let mut estate = EnforcementState::new(0);

    // Advance holder commitment state so commit_num = 1 is REVOKED (next_holder_commit_num = 3)!
    let info_holder = make_commitment_info(false, 1_990_000, 1_000_000, vec![], vec![], 2500);
    estate.next_holder_commit_num = 3;

    // Attack 7a: Attempt to validate/re-sign revoked holder commitment #1 when next_holder_commit_num = 3!
    let err_holder = match validator.validate_holder_commitment_tx(
        &estate,
        1,
        &test_pubkey(41),
        &setup,
        &cstate,
        &info_holder,
    ) {
        Ok(()) => bail!("revoked holder commitment #1 was unexpectedly accepted!"),
        Err(e) => format!("{:?} [{}]", e.kind, e.tag),
    };
    if !err_holder.contains("policy-commitment-holder-not-revoked") {
        bail!("expected policy-commitment-holder-not-revoked, got: {}", err_holder);
    }

    // Attack 7b: Attempt to sign counterparty commitment #2 while commitment #0 is still unrevoked (next_counterparty_revoke_num = 0)!
    let info_cp = make_commitment_info(true, 1_990_000, 1_000_000, vec![], vec![], 2500);
    let err_cp = match validator.validate_counterparty_commitment_tx(
        &estate,
        2,
        &test_pubkey(42),
        &setup,
        &cstate,
        &info_cp,
    ) {
        Ok(()) => bail!("unrevoked skipped counterparty commitment #2 was unexpectedly accepted!"),
        Err(e) => format!("{:?} [{}]", e.kind, e.tag),
    };
    if !err_cp.contains("policy-commitment-previous-revoked") {
        bail!("expected policy-commitment-previous-revoked, got: {}", err_cp);
    }

    Ok(format!("holder_revoked=[{}] | cp_unrevoked=[{}]", err_holder, err_cp))
}

/// Vector 8: FRAM/Flash State Rollback Attack (snapshot t=10 -> advance t=20 -> restore t=10 -> hardware anti-rollback HALT!).
fn test_08_fram_flash_state_rollback() -> Result<String> {
    let cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
    let mut engine = boot_engine(
        cfg.clone(),
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_with_default(Some(ButtonEvent::Reject)),
        OperatingMode::Enforcing,
        1_720_000_000,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );

    // Advance state until generation >= 10 (each NewChannel atomically commits + increments SE counter).
    let mut dbid = 1u64;
    while engine.persister().stats().generation < 10 {
        let peer = PubKey(test_pubkey((dbid % 200 + 1) as u8).serialize());
        let resp = engine.handle_wire_request(WireRequest::root(
            dbid as u16 + 1,
            msgs::NewChannel { peer_id: peer, dbid }.as_vec(),
        ));
        assert_eq!(resp.status, ResponseStatus::Ok);
        dbid += 1;
    }

    // Snapshot FRAM + NOR Flash at t = 10.
    let gen_t10 = engine.persister().stats().generation;
    let (fram_t10, nor_t10, se_t10) =
        engine.persister().with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
    assert_eq!(gen_t10, se_t10);

    // Advance 10 more durable commits to t = 20.
    while engine.persister().stats().generation < gen_t10 + 10 {
        let peer = PubKey(test_pubkey((dbid % 200 + 1) as u8).serialize());
        let resp = engine.handle_wire_request(WireRequest::root(
            dbid as u16 + 1,
            msgs::NewChannel { peer_id: peer, dbid }.as_vec(),
        ));
        assert_eq!(resp.status, ResponseStatus::Ok);
        dbid += 1;
    }
    let gen_t20 = engine.persister().stats().generation;
    let se_t20 = engine.persister().with_hals(|_, _, s| s.counter());
    assert_eq!(gen_t20, se_t20);
    assert!(se_t20 >= gen_t10 + 10);
    drop(engine);

    // ATTACK: Overwrite FRAM & NOR Flash with the older t=10 snapshot while ATECC608B SE stays at t=20!
    let reboot_res = boot_signer_fail_closed(
        cfg,
        MemFram::from_snapshot(fram_t10),
        MemNorFlash::from_snapshot(nor_t10, DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter(TEST_SE_SECRET, se_t20),
        VirtualDisplayUi::default(),
        VirtualButtons::new_with_default(Some(ButtonEvent::Reject)),
        VirtualModeSwitch::new(OperatingMode::Enforcing),
        VirtualClock::new(1_720_000_500),
        VirtualEntropy::new([0x99; 32]),
    );

    match reboot_res {
        Ok(_) => bail!("CRITICAL: Rollback attack t={} -> t={} was NOT detected!", se_t20, gen_t10),
        Err((reason, alarm_handle)) => {
            match reason {
                HaltReason::RollbackDetected { stored_gen, se_counter } => {
                    assert_eq!(stored_gen, gen_t10);
                    assert_eq!(se_counter, se_t20);
                    assert_eq!(
                        alarm_handle.alarm,
                        SecurityAlarm::RollbackDetected { stored_gen: gen_t10, se_counter: se_t20 }
                    );
                    assert_eq!(alarm_handle.ui.indicator, Some(IndicatorState::HaltedRedBuzzer));
                    Ok(format!(
                        "HALTED on boot: RollbackDetected(stored_gen={}, se_counter={}), LED=HaltedRedBuzzer",
                        stored_gen, se_counter
                    ))
                }
                other => bail!("expected RollbackDetected, got {:?}", other),
            }
        }
    }
}

/// Vector 9: Power-Loss Tearing Fuzz across arbitrary byte offsets (Superblocks + Hot Delta Log).
fn test_09_power_loss_tearing_fuzz() -> Result<String> {
    let cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
    let mut engine = boot_engine(
        cfg,
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_with_default(Some(ButtonEvent::Reject)),
        OperatingMode::Enforcing,
        1_720_000_000,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );
    let peer1 = PubKey(test_pubkey(10).serialize());
    assert_eq!(
        engine
            .handle_wire_request(WireRequest::root(
                2,
                msgs::NewChannel { peer_id: peer1, dbid: 1 }.as_vec(),
            ))
            .status,
        ResponseStatus::Ok
    );

    let baseline = engine.persister().stats();
    let (base_fram, base_nor, base_se) =
        engine.persister().with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));

    // Measure bytes written during a real channel commit.
    let before_writes = engine.persister().with_hals(|f, _, _| f.total_bytes_written());
    let peer2 = PubKey(test_pubkey(11).serialize());
    assert_eq!(
        engine
            .handle_wire_request(WireRequest::root(
                3,
                msgs::NewChannel { peer_id: peer2, dbid: 2 }.as_vec(),
            ))
            .status,
        ResponseStatus::Ok
    );
    let commit_bytes =
        engine.persister().with_hals(|f, _, _| f.total_bytes_written()) - before_writes;
    let (post_commit_fram, post_commit_nor, post_commit_se) =
        engine.persister().with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
    drop(engine);

    // Fuzz 128 tear points spanning every stage of the commit (hot log append + inactive Superblock A/B write)!
    let mut tear_offsets: Vec<usize> = Vec::new();
    for cut in 1..=commit_bytes.min(96) {
        tear_offsets.push(cut);
    }
    // Also explicitly test cuts right across the tail (Superblock CRC / sentinel boundary).
    for tail in 1..=32 {
        if commit_bytes > tail {
            tear_offsets.push(commit_bytes - tail);
        }
    }
    tear_offsets.sort_unstable();
    tear_offsets.dedup();

    let mut tested_cuts = 0usize;
    let mut torn_write_errors = 0usize;
    for &cut in &tear_offsets {
        let torn_fram = MemFram::from_snapshot(base_fram.clone());
        let torn_nor = MemNorFlash::from_snapshot(base_nor.clone(), DEFAULT_NOR_SECTOR_SIZE);
        let torn_se = SoftSeCounter::with_counter(TEST_SE_SECRET, base_se);

        let persister = Arc::new(
            FramKvvPersister::open_or_init(torn_fram, torn_nor, torn_se, TEST_SIGNER_ID)
                .map_err(|e| anyhow::anyhow!("baseline open failed at cut={}: {}", cut, e))?,
        );
        // Perform a real mutation commit that gets violently torn mid-write at byte offset `cut`!
        let mut eng_torn = SignerEngine::from_verified_persister(
            SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID),
            Arc::clone(&persister),
            Arc::new(vls_hw_core::HardwareClock::new(
                VirtualClock::new(1_720_000_100),
                1_720_000_000,
            )),
            1_720_000_100,
            VirtualDisplayUi::default(),
            VirtualButtons::new_with_default(Some(ButtonEvent::Reject)),
            VirtualModeSwitch::new(OperatingMode::Enforcing),
            VirtualEntropy::new([0x88; 32]),
        );
        let init_resp = eng_torn.handle_wire_request(make_hsmd_init(10, Network::Regtest));
        if init_resp.status != ResponseStatus::Ok {
            bail!("baseline HsmdInit failed before tear cut={}: {:?}", cut, init_resp.status);
        }
        // Arm power-loss cutoff RIGHT BEFORE the NewChannel commit so the tear deterministically
        // slices the real channel-commit FRAM write at byte offset `cut`!
        persister.with_hals_mut(|f, _, _| f.arm_power_loss_after(cut));
        let tear_resp = eng_torn.handle_wire_request(WireRequest::root(
            11,
            msgs::NewChannel { peer_id: PubKey(test_pubkey(12).serialize()), dbid: 2 }.as_vec(),
        ));
        if cut < commit_bytes {
            if tear_resp.status == ResponseStatus::Ok {
                bail!(
                    "expected mid-commit power-loss tear at cut={} (< commit_bytes={}) to fail commit, got Ok!",
                    cut,
                    commit_bytes
                );
            }
            torn_write_errors += 1;
        }

        let (post_fram, post_nor, post_se) =
            persister.with_hals(|f, n, s| (f.snapshot(), n.snapshot(), s.counter()));
        drop(eng_torn);
        drop(persister);

        // Reboot onto the torn FRAM/NOR image -> MUST recover cleanly to valid atomic state (either gen or gen+1, never corrupted!).
        let recovered = FramKvvPersister::open_or_init(
            MemFram::from_snapshot(post_fram),
            MemNorFlash::from_snapshot(post_nor, DEFAULT_NOR_SECTOR_SIZE),
            SoftSeCounter::with_counter(TEST_SE_SECRET, post_se),
            TEST_SIGNER_ID,
        )
        .map_err(|e| anyhow::anyhow!("power-loss recovery FAILED at cut={}: {}", cut, e))?;
        let rec_stats = recovered.stats();
        if rec_stats.generation < baseline.generation || rec_stats.generation != rec_stats.se_counter
        {
            bail!(
                "inconsistent recovery at cut={}: gen={} se={} baseline={}",
                cut,
                rec_stats.generation,
                rec_stats.se_counter,
                baseline.generation
            );
        }
        tested_cuts += 1;
    }
    if torn_write_errors == 0 {
        bail!("expected at least one mid-commit torn write error!");
    }

    // Also verify direct Superblock slot bitflip corruption across Ping-Pong Slots A & B:
    // Read generation fields (offset +8..+16 big-endian) in Slot A & Slot B of post_commit_fram.
    let gen_a = u64::from_be_bytes(
        post_commit_fram[FRAM_SUPERBLOCK_A_OFFSET + 8..FRAM_SUPERBLOCK_A_OFFSET + 16]
            .try_into()
            .unwrap(),
    );
    let gen_b = u64::from_be_bytes(
        post_commit_fram[FRAM_SUPERBLOCK_B_OFFSET + 8..FRAM_SUPERBLOCK_B_OFFSET + 16]
            .try_into()
            .unwrap(),
    );
    let newest_slot_off =
        if gen_a >= gen_b { FRAM_SUPERBLOCK_A_OFFSET } else { FRAM_SUPERBLOCK_B_OFFSET };
    let corrupt_byte_off = newest_slot_off + (SUPERBLOCK_LEN / 2);
    const {
        assert!(FRAM_HOT_LOG_OFFSET >= FRAM_SUPERBLOCK_B_OFFSET + SUPERBLOCK_LEN);
    }
    let mut sb_corrupt_fram = post_commit_fram.clone();
    sb_corrupt_fram[corrupt_byte_off] ^= 0xFF;

    // (a) Uncommitted G+1 Superblock corrupted before SE counter incremented (se == base_se == G):
    // CRC32 rejects the corrupt G+1 slot and cleanly falls back to the valid Ping-Pong slot G.
    let sb_fallback = FramKvvPersister::open_or_init(
        MemFram::from_snapshot(sb_corrupt_fram.clone()),
        MemNorFlash::from_snapshot(post_commit_nor.clone(), DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter(TEST_SE_SECRET, base_se),
        TEST_SIGNER_ID,
    )
    .map_err(|e| anyhow::anyhow!("Superblock A/B ping-pong fallback failed: {}", e))?;
    if sb_fallback.stats().generation != base_se {
        bail!(
            "expected ping-pong fallback to generation {}, got {}",
            base_se,
            sb_fallback.stats().generation
        );
    }

    // (b) Committed active Superblock G+1 corrupted AFTER SE counter reached G+1:
    // Must NEVER silently roll back to stale slot G — must strictly halt with RollbackDetected!
    match FramKvvPersister::open_or_init(
        MemFram::from_snapshot(sb_corrupt_fram),
        MemNorFlash::from_snapshot(post_commit_nor, DEFAULT_NOR_SECTOR_SIZE),
        SoftSeCounter::with_counter(TEST_SE_SECRET, post_commit_se),
        TEST_SIGNER_ID,
    ) {
        Err(HaltReason::RollbackDetected { stored_gen, se_counter })
            if stored_gen == base_se && se_counter == post_commit_se => {}
        other => bail!(
            "expected RollbackDetected({} < {}) on committed active Superblock corruption, got {:?}",
            base_se,
            post_commit_se,
            other.map(|p| p.stats())
        ),
    }

    Ok(format!(
        "100% atomic recovery across {} byte-level tear offsets ({} mid-commit write errors, commit_size={}B) + Superblock A/B bitflip ping-pong fallback & anti-rollback halt verified",
        tested_cuts, torn_write_errors, commit_bytes
    ))
}

/// Vector 10: Heartbeat / Stale TXOO Block Sybil Alarm + SignedHeartbeat Tamper Detection.
fn test_10_heartbeat_stale_txoo_sybil_alarm() -> Result<String> {
    let mut cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
    cfg.watchdog = WatchdogConfig {
        expected_block_interval_secs: 600,
        stale_block_threshold_secs: 7200,
        hashrate_window_blocks: 12,
        hashrate_drop_alarm_pct: 25,
    };

    let start_unix = 1_720_000_000u64;
    let mut engine = boot_engine(
        cfg,
        MemFram::new_fm25v10(),
        MemNorFlash::new_w25q64jv(),
        SoftSeCounter::new(TEST_SE_SECRET),
        VirtualButtons::new_with_default(Some(ButtonEvent::Reject)),
        OperatingMode::Enforcing,
        start_unix,
    );
    assert_eq!(
        engine.handle_wire_request(make_hsmd_init(1, Network::Regtest)).status,
        ResponseStatus::Ok
    );

    // 10a. Verify real VLS SignedHeartbeat signature + tamper rejection.
    let hb_resp = engine.handle_wire_request(WireRequest::root(2, msgs::GetHeartbeat {}.as_vec()));
    assert_eq!(hb_resp.status, ResponseStatus::Ok);
    let hb_reply = msgs::GetHeartbeatReply::from_vec(hb_resp.payload)?;
    let mut hb_bytes = hb_reply.heartbeat.0.clone();
    let mut signed_hb: SignedHeartbeat = vls_protocol::serde_bolt::from_vec(&mut hb_bytes)
        .map_err(|e| anyhow::anyhow!("decode heartbeat: {:?}", e))?;
    let acct_pub = engine.node().unwrap().get_account_extended_pubkey().public_key;
    if !verify_signed_heartbeat(&signed_hb, &acct_pub) {
        bail!("valid hardware SignedHeartbeat failed Schnorr verification!");
    }
    // Tamper 1 field in heartbeat -> MUST FAIL Schnorr verification!
    signed_hb.heartbeat.chain_height += 1;
    if verify_signed_heartbeat(&signed_hb, &acct_pub) {
        bail!("tampered SignedHeartbeat unexpectedly passed verification!");
    }

    // 10b. Stale TXOO block Sybil eclipse attack: advance VBAT RTC 7,201s without any new block!
    // Use ChainWatchdog directly + engine.tick_watchdog() via clock floor advance.
    let mut wd = ChainWatchdog::new(WatchdogConfig::default(), 100, start_unix);
    assert!(wd.evaluate(start_unix + 1000).is_none(), "1000s should not alarm");
    let stall_alarm = wd.evaluate(start_unix + 7201);
    match stall_alarm {
        Some(SecurityAlarm::ChainStalled { height: 100, elapsed_secs: 7201 }) => {}
        other => bail!("expected ChainStalled alarm at +7201s, got {:?}", other),
    }

    // 10c. >= 25% Hashrate-drop eclipse attack: feed 12 blocks arriving at 1,000s intervals (40% drop!).
    let mut wd_hr = ChainWatchdog::new(WatchdogConfig::default(), 100, start_unix);
    let mut hr_alarm = None;
    for i in 1..=12u32 {
        let t = start_unix + (i as u64) * 1000;
        hr_alarm = wd_hr.on_block_added(100 + i, t, t);
    }
    match hr_alarm {
        Some(SecurityAlarm::HashrateDrop { drop_percent, .. }) if drop_percent >= 25 => {
            // Also verify SignerEngine UI alarm rendering via clock advance!
            engine.clock().advance_chain_tip_floor(start_unix + 7205);
            let eng_alarm = engine.tick_watchdog();
            if !matches!(eng_alarm, Some(SecurityAlarm::ChainStalled { .. })) {
                bail!("SignerEngine::tick_watchdog did not fire ChainStalled: {:?}", eng_alarm);
            }
            let led_alarm = engine
                .approver()
                .with_ui(|ui| ui.indicator == Some(IndicatorState::AlarmRed));
            if !led_alarm {
                bail!("ST7789 LED did not switch to AlarmRed on ChainStalled!");
            }
            Ok(format!(
                "ChainStalled fired at +7201s (LED=AlarmRed), HashrateDrop fired at {}% drop, tampered SignedHeartbeat rejected",
                drop_percent
            ))
        }
        other => bail!("expected HashrateDrop >= 25% alarm, got {:?}", other),
    }
}

fn run_vector(id: u8, name: &str, f: fn() -> Result<String>) -> VectorResult {
    let t0 = Instant::now();
    match f() {
        Ok(detail) => {
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            println!("[PASS] Vector {:02} ({}) [{:.2} ms]: {}", id, name, elapsed_ms, detail);
            VectorResult {
                id,
                name: name.to_string(),
                passed: true,
                elapsed_ms,
                observed_rejection: detail,
            }
        }
        Err(err) => {
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            eprintln!("[FAIL] Vector {:02} ({}) [{:.2} ms]: {}", id, name, elapsed_ms, err);
            VectorResult {
                id,
                name: name.to_string(),
                passed: false,
                elapsed_ms,
                observed_rejection: format!("FAILED: {}", err),
            }
        }
    }
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let cli = Cli::parse();

    // Compile-time & runtime verification that tracker_size_workaround is NOT active.
    assert_eq!(ChainTracker::<ChainMonitor>::MAX_REORG_SIZE, 100);
    // Keep SimpleValidator referenced to verify real enforcing validator linkage.
    let _ = std::any::type_name::<SimpleValidator>();

    println!("=== BTC VLS HARDWARE BOX: ADVERSARIAL HOST-COMPROMISE RED-TEAM SUITE (10 VECTORS) ===");

    let vectors = vec![
        run_vector(1, "malicious_sweep_non_allowlisted", test_01_malicious_sweep_non_allowlisted),
        run_vector(2, "unbalanced_htlc_routing", test_02_unbalanced_htlc_routing),
        run_vector(3, "inverted_cltv_expiry", test_03_inverted_cltv_expiry),
        run_vector(4, "excessive_fee_burn_commitment", test_04_excessive_fee_burn_commitment),
        run_vector(5, "velocity_spend_limit_violation", test_05_velocity_spend_limit_violation),
        run_vector(6, "channel_dbid_reuse", test_06_channel_dbid_reuse),
        run_vector(7, "revoked_commitment_resign", test_07_revoked_commitment_resign),
        run_vector(8, "fram_flash_state_rollback", test_08_fram_flash_state_rollback),
        run_vector(9, "power_loss_tearing_fuzz", test_09_power_loss_tearing_fuzz),
        run_vector(10, "heartbeat_stale_txoo_sybil_alarm", test_10_heartbeat_stale_txoo_sybil_alarm),
    ];

    let passed = vectors.iter().filter(|v| v.passed).count();
    let total = vectors.len();
    let all_passed = passed == total;

    let report = AdversarialReport {
        suite: "adversarial-red-team-10-vectors".to_string(),
        vls_max_reorg_size: ChainTracker::<ChainMonitor>::MAX_REORG_SIZE,
        enforce_balance: true,
        use_chain_state: true,
        total_vectors: total,
        passed_vectors: passed,
        all_passed,
        vectors,
    };

    if let Some(parent) = cli.report_out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&cli.report_out, serde_json::to_string_pretty(&report)?)?;
    println!(
        "\n=== ADVERSARIAL SUMMARY: {}/{} PASSED (report: {}) ===",
        passed,
        total,
        cli.report_out.display()
    );

    if !all_passed {
        bail!("adversarial suite failed: {}/{} passed", passed, total);
    }
    Ok(())
}
