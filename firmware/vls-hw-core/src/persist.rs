use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::fmt::{self, Display, Formatter};
use core::sync::atomic::{AtomicBool, Ordering};

use chacha20poly1305::{
    aead::{Aead, Payload},
    ChaCha20Poly1305, KeyInit, Nonce,
};
use lightning_signer::bitcoin::secp256k1::PublicKey;
use lightning_signer::bitcoin::Network;
use lightning_signer::chain::tracker::ChainTracker;
use lightning_signer::channel::{Channel, ChannelId, ChannelStub};
use lightning_signer::monitor::ChainMonitor;
use lightning_signer::node::{Allowable, NodeConfig, NodeState};
use lightning_signer::persist::model::{ChannelEntry, NodeEntry as CoreNodeEntry};
use lightning_signer::persist::{
    ChainTrackerListenerEntry, Error as PersistError, Mutations, Persist, SignerId,
};
use lightning_signer::policy::validator::{EnforcementState, ValidatorFactory};
use lightning_signer::prelude::{Arc, Mutex};
use lightning_signer::SendSync;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use vls_persist::model::{
    AllowlistItemEntry, ChainTrackerEntry, NodeEntry as PersistNodeEntry, NodeStateEntry,
};
use zeroize::Zeroize;

use crate::hal::{FramHal, HalError, NorFlashHal, SeCounterHal};

/// FRAM layout constants for FM25V10-GTR (128 KiB = 131,072 bytes).
pub const FRAM_SUPERBLOCK_A_OFFSET: usize = 0x0000;
pub const FRAM_SUPERBLOCK_B_OFFSET: usize = 0x0100;
pub const FRAM_HOT_LOG_OFFSET: usize = 0x0200;
/// Auto-compact FRAM hot delta log to ChaCha20-Poly1305 NOR cold snapshot above 80 KiB
/// so 128 KiB FRAM always maintains ample headroom even across 100+ active channels.
pub const FRAM_COMPACT_THRESHOLD_BYTES: usize = 80 * 1024;

/// Ping-Pong 1 MiB cold-snapshot slots inside W25Q64JV (8 MiB QSPI NOR Flash).
pub const NOR_COLD_SLOT_A_OFFSET: u32 = 0x0000_0000;
pub const NOR_COLD_SLOT_B_OFFSET: u32 = 0x0010_0000;
pub const NOR_COLD_SLOT_MAX_LEN: usize = 1024 * 1024;

const SUPERBLOCK_MAGIC: [u8; 4] = *b"VLS1";
const SUPERBLOCK_SENTINEL: [u8; 4] = *b"CMIT";
const SUPERBLOCK_FORMAT_VERSION: u16 = 1;
/// Total encoded Superblock byte length (fits comfortably inside 256-byte A/B slots).
pub const SUPERBLOCK_LEN: usize = 180;

const FLAG_HAS_COLD_SNAPSHOT: u16 = 0x0001;
const FLAG_COLD_SLOT_B: u16 = 0x0002;

const HOT_RECORD_MAGIC: [u8; 4] = *b"KVLG";
const NOR_KEY_DERIVE_CONTEXT: &[u8] = b"btc-vls-hw-box/nor-cold-aead/v1";
const NOR_AAD_PREFIX: &[u8] = b"VLS-COLD-V1";

const NODE_ENTRY_PREFIX: &str = "node/entry";
const NODE_STATE_PREFIX: &str = "node/state";
const NODE_TRACKER_PREFIX: &str = "node/tracker";
const ALLOWLIST_PREFIX: &str = "node/allowlist";
const CHANNEL_PREFIX: &str = "channel";
const SEPARATOR: &str = "/";

/// Reason why the hardware persister entered permanent security halt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HaltReason {
    /// Stored FRAM generation is behind hardware ATECC608B monotonic counter (rollback attack!).
    RollbackDetected { stored_gen: u64, se_counter: u64 },
    /// Superblock generation jumped unexpectedly ahead of ATECC608B counter.
    CounterDesync { stored_gen: u64, se_counter: u64 },
    /// ATECC608B hardware state MAC did not match Superblock.
    SeMacMismatch { generation: u64 },
    /// Recomputed SHA-256 canonical state root disagreed with Superblock.
    StateRootMismatch { generation: u64 },
    /// ChaCha20-Poly1305 authentication of NOR Flash cold snapshot failed.
    NorSnapshotAuthFailed { cold_generation: u64 },
    /// FRAM hot delta log record failed CRC32 or decoding integrity check.
    FramHotLogCorrupted { generation: u64 },
    /// Underlying FRAM / NOR / SE hardware failure during boot or commit verification.
    HardwareFault(String),
}

impl Display for HaltReason {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::RollbackDetected { stored_gen, se_counter } => write!(
                f,
                "ROLLBACK DETECTED: stored generation {} < SE counter {}",
                stored_gen, se_counter
            ),
            Self::CounterDesync { stored_gen, se_counter } => write!(
                f,
                "SE COUNTER DESYNC: stored generation {} vs SE counter {}",
                stored_gen, se_counter
            ),
            Self::SeMacMismatch { generation } => {
                write!(f, "SE MAC MISMATCH at generation {}", generation)
            }
            Self::StateRootMismatch { generation } => {
                write!(f, "STATE ROOT MISMATCH at generation {}", generation)
            }
            Self::NorSnapshotAuthFailed { cold_generation } => {
                write!(f, "NOR COLD SNAPSHOT AEAD AUTH FAILED at gen {}", cold_generation)
            }
            Self::FramHotLogCorrupted { generation } => {
                write!(f, "FRAM HOT LOG CORRUPTED at generation {}", generation)
            }
            Self::HardwareFault(msg) => write!(f, "HARDWARE STORAGE FAULT: {}", msg),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for HaltReason {}

/// Live persistence telemetry for dashboard rendering and benchmarks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistenceStats {
    pub generation: u64,
    pub se_counter: u64,
    pub active_slot_b: bool,
    pub fram_used_bytes: usize,
    pub fram_capacity_bytes: usize,
    pub nor_cold_bytes: usize,
    pub cold_generation: u64,
    pub total_keys: usize,
    pub compaction_count: u64,
    pub state_root: [u8; 32],
    pub is_halted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Superblock {
    flags: u16,
    generation: u64,
    se_counter: u64,
    signer_id: SignerId,
    cold_generation: u64,
    cold_nor_offset: u32,
    cold_nor_len: u32,
    cold_nonce: [u8; 12],
    cold_root: [u8; 32],
    hot_log_offset: u32,
    hot_log_len: u32,
    state_root: [u8; 32],
    se_mac: [u8; 32],
}

impl Superblock {
    fn encode(&self) -> [u8; SUPERBLOCK_LEN] {
        let mut buf = [0u8; SUPERBLOCK_LEN];
        buf[0..4].copy_from_slice(&SUPERBLOCK_MAGIC);
        buf[4..6].copy_from_slice(&SUPERBLOCK_FORMAT_VERSION.to_be_bytes());
        buf[6..8].copy_from_slice(&self.flags.to_be_bytes());
        buf[8..16].copy_from_slice(&self.generation.to_be_bytes());
        buf[16..24].copy_from_slice(&self.se_counter.to_be_bytes());
        buf[24..40].copy_from_slice(&self.signer_id);
        buf[40..48].copy_from_slice(&self.cold_generation.to_be_bytes());
        buf[48..52].copy_from_slice(&self.cold_nor_offset.to_be_bytes());
        buf[52..56].copy_from_slice(&self.cold_nor_len.to_be_bytes());
        buf[56..68].copy_from_slice(&self.cold_nonce);
        buf[68..100].copy_from_slice(&self.cold_root);
        buf[100..104].copy_from_slice(&self.hot_log_offset.to_be_bytes());
        buf[104..108].copy_from_slice(&self.hot_log_len.to_be_bytes());
        buf[108..140].copy_from_slice(&self.state_root);
        buf[140..172].copy_from_slice(&self.se_mac);
        let crc = crc32fast::hash(&buf[0..172]);
        buf[172..176].copy_from_slice(&crc.to_be_bytes());
        buf[176..180].copy_from_slice(&SUPERBLOCK_SENTINEL);
        buf
    }

