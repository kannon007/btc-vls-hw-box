use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use lightning_signer::bitcoin::bech32::Fe32;
use lightning_signer::bitcoin::blockdata::block::Header as BlockHeader;
use lightning_signer::bitcoin::consensus::deserialize;
use lightning_signer::bitcoin::secp256k1::PublicKey;
use lightning_signer::bitcoin::Network;
use lightning_signer::node::{Node, NodeMonitor, NodeServices};
use lightning_signer::persist::{Persist, SignerId};
use lightning_signer::prelude::{Arc, Mutex};
use lightning_signer::util::clock::Clock;
use txoo::proof::TxoProof;
use vls_hw_transport::{decode_vls_message_bounded, ResponseStatus, WireRequest, WireResponse};
use vls_protocol::model::{PubKey, Utxo};
use vls_protocol::msgs::{Message, DEFAULT_MAX_PROTOCOL_VERSION, MIN_PROTOCOL_VERSION};
use vls_protocol_signer::handler::{
    Error as HandlerError, Handler, HandlerBuilder, InitHandler, RootHandler,
};

use crate::approver::{
    build_enforcing_validator_factory, ApprovalContext, ApproverConfig, HardwareApprover,
    HardwarePolicyConfig,
};
use crate::hal::{
    ButtonInputHal, DashboardState, DisplayUiHal, EntropyHal, FramHal, HardwareClock,
    HardwareStartingTimeFactory, IndicatorState, ModeSwitchHal, NorFlashHal, OperatingMode,
    RtcClockHal, SeCounterHal, SecurityAlarm,
};
use crate::persist::{FramKvvPersister, HaltReason, FRAM_COMPACT_THRESHOLD_BYTES};
use crate::watchdog::{ChainWatchdog, WatchdogConfig};

/// Complete configuration for initializing a [`SignerEngine`].
#[derive(Debug, Clone)]
pub struct SignerConfig {
    /// Bitcoin network (`Bitcoin`, `Testnet`, `Signet`, `Regtest`).
    pub network: Network,
    /// 32-byte master node seed (unwrapped from ATECC608B / secure boot slot).
    pub seed: [u8; 32],
    /// Unique 16-byte signer identifier persisted into FRAM Superblocks.
    pub signer_id: SignerId,
    /// Initial on-chain / payee allowlist entries (only applied on genesis node creation).
    pub allowlist: Vec<String>,
    /// Initial monotonic clock floor in UNIX seconds (prevents VBAT-loss clock zeroing).
    pub initial_clock_floor_secs: u64,
    /// Strictly enforcing VLS SimplePolicy + VelocityControl + TXOO oracle config.
    pub policy: HardwarePolicyConfig,
    /// Physical button approval thresholds & timeout config.
    pub approver: ApproverConfig,
    /// Out-of-band chain stall / >= 25% hashrate-drop watchdog config.
    pub watchdog: WatchdogConfig,
    /// FRAM hot-log compaction threshold before spilling to encrypted NOR Flash.
    pub fram_compact_threshold: usize,
}

impl SignerConfig {
    /// Construct a production-safe default configuration for `network`.
    pub fn new(network: Network, seed: [u8; 32], signer_id: SignerId) -> Self {
        Self {
            network,
            seed,
            signer_id,
            allowlist: Vec::new(),
            initial_clock_floor_secs: 1_700_000_000,
            policy: HardwarePolicyConfig::default(),
            approver: ApproverConfig::default(),
            watchdog: WatchdogConfig::default(),
            fram_compact_threshold: FRAM_COMPACT_THRESHOLD_BYTES,
        }
    }
}

/// Bundle of all hardware board peripherals passed into [`SignerEngine::new`].
pub struct SignerHardware<
    F: FramHal,
    N: NorFlashHal,
    S: SeCounterHal,
    D: DisplayUiHal,
    B: ButtonInputHal,
    M: ModeSwitchHal,
    R: RtcClockHal,
    E: EntropyHal,
> {
    pub fram: F,
    pub nor_flash: N,
    pub se_counter: S,
    pub display_ui: D,
    pub buttons: B,
    pub mode_switch: M,
    pub rtc_clock: R,
    pub entropy: E,
}

