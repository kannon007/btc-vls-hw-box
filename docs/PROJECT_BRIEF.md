# Bitcoin Validating Lightning Signer (VLS) Standalone Hardware Box — Project Brief

- **Public Repository**: [https://github.com/kannon007/btc-vls-hw-box](https://github.com/kannon007/btc-vls-hw-box)
- **Target Funding & Revenue**: **OpenSats** ($20,000 – $50,000 USD General / Hardware Fund) + **Tindie / Open-Hardware Direct Sales** to Lightning routing nodes & sovereign node operators
- **Core Thesis & Differentiation**:
  - Lightning nodes (CLN / LDK) are traditionally forced to keep hot private keys on internet-facing Linux servers; **Validating Lightning Signer (VLS)** solves this by isolating keys and running an independent chain/channel state validator inside a separate signer device.
  - While VLS core Rust crates exist (`lightning-signer/validating-lightning-signer`), sovereign node operators lack a **turnkey, reproducible open-source hardware PCB + enclosure + physical screen/button policy confirmation box** designed for 24/7 Lightning routing nodes (handling real-time HTLC signing with hardware velocity/spend/allowlist limits and physical override buttons).
  - Our unfair advantage: **full-stack Open Hardware (KiCad / EasyEDA Pro PCB + isolated power + physical screen/buttons + enclosure) + embedded Rust VLS firmware** that can be funded by OpenSats AND sold long-term as an open-source hardware appliance.

## Mandatory Hardware & Engineering Constraints
1. **100% Local PC Testability First (Zero Sunk Hardware Cost)**:
   - Full VLS Rust firmware + policy engine + serial/USB/Ethernet RPC bridge MUST be verified locally on PC/WSL2 (QEMU / Renode + `bitcoind` regtest + CLN/LDK real channel open/route/force-close + adversarial host-compromise policy rejection tests) BEFORE ordering PCBs.
2. **PCB & PCBA Standards**:
   - Wide-voltage / PoE / USB-C isolated power with `PPTC + TVS + PMOS` reverse-polarity protection; galvanic isolation on host interface where applicable; enclosure tolerances checked at worst-case positive tolerance (PCB thickness `1.72mm`, outline `+0.10mm`); JLCPCB / EasyEDA Pro SMT-friendly BOM.
3. **Zero AI-1-Day Commodity Moat**:
   - Real-time embedded Rust VLS state validation, hardware monotonic anti-rollback storage (FRAM / Flash / RPMB / SE), physical screen + button approval UX for high-value sweeps/policy changes, and reproducible hardware + deterministic firmware builds.

## Phase-0 Scope (Plan & Falsification ONLY — No Coding Yet)
1. **Live Competition & OpenSats Falsification**:
   - Research OpenSats past/active VLS grants, `gitlab.com/lightning-signer/validating-lightning-signer` (especially existing `vls-signer-stm32` or embedded targets), and competing open-hardware Lightning signers (Krux, SeedSigner, Coldcard, BitBox) to verify exact unfilled gaps.
   - Check real Lightning operator demand & pain points (RAM/flash footprint of VLS on STM32/ESP32/ARM Linux, signing latency for routing nodes, state persistence & anti-rollback).
2. **Hardware Architecture & BOM Blueprint**:
   - Evaluate whether MCU-class (`STM32H7` / `STM32U5` / `ESP32-S3` + external FRAM/SE) vs. low-power Arm Cortex-A (`STM32MP` / `i.MX` + OP-TEE) is optimal for VLS memory/speed requirements, with full BOM cost estimate and PCB block diagram.
3. **Firmware, Local Regtest/QEMU Test Plan & OpenSats Proposal Blueprint**:
   - Define crate architecture, local regtest + CLN/LDK end-to-end test harness, adversarial threat model, and milestone plan (Grant + Open-Hardware commercialization path).
