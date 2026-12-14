# Phase-0 Competitor & OpenSats Ecosystem Falsification Report

**Document Purpose:** Permanent engineering record verifying that a genuine, unserved gap exists for a turnkey, open-hardware **Validating Lightning Signer (VLS) Standalone Hardware Box** for 24/7 Lightning routing nodes before committing hardware manufacturing capital or submitting an OpenSats grant proposal.

**Scope Honesty Statement:** Version 1.0 of BTC VLS Hardware Box targets **Core Lightning (CLN)** 24/7 routing nodes (primary production target via `vls-hw-proxy` drop-in `hsmd`) and **experimental LDK (`lnrod`)**. It explicitly **does not claim LND support**; LND currently only provides a blind remote signer (`--remotesigner.*`) and upstream VLS awaits LND signing/validation hook support.

---

## 1. Executive Verdict

| Question | Falsification Result | Evidence Summary |
| :--- | :--- | :--- |
| Does an existing turnkey, production-ready VLS hardware appliance exist? | **No** | Upstream `vls-signer-stm32` is an unenclosed ST Discovery dev-board prototype with `1,539 ms` ECDSA signing latency under `secp-lowmemory`, 855–1,124 KiB Flash, 320 KiB RAM (OOM at ~100 channels), partitionless FAT32 SD card state, and open crashes (`#466`, `#485`, `#488`). |
| Does a maintained community embedded Lightning signer fill this gap? | **No** | `stakwork/sphinx-key` (ESP32-C3 Wi-Fi/MQTT) stalled on 2024-02-16 and uses Wi-Fi + MQTT rather than isolated wired Noise XK + hardware anti-rollback. |
| Do existing air-gapped Bitcoin L1 hardware wallets solve 24/7 Lightning routing? | **No** | SeedSigner, Krux, Specter DIY, Coldcard, BitBox02, and Frostsnap are designed for stateless or human-paced L1 PSBT signing; none maintain real-time stateful Lightning commitment/HTLC validation or monotonic anti-rollback state at routing cadence. |
| Has OpenSats already funded an open-hardware VLS appliance? | **No** | Through Wave 16 (Feb 2026), Wave 17 (Mar 2026), and the Nov 2026 21-grant wave, OpenSats funded VLS *core software* (Waves 3 & 5) and L1 open-hardware (e.g., Specter DIY in Wave 17), but **zero** grants have funded a turnkey open-hardware VLS routing signer appliance. |
| Are upstream VLS serial/embedded bridges production-ready out of the box? | **No** | Upstream issues `#575` (`remote_hsmd_serial` immediate exit under `clap` v4), `#596` (lenient protocol decoding found by fuzzing), and `#597` (128 KiB reply buffer panic in `vls-proxy`) remain open as of Dec 2026. |

**Conclusion:** Proceeding to full-stack hardware + embedded Rust firmware + local QEMU/Regtest verification is justified and addresses a clear, non-commoditized infrastructure gap.

---

## 2. Deep-Dive Falsification of Existing Projects

### 2.1 Upstream `vls-signer-stm32` (`gitlab.com/lightning-signer/validating-lightning-signer`)

Upstream VLS includes a proof-of-concept embedded port in `vls-signer-stm32/` targeting the **STM32F412G-DISCO / STM32F413H-DISCO** evaluation boards (Arm Cortex-M4 @ 100 MHz, 1.5 MiB Flash, 320 KiB SRAM). Direct inspection of upstream `vls-signer-stm32/Cargo.toml`, `README.md`, and the GitLab issue tracker reveals why node operators cannot deploy it in production:

1. **Unacceptable Routing Latency (`1,539 ms` signing):**
   - To fit within the STM32F413's 320 KiB SRAM, `vls-signer-stm32/Cargo.toml` enables `vls-protocol-signer/secp-lowmemory`, which strips precomputed secp256k1 generator tables.
   - On a 100 MHz Cortex-M4, `secp-lowmemory` degrades ECDSA signing to ~1,539 ms per signature (versus sub-10 ms with full tables on a 480 MHz Cortex-M7). Because a single Lightning commitment/HTLC update requires multiple secp256k1 operations, multi-second latency causes HTLC timeout cascades and degraded routing competitiveness.
