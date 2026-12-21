# Security Threat Model — BTC VLS Hardware Box (Rev 1.0)

**Scope:** This document defines the security boundaries, adversary capabilities, enforced mitigations, verified red-team test vectors, and honest residual risks for the BTC VLS Hardware Box operating with a **Core Lightning (CLN)** (or experimental LDK) routing node.

---

## 1. Security Objectives & Trust Boundaries

The fundamental goal of the BTC VLS Hardware Box is **Zero-Trust Key & Policy Isolation for 24/7 Lightning Routing Nodes**:

1. **No Private Key Exfiltration:** BIP-32/BIP-39 root seed, node private key, and per-channel funding/commitment secrets never leave the hardware signer.
2. **Compromised Host Containment:** Complete `root` compromise of the internet-facing Lightning node host (`lightningd`, OS kernel, `vls-hw-proxy`, and local disk) **cannot** drain channel funds to an attacker address, burn balances via excessive fees, forge unbalanced HTLCs, or force-sign revoked commitments.
3. **Monotonic State Integrity (Anti-Rollback):** Neither sudden power loss nor physical cloning/replaying of older FRAM/Flash images can roll back channel revocation state or trick the signer into double-signing a superseded commitment transaction.
4. **Physical Human Authority for High-Impact Actions:** Routine balanced HTLC routing proceeds automatically 24/7 within strict velocity/policy bounds, while out-of-policy sweeps, unknown destinations, anchor spends, and policy modifications require **physical presence** (verifying details on the device screen and pressing the mechanical `CONFIRM` button, gated by the physical mode switch).

### Trust Boundary Diagram

```
+-------------------------------------+          +---------------------------------------------+
| UNTRUSTED ZONE: Lightning Node Host |          | TRUSTED HARDWARE BOUNDARY: VLS Hardware Box |
| (Internet-facing Linux / CLN)       |          | STM32H743VIT6 + FM25V10 FRAM + ATECC608B    |
|                                     |  Noise   |                                             |
|  lightningd <-> vls-hw-proxy        |  XK over |  [Isolation Moat: 1500Vrms Eth / 2500Vrms   |
|  + bitcoind / TXOO proof fetcher    | ========>|   USB] -> vls-hw-transport (<=1 MiB frames) |
|                                     |  Eth/USB |        -> SignerEngine (vls-core / txoo)    |
|  Assumed FULLY COMPROMISED by       |          |        -> HardwareApprover (ST7789+Buttons) |
|  remote attacker with root access.  |          |        -> FramKvvPersister (Ping-Pong + SE) |
+-------------------------------------+          +---------------------------------------------+
```

---

## 2. Adversary Profiles

| ID | Adversary | Capabilities | Primary Attack Goal |
| :--- | :--- | :--- | :--- |
| **A1** | **Remote Node-Host Attacker** | Full `root` shell on CLN server; modifies `lightningd`, `vls-hw-proxy`, channel DB, and `bitcoind` RPC responses; sends arbitrary VLS wire messages. | Drain funds via malicious mutual-close/sweep, unbalanced HTLCs, CLTV theft, fee burning, or revoked commitment signing. |
| **A2** | **LAN / Network MITM** | Controls switches, routers, or USB host cabling between CLN host and VLS Hardware Box; sniffs, injects, replays, or drops packets. | Hijack signing session, inject unauthorized requests, DoS memory via malformed/oversized frames (`#596`, `#597`). |
| **A3** | **Chain-Feed / Sybil Attacker** | Controls or isolates the host's `bitcoind` and feeds fabricated/stale block headers or omits rival force-close transactions. | Hide on-chain breach/force-close until CSV timelock expires, or manipulate chain-tip timestamps. |
| **A4** | **Transient Physical / Evil-Maid Attacker** | Gains temporary physical access to the powered-off or unattended box; attempts to read/overwrite SPI FRAM (`FM25V10`) or QSPI NOR Flash (`W25Q64JV`) with an earlier snapshot, or injects malicious firmware. | Roll back channel state to elicit a revoked commitment signature (triggering LN penalty theft) or extract keys from Flash/FRAM. |
| **A5** | **Power & Electrical Fault Adversary** | Abruptly cuts power mid-write, injects voltage spikes/reverse polarity on DC input (`6–36 V` DC, UVLO to `4.5 V`), or induces ground loops across Ethernet/USB. | Corrupt channel state into a stranded/unrecoverable condition, permanently brick signer hardware, or bypass logic via brownout. |
| **A6** | **Advanced Invasive Lab Attacker** | Decapsulates STM32H743/ATECC608B dies, performs EM/power side-channel analysis (DPA/SPA) or laser/voltage fault injection (FI) with prolonged physical possession. | Extract seed material from MCU SRAM/Flash or glitch policy checks. *(See Section 5 for honest residual risks.)* |

