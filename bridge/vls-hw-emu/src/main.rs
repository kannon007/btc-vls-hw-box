//! `vls-hw-emu`: Full-speed native hardware box emulator wrapping `@fw-core`'s exact
//! `SignerEngine`, `FramKvvPersister`, `HardwareApprover`, `ChainWatchdog`, and
//! `vls-hw-transport` Noise XK + 1 MiB VLS wire framing over TCP and/or Unix PTY serial.
//!
//! ZERO fake VLS mocks: runs 100% real upstream `vls-core`, `vls-protocol-signer`, and `txoo`
//! with file-backed 128 KiB FRAM, 8 MiB NOR Flash, and separate ATECC608B monotonic counter.

mod file_hal;

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use bitcoin::Network;
use clap::Parser;
use log::{error, info, warn};
use rand::rngs::OsRng;
use vls_hw_core::lightning_signer::node::NodeMonitor;
use vls_hw_core::{
    boot_signer_fail_closed, ApproverConfig, ButtonEvent, HaltReason, HardwarePolicyConfig,
    OperatingMode, SignerConfig, SignerEngine, WatchdogConfig,
};
use vls_hw_proxy::admin::{
    decode_32_hex, DeviceHealthReport, EmuControlCommand, EmuControlReply, NoisePairingConfig,
    PolicyReport,
};
use vls_hw_transport::{
    read_cleartext_request, write_cleartext_response, NoiseKeypair, NoiseStream, ResponseStatus,
    StdIoStream, WireRequest, WireResponse,
};

use file_hal::{
    ButtonController, ControllableButtonHal, ControllableModeSwitchHal, ControllableRtcClockHal,
    DefaultButtonPolicy, DisplayCapture, FileFramHal, FileNorFlashHal, FileSeCounterHal,
    OsEntropyHal, VirtualDisplayUi,
};

type EmuEngine = SignerEngine<
    FileFramHal,
    FileNorFlashHal,
    FileSeCounterHal,
    VirtualDisplayUi,
    ControllableButtonHal,
    ControllableModeSwitchHal,
    ControllableRtcClockHal,
    OsEntropyHal,
>;

#[derive(Parser, Debug)]
#[command(
    name = "vls-hw-emu",
    version,
    about = "Native BTC VLS Hardware Box emulator (exact vls-hw-core SignerEngine over Noise XK TCP/PTY)"
)]
struct Cli {
    /// Directory storing fram.bin, nor_flash.bin, atecc608b_se.json, and display_state.json
    #[arg(long, default_value = "./vls-emu-state")]
    state_dir: PathBuf,

    /// TCP listen address for Noise XK VLS transport
    #[arg(long, default_value = "127.0.0.1:7701")]
    listen: String,

    /// Optional local JSON-lines control socket address (set to empty string to disable)
    #[arg(long, default_value = "127.0.0.1:7702")]
    ctl_listen: String,

    /// Optional Unix PTY symlink path to expose COBS-CRC32 + Noise XK serial interface
    #[arg(long)]
    pty_link: Option<PathBuf>,

    /// Path to Noise XK pairing.json (containing device_secret_hex and host_pubkey_hex)
    #[arg(long)]
    pairing: Option<PathBuf>,

    /// Debug-only cleartext mode (disables Noise XK; never use in production)
    #[arg(long)]
    cleartext: bool,

    /// Bitcoin network (bitcoin|testnet|signet|regtest)
    #[arg(long, default_value = "regtest")]
    network: String,

    /// 32-byte deterministic seed hex (64 hex chars). If omitted, defaults to a test regtest seed.
    #[arg(long)]
    seed_hex: Option<String>,

    /// Initial hardware mode switch position (enforcing|recovery|setup)
    #[arg(long, default_value = "enforcing")]
    mode: String,

    /// Default virtual button response when no press is queued (reject|timeout|confirm)
    #[arg(long, default_value = "reject")]
    default_button: String,

    /// Initial allowlist entry (may be passed multiple times)
    #[arg(long)]
    allowlist: Vec<String>,

    /// Maximum single HTLC value in satoshis
    #[arg(long, default_value_t = 10_000_000)]
    max_htlc_sat: u64,

