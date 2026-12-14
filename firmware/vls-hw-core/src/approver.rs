use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

use lightning_signer::bitcoin::secp256k1::PublicKey;
use lightning_signer::bitcoin::{Address, Network, Transaction, TxOut};
use lightning_signer::chain::tracker::ChainTracker;
use lightning_signer::invoice::{Invoice, InvoiceAttributes};
use lightning_signer::lightning::types::payment::PaymentHash;
use lightning_signer::monitor::ChainMonitor;
use lightning_signer::policy::filter::PolicyFilter;
use lightning_signer::policy::simple_validator::{
    make_default_simple_policy, SimplePolicy, SimpleValidatorFactory,
};
use lightning_signer::prelude::{Arc, Mutex};
use lightning_signer::util::clock::Clock;
use lightning_signer::util::velocity::{
    VelocityControl, VelocityControlIntervalType, VelocityControlSpec,
};
use lightning_signer::SendSync;
use vls_protocol_signer::approver::Approve;

use crate::hal::{
    ApprovalPrompt, ButtonEvent, ButtonInputHal, DashboardState, DisplayUiHal, HardwareClock,
    IndicatorState, ModeSwitchHal, OnchainOutputSummary, OperatingMode, RtcClockHal, SecurityAlarm,
};

// Compile-time safety invariant: `tracker_size_workaround` is strictly FORBIDDEN.
const _: () = assert!(
    ChainTracker::<ChainMonitor>::MAX_REORG_SIZE == 100,
    "tracker_size_workaround is strictly forbidden; MAX_REORG_SIZE must remain 100"
);

/// Maximum audit entries retained in RAM on the hardware signer (bounded memory).
const MAX_AUDIT_ENTRIES: usize = 64;

/// Strictly enforcing VLS policy parameters for 24/7 Lightning routing nodes.
#[derive(Debug, Clone)]
pub struct HardwarePolicyConfig {
    /// Maximum concurrent channels permitted (default 200).
    pub max_channels: usize,
    /// Maximum single HTLC value in satoshis (default 10_000_000 sat = 0.1 BTC).
    pub max_htlc_value_sat: u64,
    /// Minimum CLTV delta in blocks for routed HTLCs (default 40).
    pub cltv_delta: u32,
    /// Maximum commitment feerate in sat/kw (default 100_000 sat/kw).
    pub max_feerate_per_kw: u32,
    /// Global L2 spend velocity limit (default 1_000_000_000 msat = 0.01 BTC/day).
    pub global_velocity_control: VelocityControlSpec,
    /// Fee velocity limit (default 500_000_000 msat/day).
    pub fee_velocity_control: VelocityControlSpec,
    /// Trusted TXOO oracle public keys for UTXO proof verification.
    pub trusted_oracle_pubkeys: Vec<PublicKey>,
}

impl Default for HardwarePolicyConfig {
    fn default() -> Self {
        Self {
            max_channels: 200,
            max_htlc_value_sat: 10_000_000,
            cltv_delta: 40,
            max_feerate_per_kw: 100_000,
            global_velocity_control: VelocityControlSpec {
                limit_msat: 1_000_000_000,
                interval_type: VelocityControlIntervalType::Daily,
            },
            fee_velocity_control: VelocityControlSpec {
                limit_msat: 500_000_000,
                interval_type: VelocityControlIntervalType::Daily,
            },
            trusted_oracle_pubkeys: Vec::new(),
        }
    }
}

/// Build a strictly enforcing VLS [`SimpleValidatorFactory`].
///
/// Guarantees:
/// - `enforce_balance = true`
/// - `use_chain_state = true`
/// - `dev_flags = None` (zero permissive/beneficial bypasses)
/// - `PolicyFilter::default()` (every policy violation errors — zero `VLS_PERMISSIVE`)
pub fn build_enforcing_validator_factory(
    network: Network,
    cfg: &HardwarePolicyConfig,
) -> Arc<SimpleValidatorFactory> {
    let mut policy: SimplePolicy = make_default_simple_policy(network);
    policy.enforce_balance = true;
    policy.use_chain_state = true;
    policy.dev_flags = None;
    policy.filter = PolicyFilter::default();
    policy.max_channels = cfg.max_channels;
    policy.max_htlc_value_sat = cfg.max_htlc_value_sat;
    policy.cltv_delta = cfg.cltv_delta;
    policy.max_feerate_per_kw = cfg.max_feerate_per_kw;
    policy.global_velocity_control = cfg.global_velocity_control;
    policy.fee_velocity_control = cfg.fee_velocity_control;
    Arc::new(SimpleValidatorFactory::new_with_policy(policy))
}

