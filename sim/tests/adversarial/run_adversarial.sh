#!/usr/bin/env bash
set -euo pipefail

# Test Suite 3 — Adversarial Host-Compromise Red-Team Suite (10 Attack Vectors)
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../../.." && pwd)"
HARNESS_DIR="${REPO_ROOT}/sim/harness"
REPORT_OUT="${1:-${REPO_ROOT}/sim/reports/adversarial_report.json}"

cd "${HARNESS_DIR}"
cargo run --release --bin sim-adversarial -- --report-out "${REPORT_OUT}"