    /// Minimum CLTV delta in blocks
    #[arg(long, default_value_t = 40)]
    cltv_delta: u32,

    /// Maximum commitment feerate in sat/kw
    #[arg(long, default_value_t = 100_000)]
    max_feerate_per_kw: u32,

    /// Global daily L2 spend velocity limit in msat
    #[arg(long, default_value_t = 1_000_000_000)]
    velocity_limit_msat: u64,

    /// Fee daily velocity limit in msat
    #[arg(long, default_value_t = 500_000_000)]
    fee_velocity_limit_msat: u64,

    /// Auto-approve invoice threshold in msat
    #[arg(long, default_value_t = 50_000_000)]
    auto_invoice_max_msat: u64,

    /// Watchdog stale-block threshold in seconds (default 7200s = 2h)
    #[arg(long, default_value_t = 7200)]
    stale_block_secs: u64,
}

enum RuntimeSigner {
    Active(EmuEngine),
    BootHalted { reason: HaltReason },
}

struct SharedEmuState {
    signer: Mutex<RuntimeSigner>,
    network: Network,
    policy_cfg: HardwarePolicyConfig,
    approver_cfg: ApproverConfig,
    display: Arc<Mutex<DisplayCapture>>,
    buttons: Arc<Mutex<ButtonController>>,
    mode: Arc<Mutex<OperatingMode>>,
    rtc_offset_secs: Arc<Mutex<u64>>,
    requests_served: AtomicU64,
    shutdown: AtomicBool,
}

impl SharedEmuState {
    fn handle_wire(&self, req: WireRequest) -> WireResponse {
        self.requests_served.fetch_add(1, Ordering::Relaxed);
        let mut guard = self.signer.lock().unwrap();
        match &mut *guard {
            RuntimeSigner::Active(engine) => engine.handle_wire_request(req),
            RuntimeSigner::BootHalted { reason } => {
                WireResponse::error(req.sequence, ResponseStatus::HaltedRollback, &reason.to_string())
            }
        }
    }

    fn health_report(&self) -> DeviceHealthReport {
        let mode_str = format!("{:?}", *self.mode.lock().unwrap());
        let rtc_now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
            .saturating_add(*self.rtc_offset_secs.lock().unwrap());
        let active_alarm = self
            .display
            .lock()
            .unwrap()
            .last_alarm
            .as_ref()
            .map(|a| format!("{:?}", a));
        let requests_served = self.requests_served.load(Ordering::Relaxed);

        let guard = self.signer.lock().unwrap();
        match &*guard {
            RuntimeSigner::BootHalted { reason } => DeviceHealthReport {
                initialized: false,
                halted: true,
                halt_reason: Some(reason.to_string()),
                mode: mode_str,
                network: self.network.to_string(),
                node_id_hex: None,
                chain_height: 0,
                channel_count: 0,
                claimable_sats: 0,
                generation: 0,
                se_counter: 0,
                fram_used_bytes: 0,
                fram_capacity_bytes: file_hal::FRAM_CAPACITY_BYTES,
                nor_cold_bytes: 0,
                compaction_count: 0,
                active_alarm: active_alarm.or_else(|| Some(reason.to_string())),
                rtc_unix_secs: rtc_now,
                allowlist: Vec::new(),
                requests_served,
            },
            RuntimeSigner::Active(engine) => {
                let stats = engine.persister().stats();
                let (node_id_hex, chain_height, channel_count, claimable_sats, allowlist) =
                    if let Some(node) = engine.node() {
                        let bal = node.channel_balance();
                        let al = node.allowlist().unwrap_or_default();
                        (
                            Some(hex::encode(node.get_id().serialize())),
                            node.get_chain_height(),
                            bal.channel_count,
                            bal.claimable,
                            al,
                        )
                    } else {
                        (None, 0, 0, 0, Vec::new())
                    };
                DeviceHealthReport {
                    initialized: engine.is_initialized(),
                    halted: engine.is_halted(),
                    halt_reason: engine.halt_reason().map(|r| r.to_string()),
                    mode: mode_str,
                    network: self.network.to_string(),
                    node_id_hex,
                    chain_height,
                    channel_count,
                    claimable_sats,
                    generation: stats.generation,
                    se_counter: stats.se_counter,
                    fram_used_bytes: stats.fram_used_bytes,
                    fram_capacity_bytes: stats.fram_capacity_bytes,
                    nor_cold_bytes: stats.nor_cold_bytes,
                    compaction_count: stats.compaction_count,
                    active_alarm,
                    rtc_unix_secs: rtc_now,
                    allowlist,
                    requests_served,
                }
            }
        }
    }

