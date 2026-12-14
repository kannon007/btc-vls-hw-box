#!/usr/bin/env bash
set -euo pipefail

# Test Suite 1 — Bare-Metal ARM Cortex-M7 QEMU Execution (mps2-an500, thumbv7em-none-eabihf)
# Executes @fw-stm32's real compiled Cortex-M7 ELFs inside qemu-system-arm:
#   Phase A: vls-hw-qemu (--features selftest): 10/50/100 channel heap, ECDSA sign latency,
#            anti-rollback, power-loss tearing, Noise XK + COBS-CRC32 loopback, MAX_REORG_SIZE == 100
#   Phase B: vls-hw-qemu-daemon (--no-default-features --features uart_daemon): live Noise XK +
#            COBS-CRC32 protocol handshake & VLS Ping/Pong over virtual Cortex-M7 UART0 via
#            bridge/vls-hw-proxy AND bridge/vls-hw-ctl!

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
QEMU_CRATE="${REPO_ROOT}/firmware/vls-hw-qemu"
STM32_CRATE="${REPO_ROOT}/firmware/vls-hw-stm32h7"
REPORT_OUT="${1:-${REPO_ROOT}/sim/reports/qemu_cortex_m7.json}"
BRIDGE_BIN_DIR="${2:-}"
if [ -z "${BRIDGE_BIN_DIR}" ]; then
    for cand in \
        "${HOME}/.cache/vls-bridge-target/release" \
        "${HOME}/.cache/vls-bridge-target/debug" \
        "${REPO_ROOT}/bridge/target/release" \
        "${REPO_ROOT}/bridge/target/debug"; do
        if [ -x "${cand}/vls-hw-proxy" ]; then
            BRIDGE_BIN_DIR="${cand}"
            break
        fi
    done
fi
SKIP_BUILD="${QEMU_SKIP_BUILD:-0}"
ALLOW_SKIP_PHASE_B="${QEMU_ALLOW_SKIP_PHASE_B:-0}"
QEMU_TARGET_DIR="${CARGO_TARGET_DIR_QEMU:-${QEMU_CRATE}/target}"
mkdir -p "$(dirname "${REPORT_OUT}")"

run_size_cmd() {
    local elf_abs="$1"
    if command -v arm-none-eabi-size >/dev/null 2>&1; then
        arm-none-eabi-size "${elf_abs}"
    else
        local dir_name base_name
        dir_name="$(dirname "${elf_abs}")"
        base_name="$(basename "${elf_abs}")"
        docker run --rm -v "${dir_name}:/elfs:ro" btc-vls-qemu:latest arm-none-eabi-size "/elfs/${base_name}"
    fi
}

ELF_SELFTEST="${QEMU_TARGET_DIR}/thumbv7em-none-eabihf/release/vls-hw-qemu"
ELF_DAEMON="${QEMU_TARGET_DIR}/thumbv7em-none-eabihf/release/vls-hw-qemu-daemon"

if [ "${SKIP_BUILD}" != "1" ] || [ ! -f "${ELF_SELFTEST}" ]; then
    echo "[qemu-suite] Phase A: Building bare-metal vls-hw-qemu (selftest) for thumbv7em-none-eabihf..."
    (cd "${QEMU_CRATE}" && CARGO_TARGET_DIR="${QEMU_TARGET_DIR}" cargo build --release --target thumbv7em-none-eabihf --features selftest --bin vls-hw-qemu)
fi

if [ ! -f "${ELF_SELFTEST}" ]; then
    echo "[qemu-suite] ERROR: selftest ELF not found at ${ELF_SELFTEST}" >&2
    exit 1
fi

SIZE_QEMU="$(run_size_cmd "${ELF_SELFTEST}")"
echo "[qemu-suite] vls-hw-qemu (selftest) section sizes:"
echo "${SIZE_QEMU}"

