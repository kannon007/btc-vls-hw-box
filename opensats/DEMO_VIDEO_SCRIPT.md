# OpenSats Application Demo Video Script (3:00 Full / 2:00 Tight Cut)

**Format Guidelines:**
- **Length:** 3:00 maximum (with explicit `[2:00 CUT]` cues to trim cleanly to OpenSats' recommended concise 2-minute application video window without losing any core proof).
- **Style:** Screen-capture terminal driven by our one-command recording script **`sim/scripts/demo_record.sh`** + populated 3D PCB renders + OpenSCAD enclosure view. Zero marketing fluff, zero background music, crisp voiceover, real terminal output only.
- **One-Command OBS Terminal Capture (`sim/scripts/demo_record.sh`):**
  ```bash
  # Fast ~2-minute live capture (bare-metal Cortex-M7 QEMU + 10/10 adversarial red-team)
  DEMO_PAUSE=2 bash sim/scripts/demo_record.sh --fast

  # Full ~3-minute capture including live bitcoind -regtest + 2-node CLN v25.02.2 E2E
  DEMO_PAUSE=2 bash sim/scripts/demo_record.sh --with-cln
  ```
- **Live Public Proof Shown on Screen:** Repository `https://github.com/kannon007/btc-vls-hw-box` and **3/3 green GitHub Actions CI run** ([Run `#49209422427`](https://github.com/kannon007/btc-vls-hw-box/actions/runs/49209422427), commit `c89e3c3`).
- **No Personal Paths / Secrets:** Run all recorded commands inside a clean repo checkout (`/workspace/btc-vls-hw-box`) using Regtest-only ephemeral keys.

---

## Scene-by-Scene Shot List & Narration

### Scene 1 — The Problem & Scope Honesty (0:00 – 0:30) `[2:00 CUT: 0:00 – 0:20]`
- **Visual:** Split screen showing:
  - Left: A hot Core Lightning (`lightningd`) server holding private keys on an internet-facing Linux host.
  - Right: Quick table from `docs/PHASE0_FALSIFICATION_REPORT.md` comparing `vls-signer-stm32` (1,539 ms latency, FAT32 SD card, `#488` crash) vs. air-gapped L1 signers (cannot route 24/7).
- **Voiceover:**
  > "Core Lightning routing nodes still face a brutal trade-off: keep hot private keys on an internet-facing Linux server, or accept blind signing. Validating Lightning Signer solves key isolation in Rust, but operators still lack a turnkey, open-hardware appliance built for 24/7 routing. Upstream `vls-signer-stm32` is an unenclosed Cortex-M4 dev board prototype with 1.5-second signing latency and rollback-vulnerable FAT32 SD storage. We built **BTC VLS Hardware Box**—100% open-source hardware and embedded Rust firmware targeting Core Lightning routing nodes and experimental LDK, with honest scope: no LND claims until upstream hooks exist."

### Scene 2 — Hardware & Worst-Case Enclosure Walkthrough (0:30 – 1:05) `[2:00 CUT: 0:20 – 0:45]`
- **Visual:**
  - Show populated 3D renders ([`pcb_3d_top.png`](../hardware/renders/pcb_3d_top.png), [`pcb_3d_bottom.png`](../hardware/renders/pcb_3d_bottom.png)) and matte-emerald 2D renders (`hardware/renders/pcb_top.png`) of the 4-layer `85 × 65 mm` PCB (`vls_hw_box.kicad_pcb`, 2,499 trace segments, 483 vias, 17 filled zones incl. 8 `F.Cu` power pours, 159/159 VRML 3D models), zooming briefly on:
    1. `STM32H743VIT6` (480 MHz, 2 MiB Flash, 1 MiB SRAM), `FM25V10` 128 KiB SPI FRAM, `ATECC608B` Secure Element, `W25Q64JV` QSPI NOR.
    2. Isolation boundaries: 1500 Vrms `LAN8720AI` + `HR911105A` Ethernet (3-layer inner/bottom magnetics copper-pour keepout + `C34` `1 nF/2 kV` `2.60 mm` gap) and optional 2500 Vrms `ADuM3160` + `B0505S` USB-C (full 4-layer `>= 2.60 mm` isolation moat).
    3. 4-stage `6–36 V` DC industrial power protection (`PPTC + SMBJ36A + FDD5614P PMOS + LM5164`) and `CR1220` VBAT RTC.
  - Flash terminal output of `kicad-cli 8.0.9 sch erc` (0 errors, 0 warnings) and `kicad-cli 8.0.9 pcb drc --schematic-parity` (0 errors, 0 warnings, 0 unconnected, 0 parity issues), plus the 1-click per-SKU JLCPCB manufacturing packs (`hardware/manufacturing/jlcpcb_standard_eth/` `$31.54` PCBA & `jlcpcb_pro_dual_iso/` `$38.39` PCBA).
  - Switch to OpenSCAD enclosure (`hardware/enclosure/vls_box_enclosure.scad`, `90.6 × 70.6 × 25.4 mm`) and show `verify_tolerances.py` passing **20/20** at worst-case `85.10 × 65.10 × 1.72 mm` (`0.0000 mm` max cutout delta, `0.20 mm` anti-rattle plunger play).
- **Voiceover:**
  > "Before asking for a single satoshi in hardware fabrication funding, we designed a complete 4-layer KiCad 8 board under CERN-OHL-S v2 with zero ERC and zero DRC errors. It pairs an STM32H743 with 128 kilobytes of SPI FRAM for atomic Ping-Pong state commits and an ATECC608B hardware monotonic counter to block state rollback—plus 1500-volt isolated Ethernet, optional 2500-volt isolated USB-C, a 2-inch ST7789 screen, four mechanical buttons, and a physical Enforcing/Recovery/Setup mode lock switch. Our parametric OpenSCAD enclosure is verified programmatically against worst-case 1.72-millimeter PCB thickness and plus-0.10-millimeter outline tolerances."

### Scene 3 — Bare-Metal Cortex-M7 QEMU & Live Regtest CLN Routing (1:05 – 1:50) `[2:00 CUT: 0:45 – 1:15]`
- **Visual:**
  - Terminal driven by `sim/scripts/demo_record.sh` (`--fast` or `--with-cln`): executes bare-metal `vls-hw-qemu` (`thumbv7em-none-eabihf`) inside `qemu-system-arm -cpu cortex-m7 -machine mps2-an500`, highlighting measured signing latency and 10 / 50 / 100-channel heap high-water marks (zero `secp-lowmemory`, zero `tracker_size_workaround`, zero `timeless_workaround`), followed by live `bitcoind -regtest` + Core Lightning (`vls-hw-proxy` drop-in `hsmd`) routing and verified P50/P99 metrics from `sim/reports/latest_benchmark.json`.
- **Voiceover:**
  > "Everything is verified locally before ordering PCBs. Here is our real `no_std` firmware running upstream `vls-core` and `txoo`—with full secp256k1 tables and full 100-block reorg tracking enabled—executing bare-metal on Cortex-M7 QEMU across 100 channels (`381 KiB` live / `618 KiB` peak heap) without running out of RAM, signing counterparty commitments in `17.5 milliseconds` even on a 25-megahertz emulated core. Next, Core Lightning `v25.02.2` connects through our drop-in `vls-hw-proxy` over mutually authenticated Noise XK, settling live Regtest BOLT11 payments and validating 1,000 HTLC updates with `0.89 ms` P50 and `15.67 ms` P99 latency (`602.5 ops/sec`, stable Linux RSS `18.5 -> 19.4 MB`)."

### Scene 4 — Live Adversarial Host-Compromise Red-Team Demo (1:50 – 2:35) `[2:00 CUT: 1:15 – 1:45]`
- **Visual:**
  - Run `sim_adversarial` (`sim/harness/src/bin/sim_adversarial.rs`) live on screen (`10/10` vectors passing), highlighting three dramatic live rejections:
    1. **Malicious Sweep Attack:** Compromised host requests mutual close to an attacker's non-allowlisted address -> Virtual ST7789 screen shows address & amount -> Physical `REJECT` button pressed (or timeout) -> cleanly rejected without crashing (solving upstream `#488`).
    2. **Policy Violation:** Compromised host sends unbalanced HTLC / excessive fee burn / velocity limit breach -> Immediately rejected by `vls-core` policy engine.
    3. **FRAM Rollback Attack:** Attacker restores generation `t=10` FRAM snapshot after advancing to `t=20` -> `ATECC608B` monotonic counter mismatch detected -> **HARD HALT: ALL SIGNING REFUSED**.
- **Voiceover:**
  > "Now assume the Linux routing host is completely compromised with root access. When the attacker attempts to sweep funds to an unknown address, our `HardwareApprover` intercepts it cleanly without panicking, displays the destination on-device, and rejects on button deny or timeout. Unbalanced HTLCs, inverted CLTVs, fee burns, and velocity breaches are rejected automatically. Finally, if an attacker physically clones and rolls back the FRAM image by even a single state version, our Secure Element monotonic counter immediately detects the mismatch and hard-halts all signing."

### Scene 5 — Upstream Patches, Deterministic Builds & Grant Ask (2:35 – 3:00) `[2:00 CUT: 1:45 – 2:00]`
- **Visual:**
  - Show `upstream-patches/` (`#575` `clap` v4 serial proxy fix & `#597` 1 MiB reply framing fix), `sim/reproducible/verify-reproducible.sh` printing identical SHA-256 digests (`ac4be2c0...`), and the live **3/3 green GitHub Actions CI run** (`https://github.com/kannon007/btc-vls-hw-box/actions/runs/49209422427`, commit `c89e3c3`).
  - Final slide: OpenSats Q1 2027 Grant Ask (`$42,000 USD` across 3 milestones: Rev 1.0 silicon bring-up -> 30-day burn-in & audit -> Community pilot release; 100% Apache-2.0/MIT + CERN-OHL-S v2).
- **Voiceover:**
  > "We've also packaged upstream VLS patches for issues 575 and 597, plus a reproducible build harness (`verify-reproducible.sh` verified bit-for-bit in double-clean local mode, paired with a locked Dockerfile) proving identical firmware SHA-256 hashes. Our Q1 2027 OpenSats grant request funds physical Rev 1.0 silicon bring-up, a 30-day Testnet4 routing burn-in, focused security review, and a community pilot batch—100% FOSS under Apache-2.0, MIT, and CERN-OHL-S v2. Thank you."

---

## Pre-Recording Verification Checklist
- [x] Verified latency numbers synced verbatim from `sim/reports/latest_benchmark.json` (`0.890 ms` P50 / `15.671 ms` P99, `17.53 ms` QEMU commit sign, `10/10` adversarial) and live 3/3 green CI run `#49209422427` (`c89e3c3`).
- [ ] Run dry-test `DEMO_PAUSE=0 bash sim/scripts/demo_record.sh --fast` (and `--with-cln` if capturing full 3:00 cut) before starting OBS capture.
- [ ] Confirm terminal prompt shows no personal host paths, usernames, or API keys.
- [ ] Export at 1080p / 60 fps (`H.264`, AAC 48 kHz mono voiceover) and verify runtime is `<= 3:00` (or `<= 2:00` for OpenSats strict 2-minute form slot).
