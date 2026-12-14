# OpenSats Reference Outreach Templates (2 Written References)

OpenSats requires **two written technical references** from respected contributors in the Bitcoin / Lightning / Open-Hardware ecosystem who can speak to the applicant's technical execution and the value of the proposed work.

**Golden Rule of High-Signal Reference Requests:** Never ask a busy maintainer for a reference cold with only an idea. First **land real engineering value** (submit clean upstream MRs for `#575` and `#597`, publish reproducible QEMU/Regtest benchmarks and KiCad ERC/DRC-clean hardware files), let them inspect the work directly, and make replying effortless.

---

## Template 1: VLS Core Maintainer / Contributor (e.g., `devrandom`, `ksedgwic`, or active VLS reviewers)

**Subject:** Upstream VLS patches (`#575`, `#597`) + Open-Hardware STM32H743 VLS Box — quick feedback / OpenSats reference?

Hi `[Name]`,

First, thank you for maintaining Validating Lightning Signer—having an independent validating policy layer in Rust is foundational for sovereign Lightning nodes.

Over the past few weeks we have been building **BTC VLS Hardware Box**, a 100% FOSS (Apache-2.0/MIT firmware + CERN-OHL-S v2 hardware) standalone hardware signer specifically designed for 24/7 Core Lightning routing nodes, built around STM32H743 (2 MiB Flash / 1 MiB SRAM, no `secp-lowmemory`, no `tracker_size_workaround`, no `timeless_workaround`), 128 KiB SPI FRAM atomic Ping-Pong persistence bound to an ATECC608B monotonic counter, 1500 Vrms isolated Ethernet (Noise XK), and physical screen/button gating for unapproved on-chain/anchor spends.

Before asking anyone for feedback, we built and verified the full stack locally and packaged two concrete upstream contributions:
1. **Upstream Patches Ready for MR:**
   - Fix for `#575` (`remote_hsmd_serial` exiting immediately under `clap` v4 `contains_id` vs `get_flag`).
   - Fix for `#597` (raising serial proxy reply framing above `128 KiB` to `1 MiB` with bounded decoding).
   - Repo link: `https://github.com/kannon007/btc-vls-hw-box/tree/main/upstream-patches`
2. **Verified Bare-Metal QEMU + Regtest Benchmarks (`sim/reports/latest_benchmark.json`):**
   - STM32H743 release binary size (`thumbv7em-none-eabihf`, full secp256k1 tables): **Flash `2,045,480 B` (`1,997.5 KiB` / `2,048 KiB` = `97.5%`, `50.5 KiB` free + 8 MiB QSPI NOR OTA staging)**; **Static RAM `770,996 B`** (`752.9 KiB` / `1,024 KiB` main SRAM, `696 KiB` dual-pool heap + `24 B` BKPSRAM), verified bit-for-bit reproducible (`verify-reproducible.sh`).
   - Bare-metal Cortex-M7 QEMU (`mps2-an500`, 25 MHz emulated): ECDSA heartbeat **`2.80 ms` avg**, Commitment TX sign **`17.53 ms` avg** (`17,534 µs`), live `vls-hw-proxy --tcp-cobs` Ping **`139.0 ms`**, **100 channels** `heap_cur = 381.2 KiB` / `heap_peak = 618.4 KiB` (`< 696 KiB` STM32H7 heap), `fram_used = 73,256 B` (`< 128 KiB`), strict 1-version rollback (`113 < 114`) **100% HALTED**, tearing **5/5 PASS**.
   - Live `bitcoind v28.1.0 -regtest` + CLN `v25.02.2` E2E (**8/8 PASS**, 10 live HW-signed BOLT11 payments, `P50 = 2,170.43 ms`, `672` HW RPCs, mutual + force-close, live FRAM rollback halt), **1,000-HTLC Noise XK stress (WSL2 Linux: `P50 = 0.890 ms`, `P99 = 15.671 ms`, `602.5 ops/s`, RSS `18,532 -> 19,400 KB`, 100-block deep reorg, `#597` `144 KiB` frame)**, and **10/10** adversarial host-compromise rejection suite (incl. 128/128 verified mid-commit tearing cuts + Superblock A/B bitflip fallback/halt).