/// Configuration for [`HardwareApprover`] auto-approve bounds and physical button timeouts.
#[derive(Debug, Clone)]
pub struct ApproverConfig {
    /// Invoices at or below this amount (and within `auto_velocity_spec`) auto-approve 24/7.
    /// Above this amount (or over velocity), physical screen + Confirm button is mandatory.
    pub auto_approve_invoice_max_msat: u64,
    /// Keysends at or below this amount (and within `auto_velocity_spec`) auto-approve 24/7.
    pub auto_approve_keysend_max_msat: u64,
    /// Velocity cap applied specifically to auto-approved outgoing L2 payments.
    pub auto_velocity_spec: VelocityControlSpec,
    /// Physical button approval timeout in milliseconds (fail-closed DENY on timeout).
    pub approval_timeout_ms: u32,
}

impl Default for ApproverConfig {
    fn default() -> Self {
        Self {
            auto_approve_invoice_max_msat: 50_000_000, // 50,000 sat auto-threshold
            auto_approve_keysend_max_msat: 10_000_000, // 10,000 sat auto-threshold
            auto_velocity_spec: VelocityControlSpec {
                limit_msat: 200_000_000, // 200,000 sat/hour auto cap
                interval_type: VelocityControlIntervalType::Hourly,
            },
            approval_timeout_ms: 30_000,
        }
    }
}

/// Additional context attached by [`crate::engine::SignerEngine`] right before calling into
/// VLS handlers so `approve_onchain` can distinguish `SignAnchorspend` from general sweeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalContext {
    Default,
    OnchainSweep,
    AnchorSpend { dbid: u64, peer_id: [u8; 33] },
}

/// Outcome recorded in the approver's bounded audit ring-buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalDecision {
    AutoApprovedWithinPolicy,
    ApprovedPhysical,
    RejectedPhysical,
    RejectedTimeout,
    RejectedHalted,
    RejectedModeRestricted(OperatingMode),
}

/// Bounded audit record for security inspection and testing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalAuditEntry {
    pub timestamp_secs: u64,
    pub action: String,
    pub decision: ApprovalDecision,
}

/// Physical-presence-enforcing implementation of VLS [`Approve`].
///
/// - Balanced 24/7 HTLC routing is handled automatically by VLS's `SimpleValidator` without
///   bothering the operator.
/// - Small L2 invoices/keysends within `auto_approve_*_max_msat` AND `VelocityControl`
///   auto-approve; anything above triggers the physical ST7789 + Confirm/Reject hard gate.
/// - Unknown on-chain withdrawals/sweeps (`approve_onchain`), CPFP anchor spends
///   (`SignAnchorspend`), and policy/allowlist changes ALWAYS require physical screen review
///   and a physical `ButtonEvent::Confirm` press within `approval_timeout_ms`.
pub struct HardwareApprover<
    D: DisplayUiHal,
    B: ButtonInputHal,
    M: ModeSwitchHal,
    R: RtcClockHal,
> {
    network: Network,
    config: Mutex<ApproverConfig>,
    auto_velocity: Mutex<VelocityControl>,
    ui: Mutex<D>,
    buttons: Mutex<B>,
    mode_switch: Mutex<M>,
    clock: Arc<HardwareClock<R>>,
    halted: Arc<AtomicBool>,
    pending_context: Mutex<ApprovalContext>,
    audit_log: Mutex<VecDeque<ApprovalAuditEntry>>,
}

impl<D: DisplayUiHal, B: ButtonInputHal, M: ModeSwitchHal, R: RtcClockHal> SendSync
    for HardwareApprover<D, B, M, R>
{
}

