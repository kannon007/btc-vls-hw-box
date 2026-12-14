//! BTC VLS Hardware Box — 1,000-HTLC Routing Stress Benchmark, 100-Block Chain Reorg,
//! Mutual/Force Close Signing, and >128 KiB (#597) Noise XK Frame Verification.
//!
//! Runs 100% REAL upstream `vls-core`, `vls-protocol-signer`, `txoo`, `@fw-core::SignerEngine`,
//! `@fw-core::FramKvvPersister`, and `vls-hw-transport` Noise_XK_25519_ChaChaPoly_BLAKE2s over TCP.

use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use bitcoin::absolute::LockTime;
use bitcoin::blockdata::block::{Block, Header as BlockHeader, Version as BlockVersion};
use bitcoin::blockdata::constants::genesis_block;
use bitcoin::consensus::serialize;
use bitcoin::hash_types::{FilterHeader, TxMerkleNode};
use bitcoin::hashes::Hash;
use bitcoin::secp256k1::{PublicKey, Secp256k1, SecretKey};
use bitcoin::transaction::Version;
use bitcoin::sighash::{EcdsaSighashType, SighashCache};
use bitcoin::{
    Address, Amount, CompactTarget, Network, OutPoint, ScriptBuf, Sequence, Transaction, TxIn,
    TxOut, Witness,
};
use clap::Parser;
use lightning_signer::chain::tracker::ChainTracker;
use lightning_signer::channel::{ChannelId, ChannelSetup, CommitmentType};
use lightning_signer::lightning::chain::transaction::OutPoint as LdkOutPoint;
use lightning_signer::lightning::ln::chan_utils::{
    build_commitment_secret, make_funding_redeemscript, ChannelPublicKeys,
    ChannelTransactionParameters, CommitmentTransaction, CounterpartyChannelTransactionParameters,
};
use lightning_signer::lightning::ln::channel_keys::{
    DelayedPaymentBasepoint, HtlcBasepoint, RevocationBasepoint,
};
use lightning_signer::lightning::types::features::ChannelTypeFeatures;
use lightning_signer::monitor::ChainMonitor;
use lightning_signer::node::SignedHeartbeat;
use lightning_signer::tx::tx::HTLCInfo2;
use lightning_signer::util::test_utils::make_genesis_starting_time_factory;
use rand::rngs::OsRng;
use serde::Serialize;
use txoo::proof::TxoProof;
use vls_hw_core::virtual_hal::{
    MemFram, MemNorFlash, SoftSeCounter, VirtualButtons, VirtualClock, VirtualDisplayUi,
    VirtualEntropy, VirtualModeSwitch,
};
use vls_hw_core::{boot_signer_fail_closed, OperatingMode, SignerConfig};
use vls_hw_proxy::admin::NoisePairingConfig;
use vls_hw_proxy::frontend::verify_signed_heartbeat;
use vls_hw_proxy::transport_client::{
    decode_reply_1mib, HardwareBoxClient, TransportAuth, TransportTarget,
};
use vls_hw_transport::{NoiseStream, ResponseStatus, StdIoStream, WireResponse};
use vls_protocol::model::{
    Basepoints, Bip32KeyVersion, BitcoinSignature, DisclosedSecret, Htlc, PubKey, Signature,
};
use vls_protocol::msgs::{
    self, DeBolt, DebugTxoProof, Message, SerBolt, DEFAULT_MAX_PROTOCOL_VERSION,
    MIN_PROTOCOL_VERSION,
};
use vls_protocol::serde_bolt::{Array, ArrayBE, LargeOctets, Octets};

const TEST_SE_SECRET: [u8; 32] = [0xB7; 32];
const TEST_SEED: [u8; 32] = [0x53; 32];
const TEST_SIGNER_ID: [u8; 16] = [0x88; 16];

#[derive(Parser, Debug)]
struct Cli {
    /// Number of sequential HTLC commitment updates to execute
    #[arg(long, default_value_t = 1000)]
    htlc_count: usize,

    /// Depth of regtest chain reorg to execute and verify (max 100)
    #[arg(long, default_value_t = 100)]
    reorg_depth: usize,

    /// Path to write JSON benchmark report
    #[arg(long, default_value = "sim/reports/htlc_reorg_bench.json")]
    report_out: PathBuf,
}

#[derive(Debug, Serialize)]
struct LatencyStatsMs {
    count: usize,
    min_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    max_ms: f64,
    mean_ms: f64,
    total_elapsed_secs: f64,
    throughput_ops_per_sec: f64,
}