3. **Complete 4-Layer KiCad 8 PCB & Enclosure (`hardware/`):**
   - `85.0 × 65.0 mm` 4-layer PCB, **0 `kicad-cli 8.0.9` ERC/DRC/schematic-parity errors or warnings**, verified 4-layer `>= 2.60 mm` USB isolation moat, verified JLCPCB BOM (`$35.69` Standard ETH SKU / `$42.54` Pro Dual-Isolated SKU incl. 2.0" ST7789 + CR1220), and OpenSCAD enclosure passing **20/20** checks at worst-case `85.10 × 65.10 × 1.72 mm`.

We are applying to OpenSats' **Q1 2027 (Jan–Feb 2027)** General Fund window to fund physical Rev 1.0/1.1 silicon bring-up, a 30-day Testnet4 CLN burn-in, focused security audit, and a community pilot batch.

If you have 10 minutes to glance at our upstream patches (`#575`/`#597`) and repository, we would be grateful for any technical critique—and if you feel the engineering merits it, whether you would be comfortable serving as one of our two technical references for OpenSats. Completely understand if your plate is full right now; either way, we'd love to get the `#575`/`#597` MRs cleaned up to your exact standards.

Best regards,  
`[Your Name / Handle]`  
`https://github.com/kannon007/btc-vls-hw-box`

---

## Template 2: Core Lightning (CLN) Operator / Bitcoin Open-Hardware Contributor

**Subject:** Open-hardware VLS box for 24/7 CLN routing nodes (KiCad + QEMU/Regtest live) — feedback & OpenSats Q1 2027 reference

Hi `[Name]`,

I've followed your work on `[specific CLN / open-hardware contribution they actually authored — fill in accurately before sending]` and wanted to share a FOSS hardware project directly aimed at 24/7 Core Lightning routing node operators.

We designed **BTC VLS Hardware Box** (`Apache-2.0/MIT` + `CERN-OHL-S v2`) to let CLN operators move private keys and policy validation off internet-facing Linux servers without breaking high-frequency routing or falling back to blind remote signers:
- **Drop-in CLN `hsmd` (`vls-hw-proxy`):** Speaks mutually authenticated Noise XK over 1500 Vrms galvanically isolated Ethernet (with an optional 2500 Vrms isolated USB-C Pro SKU), fixing upstream `#575` and `#597`.
- **24/7 Routing + Physical Human Gate:** Balanced HTLCs auto-sign within `SimplePolicy`/`VelocityControl`/`TXOO` bounds, while unknown on-chain sweeps, anchor spends, and allowlist/policy updates require verifying exact details on a 2.0" ST7789 screen and pressing physical tactile buttons (locked behind a 3-position `ENFORCING`/`RECOVERY`/`SETUP` slide switch).
- **Manufacturable Open Hardware:** Complete 4-layer `85.0 × 65.0 mm` KiCad 8 PCB (wide-input `6–36 V` `PPTC+SMBJ36A+FDD5614P PMOS+LM5164` protected power, `CR1220` VBAT RTC, `FM25V10` FRAM + `ATECC608B` anti-rollback), **0 `kicad-cli` ERC/DRC/schematic-parity errors or warnings**, verified JLCPCB BOM (`$35.69` Standard ETH / `$42.54` Pro Dual-Isolated incl. ST7789 + CR1220), OpenSCAD enclosure passing **20/20** checks at worst-case `1.72 mm` / `+0.10 mm`, and bit-for-bit reproducible firmware verification (`verify-reproducible.sh` + locked `Dockerfile` in `sim/reproducible/`).
- **Local Proof Before Hardware Spend:** Tested end-to-end (`6/6` suites passing in `sim/reports/latest_benchmark.json`) on bare-metal Cortex-M7 QEMU (`17.53 ms` commit sign, `100` channels in `618.4 KiB` peak heap), live `bitcoind v28.1.0` + CLN `v25.02.2` Regtest (**8/8 PASS**), 1,000-HTLC Noise XK stress (WSL2 Linux: **`P50 = 0.890 ms` / `P99 = 15.671 ms`**, `602.5 ops/s`, RSS `18,532 -> 19,400 KB`, 100-block deep reorg), and **10/10** adversarial host-compromise vectors (including FRAM rollback hard-halt, 128/128 verified mid-commit tearing cuts, and Superblock A/B bitflip fallback/halt).

We're preparing a **$42,000** OpenSats application for the **Jan 2027** cycle covering physical Rev 1.0/1.1 prototype bring-up, 30-day Testnet4 burn-in, external review, and shipping pilot units to CLN operators.

Would you be open to reviewing the threat model (`docs/SECURITY_THREAT_MODEL.md`) and hardware package (`hardware/`), and—if it meets your bar—providing a brief reference for our OpenSats application? Happy to share a 2-minute screencast of the live CLN Regtest + rollback-halt test if that saves you time.

Best regards,  
`[Your Name / Handle]`  
`https://github.com/kannon007/btc-vls-hw-box`

---

## Pre-Send Operational Checklist
1. **Submit Upstream MRs First:** Open real GitLab MRs for `#575` and `#597` before emailing VLS maintainers so they can review concrete diffs.
2. **Fill Personal Fields Before Sending:** Replace `[Name]` and `[Your Name / Handle]` with the actual recipient name and your contact handle before sending.
3. **Follow Up Respectfully:** Send outreach at least **3 weeks prior** to the Q1 2027 submission deadline; send at most one polite reminder after 7–10 days.