impl<D: DisplayUiHal, B: ButtonInputHal, M: ModeSwitchHal, R: RtcClockHal>
    HardwareApprover<D, B, M, R>
{
    /// Construct a new hardware approver wired to physical UI, buttons, mode lock, and RTC clock.
    pub fn new(
        network: Network,
        config: ApproverConfig,
        ui: D,
        buttons: B,
        mode_switch: M,
        clock: Arc<HardwareClock<R>>,
        halted: Arc<AtomicBool>,
    ) -> Self {
        let auto_velocity = VelocityControl::new(config.auto_velocity_spec);
        Self {
            network,
            config: Mutex::new(config),
            auto_velocity: Mutex::new(auto_velocity),
            ui: Mutex::new(ui),
            buttons: Mutex::new(buttons),
            mode_switch: Mutex::new(mode_switch),
            clock,
            halted,
            pending_context: Mutex::new(ApprovalContext::Default),
            audit_log: Mutex::new(VecDeque::with_capacity(MAX_AUDIT_ENTRIES)),
        }
    }

    /// Sample the physical mode switch position.
    pub fn current_mode(&self) -> OperatingMode {
        self.mode_switch.lock().unwrap().current_mode()
    }

    /// Set pending on-chain context (e.g. `AnchorSpend`) before invoking a VLS handler.
    pub fn set_pending_context(&self, ctx: ApprovalContext) {
        *self.pending_context.lock().unwrap() = ctx;
    }

    /// Reset pending context back to `Default`.
    pub fn clear_pending_context(&self) {
        *self.pending_context.lock().unwrap() = ApprovalContext::Default;
    }

    /// Render the live dashboard on ST7789 and set status LED accordingly.
    pub fn render_dashboard(&self, state: &DashboardState) {
        let mut ui = self.ui.lock().unwrap();
        ui.render_dashboard(state);
        if self.halted.load(Ordering::SeqCst) {
            ui.set_led_buzzer(IndicatorState::HaltedRedBuzzer);
        } else if state.active_alarm.is_some() {
            ui.set_led_buzzer(IndicatorState::AlarmRed);
        } else {
            ui.set_led_buzzer(IndicatorState::NormalGreen);
        }
    }

    /// Render a high-severity security alarm (rollback, tamper, stalled chain, >=25% hashrate drop).
    pub fn render_alarm(&self, alarm: &SecurityAlarm, indicator: IndicatorState) {
        let mut ui = self.ui.lock().unwrap();
        ui.render_alarm(alarm);
        ui.set_led_buzzer(indicator);
    }

    /// Physical-presence hard gate for security-critical policy/allowlist/velocity changes.
    ///
    /// Allowed in `OperatingMode::Enforcing` or `OperatingMode::Setup`, ALWAYS requiring
    /// explicit physical `ButtonEvent::Confirm` within timeout.
    pub fn approve_policy_change(&self, summary: &str) -> bool {
        if self.halted.load(Ordering::SeqCst) {
            self.record_audit(format!("policy_change: {}", summary), ApprovalDecision::RejectedHalted);
            return false;
        }
        let mode = self.current_mode();
        if matches!(mode, OperatingMode::Recovery | OperatingMode::FaultHalt) {
            if mode == OperatingMode::FaultHalt {
                self.render_alarm(
                    &SecurityAlarm::TamperDetected {
                        reason: "mode switch short/fault (0,0)".to_string(),
                    },
                    IndicatorState::HaltedRedBuzzer,
                );
            }
            self.record_audit(
                format!("policy_change: {}", summary),
                ApprovalDecision::RejectedModeRestricted(mode),
            );
            return false;
        }
        let timeout_ms = self.config.lock().unwrap().approval_timeout_ms;
        let prompt = ApprovalPrompt::PolicyChange {
            summary: summary.to_string(),
            timeout_secs: timeout_ms.div_ceil(1000),
        };
        let decision = self.run_physical_gate(&prompt, timeout_ms);
        self.record_audit(format!("policy_change: {}", summary), decision.clone());
        decision == ApprovalDecision::ApprovedPhysical
    }

    /// Update auto-approve thresholds or velocity limits ONLY after physical operator confirmation.
    pub fn update_config_with_physical_approval(&self, new_cfg: ApproverConfig) -> bool {
        let summary = format!(
            "inv<={}msat ks<={}msat vel<={}msat",
            new_cfg.auto_approve_invoice_max_msat,
            new_cfg.auto_approve_keysend_max_msat,
            new_cfg.auto_velocity_spec.limit_msat
        );
        if !self.approve_policy_change(&summary) {
            return false;
        }
        *self.auto_velocity.lock().unwrap() = VelocityControl::new(new_cfg.auto_velocity_spec);
        *self.config.lock().unwrap() = new_cfg;
        true
    }

    /// Return a snapshot of recent approval decisions.
    pub fn audit_log(&self) -> Vec<ApprovalAuditEntry> {
        self.audit_log.lock().unwrap().iter().cloned().collect()
    }

    /// Access UI HAL for inspection in tests/diagnostics.
    pub fn with_ui<T>(&self, f: impl FnOnce(&D) -> T) -> T {
        let ui = self.ui.lock().unwrap();
        f(&*ui)
    }

    /// Mutably access button HAL (e.g. injecting button script in emulators/tests).
    pub fn with_buttons_mut<T>(&self, f: impl FnOnce(&mut B) -> T) -> T {
        let mut buttons = self.buttons.lock().unwrap();
        f(&mut *buttons)
    }

    /// Mutably access mode switch HAL (e.g. toggling physical switch in tests).
    pub fn with_mode_switch_mut<T>(&self, f: impl FnOnce(&mut M) -> T) -> T {
        let mut sw = self.mode_switch.lock().unwrap();
        f(&mut *sw)
    }

    fn record_audit(&self, action: String, decision: ApprovalDecision) {
        let ts = self.clock.now().as_secs();
        let mut log = self.audit_log.lock().unwrap();
        if log.len() >= MAX_AUDIT_ENTRIES {
            log.pop_front();
        }
        log.push_back(ApprovalAuditEntry { timestamp_secs: ts, action, decision });
    }

    fn run_physical_gate(&self, prompt: &ApprovalPrompt, timeout_ms: u32) -> ApprovalDecision {
        {
            let mut ui = self.ui.lock().unwrap();
            ui.render_approval_prompt(prompt);
            ui.set_led_buzzer(IndicatorState::PendingApprovalAmber);
        }

        let start_ms = self.clock.monotonic_millis();
        let decision = loop {
            if self.halted.load(Ordering::SeqCst) {
                break ApprovalDecision::RejectedHalted;
            }
            let elapsed = self.clock.monotonic_millis().saturating_sub(start_ms);
            if elapsed >= timeout_ms as u64 {
                break ApprovalDecision::RejectedTimeout;
            }
            let remaining = (timeout_ms as u64).saturating_sub(elapsed).min(u32::MAX as u64) as u32;
            let evt = self.buttons.lock().unwrap().poll_button(remaining);
            match evt {
                Some(ButtonEvent::Confirm) => break ApprovalDecision::ApprovedPhysical,
                Some(ButtonEvent::Reject) => break ApprovalDecision::RejectedPhysical,
                Some(ButtonEvent::Up | ButtonEvent::Down) => {
                    // Re-render prompt while scrolling details and keep waiting within timeout.
                    self.ui.lock().unwrap().render_approval_prompt(prompt);
                }
                None => break ApprovalDecision::RejectedTimeout,
            }
        };

        {
            let mut ui = self.ui.lock().unwrap();
            if self.halted.load(Ordering::SeqCst) {
                ui.set_led_buzzer(IndicatorState::HaltedRedBuzzer);
            } else {
                ui.set_led_buzzer(IndicatorState::NormalGreen);
            }
        }
        decision
    }
}