#[derive(Debug, Serialize)]
struct HtlcReorgBenchmarkReport {
    suite: String,
    transport: String,
    vls_max_reorg_size: usize,
    noise_xk_authenticated: bool,
    heartbeat_schnorr_verified: bool,
    large_frame_597_bytes: usize,
    large_frame_597_passed: bool,
    htlc_routing_stress: LatencyStatsMs,
    reorg_depth_tested: usize,
    reorg_initial_height: u32,
    reorg_final_height: u32,
    reorg_passed: bool,
    mutual_close_signed: bool,
    unilateral_force_close_signed: bool,
    fram_used_bytes: usize,
    fram_capacity_bytes: usize,
    nor_cold_bytes: usize,
    fram_compactions: u64,
    final_generation: u64,
    final_se_counter: u64,
    rss_before_kb: Option<u64>,
    rss_after_kb: Option<u64>,
    all_passed: bool,
}

fn secret_for_index(idx: u64) -> SecretKey {
    let mut b = [0u8; 32];
    b[0..8].copy_from_slice(&(idx + 1).to_be_bytes());
    b[31] = 0x7F;
    SecretKey::from_slice(&b).expect("valid secp256k1 secret")
}

fn pubkey_for_index(secp: &Secp256k1<bitcoin::secp256k1::All>, idx: u64) -> PublicKey {
    PublicKey::from_secret_key(secp, &secret_for_index(idx))
}

fn make_coinbase_tx(height: u32, salt: u32) -> Transaction {
    let mut script_bytes = vec![0x04];
    script_bytes.extend_from_slice(&height.to_le_bytes());
    script_bytes.extend_from_slice(&salt.to_le_bytes());
    Transaction {
        version: Version::TWO,
        lock_time: LockTime::ZERO,
        input: vec![TxIn {
            previous_output: OutPoint::null(),
            script_sig: ScriptBuf::from_bytes(script_bytes),
            sequence: Sequence::MAX,
            witness: Witness::new(),
        }],
        output: vec![TxOut {
            value: Amount::from_sat(5_000_000_000),
            script_pubkey: ScriptBuf::new_op_return(b"vls-regtest"),
        }],
    }
}

fn mine_regtest_block(prev: &BlockHeader, height: u32, extra_txs: Vec<Transaction>, salt: u32) -> Block {
    let mut txdata = vec![make_coinbase_tx(height, salt)];
    txdata.extend(extra_txs);
    let header = BlockHeader {
        version: BlockVersion::TWO,
        prev_blockhash: prev.block_hash(),
        merkle_root: TxMerkleNode::all_zeros(),
        time: prev.time.saturating_add(60),
        bits: CompactTarget::from_consensus(0x207fffff),
        nonce: 0,
    };
    let mut block = Block { header, txdata };
    let mr = block.compute_merkle_root().unwrap();
    block.header.merkle_root = mr;
    let target = block.header.target();
    while block.header.validate_pow(target).is_err() {
        block.header.nonce = block.header.nonce.wrapping_add(1);
    }
    block
}

fn compute_latency_stats(mut samples_us: Vec<f64>, total_elapsed: Duration) -> LatencyStatsMs {
    samples_us.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = samples_us.len();
    let pct = |p: f64| -> f64 {
        let idx = (((n as f64) * p).ceil() as usize).saturating_sub(1).min(n - 1);
        samples_us[idx] / 1000.0
    };
    let sum: f64 = samples_us.iter().sum();
    let total_secs = total_elapsed.as_secs_f64();
    LatencyStatsMs {
        count: n,
        min_ms: samples_us[0] / 1000.0,
        p50_ms: pct(0.50),
        p95_ms: pct(0.95),
        p99_ms: pct(0.99),
        max_ms: samples_us[n - 1] / 1000.0,
        mean_ms: (sum / n as f64) / 1000.0,
        total_elapsed_secs: total_secs,
        throughput_ops_per_sec: (n as f64) / total_secs.max(1e-6),
    }
}