    fn decode(buf: &[u8; SUPERBLOCK_LEN]) -> Option<Self> {
        if buf[0..4] != SUPERBLOCK_MAGIC {
            return None;
        }
        let fmt_ver = u16::from_be_bytes([buf[4], buf[5]]);
        if fmt_ver != SUPERBLOCK_FORMAT_VERSION {
            return None;
        }
        if buf[176..180] != SUPERBLOCK_SENTINEL {
            return None;
        }
        let expected_crc = u32::from_be_bytes(buf[172..176].try_into().unwrap());
        let actual_crc = crc32fast::hash(&buf[0..172]);
        if actual_crc != expected_crc {
            return None;
        }

        let mut signer_id = [0u8; 16];
        signer_id.copy_from_slice(&buf[24..40]);
        let mut cold_nonce = [0u8; 12];
        cold_nonce.copy_from_slice(&buf[56..68]);
        let mut cold_root = [0u8; 32];
        cold_root.copy_from_slice(&buf[68..100]);
        let mut state_root = [0u8; 32];
        state_root.copy_from_slice(&buf[108..140]);
        let mut se_mac = [0u8; 32];
        se_mac.copy_from_slice(&buf[140..172]);

        Some(Self {
            flags: u16::from_be_bytes([buf[6], buf[7]]),
            generation: u64::from_be_bytes(buf[8..16].try_into().unwrap()),
            se_counter: u64::from_be_bytes(buf[16..24].try_into().unwrap()),
            signer_id,
            cold_generation: u64::from_be_bytes(buf[40..48].try_into().unwrap()),
            cold_nor_offset: u32::from_be_bytes(buf[48..52].try_into().unwrap()),
            cold_nor_len: u32::from_be_bytes(buf[52..56].try_into().unwrap()),
            cold_nonce,
            cold_root,
            hot_log_offset: u32::from_be_bytes(buf[100..104].try_into().unwrap()),
            hot_log_len: u32::from_be_bytes(buf[104..108].try_into().unwrap()),
            state_root,
            se_mac,
        })
    }

    fn has_cold_snapshot(&self) -> bool {
        (self.flags & FLAG_HAS_COLD_SNAPSHOT) != 0
    }

    fn cold_slot_is_b(&self) -> bool {
        (self.flags & FLAG_COLD_SLOT_B) != 0
    }
}

/// Compact `postcard`-serialized KVV entry stored in FRAM hot delta log and NOR cold snapshots.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct KvvRecord {
    key: String,
    version: u64,
    value: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ColdSnapshotPayload {
    entries: Vec<KvvRecord>,
}

type KvvEntryTuple = (String, (u64, Vec<u8>));

struct PersisterInner<F: FramHal, N: NorFlashHal, S: SeCounterHal> {
    fram: F,
    nor: N,
    se: S,
    active_sb: Superblock,
    active_slot_b: bool,
    kvv: BTreeMap<String, (u64, Vec<u8>)>,
    pending_tx: Option<BTreeMap<String, (u64, Vec<u8>)>>,
    compaction_count: u64,
    compact_threshold: usize,
    halt_reason: Option<HaltReason>,
}

/// Hardware-backed atomic KVV Persister implementing VLS [`Persist`].
///
/// Key guarantees:
/// 1. **100% Compact `postcard` Binary Serialization** (zero `serde_json` overhead).
/// 2. **Ping-Pong A/B Superblocks** in 128 KiB SPI FRAM (`FM25V10`) with IEEE CRC32 + commit
///    sentinel written last for byte-level power-loss tearing resilience at any offset.
/// 3. **Hardware Anti-Rollback**: binds `(generation, state_root)` via `SeCounterHal` monotonic
///    counter + hardware-keyed MAC (ATECC608B). Any 1-version regression or MAC mismatch
///    permanently hard-halts all signing and persistence!
/// 4. **Authenticated Encrypted Cold Spill**: automatically compacts FRAM hot deltas into
///    Ping-Pong 1 MiB ChaCha20-Poly1305 encrypted snapshots in W25Q64JV NOR Flash bound via
///    AEAD AAD to `(cold_generation, cold_root, signer_id)`.
pub struct FramKvvPersister<F: FramHal, N: NorFlashHal, S: SeCounterHal> {
    inner: Mutex<PersisterInner<F, N, S>>,
    halted: Arc<AtomicBool>,
}

impl<F: FramHal, N: NorFlashHal, S: SeCounterHal> SendSync for FramKvvPersister<F, N, S> {}

impl<F: FramHal, N: NorFlashHal, S: SeCounterHal> FramKvvPersister<F, N, S> {
    /// Open existing FRAM/NOR/SE storage or initialize genesis state on a fresh device.
    ///
    /// Returns `Err(HaltReason)` immediately if rollback, MAC forgery, state root mismatch,
    /// or NOR AEAD tamper is detected!
    pub fn open_or_init(
        fram: F,
        nor: N,
        se: S,
        signer_id: SignerId,
    ) -> Result<Self, HaltReason> {
        Self::open_with_threshold(fram, nor, se, signer_id, FRAM_COMPACT_THRESHOLD_BYTES)
    }

    /// Open existing FRAM/NOR/SE storage or return a permanently halted persister on rollback/tamper.
    ///
    /// Never panics and preserves the underlying HAL handles so callers such as [`crate::SignerEngine::new`]
    /// can stay alive in `Halted` mode to display alarms and return `HaltedRollback` diagnostics.
    pub fn open_or_halt(
        mut fram: F,
        mut nor: N,
        mut se: S,
        signer_id: SignerId,
        compact_threshold: usize,
    ) -> Self {
        match Self::open_inner(&mut fram, &mut nor, &mut se, signer_id, compact_threshold) {
            Ok((active_sb, active_slot_b, kvv, eff_threshold)) => Self {
                inner: Mutex::new(PersisterInner {
                    fram,
                    nor,
                    se,
                    active_sb,
                    active_slot_b,
                    kvv,
                    pending_tx: None,
                    compaction_count: 0,
                    compact_threshold: eff_threshold,
                    halt_reason: None,
                }),
                halted: Arc::new(AtomicBool::new(false)),
            },
            Err(reason) => Self::new_halted(fram, nor, se, signer_id, reason),
        }
    }

    /// Open with a custom FRAM hot-log compaction threshold (useful for tuning and stress tests).
    pub fn open_with_threshold(
        mut fram: F,
        mut nor: N,
        mut se: S,
        signer_id: SignerId,
        compact_threshold: usize,
    ) -> Result<Self, HaltReason> {
        let (active_sb, active_slot_b, kvv, eff_threshold) =
            Self::open_inner(&mut fram, &mut nor, &mut se, signer_id, compact_threshold)?;
        Ok(Self {
            inner: Mutex::new(PersisterInner {
                fram,
                nor,
                se,
                active_sb,
                active_slot_b,
                kvv,
                pending_tx: None,
                compaction_count: 0,
                compact_threshold: eff_threshold,
                halt_reason: None,
            }),
            halted: Arc::new(AtomicBool::new(false)),
        })
    }

