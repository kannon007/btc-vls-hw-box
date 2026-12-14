#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
UPSTREAM_REPO="${1:-/tmp/vls-upstream-verify}"
UPSTREAM_URL="https://gitlab.com/lightning-signer/validating-lightning-signer.git"
PINNED_REV="fcdb7805bbdf5b4900ccee25ecb61dacafd2e5d4"

if [ ! -d "${UPSTREAM_REPO}/.git" ]; then
    echo "[verify_patches] Cloning upstream VLS into ${UPSTREAM_REPO}..."
    git clone --depth 50 "${UPSTREAM_URL}" "${UPSTREAM_REPO}"
fi

cd "${UPSTREAM_REPO}"
git fetch --depth 50 origin "${PINNED_REV}" >/dev/null 2>&1 || true
git checkout -f "${PINNED_REV}"
git clean -fd

echo "[verify_patches] Checking patch 0001 (#575)..."
git apply --check "${SCRIPT_DIR}"/0001-*.patch

echo "[verify_patches] Checking patch 0002 (#597)..."
git apply --check "${SCRIPT_DIR}"/0002-*.patch

echo "[verify_patches] Applying both patches..."
git apply "${SCRIPT_DIR}"/0001-*.patch "${SCRIPT_DIR}"/0002-*.patch

echo "[verify_patches] Running targeted regression unit tests..."
cargo test -p vls-protocol large_reply_1mib_limit_test -- --nocapture
cargo test -p vls-proxy --bin remote_hsmd_serial test_clap_v4_flags -- --nocapture
cargo test -p vls-proxy --lib test_reverse_watches_over_128kib_within_1mib -- --nocapture

echo "[verify_patches] PASS: Both upstream VLS patches apply cleanly and pass all regression tests."