    fn policy_report(&self) -> PolicyReport {
        let allowlist = {
            let guard = self.signer.lock().unwrap();
            match &*guard {
                RuntimeSigner::Active(engine) => engine
                    .node()
                    .and_then(|n| n.allowlist().ok())
                    .unwrap_or_default(),
                RuntimeSigner::BootHalted { .. } => Vec::new(),
            }
        };
        PolicyReport {
            enforce_balance: true,
            use_chain_state: true,
            max_channels: self.policy_cfg.max_channels,
            max_htlc_value_sat: self.policy_cfg.max_htlc_value_sat,
            cltv_delta: self.policy_cfg.cltv_delta,
            max_feerate_per_kw: self.policy_cfg.max_feerate_per_kw,
            global_velocity_limit_msat: self.policy_cfg.global_velocity_control.limit_msat,
            fee_velocity_limit_msat: self.policy_cfg.fee_velocity_control.limit_msat,
            auto_approve_invoice_max_msat: self.approver_cfg.auto_approve_invoice_max_msat,
            auto_approve_keysend_max_msat: self.approver_cfg.auto_approve_keysend_max_msat,
            approval_timeout_ms: self.approver_cfg.approval_timeout_ms,
            allowlist,
        }
    }

    fn handle_control(&self, cmd: EmuControlCommand) -> EmuControlReply {
        match cmd {
            EmuControlCommand::Health => EmuControlReply {
                ok: true,
                error: None,
                data: serde_json::to_value(self.health_report()).ok(),
            },
            EmuControlCommand::Policy => EmuControlReply {
                ok: true,
                error: None,
                data: serde_json::to_value(self.policy_report()).ok(),
            },
            EmuControlCommand::QueueButton { action } => {
                let evt = match action.to_ascii_lowercase().as_str() {
                    "confirm" => Some(ButtonEvent::Confirm),
                    "reject" => Some(ButtonEvent::Reject),
                    "up" => Some(ButtonEvent::Up),
                    "down" => Some(ButtonEvent::Down),
                    "timeout" | "none" => None,
                    other => {
                        return EmuControlReply {
                            ok: false,
                            error: Some(format!("unknown button action: {}", other)),
                            data: None,
                        };
                    }
                };
                self.buttons.lock().unwrap().queue.push_back(evt);
                EmuControlReply { ok: true, error: None, data: None }
            }
            EmuControlCommand::SetButtonPolicy { policy } => {
                let parsed = match policy.to_ascii_lowercase().as_str() {
                    "reject" => DefaultButtonPolicy::Reject,
                    "timeout" => DefaultButtonPolicy::Timeout,
                    "confirm" => DefaultButtonPolicy::Confirm,
                    other => {
                        return EmuControlReply {
                            ok: false,
                            error: Some(format!("unknown button policy: {}", other)),
                            data: None,
                        };
                    }
                };
                self.buttons.lock().unwrap().default_policy = parsed;
                EmuControlReply { ok: true, error: None, data: None }
            }
            EmuControlCommand::SetMode { mode } => {
                let parsed = match parse_mode(&mode) {
                    Ok(m) => m,
                    Err(e) => {
                        return EmuControlReply {
                            ok: false,
                            error: Some(e.to_string()),
                            data: None,
                        };
                    }
                };
                *self.mode.lock().unwrap() = parsed;
                EmuControlReply {
                    ok: true,
                    error: None,
                    data: Some(serde_json::json!({ "mode": format!("{:?}", parsed) })),
                }
            }
            EmuControlCommand::AdvanceRtc { delta_secs } => {
                let mut off = self.rtc_offset_secs.lock().unwrap();
                *off = off.saturating_add(delta_secs);
                EmuControlReply {
                    ok: true,
                    error: None,
                    data: Some(serde_json::json!({ "offset_secs": *off })),
                }
            }
            EmuControlCommand::TickWatchdog => {
                let guard = self.signer.lock().unwrap();
                match &*guard {
                    RuntimeSigner::Active(engine) => {
                        let alarm = engine.tick_watchdog();
                        EmuControlReply {
                            ok: true,
                            error: None,
                            data: Some(serde_json::json!({
                                "alarm": alarm.map(|a| format!("{:?}", a))
                            })),
                        }
                    }
                    RuntimeSigner::BootHalted { reason } => EmuControlReply {
                        ok: true,
                        error: None,
                        data: Some(serde_json::json!({ "alarm": reason.to_string() })),
                    },
                }
            }
            EmuControlCommand::AddAllowlist { entries } => {
                let guard = self.signer.lock().unwrap();
                match &*guard {
                    RuntimeSigner::Active(engine) => {
                        match engine.add_allowlist_with_physical_approval(&entries) {
                            Ok(approved) => EmuControlReply {
                                ok: true,
                                error: None,
                                data: Some(serde_json::json!({ "approved": approved })),
                            },
                            Err(e) => EmuControlReply { ok: false, error: Some(e), data: None },
                        }
                    }
                    RuntimeSigner::BootHalted { reason } => EmuControlReply {
                        ok: false,
                        error: Some(reason.to_string()),
                        data: None,
                    },
                }
            }
            EmuControlCommand::AuditLog => {
                let guard = self.signer.lock().unwrap();
                match &*guard {
                    RuntimeSigner::Active(engine) => {
                        let entries: Vec<_> = engine
                            .approver()
                            .audit_log()
                            .into_iter()
                            .map(|e| {
                                serde_json::json!({
                                    "timestamp_secs": e.timestamp_secs,
                                    "action": e.action,
                                    "decision": format!("{:?}", e.decision),
                                })
                            })
                            .collect();
                        EmuControlReply {
                            ok: true,
                            error: None,
                            data: Some(serde_json::json!({ "entries": entries })),
                        }
                    }
                    RuntimeSigner::BootHalted { reason } => EmuControlReply {
                        ok: true,
                        error: None,
                        data: Some(serde_json::json!({ "entries": [], "halted": reason.to_string() })),
                    },
                }
            }
            EmuControlCommand::Shutdown => {
                self.shutdown.store(true, Ordering::SeqCst);
                EmuControlReply { ok: true, error: None, data: None }
            }
        }
    }
}