    #[allow(clippy::type_complexity)]
    fn open_inner(
        fram: &mut F,
        nor: &mut N,
        se: &mut S,
        signer_id: SignerId,
        compact_threshold: usize,
    ) -> Result<(Superblock, bool, BTreeMap<String, (u64, Vec<u8>)>, usize), HaltReason> {
        let fram_cap = fram.capacity();
        if fram_cap < FRAM_HOT_LOG_OFFSET + 1024 {
            return Err(HaltReason::HardwareFault("FRAM capacity too small".to_string()));
        }
        let eff_threshold = compact_threshold.min(fram_cap.saturating_sub(FRAM_HOT_LOG_OFFSET));

        let sb_a = read_superblock(fram, FRAM_SUPERBLOCK_A_OFFSET)?;
        let sb_b = read_superblock(fram, FRAM_SUPERBLOCK_B_OFFSET)?;
        let se_counter = se
            .read_counter()
            .map_err(|e| HaltReason::HardwareFault(format!("SE read_counter: {}", e)))?;

        // Collect valid superblock candidates with their slot indicator (false = A, true = B).
        let mut candidates: Vec<(bool, Superblock)> = Vec::new();
        if let Some(a) = sb_a {
            candidates.push((false, a));
        }
        if let Some(b) = sb_b {
            candidates.push((true, b));
        }

        // Case 1: Fresh blank FRAM.
        if candidates.is_empty() {
            if se_counter > 0 {
                // Wipe-and-replay anti-rollback attack! SE counter already advanced past 0.
                return Err(HaltReason::RollbackDetected { stored_gen: 0, se_counter });
            }
            let empty_map = BTreeMap::new();
            let empty_root = compute_state_root(&empty_map, &signer_id);
            let se_mac = se
                .compute_state_mac(0, &empty_root)
                .map_err(|e| HaltReason::HardwareFault(format!("SE genesis MAC: {}", e)))?;
            let genesis = Superblock {
                flags: 0,
                generation: 0,
                se_counter: 0,
                signer_id,
                cold_generation: 0,
                cold_nor_offset: NOR_COLD_SLOT_A_OFFSET,
                cold_nor_len: 0,
                cold_nonce: [0u8; 12],
                cold_root: [0u8; 32],
                hot_log_offset: FRAM_HOT_LOG_OFFSET as u32,
                hot_log_len: 0,
                state_root: empty_root,
                se_mac,
            };
            write_superblock(fram, FRAM_SUPERBLOCK_A_OFFSET, &genesis)?;
            return Ok((genesis, false, empty_map, eff_threshold));
        }

        // Sort candidates by generation descending (highest generation first).
        candidates.sort_by(|a, b| b.1.generation.cmp(&a.1.generation));

        let (best_slot_b, best_sb) = &candidates[0];
        if best_sb.generation < se_counter {
            // Even a 1-version rollback (best_sb.generation == se_counter - 1) trips here!
            return Err(HaltReason::RollbackDetected {
                stored_gen: best_sb.generation,
                se_counter,
            });
        }
        if best_sb.generation > se_counter + 1 {
            return Err(HaltReason::CounterDesync {
                stored_gen: best_sb.generation,
                se_counter,
            });
        }

        // Select the committed superblock matching `se_counter`.
        let (active_slot_b, active_sb) = if best_sb.generation == se_counter {
            (*best_slot_b, best_sb.clone())
        } else {
            // `best_sb.generation == se_counter + 1`: power was lost right after writing the
            // new superblock and BEFORE `se.increment_counter()` finished (commit never returned,
            // no Lightning signature was emitted). Recover cleanly to the previous committed slot
            // matching `se_counter` and invalidate the uncommitted superblock slot.
            let uncommitted_offset =
                if *best_slot_b { FRAM_SUPERBLOCK_B_OFFSET } else { FRAM_SUPERBLOCK_A_OFFSET };
            invalidate_superblock(fram, uncommitted_offset)?;

            if let Some((prev_slot_b, prev_sb)) =
                candidates.iter().find(|(_, sb)| sb.generation == se_counter)
            {
                (*prev_slot_b, prev_sb.clone())
            } else if se_counter == 0 {
                // First commit crashed before SE counter moved past 0 -> re-establish genesis.
                let empty_map = BTreeMap::new();
                let empty_root = compute_state_root(&empty_map, &signer_id);
                let se_mac = se
                    .compute_state_mac(0, &empty_root)
                    .map_err(|e| HaltReason::HardwareFault(format!("SE genesis MAC: {}", e)))?;
                let genesis = Superblock {
                    flags: 0,
                    generation: 0,
                    se_counter: 0,
                    signer_id,
                    cold_generation: 0,
                    cold_nor_offset: NOR_COLD_SLOT_A_OFFSET,
                    cold_nor_len: 0,
                    cold_nonce: [0u8; 12],
                    cold_root: [0u8; 32],
                    hot_log_offset: FRAM_HOT_LOG_OFFSET as u32,
                    hot_log_len: 0,
                    state_root: empty_root,
                    se_mac,
                };
                write_superblock(fram, FRAM_SUPERBLOCK_A_OFFSET, &genesis)?;
                (false, genesis)
            } else {
                return Err(HaltReason::RollbackDetected {
                    stored_gen: 0,
                    se_counter,
                });
            }
        };

        // 0. Enforce strict Superblock internal invariants (se_counter & signer_id binding).
        if active_sb.se_counter != active_sb.generation {
            return Err(HaltReason::CounterDesync {
                stored_gen: active_sb.generation,
                se_counter: active_sb.se_counter,
            });
        }
        if !bool::from(active_sb.signer_id.ct_eq(&signer_id)) {
            return Err(HaltReason::SeMacMismatch { generation: active_sb.generation });
        }

        // 1. Verify hardware ATECC608B MAC over (generation, state_root) in constant time.
        let expected_mac = se
            .compute_state_mac(active_sb.generation, &active_sb.state_root)
            .map_err(|e| HaltReason::HardwareFault(format!("SE compute_state_mac: {}", e)))?;
        if !bool::from(expected_mac.ct_eq(&active_sb.se_mac)) {
            return Err(HaltReason::SeMacMismatch { generation: active_sb.generation });
        }

        // 2. Reconstruct KVV state from NOR Flash cold snapshot (if present) + FRAM hot delta log.
        let mut kvv = BTreeMap::new();
        if active_sb.has_cold_snapshot() {
            let cold_entries = read_and_decrypt_cold_snapshot(nor, se, &active_sb)?;
            for rec in cold_entries {
                kvv.insert(rec.key, (rec.version, rec.value));
            }
            let actual_cold_root = compute_state_root(&kvv, &signer_id);
            if !bool::from(actual_cold_root.ct_eq(&active_sb.cold_root)) {
                return Err(HaltReason::NorSnapshotAuthFailed {
                    cold_generation: active_sb.cold_generation,
                });
            }
        }

        if active_sb.hot_log_len > 0 {
            replay_fram_hot_log(fram, &active_sb, &mut kvv)?;
        }

        // 3. Verify final canonical SHA-256 state root (which commits to `signer_id` + all KVV).
        let actual_root = compute_state_root(&kvv, &signer_id);
        if !bool::from(actual_root.ct_eq(&active_sb.state_root)) {
            return Err(HaltReason::StateRootMismatch { generation: active_sb.generation });
        }

        Ok((active_sb, active_slot_b, kvv, eff_threshold))
    }

    /// Construct a permanently halted persister instance (used when boot detects rollback/tamper
    /// so the UI and transport can report `HaltedRollback` while strictly refusing all signing).
    pub fn new_halted(
        fram: F,
        nor: N,
        se: S,
        signer_id: SignerId,
        reason: HaltReason,
    ) -> Self {
        let dummy_sb = Superblock {
            flags: 0,
            generation: 0,
            se_counter: 0,
            signer_id,
            cold_generation: 0,
            cold_nor_offset: NOR_COLD_SLOT_A_OFFSET,
            cold_nor_len: 0,
            cold_nonce: [0u8; 12],
            cold_root: [0u8; 32],
            hot_log_offset: FRAM_HOT_LOG_OFFSET as u32,
            hot_log_len: 0,
            state_root: [0u8; 32],
            se_mac: [0u8; 32],
        };
        Self {
            inner: Mutex::new(PersisterInner {
                fram,
                nor,
                se,
                active_sb: dummy_sb,
                active_slot_b: false,
                kvv: BTreeMap::new(),
                pending_tx: None,
                compaction_count: 0,
                compact_threshold: FRAM_COMPACT_THRESHOLD_BYTES,
                halt_reason: Some(reason),
            }),
            halted: Arc::new(AtomicBool::new(true)),
        }
    }

