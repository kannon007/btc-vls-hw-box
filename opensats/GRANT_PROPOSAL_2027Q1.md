# OpenSats Grant Proposal — BTC VLS Hardware Box (Q1 2027 Window)

- **Target Fund:** OpenSats General Fund (Bitcoin / Lightning Security & Open-Source Hardware)
- **Public Repository:** [https://github.com/kannon007/btc-vls-hw-box](https://github.com/kannon007/btc-vls-hw-box)
- **Verified Public CI Run (3/3 Jobs Green, commit `c89e3c3`):** [https://github.com/kannon007/btc-vls-hw-box/actions/runs/49209422427](https://github.com/kannon007/btc-vls-hw-box/actions/runs/49209422427)
- **Target Application Window:** January – February 2027 (Q1 2027 quarterly review cycle)
- **Requested Grant Amount:** **$42,000 USD** (equivalent paid in BTC across 3 verified milestones; see [`BUDGET_AND_MILESTONES.md`](./BUDGET_AND_MILESTONES.md))
- **Licenses:**
  - Firmware, Host Proxy & Simulation Suite: Dual-licensed **Apache-2.0 / MIT**
  - Hardware Schematics, 4-Layer PCB Layout, BOM/CPL & Enclosure CAD: **CERN-OHL-S v2** (Strongly Reciprocal Open Hardware)
- **Scope Honesty:** V1 targets **Core Lightning (CLN)** 24/7 routing nodes (primary production target via drop-in `vls-hw-proxy` `hsmd`) and **experimental LDK (`lnrod`)**. It explicitly does **not** claim LND support, as upstream VLS awaits LND signing/validation hook integration.

---

## 1. Executive Summary (One-Page Form Pitch)

Sovereign Lightning routing nodes are forced into an unacceptable trade-off: keep hot private keys directly on internet-facing Linux servers (where a single `root` compromise drains all channels) or use blind remote signers (which faithfully sign an attacker's malicious transactions). While **Validating Lightning Signer (VLS)** solves this in software by isolating keys and independently validating Lightning protocol invariants and TXOO chain proofs, node operators still have **no turnkey, reproducible open-source hardware appliance** built for 24/7 Lightning routing.

Existing upstream `vls-signer-stm32` is an unenclosed STM32F413 dev-board prototype that suffers from ~1,539 ms signing latency (`secp-lowmemory`), 320 KiB RAM exhaustion around ~100 channels, mandatory security workarounds (`tracker_size_workaround`, `timeless_workaround`), rollback-vulnerable FAT32 microSD storage, and unresolved crashes (`#466`, `#485`, `#488`). Meanwhile, `stakwork/sphinx-key` (ESP32-C3 Wi-Fi/MQTT) has been stalled since Feb 2024, and air-gapped L1 hardware wallets (SeedSigner, Krux, Specter DIY, Coldcard, BitBox02, Frostsnap) cannot perform stateful, sub-50 ms continuous HTLC routing validation.

**BTC VLS Hardware Box** closes this gap with a complete, open-hardware + embedded-Rust appliance purpose-built for 24/7 CLN routing nodes:
- **Hardware (`CERN-OHL-S v2`):** Radio-free **STM32H743VIT6** (480 MHz Cortex-M7, 2 MiB ECC Flash, 1 MiB SRAM), **FM25V10-GTR** 128 KiB SPI FRAM for atomic A/B Ping-Pong state commits, **ATECC608B** Secure Element for hardware monotonic anti-rollback, **W25Q64JV** 64 Mbit QSPI NOR for ChaCha20-Poly1305 encrypted cold spillover, 2.0" **ST7789** IPS display + 4 tactile buttons + physical 3-position mode lock (`ENFORCING`/`RECOVERY`/`SETUP`, with `(0,0)=FAULT_HALT` tamper detection), wide-input protected industrial DC power (`6–36 V` DC, UVLO to `4.5 V`), `CR1220` VBAT RTC (`32.768 kHz` LSE), and galvanically isolated comms (**1500 Vrms** `LAN8720AI`/`HR911105A` Ethernet + optional **2500 Vrms** `ADuM3160`/`B0505S` USB-C).
- **Firmware & Host Bridge (`Apache-2.0 / MIT`):** Runs real upstream `vls-core`/`vls-protocol-signer`/`txoo` (`no_std + alloc`) with **zero** security-weakening workarounds (`secp-lowmemory`, `tracker_size_workaround`, and `timeless_workaround` strictly forbidden), Noise XK mutually authenticated framing up to 1 MiB, and a drop-in CLN `vls-hw-proxy` + `vls-hw-ctl`.
- **Proven Before Asking for Funding:** Prior to applying, we have already published the full public repository (`https://github.com/kannon007/btc-vls-hw-box`) with **3/3 green GitHub Actions CI jobs** ([Run `#49209422427`](https://github.com/kannon007/btc-vls-hw-box/actions/runs/49209422427), commit `c89e3c3`), including the complete KiCad 8 4-layer PCB (zero ERC/DRC/schematic-parity errors), 1-click per-SKU JLCPCB manufacturing packs (`jlcpcb_standard_eth/`, `jlcpcb_pro_dual_iso/`), worst-case-tolerance OpenSCAD enclosure, bare-metal Cortex-M7 QEMU execution, real `bitcoind -regtest` + CLN routing & 10-vector adversarial host-compromise red-team tests, bit-for-bit reproducible firmware builds (`verify-reproducible.sh` verified in double-clean `local` mode, alongside a locked `rust:1.88.0-bookworm` `Dockerfile`), and upstream VLS patch contributions for **`#575`** and **`#597`** (both confirmed still `opened` with `0` MRs as of `2026-12-14`).

---

## 2. Alignment with OpenSats' Three Core Criteria

### Criterion 1: Good for Bitcoin
- **Hardening Lightning's Backbone:** Routing nodes provide the liquidity that makes Lightning viable as a medium of exchange. Securing sovereign routing nodes against remote host compromise directly strengthens Bitcoin's Layer-2 decentralization (preventing liquidity concentration in custodial LSPs that can afford enterprise HSMs).
- **Direct Upstream Ecosystem Contribution:** Rather than forking VLS into a closed silo, our architecture runs real upstream `vls-core`/`txoo` crates and directly contributes tested fixes back to `gitlab.com/lightning-signer/validating-lightning-signer` — starting immediately with patches for **`#575`** (`remote_hsmd_serial` `clap` v4 immediate exit) and **`#597`** (`vls-proxy` 128 KiB reply panic), plus upstream-compatible embedded patterns addressing `#488` (enforcing-mode physical approval without panic) and `#596` (bounded wire decoding).
- **No Sunk-Cost Speculation:** Every security claim is proven locally via bare-metal Cortex-M7 QEMU/Renode and live Regtest CLN + adversarial tests *before* spending grant funds on physical PCBA spins, hardware bring-up, and field burn-in.

### Criterion 2: 100% Free and Open-Source (FOSS)
- **Zero Proprietary Lock-In:**
  - All Rust firmware (`firmware/`), CLN host proxy & operator CLI (`bridge/`), simulation & red-team test harness (`sim/`), and upstream patches (`upstream-patches/`) are dual-licensed under **Apache-2.0** and **MIT** (matching upstream VLS & Rust ecosystem standards).
  - All hardware schematics, 4-layer KiCad 8 PCB layouts, manufacturing Gerbers/BOM/CPL, and OpenSCAD enclosure CAD (`hardware/`) are licensed under **CERN-OHL-S v2**, guaranteeing that anyone worldwide can audit, modify, or manufacture units independently via JLCPCB/EasyEDA Pro without paying royalties or signing NDAs.
- **Deterministic Reproducible Builds:** Our reproducible build harness (`sim/reproducible/verify-reproducible.sh`, verified bit-for-bit in `local` double-clean mode and paired with a locked `rust:1.88.0-bookworm` `Dockerfile`) guarantees verifiable SHA-256 firmware hashes so operators never trust binary releases.
- **Open-Hardware Sustainability Path:** Grant funds exclusively support public FOSS R&D, hardware prototype bring-up, upstream VLS integration, security auditing, and public documentation. Post-grant long-term manufacturing and community availability are sustained via low-margin assembled kits / Tindie open-hardware sales (Track 2 in [`BUDGET_AND_MILESTONES.md`](./BUDGET_AND_MILESTONES.md)).

### Criterion 3: Transparency & Education
- **Public-by-Default Engineering:** Every schematic, PCB render, ERC/DRC report, BOM cost breakdown, QEMU memory profile, Regtest benchmark report (`sim/reports/latest_benchmark.json`), and adversarial test vector is published openly in the repository.
- **Actionable Operator & Builder Documentation:** We provide complete step-by-step documentation — [`docs/PHASE0_FALSIFICATION_REPORT.md`](../docs/PHASE0_FALSIFICATION_REPORT.md), [`docs/ARCHITECTURE.md`](../docs/ARCHITECTURE.md), [`docs/SECURITY_THREAT_MODEL.md`](../docs/SECURITY_THREAT_MODEL.md), and [`docs/HARDWARE_MANUFACTURING_AND_FLASHING.md`](../docs/HARDWARE_MANUFACTURING_AND_FLASHING.md) — covering JLCPCB SMT ordering, bottom hot-plate FPC assembly precautions, worst-case enclosure fit checks, deterministic firmware verification, and CLN `subdaemon=hsmd` deployment.
- **Monthly Public Progress Reports:** Throughout the grant period, we commit to publishing concise monthly build logs (oscilloscope power/isolation captures, live mainnet/testnet4 burn-in telemetry, upstream MR links, and BOM/errata updates).

---

## 3. Verified Pre-Application Proof of Work

Unlike paper-only proposals, the following engineering artifacts are already built, tested, and verified in this repository:

| Verification Pillar | Measured / Verified Result | Artifact Location |
| :--- | :--- | :--- |
| **Upstream VLS Integration** | Real `vls-core v0.15.0-rc.1` (`rev = fcdb7805...`) + `txoo 0.10.0` (`no_std + alloc`, `#![forbid(unsafe_code)]`); zero `secp-lowmemory` / `tracker_size_workaround` / `timeless_workaround`; **18/18** workspace tests passed (`120` real channels: `532 KiB` live / `810 KiB` peak host heap, `80,597 B` FRAM hot log, `499 B/ch` encrypted NOR spill) | `firmware/vls-hw-core/`, `firmware/vls-hw-transport/` |
| **STM32H743 Release Firmware Footprint** | **Flash: `2,045,480 B` (`1,997.5 KiB` / `2,048 KiB` = `97.5%`, incl. full `1,088 KiB` non-lowmemory secp256k1 tables; `50.5 KiB` free + 8 MiB QSPI NOR OTA staging)**; **Static RAM: `770,996 B`** (`770,972 B` = `752.9 KiB` / `1,024 KiB` main SRAM incl. `696 KiB` dual-pool heap + `24 B` BKPSRAM) | `firmware/vls-hw-stm32h7/` |
| **Bare-Metal Cortex-M7 QEMU Execution** | QEMU `mps2-an500` (`cortex-m7`, 25 MHz emulated): ECDSA heartbeat **`2.80 ms` avg** (`1.29–15.64 ms`), Commitment TX ECDSA sign **`17.53 ms` avg** (`17,534 µs`, ~88× faster than `vls-signer-stm32`), Noise XK+COBS loopback **`54.2 ms`**, live `vls-hw-proxy --tcp-cobs` Ping **`139.0 ms`**; **100 channels**: `heap_cur = 381.2 KiB`, `heap_peak = 618.4 KiB` (`< 696 KiB` STM32H7 heap), `fram_used = 73,256 B` (`< 128 KiB`), `nor_cold = 495 B/ch`; strict 1-version rollback (`113 < 114`) **100% HALTED**, tearing **5/5 PASS**, `alloc_failures = 0` | `firmware/vls-hw-qemu/`, `sim/reports/latest_benchmark.json` |
| **Regtest CLN E2E, 1,000-HTLC Stress & 100-Block Reorg** | **CLN `v25.02.2` + `bitcoind v28.1.0 -regtest` E2E: 8/8 PASS** (10 live HW-signed BOLT11 payments, `P50 = 2,170.43 ms`, `672` HW RPCs, mutual close + physical-Confirm on-chain sweep, unilateral force-close, live FRAM rollback `212 < 227` HALTED). **1,000-HTLC Noise XK stress (WSL2 Linux): 6/6 PASS** (`P50 = 0.890 ms`, `P99 = 15.671 ms`, `602.5 ops/s`, Linux RSS `18,532 -> 19,400 KB`, 100-block deep reorg `100->0->101`, `#597` `144,006 B` frame) | `sim/reports/latest_benchmark.json` |
| **10-Vector Adversarial Red-Team Suite** | **10/10 PASS (100% rejection)**: non-allowlisted sweep Reject/Timeout, unbalanced HTLC, early/late CLTV, excessive fee burn, velocity cap, DBID reuse, revoked commitment re-sign, FRAM rollback (`10 < 20` hard-halt), **128/128 verified mid-commit tearing cuts + Superblock A/B bitflip fallback/halt**, and stale TXOO/Sybil alarm | `sim/harness/src/bin/sim_adversarial.rs`, `sim/reports/latest_benchmark.json` |
| **KiCad 8 4-Layer PCB + ERC/DRC** | **`85.0 × 65.0 mm`** 4-layer (`F.Cu/GND/+3V3/B.Cu`, 163 footprints, **2,499 trace segments, 483 vias, 17 filled zones** [8 `F.Cu` power pours], **159/159** VRML 3D models); **`kicad-cli 8.0.9`: 0 ERC errors/warnings, 0 DRC errors/warnings/unconnected/schematic-parity issues**; 1500 Vrms `HR911105A` 3-layer inner/bottom magnetics keepout (`C34` `2.60 mm` gap) + full 4-layer 2500 Vrms USB moat (`F.Cu=2.600`, `In1=3.000`, `In2=3.550`, `B.Cu=3.000 mm`); 3D renders: [top](../hardware/renders/pcb_3d_top.png) / [bottom](../hardware/renders/pcb_3d_bottom.png) | `hardware/pcb/`, `hardware/manufacturing/`, `hardware/renders/` |
| **Verified JLCPCB BOM & 1-Click SKU Packs** | 69 live-verified LCSC lines + drag-and-drop per-SKU JLCPCB folders: **`jlcpcb_standard_eth/`** (150 PCB parts, `$31.54` PCBA + `$4.15` off-PCB = **`$35.69`**) & **`jlcpcb_pro_dual_iso/`** (153 PCB parts, `$38.39` PCBA + `$4.15` off-PCB = **`$42.54`**, strictly excludes `R36–R39` moat bypasses) | `hardware/manufacturing/` (`bom_jlcpcb.csv`, `jlcpcb_standard_eth/`, `jlcpcb_pro_dual_iso/`) |
| **Enclosure Worst-Case Tolerance Audit** | **20/20 PASS** (`90.6 × 70.6 × 25.4 mm` outer) at worst-case `85.10 × 65.10 × 1.72 mm` (`+0.35 mm/side` XY, `+0.18 mm` Z bay, `0.0000 mm` max cutout delta, `+2.70 mm` solid-wall buzzer clearance, `0.20 mm` anti-rattle plunger play, sealed internal `J5` SWD) | `hardware/enclosure/` |
| **Upstream VLS Patches (`#575`, `#597`)** | Clean unified patches + 4/4 regression tests + MR submission guide ready for GitLab (`#575` & `#597` confirmed `opened` with `0` MRs on `2026-12-14`) | `upstream-patches/` |
| **Deterministic Firmware Build & Live Public CI** | Verified bit-for-bit identical `.elf` & `.bin` SHA-256 (`ac4be2c0...`, `2,045,480 B`) via `verify-reproducible.sh` (`local` double-clean mode, `vls-hw-ctl verify-fw` `MATCH_OK`), locked `rust:1.88.0-bookworm` `Dockerfile`, and **3/3 green GitHub Actions CI** ([Run `#49209422427`](https://github.com/kannon007/btc-vls-hw-box/actions/runs/49209422427), commit `c89e3c3`) | `sim/reproducible/`, `.github/workflows/ci.yml` |

---

## 4. What the Grant Unlocks (Hardware Bring-Up to Community Release)

With the local architecture, firmware, simulation, and Rev 1.0 KiCad manufacturing files already complete, the Q1 2027 OpenSats grant funds the concrete physical validation and upstream hardening required to ship a battle-tested community release:

1. **Milestone 1 (Months 1–2):** Rev 1.0 PCBA fabrication (10–15 prototype units across Standard & Pro SKUs), hardware bring-up on physical STM32H743 silicon, oscilloscope verification of 4-stage `6–36 V` DC power front-end & galvanic isolation moats, full physical `ATECC608B` / `FM25V10` / `W25Q64JV` / `ST7789` / `LAN8720AI` driver validation, and upstream submission/review of `#575` & `#597` MRs.
2. **Milestone 2 (Months 3–4):** Rev 1.1 errata spin (incorporating prototype DFM/EMI/enclosure findings), 30-day continuous 24/7 Signet/Testnet4 CLN routing burn-in (100+ active channels, deliberate power-cut and rollback fault-injection on physical hardware), external security review of `FramKvvPersister` & `HardwareApprover`, and deterministic firmware release pipeline.
3. **Milestone 3 (Months 5–6):** Community Pilot Batch (10–20 open-hardware units shipped to volunteer CLN routing node operators and VLS reviewers for independent mainnet/testnet field testing), finalized `CERN-OHL-S v2` Rev 1.1 turnkey JLCPCB/EasyEDA one-click manufacturing package, complete operator manuals & video walkthroughs, and transition to self-sustaining community/Tindie hardware availability.

---

## 5. Honest Risk Assessment & Mitigations

| Risk | Mitigation |
| :--- | :--- |
| **Upstream VLS API churn** | Pin exact tested upstream VLS commits in `Cargo.lock` while maintaining thin adapter seams in `vls-hw-core` and contributing fixes upstream early. |
| **Silicon / LCSC component shortages (`STM32H743`, `FM25V10`, `ATECC608B`)** | All BOM components verified against live LCSC stock with documented pin-compatible alternates (e.g., `MB85RS1MT` FRAM alternate; Rev 2.0 `TROPIC01` migration note). |
| **`ATECC608B` monotonic counter endurance under extreme routing volume** | Documented epoch/batch SE counter checkpointing strategy coupled with $10^{14}$-cycle FRAM hot log; empirically benchmarked during Milestone 2 30-day burn-in. |
| **Scope creep into LND** | Strictly scoped to CLN (primary) + experimental LDK (`lnrod`) for V1; LND support explicitly deferred until upstream VLS/LND hooks exist. |
