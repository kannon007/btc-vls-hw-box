#!/usr/bin/env bash
set -euo pipefail

# Deterministic bit-for-bit firmware build verification script.
# Builds the requested bare-metal target TWICE from fresh clean target directories
# inside the locked Docker toolchain image (or deterministic local env with --local)
# and asserts identical SHA-256 digests for both .elf and raw .bin images.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
IMAGE_TAG="btc-vls-hw-repro:1.88.0"
CRATE="${1:-vls-hw-stm32h7}"
MODE="${2:-docker}"
OUT_DIR="${REPO_ROOT}/sim/reports/reproducible"
mkdir -p "${OUT_DIR}"

if [ "${CRATE}" != "vls-hw-stm32h7" ] && [ "${CRATE}" != "vls-hw-qemu" ]; then
    echo "Usage: $0 [vls-hw-stm32h7|vls-hw-qemu] [docker|local]" >&2
    exit 2
fi

CRATE_REL="firmware/${CRATE}"
if [ ! -f "${REPO_ROOT}/${CRATE_REL}/Cargo.toml" ]; then
    echo "Error: ${REPO_ROOT}/${CRATE_REL}/Cargo.toml not found" >&2
    exit 1
fi

build_once_docker() {
    local run_id="$1"
    local out_elf="${OUT_DIR}/${CRATE}.run${run_id}.elf"
    local out_bin="${OUT_DIR}/${CRATE}.run${run_id}.bin"

    # Build in an isolated container from a clean copied source tree (no shared target dir)
    # while mounting a shared read-write cargo registry cache to avoid re-downloading crates.
    docker volume create btc-vls-repro-cargo-cache >/dev/null
    docker run --rm \
        -e SOURCE_DATE_EPOCH=1735689600 \
        -e CARGO_INCREMENTAL=0 \
        -e CARGO_HOME=/cargo-cache \
        -v "${REPO_ROOT}:/src:ro" \
        -v "${OUT_DIR}:/out" \
        -v btc-vls-repro-cargo-cache:/cargo-cache \
        "${IMAGE_TAG}" \
        bash -c "
            set -euo pipefail
            mkdir -p /build/btc-vls-hw-box/firmware
            tar --exclude='target' -C /src/firmware -cf - . | tar -C /build/btc-vls-hw-box/firmware -xf -
            cd /build/btc-vls-hw-box/${CRATE_REL}
            LOCK_FLAG=''
            if [ -f Cargo.lock ]; then LOCK_FLAG='--locked'; fi
            unset CARGO_ENCODED_RUSTFLAGS
            RUSTFLAGS=\"-C link-arg=-Tlink.x --remap-path-prefix=/build/btc-vls-hw-box=. --remap-path-prefix=/cargo-cache=/cargo --remap-path-prefix=/usr/local/rustup=/rustup\" \
                cargo build --release --target thumbv7em-none-eabihf \${LOCK_FLAG}
            cp target/thumbv7em-none-eabihf/release/${CRATE} /out/${CRATE}.run${run_id}.elf
            arm-none-eabi-objcopy -O binary /out/${CRATE}.run${run_id}.elf /out/${CRATE}.run${run_id}.bin
            arm-none-eabi-size /out/${CRATE}.run${run_id}.elf > /out/${CRATE}.run${run_id}.size.txt
        "
}