enum EnginePhase {
    Init(InitHandler),
    Running(RootHandler),
    Halted(HaltReason),
}

/// Real VLS hardware signer driver wrapping `InitHandler`, `RootHandler`, and `ChannelHandler`
/// with strict `enter() -> handle() -> prepare() -> commit()` atomic persistence, hardware
/// anti-rollback checking, physical-presence gating, and out-of-band Sybil watchdog alarms.
pub struct SignerEngine<
    F: FramHal,
    N: NorFlashHal,
    S: SeCounterHal,
    D: DisplayUiHal,
    B: ButtonInputHal,
    M: ModeSwitchHal,
    R: RtcClockHal,
    E: EntropyHal,
> {
    phase: EnginePhase,
    persister: Arc<FramKvvPersister<F, N, S>>,
    approver: Arc<HardwareApprover<D, B, M, R>>,
    clock: Arc<HardwareClock<R>>,
    watchdog: Mutex<ChainWatchdog>,
    _entropy_marker: core::marker::PhantomData<E>,
}

impl<
        F: FramHal + 'static,
        N: NorFlashHal + 'static,
        S: SeCounterHal + 'static,
        D: DisplayUiHal + 'static,
        B: ButtonInputHal + 'static,
        M: ModeSwitchHal + 'static,
        R: RtcClockHal + 'static,
        E: EntropyHal + 'static,
    > SignerEngine<F, N, S, D, B, M, R, E>
{
    /// Boot the hardware signer engine from FRAM/NOR/SE storage.
    ///
    /// If FRAM/NOR/SE boot verification detects rollback or tampering, `SignerEngine` boots
    /// safely into permanent `Halted` mode (NEVER panicking!), renders a red alarm screen + buzzer,
    /// and refuses 100% of signing operations while returning structured `HaltedRollback` diagnostics.
    pub fn new(config: SignerConfig, hw: SignerHardware<F, N, S, D, B, M, R, E>) -> Self {
        let clock = Arc::new(HardwareClock::new(hw.rtc_clock, config.initial_clock_floor_secs));
        let now_secs = clock.now().as_secs();

        let persister = Arc::new(FramKvvPersister::open_or_halt(
            hw.fram,
            hw.nor_flash,
            hw.se_counter,
            config.signer_id,
            config.fram_compact_threshold,
        ));

        Self::from_verified_persister(
            config,
            persister,
            clock,
            now_secs,
            hw.display_ui,
            hw.buttons,
            hw.mode_switch,
            hw.entropy,
        )
    }

    /// Boot the signer cleanly from an already-constructed `Arc<FramKvvPersister>` (supports BOTH
    /// verified normal boot and pre-halted boot without panicking on rollback!).
    #[allow(clippy::too_many_arguments)]
    pub fn from_verified_persister(
        config: SignerConfig,
        persister: Arc<FramKvvPersister<F, N, S>>,
        clock: Arc<HardwareClock<R>>,
        now_secs: u64,
        display_ui: D,
        buttons: B,
        mode_switch: M,
        entropy: E,
    ) -> Self {
        let halted_flag = persister.halted_flag();
        let approver = Arc::new(HardwareApprover::new(
            config.network,
            config.approver,
            display_ui,
            buttons,
            mode_switch,
            Arc::clone(&clock),
            halted_flag,
        ));

        if let Some(reason) = persister.halt_reason() {
            let alarm = halt_reason_to_alarm(&reason);
            approver.render_alarm(&alarm, IndicatorState::HaltedRedBuzzer);
            return Self {
                phase: EnginePhase::Halted(reason),
                persister,
                approver,
                clock,
                watchdog: Mutex::new(ChainWatchdog::new(config.watchdog, 0, now_secs)),
                _entropy_marker: core::marker::PhantomData,
            };
        }

        let validator_factory = build_enforcing_validator_factory(config.network, &config.policy);
        let starting_time_factory = Arc::new(HardwareStartingTimeFactory::new(entropy));
        let services = NodeServices {
            validator_factory,
            starting_time_factory,
            persister: persister.clone(),
            clock: clock.clone(),
            trusted_oracle_pubkeys: config.policy.trusted_oracle_pubkeys.clone(),
        };

        let init_handler = HandlerBuilder::new(config.network, 0, services, config.seed)
            .allowlist(config.allowlist)
            .approver(approver.clone())
            .build()
            .expect("VLS HandlerBuilder::build failed");

        let initial_height = init_handler.node().get_chain_height();
        let tip_time = init_handler.node().get_tracker().tip().0.time as u64;
        clock.advance_chain_tip_floor(tip_time);

        let watchdog = ChainWatchdog::new(config.watchdog, initial_height, now_secs);
        let engine = Self {
            phase: EnginePhase::Init(init_handler),
            persister,
            approver,
            clock,
            watchdog: Mutex::new(watchdog),
            _entropy_marker: core::marker::PhantomData,
        };
        engine.refresh_dashboard("Booted");
        engine
    }

    /// Returns `true` if anti-rollback or tamper detection permanently halted this engine.
    pub fn is_halted(&self) -> bool {
        matches!(self.phase, EnginePhase::Halted(_)) || self.persister.is_halted()
    }

    /// Return the exact halt reason if halted.
    pub fn halt_reason(&self) -> Option<HaltReason> {
        if let EnginePhase::Halted(ref r) = self.phase {
            return Some(r.clone());
        }
        self.persister.halt_reason()
    }

    /// Returns `true` once `HsmdInit` / `HsmdInit2` completed and `RootHandler` is active.
    pub fn is_initialized(&self) -> bool {
        matches!(self.phase, EnginePhase::Running(_))
    }

    /// Access the active upstream VLS [`Node`], or `None` when permanently halted.
    pub fn node(&self) -> Option<&Arc<Node>> {
        match &self.phase {
            EnginePhase::Init(h) => Some(h.node()),
            EnginePhase::Running(h) => Some(h.node()),
            EnginePhase::Halted(_) => None,
        }
    }

    /// Access the hardware persister.
    pub fn persister(&self) -> &Arc<FramKvvPersister<F, N, S>> {
        &self.persister
    }

    /// Access the hardware UI/button approver.
    pub fn approver(&self) -> &Arc<HardwareApprover<D, B, M, R>> {
        &self.approver
    }

    /// Access the monotonic hardware RTC clock.
    pub fn clock(&self) -> &Arc<HardwareClock<R>> {
        &self.clock
    }

    /// Periodic watchdog tick (called from main event loop / timer interrupt).
    ///
    /// Checks stalled blocks and >= 25% hashrate drop against VBAT RTC time and updates
    /// screen/LED/buzzer immediately if a Sybil/eclipse alarm triggers.
    pub fn tick_watchdog(&self) -> Option<SecurityAlarm> {
        if let Some(reason) = self.halt_reason() {
            let alarm = halt_reason_to_alarm(&reason);
            self.approver.render_alarm(&alarm, IndicatorState::HaltedRedBuzzer);
            return Some(alarm);
        }
        let now_secs = self.clock.now().as_secs();
        let alarm = self.watchdog.lock().unwrap().evaluate(now_secs);
        if let Some(ref a) = alarm {
            self.approver.render_alarm(a, IndicatorState::AlarmRed);
        }
        alarm
    }

    /// Add entries to the VLS on-chain/payee allowlist ONLY after physical Confirm button approval
    /// and atomic FRAM/SE persistence commit.
    pub fn add_allowlist_with_physical_approval(
        &self,
        entries: &[String],
    ) -> Result<bool, String> {
        if let Some(reason) = self.halt_reason() {
            return Err(format!("SIGNER HALTED: {}", reason));
        }
        if let Err(reason) = self.persister.verify_runtime_counter() {
            let alarm = halt_reason_to_alarm(&reason);
            self.approver.render_alarm(&alarm, IndicatorState::HaltedRedBuzzer);
            return Err(format!("SIGNER HALTED: {}", reason));
        }
        let summary = format!("Add {} allowlist entries", entries.len());
        if !self.approver.approve_policy_change(&summary) {
            return Ok(false);
        }
        let node = self.node().ok_or_else(|| "node unavailable".to_string())?;
        self.persister.enter().map_err(|e| e.to_string())?;
        let res = node.add_allowlist(entries);
        let _muts = self.persister.prepare();
        match res {
            Ok(()) => {
                if let Err(commit_err) = self.persister.commit() {
                    let reason = self.persister.halt_reason().unwrap_or_else(|| {
                        HaltReason::HardwareFault(format!(
                            "allowlist commit failed; RAM/FRAM diverged: {}",
                            commit_err
                        ))
                    });
                    self.persister.force_halt(reason.clone());
                    let alarm = halt_reason_to_alarm(&reason);
                    self.approver.render_alarm(&alarm, IndicatorState::HaltedRedBuzzer);
                    return Err(format!("SIGNER HALTED: {}", reason));
                }
                self.refresh_dashboard("Allowlist updated");
                Ok(true)
            }
            Err(e) => {
                self.persister.abort_transaction();
                Err(e.to_string())
            }
        }
    }

    /// Process one framed [`WireRequest`] through the real VLS protocol handler with strict
    /// anti-rollback verification, mode-switch gating, panic-free pre-validation (fixing #488),
    /// and atomic `enter() -> handle() -> prepare() -> commit()` persistence.
    pub fn handle_wire_request(&mut self, req: WireRequest) -> WireResponse {
        let seq = req.sequence;

        // 1. Hard-halt & runtime SE anti-rollback gate BEFORE touching VLS!
        if let Some(reason) = self.halt_reason() {
            let alarm = halt_reason_to_alarm(&reason);
            self.approver.render_alarm(&alarm, IndicatorState::HaltedRedBuzzer);
            return WireResponse::error(seq, ResponseStatus::HaltedRollback, &reason.to_string());
        }
        if let Err(reason) = self.persister.verify_runtime_counter() {
            let alarm = halt_reason_to_alarm(&reason);
            self.approver.render_alarm(&alarm, IndicatorState::HaltedRedBuzzer);
            self.phase = EnginePhase::Halted(reason.clone());
            return WireResponse::error(seq, ResponseStatus::HaltedRollback, &reason.to_string());
        }

        // 2. Bounded decode (supports up to 1 MiB frames, fixing #597 & mitigating #596).
        let msg = match decode_vls_message_bounded(&req.payload) {
            Ok(m) => m,
            Err(e) => {
                return WireResponse::error(seq, ResponseStatus::ProtocolError, &e.to_string());
            }
        };

        // 3. Physical mode switch check: FaultHalt hard-halts, Setup mode refuses all signing.
        let mode = self.approver.current_mode();
        if mode == OperatingMode::FaultHalt {
            let alarm = SecurityAlarm::TamperDetected {
                reason: "mode switch hardware fault/short (MODE_REC_N=0, MODE_SETUP_N=0)"
                    .to_string(),
            };
            self.approver.render_alarm(&alarm, IndicatorState::HaltedRedBuzzer);
            return WireResponse::error(
                seq,
                ResponseStatus::HaltedRollback,
                "SIGNER HALTED: hardware mode switch short/tamper detected",
            );
        }
        if mode == OperatingMode::Setup && !is_setup_mode_allowed(&msg) {
            return WireResponse::error(
                seq,
                ResponseStatus::ModeRestricted,
                "physical switch is in SETUP mode; signing disabled",
            );
        }

        // 4. Pre-validate panic-prone upstream paths & attach UI approval context.
        if let Err(err_msg) = prevalidate_message(&msg) {
            return WireResponse::error(seq, ResponseStatus::ProtocolError, &err_msg);
        }

        let msg_name = msg.inner().name();
        let add_block_header_ts = extract_add_block_timestamp(&msg);
        let is_heartbeat = matches!(msg, Message::GetHeartbeat(_));

        match &msg {
            Message::SignAnchorspend(m) => {
                self.approver.set_pending_context(ApprovalContext::AnchorSpend {
                    dbid: m.dbid,
                    peer_id: m.peer_id.0,
                });
            }
            Message::SignWithdrawal(_) | Message::SignHtlcTxMingle(_) => {
                self.approver.set_pending_context(ApprovalContext::OnchainSweep);
            }
            _ => {
                self.approver.clear_pending_context();
            }
        }

        // 5. Execute real VLS handler under atomic enter -> handle -> prepare -> commit!
        if let Err(e) = self.persister.enter() {
            self.approver.clear_pending_context();
            return WireResponse::error(seq, ResponseStatus::HaltedRollback, &e.to_string());
        }

        let handle_result = self.dispatch_message(req.dbid, PubKey(req.peer_id), msg);
        self.approver.clear_pending_context();

        let staged_mutations = self.persister.prepare();

        match handle_result {
            Ok(reply_bytes) => {
                // Commit staged mutations durably BEFORE releasing any signature bytes!
                // On ANY commit failure after a successful handler call, in-memory VLS Node state
                // may have diverged from FRAM/SE storage -> HARD-HALT immediately to force clean reboot!
                if let Err(commit_err) = self.persister.commit() {
                    let reason = self.persister.halt_reason().unwrap_or_else(|| {
                        HaltReason::HardwareFault(format!(
                            "commit failed after handler mutation; RAM/FRAM diverged: {}",
                            commit_err
                        ))
                    });
                    self.persister.force_halt(reason.clone());
                    let alarm = halt_reason_to_alarm(&reason);
                    self.approver.render_alarm(&alarm, IndicatorState::HaltedRedBuzzer);
                    self.phase = EnginePhase::Halted(reason.clone());
                    return WireResponse::error(
                        seq,
                        ResponseStatus::HaltedRollback,
                        &reason.to_string(),
                    );
                }

                // Update monotonic clock floor & Sybil watchdog on chain/heartbeat events.
                if let Some(header_ts) = add_block_header_ts {
                    self.clock.advance_chain_tip_floor(header_ts);
                    let now_secs = self.clock.now().as_secs();
                    let height = self.node().map(|n| n.get_chain_height()).unwrap_or(0);
                    if let Some(alarm) =
                        self.watchdog.lock().unwrap().on_block_added(height, header_ts, now_secs)
                    {
                        self.approver.render_alarm(&alarm, IndicatorState::AlarmRed);
                    }
                } else if is_heartbeat {
                    let now_secs = self.clock.now().as_secs();
                    let height = self.node().map(|n| n.get_chain_height()).unwrap_or(0);
                    if let Some(alarm) =
                        self.watchdog.lock().unwrap().on_heartbeat(height, now_secs)
                    {
                        self.approver.render_alarm(&alarm, IndicatorState::AlarmRed);
                    }
                }

                self.refresh_dashboard(msg_name);
                WireResponse::ok(seq, reply_bytes)
            }
            Err((status, err_text)) => {
                // Critical atomic invariant: discard ALL staged mutations on handler failure so
                // stranded mutations can NEVER corrupt FRAM or advance SE counter!
                if !staged_mutations.is_empty() {
                    log::warn!(
                        "discarding {} staged mutations after rejected {}",
                        staged_mutations.len(),
                        msg_name
                    );
                }
                self.persister.abort_transaction();
                WireResponse::error(seq, status, &err_text)
            }
        }
    }

    fn dispatch_message(
        &mut self,
        dbid: u64,
        peer_id: PubKey,
        msg: Message,
    ) -> Result<Vec<u8>, (ResponseStatus, String)> {
        match &mut self.phase {
            EnginePhase::Halted(reason) => {
                Err((ResponseStatus::HaltedRollback, reason.to_string()))
            }
            EnginePhase::Init(init) => {
                if dbid > 0 {
                    return Err((
                        ResponseStatus::ProtocolError,
                        "channel request (dbid > 0) received before HsmdInit".to_string(),
                    ));
                }
                if !is_init_phase_message(&msg) {
                    return Err((
                        ResponseStatus::ProtocolError,
                        format!("message {} not permitted before HsmdInit", msg.inner().name()),
                    ));
                }
                let (is_done, maybe_reply) = init.handle(msg).map_err(map_handler_error)?;
                let reply_bytes = maybe_reply.map(|r| r.as_vec()).unwrap_or_default();
                if is_done {
                    // Transition cleanly from InitHandler -> RootHandler.
                    let placeholder = EnginePhase::Halted(HaltReason::HardwareFault(
                        "transition placeholder".to_string(),
                    ));
                    let old_phase = core::mem::replace(&mut self.phase, placeholder);
                    if let EnginePhase::Init(completed_init) = old_phase {
                        let root: RootHandler = completed_init.into();
                        self.phase = EnginePhase::Running(root);
                    }
                }
                Ok(reply_bytes)
            }
            EnginePhase::Running(root) => {
                if matches!(msg, Message::HsmdInit(_) | Message::HsmdInit2(_)) {
                    return Err((
                        ResponseStatus::ProtocolError,
                        "HsmdInit received after signer already initialized".to_string(),
                    ));
                }
                let reply = if dbid > 0 {
                    let chan_handler = root.for_new_client(0, peer_id, dbid);
                    chan_handler.handle(msg).map_err(map_handler_error)?
                } else {
                    root.handle(msg).map_err(map_handler_error)?
                };
                Ok(reply.as_vec())
            }
        }
    }

    fn refresh_dashboard(&self, last_action: &str) {
        if self.is_halted() {
            return;
        }
        let Some(node) = self.node() else {
            return;
        };
        let bal = node.channel_balance();
        let stats = self.persister.stats();
        let active_alarm = self.watchdog.lock().unwrap().active_alarm().cloned();
        let state = DashboardState {
            mode: self.approver.current_mode(),
            chain_height: node.get_chain_height(),
            channel_count: bal.channel_count,
            claimable_sats: bal.claimable,
            offered_htlc_count: bal.offered_htlc_count,
            offered_htlc_sats: bal.offered_htlc,
            received_htlc_count: bal.received_htlc_count,
            received_htlc_sats: bal.received_htlc,
            generation: stats.generation,
            fram_used_bytes: stats.fram_used_bytes,
            fram_capacity_bytes: stats.fram_capacity_bytes,
            active_alarm,
            last_action: last_action.to_string(),
        };
        self.approver.render_dashboard(&state);
    }
}

