# Budget, Milestones & Open-Hardware Sustainability Economics

**Grant Request:** **$42,000 USD** (within $36,000–$45,000 target envelope; lean $36,000 minimum viable scope noted below)  
**Payout Alignment:** Aligned with OpenSats' standard grant disbursement model — milestone payouts denominated in USD and **settled in BTC** upon completion and verification of objective Stop/Go deliverables.  
**Duration:** 6 Months (Q2–Q3 2027 upon Q1 2027 window approval)

---

## 1. Track 1: OpenSats Grant Budget Breakdown ($42,000 USD)

OpenSats grant funds pay **exclusively** for 100% FOSS engineering, physical prototype fabrication, lab testing/verification, external security review, and community pilot validation units. Zero grant funds are used for commercial inventory or marketing.

| Cost Category | Allocation (USD) | % of Total | Justification |
| :--- | :---: | :---: | :--- |
| **Embedded Rust & VLS Upstream Engineering** (6 mo part/full-time contributor stipends) | $24,000 | 57.1% | Physical STM32H743 bring-up, `ATECC608B`/`FM25V10`/`LAN8720A` silicon drivers, upstream VLS MR shepherding (`#575`, `#597`, `#488`), 30-day Testnet4/Signet CLN burn-in, deterministic OTA/build hardening. |
| **PCB Fabrication, SMT PCBA & Prototype Spins (Rev 1.0 + Rev 1.1)** | $5,500 | 13.1% | 2 full JLCPCB 4-layer ENIG PCBA spins (10–15 units Rev 1.0 + 20 units Rev 1.1 across Standard & Pro Dual-Isolated SKUs), displays, enclosures (MJF/PETG/CNC test), shipping & customs. |
| **Lab Test Fixtures & Electrical Compliance Verification** | $3,500 | 8.3% | Isolated power/surge bench verification, HiPot/isolation moat verification checks, current-probe & logic-analyzer fault-injection rig (automated power-cut relay harness for physical tearing tests). |
| **Independent Security & Hardware Audit Micro-Bounty** | $5,000 | 11.9% | Focused external review of `FramKvvPersister` anti-rollback logic, `vls-hw-transport` Noise XK framing, STM32H7 RDP/secure-boot docs, and Rev 1.1 schematic/PCB isolation clearance. |
| **Community Pilot Test Batch & Shipping (10–15 Operator Units)** | $2,500 | 6.0% | Zero-cost pilot test units shipped to volunteer CLN routing node operators & VLS contributors for independent field testing and bug reporting. |
| **Documentation, Reproducible CI Runners & Contingency** | $1,500 | 3.6% | Self-hosted ARM/QEMU/Regtest CI runner expenses, high-res assembly photography, and minor parts replacement contingency. |
| **Total Requested Grant** | **$42,000** | **100%** | *(Lean floor option: **$36,000** by scaling audit micro-bounty to $3,000, prototype spins to $4,000, and engineering stipend to $21,500 without cutting core FOSS deliverables.)* |

---

## 2. Three-Milestone Execution Plan & Hard Stop/Go Gates

Each milestone carries objective, publicly verifiable acceptance criteria. Funds for the next milestone are only requested after the previous Stop/Go gate is met publicly in Git.

### Milestone 1 — Silicon Bring-Up & Upstream VLS Patch Submission (Months 1–2 | Payout: $14,000 USD in BTC)

- **Deliverables:**
  1. Fabricate & assemble 10–15 Rev 1.0 PCBs (Standard Ethernet + Pro Dual-Isolated SKUs) via JLCPCB using published `hardware/manufacturing/` files.
  2. Complete bare-metal STM32H743 silicon bring-up: verify 480 MHz clock, 4-stage `6–36 V` DC power protection (`PPTC` + `SMBJ36A` + `FDD5614P` PMOS + `LM5164`) & reverse-polarity blocking, `FM25V10` SPI FRAM, `W25Q64JV` QSPI NOR, `ATECC608B` I2C monotonic counter, `ST7789` 240x320 IPS, 4 mechanical buttons, 3-position physical mode switch (`(0,0)=FAULT_HALT`), `CR1220` VBAT RTC, `LAN8720AI`/`HR911105A` Ethernet, and optional `ADuM3160` USB-C.
  3. Submit and actively shepherd upstream VLS GitLab MRs for **`#575`** (`remote_hsmd_serial` `clap` v4 fix) and **`#597`** (1 MiB reply framing).
  4. Publish physical silicon benchmark report comparing actual STM32H743 signing latency & heap usage against QEMU baseline.
- **Stop/Go Gate M1:** Public video + raw serial/oscilloscope logs proving physical Rev 1.0 hardware completes live Regtest CLN channel open, 1,000-HTLC routing, physical button reject on malicious sweep, and physical FRAM rollback hard-halt.

### Milestone 2 — Rev 1.1 Errata Spin, 30-Day Burn-In & Security Review (Months 3–4 | Payout: $15,000 USD in BTC)