fn parse_mode(s: &str) -> Result<OperatingMode> {
    match s.to_ascii_lowercase().as_str() {
        "enforcing" => Ok(OperatingMode::Enforcing),
        "recovery" => Ok(OperatingMode::Recovery),
        "setup" => Ok(OperatingMode::Setup),
        "fault_halt" | "fault" => Ok(OperatingMode::FaultHalt),
        other => bail!("invalid mode '{}'; expected enforcing|recovery|setup|fault_halt", other),
    }
}

fn parse_button_policy(s: &str) -> Result<DefaultButtonPolicy> {
    match s.to_ascii_lowercase().as_str() {
        "reject" => Ok(DefaultButtonPolicy::Reject),
        "timeout" => Ok(DefaultButtonPolicy::Timeout),
        "confirm" => Ok(DefaultButtonPolicy::Confirm),
        other => bail!("invalid default-button '{}'; expected reject|timeout|confirm", other),
    }
}

#[derive(Clone)]
struct ServerAuth {
    noise: Option<(NoiseKeypair, Vec<[u8; 32]>, Vec<u8>)>,
}

fn session_sas_code(h: &[u8; 32]) -> String {
    let num = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) % 1_000_000;
    format!("{:06}", num)
}

fn serve_tcp_connection(stream: TcpStream, state: Arc<SharedEmuState>, auth: ServerAuth) {
    stream.set_nodelay(true).ok();
    let peer = stream.peer_addr().ok();
    let io = StdIoStream::new(stream);
    if let Some((local_kp, authorized, prologue)) = auth.noise {
        let mut ns = match NoiseStream::handshake_responder(
            io,
            local_kp,
            authorized,
            &prologue,
            &mut OsRng,
        ) {
            Ok(ns) => {
                info!(
                    "vls-hw-emu accepted authenticated Noise XK TCP client {:?} (SAS={})",
                    peer,
                    session_sas_code(ns.session().handshake_hash())
                );
                ns
            }
            Err(e) => {
                warn!("Noise XK TCP handshake rejected {:?}: {}", peer, e);
                return;
            }
        };
        loop {
            match ns.recv_request() {
                Ok(req) => {
                    let resp = state.handle_wire(req);
                    if let Err(e) = ns.send_response(&resp) {
                        warn!("TCP send_response error: {}", e);
                        break;
                    }
                }
                Err(e) => {
                    info!("Noise XK TCP client {:?} closed: {}", peer, e);
                    break;
                }
            }
        }
    } else {
        let mut io = io;
        info!("vls-hw-emu accepted CLEARTEXT debug TCP client {:?}", peer);
        loop {
            match read_cleartext_request(&mut io) {
                Ok(req) => {
                    let resp = state.handle_wire(req);
                    if let Err(e) = write_cleartext_response(&mut io, &resp) {
                        warn!("cleartext TCP write error: {}", e);
                        break;
                    }
                }
                Err(e) => {
                    info!("cleartext TCP client {:?} closed: {}", peer, e);
                    break;
                }
            }
        }
    }
}