impl<D: DisplayUiHal, B: ButtonInputHal, M: ModeSwitchHal, R: RtcClockHal> Approve
    for HardwareApprover<D, B, M, R>
{
    fn approve_invoice(&self, invoice: &Invoice) -> bool {
        if self.halted.load(Ordering::SeqCst) {
            self.record_audit("approve_invoice".to_string(), ApprovalDecision::RejectedHalted);
            return false;
        }
        let mode = self.current_mode();
        if mode != OperatingMode::Enforcing {
            self.record_audit(
                "approve_invoice".to_string(),
                ApprovalDecision::RejectedModeRestricted(mode),
            );
            return false;
        }

        let amount_msat = invoice.amount_milli_satoshis();
        let (auto_max, timeout_ms) = {
            let cfg = self.config.lock().unwrap();
            (cfg.auto_approve_invoice_max_msat, cfg.approval_timeout_ms)
        };

        if amount_msat <= auto_max {
            let now_secs = self.clock.now().as_secs();
            if self.auto_velocity.lock().unwrap().insert(now_secs, amount_msat) {
                self.record_audit(
                    format!("invoice {} msat", amount_msat),
                    ApprovalDecision::AutoApprovedWithinPolicy,
                );
                return true;
            }
        }

        let prompt = ApprovalPrompt::Invoice {
            amount_msat,
            payee_hex: hex::encode(invoice.payee_pub_key().serialize()),
            payment_hash_hex: hex::encode(invoice.payment_hash().0),
            description: invoice.description().unwrap_or_default(),
            timeout_secs: timeout_ms.div_ceil(1000),
        };
        let decision = self.run_physical_gate(&prompt, timeout_ms);
        self.record_audit(format!("invoice {} msat", amount_msat), decision.clone());
        decision == ApprovalDecision::ApprovedPhysical
    }

    fn approve_keysend(&self, payment_hash: PaymentHash, amount_msat: u64) -> bool {
        if self.halted.load(Ordering::SeqCst) {
            self.record_audit("approve_keysend".to_string(), ApprovalDecision::RejectedHalted);
            return false;
        }
        let mode = self.current_mode();
        if mode != OperatingMode::Enforcing {
            self.record_audit(
                "approve_keysend".to_string(),
                ApprovalDecision::RejectedModeRestricted(mode),
            );
            return false;
        }

        let (auto_max, timeout_ms) = {
            let cfg = self.config.lock().unwrap();
            (cfg.auto_approve_keysend_max_msat, cfg.approval_timeout_ms)
        };

        if amount_msat <= auto_max {
            let now_secs = self.clock.now().as_secs();
            if self.auto_velocity.lock().unwrap().insert(now_secs, amount_msat) {
                self.record_audit(
                    format!("keysend {} msat", amount_msat),
                    ApprovalDecision::AutoApprovedWithinPolicy,
                );
                return true;
            }
        }

        let prompt = ApprovalPrompt::Keysend {
            amount_msat,
            payment_hash_hex: hex::encode(payment_hash.0),
            timeout_secs: timeout_ms.div_ceil(1000),
        };
        let decision = self.run_physical_gate(&prompt, timeout_ms);
        self.record_audit(format!("keysend {} msat", amount_msat), decision.clone());
        decision == ApprovalDecision::ApprovedPhysical
    }

    fn approve_onchain(
        &self,
        tx: &Transaction,
        prev_outs: &[TxOut],
        unknown_indices: &[usize],
    ) -> bool {
        if self.halted.load(Ordering::SeqCst) {
            self.record_audit("approve_onchain".to_string(), ApprovalDecision::RejectedHalted);
            return false;
        }
        let mode = self.current_mode();
        if matches!(mode, OperatingMode::Setup | OperatingMode::FaultHalt) {
            if mode == OperatingMode::FaultHalt {
                self.render_alarm(
                    &SecurityAlarm::TamperDetected {
                        reason: "mode switch short/fault (0,0)".to_string(),
                    },
                    IndicatorState::HaltedRedBuzzer,
                );
            }
            self.record_audit(
                "approve_onchain".to_string(),
                ApprovalDecision::RejectedModeRestricted(mode),
            );
            return false;
        }

        let total_in: u64 = prev_outs.iter().map(|o| o.value.to_sat()).sum();
        let total_out: u64 = tx.output.iter().map(|o| o.value.to_sat()).sum();
        let fee_sats = total_in.saturating_sub(total_out);

        let mut outputs = Vec::with_capacity(unknown_indices.len());
        for &idx in unknown_indices {
            if let Some(txout) = tx.output.get(idx) {
                let address = match Address::from_script(&txout.script_pubkey, self.network) {
                    Ok(addr) => addr.to_string(),
                    Err(_) => format!("script:{}", hex::encode(txout.script_pubkey.as_bytes())),
                };
                outputs.push(OnchainOutputSummary {
                    output_index: idx,
                    address,
                    amount_sats: txout.value.to_sat(),
                });
            }
        }

        let timeout_ms = self.config.lock().unwrap().approval_timeout_ms;
        let ctx = self.pending_context.lock().unwrap().clone();
        let (prompt, label) = match ctx {
            ApprovalContext::AnchorSpend { dbid, .. } => (
                ApprovalPrompt::AnchorSpend {
                    mode,
                    dbid,
                    outputs,
                    fee_sats,
                    timeout_secs: timeout_ms.div_ceil(1000),
                },
                format!("anchorspend dbid={} fee={}sat", dbid, fee_sats),
            ),
            ApprovalContext::Default | ApprovalContext::OnchainSweep => (
                ApprovalPrompt::OnchainSpend {
                    mode,
                    outputs,
                    fee_sats,
                    timeout_secs: timeout_ms.div_ceil(1000),
                },
                format!("onchain_spend outputs={} fee={}sat", unknown_indices.len(), fee_sats),
            ),
        };

        // On-chain spends to unknown outputs ALWAYS require physical Confirm button!
        let decision = self.run_physical_gate(&prompt, timeout_ms);
        self.record_audit(label, decision.clone());
        decision == ApprovalDecision::ApprovedPhysical
    }
}