---

## 3. Threat-by-Threat Mitigation Matrix

### 3.1 Compromised CLN Host Attacks (Adversary A1)

| Attack Vector | VLS / Hardware Box Defense | Policy / Enforcement Layer |
| :--- | :--- | :--- |
| **Malicious Sweep / Mutual-Close to Attacker Address** | `SimplePolicy` rejects any on-chain output not in the signed allowlist unless `HardwareApprover::approve_onchain` displays exact destination address, output amount, and fee on the 2.0" ST7789 screen and receives a physical `CONFIRM` button press. Default-deny on timeout or `REJECT`. | `vls-core` `SimplePolicy` + `HardwareApprover` |
| **Unbalanced HTLC Routing (Value Extraction)** | `EnforceBalance` + `policy-commitment-htlc-routing-balance` ensures outgoing routed value never exceeds incoming routed value minus permitted fee tolerances across linked channels. | `vls-core` `SimplePolicy` (`EnforceBalance`) |
| **Inverted / Malicious CLTV Expiry Delta** | `policy-commitment-htlc-cltv-range` enforces strict min/max CLTV bounds and outgoing-vs-incoming CLTV expiry delta so the host cannot steal HTLCs via expiry race. | `vls-core` `SimplePolicy` |
| **Excessive Miner Fee Burn** | `policy-commitment-fee-range` caps commitment and sweep feerates against configured min/max sat/vB limits. | `vls-core` `SimplePolicy` |
| **Rapid Drain via Authorized Small Payments** | `VelocityControl` enforces rolling satoshi spend limits per time interval (e.g., per hour/day), backed by the tamper-resistant VBAT hardware RTC + chain-tip monotonic floor (`timeless_workaround` strictly disabled). | `vls-core` `VelocityControl` + `RtcClockHal` |
| **Channel DBID Reuse / Confusion** | `policy-channel-original-channel-id-reuse` prevents the host from re-binding an existing channel identifier to overwrite or confuse channel state. | `vls-core` `Node` / `Channel` validator |
| **Revoked Commitment Re-Signing** | VLS channel state tracks strictly advancing `next_holder_commit_num` / `next_counterparty_commit_num` persisted atomically in FRAM before any signature is released (`enter() -> handle() -> prepare() -> commit()`). Attempting to sign an older commitment number is unconditionally rejected. | `SignerEngine` + `FramKvvPersister` |
| **`SignAnchorspend` / Unapproved Destination Crash (`#488`)** | Unlike upstream `vls-signer-stm32` which panics in ENFORCING mode, `HardwareApprover` intercepts unapproved on-chain/anchor spends cleanly, presents transaction summary on screen, and requires physical confirmation or returns a structured rejection without crashing the signer. | `vls-hw-core` `HardwareApprover` |
| **Host Attempts to Lower Policy or Add Allowlist Entry** | Policy/allowlist mutations are hard-blocked while the physical 3-position SP3T slide switch (`PE4`/`PE5`) is in `ENFORCING` `(1,1)` position (fail-safe open-circuit default). Changes require physically sliding the switch to `SETUP` `(1,0)` (or `RECOVERY` `(0,1)` for sweeps) plus on-device `CONFIRM` approval. Shorting both lines `(0,0)` triggers `FAULT_HALT`, immediately halting all signing as a physical tamper defense. | `ModeSwitchHal` physical GPIO lock |

### 3.2 LAN / Cable MITM & Protocol Fuzzing (Adversary A2)

