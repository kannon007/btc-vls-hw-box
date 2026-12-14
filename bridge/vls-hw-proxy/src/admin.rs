use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vls_hw_transport::{NoiseKeypair, DEFAULT_PROLOGUE};

/// Pairing bundle stored on the host operator machine (`pairing.json`).
///
/// Contains the host's Noise XK static X25519 keypair and the pinned 32-byte
/// static public key of the paired BTC VLS Hardware Box.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoisePairingConfig {
    /// Hex-encoded 32-byte host Noise XK static secret key.
    pub host_secret_hex: String,
    /// Hex-encoded 32-byte host Noise XK static public key.
    pub host_pubkey_hex: String,
    /// Hex-encoded 32-byte paired hardware box Noise XK static public key.
    pub device_pubkey_hex: String,
    /// Optional hex-encoded 32-byte device secret key (populated ONLY in local emulator/sim mode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_secret_hex: Option<String>,
    /// Noise XK protocol prologue string.
    #[serde(default = "default_prologue_string")]
    pub prologue: String,
    /// 6-digit human-verifiable Short Authentication String derived from both static pubkeys.
    pub pairing_sas_code: String,
}

fn default_prologue_string() -> String {
    String::from_utf8_lossy(DEFAULT_PROLOGUE).to_string()
}

impl NoisePairingConfig {
    /// Generate a fresh host static keypair paired to a known `device_pubkey`.
    pub fn generate_for_device(device_pubkey: [u8; 32]) -> Self {
        let host = NoiseKeypair::generate(&mut OsRng);
        let sas = compute_pairing_sas(&host.public_bytes(), &device_pubkey);
        Self {
            host_secret_hex: hex::encode(host.secret_bytes()),
            host_pubkey_hex: hex::encode(host.public_bytes()),
            device_pubkey_hex: hex::encode(device_pubkey),
            device_secret_hex: None,
            prologue: default_prologue_string(),
            pairing_sas_code: sas,
        }
    }

    /// Generate BOTH host and device static keypairs (for local emulator / simulation bootstrap).
    pub fn generate_sim_pair() -> Self {
        let host = NoiseKeypair::generate(&mut OsRng);
        let device = NoiseKeypair::generate(&mut OsRng);
        let sas = compute_pairing_sas(&host.public_bytes(), &device.public_bytes());
        Self {
            host_secret_hex: hex::encode(host.secret_bytes()),
            host_pubkey_hex: hex::encode(host.public_bytes()),
            device_pubkey_hex: hex::encode(device.public_bytes()),
            device_secret_hex: Some(hex::encode(device.secret_bytes())),
            prologue: default_prologue_string(),
            pairing_sas_code: sas,
        }
    }

    /// Load pairing bundle from JSON file.
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read Noise pairing config: {}", path.display()))?;
        let cfg: Self = serde_json::from_str(&raw)
            .with_context(|| format!("failed to parse Noise pairing config: {}", path.display()))?;
        // Validate hex lengths immediately on load.
        let _ = cfg.host_keypair()?;
        let _ = cfg.device_pubkey()?;
        Ok(cfg)
    }

    /// Persist pairing bundle to JSON file (restricting permissions to 0600 on Unix).
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create pairing directory: {}", parent.display())
            })?;
        }
        let body = serde_json::to_string_pretty(self)?;
        fs::write(path, body)
            .with_context(|| format!("failed to write pairing config: {}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = fs::Permissions::from_mode(0o600);
            fs::set_permissions(path, perms)?;
        }
        Ok(())
    }

    /// Decode host `NoiseKeypair` and verify public key consistency.
    pub fn host_keypair(&self) -> Result<NoiseKeypair> {
        let secret = decode_32_hex(&self.host_secret_hex, "host_secret_hex")?;
        let kp = NoiseKeypair::from_secret(secret);
        let expected_pub = decode_32_hex(&self.host_pubkey_hex, "host_pubkey_hex")?;
        if kp.public_bytes() != expected_pub {
            bail!("host_pubkey_hex does not match derived public key of host_secret_hex");
        }
        Ok(kp)
    }

    /// Decode paired hardware box 32-byte static public key.
    pub fn device_pubkey(&self) -> Result<[u8; 32]> {
        decode_32_hex(&self.device_pubkey_hex, "device_pubkey_hex")
    }

    /// Decode emulator device `NoiseKeypair` if present.
    pub fn device_keypair(&self) -> Result<NoiseKeypair> {
        let secret_hex = self
            .device_secret_hex
            .as_deref()
            .context("device_secret_hex is not present in host-only pairing config")?;
        let secret = decode_32_hex(secret_hex, "device_secret_hex")?;
        let kp = NoiseKeypair::from_secret(secret);
        let expected = self.device_pubkey()?;
        if kp.public_bytes() != expected {
            bail!("device_pubkey_hex does not match derived public key of device_secret_hex");
        }
        Ok(kp)
    }

    /// Return Noise XK prologue bytes.
    pub fn prologue_bytes(&self) -> &[u8] {
        self.prologue.as_bytes()
    }
}

