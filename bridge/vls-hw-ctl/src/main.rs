//! `vls-hw-ctl`: Operator administration CLI for BTC VLS Hardware Box.
//!
//! Capabilities:
//! - `pair`: Generate Noise XK static X25519 keys & out-of-band 6-digit SAS pairing bundle
//! - `health`: Query live Noise XK Ping RTT, NodeInfo, TipInfo, cryptographically verified
//!   SignedHeartbeat, and optional emulator/device telemetry
//! - `policy`: Inspect enforcing VLS policy limits, velocity caps, and on-chain allowlist
//! - `verify-fw`: Verify deterministic firmware `.elf` / `.bin` SHA-256 checksums against manifest
//! - `recovery-dry-run`: Validate destination address, device identity, chain height, and hardware
//!   mode switch state for a non-broadcasting Recovery Sweep dry-run

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use bitcoin::bip32::Xpub;
use bitcoin::{Address, Network};
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vls_hw_proxy::admin::{
    decode_32_hex, DeviceHealthReport, EmuControlCommand, EmuControlReply, NoisePairingConfig,
    PolicyReport,
};
use vls_hw_proxy::frontend::verify_signed_heartbeat;
use vls_hw_proxy::transport_client::{HardwareBoxClient, TransportAuth, TransportTarget};

#[derive(Parser, Debug)]
#[command(
    name = "vls-hw-ctl",
    version,
    about = "Operator CLI for BTC VLS Hardware Box (Noise XK pairing, health, policy, firmware SHA-256, recovery dry-run)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Generate Noise XK static keypair & pairing bundle with 6-digit SAS verification code
    Pair {
        /// Output path for pairing JSON file
        #[arg(long, default_value = "pairing.json")]
        output: PathBuf,
        /// Hardware box 32-byte static X25519 public key (64 hex chars). Required unless --sim-pair is set.
        #[arg(long)]
        device_pubkey: Option<String>,
        /// Generate BOTH host and device static keypairs for local simulation / emulator testing
        #[arg(long)]
        sim_pair: bool,
    },

    /// Inspect hardware box health, Noise XK Ping RTT, TipInfo, and SignedHeartbeat authenticity
    Health {
        /// Hardware box TCP address (e.g. 127.0.0.1:7701)
        #[arg(long)]
        tcp: Option<String>,
        /// Hardware box TCP serial-bridge address speaking COBS-CRC32 + Noise XK (QEMU/Renode)
        #[arg(long)]
        tcp_cobs: Option<String>,
        /// Hardware box Serial/PTY device path
        #[arg(long)]
        serial: Option<PathBuf>,
        /// Noise XK pairing.json path
        #[arg(long)]
        pairing: Option<PathBuf>,
        /// Debug-only cleartext mode (QEMU UART bench only)
        #[arg(long)]
        cleartext: bool,
        /// Optional emulator control socket (host:port) for detailed FRAM/SE/alarm telemetry
        #[arg(long)]
        ctl: Option<String>,
        /// Emit machine-readable JSON output
        #[arg(long)]
        json: bool,
    },

    /// Inspect active VLS policy limits, velocity caps, and on-chain allowlist
    Policy {
        /// Device/emulator control socket address (host:port)
        #[arg(long, default_value = "127.0.0.1:7702")]
        ctl: String,
        /// Emit machine-readable JSON output
        #[arg(long)]
        json: bool,
    },

    /// Verify deterministic firmware .elf and/or .bin SHA-256 checksums
    VerifyFw {
        /// Path to compiled firmware .bin image
        #[arg(long)]
        bin: PathBuf,
        /// Optional path to compiled firmware .elf image
        #[arg(long)]
        elf: Option<PathBuf>,
        /// Expected raw .bin SHA-256 hex digest
        #[arg(long)]
        expected_sha256: Option<String>,
        /// Path to reproducible build manifest JSON (`sim/reports/reproducible/*.manifest.json`)
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// Emit machine-readable JSON output
        #[arg(long)]
        json: bool,
    },

    /// Perform a non-broadcasting Recovery Sweep dry-run verification against the Hardware Box
    RecoveryDryRun {
        /// Destination Bitcoin address for recovery sweep
        #[arg(long)]
        dest: String,
        /// Sweep amount in satoshis
        #[arg(long)]
        amount_sats: u64,
        /// Bitcoin network (bitcoin|testnet|signet|regtest)
        #[arg(long, default_value = "regtest")]
        network: String,
        /// Hardware box TCP address
        #[arg(long)]
        tcp: Option<String>,
        /// Hardware box TCP serial-bridge address speaking COBS-CRC32 + Noise XK (QEMU/Renode)
        #[arg(long)]
        tcp_cobs: Option<String>,
        /// Hardware box Serial/PTY path
        #[arg(long)]
        serial: Option<PathBuf>,
        /// Noise XK pairing.json path
        #[arg(long)]
        pairing: Option<PathBuf>,
        /// Debug-only cleartext mode
        #[arg(long)]
        cleartext: bool,
        /// Optional emulator control socket for checking physical mode switch & allowlist
        #[arg(long)]
        ctl: Option<String>,
        /// Emit machine-readable JSON output
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Deserialize)]
struct ReproManifest {
    crate_name: Option<String>,
    #[serde(rename = "crate")]
    crate_field: Option<String>,
    elf_sha256: String,
    bin_sha256: String,
    bin_size_bytes: u64,
    reproducible_verified: bool,
}