- **Mutual Authentication & Encryption:** All VLS traffic over Ethernet TCP (and optional USB serial) runs inside a **`Noise_XK_25519_ChaChaPoly_BLAKE2s`** encrypted channel (`vls-hw-transport`, domain prologue `b"btc-vls-hw-box/noise-xk/v1"`). The hardware box stores the paired host's static X25519 public key during physical `SETUP` pairing. During handshake message 3, the responder completes `se = DH(e, rs)` and decrypts/authenticates the payload **before** running a constant-time peer allowlist comparison, preventing an unauthenticated LAN attacker from using error responses or timing as a pubkey-probing oracle.
- **Bounded Frame Decoding, UTF-8 Display Safety & Transport Timeouts (Mitigating `#596` & `#597`):** Frame headers enforce an explicit **1 MiB maximum frame length** (preventing both the upstream `128 KiB` serial proxy panic in `#597` and unbounded allocation OOM attacks in `#596`). Serial transport adds COBS framing + CRC32 integrity verification before passing payloads to Noise decryption. Inside `vls-hw-core::SignerEngine`, `prevalidate_message` rejects malformed host fields (invalid UTF-8 `Ping`/`SignInvoice` HRP, invalid `Ecdh` pubkeys, malformed `AddBlock`/`RemoveBlock`, malformed PSBT `redeem_script`/derivation fields) with clean `ProtocolError` responses so a compromised host cannot panic-crash bare-metal firmware. On the STM32H7 target, ST7789 display rendering uses char-boundary-safe UTF-8 slicing (preventing panics on multi-byte BOLT11 descriptions), `EthTcpIo` / `UsbCdcIo` enforce 30 s idle timeouts with TCP abort so stalled peers cannot wedge `tick_watchdog()`, and `signer_id` is derived via `SHA256("BTC-VLS-HW-BOX/SIGNER-ID-V1" || node_seed)[0..16]` with explicit stack/DRBG `zeroize` and isolated ATECC608B Slots 2/3 so zero plaintext seed bytes ever reach external FRAM or NOR.

### 3.3 Sybil Chain-Feed & Eclipse Attacks (Adversary A3)

- **Independent Header & TXOO UTXO Proof Validation:** The signer does not trust the host's claims about confirmations or spent outputs; it validates Proof-of-Work block headers (`MAX_REORG_SIZE = 100`, `tracker_size_workaround` strictly disabled) and cryptographic **TXOO (TXO Oracle)** attestations signed by independent oracle pubkey(s) configured at setup.
- **Heartbeat Dead-Man Switch:** `vls-hw-core` monitors continuous chain progress against the VBAT-backed hardware RTC (`32.768 kHz` LSE crystal + coin cell). If new valid headers stall beyond the configured interval or observed difficulty/block-rate drops sharply (indicating an eclipse or >25% hashrate stall anomaly), the box raises an audible buzzer + red LED + screen Sybil alarm and halts auto-approval of sensitive operations until operator intervention.

### 3.4 Physical Storage Extraction & Rollback Attacks (Adversary A4)

- **Atomic Ping-Pong FRAM Commits:** Active VLS state commits alternate between Slot A and Slot B in the 128 KiB SPI FRAM (`FM25V10-GTR`). Each record contains a strictly monotonic `u64` generation counter, compact `postcard` payload, and CRC32 checksum.
- **Hardware Monotonic Anti-Rollback (ATECC608B):** On every committed state advancement, `FramKvvPersister` binds `signer_id` + the committed state root hash and generation counter against `SeCounterHal` (hardware monotonic counter + MAC in the **ATECC608B** Secure Element) and enforces `active_sb.se_counter == active_sb.generation` and constant-time `signer_id` matching on boot.
  - **1-Version Rollback Detection & Fail-Closed Commit Faults:** If an attacker snapshots FRAM and QSPI NOR Flash at generation `g = 10`, allows the node to advance to `g = 20`, and flashes the `g = 10` image back onto FRAM/Flash, boot-time verification immediately observes `fram_gen < se_counter` (or MAC mismatch) and **hard-halts all signing permanently** until explicit operator `RECOVERY` mode intervention. Likewise, **any** FRAM/SE `commit()` failure during live operation permanently latches halt across both `FramKvvPersister` and `SignerEngine` so in-memory VLS state can never diverge from durable storage.
