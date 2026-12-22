# Delving Bitcoin Technical Discussion Post (Ready to Copy-Paste)

- **Target Category:** `Lightning` (or `Hardware` / `Security`) on [https://delvingbitcoin.org/](https://delvingbitcoin.org/)
- **Suggested Title:**
  `BTC VLS Hardware Box: Real no_std STM32H743 Measurements, Anti-Rollback, and Upstream VLS Lessons for 24/7 CLN Nodes`

---

## Copy-Paste Post Body

Hi everyone,

Over the past few weeks I built and locally verified **BTC VLS Hardware Box (Rev 1.0)** — a 100% FOSS (`Apache-2.0/MIT` firmware + `CERN-OHL-S v2` 4-layer KiCad 8 PCB & OpenSCAD enclosure) standalone STM32H743 Validating Lightning Signer (VLS) appliance scoped specifically for **24/7 Core Lightning (CLN)** routing nodes (plus experimental LDK; no LND claims until upstream hooks exist).

- **Repo & 3/3 Green CI:** https://github.com/kannon007/btc-vls-hw-box
- **90-Second HD Walkthrough:** https://youtu.be/WKqxvgXiPM4 (also attached as MP4 in release `v0.1.0-demo`)
- **Upstream VLS Contributions:** [`!958`](https://gitlab.com/lightning-signer/validating-lightning-signer/-/merge_requests/958) (`#575` `clap` v4 fix in `remote_hsmd_serial` — **merged into upstream `main`**, commit `80869ed4`) and [`#597`](https://gitlab.com/lightning-signer/validating-lightning-signer/-/work_items/597) (collaborated with maintainers to finalize the `256 KiB` bounded reply + monotonic `watch_version: u64` paginated watch-set architecture)

### Why Share This Here?
Most embedded VLS experiments (`vls-signer-stm32` on STM32F413) have historically had to turn on security-weakening or slow workarounds (`secp-lowmemory` at ~1.5 s/sign, `tracker_size_workaround`, `timeless_workaround`, and FAT32 microSD storage without monotonic anti-rollback). I wanted to empirically test whether real upstream `vls-core v0.15.0-rc.1` + `txoo 0.10.0` (`no_std + alloc`, `#![forbid(unsafe_code)]`) fits inside a **radio-free STM32H743VIT6** (480 MHz Cortex-M7, 2 MiB ECC Flash, 1 MiB SRAM) with **zero forbidden workarounds** before spending money on silicon.

### Concrete Measured Results (100% Reproducible in Public CI)

1. **STM32H743 Release ELF Footprint (full `1,088 KiB` secp256k1 tables, ZERO `secp-lowmemory`):**
   - **Flash:** `2,045,480 B` (`1,997.5 KiB` / `2,048 KiB`, `50.5 KiB` free + 8 MiB QSPI NOR OTA staging)
   - **Static RAM:** `770,996 B` (`752.9 KiB` / `1,024 KiB`, `696 KiB` dual-pool heap + `24 B` BKPSRAM)
   - Bit-for-bit reproducible binary verified via `sim/reproducible/verify-reproducible.sh`.
2. **Bare-Metal Cortex-M7 QEMU (`mps2-an500`, emulated 25 MHz):**
   - Real upstream `vls-core` with `MAX_REORG_SIZE = 100` (`tracker_size_workaround` & `timeless_workaround` disabled).
   - **ECDSA heartbeat:** `2.80 ms` avg; **Commitment TX sign:** `17.53 ms` avg.
   - **100 channels:** `381.2 KiB` live / `618.4 KiB` peak heap (`< 696 KiB` STM32H7 heap), `73,256 B` hot FRAM (`< 128 KiB` `FM25V10`) + `495 B/ch` ChaCha20-Poly1305 SIV-nonce encrypted cold spill in `W25Q64JV` QSPI NOR.
   - **Strict 1-version anti-rollback (`stored_gen=113 < se_counter=114`):** hard-halted on boot; **5/5** mid-commit byte-tearing cuts recovered cleanly.
3. **Live Regtest CLN `v25.02.2` + `bitcoind v28.1.0` & Red-Team:**
   - **8/8** live 2-node CLN E2E checks (10 HW-signed BOLT11 payments, mutual close + physical-confirm sweep, unilateral force-close, live FRAM rollback halt `212 < 227`).
   - **1,000-HTLC Noise XK stress:** `P50 = 0.890 ms`, `P99 = 15.671 ms`, `602.5 ops/s`, 100-block deep reorg (`100 -> 0 -> 101`).
   - **10/10** host-compromise adversarial vectors blocked (non-allowlisted sweep, unbalanced HTLC, inverted CLTV, fee burn, velocity limit, DBID reuse, revoked commit re-sign, FRAM rollback, 128/128 mid-commit tearing cuts + Superblock A/B bitflip, stale TXOO / Sybil alarm).
4. **Hardware & Honest TCB Disclosure (`CERN-OHL-S v2`):**
   - `85 × 65 mm` 4-layer KiCad 8 PCB (0 ERC/DRC/schematic-parity errors), `1500 Vrms` Ethernet + optional `2500 Vrms` USB-C isolation moat (`>= 2.60 mm` all 4 layers), 4-stage `6–36 V` protected power (`PPTC + SMBJ36A + PMOS + LM5164`), 2.0" ST7789 + 4 tactile buttons + physical 3-position `ENFORCING / RECOVERY / SETUP` slide switch (`(0,0) = FAULT_HALT`), and parametric OpenSCAD enclosure (`20/20` worst-case `1.72 mm` checks).
   - Verified JLCPCB BOM: **`$35.69`** (Standard ETH) / **`$42.54`** (Pro Dual-Isolated).
   - Full per-IC closed-silicon disclosure (`ATECC608B` monotonic counter endurance trade-off + Rev 2.0 `SPI3` reservation for `TROPIC01`), dead-board disaster recovery runbook (LSS state restore vs seed-only `RECOVERY` emergency sweep), and our honest PQAI / BIP-360 forward path (onboard 8 MiB QSPI XIP headroom for relocating the `1,088 KiB` `secp256k1` tables, versioned Noise XK transport for future hybrid PQ handshakes, and hardware anti-rollback directly applicable to future stateful PQ signatures) are documented in `docs/SECURITY_THREAT_MODEL.md`.

### Three Design Questions Where I'd Love Community Critique

1. **Paginated `ForwardWatches` / `ReverseWatches` in Upstream VLS (`#597`):** On 1 MiB SRAM MCUs, keeping single transport frames `<= 256 KiB` and paginating watches in `16–32 KiB` chunks is much safer than 1 MiB spikes. Would a lightweight `8-byte` monotonic `watch_version: u64` on the signer (returning a retryable `StaleVersion` if a watch mutates mid-pagination) be cleaner for embedded signers than holding a cloned watch-set snapshot in RAM?
2. **ATECC608B Monotonic Counter Endurance vs Rollback Granularity:** `ATECC608B` counters top out around `~2.09M` increments. For busy CLN routing nodes forwarding thousands of HTLCs/day, what checkpoint cadence (per-commit vs per-N-commits / per-settlement batched anchor paired with FRAM ping-pong + LSS) strikes the right practical balance before Rev 2.0 moves to `TROPIC01`?
3. **Physical Approval UX for 24/7 Nodes:** Beyond non-allowlisted sweeps, `SignAnchorspend` (`#488`), and `SETUP` policy edits, are there any other CLN operational flows where operators want mandatory physical button confirmation—or conversely, flows where physical prompts would harm channel safety?

I'm preparing an OpenSats Q1 2027 grant application (`$42k`, 6 months) to fund physical Rev 1.0/1.1 silicon bring-up, a 30-day Testnet4 CLN burn-in, focused security review, and zero-cost pilot units for volunteer CLN operators. Any harsh technical critique on the threat model, PCB isolation, or VLS integration is very welcome!

— `wyd` (`kannon007`)
