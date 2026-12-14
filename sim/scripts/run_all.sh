#!/usr/bin/env bash
set -euo pipefail

# Master one-command local verification runner for BTC VLS Hardware Box (WSL2 Ubuntu)
# Runs ALL suites end-to-end with ZERO fake mocks and updates sim/reports/latest_benchmark.json:
#   1. Upstream VLS patches #575 & #597 apply + regression tests
#   2. Bridge workspace unit tests & release Linux build (vls-hw-proxy, vls-hw-ctl, vls-hw-emu)
#   3. Test Suite 1: Bare-Metal Cortex-M7 QEMU (mps2-an500, thumbv7em-none-eabihf)
#   4. Test Suite 2A: Real bitcoind -regtest + 2-node CLN v25.02.2 E2E (channel open, live payments,
#      mutual close, unilateral force-close + sweep, Noise XK TCP & COBS-CRC32 Serial PTY)
#   5. Test Suite 2B: Real 1,000-HTLC routing stress benchmark + 100-block deep chain reorg + #597 144 KiB frame
#   6. Test Suite 3: Adversarial Host-Compromise Red-Team Suite (all 10 attack vectors)
#   7. Deterministic reproducible firmware build verification (bit-for-bit SHA-256 check)

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
BRIDGE_TARGET="${CARGO_TARGET_DIR_BRIDGE:-${HOME}/.cache/vls-bridge-target}"
HARNESS_TARGET="${CARGO_TARGET_DIR_HARNESS:-${HOME}/.cache/vls-harness-target}"
UPSTREAM_VLS_DIR="${UPSTREAM_VLS_DIR:-${HOME}/.cache/vls-upstream-verify}"

echo "=== [1/8] Verifying upstream VLS patches (#575 & #597/#596) ==="
"${REPO_ROOT}/upstream-patches/verify_patches.sh" "${UPSTREAM_VLS_DIR}"

echo "=== [2/8] Building bridge release binaries ==="
(cd "${REPO_ROOT}/bridge" && CARGO_TARGET_DIR="${BRIDGE_TARGET}" cargo build --release --workspace)
(cd "${REPO_ROOT}/bridge" && CARGO_TARGET_DIR="${BRIDGE_TARGET}" cargo test --workspace)

echo "=== [3/8] Test Suite 1: Bare-Metal Cortex-M7 QEMU Execution (Selftest + Live UART0 Noise XK) ==="
"${REPO_ROOT}/sim/scripts/run_qemu_suite.sh" "${REPO_ROOT}/sim/reports/qemu_cortex_m7.json" "${BRIDGE_TARGET}/release"

echo "=== [4/8] Test Suite 2A: Real bitcoind -regtest + 2-Node CLN v25.02.2 E2E ==="
python3 "${REPO_ROOT}/sim/tests/regtest_cln_e2e.py" \
    --bridge-bin-dir "${BRIDGE_TARGET}/release" \
    --report-out "${REPO_ROOT}/sim/reports/regtest_cln_e2e.json"

echo "=== [5/8] Test Suite 2B: 1,000-HTLC Routing Stress + 100-Block Reorg Benchmark ==="
(cd "${REPO_ROOT}/sim/harness" && CARGO_TARGET_DIR="${HARNESS_TARGET}" cargo run --release --bin sim-htlc-bench -- \
    --htlc-count 1000 \
    --reorg-depth 100 \
    --report-out "${REPO_ROOT}/sim/reports/htlc_reorg_bench.json")

echo "=== [6/8] Test Suite 3: Adversarial Host-Compromise Red-Team Suite (10 Vectors) ==="
(cd "${REPO_ROOT}/sim/harness" && CARGO_TARGET_DIR="${HARNESS_TARGET}" cargo run --release --bin sim-adversarial -- \
    --report-out "${REPO_ROOT}/sim/reports/adversarial_report.json")

echo "=== [7/8] Deterministic Reproducible Firmware Build Check ==="
VLS_HW_CTL_BIN="${BRIDGE_TARGET}/release/vls-hw-ctl" \
    "${REPO_ROOT}/sim/reproducible/verify-reproducible.sh" vls-hw-stm32h7 local

echo "=== [8/8] Aggregating canonical sim/reports/latest_benchmark.json ==="
python3 "${REPO_ROOT}/sim/scripts/aggregate_benchmark.py"
echo "=== ALL SUITES COMPLETE ==="