#[derive(Debug, Serialize)]
struct HealthOutput {
    transport: String,
    noise_sas_code: Option<String>,
    ping_rtt_us: u128,
    node_id_hex: Option<String>,
    tip_height: Option<u32>,
    tip_hash: Option<String>,
    heartbeat_verified: Option<bool>,
    heartbeat_chain_height: Option<u32>,
    device_telemetry: Option<DeviceHealthReport>,
}

#[derive(Debug, Serialize)]
struct VerifyFwOutput {
    bin_path: String,
    bin_size_bytes: u64,
    bin_sha256: String,
    elf_sha256: Option<String>,
    expected_bin_sha256: Option<String>,
    expected_elf_sha256: Option<String>,
    matched: bool,
}

#[derive(Debug, Serialize)]
struct RecoveryDryRunOutput {
    dry_run: bool,
    broadcast: bool,
    network: String,
    destination: String,
    destination_valid_for_network: bool,
    destination_allowlisted: Option<bool>,
    amount_sats: u64,
    device_node_id_hex: Option<String>,
    device_chain_height: Option<u32>,
    device_mode: Option<String>,
    device_halted: Option<bool>,
    physical_confirm_required: bool,
    ready_for_recovery: bool,
    notes: Vec<String>,
}

fn sha256_file(path: &Path) -> Result<(String, u64)> {
    let bytes = fs::read(path)
        .with_context(|| format!("failed to read firmware artifact: {}", path.display()))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok((hex::encode(hasher.finalize()), bytes.len() as u64))
}

fn send_ctl(addr: &str, cmd: &EmuControlCommand) -> Result<EmuControlReply> {
    let mut stream = TcpStream::connect(addr)
        .with_context(|| format!("failed to connect to control socket {}", addr))?;
    let mut line = serde_json::to_string(cmd)?;
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    stream.flush()?;

    let mut reader = BufReader::new(stream);
    let mut resp_line = String::new();
    reader.read_line(&mut resp_line)?;
    let reply: EmuControlReply = serde_json::from_str(resp_line.trim())
        .with_context(|| format!("invalid control reply JSON: {}", resp_line.trim()))?;
    Ok(reply)
}