- **Authenticated Encrypted Cold Spill (SIV Nonce & Per-Snapshot Subkey):** Cold channel snapshots spilled to external 64 Mbit QSPI NOR Flash (`W25Q64JV`) are encrypted and authenticated with **ChaCha20-Poly1305** using an SIV-style deterministic nonce (`SHA256(domain || storage_key || cold_generation || nor_offset || cold_root || signer_id)`) and a per-snapshot derived subkey (both zeroized after use). This eliminates AEAD nonce reuse even if power fails after writing a NOR cold slot and before incrementing the SE monotonic counter, and blocks silent tampering or replay of external Flash images.
- **Debug Port Hardening:** The internal 6-pin SWD header is unpopulated inside the bolted enclosure; production deployment instructions enable STM32H7 Readout Protection (**RDP Level 1/2** — note Level 2 is irreversible) once firmware is verified.

### 3.5 Power-Loss Tearing & Electrical Faults (Adversary A5)

- **Atomic Write-Ahead / Ping-Pong Invariant:** Because Slot A and Slot B alternate and are only promoted after full CRC32 verification and commit marker write, a power cut at *any* byte offset leaves the previous valid slot intact. On reboot, the signer cleanly recovers the last committed generation with zero stranded `enter()/prepare()` mutations.
- **4-Stage Protected Power Input (`6.0 V – 36.0 V DC` continuous, UVLO hold-up to `4.5 V`):**
  1. Resettable **PPTC** fuse (`F1` `1812L110/48QR`, `1.1 A hold / 2.2 A trip, 48 V`) limits fault current.
  2. **SMBJ36A** TVS diode (`D1`, `36 V` standoff, `600 W`, `58.1 V` max clamp) absorbs inductive/ESD surges.
  3. **FDD5614P PMOS** (`Q1`, `-60 V / -15 A` TO-252 — rated above both `-36 V` reverse wiring and `58.1 V` TVS clamp) with **BZT52C12** `12 V` Zener `Vgs` clamp (`|Vgs| <= 12.7 V` vs `±20 V` max) blocks reversed supply wiring cleanly.
  4. **LM5164DDAR** (`U1`, `100 V / 1 A`) wide-voltage synchronous buck + `SY8089AAAC` (`U2`) 3.3V stage + MCU Programmable Voltage Detector (PVD) / Brown-Out Reset (BOR) halts execution cleanly before SRAM/FRAM corruption on voltage sag.
- **Galvanic Isolation Moats:** `LAN8720A` + `HR911105A` provides **1500 Vrms** magnetic isolation on Ethernet across all 4 PCB layers; the optional Pro SKU populates `ADuM3160BRWZ` + `B0505S-1WR3` for **2500 Vrms** galvanic USB-C isolation, eliminating ground loops and host electrical surges.

---

## 4. Verified Adversarial Red-Team Test Matrix

Every threat vector above is exercised automatically in our local PC/WSL2 test harness (`sim/harness/src/bin/sim_adversarial.rs`, aggregated in `sim/reports/latest_benchmark.json`, `10/10` vectors `all_passed: true`, with `MAX_REORG_SIZE = 100`, `enforce_balance = true`, and `use_chain_state = true`) before any hardware is fabricated.

