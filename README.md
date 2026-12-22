# BTC VLS Hardware Box (Rev 1.0)

**Turnkey, 100% Open-Source Hardware & Embedded Rust Validating Lightning Signer (VLS) Appliance for 24/7 Core Lightning Routing Nodes.**

> **Scope Honesty:** Version 1.0 targets **Core Lightning (CLN)** 24/7 routing nodes (primary production target via drop-in `vls-hw-proxy` `hsmd`) and **experimental LDK (`lnrod`)**. It explicitly **does not claim LND support**, as upstream VLS awaits LND signing/validation hook integration.

[![CI](https://github.com/kannon007/btc-vls-hw-box/actions/workflows/ci.yml/badge.svg)](https://github.com/kannon007/btc-vls-hw-box/actions/workflows/ci.yml)
[![Firmware License](https://img.shields.io/badge/software-Apache--2.0%20%2F%20MIT-blue.svg)](LICENSE-APACHE)
[![Hardware License](https://img.shields.io/badge/hardware-CERN--OHL--S%20v2-green.svg)](hardware/LICENSE-CERN-OHL-S-v2)
[![Demo Video](https://img.shields.io/badge/demo-90s%20HD%20Walkthrough-FF0000.svg)](https://youtu.be/WKqxvgXiPM4)

**Repository:** [https://github.com/kannon007/btc-vls-hw-box](https://github.com/kannon007/btc-vls-hw-box) · **90s HD Demo:** [YouTube](https://youtu.be/WKqxvgXiPM4) / [Release MP4 (`v0.1.0-demo`)](https://github.com/kannon007/btc-vls-hw-box/releases/tag/v0.1.0-demo) · **Upstream VLS:** [`!958` (`#575` — **MERGED** `80869ed4`)](https://gitlab.com/lightning-signer/validating-lightning-signer/-/merge_requests/958) & [`#597` (embedded `watch_version` pagination spec adopted)](https://gitlab.com/lightning-signer/validating-lightning-signer/-/work_items/597)

[![BTC VLS Hardware Box — 90s Walkthrough Preview](docs/assets/demo_preview.gif)](https://youtu.be/WKqxvgXiPM4)

---

## Hardware & Enclosure Previews (Rev 1.0)

| Populated 4-Layer PCB (3D Top) | Populated 4-Layer PCB (3D Bottom) |
| :---: | :---: |
| ![BTC VLS Hardware Box 3D Top](hardware/renders/pcb_3d_top.png) | ![BTC VLS Hardware Box 3D Bottom](hardware/renders/pcb_3d_bottom.png) |

| Matte-Emerald ENIG Layout (`85 × 65 mm`) | Worst-Case Tolerance Enclosure (`90.6 × 70.6 × 25.4 mm`) |
| :---: | :---: |
| ![BTC VLS Hardware Box 2D Top Layout](hardware/renders/pcb_top.png) | ![BTC VLS Hardware Box Parametric Enclosure](hardware/renders/enclosure_preview.png) |

---

## Why BTC VLS Hardware Box?

Sovereign Lightning routing nodes are forced to choose between keeping hot private keys on internet-facing Linux servers or using blind remote signers. While upstream **Validating Lightning Signer (`vls-core`)** solves key and policy isolation in Rust, existing embedded options fail 24/7 production requirements (see full analysis in [`docs/PHASE0_FALSIFICATION_REPORT.md`](docs/PHASE0_FALSIFICATION_REPORT.md)):

- Upstream `vls-signer-stm32` (STM32F413 dev board) requires `secp-lowmemory` (~1,539 ms signing latency), `tracker_size_workaround`, `timeless_workaround`, and rollback-vulnerable FAT32 microSD storage, hitting RAM limits around ~100 channels with open crashes (`#466`, `#485`, `#488`).
- `stakwork/sphinx-key` (ESP32-C3 Wi-Fi/MQTT) stalled in Feb 2024 and exposes an RF/MQTT stack.
- Air-gapped L1 hardware wallets (SeedSigner, Krux, Specter DIY, Coldcard, BitBox02, Frostsnap) cannot run stateful sub-50 ms continuous HTLC routing validation.

**BTC VLS Hardware Box** eliminates every one of those compromises:

- **Real Upstream VLS (`no_std + alloc`):** Runs real `vls-core`, `vls-protocol`, `vls-protocol-signer`, `vls-persist`, and `txoo` with **zero** security-weakening workarounds (`secp-lowmemory`, `tracker_size_workaround`, `timeless_workaround`, and `VLS_PERMISSIVE`/`developer` strictly forbidden in release builds).
- **Hardware Anti-Rollback & Atomic Persistence:** **FM25V10-GTR** (128 KiB SPI FRAM) with `postcard` binary A/B Ping-Pong CRC32 commits bound to an **ATECC608B** hardware monotonic counter (`1-version rollback = hard halt`), plus ChaCha20-Poly1305 encrypted cold spillover to **W25Q64JV** (64 Mbit QSPI NOR).
- **24/7 Routing + Physical Human Authority:** Routine balanced HTLCs sign automatically within `SimplePolicy` / `VelocityControl` / `EnforceBalance` / `TXOO` bounds; unknown on-chain sweeps, `SignAnchorspend` (fixing `#488`), and policy mutations require on-device 2.0" **ST7789** screen review + mechanical button confirmation, hardware-gated by a physical 3-position **`ENFORCING` / `RECOVERY` / `SETUP`** slide switch.
- **Galvanically Isolated Comms & Industrial Power:** Radio-free **STM32H743VIT6** (480 MHz Cortex-M7, 2 MiB ECC Flash, 1 MiB SRAM), **1500 Vrms** isolated RMII Ethernet (`LAN8720AI` + `HR911105A` with inner/bottom 3-layer magnetics copper-pour keepout + `C34` `1 nF/2 kV` `2.60 mm` gap) carrying `Noise_XK_25519_ChaChaPoly_BLAKE2s` (up to 1 MiB frames, fixing `#597`), optional **2500 Vrms** isolated USB-C (`ADuM3160BRWZ` + `B0505S-1WR3` Pro SKU, full 4-layer `>= 2.60 mm` isolation moat), wide-input `6–36 V` DC 4-stage protected power (`PPTC + SMBJ36A + FDD5614P PMOS + LM5164DDAR`), and `CR1220` VBAT hardware RTC (`32.768 kHz` LSE).
- **100% Locally Verified Before PCB Fabrication:** Bare-metal Cortex-M7 QEMU execution, live `bitcoind -regtest` + CLN 1,000-HTLC routing stress test, 100-block reorg test, 10-vector adversarial host-compromise red-team suite, bit-for-bit reproducible firmware builds verified via `verify-reproducible.sh` (`local` double-clean mode, with locked `rust:1.88.0-bookworm` `Dockerfile` for containerized builds), and ERC/DRC-clean KiCad 8 4-layer PCB + worst-case-tolerance OpenSCAD enclosure (`1.72 mm` thickness / `+0.10 mm` outline).

---

## Verified Engineering Metrics

| Metric | Measured Value | Source |
| :--- | :--- | :--- |
| **Core Firmware & 120-Ch Storage Budget** | **18/18** tests passed (`vls-core v0.15.0-rc.1`, `#![forbid(unsafe_code)]`); 120 real channels -> `80,597 B` FRAM hot log (`< 128 KiB`), `59,881 B` (`499 B/ch`) encrypted NOR spill, `532 KiB` live / `810 KiB` peak host heap | `firmware/vls-hw-core/` |
| **STM32H743 Release Binary Footprint** | **Flash:** `2,045,480 B` (`1,997.5 KiB` / `2,048 KiB` = `97.5%`, incl. full `1,088 KiB` secp256k1 tables; `50.5 KiB` free + 8 MiB QSPI NOR OTA staging); **Static RAM:** `770,996 B` (`752.9 KiB` / `1,024 KiB` main SRAM, `696 KiB` dual-pool heap + `24 B` BKPSRAM); bit-for-bit reproducible (`ac4be2c0...`) | `firmware/vls-hw-stm32h7`, `sim/reports/latest_benchmark.json` |
| **Cortex-M7 QEMU Signing & 100-Ch Heap** | QEMU `mps2-an500` (25 MHz): ECDSA heartbeat **`2.80 ms` avg**, Commitment TX sign **`17.53 ms` avg** (`17,534 µs`), Noise XK+COBS loopback **`54.2 ms`**, live UART0 `vls-hw-proxy` Ping **`139.0 ms`**; **100 ch**: `heap_cur = 381.2 KiB`, `heap_peak = 618.4 KiB` (`< 696 KiB`), `fram_used = 73,256 B`, `nor_cold = 495 B/ch`, 1-ver rollback (`113<114`) **HALTED**, tearing **5/5 PASS** | `firmware/vls-hw-qemu`, `sim/reports/latest_benchmark.json` |
| **Regtest CLN E2E & 1,000-HTLC Stress** | **CLN `v25.02.2` + `bitcoind v28.1.0` E2E: 8/8 PASS** (10 live HW-signed BOLT11 payments, `P50 = 2,170.43 ms`, `672` HW RPCs, mutual + force-close, live FRAM rollback halt); **1,000-HTLC Noise XK stress (WSL2 Linux): 6/6 PASS** (`P50 = 0.890 ms`, `P99 = 15.671 ms`, `602.5 ops/s`, RSS `18,532 -> 19,400 KB`, 100-block deep reorg, `#597` `144,006 B` frame) | `sim/reports/latest_benchmark.json` |
| **10-Vector Adversarial Red-Team Suite** | **10/10 PASS (100% rejection)**: non-allowlisted sweep, unbalanced HTLC, CLTV delta, fee burn, velocity cap, DBID reuse, revoked commit, FRAM rollback (`10<20` HALT), **128/128 verified mid-commit tearing cuts + Superblock A/B bitflip**, stale TXOO/Sybil alarm | `sim/harness/src/bin/sim_adversarial.rs`, `sim/reports/latest_benchmark.json` |
| **Upstream VLS Contributions (`#575`, `#597`)** | **MR `!958` (`#575`) MERGED into upstream `main` (`80869ed4`)**; embedded `watch_version: u64` + `last_known_version` pagination architecture adopted in upstream `#597` (`!959` closed cleanly in favor of the 4-step split); `4/4` local regression tests pass | `upstream-patches/`, GitLab `!958` / `#597` |
| **KiCad 8 4-Layer PCB ERC / DRC** | **`85.0 × 65.0 mm`** 4-layer (`F.Cu/GND/+3V3/B.Cu`, 163 footprints, **2,499 trace segments, 483 vias, 17 filled zones** [8 `F.Cu` power pours], **159/159** VRML 3D models); **`kicad-cli 8.0.9`: 0 ERC errors/warnings, 0 DRC errors/warnings/unconnected/schematic-parity issues**; 4-layer USB moat `>= 2.60 mm` (`F.Cu=2.600`, `In1=3.000`, `In2=3.550`, `B.Cu=3.000 mm`); 3D renders: [top](hardware/renders/pcb_3d_top.png) / [bottom](hardware/renders/pcb_3d_bottom.png) | `hardware/pcb/`, `hardware/renders/` |
| **Verified JLCPCB BOM (Standard / Pro)** | 69 LCSC lines — **Standard ETH:** `$31.54` PCBA + `$4.15` off-PCB = **`$35.69`**; **Pro Dual-Isolated:** `$38.39` PCBA + `$4.15` off-PCB = **`$42.54`** | `hardware/manufacturing/bom_jlcpcb.csv` |
| **Enclosure Worst-Case Tolerance Audit** | **20/20 PASS** (`90.6 × 70.6 × 25.4 mm` outer) at worst-case `85.10 × 65.10 × 1.72 mm` (`0.0000 mm` max cutout error, `0.20 mm` anti-rattle plunger play, sealed SWD `J5`) | `hardware/enclosure/verify_tolerances.py` |

---

## Repository Layout

```text
btc-vls-hw-box/
├── firmware/
│   ├── Cargo.toml                 # Workspace for no_std core & transport crates
│   ├── vls-hw-core/               # Upstream VLS integration, FramKvvPersister, HardwareApprover, SignerEngine
│   ├── vls-hw-transport/          # Noise XK mutual auth + <=1 MiB bounded TCP & COBS-CRC32 framing
│   ├── vls-hw-stm32h7/            # Bare-metal STM32H743VIT6 firmware (pinout locked to hardware/)
│   └── vls-hw-qemu/               # Bare-metal Cortex-M7 ELF for QEMU mps2-an500 (selftest + uart_daemon)
├── bridge/
│   ├── vls-hw-proxy/              # Drop-in CLN hsmd proxy (Noise XK Ethernet/USB + TXOO + #575/#597 fixes)
│   ├── vls-hw-ctl/                # Operator CLI (pairing, status, SHA-256 verification, recovery dry-run)
│   └── vls-hw-emu/                # Native hardware box runner wrapping real vls-hw-core SignerEngine
├── sim/
│   ├── renode/                    # STM32H743 Renode .repl/.resc platform definitions
│   ├── harness/                   # Rust 1,000-HTLC stress, 100-block reorg & 10-vector adversarial binaries
│   ├── tests/                     # Live bitcoind + 2-node CLN Regtest E2E runner (regtest_cln_e2e.py)
│   ├── scripts/                   # QEMU Cortex-M7 runner & benchmark aggregator
│   ├── reproducible/              # Locked Dockerfile + verify-reproducible.sh bit-for-bit SHA-256 check
│   └── reports/                   # Structured benchmark & verification outputs (latest_benchmark.json)
├── upstream-patches/              # Upstream-ready Git patches & test repros for VLS #575 and #597
├── hardware/
│   ├── LICENSE-CERN-OHL-S-v2      # Open Hardware License (CERN-OHL-S v2)
│   ├── PINOUT_AND_POWER.md        # Canonical STM32H743VIT6 LQFP-100 pinout & 4-stage power contract
│   ├── EASYEDA_IMPORT.md          # EasyEDA Pro import & JLCPCB ordering guide
│   ├── pcb/                       # Native KiCad 8 schematic, project & 4-layer PCB layout
│   ├── manufacturing/             # Gerbers, jlcpcb_gerbers.zip, master BOM/CPL & 1-click per-SKU packs (`jlcpcb_standard_eth/`, `jlcpcb_pro_dual_iso/`)
│   ├── renders/                   # Schematic, matte-emerald ENIG 2D & populated 3D PCB renders (`pcb_3d_top.png`, `pcb_3d_bottom.png`)
│   └── enclosure/                 # Parametric OpenSCAD enclosure, STLs & verify_tolerances.py
├── docs/
│   ├── PROJECT_BRIEF.md           # Original project thesis & engineering constraints
│   ├── PHASE0_FALSIFICATION_REPORT.md # Competitor & OpenSats ecosystem falsification record
│   ├── ARCHITECTURE.md            # Complete software/hardware architecture & memory/latency budget
│   ├── SECURITY_THREAT_MODEL.md   # Adversary profiles, mitigations, red-team matrix & residual risks
│   └── HARDWARE_MANUFACTURING_AND_FLASHING.md # JLCPCB SMT, FPC assembly rule, flashing & CLN guide
├── opensats/                      # Ready-to-submit Q1 2027 (Jan 2027) OpenSats grant package
│   ├── OPENSATS_FORM_COPY_PASTE.md # Field-by-field copy-paste sheet for opensats.org/apply
│   ├── GRANT_PROPOSAL_2027Q1.md
│   ├── BUDGET_AND_MILESTONES.md
│   ├── DEMO_VIDEO_SCRIPT.md
│   └── REFERENCE_OUTREACH.md
├── LICENSE-APACHE                 # Apache License 2.0 (Software)
└── LICENSE-MIT                    # MIT License (Software)
```

---

## Quick Start (100% Local Verification)

```bash
# 0. Clone canonical repository
git clone https://github.com/kannon007/btc-vls-hw-box.git
cd btc-vls-hw-box

# 1. Run core firmware unit tests, anti-rollback, tearing & 120-channel RAM/FRAM budget tests
cargo test --manifest-path firmware/Cargo.toml --locked

# 2. Cross-compile bare-metal STM32H743 & QEMU Cortex-M7 release ELFs (picks up crate .cargo/config.toml)
(cd firmware/vls-hw-stm32h7 && cargo build --release --locked --target thumbv7em-none-eabihf)
(cd firmware/vls-hw-qemu && cargo build --release --locked --target thumbv7em-none-eabihf)

# 3. Run bare-metal Cortex-M7 QEMU selftest + live UART0 Noise XK proxy handshake (Linux/WSL2)
./sim/scripts/run_qemu_suite.sh

# 4. Run 1,000-HTLC routing stress, 100-block deep reorg & 10-vector adversarial red-team suites
cargo run --release --locked --manifest-path sim/harness/Cargo.toml --bin sim-htlc-bench
cargo run --release --locked --manifest-path sim/harness/Cargo.toml --bin sim-adversarial

# 5. Run live bitcoind -regtest + 2-node CLN E2E test (Linux/WSL2 with bitcoind & lightningd)
python3 sim/tests/regtest_cln_e2e.py

# 6. Verify deterministic bit-for-bit STM32H7 firmware builds (local or docker)
./sim/reproducible/verify-reproducible.sh vls-hw-stm32h7 local

# 7. Run Enclosure worst-case positive tolerance check (85.10x65.10x1.72 mm, 20/20 PASS)
python3 hardware/enclosure/verify_tolerances.py
```

For full JLCPCB fabrication, deterministic SWD flashing, and Core Lightning `subdaemon=hsmd:/usr/local/bin/vls-hw-proxy` deployment instructions, see [`docs/HARDWARE_MANUFACTURING_AND_FLASHING.md`](docs/HARDWARE_MANUFACTURING_AND_FLASHING.md).

---

## Licensing

- **Software (`firmware/`, `bridge/`, `sim/`, `upstream-patches/`, `docs/`, `opensats/`):** Dual-licensed under either [Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT), at your option.
- **Hardware (`hardware/`):** Licensed under the [CERN Open Hardware Licence Version 2 – Strongly Reciprocal (CERN-OHL-S v2)](hardware/LICENSE-CERN-OHL-S-v2).