build_once_local() {
    local run_id="$1"
    # Canonical workspace path ensures identical Cargo path-dependency crate disambiguators
    # (-C metadata hashes) across independent clean builds, matching Dockerfile's /build/btc-vls-hw-box.
    local tmp_dir="/tmp/btc-vls-hw-box-repro"
    rm -rf "${tmp_dir}"
    mkdir -p "${tmp_dir}/firmware"
    trap 'rm -rf "${tmp_dir}"' RETURN

    tar --exclude='target' -C "${REPO_ROOT}/firmware" -cf - . | tar -C "${tmp_dir}/firmware" -xf -

    local cargo_home="${CARGO_HOME:-$HOME/.cargo}"
    local rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"

    (
        cd "${tmp_dir}/${CRATE_REL}"
        unset CARGO_ENCODED_RUSTFLAGS
        LOCK_FLAG=''
        if [ -f Cargo.lock ]; then LOCK_FLAG='--locked'; fi
        SOURCE_DATE_EPOCH=1735689600 \
        CARGO_INCREMENTAL=0 \
        CC_thumbv7em_none_eabihf=arm-none-eabi-gcc \
        AR_thumbv7em_none_eabihf=arm-none-eabi-ar \
        CFLAGS_thumbv7em_none_eabihf="-mcpu=cortex-m7 -mthumb -mfpu=fpv5-sp-d16 -mfloat-abi=hard -ffunction-sections -fdata-sections -O3 -ffile-prefix-map=${tmp_dir}=. -fdebug-prefix-map=${tmp_dir}=. -frandom-seed=btc-vls-hw-box" \
        RUSTFLAGS="-C link-arg=-Tlink.x --remap-path-prefix=${tmp_dir}=. --remap-path-prefix=${cargo_home}=/cargo --remap-path-prefix=${rustup_home}=/rustup" \
        cargo build --release --target thumbv7em-none-eabihf ${LOCK_FLAG}
    )

    cp "${tmp_dir}/${CRATE_REL}/target/thumbv7em-none-eabihf/release/${CRATE}" "${OUT_DIR}/${CRATE}.run${run_id}.elf"
    if command -v arm-none-eabi-objcopy >/dev/null 2>&1; then
        arm-none-eabi-objcopy -O binary "${OUT_DIR}/${CRATE}.run${run_id}.elf" "${OUT_DIR}/${CRATE}.run${run_id}.bin"
        arm-none-eabi-size "${OUT_DIR}/${CRATE}.run${run_id}.elf" > "${OUT_DIR}/${CRATE}.run${run_id}.size.txt"
    elif command -v rust-objcopy >/dev/null 2>&1; then
        rust-objcopy -O binary "${OUT_DIR}/${CRATE}.run${run_id}.elf" "${OUT_DIR}/${CRATE}.run${run_id}.bin"
    else
        docker run --rm -v "${OUT_DIR}:/out" btc-vls-qemu:latest \
            bash -c "arm-none-eabi-objcopy -O binary /out/${CRATE}.run${run_id}.elf /out/${CRATE}.run${run_id}.bin && arm-none-eabi-size /out/${CRATE}.run${run_id}.elf > /out/${CRATE}.run${run_id}.size.txt"
    fi
}

if [ "${MODE}" = "docker" ]; then
    echo "[repro] Building locked Docker image ${IMAGE_TAG}..."
    docker build -t "${IMAGE_TAG}" -f "${SCRIPT_DIR}/Dockerfile" "${SCRIPT_DIR}"
    echo "[repro] Executing clean build #1 for ${CRATE}..."
    build_once_docker 1
    echo "[repro] Executing clean build #2 for ${CRATE}..."
    build_once_docker 2
else
    echo "[repro] Executing deterministic local clean build #1 for ${CRATE}..."
    build_once_local 1
    echo "[repro] Executing deterministic local clean build #2 for ${CRATE}..."
    build_once_local 2
fi

SHA_ELF_1="$(sha256sum "${OUT_DIR}/${CRATE}.run1.elf" | awk '{print $1}')"
SHA_ELF_2="$(sha256sum "${OUT_DIR}/${CRATE}.run2.elf" | awk '{print $1}')"
SHA_BIN_1="$(sha256sum "${OUT_DIR}/${CRATE}.run1.bin" | awk '{print $1}')"
SHA_BIN_2="$(sha256sum "${OUT_DIR}/${CRATE}.run2.bin" | awk '{print $1}')"
BIN_SIZE="$(stat -c%s "${OUT_DIR}/${CRATE}.run1.bin")"