fn halt_reason_to_alarm(reason: &HaltReason) -> SecurityAlarm {
    match reason {
        HaltReason::RollbackDetected { stored_gen, se_counter } => SecurityAlarm::RollbackDetected {
            stored_gen: *stored_gen,
            se_counter: *se_counter,
        },
        other => SecurityAlarm::TamperDetected { reason: other.to_string() },
    }
}

fn is_setup_mode_allowed(msg: &Message) -> bool {
    matches!(
        msg,
        Message::Ping(_)
            | Message::NodeInfo(_)
            | Message::TipInfo(_)
            | Message::GetHeartbeat(_)
            | Message::HsmdInit(_)
            | Message::HsmdInit2(_)
    )
}

fn is_init_phase_message(msg: &Message) -> bool {
    matches!(msg, Message::Ping(_) | Message::HsmdInit(_) | Message::HsmdInit2(_))
}

/// Pre-validate ALL host-controlled panic-prone paths in upstream `vls-protocol-signer`
/// (including `SignAnchorspend` / #488, `SignSpliceTx`, malformed UTF-8/pubkeys/headers/PSBTs)
/// so a compromised host can NEVER panic-crash the bare-metal STM32H7 firmware!
fn prevalidate_message(msg: &Message) -> Result<(), String> {
    match msg {
        Message::Ping(m) => {
            core::str::from_utf8(&m.message.0)
                .map_err(|_| "Ping message is not valid UTF-8".to_string())?;
            Ok(())
        }
        Message::HsmdInit(m) => {
            if m.hsm_wire_min_version > DEFAULT_MAX_PROTOCOL_VERSION {
                return Err(format!(
                    "HsmdInit min wire version {} exceeds supported max {}",
                    m.hsm_wire_min_version, DEFAULT_MAX_PROTOCOL_VERSION
                ));
            }
            if m.hsm_wire_max_version < MIN_PROTOCOL_VERSION {
                return Err(format!(
                    "HsmdInit max wire version {} below supported min {}",
                    m.hsm_wire_max_version, MIN_PROTOCOL_VERSION
                ));
            }
            Ok(())
        }
        Message::Ecdh(m) => {
            PublicKey::from_slice(&m.point.0)
                .map_err(|_| "Ecdh point is not a valid secp256k1 pubkey".to_string())?;
            Ok(())
        }
        Message::SignInvoice(m) => {
            core::str::from_utf8(&m.hrp.0)
                .map_err(|_| "SignInvoice hrp is not valid UTF-8".to_string())?;
            for (idx, &b) in m.u5bytes.0.iter().enumerate() {
                Fe32::try_from(b).map_err(|_| {
                    format!("SignInvoice u5bytes[{}] = {} is not valid bech32 5-bit value", idx, b)
                })?;
            }
            Ok(())
        }
        Message::SignNodeAnnouncement(m) => {
            if m.announcement.0.len() < 66 {
                return Err("SignNodeAnnouncement payload shorter than 66-byte header".to_string());
            }
            Ok(())
        }
        Message::SignChannelUpdate(m) => {
            if m.update.0.len() < 66 {
                return Err("SignChannelUpdate payload shorter than 66-byte header".to_string());
            }
            Ok(())
        }
        Message::AddBlock(m) => {
            deserialize::<BlockHeader>(m.header.0.as_slice())
                .map_err(|_| "AddBlock header failed consensus decode".to_string())?;
            if m.unspent_proof.is_none() {
                return Err("AddBlock missing unspent_proof".to_string());
            }
            Ok(())
        }
        Message::RemoveBlock(m) => {
            let Some(ref proof) = m.unspent_proof else {
                return Err("RemoveBlock missing unspent_proof".to_string());
            };
            deserialize::<TxoProof>(proof.0.as_slice())
                .map_err(|_| "RemoveBlock unspent_proof failed consensus decode".to_string())?;
            Ok(())
        }
        Message::SignSpliceTx(_) => {
            Err("SignSpliceTx is not supported by this hardware signer".to_string())
        }
        Message::SignAnchorspend(m) => {
            validate_psbt_for_signing(m.psbt.0.psbt(), &m.utxos.0)
        }
        Message::SignWithdrawal(m) => {
            validate_psbt_for_signing(m.psbt.0.psbt(), &m.utxos.0)
        }
        Message::SignHtlcTxMingle(m) => {
            validate_psbt_for_signing(m.psbt.0.psbt(), &m.utxos.0)
        }
        Message::SignCommitmentTx(m) => validate_psbt_outputs(&m.psbt.0.inner),
        _ => Ok(()),
    }
}