SIZE_STM32=""
for cand in \
    "${STM32_CRATE}/target/thumbv7em-none-eabihf/release/vls-hw-stm32h7" \
    "${HOME}/.cache/vls-stm32-target/thumbv7em-none-eabihf/release/vls-hw-stm32h7"; do
    if [ -f "${cand}" ]; then
        SIZE_STM32="$(run_size_cmd "${cand}")"
        echo "[qemu-suite] vls-hw-stm32h7 section sizes:"
        echo "${SIZE_STM32}"
        break
    fi
done

echo "[qemu-suite] Executing Cortex-M7 selftest ELF in QEMU (-cpu cortex-m7 -machine mps2-an500)..."
QEMU_LOG="${REPO_ROOT}/sim/reports/qemu_selftest_uart0.log"
T0_NS="$(date +%s%N)"
if command -v qemu-system-arm >/dev/null 2>&1; then
    timeout 180 qemu-system-arm \
        -cpu cortex-m7 \
        -machine mps2-an500 \
        -nographic \
        -semihosting-config enable=on,target=native \
        -kernel "${ELF_SELFTEST}" | tee "${QEMU_LOG}"
else
    timeout 180 docker run --rm -v "$(dirname "${ELF_SELFTEST}"):/elfs:ro" btc-vls-qemu:latest \
        qemu-system-arm \
        -cpu cortex-m7 \
        -machine mps2-an500 \
        -nographic \
        -semihosting-config enable=on,target=native \
        -kernel "/elfs/$(basename "${ELF_SELFTEST}")" | tee "${QEMU_LOG}"
fi
T1_NS="$(date +%s%N)"
WALL_MS="$(( (T1_NS - T0_NS) / 1000000 ))"

# Phase B: Live UART0 Noise XK + COBS-CRC32 daemon handshake with bridge/vls-hw-proxy & vls-hw-ctl
UART_HANDSHAKE_JSON='{"executed": false, "passed": false}'
SIZE_DAEMON=""
PROXY_BIN="${BRIDGE_BIN_DIR}/vls-hw-proxy"
CTL_BIN="${BRIDGE_BIN_DIR}/vls-hw-ctl"
if [ -x "${PROXY_BIN}" ]; then
    if [ "${SKIP_BUILD}" != "1" ] || [ ! -f "${ELF_DAEMON}" ]; then
        echo "[qemu-suite] Phase B: Building vls-hw-qemu-daemon (uart_daemon) for live UART0 Noise XK handshake..."
        (cd "${QEMU_CRATE}" && CARGO_TARGET_DIR="${QEMU_TARGET_DIR}" cargo build --release --target thumbv7em-none-eabihf --no-default-features --features uart_daemon --bin vls-hw-qemu-daemon)
    fi

    if [ -f "${ELF_DAEMON}" ]; then
        SIZE_DAEMON="$(run_size_cmd "${ELF_DAEMON}")"
        echo "[qemu-suite] vls-hw-qemu-daemon section sizes:"
        echo "${SIZE_DAEMON}"

        TMP_PAIR_DIR="$(mktemp -d /tmp/vls-qemu-uart-XXXXXX)"
        PAIR_JSON="${TMP_PAIR_DIR}/qemu_dev_pairing.json"
        UART_DIAG_LOG="${REPO_ROOT}/sim/reports/qemu_uart_daemon.log"

        # Generate pairing JSON matching uart_daemon.rs deterministic regtest dev keys ([0x11;32] box, [0x22;32] proxy)
        python3 - "${PAIR_JSON}" << 'PYPAIR'
import json, sys, hashlib

