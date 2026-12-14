# BTC VLS Hardware Box — Local PC/WSL2 Simulation & Adversarial Verification Harness

100% reproducible, zero-mock local verification before ordering hardware PCBs. Every test runs real upstream `vls-core` (`v0.15.0-rc.1`, commit `fcdb7805bbdf5b4900ccee25ecb61dacafd2e5d4`), real `bitcoind -regtest`, real Core Lightning (`lightningd v25.02.2`), real `txoo` UTXO proofs, and real bare-metal ARM Cortex-M7 ELF execution in QEMU (`mps2-an500`).

> **Forbidden VLS workarounds strictly disabled and asserted**: ZERO `secp-lowmemory`, ZERO `tracker_size_workaround` (`MAX_REORG_SIZE == 100`), ZERO `timeless_workaround`, ZERO `VLS_PERMISSIVE` / `VLS_AUTOAPPROVE`.

---

## Directory Layout

| Path | Description |
| --- | --- |
| `sim/Dockerfile.qemu` | Ubuntu 22.04 container providing `qemu-system-arm` (`mps2-an500` Cortex-M7) and `arm-none-eabi-*` binutils |
| `sim/renode/stm32h743_vls_box.repl` | Renode board platform model matching the locked STM32H743VIT6 LQFP-100 pinout (SPI1 FRAM, QSPI NOR, I2C1 ATECC608B @ `0x60`, buttons, SP3T mode switch, LED/buzzer, USART3) |
| `sim/renode/stm32h743_vls_box.resc` | Renode execution script booting `vls-hw-stm32h7` and exposing USART3 over TCP `4321` |
| `sim/harness/` | Rust benchmark & red-team binaries (`sim-htlc-bench` and `sim-adversarial`) |
| `sim/tests/regtest_cln_e2e.py` | Full end-to-end Bitcoin Core regtest + 2-node CLN `v25.02.2` + `vls-hw-proxy` + `vls-hw-emu` + `vls-hw-ctl` harness |
| `sim/tests/adversarial/run_adversarial.sh` | Runs all 10 host-compromise adversarial red-team vectors |
| `sim/scripts/run_qemu_suite.sh` | Runs bare-metal ARM Cortex-M7 QEMU selftest (10/50/100 channels) + live UART0 Noise XK daemon handshake |
| `sim/reproducible/` | Locked `rust:1.88.0-bookworm` `Dockerfile` + `verify-reproducible.sh` double-clean-build SHA-256 verifier |
| `sim/scripts/aggregate_benchmark.py` | Aggregates all measured JSON reports into `sim/reports/latest_benchmark.json` |
| `sim/scripts/run_all.sh` | One-command end-to-end runner for all test suites in WSL2 Ubuntu |
| `sim/reports/latest_benchmark.json` | Canonical aggregated benchmark and test result report |

---

## Quick Start (WSL2 Ubuntu / Linux)

### 1. Run Everything End-to-End
```bash
./sim/scripts/run_all.sh
```

### 2. Run Individual Test Suites

#### Test Suite 1 — Bare-Metal ARM Cortex-M7 QEMU Execution
Builds `firmware/vls-hw-qemu` (`thumbv7em-none-eabihf`), measures real Flash/RAM section sizes (`arm-none-eabi-size`), executes inside `qemu-system-arm -cpu cortex-m7 -machine mps2-an500` (10/50/100 channels, ECDSA signing latency, anti-rollback, power-loss tearing, Noise XK loopback), and verifies a live `vls-hw-proxy --tcp-cobs` Noise XK + COBS-CRC32 Ping/Pong handshake against the Cortex-M7 UART0 daemon:
```bash
docker build -t btc-vls-qemu:latest -f sim/Dockerfile.qemu sim/
./sim/scripts/run_qemu_suite.sh sim/reports/qemu_cortex_m7.json ~/.cache/vls-bridge-target/release
```

#### Test Suite 2A — Real `bitcoind -regtest` + 2-Node Core Lightning (`v25.02.2`) E2E
Boots real `bitcoind -regtest`, `vls-hw-emu` (TCP + COBS-CRC32 PTY), `vls-hw-ctl`, CLN Node A (`--subdaemon=hsmd:vls-hw-proxy`), and CLN Node B:
- Verifies `#575` `--version` handshake, Noise XK TCP & COBS-CRC32 PTY Serial, `vls-hw-ctl health/policy/recovery-dry-run`
- Syncs funding blocks via real `vls-frontend` TXOO `AddBlock`
- Opens Channel 1, settles 10 live HW-signed BOLT11 payments (`B -> A`) + verifies `preapproveinvoice` RPC under strict `enforce_balance=true`, executes Mutual Close + live physical-Confirm-button-approved on-chain `withdraw` sweep (2 confirmations)
- Opens Channel 2, stops Node B, executes Unilateral Force-Close (3 confirmations) + verified Schnorr `SignedHeartbeat`
- Executes live file-backed FRAM/NOR rollback attack against `vls-hw-emu` and verifies `BootHalted` / `HaltedRollback`
```bash
python3 sim/tests/regtest_cln_e2e.py \
    --bridge-bin-dir ~/.cache/vls-bridge-target/release \
    --report-out sim/reports/regtest_cln_e2e.json
```

#### Test Suite 2B — 1,000-HTLC Routing Stress + 100-Block Deep Chain Reorg + `#597` 144 KiB Frame
```bash
cd sim/harness
cargo run --release --bin sim-htlc-bench -- \
    --htlc-count 1000 \
    --reorg-depth 100 \
    --report-out ../reports/htlc_reorg_bench.json
```

#### Test Suite 3 — Adversarial Host-Compromise Red-Team Suite (All 10 Attack Vectors)
```bash
./sim/tests/adversarial/run_adversarial.sh sim/reports/adversarial_report.json
```
Covers:
1. Malicious sweep/mutual-close to non-allowlisted attacker address (physical Reject, Timeout, Setup mode)
2. Unbalanced HTLC routing (`policy-commitment-htlc-routing-balance`)
3. Inverted CLTV expiry (`policy-commitment-htlc-cltv-range`)
4. Excessive fee-burn commitment (`policy-commitment-fee-range`)
5. Velocity spend limit violation (`policy-velocity-transferred` + physical approval escalation)
6. Channel DBID reuse (`policy-channel-original-channel-id-reuse`)
7. Revoked commitment re-signing attempt (`policy-commitment-holder-not-revoked` & `previous-revoked`)
8. FRAM/Flash state rollback attack (t=10 vs SE monotonic counter t=20 -> `HaltReason::RollbackDetected`)
9. Power-loss byte-tearing fuzz across 128 mid-commit byte offsets -> 100% atomic recovery
10. Heartbeat / stale TXOO block sybil & hashrate-drop alarm + forged Schnorr heartbeat rejection

#### Deterministic Reproducible Firmware Build
Verifies bit-for-bit identical `.elf` and `.bin` SHA-256 across two independent clean builds:
```bash
./sim/reproducible/verify-reproducible.sh vls-hw-stm32h7 docker
# Or using local toolchain:
./sim/reproducible/verify-reproducible.sh vls-hw-stm32h7 local
```

#### Renode STM32H743 Simulation
```bash
renode --console sim/renode/stm32h743_vls_box.resc
# Connect bridge/vls-hw-proxy to Renode USART3 TCP serial bridge on 127.0.0.1:4321:
vls-hw-proxy --tcp-cobs 127.0.0.1:4321 --pairing pairing.json --test-ping
```