fn validate_psbt_for_signing(
    psbt: &lightning_signer::bitcoin::psbt::Psbt,
    utxos: &[Utxo],
) -> Result<(), String> {
    if psbt.inputs.len() != psbt.unsigned_tx.input.len() {
        return Err("PSBT input count does not match unsigned_tx".to_string());
    }
    for (idx, (psbt_in, tx_in)) in
        psbt.inputs.iter().zip(psbt.unsigned_tx.input.iter()).enumerate()
    {
        if psbt_in.witness_utxo.is_none() {
            return Err(format!(
                "PSBT input {} missing required witness_utxo (rejected cleanly without panic)",
                idx
            ));
        }
        if psbt_in.redeem_script.is_some() {
            if psbt_in.final_script_sig.is_some() {
                return Err(format!(
                    "PSBT input {} has redeem_script with non-empty final_script_sig",
                    idx
                ));
            }
            if !tx_in.script_sig.is_empty() {
                return Err(format!(
                    "PSBT input {} has redeem_script with non-empty tx script_sig",
                    idx
                ));
            }
        }
    }
    for (idx, utxo) in utxos.iter().enumerate() {
        if let Some(ref ci) = utxo.close_info {
            if let Some(ref pt) = ci.commitment_point {
                PublicKey::from_slice(&pt.0).map_err(|_| {
                    format!("UTXO {} close_info has invalid commitment_point pubkey", idx)
                })?;
            }
        }
    }
    validate_psbt_outputs(psbt)
}