def x25519_base(k_bytes: bytes) -> bytes:
    p = (1 << 255) - 19
    k = bytearray(k_bytes)
    k[0] &= 248
    k[31] &= 127
    k[31] |= 64
    scalar = int.from_bytes(k, "little")
    x1 = 9
    x2, z2 = 1, 0
    x3, z3 = x1, 1
    swap = 0
    for t in range(254, -1, -1):
        kt = (scalar >> t) & 1
        swap ^= kt
        if swap:
            x2, x3 = x3, x2
            z2, z3 = z3, z2
        swap = kt
        A = (x2 + z2) % p
        AA = (A * A) % p
        B = (x2 - z2) % p
        BB = (B * B) % p
        E = (AA - BB) % p
        C = (x3 + z3) % p
        D = (x3 - z3) % p
        DA = (D * A) % p
        CB = (C * B) % p
        x3 = pow((DA + CB) % p, 2, p)
        z3 = (x1 * pow((DA - CB) % p, 2, p)) % p
        x2 = (AA * BB) % p
        z2 = (E * (AA + 121665 * E)) % p
    if swap:
        x2, x3 = x3, x2
        z2, z3 = z3, z2
    return ((x2 * pow(z2, p - 2, p)) % p).to_bytes(32, "little")

box_sec = bytes([0x11] * 32)
host_sec = bytes([0x22] * 32)
box_pub = x25519_base(box_sec)
host_pub = x25519_base(host_sec)
h = hashlib.sha256(b"btc-vls-hw-box/pairing-sas/v1" + host_pub + box_pub).digest()
sas = f"{int.from_bytes(h[:4], 'big') % 1_000_000:06d}"
cfg = {
    "host_secret_hex": host_sec.hex(),
    "host_pubkey_hex": host_pub.hex(),
    "device_pubkey_hex": box_pub.hex(),
    "device_secret_hex": box_sec.hex(),
    "prologue": "btc-vls-hw-box/noise-xk/v1",
    "pairing_sas_code": sas,
}
with open(sys.argv[1], "w") as f:
    json.dump(cfg, f, indent=2)
PYPAIR

        QEMU_PORT=17709
        QEMU_PID=""
        CID_FILE="${TMP_PAIR_DIR}/qemu.cid"
        if command -v qemu-system-arm >/dev/null 2>&1; then
            qemu-system-arm \
                -cpu cortex-m7 \
                -machine mps2-an500 \
                -nographic \
                -monitor none \
                -serial "tcp:127.0.0.1:${QEMU_PORT},server,nowait" \
                -serial stdio \
                -kernel "${ELF_DAEMON}" > "${UART_DIAG_LOG}" 2>&1 &
            QEMU_PID=$!
        else
            docker run --rm --cidfile "${CID_FILE}" --network host \
                -v "$(dirname "${ELF_DAEMON}"):/elfs:ro" btc-vls-qemu:latest \
                qemu-system-arm \
                -cpu cortex-m7 \
                -machine mps2-an500 \
                -nographic \
                -monitor none \
                -serial "tcp:127.0.0.1:${QEMU_PORT},server,nowait" \
                -serial stdio \
                -kernel "/elfs/$(basename "${ELF_DAEMON}")" > "${UART_DIAG_LOG}" 2>&1 &
            QEMU_PID=$!
        fi

        sleep 3
        PING_OUT=""
        if PING_OUT="$(timeout 60 "${PROXY_BIN}" --test-ping --tcp-cobs "127.0.0.1:${QEMU_PORT}" --pairing "${PAIR_JSON}" 2>&1)"; then
            echo "[qemu-suite] Phase B UART0 Noise XK Ping PASSED: ${PING_OUT}"
            UART_HANDSHAKE_JSON="$(python3 -c 'import json,sys; p=sys.argv[1].strip(); print(json.dumps({"executed": True, "passed": "PING_OK" in p, "ping_output": p}))' "${PING_OUT}")"
        else
            echo "[qemu-suite] Phase B UART0 Noise XK Ping FAILED: ${PING_OUT}" >&2
            UART_HANDSHAKE_JSON="$(python3 -c 'import json,sys; print(json.dumps({"executed": True, "passed": False, "error": sys.argv[1].strip()}))' "${PING_OUT}")"
        fi

        if [ -f "${CID_FILE}" ]; then
            docker kill "$(cat "${CID_FILE}")" >/dev/null 2>&1 || true
        fi
        if [ -n "${QEMU_PID}" ]; then
            kill "${QEMU_PID}" >/dev/null 2>&1 || true
            wait "${QEMU_PID}" >/dev/null 2>&1 || true
        fi
        rm -rf "${TMP_PAIR_DIR}"
    fi
