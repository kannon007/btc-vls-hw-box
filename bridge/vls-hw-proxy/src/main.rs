//! `vls-hw-proxy`: Drop-in Core Lightning (`CLN`) `hsmd` replacement binary and
//! Noise XK TCP/Serial host proxy for BTC VLS Hardware Box.
//!
//! Fixes upstream VLS issues `#575` (`clap v4` `get_flag("version")`), `#597` (1 MiB reply
//! buffer with zero 128 KiB panics), and `#596` (strictly bounded frame decoding).

use std::env;
use std::path::PathBuf;
#[cfg(unix)]
use std::sync::{Arc, Mutex};

#[cfg(not(unix))]
use anyhow::bail;
#[cfg(unix)]
use anyhow::Context;
use anyhow::{anyhow, Result};
#[cfg(unix)]
use bitcoin::Network;
use clap::{Arg, ArgAction, ArgMatches, Command};
#[cfg(unix)]
use log::{info, warn};
#[cfg(unix)]
use url::Url;
use vls_hw_proxy::admin::NoisePairingConfig;
#[cfg(unix)]
use vls_hw_proxy::frontend::start_vls_frontend;
#[cfg(unix)]
use vls_hw_proxy::transport_client::HardwareSignerPort;
use vls_hw_proxy::transport_client::{HardwareBoxClient, TransportAuth, TransportTarget};

const PROXY_VERSION: &str = concat!("vls-hw-proxy ", env!("CARGO_PKG_VERSION"));

fn make_clap_app() -> Command {
    Command::new("vls-hw-proxy")
        .about("Drop-in CLN hsmd replacement speaking Noise XK + 1 MiB VLS over Ethernet TCP or Serial")
        .disable_version_flag(true)
        .arg(
            Arg::new("version")
                .long("version")
                .action(ArgAction::SetTrue)
                .help("Print CLN-compatible hsmd version string (from VLS_CLN_VERSION) and exit"),
        )
        .arg(
            Arg::new("git-desc")
                .long("git-desc")
                .action(ArgAction::SetTrue)
                .help("Print proxy build identifier and exit"),
        )
        .arg(
            Arg::new("test-ping")
                .long("test-ping")
                .action(ArgAction::SetTrue)
                .help("Send a Noise XK authenticated VLS Ping/Pong round-trip test and exit"),
        )
        .arg(
            Arg::new("tcp")
                .long("tcp")
                .value_name("HOST:PORT")
                .action(ArgAction::Set)
                .help("Hardware box TCP address (env: VLS_HW_TCP)"),
        )
        .arg(
            Arg::new("tcp-cobs")
                .long("tcp-cobs")
                .value_name("HOST:PORT")
                .action(ArgAction::Set)
                .help("Hardware box TCP serial-bridge address speaking COBS-CRC32 + Noise XK (QEMU/Renode; env: VLS_HW_TCP_COBS)"),
        )
        .arg(
            Arg::new("serial")
                .long("serial")
                .value_name("DEVICE")
                .action(ArgAction::Set)
                .help("Hardware box USB/UART/PTY serial path (env: VLS_SERIAL_PORT)"),
        )
        .arg(
            Arg::new("pairing")
                .long("pairing")
                .value_name("FILE")
                .action(ArgAction::Set)
                .help("Path to Noise XK pairing.json (env: VLS_HW_PAIRING)"),
        )
        .arg(
            Arg::new("cleartext")
                .long("cleartext")
                .action(ArgAction::SetTrue)
                .help("Debug-only cleartext framed mode (QEMU UART bench only; env: VLS_HW_CLEARTEXT=1)"),
        )
        .arg(
            Arg::new("bitcoind-rpc")
                .long("bitcoind-rpc")
                .value_name("URL")
                .action(ArgAction::Set)
                .help("Bitcoin Core RPC URL for vls-frontend TXOO chain follower (env: BITCOIND_RPC_URL)"),
        )
        .arg(
            Arg::new("txoo-source-url")
                .long("txoo-source-url")
                .value_name("URL")
                .action(ArgAction::Set)
                .help("Optional TXOO oracle HTTP URL (env: TXOO_SOURCE_URL)"),
        )
        .arg(
            Arg::new("network")
                .long("network")
                .value_name("NET")
                .action(ArgAction::Set)
                .help("Bitcoin network: bitcoin|testnet|signet|regtest (env: VLS_NETWORK)"),
        )
        .arg(
            Arg::new("datadir")
                .long("datadir")
                .value_name("DIR")
                .action(ArgAction::Set)
                .default_value(".")
                .help("CLN / proxy working data directory"),
        )
        // Standard CLN hsmd compatibility flags passed by lightningd:
        .arg(
            Arg::new("dev-disconnect")
                .long("dev-disconnect")
                .action(ArgAction::SetTrue)
                .help("CLN compatibility flag (ignored)"),
        )
        .arg(
            Arg::new("developer")
                .long("developer")
                .action(ArgAction::SetTrue)
                .help("CLN compatibility flag (ignored; signer stays strictly enforcing)"),
        )
        .arg(
            Arg::new("log-io")
                .long("log-io")
                .action(ArgAction::SetTrue)
                .help("CLN compatibility flag (use RUST_LOG)"),
        )
        .arg(
            Arg::new("log-trace")
                .long("log-trace")
                .action(ArgAction::SetTrue)
                .help("CLN compatibility flag (use RUST_LOG)"),
        )
}