2. **Severe Flash & RAM Ceiling (855–1,124 KiB Flash; OOM around ~100 Channels):**
   - Upstream `vls-signer-stm32/Cargo.toml` explicitly documents binary sizes of **855 KiB** (with LTO + `codegen-units = 1`), **977 KiB**, and **1,124 KiB** (with LTO disabled due to truncated backtraces in `#352`) against the 1.5 MiB STM32F413 Flash limit.
   - With only 320 KiB total SRAM and JSON serialization (`serde_json` + `alloc`), heap exhaustion occurs well below large routing node channel counts (~100 channels), exacerbated by open heap-growth bug `#466`.
3. **Security-Weakening Build Workarounds Mandatory in `Cargo.toml`:**
   - `vls-signer-stm32/Cargo.toml` unconditionally enables:
     - `secp-lowmemory` (performance/timing degradation),
     - `tracker_size_workaround` (reduces `MAX_REORG_SIZE` chain tracker window from 100 blocks),
     - `timeless_workaround` (disables wall-clock expiry validation because the dev board lacks a VBAT-backed RTC strategy),
     - `required-features = ["developer"]` on `demo_signer` (requires developer/test shortcuts, `ST_LINK`, `probe-run`, and Rust `nightly`).
4. **Fragile, Rollback-Vulnerable Storage (Partitionless FAT32 SD Card):**
   - `vls-signer-stm32/README.md` instructs operators to format a removable microSD card with `mkfs.vfat -F32 /dev/sdX` using `rust-fatfs`.
   - Removable FAT32 storage has three fatal flaws for a Lightning signer: (a) non-atomic directory/FAT updates corrupt state on power loss, (b) `serde_json` bloats write size and heap spikes, and (c) an attacker with brief physical access can copy and later restore an older SD card image (**state rollback attack**), tricking the signer into signing a revoked commitment transaction and triggering a Lightning penalty loss of the entire channel balance.
5. **Unresolved Upstream Embedded & Proxy Defects (Verified Dec 2026):**
   - **`#466` (open, 2024-02-21):** *Unexplained heap growth* — fatal for 24/7 embedded uptime.
   - **`#485` (open, 2024-04-06):** *stm32: crash persisting node after preapprove_invoice* — persistence failure on invoice pre-approval.
   - **`#488` (open, 2024-04-10):** *stm32: crash w/ "unapproved destination" in ENFORCING mode* — signer panics instead of cleanly requesting physical user approval / returning a structured rejection.
   - **`#575` (open, 2026-08-06):** *remote_hsmd_serial always exits immediately after clap v4 upgrade (`contains_id` vs `get_flag`)* — breaks the upstream serial proxy CLI out of the box.
   - **`#596` (open, 2026-11-30):** *vls-protocol: lenient decoding found by protocol fuzzing (bool values, PSBT trailing bytes, unbounded `read_raw`)* — highlights the need for strict bounded wire framing on embedded targets.
   - **`#597` (open, 2026-12-05):** *vls-proxy: signer replies over 128 KiB panic the serial proxy* — fixed-size 128 KiB buffer causes proxy panics on large channel states or replies.

### 2.2 `stakwork/sphinx-key` (ESP32-C3 Wi-Fi/MQTT Signer)