echo "[repro] Run 1 ELF SHA-256: ${SHA_ELF_1}"
echo "[repro] Run 2 ELF SHA-256: ${SHA_ELF_2}"
echo "[repro] Run 1 BIN SHA-256: ${SHA_BIN_1}"
echo "[repro] Run 2 BIN SHA-256: ${SHA_BIN_2}"
echo "[repro] Raw BIN size:      ${BIN_SIZE} bytes"

if [ "${SHA_BIN_1}" != "${SHA_BIN_2}" ]; then
    echo "[repro] FAIL: Raw firmware .bin SHA-256 mismatch!" >&2
    exit 1
fi
if [ "${SHA_ELF_1}" != "${SHA_ELF_2}" ]; then
    echo "[repro] FAIL: Firmware .elf SHA-256 mismatch!" >&2
    exit 1
fi

if [ "${MODE}" = "docker" ]; then
    RUSTC_VER="$(docker run --rm "${IMAGE_TAG}" rustc --version)"
    GCC_VER="$(docker run --rm "${IMAGE_TAG}" bash -c 'arm-none-eabi-gcc --version | head -n 1')"
else
    RUSTC_VER="$(rustc --version)"
    GCC_VER="$(arm-none-eabi-gcc --version | head -n 1)"
fi

cat > "${OUT_DIR}/${CRATE}.manifest.json" <<EOF
{
  "crate": "${CRATE}",
  "target": "thumbv7em-none-eabihf",
  "mode": "${MODE}",
  "rustc_version": "${RUSTC_VER}",
  "arm_gcc_version": "${GCC_VER}",
  "elf_sha256": "${SHA_ELF_1}",
  "bin_sha256": "${SHA_BIN_1}",
  "bin_size_bytes": ${BIN_SIZE},
  "reproducible_verified": true
}
EOF

if [ -f "${OUT_DIR}/${CRATE}.run1.size.txt" ]; then
    sed "s|${OUT_DIR}/${CRATE}.run1.elf|${CRATE}.elf|g" "${OUT_DIR}/${CRATE}.run1.size.txt" > "${OUT_DIR}/${CRATE}.size.txt"
fi

CTL_BIN="${VLS_HW_CTL_BIN:-}"
if [ -z "${CTL_BIN}" ]; then
    for cand in \
        "${HOME}/.cache/vls-bridge-target/release/vls-hw-ctl" \
        "${HOME}/.cache/vls-bridge-target/debug/vls-hw-ctl" \
        "${REPO_ROOT}/bridge/target/release/vls-hw-ctl" \
        "${REPO_ROOT}/bridge/target/debug/vls-hw-ctl"; do
        if [ -x "${cand}" ]; then
            CTL_BIN="${cand}"
            break
        fi
    done
fi
if [ -n "${CTL_BIN}" ] && [ -x "${CTL_BIN}" ]; then
    echo "[repro] Verifying manifest via ${CTL_BIN} verify-fw..."
    "${CTL_BIN}" verify-fw \
        --bin "${OUT_DIR}/${CRATE}.run1.bin" \
        --elf "${OUT_DIR}/${CRATE}.run1.elf" \
        --manifest "${OUT_DIR}/${CRATE}.manifest.json"
fi

if [ "${KEEP_BINARIES:-0}" != "1" ]; then
    rm -f "${OUT_DIR}/${CRATE}.run1.elf" "${OUT_DIR}/${CRATE}.run1.bin" "${OUT_DIR}/${CRATE}.run1.size.txt" \
          "${OUT_DIR}/${CRATE}.run2.elf" "${OUT_DIR}/${CRATE}.run2.bin" "${OUT_DIR}/${CRATE}.run2.size.txt"
fi

echo "[repro] PASS: Bit-for-bit reproducible build verified (${CRATE}: ${SHA_BIN_1})"
