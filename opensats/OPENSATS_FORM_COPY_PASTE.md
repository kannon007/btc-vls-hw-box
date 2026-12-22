# OpenSats `opensats.org/apply` Copy-Paste Submission Sheet (Q1 2027 Window)

> **Purpose:** Ready-to-paste answers mapped directly to the structured fields on `https://opensats.org/apply` for the **Q1 2027 General Fund window (opens Jan 1, 2027 – closes Feb 28, 2027)**. Every metric below matches our live public repository, `sim/reports/latest_benchmark.json`, `hardware/manufacturing/bom_jlcpcb.csv`, and **3/3 green GitHub Actions CI run `#49209422427`** (commit `c89e3c3`).

---

## 1. Basic Project Metadata

- **Project Name:**
  `BTC VLS Hardware Box`

- **Website / Code Repository URL:**
  `https://github.com/kannon007/btc-vls-hw-box`

- **Live CI / Verification Proof URL:**
  `https://github.com/kannon007/btc-vls-hw-box/actions/runs/49216091786` *(3/3 jobs green)*

- **Upstream VLS Contributions (Verified on GitLab):**
  - `#575` (`clap` v4 `remote_hsmd_serial` fix): [`!958`](https://gitlab.com/lightning-signer/validating-lightning-signer/-/merge_requests/958) — **APPROVED & MERGED into upstream `main` (`80869ed4`, closing `#575`)**
  - `#597` / `#596` (bounded replies & watch pagination): [`#597`](https://gitlab.com/lightning-signer/validating-lightning-signer/-/work_items/597) — maintainer adopted our embedded `no_std` recommendation (`256 KiB` reply ceiling + monotonic `watch_version: u64` + `last_known_version` instead of signer-side snapshots); initial [`!959`](https://gitlab.com/lightning-signer/validating-lightning-signer/-/merge_requests/959) closed cleanly in favor of the coordinated 4-step split.

- **Open-Source Licenses:**
  - Software (`firmware/`, `bridge/`, `sim/`, `upstream-patches/`): **Apache-2.0 OR MIT**
  - Hardware (`hardware/` — KiCad 8 schematics, 4-layer PCB, Gerbers, BOM/CPL, OpenSCAD enclosure): **CERN-OHL-S v2**

- **Target Fund:**
  `General Fund (Bitcoin / Lightning Security & Open-Source Hardware)`

- **Short 1-Line Summary (Tagline):**
  > Turnkey, 100% open-source STM32H743 hardware appliance and embedded Rust Validating Lightning Signer (VLS) for 24/7 Core Lightning routing nodes, featuring FRAM + Secure Element anti-rollback, galvanically isolated Noise XK comms, and physical confirmation buttons.

---

## 2. Project Description (Copy-Paste Block)

```text
Sovereign Lightning routing nodes currently face an unacceptable trade-off: keep hot private keys directly on internet-facing Linux servers (where a single root compromise drains all channels) or use blind remote signers (which faithfully sign an attacker's malicious transactions). While Validating Lightning Signer (VLS) solves key and policy isolation in Rust, node operators still lack a turnkey, reproducible open-source hardware appliance built for 24/7 routing.

Upstream vls-signer-stm32 is an unenclosed STM32F413 dev-board prototype with ~1,539 ms signing latency (secp-lowmemory), 320 KiB RAM exhaustion around ~100 channels, mandatory security workarounds (tracker_size_workaround, timeless_workaround), rollback-vulnerable FAT32 microSD storage, and unresolved crashes (#466, #485, #488). Meanwhile, stakwork/sphinx-key (ESP32-C3 Wi-Fi/MQTT) stalled in Feb 2024, and air-gapped L1 hardware wallets (SeedSigner, Krux, Specter DIY, Coldcard, BitBox02, Frostsnap) cannot perform stateful sub-50 ms continuous HTLC routing validation.

BTC VLS Hardware Box solves this end-to-end as a 100% FOSS open-hardware + embedded-Rust appliance scoped honestly to Core Lightning (CLN) 24/7 routing nodes (primary target via drop-in vls-hw-proxy hsmd) and experimental LDK (lnrod) — explicitly making no LND claims until upstream VLS/LND signing hooks exist:

1. Hardware (CERN-OHL-S v2, 85.0 x 65.0 mm 4-layer KiCad 8 PCB):
   - Radio-free STM32H743VIT6 (480 MHz Cortex-M7, 2 MiB ECC Flash, 1 MiB SRAM, TRNG, RMII MAC, VBAT RTC + 32.768 kHz LSE).
   - FM25V10-GTR (128 KiB SPI FRAM) for atomic A/B Ping-Pong postcard state commits + ATECC608B hardware monotonic counter anti-rollback (1-version rollback = hard halt) + W25Q64JV (64 Mbit QSPI NOR) for SIV-nonce ChaCha20-Poly1305 encrypted cold spillover (SPI3 pins reserved for Rev 2.0 TROPIC01 migration).
   - Galvanic isolation & industrial power: 1500 Vrms LAN8720AI + HR911105A Ethernet, optional 2500 Vrms ADuM3160 + B0505S USB-C (Pro Dual-Isolated SKU, >= 2.60 mm 4-layer moat verified across all 4 layers), 4-stage 6-36 V DC protection (PPTC + SMBJ36A + FDD5614P PMOS + LM5164DDAR), 2.0" ST7789 IPS + 4 tactile buttons + physical 3-position ENFORCING/RECOVERY/SETUP slide switch ((0,0)=FAULT_HALT).
   - Ready to manufacture today: 0 kicad-cli 8.0.9 ERC/DRC/schematic-parity errors, 1-click per-SKU JLCPCB packs (Standard ETH $31.54 PCBA / $35.69 total; Pro Dual-Isolated $38.39 PCBA / $42.54 total), and parametric OpenSCAD enclosure passing 20/20 checks at worst-case 85.10 x 65.10 x 1.72 mm.

2. Firmware, Host Bridge & Verified Proof of Work (Apache-2.0 / MIT):
   - Integrates real upstream vls-core v0.15.0-rc.1 (rev fcdb7805...) + txoo 0.10.0 (no_std + alloc, #![forbid(unsafe_code)]) with ZERO forbidden workarounds (no secp-lowmemory, no tracker_size_workaround / MAX_REORG_SIZE=100 enforced, no timeless_workaround, no VLS_PERMISSIVE).
   - STM32H743 release binary fits inside silicon with full 1,088 KiB secp256k1 tables (Flash 2,045,480 B / 2,048 KiB; Static RAM 770,996 B / 1,024 KiB; verified bit-for-bit reproducible via verify-reproducible.sh + locked rust:1.88.0-bookworm Dockerfile), while onboard 8 MiB QSPI NOR XIP provides >1 MiB Flash expansion headroom for future Taproot/splicing/hybrid-PQ transport upgrades and hardware monotonic anti-rollback prepares for future BIP-360 / stateful PQ Lightning evolution.
   - Live public proof (3/3 green GitHub Actions CI run #49209422427, commit c89e3c3): bare-metal Cortex-M7 QEMU selftest (17.53 ms commit sign, 100 channels in 618.4 KiB peak heap, strict 1-version rollback 113<114 halted, 5/5 tearing cuts PASS), live bitcoind v28.1.0 + CLN v25.02.2 Regtest E2E (8/8 PASS, 10 live HW-signed BOLT11 payments, physical-Confirm sweep, live FRAM rollback halt), 1,000-HTLC Noise XK stress (P50 0.890 ms, P99 15.671 ms, 602.5 ops/s, RSS 18.5->19.4 MB, 100-block deep reorg), 10/10 adversarial red-team rejection suite (incl. 128/128 mid-commit tearing cuts + Superblock A/B bitflip fallback/halt), and upstream VLS patches for open issues #575 and #597 (both still open with 0 MRs as of Dec 2026).
```

---

## 3. Good-for-Bitcoin Impact & OpenSats Alignment (Copy-Paste Block)

```text
1. Good for Bitcoin (Decentralizing Lightning Routing Security):
   Routing nodes supply the liquidity that makes Lightning work as peer-to-peer money, yet only custodial LSPs can afford enterprise HSMs. Providing a ~$36-$43 BOM, reproducible open-hardware VLS appliance gives sovereign Core Lightning operators hardware-enforced key isolation, monotonic anti-rollback, and physical confirmation of on-chain sweeps without sacrificing 24/7 routing speed. Rather than forking VLS into a silo, we directly strengthen upstream VLS by contributing tested fixes for #575 and #597 and publishing a battle-tested no_std persistence/approval reference architecture.

2. 100% Free and Open-Source (Zero Lock-In):
   Every line of Rust firmware, proxy, test harness, and patch is dual-licensed Apache-2.0 / MIT; every KiCad schematic, 4-layer PCB, Gerber, per-SKU JLCPCB BOM/CPL, and OpenSCAD enclosure is CERN-OHL-S v2. Anyone worldwide can reproduce bit-for-bit identical firmware SHA-256 hashes and order boards directly from JLCPCB with zero royalties or NDAs. Grant funds pay exclusively for public FOSS R&D, prototype silicon bring-up, security review, and zero-cost operator pilot units; long-term post-grant availability is self-sustained via optional low-margin Tindie/BTCPay assembled hardware sales (Track 2 unit economics documented in opensats/BUDGET_AND_MILESTONES.md).

3. Transparency & Education:
   All schematics, 2D/3D renders, ERC/DRC reports, benchmark JSONs, threat model (including honest residual risks), JLCPCB/FPC assembly warnings, and CLN deployment guides are public in Git. We commit to monthly public build logs (oscilloscope captures, 30-day Testnet4 burn-in telemetry, external audit findings, and upstream MR links) throughout the 6-month grant.
```

---

## 4. Timeline & 3-Milestone USD Budget (Copy-Paste Block)

- **Requested Grant Total:** **`$42,000 USD`** *(settled in BTC per OpenSats milestone schedule; lean minimum viable floor: **`$36,000 USD`** without cutting core FOSS deliverables — full breakdown in [`BUDGET_AND_MILESTONES.md`](./BUDGET_AND_MILESTONES.md))*
- **Grant Duration:** `6 Months` (Q2–Q3 2027 upon Q1 2027 approval)

```text
Budget Allocation ($42,000 USD total, settled in BTC across 3 verified Stop/Go milestones):
- Embedded Rust & VLS Upstream Engineering (6 mo): $24,000 (57.1%)
- Rev 1.0 + Rev 1.1 4-Layer ENIG PCBA Prototype Spins (Standard & Pro SKUs): $5,500 (13.1%)
- Lab Test Fixtures, Isolation Verification & Automated Power-Cut Relay Rig: $3,500 (8.3%)
- Focused Independent Security & Hardware Audit Micro-Bounty: $5,000 (11.9%)
- Community Pilot Batch & Shipping (10-15 zero-cost units to CLN operators/reviewers): $2,500 (6.0%)
- Reproducible CI, Assembly Photography & Parts Contingency: $1,500 (3.6%)

Milestones & Objective Stop/Go Gates:
- Milestone 1 (Months 1-2 | $14,000 in BTC): Fabricate 10-15 Rev 1.0 PCBs (Standard + Pro), complete physical STM32H743 silicon bring-up (4-stage 6-36V power, 1500Vrms ETH / 2500Vrms USB moats, FM25V10, ATECC608B, W25Q64JV, ST7789, buttons, mode switch, VBAT RTC), shepherd upstream VLS MRs #575/#597.
  Stop/Go Gate M1: Public video + raw oscilloscope/serial logs showing physical Rev 1.0 hardware completing live Regtest CLN 1,000-HTLC routing, physical button reject on malicious sweep, and physical FRAM rollback hard-halt.
- Milestone 2 (Months 3-4 | $15,000 in BTC): Release Rev 1.1 KiCad/enclosure errata spin (0 ERC/DRC/parity, 20/20 tolerances), run 30-day continuous 24/7 Signet/Testnet4 CLN burn-in (100+ channels + 1,000+ physical relay power-cut cycles), complete & publish external security review of anti-rollback/Noise XK/moats, tag reproducible v1.0.0-rc1 verified by >=2 independent builders.
  Stop/Go Gate M2: Zero unresolved critical/high audit findings, zero heap leaks over 30-day burn-in, reproducible binary hashes published.
- Milestone 3 (Months 5-6 | $13,000 in BTC): Ship 10-15 zero-cost Rev 1.1 pilot units to volunteer CLN routing operators & VLS reviewers, publish finalized v1.0.0 FOSS firmware + Rev 1.1 turnkey CERN-OHL-S v2 JLCPCB/EasyEDA package + operator runbooks + final transparency report.
  Stop/Go Gate M3: >=5 independent operator field-test reports, complete FOSS release tags, handoff to self-sustaining community/Tindie hardware availability.
```

---

## 5. Demo Video Link Slot

- **Demo Video URL:** `https://youtu.be/WKqxvgXiPM4` *(Unlisted 90-second 1080p HD technical walkthrough covering zero-workaround VLS audit, bare-metal Cortex-M7 QEMU, 10/10 red-team + live CLN Regtest, 4-layer KiCad 8 PCB/enclosure renders, and the 6-month / $42k roadmap)*
- **How to Record in 5 Minutes:** Follow [`DEMO_VIDEO_SCRIPT.md`](./DEMO_VIDEO_SCRIPT.md) and drive the live terminal capture directly via `DEMO_PAUSE=2 bash sim/scripts/demo_record.sh --fast` (or `--with-cln` for live 2-node CLN Regtest), paired with `hardware/renders/pcb_3d_top.png`, `pcb_top.png`, and `enclosure_preview.png`.

---

## 6. Two Written Technical References Checklist

- **Reference 1 (VLS Core / Lightning Maintainer):**
  - Name & Handle: `<REF1_NAME_AND_HANDLE>`
  - Email / Contact: `<REF1_CONTACT>`
  - Outreach Template: Template A in [`REFERENCE_OUTREACH.md`](./REFERENCE_OUTREACH.md) (after submitting `#575` & `#597` MRs via `upstream-patches/MR_SUBMISSION_GUIDE.md`)
- **Status:** `[x] MR !958 MERGED (80869ed4) & #597 spec adopted  [x] Outreach sent  [ ] Reference confirmed`

- **Reference 2 (CLN Routing Operator / Open-Hardware Contributor):**
  - Name & Handle: `<REF2_NAME_AND_HANDLE>`
  - Email / Contact: `<REF2_CONTACT>`
  - Outreach Template: Template B in [`REFERENCE_OUTREACH.md`](./REFERENCE_OUTREACH.md)
  - Status: `[ ] Outreach sent  [ ] Reference confirmed`

---

## 7. Jan 1, 2027 Q1 Submission Flight Checklist

1. `[x]` Public GitHub repo live (`https://github.com/kannon007/btc-vls-hw-box`) with 3/3 green CI (`#49209422427`, commit `c89e3c3`) and zero secrets/personal paths.
2. `[x]` Complete KiCad 8 4-layer PCB (0 ERC/DRC/parity), 1-click per-SKU JLCPCB packs (`jlcpcb_standard_eth/`, `jlcpcb_pro_dual_iso/`), 2D/3D renders, and 20/20 OpenSCAD enclosure STLs published under `CERN-OHL-S v2`.
3. `[x]` Submit real upstream GitLab contributions: MR `!958` (`#575`) **MERGED into `main` (`80869ed4`)**, and embedded `watch_version: u64` pagination architecture adopted in `#597`.
4. `[x]` Record & upload concise 90-second 1080p HD demo video (`https://youtu.be/WKqxvgXiPM4`).
5. `[ ]` Send Templates A & B from [`REFERENCE_OUTREACH.md`](./REFERENCE_OUTREACH.md) and confirm both written references before submission.
6. `[ ]` Log in to `https://opensats.org/apply` with GitHub during **Jan 1 – Feb 28, 2027** (target first week of January 2027), paste sections 1–6 above, attach/link full [`GRANT_PROPOSAL_2027Q1.md`](./GRANT_PROPOSAL_2027Q1.md) & [`BUDGET_AND_MILESTONES.md`](./BUDGET_AND_MILESTONES.md), and submit.