fn validate_psbt_outputs(psbt: &lightning_signer::bitcoin::psbt::Psbt) -> Result<(), String> {
    for (idx, out) in psbt.outputs.iter().enumerate() {
        if out.bip32_derivation.len() > 1 {
            return Err(format!(
                "PSBT output {} has {} bip32_derivation entries (max 1 supported)",
                idx,
                out.bip32_derivation.len()
            ));
        }
        if out.tap_key_origins.len() > 1 {
            return Err(format!(
                "PSBT output {} has {} tap_key_origins entries (max 1 supported)",
                idx,
                out.tap_key_origins.len()
            ));
        }
        for (hashes, _) in out.tap_key_origins.values() {
            if !hashes.is_empty() {
                return Err(format!(
                    "PSBT output {} has non-empty tap_key_origins leaf hashes (unsupported)",
                    idx
                ));
            }
        }
    }
    Ok(())
}

fn extract_add_block_timestamp(msg: &Message) -> Option<u64> {
    if let Message::AddBlock(m) = msg {
        deserialize::<BlockHeader>(m.header.0.as_slice()).ok().map(|h| h.time as u64)
    } else {
        None
    }
}

fn map_handler_error(err: HandlerError) -> (ResponseStatus, String) {
    match err {
        HandlerError::Protocol(p) => (ResponseStatus::ProtocolError, p.to_string()),
        HandlerError::Temporary(s) => (ResponseStatus::TemporaryError, s.to_string()),
        HandlerError::Signing(s) => {
            let text = s.to_string();
            if text.contains("policy")
                || text.contains("unapproved")
                || text.contains("velocity")
                || text.contains("allowlist")
                || text.contains("unknown destination")
            {
                (ResponseStatus::PolicyError, text)
            } else {
                (ResponseStatus::SigningError, text)
            }
        }
    }
}