    /// Shared atomic halt flag (wired into `HardwareApprover` and `SignerEngine`).
    pub fn halted_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.halted)
    }

    /// Returns `true` if anti-rollback or tamper detection permanently halted this persister.
    pub fn is_halted(&self) -> bool {
        self.halted.load(Ordering::SeqCst)
    }

    /// Return the exact halt reason if halted.
    pub fn halt_reason(&self) -> Option<HaltReason> {
        self.inner.lock().unwrap().halt_reason.clone()
    }

    /// Permanently latch the persister into security halt (e.g. after a mid-commit hardware fault
    /// where in-memory VLS state may have diverged from durable FRAM/SE storage).
    pub fn force_halt(&self, reason: HaltReason) {
        let mut inner = self.inner.lock().unwrap();
        self.halted.store(true, Ordering::SeqCst);
        if inner.halt_reason.is_none() {
            inner.halt_reason = Some(reason);
        }
        inner.pending_tx = None;
    }

    /// Return the active cold-snapshot AEAD nonce (for diagnostics & nonce-uniqueness audits).
    pub fn cold_nonce(&self) -> [u8; 12] {
        self.inner.lock().unwrap().active_sb.cold_nonce
    }

    /// Runtime anti-rollback check against `SeCounterHal` before every signing operation.
    ///
    /// Detects even a hot-swap of FRAM/SE state while the device is running!
    pub fn verify_runtime_counter(&self) -> Result<u64, HaltReason> {
        let mut inner = self.inner.lock().unwrap();
        if let Some(ref reason) = inner.halt_reason {
            return Err(reason.clone());
        }
        let se_counter = inner.se.read_counter().map_err(|e| {
            let reason = HaltReason::HardwareFault(format!("SE runtime read_counter: {}", e));
            inner.halt_reason = Some(reason.clone());
            self.halted.store(true, Ordering::SeqCst);
            reason
        })?;
        let gen = inner.active_sb.generation;
        if gen < se_counter {
            let reason = HaltReason::RollbackDetected { stored_gen: gen, se_counter };
            inner.halt_reason = Some(reason.clone());
            self.halted.store(true, Ordering::SeqCst);
            return Err(reason);
        }
        if gen != se_counter {
            let reason = HaltReason::CounterDesync { stored_gen: gen, se_counter };
            inner.halt_reason = Some(reason.clone());
            self.halted.store(true, Ordering::SeqCst);
            return Err(reason);
        }
        Ok(gen)
    }

    /// Discard any uncommitted staged writes in the active transaction (called by `SignerEngine`
    /// when a VLS handler fails so stranded mutations are NEVER persisted to FRAM/SE).
    pub fn abort_transaction(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.pending_tx = None;
    }

    /// Explicitly trigger an authenticated encrypted ChaCha20-Poly1305 cold snapshot spill
    /// to W25Q64JV NOR Flash and compact the FRAM hot log to 0 bytes.
    pub fn force_cold_snapshot(&self) -> Result<(), PersistError> {
        let mut inner = self.inner.lock().unwrap();
        self.ensure_not_halted(&inner)?;
        if inner.pending_tx.is_some() {
            return Err(PersistError::Internal(
                "cannot force cold snapshot during active transaction".to_string(),
            ));
        }
        self.commit_changes_locked(&mut inner, BTreeMap::new(), true)
    }

    /// Return current FRAM / NOR / SE telemetry statistics.
    pub fn stats(&self) -> PersistenceStats {
        let inner = self.inner.lock().unwrap();
        PersistenceStats {
            generation: inner.active_sb.generation,
            se_counter: inner.active_sb.se_counter,
            active_slot_b: inner.active_slot_b,
            fram_used_bytes: FRAM_HOT_LOG_OFFSET + inner.active_sb.hot_log_len as usize,
            fram_capacity_bytes: inner.fram.capacity(),
            nor_cold_bytes: inner.active_sb.cold_nor_len as usize,
            cold_generation: inner.active_sb.cold_generation,
            total_keys: inner.kvv.len(),
            compaction_count: inner.compaction_count,
            state_root: inner.active_sb.state_root,
            is_halted: self.is_halted(),
        }
    }

    /// Access underlying HALs for inspection/diagnostics (e.g. QEMU/emulator snapshotting).
    pub fn with_hals<R>(&self, f: impl FnOnce(&F, &N, &S) -> R) -> R {
        let inner = self.inner.lock().unwrap();
        f(&inner.fram, &inner.nor, &inner.se)
    }

    /// Mutably access underlying HALs (e.g. for fault-injection or external sync).
    pub fn with_hals_mut<R>(&self, f: impl FnOnce(&mut F, &mut N, &mut S) -> R) -> R {
        let mut guard = self.inner.lock().unwrap();
        let inner = &mut *guard;
        f(&mut inner.fram, &mut inner.nor, &mut inner.se)
    }

    fn ensure_not_halted(&self, inner: &PersisterInner<F, N, S>) -> Result<(), PersistError> {
        if let Some(ref reason) = inner.halt_reason {
            return Err(PersistError::Internal(format!("SIGNER HALTED: {}", reason)));
        }
        if self.halted.load(Ordering::SeqCst) {
            return Err(PersistError::Internal("SIGNER HALTED".to_string()));
        }
        Ok(())
    }

    fn trigger_halt(&self, inner: &mut PersisterInner<F, N, S>, reason: HaltReason) -> PersistError {
        self.halted.store(true, Ordering::SeqCst);
        let msg = format!("SIGNER HALTED: {}", reason);
        inner.halt_reason = Some(reason);
        PersistError::Internal(msg)
    }

    fn get_raw(&self, key: &str) -> Result<Option<(u64, Vec<u8>)>, PersistError> {
        let inner = self.inner.lock().unwrap();
        self.ensure_not_halted(&inner)?;
        if let Some(ref tx) = inner.pending_tx {
            if let Some(entry) = tx.get(key) {
                return Ok(Some(entry.clone()));
            }
        }
        Ok(inner.kvv.get(key).cloned())
    }

    fn get_prefix_raw(&self, prefix: &str) -> Result<Vec<KvvEntryTuple>, PersistError> {
        let inner = self.inner.lock().unwrap();
        self.ensure_not_halted(&inner)?;
        let mut merged: BTreeMap<String, (u64, Vec<u8>)> = inner
            .kvv
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if let Some(ref tx) = inner.pending_tx {
            for (k, v) in tx.iter() {
                if k.starts_with(prefix) {
                    merged.insert(k.clone(), v.clone());
                }
            }
        }
        Ok(merged.into_iter().collect())
    }

    fn put_raw(&self, key: String, value: Vec<u8>) -> Result<(), PersistError> {
        self.put_many_raw(vec![(key, value)])
    }

    fn put_many_raw(&self, items: Vec<(String, Vec<u8>)>) -> Result<(), PersistError> {
        let mut inner = self.inner.lock().unwrap();
        self.ensure_not_halted(&inner)?;
        if inner.pending_tx.is_some() {
            for (key, value) in items {
                let next_ver = inner
                    .pending_tx
                    .as_ref()
                    .and_then(|tx| tx.get(&key))
                    .or_else(|| inner.kvv.get(&key))
                    .map(|(v, _)| v + 1)
                    .unwrap_or(0);
                inner.pending_tx.as_mut().unwrap().insert(key, (next_ver, value));
            }
            Ok(())
        } else {
            let mut batch = BTreeMap::new();
            for (key, value) in items {
                let next_ver = batch
                    .get(&key)
                    .or_else(|| inner.kvv.get(&key))
                    .map(|(v, _)| v + 1)
                    .unwrap_or(0);
                batch.insert(key, (next_ver, value));
            }
            self.commit_changes_locked(&mut inner, batch, false)
        }
    }

    fn commit_changes_locked(
        &self,
        inner: &mut PersisterInner<F, N, S>,
        changes: BTreeMap<String, (u64, Vec<u8>)>,
        force_compact: bool,
    ) -> Result<(), PersistError> {
        self.ensure_not_halted(inner)?;

        // Verify hardware SE counter has not advanced unexpectedly before committing.
        let current_se = inner
            .se
            .read_counter()
            .map_err(|e| PersistError::Internal(format!("SE read_counter: {}", e)))?;
        if inner.active_sb.generation < current_se {
            return Err(self.trigger_halt(
                inner,
                HaltReason::RollbackDetected {
                    stored_gen: inner.active_sb.generation,
                    se_counter: current_se,
                },
            ));
        }
        if inner.active_sb.generation != current_se {
            return Err(self.trigger_halt(
                inner,
                HaltReason::CounterDesync {
                    stored_gen: inner.active_sb.generation,
                    se_counter: current_se,
                },
            ));
        }

        let new_gen = inner
            .active_sb
            .generation
            .checked_add(1)
            .ok_or_else(|| PersistError::Internal("generation counter overflow".to_string()))?;

        // Build candidate next canonical KVV map without mutating live map until commit succeeds.
        let mut next_kvv = inner.kvv.clone();
        let mut delta_records = Vec::with_capacity(changes.len());
        for (k, (v, val)) in changes {
            delta_records.push(KvvRecord { key: k.clone(), version: v, value: val.clone() });
            next_kvv.insert(k, (v, val));
        }

        let new_state_root = compute_state_root(&next_kvv, &inner.active_sb.signer_id);
        let encoded_delta = if delta_records.is_empty() {
            Vec::new()
        } else {
            encode_hot_log_record(new_gen, &delta_records)?
        };

        let cur_hot_len = inner.active_sb.hot_log_len as usize;
        let fram_hot_cap = inner.fram.capacity().saturating_sub(FRAM_HOT_LOG_OFFSET);
        let projected_hot_len = cur_hot_len.saturating_add(encoded_delta.len());
        let needs_compact = force_compact
            || projected_hot_len > inner.compact_threshold
            || projected_hot_len > fram_hot_cap;

        // Prepare next Superblock fields.
        let mut next_sb = inner.active_sb.clone();
        next_sb.generation = new_gen;
        next_sb.se_counter = new_gen;
        next_sb.state_root = new_state_root;

        if needs_compact {
            // Spill full encrypted canonical snapshot into the INACTIVE Ping-Pong NOR slot.
            // The active NOR slot and existing FRAM hot log stay completely untouched until
            // the new Superblock is committed!
            let next_cold_slot_b = !inner.active_sb.cold_slot_is_b();
            let nor_offset =
                if next_cold_slot_b { NOR_COLD_SLOT_B_OFFSET } else { NOR_COLD_SLOT_A_OFFSET };
            let entries: Vec<KvvRecord> = next_kvv
                .iter()
                .map(|(k, (v, val))| KvvRecord {
                    key: k.clone(),
                    version: *v,
                    value: val.clone(),
                })
                .collect();
            let payload = ColdSnapshotPayload { entries };
            let plaintext = postcard::to_allocvec(&payload)
                .map_err(|e| PersistError::SerdeError(format!("postcard cold snapshot: {}", e)))?;

            let mut storage_key = inner
                .se
                .derive_storage_key(NOR_KEY_DERIVE_CONTEXT)
                .map_err(|e| PersistError::Internal(format!("SE derive_storage_key: {}", e)))?;
            // SIV-style per-snapshot nonce & subkey derived from (storage_key, gen, offset, state_root, signer_id)
            // so even a power-loss retry at the same generation with different plaintext NEVER reuses a (key, nonce)!
            let cold_nonce = derive_cold_nonce_siv(
                &storage_key,
                new_gen,
                nor_offset,
                &new_state_root,
                &inner.active_sb.signer_id,
            );
            let mut snapshot_key = derive_cold_subkey(&storage_key, &cold_nonce);
            storage_key.zeroize();

            let aad = make_cold_aad(new_gen, &new_state_root, &inner.active_sb.signer_id);
            let cipher = ChaCha20Poly1305::new((&snapshot_key).into());
            let ciphertext = cipher
                .encrypt(&Nonce::from(cold_nonce), Payload { msg: &plaintext, aad: &aad })
                .map_err(|_| PersistError::Internal("NOR ChaCha20-Poly1305 encrypt failed".to_string()))?;
            snapshot_key.zeroize();

            if ciphertext.len() > NOR_COLD_SLOT_MAX_LEN {
                return Err(PersistError::Internal(format!(
                    "NOR cold snapshot too large: {} > {}",
                    ciphertext.len(),
                    NOR_COLD_SLOT_MAX_LEN
                )));
            }

            write_nor_slot(&mut inner.nor, nor_offset as usize, &ciphertext)
                .map_err(|e| PersistError::Internal(format!("NOR write_slot: {}", e)))?;

            let mut flags = FLAG_HAS_COLD_SNAPSHOT;
            if next_cold_slot_b {
                flags |= FLAG_COLD_SLOT_B;
            }
            next_sb.flags = flags;
            next_sb.cold_generation = new_gen;
            next_sb.cold_nor_offset = nor_offset;
            next_sb.cold_nor_len = ciphertext.len() as u32;
            next_sb.cold_nonce = cold_nonce;
            next_sb.cold_root = new_state_root;
            next_sb.hot_log_offset = FRAM_HOT_LOG_OFFSET as u32;
            next_sb.hot_log_len = 0;
        } else if !encoded_delta.is_empty() {
            // Fast path: append compact postcard delta record past previously committed hot_log_len.
            // Does NOT overwrite any byte referenced by the currently active Superblock!
            let write_offset = FRAM_HOT_LOG_OFFSET + cur_hot_len;
            inner
                .fram
                .write(write_offset, &encoded_delta)
                .map_err(|e| PersistError::Internal(format!("FRAM hot append: {}", e)))?;
            inner
                .fram
                .sync()
                .map_err(|e| PersistError::Internal(format!("FRAM hot sync: {}", e)))?;
            next_sb.hot_log_offset = FRAM_HOT_LOG_OFFSET as u32;
            next_sb.hot_log_len = projected_hot_len as u32;
        }

        // Compute hardware SE MAC binding (new_gen, new_state_root) BEFORE writing Superblock.
        next_sb.se_mac = inner
            .se
            .compute_state_mac(new_gen, &new_state_root)
            .map_err(|e| PersistError::Internal(format!("SE compute_state_mac: {}", e)))?;

        // Write INACTIVE Ping-Pong Superblock (A <-> B) with commit sentinel written LAST.
        let target_slot_b = !inner.active_slot_b;
        let sb_offset =
            if target_slot_b { FRAM_SUPERBLOCK_B_OFFSET } else { FRAM_SUPERBLOCK_A_OFFSET };
        write_superblock(&mut inner.fram, sb_offset, &next_sb)
            .map_err(|e| PersistError::Internal(format!("FRAM write_superblock: {}", e)))?;

        // Atomically advance hardware ATECC608B monotonic counter as the final commit seal.
        let incremented = inner
            .se
            .increment_counter()
            .map_err(|e| PersistError::Internal(format!("SE increment_counter: {}", e)))?;
        if incremented != new_gen {
            return Err(self.trigger_halt(
                inner,
                HaltReason::CounterDesync { stored_gen: new_gen, se_counter: incremented },
            ));
        }

        // Commit succeeded durably across FRAM, NOR (if compacted), and SE! Update RAM state.
        inner.kvv = next_kvv;
        inner.active_sb = next_sb;
        inner.active_slot_b = target_slot_b;
        if needs_compact {
            inner.compaction_count += 1;
        }
        Ok(())
    }
}