fn spawn_control_server(ctl_addr: String, state: Arc<SharedEmuState>) -> Result<()> {
    let listener = TcpListener::bind(&ctl_addr)
        .with_context(|| format!("failed to bind emulator control socket {}", ctl_addr))?;
    listener.set_nonblocking(true)?;
    info!("vls-hw-emu control socket listening on {}", ctl_addr);
    thread::spawn(move || {
        while !state.shutdown.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_ok() && !line.trim().is_empty() {
                        let reply = match serde_json::from_str::<EmuControlCommand>(line.trim()) {
                            Ok(cmd) => state.handle_control(cmd),
                            Err(e) => EmuControlReply {
                                ok: false,
                                error: Some(format!("invalid command JSON: {}", e)),
                                data: None,
                            },
                        };
                        let mut out = serde_json::to_string(&reply).unwrap_or_default();
                        out.push('\n');
                        let _ = stream.write_all(out.as_bytes());
                        let _ = stream.flush();
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(e) => {
                    warn!("control accept error: {}", e);
                    thread::sleep(Duration::from_millis(50));
                }
            }
        }
    });
    Ok(())
}

#[cfg(unix)]
fn spawn_pty_server(
    pty_link: PathBuf,
    state: Arc<SharedEmuState>,
    auth: ServerAuth,
) -> Result<()> {
    use nix::pty::openpty;
    use nix::sys::termios::{cfmakeraw, tcgetattr, tcsetattr, SetArg};
    use std::fs::File;
    use std::os::fd::IntoRawFd;
    use std::os::unix::fs::symlink;
    use std::os::unix::io::FromRawFd;
    use vls_hw_transport::CobsNoiseChannel;

    let pty = openpty(None, None).map_err(|e| anyhow!("openpty failed: {}", e))?;
    let slave_path = std::fs::read_link(format!("/proc/self/fd/{}", pty.slave.as_raw_fd()))
        .or_else(|_| {
            // Fallback via ttyname_r
            nix::unistd::ttyname(&pty.slave).map_err(std::io::Error::from)
        })
        .context("failed to resolve PTY slave device path")?;

    // Set both master and slave into raw mode
    for fd_ref in [&pty.master, &pty.slave] {
        if let Ok(mut t) = tcgetattr(fd_ref) {
            cfmakeraw(&mut t);
            let _ = tcsetattr(fd_ref, SetArg::TCSANOW, &t);
        }
    }

    if pty_link.exists() || pty_link.symlink_metadata().is_ok() {
        let _ = std::fs::remove_file(&pty_link);
    }
    if let Some(parent) = pty_link.parent() {
        std::fs::create_dir_all(parent)?;
    }
    symlink(&slave_path, &pty_link).with_context(|| {
        format!(
            "failed to symlink PTY slave {} -> {}",
            slave_path.display(),
            pty_link.display()
        )
    })?;
    info!(
        "vls-hw-emu COBS-CRC32 Serial PTY ready at {} -> {}",
        pty_link.display(),
        slave_path.display()
    );

    let master_file = unsafe { File::from_raw_fd(pty.master.into_raw_fd()) };
    // Close our reference to the slave end once the symlink is created so that when a serial
    // client disconnects, reads on the PTY master immediately observe EIO/EOF and reset the
    // Noise XK session cleanly for subsequent reconnections.
    drop(pty.slave);

    thread::spawn(move || {
        let master = master_file;
        while !state.shutdown.load(Ordering::SeqCst) {
            // Wait until a client opens the PTY slave and writes data (avoiding tight EIO spin).
            let mut pfd = nix::libc::pollfd {
                fd: master.as_raw_fd(),
                events: nix::libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { nix::libc::poll(&mut pfd, 1, 200) };
            if ready <= 0 || (pfd.revents & nix::libc::POLLIN) == 0 {
                continue;
            }
            let dup = match master.try_clone() {
                Ok(f) => f,
                Err(e) => {
                    error!("PTY master clone failed: {}", e);
                    break;
                }
            };
            let io = StdIoStream::new(dup);
            if let Some((ref local_kp, ref authorized, ref prologue)) = auth.noise {
                match CobsNoiseChannel::handshake_responder(
                    io,
                    local_kp.clone(),
                    authorized.clone(),
                    prologue,
                    &mut OsRng,
                ) {
                    Ok(mut ch) => {
                        info!(
                            "vls-hw-emu accepted Noise XK COBS-CRC32 Serial client (SAS={})",
                            session_sas_code(ch.session().handshake_hash())
                        );
                        loop {
                            match ch.recv_request() {
                                Ok(req) => {
                                    let resp = state.handle_wire(req);
                                    if let Err(e) = ch.send_response(&resp) {
                                        warn!("PTY send_response error: {}", e);
                                        break;
                                    }
                                }
                                Err(e) => {
                                    info!("PTY serial client session ended: {}", e);
                                    break;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        warn!("PTY Noise XK handshake failed: {}", e);
                        thread::sleep(Duration::from_millis(100));
                    }
                }
            } else {
                let mut io = io;
                loop {
                    match read_cleartext_request(&mut io) {
                        Ok(req) => {
                            let resp = state.handle_wire(req);
                            if let Err(e) = write_cleartext_response(&mut io, &resp) {
                                warn!("PTY cleartext write error: {}", e);
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&pty_link);
    });
    Ok(())
}

#[cfg(unix)]
use std::os::fd::AsRawFd;

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let cli = Cli::parse();

    let network = cli
        .network
        .parse::<Network>()
        .map_err(|_| anyhow!("unsupported network: {}", cli.network))?;
    let initial_mode = parse_mode(&cli.mode)?;
    let default_button = parse_button_policy(&cli.default_button)?;

    let seed = match cli.seed_hex {
        Some(ref hex_str) => decode_32_hex(hex_str, "seed_hex")?,
        None => [0x42u8; 32],
    };

    let auth = if cli.cleartext {
        warn!("vls-hw-emu starting in CLEARTEXT debug mode");
        ServerAuth { noise: None }
    } else {
        let p = cli.pairing.ok_or_else(|| {
            anyhow!("--pairing <FILE> required for Noise XK authentication (or --cleartext for debug)")
        })?;
        let cfg = NoisePairingConfig::load(&p)?;
        let device_kp = cfg.device_keypair()?;
        let host_pub = cfg.host_keypair()?.public_bytes();
        ServerAuth {
            noise: Some((device_kp, vec![host_pub], cfg.prologue_bytes().to_vec())),
        }
    };

    std::fs::create_dir_all(&cli.state_dir)?;
    let fram = FileFramHal::open_or_create(&cli.state_dir.join("fram.bin"))?;
    let nor = FileNorFlashHal::open_or_create(&cli.state_dir.join("nor_flash.bin"))?;
    let se = FileSeCounterHal::open_or_create(&cli.state_dir.join("atecc608b_se.json"))?;

    let display_capture = Arc::new(Mutex::new(DisplayCapture::default()));
    let display_ui = VirtualDisplayUi::new(
        Arc::clone(&display_capture),
        Some(cli.state_dir.join("display_state.json")),
    );

    let button_ctrl = Arc::new(Mutex::new(ButtonController {
        queue: Default::default(),
        default_policy: default_button,
    }));
    let buttons = ControllableButtonHal::new(Arc::clone(&button_ctrl));

    let mode_ctrl = Arc::new(Mutex::new(initial_mode));
    let mode_switch = ControllableModeSwitchHal::new(Arc::clone(&mode_ctrl));

    let rtc_offset = Arc::new(Mutex::new(0u64));
    let rtc_clock = ControllableRtcClockHal::new(Arc::clone(&rtc_offset));

    let mut signer_cfg = SignerConfig::new(network, seed, [0x11u8; 16]);
    signer_cfg.allowlist = cli.allowlist;
    signer_cfg.policy.max_htlc_value_sat = cli.max_htlc_sat;
    signer_cfg.policy.cltv_delta = cli.cltv_delta;
    signer_cfg.policy.max_feerate_per_kw = cli.max_feerate_per_kw;
    signer_cfg.policy.global_velocity_control.limit_msat = cli.velocity_limit_msat;
    signer_cfg.policy.fee_velocity_control.limit_msat = cli.fee_velocity_limit_msat;
    signer_cfg.approver.auto_approve_invoice_max_msat = cli.auto_invoice_max_msat;
    signer_cfg.watchdog = WatchdogConfig {
        stale_block_threshold_secs: cli.stale_block_secs,
        ..WatchdogConfig::default()
    };

    let policy_cfg = signer_cfg.policy.clone();
    let approver_cfg = signer_cfg.approver.clone();

    let runtime_signer = match boot_signer_fail_closed(
        signer_cfg,
        fram,
        nor,
        se,
        display_ui,
        buttons,
        mode_switch,
        rtc_clock,
        OsEntropyHal,
    ) {
        Ok(engine) => {
            let stats = engine.persister().stats();
            info!(
                "vls-hw-emu booted VERIFIED (network={}, mode={:?}, gen={}, se_counter={}, fram_used={}B)",
                network, initial_mode, stats.generation, stats.se_counter, stats.fram_used_bytes
            );
            RuntimeSigner::Active(engine)
        }
        Err((reason, _alarm_handle)) => {
            error!(
                "vls-hw-emu BOOT SECURITY HALT (anti-rollback/tamper): {} — refusing ALL signing requests!",
                reason
            );
            RuntimeSigner::BootHalted { reason }
        }
    };

    let state = Arc::new(SharedEmuState {
        signer: Mutex::new(runtime_signer),
        network,
        policy_cfg,
        approver_cfg,
        display: display_capture,
        buttons: button_ctrl,
        mode: mode_ctrl,
        rtc_offset_secs: rtc_offset,
        requests_served: AtomicU64::new(0),
        shutdown: AtomicBool::new(false),
    });

    let state_sig = Arc::clone(&state);
    let _ = ctrlc::set_handler(move || {
        warn!("vls-hw-emu received Ctrl-C, shutting down...");
        state_sig.shutdown.store(true, Ordering::SeqCst);
    });

    if !cli.ctl_listen.is_empty() {
        spawn_control_server(cli.ctl_listen.clone(), Arc::clone(&state))?;
    }

    #[cfg(unix)]
    if let Some(pty_link) = cli.pty_link {
        spawn_pty_server(pty_link, Arc::clone(&state), auth.clone())?;
    }

    let listener = TcpListener::bind(&cli.listen)
        .with_context(|| format!("failed to bind vls-hw-emu TCP listener {}", cli.listen))?;
    listener.set_nonblocking(true)?;
    info!("vls-hw-emu VLS transport listening on {}", cli.listen);

    while !state.shutdown.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let st = Arc::clone(&state);
                let au = auth.clone();
                thread::spawn(move || serve_tcp_connection(stream, st, au));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                warn!("TCP accept error: {}", e);
                thread::sleep(Duration::from_millis(50));
            }
        }
    }

    info!("vls-hw-emu exited cleanly.");
    Ok(())
}