/// Result type returned by [`boot_signer_fail_closed`].
pub type BootSignerResult<F, N, S, D, B, M, R, E> =
    Result<SignerEngine<F, N, S, D, B, M, R, E>, (HaltReason, DisplayUiHalAlarmHandle<D>)>;

/// Helper to boot a [`SignerEngine`] safely even when FRAM/NOR/SE is rolled back or tampered:
/// returns `Ok(engine)` in normal mode OR `Err((reason, alarm_handle))` with the red alarm
/// already rendered on screen!
#[allow(clippy::too_many_arguments)]
pub fn boot_signer_fail_closed<F, N, S, D, B, M, R, E>(
    config: SignerConfig,
    fram: F,
    nor: N,
    se: S,
    display_ui: D,
    buttons: B,
    mode_switch: M,
    rtc_clock: R,
    entropy: E,
) -> BootSignerResult<F, N, S, D, B, M, R, E>
where
    F: FramHal + 'static,
    N: NorFlashHal + 'static,
    S: SeCounterHal + 'static,
    D: DisplayUiHal + 'static,
    B: ButtonInputHal + 'static,
    M: ModeSwitchHal + 'static,
    R: RtcClockHal + 'static,
    E: EntropyHal + 'static,
{
    let clock = Arc::new(HardwareClock::new(rtc_clock, config.initial_clock_floor_secs));
    let now_secs = clock.now().as_secs();
    match FramKvvPersister::open_with_threshold(
        fram,
        nor,
        se,
        config.signer_id,
        config.fram_compact_threshold,
    ) {
        Ok(persister) => Ok(SignerEngine::from_verified_persister(
            config,
            Arc::new(persister),
            clock,
            now_secs,
            display_ui,
            buttons,
            mode_switch,
            entropy,
        )),
        Err(reason) => {
            let mut ui = display_ui;
            let alarm = halt_reason_to_alarm(&reason);
            ui.render_alarm(&alarm);
            ui.set_led_buzzer(IndicatorState::HaltedRedBuzzer);
            Err((reason, DisplayUiHalAlarmHandle { ui, alarm }))
        }
    }
}

/// Handle returned when boot detects rollback/tamper before entering signing mode.
pub struct DisplayUiHalAlarmHandle<D: DisplayUiHal> {
    pub ui: D,
    pub alarm: SecurityAlarm,
}

impl<D: DisplayUiHal> core::fmt::Debug for DisplayUiHalAlarmHandle<D> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DisplayUiHalAlarmHandle")
            .field("alarm", &self.alarm)
            .finish()
    }
}