/// Handle CLN `--version` handshake using `get_flag("version")` (fixes upstream VLS issue #575!).
fn handle_hsmd_version(matches: &ArgMatches) -> Result<bool> {
    if matches.get_flag("version") {
        let ver = env::var("VLS_CLN_VERSION")
            .unwrap_or_else(|_| "v25.02.2".to_string());
        println!("{}", ver);
        Ok(true)
    } else {
        Ok(false)
    }
}

fn resolve_target(matches: &ArgMatches) -> Result<TransportTarget> {
    if let Some(tcp_cobs) = matches
        .get_one::<String>("tcp-cobs")
        .cloned()
        .or_else(|| env::var("VLS_HW_TCP_COBS").ok())
    {
        if !tcp_cobs.is_empty() {
            return Ok(TransportTarget::TcpCobs(tcp_cobs));
        }
    }
    if let Some(tcp) = matches.get_one::<String>("tcp").cloned().or_else(|| env::var("VLS_HW_TCP").ok()) {
        if !tcp.is_empty() {
            return Ok(TransportTarget::Tcp(tcp));
        }
    }
    if let Some(serial) =
        matches.get_one::<String>("serial").cloned().or_else(|| env::var("VLS_SERIAL_PORT").ok())
    {
        if !serial.is_empty() {
            return Ok(TransportTarget::Serial(PathBuf::from(serial)));
        }
    }
    Ok(TransportTarget::Tcp("127.0.0.1:7701".to_string()))
}

fn resolve_auth(matches: &ArgMatches) -> Result<TransportAuth> {
    let cleartext_env = env::var("VLS_HW_CLEARTEXT")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    if matches.get_flag("cleartext") || cleartext_env {
        return Ok(TransportAuth::Cleartext);
    }

    let pairing_path = matches
        .get_one::<String>("pairing")
        .cloned()
        .or_else(|| env::var("VLS_HW_PAIRING").ok())
        .map(PathBuf::from)
        .ok_or_else(|| {
            anyhow!(
                "Noise XK pairing file required: pass --pairing <FILE> or set VLS_HW_PAIRING (generate via `vls-hw-ctl pair`)"
            )
        })?;
    let pairing = NoisePairingConfig::load(&pairing_path)?;
    Ok(TransportAuth::NoiseXk {
        local_static: pairing.host_keypair()?,
        remote_static: pairing.device_pubkey()?,
        prologue: pairing.prologue_bytes().to_vec(),
    })
}

#[cfg(unix)]
fn resolve_network(matches: &ArgMatches) -> Result<Network> {
    let net_str = matches
        .get_one::<String>("network")
        .cloned()
        .or_else(|| env::var("VLS_NETWORK").ok())
        .unwrap_or_else(|| "regtest".to_string());
    net_str
        .parse::<Network>()
        .map_err(|_| anyhow!("unsupported Bitcoin network: {}", net_str))
}

