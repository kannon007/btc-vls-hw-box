# OpenSats Reference Outreach Templates (2 Written References)

OpenSats requires **two written technical references** from respected contributors in the Bitcoin / Lightning / Open-Hardware ecosystem who can speak to the applicant's technical execution and the value of the proposed work.

- **Public Repository:** [https://github.com/kannon007/btc-vls-hw-box](https://github.com/kannon007/btc-vls-hw-box)
- **Live 3/3 Green GitHub Actions CI Run (commit `c89e3c3`):** [https://github.com/kannon007/btc-vls-hw-box/actions/runs/49209422427](https://github.com/kannon007/btc-vls-hw-box/actions/runs/49209422427)
- **Upstream VLS MRs Live (`2026-12-14`):** Both fixes have been submitted upstream to `gitlab.com/lightning-signer/validating-lightning-signer:main`:
  - `#575` (`remote_hsmd_serial` `clap` v4 immediate exit): [`!958`](https://gitlab.com/lightning-signer/validating-lightning-signer/-/merge_requests/958)
  - `#597` / `#596` (`vls-proxy` 1 MiB bounded signer replies): [`!959`](https://gitlab.com/lightning-signer/validating-lightning-signer/-/merge_requests/959)

**Golden Rule of High-Signal Reference Requests:** Never ask a busy maintainer for a reference cold with only an idea. First follow `upstream-patches/MR_SUBMISSION_GUIDE.md` to submit clean upstream GitLab MRs for `#575` and `#597`, wait for them to see the concrete diffs and our live 3/3 green CI repo, and keep the outreach short and zero-pressure.

---

## Template A: VLS Core Maintainer / Contributor (e.g., `devrandom`, `ksedgwic`, or active VLS reviewers)

**Subject:** Upstream VLS MRs (`#575`, `#597`) + Open-Hardware STM32H743 VLS Box (live CI) — quick feedback / OpenSats reference?

Hi `<RECIPIENT_NAME>`,

First, thank you for maintaining Validating Lightning Signer—having an independent validating policy layer in Rust is foundational for sovereign Lightning routing nodes.

We just submitted two targeted upstream Merge Requests addressing open issues confirmed still unresolved as of Dec 2026:
- **MR for `#575`** (`remote_hsmd_serial` immediate exit under `clap` v4 `contains_id` vs `get_flag`): `https://gitlab.com/lightning-signer/validating-lightning-signer/-/merge_requests/958`
- **MR for `#597` / `#596`** (raising serial proxy reply limit from `128 KiB` to `1 MiB` with bounded decoding): `https://gitlab.com/lightning-signer/validating-lightning-signer/-/merge_requests/959`
- Patch set & regression tests also mirrored in our repo: `https://github.com/kannon007/btc-vls-hw-box/tree/main/upstream-patches`

These came out of building **BTC VLS Hardware Box** (`https://github.com/kannon007/btc-vls-hw-box`), a 100% FOSS (`Apache-2.0/MIT` firmware + `CERN-OHL-S v2` hardware) standalone hardware signer purpose-built for **24/7 Core Lightning (CLN)** routing nodes (plus experimental LDK; explicitly no LND claims until upstream hooks exist). It runs real upstream `vls-core v0.15.0-rc.1` (`fcdb7805...`) + `txoo 0.10.0` (`no_std + alloc`, `#![forbid(unsafe_code)]`) with **zero** security-weakening workarounds (`secp-lowmemory`, `tracker_size_workaround`, and `timeless_workaround` strictly disabled).

Everything is verified publicly with **3/3 passing GitHub Actions CI jobs** on commit `c89e3c3` (`https://github.com/kannon007/btc-vls-hw-box/actions/runs/49209422427`) before asking for any hardware fabrication funding:
1. **STM32H743 Production Firmware & Bare-Metal Cortex-M7 QEMU (`sim/reports/latest_benchmark.json`):**
   - `vls-hw-stm32h7` (`thumbv7em-none-eabihf`, full secp256k1 tables): **Flash `2,045,480 B` (`1,997.5 KiB` / `2,048 KiB`, `50.5 KiB` free + 8 MiB QSPI NOR OTA staging)**; **Static RAM `770,996 B`** (`752.9 KiB` / `1,024 KiB` main SRAM, `696 KiB` dual-pool heap + `24 B` BKPSRAM), verified bit-for-bit reproducible (`verify-reproducible.sh` `ac4be2c0...`).
   - Bare-metal Cortex-M7 QEMU (`mps2-an500`, 25 MHz emulated): ECDSA heartbeat **`2.80 ms` avg**, Commitment TX sign **`17.53 ms` avg** (`17,534 µs`), live `vls-hw-proxy --tcp-cobs` Ping **`139.0 ms`**, **100 channels** `heap_cur = 381.2 KiB` / `heap_peak = 618.4 KiB` (`< 696 KiB` STM32H7 heap), `fram_used = 73,256 B` (`< 128 KiB`), strict 1-version rollback (`113 < 114`) **100% HALTED**, tearing **5/5 PASS**.
2. **Live Regtest CLN `v25.02.2` E2E, 1,000-HTLC Stress & 10/10 Adversarial Red-Team:**
   - Live `bitcoind v28.1.0 -regtest` + 2-node CLN `v25.02.2` E2E: **8/8 PASS** (10 live HW-signed BOLT11 payments, `P50 = 2,170.43 ms`, `672` HW RPCs, mutual close + physical-Confirm on-chain sweep, unilateral force-close, live FRAM rollback `212 < 227` HALTED).
   - 1,000-HTLC Noise XK stress (WSL2 Linux): **`P50 = 0.890 ms`**, **`P99 = 15.671 ms`**, `602.5 ops/s`, stable RSS `18,532 -> 19,400 KB`, 100-block deep reorg (`100 -> 0 -> 101`), `#597` `144,006 B` frame.
   - 10-vector adversarial host-compromise red-team suite: **10/10 PASS** (non-allowlisted sweep Reject/Timeout, unbalanced HTLC, CLTV, fee burn, velocity, DBID reuse, revoked commit, FRAM rollback hard-halt, `128/128` mid-commit byte-tear write errors + Superblock A/B bitflip fallback/halt, stale TXOO/Sybil alarm).
3. **Production-Grade 4-Layer KiCad 8 PCB, 1-Click JLCPCB Packs & Enclosure (`hardware/`):**
   - `85.0 × 65.0 mm` 4-layer PCB (2,499 segs, 483 vias, 17 zones incl. 8 `F.Cu` power pours, 159/159 VRML 3D models), **0 `kicad-cli 8.0.9` ERC/DRC/schematic-parity errors or warnings**, verified `>= 2.60 mm` 4-layer 2500 Vrms USB isolation moat, ready-to-order per-SKU JLCPCB packs (`jlcpcb_standard_eth/` `$31.54` PCBA / `$35.69` total; `jlcpcb_pro_dual_iso/` `$38.39` PCBA / `$42.54` total), and OpenSCAD enclosure passing **20/20** checks at worst-case `85.10 × 65.10 × 1.72 mm`.

We are submitting a **$42,000 USD** application to OpenSats' **Q1 2027 (Jan 1 – Feb 28, 2027)** General Fund window to fund physical Rev 1.0/1.1 silicon bring-up, a 30-day Testnet4 CLN burn-in, focused external security review, and a community pilot batch.

If you have 10 minutes to glance at the `#575`/`#597` MRs and our repo (`https://github.com/kannon007/btc-vls-hw-box`), we would genuinely appreciate any technical critique—and if you feel the engineering merits it, whether you would be comfortable serving as one of our two technical references for OpenSats. Completely understand if your plate is full; either way, we're happy to iterate on the `#575`/`#597` MRs until they match your exact preferences.

Best regards,  
`wyd` (`kannon007`)  
`https://github.com/kannon007/btc-vls-hw-box`

---

## Template B: Core Lightning (CLN) Operator / Bitcoin Open-Hardware Peer

**Subject:** Open-hardware VLS box for 24/7 CLN routing nodes (live CI + KiCad + QEMU/Regtest) — feedback & OpenSats Q1 2027 reference

Hi `<RECIPIENT_NAME>`,

I've followed your work on `<SPECIFIC_CONTRIBUTION>` and wanted to share a 100% FOSS hardware project we built specifically for 24/7 Core Lightning routing node operators: **BTC VLS Hardware Box** (`https://github.com/kannon007/btc-vls-hw-box`, `Apache-2.0/MIT` software + `CERN-OHL-S v2` hardware).

Our goal is to let sovereign CLN operators move private keys and policy validation off internet-facing Linux servers without sacrificing sub-50 ms routing responsiveness or falling back to blind remote signers (explicitly scoped to CLN + experimental LDK; no LND claims until upstream hooks exist):
- **Drop-in CLN `hsmd` (`vls-hw-proxy`):** Speaks mutually authenticated `Noise_XK_25519_ChaChaPoly_BLAKE2s` over 1500 Vrms galvanically isolated Ethernet (plus an optional 2500 Vrms isolated USB-C Pro SKU), backed by upstream VLS MRs for open issues `#575` (`https://gitlab.com/lightning-signer/validating-lightning-signer/-/merge_requests/958`) and `#597` (`https://gitlab.com/lightning-signer/validating-lightning-signer/-/merge_requests/959`).
- **24/7 Routing + Physical Human Authority:** Balanced HTLCs auto-sign within `SimplePolicy`/`VelocityControl`/`TXOO` bounds, while unknown on-chain sweeps, anchor spends, and allowlist/policy updates require verifying exact details on a 2.0" ST7789 screen and pressing mechanical tactile buttons (hardware-locked behind a 3-position `ENFORCING`/`RECOVERY`/`SETUP` switch with `(0,0)=FAULT_HALT`).
- **Manufacturable Open Hardware (`hardware/`):** Production-polished 4-layer `85.0 × 65.0 mm` KiCad 8 PCB (wide-input `6–36 V` `PPTC+SMBJ36A+FDD5614P PMOS+LM5164` protected power, `CR1220` VBAT RTC, `FM25V10` FRAM + `ATECC608B` anti-rollback, 8 `F.Cu` power pours, 159/159 VRML 3D models), **0 `kicad-cli` ERC/DRC/schematic-parity errors or warnings**, 1-click per-SKU JLCPCB packs (`jlcpcb_standard_eth/` `$31.54` PCBA / `$35.69` total; `jlcpcb_pro_dual_iso/` `$38.39` PCBA / `$42.54` total), OpenSCAD enclosure passing **20/20** worst-case `1.72 mm` / `+0.10 mm` checks, and bit-for-bit reproducible STM32H7 firmware verification (`verify-reproducible.sh` + locked `rust:1.88.0-bookworm` `Dockerfile`).
- **Live Proof Before Hardware Spend (3/3 Green CI on commit `c89e3c3`):** Verified live at `https://github.com/kannon007/btc-vls-hw-box/actions/runs/49209422427` and in `sim/reports/latest_benchmark.json` — bare-metal Cortex-M7 QEMU (`17.53 ms` commit sign, `100` channels in `618.4 KiB` peak heap), live `bitcoind v28.1.0` + CLN `v25.02.2` Regtest (**8/8 PASS**), 1,000-HTLC Noise XK stress (`P50 = 0.890 ms` / `P99 = 15.671 ms`, `602.5 ops/s`, RSS `18,532 -> 19,400 KB`, 100-block deep reorg), and **10/10** adversarial host-compromise vectors (FRAM rollback hard-halt, `128/128` mid-commit tearing cuts, Superblock A/B bitflip fallback/halt).

We are preparing a **$42,000 USD** OpenSats General Fund application for the **Q1 2027 (Jan 1 – Feb 28, 2027)** window covering physical Rev 1.0/1.1 prototype bring-up, a 30-day Testnet4 CLN burn-in, focused external security review, and shipping zero-cost pilot units to volunteer CLN routing operators.

Would you be open to skimming our threat model (`docs/SECURITY_THREAT_MODEL.md`) and hardware renders (`hardware/renders/pcb_3d_top.png`), and—if it meets your bar—providing a brief written reference for our OpenSats application? Happy to share our 2-minute screencast of the live QEMU + adversarial rollback-halt + CLN Regtest demo if that saves you time.

Best regards,  
`wyd` (`kannon007`)  
`https://github.com/kannon007/btc-vls-hw-box`

---

## Pre-Send Operational Checklist
1. **Submit Upstream MRs First:** Follow `upstream-patches/MR_SUBMISSION_GUIDE.md` to open real GitLab MRs for `#575` and `#597` (both confirmed still `opened` with `0` MRs on `2026-12-14`) before emailing VLS maintainers, and paste the live MR URLs into `<GITLAB_MR_URL>`.
2. **Fill Identity Placeholders Only:** Replace `<RECIPIENT_NAME>`, `<SPECIFIC_CONTRIBUTION>` (Template B), `<YOUR_NAME>`, `<YOUR_CONTACT>`, and `<GITLAB_MR_URL>` — all repo links, CI run links, and measured metrics are already final and verified.
3. **Timing & Etiquette:** Send outreach at least **2–3 weeks before** submitting in the Jan–Feb 2027 window (e.g., mid-December 2026 or early January 2027); send at most one polite follow-up after 7–10 days.