fn build_target_and_auth(
    tcp: Option<String>,
    tcp_cobs: Option<String>,
    serial: Option<PathBuf>,
    pairing: Option<PathBuf>,
    cleartext: bool,
) -> Result<(TransportTarget, TransportAuth, String)> {
    let (target, label) = if let Some(addr) = tcp_cobs {
        (TransportTarget::TcpCobs(addr.clone()), format!("tcp-cobs://{}", addr))
    } else if let Some(addr) = tcp {
        (TransportTarget::Tcp(addr.clone()), format!("tcp://{}", addr))
    } else if let Some(path) = serial {
        let lbl = format!("serial://{}", path.display());
        (TransportTarget::Serial(path), lbl)
    } else {
        let addr = "127.0.0.1:7701".to_string();
        (TransportTarget::Tcp(addr.clone()), format!("tcp://{}", addr))
    };

    let auth = if cleartext {
        TransportAuth::Cleartext
    } else {
        let p = pairing.ok_or_else(|| {
            anyhow!("--pairing <FILE> is required for Noise XK authentication (or pass --cleartext for debug bench)")
        })?;
        let cfg = NoisePairingConfig::load(&p)?;
        TransportAuth::NoiseXk {
            local_static: cfg.host_keypair()?,
            remote_static: cfg.device_pubkey()?,
            prologue: cfg.prologue_bytes().to_vec(),
        }
    };
    Ok((target, auth, label))
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let cli = Cli::parse();

    match cli.command {
        Commands::Pair { output, device_pubkey, sim_pair } => {
            let cfg = if sim_pair {
                NoisePairingConfig::generate_sim_pair()
            } else {
                let pub_hex = device_pubkey.ok_or_else(|| {
                    anyhow!("pass --device-pubkey <64-hex> or --sim-pair for local simulation")
                })?;
                let dev_pub = decode_32_hex(&pub_hex, "device_pubkey")?;
                NoisePairingConfig::generate_for_device(dev_pub)
            };
            cfg.save(&output)?;
            println!("Noise XK pairing bundle written to: {}", output.display());
            println!("  Host Static PubKey:   {}", cfg.host_pubkey_hex);
            println!("  Device Static PubKey: {}", cfg.device_pubkey_hex);
            println!("  Pairing SAS Code:     {} (verify on hardware screen!)", cfg.pairing_sas_code);
            Ok(())
        }

        Commands::Health { tcp, tcp_cobs, serial, pairing, cleartext, ctl, json } => {
            let (target, auth, label) = build_target_and_auth(tcp, tcp_cobs, serial, pairing, cleartext)?;
            let mut client = HardwareBoxClient::connect(&target, &auth)?;
            let rtt = client.ping(1, b"vls-hw-ctl-health")?;
            let sas = client.sas_code().map(str::to_string);

            // NodeInfo / TipInfo / Heartbeat succeed once HsmdInit has been performed; handle cleanly if pre-init.
            let mut node_id_hex = None;
            let mut tip_height = None;
            let mut tip_hash = None;
            let mut heartbeat_verified = None;
            let mut heartbeat_chain_height = None;

            if let Ok(ni) = client.node_info() {
                node_id_hex = Some(hex::encode(ni.node_id.0));
                if let Ok(xpub) = Xpub::decode(&ni.bip32.0) {
                    if let Ok(hb) = client.get_heartbeat() {
                        let valid = verify_signed_heartbeat(&hb, &xpub.public_key);
                        heartbeat_verified = Some(valid);
                        heartbeat_chain_height = Some(hb.heartbeat.chain_height);
                    }
                }
            }
            if let Ok(ti) = client.tip_info() {
                tip_height = Some(ti.height);
                tip_hash = Some(ti.block_hash.to_string());
            }

            let device_telemetry = if let Some(ctl_addr) = ctl {
                let rep = send_ctl(&ctl_addr, &EmuControlCommand::Health)?;
                if rep.ok {
                    rep.data.and_then(|v| serde_json::from_value::<DeviceHealthReport>(v).ok())
                } else {
                    None
                }
            } else {
                None
            };

            let out = HealthOutput {
                transport: label,
                noise_sas_code: sas,
                ping_rtt_us: rtt.as_micros(),
                node_id_hex,
                tip_height,
                tip_hash,
                heartbeat_verified,
                heartbeat_chain_height,
                device_telemetry,
            };

            if json {
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!("BTC VLS Hardware Box Health:");
                println!("  Transport:          {}", out.transport);
                println!("  Noise XK SAS:       {}", out.noise_sas_code.as_deref().unwrap_or("cleartext"));
                println!("  VLS Ping RTT:       {} us", out.ping_rtt_us);
                if let Some(ref nid) = out.node_id_hex {
                    println!("  Node ID:            {}", nid);
                }
                if let Some(h) = out.tip_height {
                    println!("  Chain Tip Height:   {} ({})", h, out.tip_hash.as_deref().unwrap_or(""));
                }
                if let Some(v) = out.heartbeat_verified {
                    println!(
                        "  Signed Heartbeat:   {} (height={:?})",
                        if v { "VALID_SCHNORR" } else { "INVALID" },
                        out.heartbeat_chain_height
                    );
                }
                if let Some(ref dt) = out.device_telemetry {
                    println!("  Hardware Mode:      {}", dt.mode);
                    println!("  Halted:             {} ({:?})", dt.halted, dt.halt_reason);
                    println!(
                        "  FRAM Storage:       {} / {} bytes (gen={}, se_counter={}, compactions={})",
                        dt.fram_used_bytes,
                        dt.fram_capacity_bytes,
                        dt.generation,
                        dt.se_counter,
                        dt.compaction_count
                    );
                    println!("  Active Alarm:       {:?}", dt.active_alarm);
                }
            }
            Ok(())
        }

        Commands::Policy { ctl, json } => {
            let rep = send_ctl(&ctl, &EmuControlCommand::Policy)?;
            if !rep.ok {
                bail!("control policy query failed: {:?}", rep.error);
            }
            let report: PolicyReport = serde_json::from_value(
                rep.data.ok_or_else(|| anyhow!("missing policy payload"))?,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("BTC VLS Hardware Box Active Policy:");
                println!("  enforce_balance:            {}", report.enforce_balance);
                println!("  use_chain_state:            {}", report.use_chain_state);
                println!("  max_channels:               {}", report.max_channels);
                println!("  max_htlc_value_sat:         {}", report.max_htlc_value_sat);
                println!("  cltv_delta:                 {} blocks", report.cltv_delta);
                println!("  max_feerate_per_kw:         {} sat/kw", report.max_feerate_per_kw);
                println!("  global_velocity_limit_msat: {}", report.global_velocity_limit_msat);
                println!("  fee_velocity_limit_msat:    {}", report.fee_velocity_limit_msat);
                println!("  auto_invoice_max_msat:      {}", report.auto_approve_invoice_max_msat);
                println!("  auto_keysend_max_msat:      {}", report.auto_approve_keysend_max_msat);
                println!("  physical_timeout_ms:        {} ms", report.approval_timeout_ms);
                println!("  allowlist ({}):", report.allowlist.len());
                for item in &report.allowlist {
                    println!("    - {}", item);
                }
            }
            Ok(())
        }

        Commands::VerifyFw { bin, elf, expected_sha256, manifest, json } => {
            let (bin_sha256, bin_size_bytes) = sha256_file(&bin)?;
            let elf_sha256 = match elf {
                Some(ref p) => Some(sha256_file(p)?.0),
                None => None,
            };

            let mut expected_bin = expected_sha256.map(|s| s.trim().to_ascii_lowercase());
            let mut expected_elf: Option<String> = None;

            if let Some(mpath) = manifest {
                let raw = fs::read_to_string(&mpath)
                    .with_context(|| format!("failed to read manifest {}", mpath.display()))?;
                let mf: ReproManifest = serde_json::from_str(&raw)?;
                if !mf.reproducible_verified {
                    bail!("manifest {} does not assert reproducible_verified=true", mpath.display());
                }
                let _ = (mf.crate_name, mf.crate_field, mf.bin_size_bytes);
                expected_bin = Some(mf.bin_sha256.to_ascii_lowercase());
                expected_elf = Some(mf.elf_sha256.to_ascii_lowercase());
            }

            let bin_ok = match &expected_bin {
                Some(exp) => exp == &bin_sha256,
                None => true,
            };
            let elf_ok = match (&elf_sha256, &expected_elf) {
                (Some(actual), Some(exp)) => actual == exp,
                _ => true,
            };
            let matched = bin_ok && elf_ok;

            let out = VerifyFwOutput {
                bin_path: bin.display().to_string(),
                bin_size_bytes,
                bin_sha256,
                elf_sha256,
                expected_bin_sha256: expected_bin,
                expected_elf_sha256: expected_elf,
                matched,
            };

            if json {
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!("Firmware Checksum Verification:");
                println!("  BIN file:   {} ({} bytes)", out.bin_path, out.bin_size_bytes);
                println!("  BIN SHA256: {}", out.bin_sha256);
                if let Some(ref es) = out.elf_sha256 {
                    println!("  ELF SHA256: {}", es);
                }
                println!("  Status:     {}", if out.matched { "MATCH_OK" } else { "MISMATCH" });
            }

            if !matched {
                bail!("firmware SHA-256 checksum verification FAILED");
            }
            Ok(())
        }

        Commands::RecoveryDryRun {
            dest,
            amount_sats,
            network,
            tcp,
            tcp_cobs,
            serial,
            pairing,
            cleartext,
            ctl,
            json,
        } => {
            let net = network
                .parse::<Network>()
                .map_err(|_| anyhow!("invalid Bitcoin network: {}", network))?;
            let parsed = dest
                .parse::<Address<bitcoin::address::NetworkUnchecked>>()
                .map_err(|e| anyhow!("invalid Bitcoin address '{}': {}", dest, e))?;
            let dest_valid_for_net = parsed.is_valid_for_network(net);

            let mut notes = Vec::new();
            if !dest_valid_for_net {
                notes.push(format!("Destination address '{}' is NOT valid for network {}", dest, net));
            }
            if amount_sats == 0 {
                notes.push("Sweep amount must be > 0 satoshis".to_string());
            }

            let mut device_node_id_hex = None;
            let mut device_chain_height = None;
            if tcp.is_some() || tcp_cobs.is_some() || serial.is_some() || pairing.is_some() || cleartext {
                let (target, auth, _) = build_target_and_auth(tcp, tcp_cobs, serial, pairing, cleartext)?;
                let mut client = HardwareBoxClient::connect(&target, &auth)?;
                let _ = client.ping(99, b"recovery-dry-run")?;
                if let Ok(ni) = client.node_info() {
                    device_node_id_hex = Some(hex::encode(ni.node_id.0));
                }
                if let Ok(ti) = client.tip_info() {
                    device_chain_height = Some(ti.height);
                }
            }

            let mut device_mode = None;
            let mut device_halted = None;
            let mut destination_allowlisted = None;
            if let Some(ctl_addr) = ctl {
                let rep = send_ctl(&ctl_addr, &EmuControlCommand::Health)?;
                if rep.ok {
                    if let Some(dt) =
                        rep.data.and_then(|v| serde_json::from_value::<DeviceHealthReport>(v).ok())
                    {
                        if dt.halted {
                            notes.push(format!(
                                "Device is HARD-HALTED ({:?}); signing refused until forensic recovery",
                                dt.halt_reason
                            ));
                        }
                        if dt.mode != "Recovery" {
                            notes.push(format!(
                                "Physical mode switch is currently '{}' (flip hardware switch to RECOVERY before live sweep)",
                                dt.mode
                            ));
                        }
                        destination_allowlisted =
                            Some(dt.allowlist.iter().any(|entry| entry.contains(&dest)));
                        device_mode = Some(dt.mode);
                        device_halted = Some(dt.halted);
                    }
                }
            }

            let physical_confirm_required = !destination_allowlisted.unwrap_or(false);
            if physical_confirm_required {
                notes.push(
                    "Destination is NOT in pre-approved allowlist: physical ST7789 screen review + CONFIRM button press will be required"
                        .to_string(),
                );
            }

            let ready = dest_valid_for_net
                && amount_sats > 0
                && !device_halted.unwrap_or(false);

            let out = RecoveryDryRunOutput {
                dry_run: true,
                broadcast: false,
                network: net.to_string(),
                destination: dest,
                destination_valid_for_network: dest_valid_for_net,
                destination_allowlisted,
                amount_sats,
                device_node_id_hex,
                device_chain_height,
                device_mode,
                device_halted,
                physical_confirm_required,
                ready_for_recovery: ready,
                notes,
            };

            if json {
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!("Recovery Sweep Dry-Run (NO transaction signed or broadcast):");
                println!("  Network:           {}", out.network);
                println!("  Destination:       {} (valid={})", out.destination, out.destination_valid_for_network);
                println!("  Amount:            {} sats", out.amount_sats);
                println!("  Device Mode:       {:?}", out.device_mode);
                println!("  Physical Confirm:  {}", out.physical_confirm_required);
                println!("  Ready:             {}", out.ready_for_recovery);
                for note in &out.notes {
                    println!("  Note: {}", note);
                }
            }

            if !dest_valid_for_net {
                bail!("recovery dry-run failed: destination invalid for network {}", net);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_pair_and_verify_fw_sha256() {
        let dir = TempDir::new().unwrap();
        let pair_path = dir.path().join("pairing.json");
        let cfg = NoisePairingConfig::generate_sim_pair();
        cfg.save(&pair_path).unwrap();
        let loaded = NoisePairingConfig::load(&pair_path).unwrap();
        assert_eq!(loaded.pairing_sas_code, cfg.pairing_sas_code);
        assert_eq!(loaded.device_pubkey().unwrap(), cfg.device_keypair().unwrap().public_bytes());

        let bin_path = dir.path().join("fw.bin");
        fs::write(&bin_path, b"deterministic-firmware-payload").unwrap();
        let (digest, len) = sha256_file(&bin_path).unwrap();
        assert_eq!(len, 30);
        assert_eq!(digest.len(), 64);
    }
}
