# Deterministic, reproducible firmware builder for BTC VLS Hardware Box
# Produces bit-for-bit identical STM32H743VIT6 (.elf / .bin) and QEMU Cortex-M7 (.elf) artifacts.
# Pinned >= 1.88.0 to satisfy locked Cargo.lock MSRV (darling 0.24.1, heapless 0.9.4, postcard 1.2.0, time 0.3.55).
FROM rust:1.88.0-bookworm

ENV DEBIAN_FRONTEND=noninteractive
ENV TZ=UTC
ENV LC_ALL=C.UTF-8
ENV LANG=C.UTF-8
ENV SOURCE_DATE_EPOCH=1735689600
ENV CARGO_INCREMENTAL=0
ENV CARGO_NET_RETRY=5

RUN apt-get update && apt-get install -y --no-install-recommends \
    gcc-arm-none-eabi \
    binutils-arm-none-eabi \
    libnewlib-arm-none-eabi \
    git \
    ca-certificates \
    pkg-config \
    && rm -rf /var/lib/apt/lists/*

RUN rustup target add thumbv7em-none-eabihf

# Canonical workspace path ensures identical DWARF/file paths across build machines
WORKDIR /build/btc-vls-hw-box

ENV CC_thumbv7em_none_eabihf=arm-none-eabi-gcc
ENV AR_thumbv7em_none_eabihf=arm-none-eabi-ar
ENV CFLAGS_thumbv7em_none_eabihf="-mcpu=cortex-m7 -mthumb -mfpu=fpv5-sp-d16 -mfloat-abi=hard -ffunction-sections -fdata-sections -O3 -ffile-prefix-map=/build/btc-vls-hw-box=. -fdebug-prefix-map=/build/btc-vls-hw-box=. -frandom-seed=btc-vls-hw-box"
ENV RUSTFLAGS="-C link-arg=-Tlink.x --remap-path-prefix=/build/btc-vls-hw-box=. --remap-path-prefix=/usr/local/cargo=/cargo --remap-path-prefix=/usr/local/rustup=/rustup"

CMD ["bash"]