fi

# Parse structured telemetry & write canonical JSON report
python3 - "${QEMU_LOG}" "${SIZE_QEMU}" "${SIZE_DAEMON}" "${SIZE_STM32}" "${WALL_MS}" "${UART_HANDSHAKE_JSON}" "${REPORT_OUT}" "${ALLOW_SKIP_PHASE_B}" << 'PYEOF'
import json, re, sys
from pathlib import Path

log_text = Path(sys.argv[1]).read_text(errors="replace")
size_qemu = sys.argv[2]
size_daemon = sys.argv[3]
size_stm32 = sys.argv[4]
wall_ms = int(sys.argv[5])
uart_hs = json.loads(sys.argv[6])
out_path = Path(sys.argv[7])
allow_skip_phase_b = sys.argv[8] == "1"

def parse_size(txt: str):
    lines = [l.strip() for l in txt.splitlines() if l.strip()]
    if len(lines) < 2:
        return None
    parts = lines[1].split()
    if len(parts) >= 4:
        return {
            "text_bytes": int(parts[0]),
            "data_bytes": int(parts[1]),
            "bss_bytes": int(parts[2]),
            "dec_bytes": int(parts[3]),
            "flash_bytes": int(parts[0]) + int(parts[1]),
            "static_ram_bytes": int(parts[1]) + int(parts[2]),
        }
    return None

selftest_json = None
for line in log_text.splitlines():
    if "QEMU_SELFTEST_JSON:" in line:
        raw = line.split("QEMU_SELFTEST_JSON:", 1)[1].strip()
        selftest_json = json.loads(raw)

metrics = {}
for m in re.finditer(r"([a-zA-Z0-9_]+)=([0-9]+(?:\.[0-9]+)?)(B|KiB|us|ms)?", log_text):
    k, v, u = m.group(1), m.group(2), m.group(3) or ""
    metrics[f"{k}{('_' + u) if u else ''}"] = float(v) if "." in v else int(v)

failed = ("[FAIL]" in log_text) or ("[PANIC]" in log_text)
if allow_skip_phase_b:
    uart_ok = (not uart_hs.get("executed")) or bool(uart_hs.get("passed"))
else:
    uart_ok = bool(uart_hs.get("executed")) and bool(uart_hs.get("passed"))
passed = (not failed) and ("ALL CORTEX-M7 QEMU SELFTESTS PASSED" in log_text or selftest_json is not None) and uart_ok

report = {
    "suite": "qemu-cortex-m7-mps2-an500",
    "target": "thumbv7em-none-eabihf",
    "machine": "mps2-an500",
    "cpu": "cortex-m7",
    "wall_elapsed_ms": wall_ms,
    "vls_hw_qemu_size": parse_size(size_qemu),
    "vls_hw_qemu_daemon_size": parse_size(size_daemon) if size_daemon else None,
    "vls_hw_stm32h7_size": parse_size(size_stm32) if size_stm32 else None,
    "selftest_metrics": selftest_json,
    "uart_daemon_noise_xk_handshake": uart_hs,
    "parsed_telemetry": metrics,
    "uart0_lines": [l.rstrip() for l in log_text.splitlines() if l.strip()],
    "passed": passed,
}
out_path.write_text(json.dumps(report, indent=2))
print(f"[qemu-suite] Wrote {out_path} (passed={report['passed']})")
if not report["passed"]:
    sys.exit(1)
PYEOF