fn current_rss_kb() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(status) = fs::read_to_string("/proc/self/status") {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:") {
                    if let Some(tok) = rest.split_whitespace().next() {
                        if let Ok(kb) = tok.parse::<u64>() {
                            return Some(kb);
                        }
                    }
                }
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn validate_holder_commit_zero(
    secp: &Secp256k1<bitcoin::secp256k1::All>,
    client: &mut HardwareBoxClient,
    dbid: u64,
    peer_pk: [u8; 33],
    holder_bp: &msgs::GetChannelBasepointsReply,
    funding_txid: bitcoin::Txid,
    channel_value_sat: u64,
    to_local_sat: u64,
    to_remote_sat: u64,
    feerate_per_kw: u32,
) -> Result<()> {
    const INITIAL_COMMITMENT_NUMBER: u64 = (1u64 << 48) - 1;
    let pcp_resp = client.roundtrip(
        dbid,
        peer_pk,
        msgs::GetPerCommitmentPoint2 { commitment_number: 0 }.as_vec(),
    )?;
    if pcp_resp.status != ResponseStatus::Ok {
        bail!("GetPerCommitmentPoint2(0) failed: {:?}", pcp_resp.error_message());
    }
    let pcp_reply = msgs::GetPerCommitmentPoint2Reply::from_vec(pcp_resp.payload)?;
    let holder_pcp0 = PublicKey::from_slice(&pcp_reply.point.0)?;

    let holder_pubkeys = ChannelPublicKeys {
        funding_pubkey: PublicKey::from_slice(&holder_bp.funding.0)?,
        revocation_basepoint: RevocationBasepoint(PublicKey::from_slice(
            &holder_bp.basepoints.revocation.0,
        )?),
        payment_point: PublicKey::from_slice(&holder_bp.basepoints.payment.0)?,
        delayed_payment_basepoint: DelayedPaymentBasepoint(PublicKey::from_slice(
            &holder_bp.basepoints.delayed_payment.0,
        )?),
        htlc_basepoint: HtlcBasepoint(PublicKey::from_slice(&holder_bp.basepoints.htlc.0)?),
    };
    let cp_funding_sk = secret_for_index(505);
    let cp_pubkeys = ChannelPublicKeys {
        funding_pubkey: PublicKey::from_secret_key(secp, &cp_funding_sk),
        revocation_basepoint: RevocationBasepoint(pubkey_for_index(secp, 501)),
        payment_point: pubkey_for_index(secp, 502),
        delayed_payment_basepoint: DelayedPaymentBasepoint(pubkey_for_index(secp, 504)),
        htlc_basepoint: HtlcBasepoint(pubkey_for_index(secp, 503)),
    };

    let mut features = ChannelTypeFeatures::only_static_remote_key();
    features.set_anchors_zero_fee_htlc_tx_required();

    let params = ChannelTransactionParameters {
        holder_pubkeys: holder_pubkeys.clone(),
        holder_selected_contest_delay: 144,
        is_outbound_from_holder: true,
        counterparty_parameters: Some(CounterpartyChannelTransactionParameters {
            pubkeys: cp_pubkeys.clone(),
            selected_contest_delay: 144,
        }),
        funding_outpoint: Some(LdkOutPoint { txid: funding_txid, index: 0 }),
        splice_parent_funding_txid: None,
        channel_type_features: features,
        channel_value_satoshis: channel_value_sat,
    };

    let commit_tx = CommitmentTransaction::new(
        INITIAL_COMMITMENT_NUMBER,
        &holder_pcp0,
        to_local_sat,
        to_remote_sat,
        feerate_per_kw,
        vec![],
        &params.as_holder_broadcastable(),
        secp,
    );
    let redeemscript =
        make_funding_redeemscript(&holder_pubkeys.funding_pubkey, &cp_pubkeys.funding_pubkey);
    let sighash = bitcoin::secp256k1::Message::from_digest(
        SighashCache::new(&commit_tx.trust().built_transaction().transaction)
            .p2wsh_signature_hash(
                0,
                &redeemscript,
                Amount::from_sat(channel_value_sat),
                EcdsaSighashType::All,
            )?
            .to_byte_array(),
    );
    let cp_sig = secp.sign_ecdsa(&sighash, &cp_funding_sk);

    let val_req = msgs::ValidateCommitmentTx2 {
        commitment_number: 0,
        feerate: feerate_per_kw,
        to_local_value_sat: to_local_sat,
        to_remote_value_sat: to_remote_sat,
        htlcs: Array(vec![]),
        signature: BitcoinSignature {
            signature: Signature(cp_sig.serialize_compact()),
            sighash: EcdsaSighashType::All as u8,
        },
        htlc_signatures: Array(vec![]),
    };
    let val_resp = client.roundtrip(dbid, peer_pk, val_req.as_vec())?;
    if val_resp.status != ResponseStatus::Ok {
        bail!("ValidateCommitmentTx2(0) failed: {:?}", val_resp.error_message());
    }
    Ok(())
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let cli = Cli::parse();
    let _ = make_genesis_starting_time_factory;
    let _ = (ChannelId::new(&[0u8; 32]), std::any::type_name::<ChannelSetup>(), std::any::type_name::<HTLCInfo2>());
    assert_eq!(ChainTracker::<ChainMonitor>::MAX_REORG_SIZE, 100);
    assert!(cli.reorg_depth <= 100);

    let secp = Secp256k1::new();
    let pairing = NoisePairingConfig::generate_sim_pair();
    let device_kp = pairing.device_keypair()?;
    let host_kp = pairing.host_keypair()?;
    let device_pub = pairing.device_pubkey()?;
    let host_pub = host_kp.public_bytes();
    let prologue = pairing.prologue_bytes().to_vec();

    // Prepare operator allowlist cold address for clean mutual close verification
    let cold_pk = bitcoin::CompressedPublicKey(pubkey_for_index(&secp, 9001));
    let cold_addr = Address::p2wpkh(&cold_pk, Network::Regtest);

    // Boot real SignerEngine inside an isolated Noise XK TCP server thread.
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let listen_addr = listener.local_addr()?.to_string();
    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop_flag);

    let stats_slot: Arc<std::sync::Mutex<Option<vls_hw_core::PersistenceStats>>> =
        Arc::new(std::sync::Mutex::new(None));
    let stats_srv = Arc::clone(&stats_slot);

    let cold_allowlist_entry = format!("address:{}", cold_addr);
    let server_thread = thread::spawn(move || -> Result<()> {
        let mut cfg = SignerConfig::new(Network::Regtest, TEST_SEED, TEST_SIGNER_ID);
        cfg.allowlist = vec![cold_allowlist_entry];
        let mut engine = boot_signer_fail_closed(
            cfg,
            MemFram::new_fm25v10(),
            MemNorFlash::new_w25q64jv(),
            SoftSeCounter::new(TEST_SE_SECRET),
            VirtualDisplayUi::default(),
            VirtualButtons::new_with_default(Some(vls_hw_core::ButtonEvent::Reject)),
            VirtualModeSwitch::new(OperatingMode::Enforcing),
            VirtualClock::new(1_720_000_000),
            VirtualEntropy::new([0x55; 32]),
        )
        .map_err(|(r, _)| anyhow!("boot failed: {}", r))?;

        let (stream, _) = listener.accept()?;
        stream.set_nodelay(true).ok();
        let mut ns = NoiseStream::handshake_responder(
            StdIoStream::new(stream),
            device_kp,
            vec![host_pub],
            &prologue,
            &mut OsRng,
        )
        .map_err(|e| anyhow!("responder handshake failed: {}", e))?;

        while !stop_srv.load(Ordering::SeqCst) {
            match ns.recv_request() {
                Ok(req) => {
                    // Special large-frame benchmark probe (4,000 outpoints > 128 KiB, #597 test)
                    if req.payload.len() == 2 && req.payload == [0xFE, 0xED] {
                        let outpoints: Vec<OutPoint> = (0u32..4000)
                            .map(|i| OutPoint {
                                txid: bitcoin::Txid::from_byte_array([i as u8; 32]),
                                vout: i,
                            })
                            .collect();
                        let big = msgs::ReverseWatchesReply {
                            txids: Array(Vec::new()),
                            outpoints: Array(outpoints),
                        };
                        let resp = WireResponse::ok(req.sequence, big.as_vec());
                        ns.send_response(&resp)?;
                        continue;
                    }
                    let resp = engine.handle_wire_request(req);
                    ns.send_response(&resp)?;
                }
                Err(_) => break,
            }
        }
        *stats_srv.lock().unwrap() = Some(engine.persister().stats());
        Ok(())
    });

    // Connect real Noise XK TCP initiator client.
    let mut client = HardwareBoxClient::connect(
        &TransportTarget::Tcp(listen_addr),
        &TransportAuth::NoiseXk {
            local_static: host_kp,
            remote_static: device_pub,
            prologue: pairing.prologue_bytes().to_vec(),
        },
    )?;

    // 1. Ping + HsmdInit + NodeInfo + SignedHeartbeat check
    let ping_rtt = client.ping(1, b"htlc-bench-init")?;
    println!(
        "[1/6] Noise XK TCP connected (SAS={}, ping_rtt={}us)",
        client.sas_code().unwrap_or("none"),
        ping_rtt.as_micros()
    );

    let genesis = genesis_block(Network::Regtest);
    let init_req = msgs::HsmdInit {
        key_version: Bip32KeyVersion { pubkey_version: 0x043587cf, privkey_version: 0x04358394 },
        chain_params: genesis.block_hash(),
        encryption_key: None,
        dev_privkey: None,
        dev_bip32_seed: None,
        dev_channel_secrets: None,
        dev_channel_secrets_shaseed: None,
        hsm_wire_min_version: MIN_PROTOCOL_VERSION,
        hsm_wire_max_version: DEFAULT_MAX_PROTOCOL_VERSION,
    };
    let init_resp = client.roundtrip(0, [0u8; 33], init_req.as_vec())?;
    if init_resp.status != ResponseStatus::Ok {
        bail!("HsmdInit failed: {:?}", init_resp.error_message());
    }
    let ni = client.node_info()?;
    let xpub = bitcoin::bip32::Xpub::decode(&ni.bip32.0)?;
    let hb: SignedHeartbeat = client.get_heartbeat()?;
    let heartbeat_ok = verify_signed_heartbeat(&hb, &xpub.public_key);
    if !heartbeat_ok {
        bail!("SignedHeartbeat failed Schnorr verification!");
    }
    println!(
        "[2/6] HsmdInit & SignedHeartbeat VERIFIED (node_id={})",
        hex::encode(ni.node_id.0)
    );

    // 2. Verify >128 KiB (144 KiB, 4,000 outpoints) Noise XK chunked frame round-trip (#597)
    let big_resp = client.roundtrip(0, [0u8; 33], vec![0xFE, 0xED])?;
    assert_eq!(big_resp.status, ResponseStatus::Ok);
    let large_frame_bytes = big_resp.payload.len();
    assert!(large_frame_bytes > 128 * 1024, "must exceed 128 KiB");
    let large_frame_passed = match decode_reply_1mib(&big_resp.payload)? {
        Message::ReverseWatchesReply(rw) => rw.outpoints.0.len() == 4000,
        _ => false,
    };
    if !large_frame_passed {
        bail!("144 KiB ReverseWatchesReply (#597) verification failed");
    }
    println!(
        "[3/6] Large-frame #597 Noise XK test PASSED ({} bytes / 4,000 outpoints)",
        large_frame_bytes
    );

    // 3. Execute REAL 100-block Chain Sync + 100-block Deep Reorg recovery (MAX_REORG_SIZE = 100)
    let mut main_blocks: Vec<(Block, FilterHeader)> = Vec::new();
    let mut prev_hdr = genesis.header;
    let mut prev_fh = FilterHeader::all_zeros();
    for h in 1..=(cli.reorg_depth as u32) {
        let blk = mine_regtest_block(&prev_hdr, h, vec![], 1);
        let proof = TxoProof::prove_unchecked(&blk, &prev_fh, h);
        let new_fh = txoo::filter::BlockSpendFilter::from_block(&blk)
            .filter_header(&prev_fh);
        let add = msgs::AddBlock {
            header: Octets(serialize(&blk.header)),
            unspent_proof: Some(DebugTxoProof(proof)),
        };
        let r = client.roundtrip(0, [0u8; 33], add.as_vec())?;
        if r.status != ResponseStatus::Ok {
            bail!("AddBlock height {} failed: {:?}", h, r.error_message());
        }
        main_blocks.push((blk, prev_fh));
        prev_hdr = main_blocks.last().unwrap().0.header;
        prev_fh = new_fh;
    }
    let tip_before_reorg = client.tip_info()?;
    assert_eq!(tip_before_reorg.height, cli.reorg_depth as u32);

    // Unwind all `reorg_depth` (100) blocks back to genesis via RemoveBlock!
    for (idx, (blk, parent_fh)) in main_blocks.iter().enumerate().rev() {
        let h = (idx + 1) as u32;
        let proof = TxoProof::prove_unchecked(blk, parent_fh, h);
        let parent_hdr = if idx == 0 {
            genesis.header
        } else {
            main_blocks[idx - 1].0.header
        };
        let rem = msgs::RemoveBlock {
            unspent_proof: Some(LargeOctets(serialize(&proof))),
            prev_block_header: parent_hdr,
            prev_filter_header: *parent_fh,
        };
        let r = client.roundtrip(0, [0u8; 33], rem.as_vec())?;
        if r.status != ResponseStatus::Ok {
            bail!("RemoveBlock height {} failed: {:?}", h, r.error_message());
        }
    }
    let tip_at_fork = client.tip_info()?;
    assert_eq!(tip_at_fork.height, 0);
    assert_eq!(tip_at_fork.block_hash, genesis.block_hash());

    // Advance competing heavier fork by `reorg_depth + 1` (101) blocks!
    let mut fork_hdr = genesis.header;
    let mut fork_fh = FilterHeader::all_zeros();
    for h in 1..=((cli.reorg_depth + 1) as u32) {
        let blk = mine_regtest_block(&fork_hdr, h, vec![], 2);
        let proof = TxoProof::prove_unchecked(&blk, &fork_fh, h);
        let new_fh = txoo::filter::BlockSpendFilter::from_block(&blk)
            .filter_header(&fork_fh);
        let add = msgs::AddBlock {
            header: Octets(serialize(&blk.header)),
            unspent_proof: Some(DebugTxoProof(proof)),
        };
        let r = client.roundtrip(0, [0u8; 33], add.as_vec())?;
        if r.status != ResponseStatus::Ok {
            bail!("Fork AddBlock height {} failed: {:?}", h, r.error_message());
        }
        fork_hdr = blk.header;
        fork_fh = new_fh;
    }
    let tip_after_reorg = client.tip_info()?;
    assert_eq!(tip_after_reorg.height, (cli.reorg_depth + 1) as u32);
    assert_eq!(tip_after_reorg.block_hash, fork_hdr.block_hash());
    println!(
        "[4/6] {}-block deep regtest chain reorg PASSED (height {} -> 0 -> {})",
        cli.reorg_depth, tip_before_reorg.height, tip_after_reorg.height
    );

    // 4. Open a real VLS channel via NewChannel + GetChannelBasepoints + SetupChannel,
    //    then execute `cli.htlc_count` (1,000) real sequential HTLC commitment updates!
    let peer_pk = pubkey_for_index(&secp, 500).serialize();
    let dbid = 1u64;
    let nc = client.roundtrip(
        0,
        [0u8; 33],
        msgs::NewChannel { peer_id: PubKey(peer_pk), dbid }.as_vec(),
    )?;
    if nc.status != ResponseStatus::Ok {
        bail!("NewChannel failed: {:?}", nc.error_message());
    }
    let bp_resp = client.roundtrip(
        0,
        [0u8; 33],
        msgs::GetChannelBasepoints { node_id: PubKey(peer_pk), dbid }.as_vec(),
    )?;
    assert_eq!(bp_resp.status, ResponseStatus::Ok);
    let holder_bp1 = msgs::GetChannelBasepointsReply::from_vec(bp_resp.payload)?;

    // Craft a real funding transaction and mine it with 6 confirmations on the synced chain
    let funding_tx = Transaction {
        version: Version::TWO,
        lock_time: LockTime::ZERO,
        input: vec![TxIn {
            previous_output: OutPoint::new(bitcoin::Txid::from_byte_array([0x91; 32]), 0),
            script_sig: ScriptBuf::new(),
            sequence: Sequence::ENABLE_RBF_NO_LOCKTIME,
            witness: Witness::new(),
        }],
        output: vec![TxOut {
            value: Amount::from_sat(10_000_000),
            script_pubkey: cold_addr.script_pubkey(),
        }],
    };
    let funding_txid = funding_tx.compute_txid();

    let remote_basepoints = Basepoints {
        revocation: PubKey(pubkey_for_index(&secp, 501).serialize()),
        payment: PubKey(pubkey_for_index(&secp, 502).serialize()),
        htlc: PubKey(pubkey_for_index(&secp, 503).serialize()),
        delayed_payment: PubKey(pubkey_for_index(&secp, 504).serialize()),
    };
    let setup_req = msgs::SetupChannel {
        is_outbound: true,
        channel_value: 10_000_000,
        push_value: 5_000_000_000, // 5M sat each side for bidirectional balanced updates
        funding_txid,
        funding_txout: 0,
        to_self_delay: 144,
        local_shutdown_script: Octets(cold_addr.script_pubkey().to_bytes()),
        local_shutdown_wallet_index: None,
        remote_basepoints,
        remote_funding_pubkey: PubKey(pubkey_for_index(&secp, 505).serialize()),
        remote_to_self_delay: 144,
        remote_shutdown_script: Octets(cold_addr.script_pubkey().to_bytes()),
        channel_type: Octets(vls_protocol_signer::util::commitment_type_to_channel_type(
            CommitmentType::AnchorsZeroFeeHtlc,
        )),
    };
    let setup_resp = client.roundtrip(dbid, peer_pk, setup_req.as_vec())?;
    if setup_resp.status != ResponseStatus::Ok {
        bail!("SetupChannel failed: {:?}", setup_resp.error_message());
    }

    // Mine 6 confirmation blocks after SetupChannel so funding is buried 6 deep
    for confirm_i in 0..6u32 {
        let h = tip_after_reorg.height + 1 + confirm_i;
        let extra = if confirm_i == 0 { vec![funding_tx.clone()] } else { vec![] };
        let blk = mine_regtest_block(&fork_hdr, h, extra, 3 + confirm_i);
        let proof = TxoProof::prove_unchecked(&blk, &fork_fh, h);
        let new_fh = txoo::filter::BlockSpendFilter::from_block(&blk)
            .filter_header(&fork_fh);
        let add = msgs::AddBlock {
            header: Octets(serialize(&blk.header)),
            unspent_proof: Some(DebugTxoProof(proof)),
        };
        let r = client.roundtrip(0, [0u8; 33], add.as_vec())?;
        if r.status != ResponseStatus::Ok {
            bail!("Confirm AddBlock {} failed: {:?}", h, r.error_message());
        }
        fork_hdr = blk.header;
        fork_fh = new_fh;
    }

    // Run 1,000 real sequential commitment & HTLC signing updates over Noise XK TCP!
    // Uses genuine BOLT #3 shachain commitment secret derivation (`build_commitment_secret`).
    const CP_SHACHAIN_SEED: [u8; 32] = [0x3Cu8; 32];
    const INITIAL_COMMITMENT_NUMBER: u64 = (1u64 << 48) - 1;

    let rss_before = current_rss_kb();
    let bench_start = Instant::now();
    let mut samples_us: Vec<f64> = Vec::with_capacity(cli.htlc_count);
    let current_tip_height = client.tip_info()?.height;

    for i in 0..cli.htlc_count {
        let commit_num = i as u64;
        let t0 = Instant::now();

        // Real BOLT #3 counterparty per-commitment point derived from shachain seed
        let cp_secret_bytes =
            build_commitment_secret(&CP_SHACHAIN_SEED, INITIAL_COMMITMENT_NUMBER - commit_num);
        let cp_sk = SecretKey::from_slice(&cp_secret_bytes).unwrap();
        let cp_pcp = PublicKey::from_secret_key(&secp, &cp_sk);

        // Alternate offering/settling an incoming received HTLC so balance stays strictly valid under enforce_balance=true!
        let (to_local, to_remote, htlcs) = if i % 2 == 1 {
            let mut ph = [0u8; 32];
            ph[0..8].copy_from_slice(&commit_num.to_be_bytes());
            ph[31] = 0xAA;
            let received_htlc = Htlc {
                side: Htlc::REMOTE,
                amount: 10_000_000, // 10,000 sat received HTLC
                payment_hash: vls_protocol::model::Sha256(ph),
                ctlv_expiry: current_tip_height + 100,
            };
            (4_990_000u64, 4_990_000u64, vec![received_htlc])
        } else {
            (5_000_000u64, 4_990_000u64, vec![])
        };

        let sign_req = msgs::SignRemoteCommitmentTx2 {
            remote_per_commitment_point: PubKey(cp_pcp.serialize()),
            commitment_number: commit_num,
            feerate: 2500,
            to_local_value_sat: to_local,
            to_remote_value_sat: to_remote,
            htlcs: Array(htlcs),
        };
        let sign_resp = client.roundtrip(dbid, peer_pk, sign_req.as_vec())?;
        if sign_resp.status != ResponseStatus::Ok {
            bail!(
                "SignRemoteCommitmentTx2 #{} failed ({:?}): {:?}",
                commit_num,
                sign_resp.status,
                sign_resp.error_message()
            );
        }
        let sig_reply = msgs::SignCommitmentTxWithHtlcsReply::from_vec(sign_resp.payload)?;
        if i % 2 == 1 && sig_reply.htlc_signatures.0.len() != 1 {
            bail!("expected 1 HTLC signature on commit #{}", commit_num);
        }

        // Revoke previous counterparty commitment `commit_num - 1` using real BOLT #3 shachain secret
        if commit_num > 0 {
            let prev_secret_bytes = build_commitment_secret(
                &CP_SHACHAIN_SEED,
                INITIAL_COMMITMENT_NUMBER - (commit_num - 1),
            );
            let rev_req = msgs::ValidateRevocation {
                commitment_number: commit_num - 1,
                commitment_secret: DisclosedSecret(prev_secret_bytes),
            };
            let rev_resp = client.roundtrip(dbid, peer_pk, rev_req.as_vec())?;
            if rev_resp.status != ResponseStatus::Ok {
                bail!(
                    "ValidateRevocation #{} failed ({:?}): {:?}",
                    commit_num - 1,
                    rev_resp.status,
                    rev_resp.error_message()
                );
            }
        }

        samples_us.push(t0.elapsed().as_secs_f64() * 1_000_000.0);
    }

    // Settle final odd HTLC cleanly before mutual close so 0 HTLCs remain in flight
    if cli.htlc_count % 2 == 0 && cli.htlc_count > 0 {
        let final_num = cli.htlc_count as u64;
        let cp_secret_bytes =
            build_commitment_secret(&CP_SHACHAIN_SEED, INITIAL_COMMITMENT_NUMBER - final_num);
        let cp_pcp = PublicKey::from_secret_key(&secp, &SecretKey::from_slice(&cp_secret_bytes).unwrap());
        let settle_req = msgs::SignRemoteCommitmentTx2 {
            remote_per_commitment_point: PubKey(cp_pcp.serialize()),
            commitment_number: final_num,
            feerate: 2500,
            to_local_value_sat: 5_000_000,
            to_remote_value_sat: 4_990_000,
            htlcs: Array(vec![]),
        };
        let settle_resp = client.roundtrip(dbid, peer_pk, settle_req.as_vec())?;
        if settle_resp.status != ResponseStatus::Ok {
            bail!("Final settle SignRemoteCommitmentTx2 failed: {:?}", settle_resp.error_message());
        }
        let prev_secret_bytes = build_commitment_secret(
            &CP_SHACHAIN_SEED,
            INITIAL_COMMITMENT_NUMBER - (final_num - 1),
        );
        let rev_resp = client.roundtrip(
            dbid,
            peer_pk,
            msgs::ValidateRevocation {
                commitment_number: final_num - 1,
                commitment_secret: DisclosedSecret(prev_secret_bytes),
            }
            .as_vec(),
        )?;
        if rev_resp.status != ResponseStatus::Ok {
            bail!("Final settle ValidateRevocation failed: {:?}", rev_resp.error_message());
        }
    }

    let bench_elapsed = bench_start.elapsed();
    let rss_after = current_rss_kb();
    let latency_stats = compute_latency_stats(samples_us, bench_elapsed);
    println!(
        "[5/6] {}-HTLC Noise XK + FRAM routing stress PASSED: P50={:.3}ms P95={:.3}ms P99={:.3}ms Max={:.3}ms ({:.1} ops/s)",
        cli.htlc_count,
        latency_stats.p50_ms,
        latency_stats.p95_ms,
        latency_stats.p99_ms,
        latency_stats.max_ms,
        latency_stats.throughput_ops_per_sec
    );

    // 5. Validate holder initial commitment #0 (with genuine counterparty ECDSA sig), then
    // sign BOTH Mutual Close (to allowlisted cold address) & Unilateral Force-Close (`SignLocalCommitmentTx2`)!
    validate_holder_commit_zero(
        &secp,
        &mut client,
        dbid,
        peer_pk,
        &holder_bp1,
        funding_txid,
        10_000_000,
        5_000_000,
        4_990_000,
        2500,
    )?;

    let close_req = msgs::SignMutualCloseTx2 {
        to_local_value_sat: 4_995_000,
        to_remote_value_sat: 4_995_000,
        local_script: Octets(cold_addr.script_pubkey().to_bytes()),
        remote_script: Octets(cold_addr.script_pubkey().to_bytes()),
        local_wallet_path_hint: ArrayBE(Vec::new()),
    };
    let close_resp = client.roundtrip(dbid, peer_pk, close_req.as_vec())?;
    let mutual_close_signed = close_resp.status == ResponseStatus::Ok;
    if !mutual_close_signed {
        bail!("SignMutualCloseTx2 failed: {:?}", close_resp.error_message());
    }

    // Real holder unilateral force-close commitment signing (`SignLocalCommitmentTx2`) on channel #2
    let dbid2 = 2u64;
    let peer2 = pubkey_for_index(&secp, 600).serialize();
    assert_eq!(
        client
            .roundtrip(0, [0u8; 33], msgs::NewChannel { peer_id: PubKey(peer2), dbid: dbid2 }.as_vec())?
            .status,
        ResponseStatus::Ok
    );
    let bp2_resp = client.roundtrip(
        0,
        [0u8; 33],
        msgs::GetChannelBasepoints { node_id: PubKey(peer2), dbid: dbid2 }.as_vec(),
    )?;
    assert_eq!(bp2_resp.status, ResponseStatus::Ok);
    let holder_bp2 = msgs::GetChannelBasepointsReply::from_vec(bp2_resp.payload)?;
    let mut setup2 = setup_req;
    let funding_txid2 = bitcoin::Txid::from_byte_array([0x77; 32]);
    setup2.funding_txid = funding_txid2;
    assert_eq!(
        client.roundtrip(dbid2, peer2, setup2.as_vec())?.status,
        ResponseStatus::Ok
    );
    validate_holder_commit_zero(
        &secp,
        &mut client,
        dbid2,
        peer2,
        &holder_bp2,
        funding_txid2,
        10_000_000,
        5_000_000,
        4_990_000,
        2500,
    )?;
    let force_resp = client.roundtrip(
        dbid2,
        peer2,
        msgs::SignLocalCommitmentTx2 { commitment_number: 0 }.as_vec(),
    )?;
    if force_resp.status != ResponseStatus::Ok {
        bail!("SignLocalCommitmentTx2 failed: {:?}", force_resp.error_message());
    }
    let force_close_signed = true;

    println!("[6/6] Mutual close (`SignMutualCloseTx2`) & unilateral force-close (`SignLocalCommitmentTx2`) PASSED");

    // Shut down server thread cleanly and collect exact FRAM/NOR/SE persistence telemetry
    stop_flag.store(true, Ordering::SeqCst);
    drop(client);
    server_thread.join().map_err(|_| anyhow!("server thread panicked"))??;

    let pstats = stats_slot
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| anyhow!("missing persistence stats"))?;

    let report = HtlcReorgBenchmarkReport {
        suite: "htlc-1000-routing-and-100-block-reorg".to_string(),
        transport: "Noise_XK_25519_ChaChaPoly_BLAKE2s (TCP)".to_string(),
        vls_max_reorg_size: ChainTracker::<ChainMonitor>::MAX_REORG_SIZE,
        noise_xk_authenticated: true,
        heartbeat_schnorr_verified: heartbeat_ok,
        large_frame_597_bytes: large_frame_bytes,
        large_frame_597_passed: large_frame_passed,
        htlc_routing_stress: latency_stats,
        reorg_depth_tested: cli.reorg_depth,
        reorg_initial_height: tip_before_reorg.height,
        reorg_final_height: tip_after_reorg.height,
        reorg_passed: true,
        mutual_close_signed,
        unilateral_force_close_signed: force_close_signed,
        fram_used_bytes: pstats.fram_used_bytes,
        fram_capacity_bytes: pstats.fram_capacity_bytes,
        nor_cold_bytes: pstats.nor_cold_bytes,
        fram_compactions: pstats.compaction_count,
        final_generation: pstats.generation,
        final_se_counter: pstats.se_counter,
        rss_before_kb: rss_before,
        rss_after_kb: rss_after,
        all_passed: true,
    };

    if let Some(parent) = cli.report_out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&cli.report_out, serde_json::to_string_pretty(&report)?)?;
    println!(
        "\n=== BENCHMARK COMPLETE: FRAM={}/{}B, NOR={}B, compactions={}, gen=se_counter={} (report: {}) ===",
        report.fram_used_bytes,
        report.fram_capacity_bytes,
        report.nor_cold_bytes,
        report.fram_compactions,
        report.final_generation,
        cli.report_out.display()
    );
    Ok(())
}