impl<F: FramHal, N: NorFlashHal, S: SeCounterHal> Persist for FramKvvPersister<F, N, S> {
    fn enter(&self) -> Result<(), PersistError> {
        let mut inner = self.inner.lock().unwrap();
        self.ensure_not_halted(&inner)?;
        if inner.pending_tx.is_some() {
            return Err(PersistError::Internal("nested persister enter()".to_string()));
        }
        inner.pending_tx = Some(BTreeMap::new());
        Ok(())
    }

    fn prepare(&self) -> Mutations {
        let inner = self.inner.lock().unwrap();
        let Some(ref tx) = inner.pending_tx else {
            return Mutations::new();
        };
        Mutations::from_vec(
            tx.iter()
                .map(|(k, (v, val))| (k.clone(), (*v, val.clone())))
                .collect(),
        )
    }

    fn commit(&self) -> Result<(), PersistError> {
        let mut inner = self.inner.lock().unwrap();
        self.ensure_not_halted(&inner)?;
        let Some(tx) = inner.pending_tx.take() else {
            return Ok(());
        };
        if tx.is_empty() {
            return Ok(());
        }
        self.commit_changes_locked(&mut inner, tx, false)
    }

    fn put_batch_unlogged(&self, muts: Mutations) -> Result<(), PersistError> {
        let mut inner = self.inner.lock().unwrap();
        self.ensure_not_halted(&inner)?;
        if inner.pending_tx.is_some() {
            return Err(PersistError::Internal(
                "put_batch_unlogged called inside transaction".to_string(),
            ));
        }
        let mut changes = BTreeMap::new();
        for (k, (v, val)) in muts.into_iter() {
            changes.insert(k, (v, val));
        }
        if changes.is_empty() {
            return Ok(());
        }
        self.commit_changes_locked(&mut inner, changes, false)
    }