- **Deliverables:**
  1. Release Rev 1.1 KiCad 8 schematics/PCB & OpenSCAD enclosure incorporating all Rev 1.0 DFM, thermal, EMI, and mechanical fit errata (zero ERC/DRC errors; verified worst-case `1.72 mm` / `+0.10 mm` tolerances).
  2. Execute a **30-day continuous 24/7 Signet/Testnet4 CLN routing burn-in** on physical Rev 1.1 hardware with 100+ simulated/live channels and automated physical relay power-cut tearing tests (1,000+ power-loss cycles with zero corrupted state).
  3. Complete focused external security review of `vls-hw-core` persistence/anti-rollback, Noise XK transport, and PCB isolation moats; publish full public audit report & remediation commits.
  4. Tag deterministic reproducible firmware `v1.0.0-rc1` verified by at least 2 independent builders reproducing identical SHA-256 hashes.
- **Stop/Go Gate M2:** Zero critical/high unresolved audit findings, zero memory leaks over 30-day burn-in (no `#466`-style heap growth), and reproducible binary hashes published publicly.

### Milestone 3 — Community Pilot Batch & Turnkey Public Release (Months 5–6 | Payout: $13,000 USD in BTC)

- **Deliverables:**
  1. Ship 10–15 Rev 1.1 pilot units to volunteer CLN routing node operators and VLS reviewers; collect and publish independent setup/field-test reports.
  2. Publish finalized `v1.0.0` firmware (`Apache-2.0 / MIT`) and `Rev 1.1` turnkey `CERN-OHL-S v2` manufacturing package (verified JLCPCB/EasyEDA one-click BOM/CPL + Gerbers + STL/STEP enclosure files).
  3. Publish complete step-by-step operator runbooks (CLN `vls-hw-proxy` deployment, TXOO oracle pairing, RDP hardening, `RECOVERY` mode drill) and final OpenSats transparency report.
- **Stop/Go Gate M3:** At least 5 independent operator confirmation reports on Testnet4/Mainnet, complete verified FOSS release tags, and published post-grant sustainability handoff.

---

## 3. Track 2: Self-Sustaining Open-Hardware Commercialization (Tindie / Direct Community Sales)

To prevent the project from becoming grant-dependent after Milestone 3, we pair 100% open-source hardware (`CERN-OHL-S v2`) with optional pre-assembled hardware sales (via Tindie and Bitcoin-native direct checkout using BTCPay Server) for node operators who prefer not to order PCBs and solder connectors themselves. Anyone remains free to self-manufacture directly from our Git repository.

### Unit Economics Model (Grounded in Verified Rev 1.0 BOM)

*All component BOM totals below are taken directly from `hardware/manufacturing/bom_jlcpcb.csv` (distinguishing verified BOM figures from estimated small-batch assembly/enclosure/logistics costs).*

| Cost Line Item (Batch Size: 50 Units) | Standard Ethernet SKU | Pro Dual-Isolated SKU | Basis / Source |
| :--- | :---: | :---: | :--- |
| **PCBA Electronic BOM Components** (JLCPCB/LCSC) | **`$31.54`** | **`$38.39`** | **Verified** (`bom_jlcpcb.csv`: 150 vs 153 PCB parts; `+$6.84` for `ADuM3160` + `B0505S` + bypass caps) |
| **Off-PCB Modules** (2.0" `ST7789` IPS `$3.80` + `CR1220` cell `$0.35`) | **`$4.15`** | **`$4.15`** | **Verified** (`bom_jlcpcb.csv` `ASSY` lines) |
| **Subtotal — Verified Total Electronic BOM** | **`$35.69`** | **`$42.54`** | **Verified** sum from `hardware/manufacturing/bom_jlcpcb.csv` |
| **4-Layer ENIG PCB (`85×65 mm`) + SMT/THT Assembly** (amortized @ 50 qty) | `$12.00` *(est.)* | `$13.50` *(est.)* | Estimated JLCPCB 4L JLC04161H-7628 ENIG + extended parts fee |
| **Enclosure (`90.6×70.6×25.4 mm` MJF/PETG) + M3 Fasteners** | `$10.50` *(est.)* | `$10.50` *(est.)* | Estimated MJF/FDM batch enclosure (`$9.00`) + M3 hardware (`$1.50`) |
| **QA Test, Flashing, Anti-Static Packaging & Defect Buffer (5%)** | `$6.50` *(est.)* | `$7.00` *(est.)* | Estimated bench QA + packaging |
| **Total Landed COGS (Est., Verified BOM + Est. Fab/Assy)** | **`$64.69`** *(est.)* | **`$73.54`** *(est.)* | `$35.69 + $29.00` (Std) / `$42.54 + $31.00` (Pro) |
| **Target Community Retail Price (Tindie / BTCPay)** | `$119 – $139` *(target)* | `$149 – $169` *(target)* | Accessible to sovereign node operators |
| **Target Gross Margin (Reinvested in Maintenance & Rev 2.0)** | **`$54.31 – $74.31`** (`45.6% – 53.5%`) | **`$75.46 – $95.46`** (`50.6% – 56.5%`) | Funds ongoing VLS upstream upkeep & `TROPIC01` Rev 2.0 R&D |

*Transparency Note:* Because hardware files are licensed under **CERN-OHL-S v2**, third-party regional Bitcoin hardware builders (e.g., in EU, LatAm, or Asia) are explicitly welcomed to manufacture and sell compliant units locally, reducing shipping/customs friction for global Lightning operators.