| # | Attack Scenario | Expected Outcome | Verified Result (`sim/reports/latest_benchmark.json`) |
| :-: | :--- | :--- | :--- |
| 1 | Malicious sweep / mutual-close to non-allowlisted address (user `REJECT` or timeout) | 100% Rejected by `HardwareApprover` | **PASS (`34.5 ms`)** — Denied attacker sweep on physical Reject AND Timeout; `Setup` mode returned `ModeRestricted` |
| 2 | Unbalanced HTLC routing (`policy-commitment-htlc-routing-balance`) | 100% Rejected by `vls-core` | **PASS (`2.7 ms`)** — `validate_payments: unbalanced payments` (`policy-commitment-htlc-routing-balance`) |
| 3 | Inverted / out-of-range CLTV expiry delta (`policy-commitment-htlc-cltv-range`) | 100% Rejected by `vls-core` | **PASS (`0.4 ms`)** — Rejected both early (`1002 < 1004`) and late (`500000010 > 500000000`) HTLC expiries (`policy-commitment-htlc-cltv-range`) |
| 4 | Excessive miner fee burn (`policy-commitment-fee-range`) | 100% Rejected by `vls-core` | **PASS (`0.4 ms`)** — Rejected feerate `1,334,520 > 100,000` (`policy-commitment-fee-range`) |
| 5 | Velocity spend limit violation (`policy-velocity-transferred`) | 100% Rejected by `vls-core` | **PASS (`66.1 ms`)** — VLS `velocity_control` rejected `250M > 200M msat` daily cap AND `HardwareApprover` escalated 2nd 100k sat keysend to physical Reject |
| 6 | Channel DBID reuse (`policy-channel-original-channel-id-reuse`) | 100% Rejected by `vls-core` | **PASS (`3.0 ms`)** — `PolicyError`: `original channel id 100 is potentially being reused` |
| 7 | Revoked commitment re-signing attempt | 100% Rejected by `SignerEngine` | **PASS (`0.6 ms`)** — Rejected both revoked holder commit (`1` vs next `3`) and unrevoked counterparty commit (`2` vs revoke `0`) |
| 8 | FRAM/Flash state rollback (`t=20 -> t=10` image restore) | 100% Detected; Hard Halt | **PASS (`48.6 ms`)** — HALTED on boot: `RollbackDetected(stored_gen=10, se_counter=20)`, `LED=HaltedRedBuzzer` *(also verified live in CLN E2E `212 < 227` and strict 1-version `113 < 114` on Cortex-M7 QEMU)* |
| 9 | Power-loss byte-level tearing fuzz across commit offsets + Superblock A/B bitflip | 100% Clean atomic recovery & rollback halt | **PASS (`1,024.5 ms`)** — **128/128** mid-commit write errors verified with 100% atomic recovery (`commit_size = 381 B`) + Superblock A/B bitflip ping-pong fallback & anti-rollback halt verified *(plus 5/5 mid-commit cuts on bare-metal Cortex-M7 QEMU)* |
| 10 | Stale TXOO block / Heartbeat Sybil stall | 100% Alarm raised & gating active | **PASS (`2.6 ms`)** — `ChainStalled` fired at `+7201 s` (`LED=AlarmRed`), `HashrateDrop` fired at `40%` drop, tampered `SignedHeartbeat` rejected |

---

## 5. Honest Residual Risks & Hardware Limitations (Rev 1.0)

We explicitly document what Rev 1.0 **does not** defend against so node operators make informed operational security decisions:

1. **Invasive Physical Lab Attacks (Adversary A6):** `STM32H743VIT6` is a general-purpose Cortex-M7 MCU without hardened active shield mesh or certified fault-injection sensors. While `ATECC608B` protects the wrapped root secret and monotonic counter inside a secure element, secp256k1 signing executes in STM32H7 SRAM. A well-funded adversary with prolonged physical possession of the unlocked device could attempt voltage/EM glitching or die decapsulation.
   - *Mitigation Roadmap:* Place the box in a physically secured rack/home location; Rev 2.0 roadmap reserves STM32H743 `SPI3` (`PC10`/`PC11`/`PC12`/`PA15`) to migrate from `ATECC608B` to **Tropic Square TROPIC01** (open-architecture auditable secure element) as availability matures.