/// Compute a 6-digit out-of-band pairing verification code from `(host_pub, device_pub)`.
pub fn compute_pairing_sas(host_pub: &[u8; 32], device_pub: &[u8; 32]) -> String {
    let mut h = Sha256::new();
    h.update(b"btc-vls-hw-box/pairing-sas/v1");
    h.update(host_pub);
    h.update(device_pub);
    let digest = h.finalize();
    let num = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 1_000_000;
    format!("{:06}", num)
}

/// Decode a 64-char hex string into `[u8; 32]`.
pub fn decode_32_hex(hex_str: &str, field_name: &str) -> Result<[u8; 32]> {
    let bytes = hex::decode(hex_str.trim())
        .with_context(|| format!("invalid hex in {}", field_name))?;
    if bytes.len() != 32 {
        bail!("{} must be 32 bytes (64 hex chars), got {} bytes", field_name, bytes.len());
    }
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&bytes);
    Ok(arr)
}

/// Structured device health & telemetry response shared between `vls-hw-emu` control socket and `vls-hw-ctl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceHealthReport {
    pub initialized: bool,
    pub halted: bool,
    pub halt_reason: Option<String>,
    pub mode: String,
    pub network: String,
    pub node_id_hex: Option<String>,
    pub chain_height: u32,
    pub channel_count: u32,
    pub claimable_sats: u64,
    pub generation: u64,
    pub se_counter: u64,
    pub fram_used_bytes: usize,
    pub fram_capacity_bytes: usize,
    pub nor_cold_bytes: usize,
    pub compaction_count: u64,
    pub active_alarm: Option<String>,
    pub rtc_unix_secs: u64,
    pub allowlist: Vec<String>,
    pub requests_served: u64,
}

/// Structured policy snapshot returned by `vls-hw-emu` / `vls-hw-ctl policy`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolicyReport {
    pub enforce_balance: bool,
    pub use_chain_state: bool,
    pub max_channels: usize,
    pub max_htlc_value_sat: u64,
    pub cltv_delta: u32,
    pub max_feerate_per_kw: u32,
    pub global_velocity_limit_msat: u64,
    pub fee_velocity_limit_msat: u64,
    pub auto_approve_invoice_max_msat: u64,
    pub auto_approve_keysend_max_msat: u64,
    pub approval_timeout_ms: u32,
    pub allowlist: Vec<String>,
}

/// Control commands accepted by `vls-hw-emu`'s local JSON-lines control socket (for `vls-hw-ctl` & sim tests).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum EmuControlCommand {
    /// Fetch live device health, FRAM/SE counters, and active alarms.
    Health,
    /// Fetch active VLS policy & allowlist configuration.
    Policy,
    /// Queue a virtual physical button event (`confirm`, `reject`, `up`, `down`, or `timeout`).
    QueueButton { action: String },
    /// Set persistent default button response mode (`reject`, `confirm`, `timeout`, `queue`).
    SetButtonPolicy { policy: String },
    /// Flip the virtual 3-position hardware mode lock switch (`enforcing`, `recovery`, `setup`).
    SetMode { mode: String },
    /// Advance virtual VBAT RTC clock by `delta_secs` seconds (for watchdog/velocity testing).
    AdvanceRtc { delta_secs: u64 },
    /// Trigger an immediate `SignerEngine::tick_watchdog()` check.
    TickWatchdog,
    /// Attempt to add allowlist entries through physical Confirm button gate.
    AddAllowlist { entries: Vec<String> },
    /// Retrieve recent physical approval audit log entries.
    AuditLog,
    /// Gracefully shut down the emulator process.
    Shutdown,
}

/// Reply returned by `vls-hw-emu`'s control socket.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmuControlReply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}