    fn new_node(
        &self,
        node_id: &PublicKey,
        config: &NodeConfig,
        state: &NodeState,
    ) -> Result<(), PersistError> {
        let state_key = make_key(NODE_STATE_PREFIX, &node_id.serialize());
        let state_entry: NodeStateEntry = state.into();
        let state_val = postcard_ser(&state_entry)?;

        let entry_key = make_key(NODE_ENTRY_PREFIX, &node_id.serialize());
        let entry = PersistNodeEntry {
            key_derivation_style: config.key_derivation_style as u8,
            network: config.network.to_string(),
        };
        let entry_val = postcard_ser(&entry)?;

        self.put_many_raw(vec![(state_key, state_val), (entry_key, entry_val)])
    }

    fn update_node(&self, node_id: &PublicKey, state: &NodeState) -> Result<(), PersistError> {
        let key = make_key(NODE_STATE_PREFIX, &node_id.serialize());
        let entry: NodeStateEntry = state.into();
        let value = postcard_ser(&entry)?;
        self.put_raw(key, value)
    }

    fn delete_node(&self, node_id: &PublicKey) -> Result<(), PersistError> {
        let id = node_id.serialize();
        self.put_many_raw(vec![
            (make_key(NODE_ENTRY_PREFIX, &id), Vec::new()),
            (make_key(NODE_STATE_PREFIX, &id), Vec::new()),
        ])
    }

    fn new_channel(&self, node_id: &PublicKey, stub: &ChannelStub) -> Result<(), PersistError> {
        let key = make_key2(CHANNEL_PREFIX, &node_id.serialize(), stub.id0.as_slice());
        let entry = ChannelEntry {
            channel_value_satoshis: 0,
            channel_setup: None,
            id: None,
            enforcement_state: EnforcementState::new(0),
            blockheight: Some(stub.blockheight),
        };
        let value = postcard_ser(&entry)?;
        self.put_raw(key, value)
    }

    fn delete_channel(
        &self,
        node_id: &PublicKey,
        channel_id: &ChannelId,
    ) -> Result<(), PersistError> {
        let key = make_key2(CHANNEL_PREFIX, &node_id.serialize(), channel_id.as_slice());
        self.put_raw(key, Vec::new())
    }

    fn new_tracker(
        &self,
        node_id: &PublicKey,
        tracker: &ChainTracker<ChainMonitor>,
    ) -> Result<(), PersistError> {
        self.update_tracker(node_id, tracker)
    }

    fn update_tracker(
        &self,
        node_id: &PublicKey,
        tracker: &ChainTracker<ChainMonitor>,
    ) -> Result<(), PersistError> {
        let key = make_key(NODE_TRACKER_PREFIX, &node_id.serialize());
        let model: ChainTrackerEntry = tracker.into();
        let value = postcard_ser(&model)?;
        self.put_raw(key, value)
    }

    fn get_tracker(
        &self,
        node_id: PublicKey,
        validator_factory: Arc<dyn ValidatorFactory>,
    ) -> Result<(ChainTracker<ChainMonitor>, Vec<ChainTrackerListenerEntry>), PersistError> {
        let key = make_key(NODE_TRACKER_PREFIX, &node_id.serialize());
        let (_ver, bytes) = self
            .get_raw(&key)?
            .ok_or_else(|| PersistError::NotFound("tracker not found".to_string()))?;
        if bytes.is_empty() {
            return Err(PersistError::NotFound("tracker deleted".to_string()));
        }
        let model: ChainTrackerEntry = postcard_de(&bytes)?;
        Ok(model.into_tracker(node_id, validator_factory))
    }

    fn update_channel(&self, node_id: &PublicKey, channel: &Channel) -> Result<(), PersistError> {
        let key = make_key2(CHANNEL_PREFIX, &node_id.serialize(), channel.id0.as_slice());
        let entry = ChannelEntry {
            channel_value_satoshis: channel.setup.channel_value_sat,
            channel_setup: Some(channel.setup.clone()),
            id: channel.id.clone(),
            enforcement_state: channel.enforcement_state.clone(),
            blockheight: None,
        };
        let value = postcard_ser(&entry)?;
        self.put_raw(key, value)
    }

    fn get_channel(
        &self,
        node_id: &PublicKey,
        channel_id: &ChannelId,
    ) -> Result<ChannelEntry, PersistError> {
        let key = make_key2(CHANNEL_PREFIX, &node_id.serialize(), channel_id.as_slice());
        let (_ver, bytes) = self
            .get_raw(&key)?
            .ok_or_else(|| PersistError::NotFound("channel not found".to_string()))?;
        if bytes.is_empty() {
            return Err(PersistError::NotFound("channel deleted".to_string()));
        }
        postcard_de(&bytes)
    }

    fn get_node_channels(
        &self,
        node_id: &PublicKey,
    ) -> Result<Vec<(ChannelId, ChannelEntry)>, PersistError> {
        let prefix = make_key(CHANNEL_PREFIX, &node_id.serialize()) + SEPARATOR;
        let mut res = Vec::new();
        for (key, (_ver, value)) in self.get_prefix_raw(&prefix)? {
            if value.is_empty() {
                continue;
            }
            let suffix = extract_key_suffix(&prefix, &key)?;
            let channel_id = ChannelId::new(&suffix);
            let entry: ChannelEntry = postcard_de(&value)?;
            res.push((channel_id, entry));
        }
        Ok(res)
    }

    fn update_node_allowlist(
        &self,
        node_id: &PublicKey,
        allowlist: Vec<String>,
    ) -> Result<(), PersistError> {
        let key = make_key(ALLOWLIST_PREFIX, &node_id.serialize());
        let entry = AllowlistItemEntry { allowlist };
        let value = postcard_ser(&entry)?;
        self.put_raw(key, value)
    }