fn main() -> Result<()> {
    // Capture parent fd 3 BEFORE opening any files or network sockets!
    #[cfg(unix)]
    let parent_fd = vls_hw_proxy::cln_hsmd::open_parent_fd();

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .target(env_logger::Target::Stderr)
        .init();

    let matches = make_clap_app().get_matches();

    // Fix for upstream VLS #575: ALWAYS use get_flag(), NEVER contains_id()!
    if matches.get_flag("git-desc") {
        println!("{}", PROXY_VERSION);
        return Ok(());
    }
    if handle_hsmd_version(&matches)? {
        return Ok(());
    }

    let target = resolve_target(&matches)?;
    let auth = resolve_auth(&matches)?;

    if matches.get_flag("test-ping") {
        let mut client = HardwareBoxClient::connect(&target, &auth)?;
        let payload = b"btc-vls-hw-box-ping-v1";
        let rtt = client.ping(42, payload)?;
        println!(
            "PING_OK target={:?} sas={} rtt_us={}",
            target,
            client.sas_code().unwrap_or("cleartext"),
            rtt.as_micros()
        );
        return Ok(());
    }

    #[cfg(not(unix))]
    {
        let _ = (target, auth);
        bail!("CLN hsmd fd-3 daemon mode requires Unix/WSL2; use --test-ping on Windows");
    }

    #[cfg(unix)]
    {
        use vls_hw_proxy::cln_hsmd::{ClnHsmdLoop, UnixConnection, UnixHsmdClient};

        let (shutdown_trigger, shutdown_signal) = triggered::trigger();
        let _ = ctrlc::set_handler(move || {
            warn!("vls-hw-proxy received signal, triggering graceful shutdown");
            shutdown_trigger.trigger();
        });

        let hw_client = Arc::new(Mutex::new(HardwareBoxClient::connect(&target, &auth)?));
        let network = resolve_network(&matches)?;
        let datadir = PathBuf::from(
            matches.get_one::<String>("datadir").map(String::as_str).unwrap_or("."),
        );

        let bitcoind_url_str = matches
            .get_one::<String>("bitcoind-rpc")
            .cloned()
            .or_else(|| env::var("BITCOIND_RPC_URL").ok());

        let _frontend_guard = if let Some(rpc_str) = bitcoind_url_str {
            let rpc_url = Url::parse(&rpc_str)
                .with_context(|| format!("invalid BITCOIND_RPC_URL: {}", rpc_str))?;
            let txoo_url = matches
                .get_one::<String>("txoo-source-url")
                .cloned()
                .or_else(|| env::var("TXOO_SOURCE_URL").ok())
                .map(|u| Url::parse(&u))
                .transpose()?;
            let signer_port = Arc::new(HardwareSignerPort::new(Arc::clone(&hw_client)));
            info!(
                "Starting vls-frontend TXOO chain follower + heartbeat monitor (network={}, rpc={})",
                network, rpc_url
            );
            let (front, rt) = start_vls_frontend(
                signer_port,
                network,
                datadir.join("txoo-cache"),
                rpc_url,
                txoo_url,
                shutdown_signal.clone(),
            )?;
            Some((front, rt))
        } else {
            warn!("BITCOIND_RPC_URL not set; running CLN hsmd proxy without embedded vls-frontend");
            None
        };

        let conn = UnixConnection::new(parent_fd);
        let client = UnixHsmdClient::new(conn);
        let mut hsmd_loop = ClnHsmdLoop::new_root(client, hw_client);
        hsmd_loop.run();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_issue_575_clap_v4_flags_default_false() {
        let matches = make_clap_app().try_get_matches_from(["vls-hw-proxy"]).unwrap();
        assert!(!matches.get_flag("version"));
        assert!(!matches.get_flag("git-desc"));
        assert!(!matches.get_flag("test-ping"));
        assert!(!matches.get_flag("cleartext"));
        assert!(!handle_hsmd_version(&matches).unwrap());
    }

    #[test]
    fn test_issue_575_clap_v4_explicit_version_flag() {
        let matches =
            make_clap_app().try_get_matches_from(["vls-hw-proxy", "--version"]).unwrap();
        assert!(matches.get_flag("version"));
        assert!(!matches.get_flag("test-ping"));
    }
}