- **Status:** Effectively stalled; last commit on `github.com/stakwork/sphinx-key` was **2024-02-16** (`pull security updates on dependencies`).
- **Architectural Mismatches for Sovereign Routing Nodes:**
  - Built on **ESP32-C3** (single-core 160 MHz RISC-V, ~400 KiB SRAM, Wi-Fi/BLE radio SoC) running `esp-idf` (`std`) and communicating over **Wi-Fi + MQTT** tied to the Sphinx relay ecosystem.
  - Exposing a Lightning signer to a Wi-Fi RF stack and an external MQTT broker dramatically expands the network and firmware attack surface compared to a radio-free MCU with galvanically isolated Ethernet (`LAN8720A` + `HR911105A` 1500 Vrms) or isolated USB-C (`ADuM3160` 2500 Vrms) carrying mutually authenticated Noise XK.
  - Relies on ESP32 internal flash NVS without external FRAM atomic ping-pong persistence or a dedicated hardware monotonic anti-rollback counter.

### 2.3 Air-Gapped Bitcoin L1 Hardware Signers (SeedSigner, Krux, Specter DIY, Coldcard, BitBox02, Frostsnap)

| Device | Architecture | Why It Cannot Replace a 24/7 VLS Routing Signer |
| :--- | :--- | :--- |
| **SeedSigner** | Raspberry Pi Zero (stateless, QR camera) | Stateless by design; cannot store monotonic Lightning commitment/revocation state or enforce channel balance/velocity policies across 24/7 automated HTLCs. |
| **Krux** | Kendryte K210 (MicroPython, QR air-gap) | Stateless L1 PSBT/multisig signer; no VLS state machine, no real-time low-latency wired protocol, no anti-rollback channel database. |
| **Specter DIY** | STM32F469I-DISCO (MicroPython/C, QR/USB) | L1 PSBT coordinator/signer (funded by OpenSats Wave 17 for L1 custody); no continuous stateful Lightning commitment validation or HTLC velocity engine. |
| **Coldcard (Mk4 / Q)** | STM32L4 / dual SE (air-gap SD/NFC/USB) | Purpose-built for cold L1 UTXO signing with manual confirmation per transaction; cannot auto-validate thousands of balanced HTLCs per hour via VLS + TXOO proofs. |
| **BitBox02** | ATSAMD51 + ATECC608B (USB-C) | Consumer L1 hardware wallet; closed to continuous Lightning channel state persistence and lacks CLN `hsmd` VLS validation runtime. |
| **Frostsnap** | ESP32-C3 threshold FROST multisig | Distributed threshold L1 Schnorr signing; focuses on human-approved cold/warm multisig rather than high-frequency single-node CLN Lightning routing policy validation. |

**Key Insight:** Lightning routing requires a fundamentally different security primitive from L1 cold storage: **stateful, monotonic, sub-50 ms continuous policy validation** for balanced HTLC forwarding, paired with **physical human confirmation** exclusively for out-of-policy events (unknown on-chain sweeps, anchor spends, policy/allowlist changes). Air-gapped QR signers cannot automate HTLC routing; hot nodes cannot protect keys on host compromise.

### 2.4 LND Blind Remote Signer (`lnd --remotesigner.*`)

- LND supports separating private keys onto a secondary `lnd` instance via gRPC (`--remotesigner.*`), often run on a separate Raspberry Pi or VM.
- **Critical Limitation — Blind Signing:** LND's remote signer does **not** independently validate Lightning protocol invariants, channel balances, HTLC routing symmetry, CLTV deltas, or Bitcoin block headers/UTXO proofs. If the primary LND host is compromised, it can simply ask the remote signer to sign a malicious commitment, sweep funds to an attacker address, or burn funds in miner fees, and the remote signer complies blindly.
- Furthermore, upstream VLS does not yet have merged LND hook integration. Consequently, BTC VLS Hardware Box honestly focuses V1 on **Core Lightning (CLN)** (with full `hsmd` VLS validation) and **experimental LDK (`lnrod`)**.

---

## 3. OpenSats Grant Portfolio Falsification (Through Nov 2026)

A review of OpenSats public grant announcements across all waves through **Wave 16 (Feb 2026)**, **Wave 17 (Mar 2026)**, and the **November 2026 21-grant wave** confirms:

1. **VLS Core Software Has Proven OpenSats Support:** OpenSats backed `validating-lightning-signer` (`devrandom` and contributors) in early waves (Wave 3 and Wave 5) via the General Fund, establishing that Lightning key-isolation security is core to OpenSats' mission.
2. **OpenSats Actively Funds Open Bitcoin Hardware:** Wave 17 (March 30, 2026) awarded a grant to *Specter DIY*, confirming OpenSats' willingness to fund open-source hardware security tools when fully FOSS and non-custodial.
3. **The Unfilled Gap:** No OpenSats grant through Nov 2026 has funded:
   - A custom, reproducible, 4-layer JLCPCB/EasyEDA-manufacturable open-hardware PCB (`CERN-OHL-S v2`) purpose-built for VLS on an STM32H743 (2 MiB Flash / 1 MiB SRAM, no `secp-lowmemory`, no `tracker_size_workaround`, no `timeless_workaround`),
   - Hardware monotonic anti-rollback persistence (128 KiB SPI FRAM Ping-Pong + ATECC608B hardware monotonic counter + encrypted QSPI NOR spill),
   - Galvanically isolated wired comms (1500 Vrms Ethernet + optional 2500 Vrms USB-C) with Noise XK mutual authentication and wide-input protected industrial DC power (`6–36 V` continuous, UVLO hold-up to `4.5 V`),
   - Physical screen + tactile button + 3-position hardware mode lock UX resolving upstream `#488`,
   - Upstream proxy fixes (`#575`, `#597`) and a 100% local PC/WSL2 QEMU + Regtest + adversarial red-team test suite proving security before hardware fabrication.

---

## 4. Architectural Response to Every Falsified Defect

| Legacy Defect Identified | BTC VLS Hardware Box Engineering Resolution |
| :--- | :--- |
| `vls-signer-stm32` 1,539 ms signing (`secp-lowmemory`, 100 MHz M4) | **STM32H743VIT6** (480 MHz Cortex-M7, 2 MiB ECC Flash, 1 MiB SRAM); `secp-lowmemory` strictly forbidden — full secp256k1 tables enabled. |
| 100-channel OOM + JSON bloat + `#466` heap growth | Compact `postcard` binary encoding, 1 MiB SRAM (DTCM stack + 512 KiB AXI SRAM heap), bounded decoding, and encrypted QSPI NOR cold-snapshot spillover. |
| `tracker_size_workaround` & `timeless_workaround` | Strictly forbidden in production builds; full `MAX_REORG_SIZE = 100` chain tracker + VBAT-backed hardware RTC (`32.768 kHz` LSE + coin cell) with chain-tip monotonic time floor. |
| FAT32 microSD card tearing & state rollback | **FM25V10-GTR** 128 KiB SPI FRAM with A/B Ping-Pong CRC32 atomic slots + **ATECC608B** hardware monotonic counter binding (`1-version rollback = hard halt`). |
| `#488` panic in ENFORCING mode on unapproved destination | `HardwareApprover` state machine renders exact destination/amount on 2.0" ST7789 IPS and awaits physical `CONFIRM` / `REJECT` tactile button press (default-deny on timeout). |
| Wi-Fi/MQTT attack surface (`sphinx-key`) | Radio-free MCU; **LAN8720A + HR911105A** (1500 Vrms isolated Ethernet) + optional **ADuM3160 + B0505S** (2500 Vrms isolated USB-C) carrying Noise XK. |
| Upstream `#575` & `#597` broken serial proxy | Drop-in `vls-hw-proxy` + upstream-ready Git patches fixing `clap` v4 flag parsing (`#575`) and raising frame capacity to 1 MiB (`#597`). |
| Dev-board-only unenclosed prototype | 4-layer KiCad 8 PCB (`CERN-OHL-S v2`), verified JLCPCB BOM/CPL, and parametric OpenSCAD enclosure checked at worst-case positive PCB tolerances (`1.72 mm` thickness, `+0.10 mm` outline). |