    fn get_node_allowlist(&self, node_id: &PublicKey) -> Result<Vec<String>, PersistError> {
        let key = make_key(ALLOWLIST_PREFIX, &node_id.serialize());
        let Some((_ver, bytes)) = self.get_raw(&key)? else {
            return Ok(Vec::new());
        };
        if bytes.is_empty() {
            return Ok(Vec::new());
        }
        let entry: AllowlistItemEntry = postcard_de(&bytes)?;
        Ok(entry.allowlist)
    }

    fn get_nodes(&self) -> Result<Vec<(PublicKey, CoreNodeEntry)>, PersistError> {
        let prefix = format!("{}{}", NODE_ENTRY_PREFIX, SEPARATOR);
        let mut res = Vec::new();
        for (key, (_ver, value)) in self.get_prefix_raw(&prefix)? {
            if value.is_empty() {
                continue;
            }
            let suffix = extract_key_suffix(&prefix, &key)?;
            let node_id = PublicKey::from_slice(&suffix)
                .map_err(|e| PersistError::SerdeError(format!("invalid node_id key: {}", e)))?;
            let entry: PersistNodeEntry = postcard_de(&value)?;

            let state_bytes = self
                .get_raw(&make_key(NODE_STATE_PREFIX, &node_id.serialize()))?
                .ok_or_else(|| PersistError::NotFound("node state not found".to_string()))?
                .1;
            let state_entry: NodeStateEntry = postcard_de(&state_bytes)?;

            let network: Network = entry
                .network
                .parse()
                .map_err(|_| PersistError::SerdeError(format!("invalid network: {}", entry.network)))?;

            let allowlist = self
                .get_node_allowlist(&node_id)
                .unwrap_or_default()
                .into_iter()
                .map(|s| Allowable::from_str(&s, network))
                .collect::<Result<Vec<Allowable>, _>>()
                .map_err(|e| PersistError::SerdeError(format!("invalid allowlist: {}", e)))?;

            let state = NodeState::restore(
                state_entry.invoices,
                state_entry.issued_invoices,
                state_entry.preimages,
                0,
                state_entry.velocity_control.into(),
                state_entry.fee_velocity_control.into(),
                state_entry.dbid_high_water_mark,
                allowlist,
            );
            res.push((
                node_id,
                CoreNodeEntry {
                    key_derivation_style: entry.key_derivation_style,
                    network: entry.network,
                    state,
                },
            ));
        }
        Ok(res)
    }

    fn clear_database(&self) -> Result<(), PersistError> {
        // Note: On anti-rollback hardware, clearing keys STILL advances generation + SE counter
        // so an attacker can never reset the monotonic counter back to zero!
        let mut inner = self.inner.lock().unwrap();
        self.ensure_not_halted(&inner)?;
        if inner.pending_tx.is_some() {
            return Err(PersistError::Internal(
                "cannot clear_database with active transaction".to_string(),
            ));
        }
        let mut tombstones = BTreeMap::new();
        for (k, (v, _)) in inner.kvv.iter() {
            tombstones.insert(k.clone(), (v + 1, Vec::new()));
        }
        if tombstones.is_empty() {
            return Ok(());
        }
        self.commit_changes_locked(&mut inner, tombstones, true)
    }

    fn begin_replication(&self) -> Result<Mutations, PersistError> {
        let inner = self.inner.lock().unwrap();
        self.ensure_not_halted(&inner)?;
        let entries = inner
            .kvv
            .iter()
            .map(|(k, (v, val))| (k.clone(), (*v, val.clone())))
            .collect();
        Ok(Mutations::from_vec(entries))
    }

    fn signer_id(&self) -> SignerId {
        self.inner.lock().unwrap().active_sb.signer_id
    }
}

/// Compact `postcard` serializer helper (ZERO `serde_json`!).
pub fn postcard_ser<T: ?Sized + Serialize>(value: &T) -> Result<Vec<u8>, PersistError> {
    postcard::to_allocvec(value).map_err(|e| PersistError::SerdeError(format!("postcard ser: {}", e)))
}

/// Compact `postcard` deserializer helper.
pub fn postcard_de<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, PersistError> {
    postcard::from_bytes(bytes).map_err(|e| PersistError::SerdeError(format!("postcard de: {}", e)))
}

fn make_key(prefix: &str, key: &[u8]) -> String {
    format!("{}/{}", prefix, hex::encode(key))
}

fn make_key2(prefix: &str, key1: &[u8], key2: &[u8]) -> String {
    format!("{}/{}/{}", prefix, hex::encode(key1), hex::encode(key2))
}

fn extract_key_suffix(prefix: &str, key: &str) -> Result<Vec<u8>, PersistError> {
    let suffix = key
        .strip_prefix(prefix)
        .ok_or_else(|| PersistError::Internal("key missing expected prefix".to_string()))?;
    hex::decode(suffix)
        .map_err(|e| PersistError::SerdeError(format!("invalid hex key suffix: {}", e)))
}

/// Deterministic SHA-256 commitment over `signer_id` and all `(key, version, value)` entries in canonical order.
fn compute_state_root(kvv: &BTreeMap<String, (u64, Vec<u8>)>, signer_id: &SignerId) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"btc-vls-hw-box/state-root/v1");
    hasher.update(signer_id);
    hasher.update((kvv.len() as u64).to_be_bytes());
    for (key, (version, val)) in kvv.iter() {
        hasher.update((key.len() as u32).to_be_bytes());
        hasher.update(key.as_bytes());
        hasher.update(version.to_be_bytes());
        hasher.update((val.len() as u32).to_be_bytes());
        hasher.update(val);
    }
    let digest = hasher.finalize();
    let mut root = [0u8; 32];
    root.copy_from_slice(&digest);
    root
}

/// SIV-style deterministic per-snapshot nonce derived from key material, generation, slot offset,
/// canonical state root, and signer ID — guarantees zero AEAD nonce reuse even across crash retries.
fn derive_cold_nonce_siv(
    storage_key: &[u8; 32],
    cold_generation: u64,
    nor_offset: u32,
    cold_root: &[u8; 32],
    signer_id: &SignerId,
) -> [u8; 12] {
    let mut h = Sha256::new();
    h.update(b"btc-vls-hw-box/cold-nonce/v1");
    h.update(storage_key);
    h.update(cold_generation.to_be_bytes());
    h.update(nor_offset.to_be_bytes());
    h.update(cold_root);
    h.update(signer_id);
    let mut digest = h.finalize();
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&digest[..12]);
    digest.as_mut_slice().zeroize();
    nonce
}

/// Derive a per-snapshot ChaCha20-Poly1305 subkey bound to `cold_nonce`.
fn derive_cold_subkey(storage_key: &[u8; 32], cold_nonce: &[u8; 12]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"btc-vls-hw-box/cold-subkey/v1");
    h.update(storage_key);
    h.update(cold_nonce);
    let mut digest = h.finalize();
    let mut subkey = [0u8; 32];
    subkey.copy_from_slice(&digest);
    digest.as_mut_slice().zeroize();
    subkey
}

fn make_cold_aad(cold_generation: u64, cold_root: &[u8; 32], signer_id: &SignerId) -> [u8; 67] {
    let mut aad = [0u8; 67];
    aad[0..11].copy_from_slice(NOR_AAD_PREFIX);
    aad[11..19].copy_from_slice(&cold_generation.to_be_bytes());
    aad[19..51].copy_from_slice(cold_root);
    aad[51..67].copy_from_slice(signer_id);
    aad
}