2. **ATECC608B Monotonic Counter Lifetime Budget:** Hardware monotonic counters in `ATECC608B` have a finite increment ceiling (~2,097,151 increments across counter slots; note counter 0/1 limits per Microchip datasheet). High-frequency routing nodes forwarding tens of thousands of HTLCs per day must use batched/epoch-checkpointed SE counter increments paired with FRAM per-commit generation increments (or high-endurance FRAM + periodic SE anchoring), carefully trading off rollback granularity window vs. multi-year SE endurance. This trade-off is explicitly configurable and documented in `docs/ARCHITECTURE.md`.
3. **Host Availability / Liveness Denial (DoS):** A compromised CLN host can always crash itself, refuse to broadcast valid force-closes, or drop packets. VLS protects **fund safety**, not host uptime — operators should run independent watchtowers alongside VLS.
4. **TXOO Oracle Trust Minimization:** While TXOO eliminates trusting the host's `bitcoind` for UTXO spend proofs, operators should run their own independent TXOO oracle (or threshold multi-oracle quorum) rather than relying on a single third-party oracle.
5. **No LND Support in V1:** Operators running LND cannot achieve VLS policy validation with this device until upstream LND + VLS signing hooks exist.

---

## 6. Closed Silicon & Fixed-Function Hardware TCB Disclosure

To avoid hiding closed components behind generic "open-source hardware" marketing, every silicon IC in Rev 1.0 is enumerated with its exact trust boundary and closed-firmware exposure:

| Component | Role | Closed Firmware / Mask ROM Exposure | Trust Boundary & Mitigation |
| :--- | :--- | :--- | :--- |
| **STM32H743VIT6** (Cortex-M7) | Main MCU executing `vls-core`, `txoo`, `HardwareApprover` | ST factory immutable Mask BootROM (used only when `BOOT0=1` bootloader pin is asserted) | **Zero DDR training blobs, zero Linux kernel, zero Wi-Fi/BT/RF silicon.** Production firmware boots directly from internal 2 MiB ECC Flash (`BOOT0=0`), with reproducible SHA-256 builds (`sim/reproducible/`). |
| **ATECC608B-SSHDA** | Hardware monotonic anti-rollback counter, wrapped root secret & TRNG supplement | Microchip proprietary closed-source Secure Element firmware | Does **not** execute Lightning policy or secp256k1 signing; cannot forge arbitrary Bitcoin transactions without MCU firmware collusion. Rev 2.0 reserves STM32H7 `SPI3` (`PC10`/`PC11`/`PC12`/`PA15`) to migrate to open-architecture **Tropic Square TROPIC01**. |
| **FM25V10-GTR** (128 KiB SPI FRAM) | Atomic A/B Ping-Pong hot state storage | Pure passive ferroelectric memory (no mutable controller firmware) | Every record is CRC32-checked and bound to `signer_id` + ATECC608B monotonic counter (`active_sb.se_counter == active_sb.generation`). |
| **W25Q64JVSIQ** (64 Mbit QSPI NOR) | Encrypted cold channel spill & OTA staging | Fixed flash memory controller | Untrusted external storage: all cold snapshots are ChaCha20-Poly1305 authenticated with SIV-derived nonces and per-snapshot subkeys; tampering or replay triggers boot halt. |
| **LAN8720AI** + **HR911105A** | 10/100 RMII Ethernet PHY + 1500 Vrms magnetics | Fixed-function Ethernet PHY (no user-programmable MCU) | Strictly **outside** the cryptographic trust boundary: all bytes traversing RMII are end-to-end authenticated and encrypted inside `Noise_XK_25519_ChaChaPoly_BLAKE2s`. |
| **ADuM3160BRWZ** + **B0505S-1WR3** *(Pro SKU)* | 2500 Vrms digital USB isolator + isolated DC/DC | Fixed-function galvanic isolator (no protocol firmware) | Electrical isolation only (`>= 2.60 mm` 4-layer PCB moat); all USB CDC bytes remain wrapped in COBS-CRC32 + Noise XK. |
| **ST7789V** (2.0" IPS Display) | Human confirmation screen | Fixed-function LCD driver IC | Output-only SPI peripheral; cannot read keys or forge mechanical GPIO button presses (`PA0`/`PB0`/`PB1`/`PC5`). |

---

## 7. Dead-Board Disaster Recovery & Hardware Replacement Runbook

A 24/7 hardware box can suffer permanent electrical, power-rail, or IC failure after months or years in production. Because Lightning channel states are **strictly stateful and penalty-bearing**, operators MUST follow one of two explicit recovery paths depending on whether replicated VLS state backups exist:

1. **Path A — Full State Restoration (Recommended for 24/7 Routing Nodes: Seed + Encrypted `lightning-storage-server` / LSS):**
   - **Preparation:** Stamp the 24-word BIP-39 root seed onto steel during initial `SETUP`, and run a secondary encrypted `lightning-storage-server` (LSS) instance (self-hosted or independent cloud replica) receiving HMAC-authenticated, monotonically versioned VLS state updates alongside local FRAM commits.
   - **Recovery:** Slide the replacement Rev 1.0/1.1 hardware box to physical `SETUP` -> restore the 24-word seed -> import the latest verified LSS state (`generation >= last_committed`) and initialize the new board's ATECC608B counter to that generation -> verify paired host Noise XK pubkey -> switch to `ENFORCING`. Routing resumes safely with zero revoked-state penalty exposure.
2. **Path B — Seed-Only Emergency Recovery (No LSS State Backup Available):**
   - **HARD SAFETY RULE:** **NEVER** restore a seed-only backup onto a replacement box and attempt to resume live HTLC routing on existing channels. Without the latest commitment/revocation state, signing a stale commitment triggers a peer justice transaction (100% channel balance loss).
   - **Safe Procedure:** Boot the replacement box with the 24-word seed in physical **`RECOVERY`** mode (where routine HTLC/commitment signing stays disabled and only verified on-chain sweeps are permitted) -> use CLN Static Channel Backups (`emergencyrecover` / `option_data_loss_protect`) so peers unilaterally force-close with their latest commitment transactions -> wait for CSV timelocks -> verify exact sweep amounts and destination cold addresses on the 2.0" ST7789 screen and approve each sweep with the mechanical `CONFIRM` button.
3. **Single-Active-Signer Invariant & Decommissioning:**
   - Never run two hardware boxes simultaneously on the same Lightning seed (split-brain active/active signing violates monotonic anti-rollback). Before RMA or disposal of a damaged board, physically destroy or erase `FM25V10` FRAM, `W25Q64JV` NOR, and `ATECC608B` (and destroy the MCU if RDP Level 2 was not fused).

---

## 8. Upgrade Headroom & Post-Quantum (PQAI) Forward Path

Following the late-2026 PQAI cryptanalysis acceleration and the formal merge of **BIP-360 (P2MR)** into the Bitcoin BIPs repository, we explicitly separate **today's production reality** from **multi-year upgradeability**:

1. **Honest Rev 1.0 Scope (`secp256k1` Today):** Core Lightning, BOLTs, and upstream `vls-core` currently remain 100% `secp256k1` (ECDSA / Schnorr), and Bitcoin has not yet finalized or activated a post-quantum signature soft fork. Rev 1.0 does not ship incompatible or speculative PQ signing schemes; it solves today's active hot-key exposure risk on 24/7 CLN routing nodes.
2. **Flash Headroom via QSPI XIP:** While the default Rev 1.0 ELF occupies `97.5%` of internal 2 MiB Flash (`2,045,480 B`) to keep execution strictly inside internal ECC Flash, the PCB populates an **8 MiB `W25Q64JV` QSPI NOR Flash** connected to STM32H743's memory-mapped QuadSPI XIP peripheral. Relocating the immutable `1,088 KiB` `secp256k1` precomputed tables to XIP QSPI frees **>1 MiB of internal Flash** for future protocol upgrades (Taproot channels, splicing, and hybrid PQ transport).
3. **Transport-Layer & Stateful-PQ Readiness:** The wire protocol (`vls-hw-transport`) carries an explicit versioned domain prologue (`btc-vls-hw-box/noise-xk/v1`), allowing an off-chain hybrid post-quantum handshake upgrade (mitigating Harvest-Now-Decrypt-Later) without waiting for an L1 soft fork. Equally important, the hardware monotonic anti-rollback architecture (`FM25V10` A/B ping-pong + `ATECC608B` counter, migrating to open-silicon `TROPIC01` in Rev 2.0) directly enforces the strict non-reuse state invariant required if Bitcoin/Lightning later adopts stateful hash-based post-quantum signatures (e.g., XMSS/SHRINCS variants).