fn encode_hot_log_record(generation: u64, entries: &[KvvRecord]) -> Result<Vec<u8>, PersistError> {
    let body = postcard_ser(entries)?;
    let mut out = Vec::with_capacity(4 + 8 + 4 + body.len() + 4);
    out.extend_from_slice(&HOT_RECORD_MAGIC);
    out.extend_from_slice(&generation.to_be_bytes());
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&body);
    let crc = crc32fast::hash(&out);
    out.extend_from_slice(&crc.to_be_bytes());
    Ok(out)
}

fn replay_fram_hot_log<F: FramHal>(
    fram: &mut F,
    sb: &Superblock,
    kvv: &mut BTreeMap<String, (u64, Vec<u8>)>,
) -> Result<(), HaltReason> {
    let offset = sb.hot_log_offset as usize;
    let len = sb.hot_log_len as usize;
    if offset < FRAM_HOT_LOG_OFFSET || offset.saturating_add(len) > fram.capacity() {
        return Err(HaltReason::FramHotLogCorrupted { generation: sb.generation });
    }
    let mut buf = vec![0u8; len];
    fram.read(offset, &mut buf)
        .map_err(|e| HaltReason::HardwareFault(format!("FRAM read hot log: {}", e)))?;

    let mut pos = 0usize;
    let mut last_rec_gen = sb.cold_generation;
    while pos < buf.len() {
        if pos + 16 > buf.len() {
            return Err(HaltReason::FramHotLogCorrupted { generation: sb.generation });
        }
        if buf[pos..pos + 4] != HOT_RECORD_MAGIC {
            return Err(HaltReason::FramHotLogCorrupted { generation: sb.generation });
        }
        let rec_gen = u64::from_be_bytes(buf[pos + 4..pos + 12].try_into().unwrap());
        if rec_gen <= last_rec_gen || rec_gen > sb.generation {
            return Err(HaltReason::FramHotLogCorrupted { generation: sb.generation });
        }
        let body_len = u32::from_be_bytes(buf[pos + 12..pos + 16].try_into().unwrap()) as usize;
        let rec_end = pos
            .checked_add(16)
            .and_then(|x| x.checked_add(body_len))
            .and_then(|x| x.checked_add(4))
            .ok_or(HaltReason::FramHotLogCorrupted { generation: sb.generation })?;
        if rec_end > buf.len() {
            return Err(HaltReason::FramHotLogCorrupted { generation: sb.generation });
        }
        let expected_crc =
            u32::from_be_bytes(buf[rec_end - 4..rec_end].try_into().unwrap());
        let actual_crc = crc32fast::hash(&buf[pos..rec_end - 4]);
        if actual_crc != expected_crc {
            return Err(HaltReason::FramHotLogCorrupted { generation: sb.generation });
        }
        let entries: Vec<KvvRecord> = postcard::from_bytes(&buf[pos + 16..rec_end - 4])
            .map_err(|_| HaltReason::FramHotLogCorrupted { generation: sb.generation })?;
        for rec in entries {
            kvv.insert(rec.key, (rec.version, rec.value));
        }
        last_rec_gen = rec_gen;
        pos = rec_end;
    }
    Ok(())
}

fn read_and_decrypt_cold_snapshot<N: NorFlashHal, S: SeCounterHal>(
    nor: &mut N,
    se: &mut S,
    sb: &Superblock,
) -> Result<Vec<KvvRecord>, HaltReason> {
    let offset = sb.cold_nor_offset as usize;
    let len = sb.cold_nor_len as usize;
    if !(16..=NOR_COLD_SLOT_MAX_LEN).contains(&len)
        || offset.saturating_add(len) > nor.capacity()
    {
        return Err(HaltReason::NorSnapshotAuthFailed { cold_generation: sb.cold_generation });
    }
    let mut ciphertext = vec![0u8; len];
    nor.read(offset, &mut ciphertext)
        .map_err(|e| HaltReason::HardwareFault(format!("NOR read cold snapshot: {}", e)))?;

    let mut storage_key = se
        .derive_storage_key(NOR_KEY_DERIVE_CONTEXT)
        .map_err(|e| HaltReason::HardwareFault(format!("SE derive_storage_key: {}", e)))?;
    let expected_nonce = derive_cold_nonce_siv(
        &storage_key,
        sb.cold_generation,
        sb.cold_nor_offset,
        &sb.cold_root,
        &sb.signer_id,
    );
    if !bool::from(expected_nonce.ct_eq(&sb.cold_nonce)) {
        storage_key.zeroize();
        return Err(HaltReason::NorSnapshotAuthFailed { cold_generation: sb.cold_generation });
    }
    let mut snapshot_key = derive_cold_subkey(&storage_key, &sb.cold_nonce);
    storage_key.zeroize();

    let aad = make_cold_aad(sb.cold_generation, &sb.cold_root, &sb.signer_id);
    let cipher = ChaCha20Poly1305::new((&snapshot_key).into());
    let plaintext = cipher
        .decrypt(&Nonce::from(sb.cold_nonce), Payload { msg: &ciphertext, aad: &aad })
        .map_err(|_| HaltReason::NorSnapshotAuthFailed { cold_generation: sb.cold_generation })?;
    snapshot_key.zeroize();

    let payload: ColdSnapshotPayload = postcard::from_bytes(&plaintext)
        .map_err(|_| HaltReason::NorSnapshotAuthFailed { cold_generation: sb.cold_generation })?;
    Ok(payload.entries)
}

fn write_nor_slot<N: NorFlashHal>(
    nor: &mut N,
    slot_offset: usize,
    data: &[u8],
) -> Result<(), HalError> {
    let sector = nor.sector_size();
    if sector == 0 || slot_offset % sector != 0 {
        return Err(HalError::Unaligned);
    }
    if slot_offset.saturating_add(data.len()) > nor.capacity() {
        return Err(HalError::OutOfBounds);
    }
    let sectors_needed = data.len().div_ceil(sector);
    for i in 0..sectors_needed {
        nor.erase_sector(slot_offset + i * sector)?;
    }
    nor.program(slot_offset, data)?;
    nor.sync()
}

fn read_superblock<F: FramHal>(
    fram: &mut F,
    offset: usize,
) -> Result<Option<Superblock>, HaltReason> {
    let mut buf = [0u8; SUPERBLOCK_LEN];
    fram.read(offset, &mut buf)
        .map_err(|e| HaltReason::HardwareFault(format!("FRAM read superblock: {}", e)))?;
    Ok(Superblock::decode(&buf))
}

fn write_superblock<F: FramHal>(
    fram: &mut F,
    offset: usize,
    sb: &Superblock,
) -> Result<(), HaltReason> {
    let raw = sb.encode();
    // Write body + CRC32 first, sync, then write the final 4-byte commit sentinel so any
    // mid-write power loss leaves an invalid sentinel or CRC32!
    fram.write(offset, &raw[..SUPERBLOCK_LEN - 4])
        .map_err(|e| HaltReason::HardwareFault(format!("FRAM write superblock body: {}", e)))?;
    fram.sync()
        .map_err(|e| HaltReason::HardwareFault(format!("FRAM sync superblock body: {}", e)))?;
    fram.write(offset + SUPERBLOCK_LEN - 4, &raw[SUPERBLOCK_LEN - 4..])
        .map_err(|e| HaltReason::HardwareFault(format!("FRAM write superblock sentinel: {}", e)))?;
    fram.sync()
        .map_err(|e| HaltReason::HardwareFault(format!("FRAM sync superblock sentinel: {}", e)))?;
    Ok(())
}

fn invalidate_superblock<F: FramHal>(fram: &mut F, offset: usize) -> Result<(), HaltReason> {
    fram.write(offset, &[0u8; 4])
        .map_err(|e| HaltReason::HardwareFault(format!("FRAM invalidate superblock: {}", e)))?;
    fram.sync()
        .map_err(|e| HaltReason::HardwareFault(format!("FRAM sync invalidate: {}", e)))?;
    Ok(())
}
