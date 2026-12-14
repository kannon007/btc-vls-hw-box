# System Architecture — BTC VLS Hardware Box (Rev 1.0)

**Target Scope:** Standalone open-hardware **Validating Lightning Signer (VLS)** appliance engineered for **24/7 Core Lightning (CLN)** routing nodes (primary target via drop-in `vls-hw-proxy` `hsmd`) and **experimental LDK (`lnrod`)**. *LND is explicitly out of scope for V1 pending upstream VLS/LND hook integration.*

---

## 1. High-Level Hardware & Software Topology

```
+-------------------------------------------------------------------+
|               UNTRUSTED LIGHTNING HOST (Linux / x86_64/ARM)       |
|  +------------------+      Unix Socket      +------------------+  |
|  | Core Lightning   |<--------------------->|   vls-hw-proxy   |  |
|  | (lightningd)     |   CLN hsmd protocol   |  + vls-frontend  |  |
|  +------------------+                       |  + TXOO proofs   |  |
|                                             +--------+---------+  |
|  +------------------+                                |            |
|  |   vls-hw-ctl     |  (Pairing / Health / Recovery) |            |
|  +------------------+                                |            |
+------------------------------------------------------|------------+
                                                       | Noise XK (<= 1 MiB frames)
                                                       | Ethernet TCP (Primary, 1500 Vrms)
                                                       | or USB-C COBS-CRC32 (Pro SKU, 2500 Vrms)
=======================================================|============================
                         GALVANIC ISOLATION BOUNDARY   |
=======================================================v============================
|           BTC VLS HARDWARE BOX (STM32H743VIT6, 480 MHz Cortex-M7)                |
|                                                                                  |
|  +------------------------------------+     +---------------------------------+  |
|  | Comms & Isolation Layer            |     | Physical Human UI & Mode Lock   |  |
|  | - LAN8720A RMII + HR911105A (Eth)  |     | - ST7789 2.0" 240x320 IPS (SPI4)|  |
|  | - smoltcp TCP -> vls-hw-transport  |     | - 4 Tactile Buttons (CONFIRM,   |  |
|  | - USB OTG FS DMA/IRQ (opt ADuM3160)|     |   REJECT, UP, DOWN) + RC/ESD    |  |
|  +-----------------+------------------+     | - 3-Pos Mode Switch (ENFORCING/ |  |
|                    |                        |   RECOVERY/SETUP) + LED/Buzzer  |  |
|                    v                        +----------------+----------------+  |
|  +-----------------------------------------------------------v----------------+  |
|  |               vls-hw-core (100% no_std + alloc Rust Firmware)              |  |
|  |  +----------------------+   +----------------------+   +----------------+  |  |
|  |  |    SignerEngine      |-->|   Upstream vls-core  |-->| HardwareApprover|  |  |
|  |  | enter/handle/prepare |   | SimplePolicy, TXOO,  |   | Auto 24/7 HTLC |  |  |
|  |  | /commit state driver |   | Velocity, Reorg=100  |   | vs Phys Confirm|  |  |
|  |  +----------+-----------+   +----------------------+   +----------------+  |  |
|  |             |                                                              |  |
|  |             v                                                              |  |
|  |  +----------------------------------------------------------------------+  |  |
|  |  |  FramKvvPersister (postcard binary + A/B Ping-Pong CRC32 + SE bind)  |  |  |
|  |  +--------+-------------------------+------------------------+----------+  |  |
|  +-----------|-------------------------|------------------------|-------------+  |
|              v                         v                        v                |
|  +--------------------+   +-----------------------+   +---------------------+    |
|  | FM25V10-GTR (SPI1) |   | ATECC608B (I2C1)      |   | W25Q64JV (QUADSPI)  |    |
|  | 128 KiB FRAM       |   | Hardware Monotonic    |   | 64 Mbit NOR Flash   |    |
|  | Atomic Hot State   |   | Counter & Root Secret |   | Encrypted Cold Spill|    |
|  +--------------------+   +-----------------------+   +---------------------+    |
|                                                                                  |
|  Power: 6-36V DC (PPTC + SMBJ36A + FDD5614P PMOS + LM5164) OR USB-C 5V ORing     |
|  Time & Entropy: Hardware TRNG + VBAT Coin-Cell Hardware RTC (32.768 kHz LSE)    |
+----------------------------------------------------------------------------------+
```

---

## 2. Firmware Crate Architecture (`firmware/` & `bridge/`)

All core signing, policy validation, persistence, and transport logic is cleanly separated into hardware-agnostic `no_std + alloc` Rust crates so the exact same signing engine executes natively in host tests, inside bare-metal Cortex-M7 QEMU (`vls-hw-qemu`), and on physical silicon (`vls-hw-stm32h7`).

| Crate | Target | Responsibility |
| :--- | :--- | :--- |
| `firmware/vls-hw-core` | `no_std + alloc` (optional `std` tests) | Integrates real upstream VLS `v0.15.0-rc.1` (`rev = fcdb7805bbdf5b4900ccee25ecb61dacafd2e5d4` — `vls-core`, `vls-protocol`, `vls-protocol-signer`, `vls-persist`, `txoo`). Implements `FramKvvPersister`, `HardwareApprover`, `SignerEngine`, `boot_signer_fail_closed`, heartbeat/Sybil watchdog (`tick_watchdog`), and HAL traits (`FramHal`, `NorFlashHal`, `SeCounterHal`, `RtcClockHal`, `EntropyHal`, `DisplayUiHal`, `ButtonInputHal`, `ModeSwitchHal`). |
| `firmware/vls-hw-transport` | `no_std + alloc` (optional `std`) | Mutually authenticated **`Noise_XK_25519_ChaChaPoly_BLAKE2s`** (`DEFAULT_PROLOGUE = b"btc-vls-hw-box/noise-xk/v1"`) + length-prefixed VLS wire codec supporting up to **`MAX_FRAME_SIZE = 1 MiB`** (resolving `#597`) and strict bounded decoding (mitigating `#596`), over TCP streams (`NoiseStream`) and COBS+CRC32 serial (`CobsNoiseChannel`). |
| `firmware/vls-hw-stm32h7` | `thumbv7em-none-eabihf` | Bare-metal STM32H743VIT6 firmware: clock tree (480 MHz SYSCLK, 25 MHz HSE, 32.768 kHz LSE), DTCM stack + AXI SRAM allocator, `smoltcp` Ethernet RMII stack, interrupt/DMA USB CDC-ACM, ST7789 IPS renderer, hardware button debounce, FRAM/QSPI/ATECC608B drivers, and pinout locked to `hardware/PINOUT_AND_POWER.md`. |
| `firmware/vls-hw-qemu` | `thumbv7em-none-eabihf` | Bare-metal Cortex-M7 ELF targeting QEMU `mps2-an500` (and Renode STM32H7). Runs `selftest` (signing benchmarks, 10/50/100-channel heap telemetry, anti-rollback halt verification) and `uart_daemon` (serves real Noise XK VLS over UART0/TCP to host proxy). |
| `bridge/vls-hw-proxy` | Host (`std`) | Drop-in Core Lightning `hsmd` replacement binary forwarding CLN signing RPCs over Noise XK Ethernet TCP or USB/PTY serial, paired with `vls-frontend`/TXOO UTXO proofs and heartbeat forwarding. Incorporates fixes for `#575` and `#597`. |
| `bridge/vls-hw-ctl` | Host (`std`) | Operator management CLI for Noise XK static key pairing, health/policy inspection, deterministic firmware SHA-256 verification, and `RECOVERY` sweep dry-runs. |
| `bridge/vls-hw-emu` | Host (`std`) | Fast native wrapper around `vls-hw-core::SignerEngine` with virtual FRAM/Flash/SE and virtual UI/buttons for rapid 1,000-HTLC Regtest stress and adversarial suites alongside bare-metal QEMU verification. |

### Non-Negotiable Production Build Invariants

Production firmware profiles **strictly forbid** upstream embedded shortcuts that degrade latency or security:
- **NO `secp-lowmemory`:** Full precomputed secp256k1 generator tables remain enabled for sub-50 ms routing responsiveness.
- **NO `tracker_size_workaround`:** Retains the full Bitcoin chain reorg window (`MAX_REORG_SIZE = 100`).
- **NO `timeless_workaround`:** Enforces real wall-clock and expiry bounds using the VBAT-backed hardware RTC (`32.768 kHz` LSE) floor-locked to validated Bitcoin block timestamps.
- **NO `VLS_PERMISSIVE`, `VLS_AUTOAPPROVE`, or `developer` feature flags** in release builds.

---

## 3. Core Subsystems Deep Dive

### 3.1 Atomic Persistence & Hardware Anti-Rollback (`FramKvvPersister`)

Replacing upstream `vls-signer-stm32`'s FAT32 SD card + `serde_json` architecture:

1. **Compact Binary Serialization (`postcard`):** Eliminates JSON string allocation overhead and cuts serialized channel state size dramatically, keeping 100+ active Lightning channels comfortably within the 128 KiB FRAM hot log + QSPI NOR cold spill budget.
2. **A/B Ping-Pong Atomic Commits (128 KiB `FM25V10-GTR` FRAM):**
   - SPI FRAM offers $10^{14}$ write cycles with zero erase latency and instant byte-level persistence.
   - Commits alternate between Slot A and Slot B. Each slot header stores a magic tag, format version, strictly monotonic `u64` generation number, payload length, and CRC32 over header + payload.
   - A sudden power cut during a write only affects the inactive target slot; on reboot, `FramKvvPersister` selects the highest valid CRC-verified slot.
3. **Strict `SignerEngine` Commit Lifecycle:** Every mutating VLS request executes strictly in order:
   `enter()` -> `handle()` -> `prepare()` -> `commit()` (FRAM slot flip + SE counter bind) -> release signature.
   No signature can leave the device before its corresponding state mutation is durably committed.
4. **Hardware Monotonic Counter Binding (`ATECC608B`):**
   - `SeCounterHal` binds the active FRAM generation and state root hash to an irreversible hardware monotonic counter inside the `ATECC608B` Secure Element over I2C1.
   - At boot and on commit validation, if `fram_generation < se_counter` or root MAC verification fails, the signer enters an irreversible **Anti-Rollback Hard-Halt** state, displays an alert on the ST7789 screen, triggers the red LED/buzzer, and refuses all signing operations.
   - *Endurance Note:* Because `ATECC608B` hardware counters have a finite increment budget (~2.09M increments per counter), operators can configure SE checkpointing cadence vs. per-epoch/per-channel-revocation commitment anchoring so multi-year high-volume routing nodes stay well within hardware endurance while blocking offline image replay.
5. **Encrypted Cold-Snapshot Spill (`W25Q64JV` 64 Mbit QSPI NOR):**
   - Cold/archival channel state or large snapshots spill to external QSPI NOR Flash encrypted and authenticated with **ChaCha20-Poly1305** using a key bound to the hardware root secret and AAD-tagged with the monotonic generation counter.

### 3.2 Two-Tier Approval Policy (`HardwareApprover`)

Lightning routing nodes cannot click a button for every forwarded HTLC, yet must never let a compromised host silently sweep funds on-chain. `HardwareApprover` enforces a strict physical split:

| Operation Class | Physical Mode Required | Execution Behavior |
| :--- | :--- | :--- |
| Balanced HTLC forwarding within `SimplePolicy`, `EnforceBalance`, `VelocityControl`, valid CLTV & feerate bounds, and fresh TXOO proofs | `ENFORCING` | **24/7 Automatic Signing** — zero human interaction required. |
| On-chain sweep / mutual close to **pre-signed allowlisted** cold storage address within velocity policy | `ENFORCING` | Allowed per configured policy (optionally requiring physical confirm). |
| Unknown on-chain destination (`approve_onchain`), `SignAnchorspend` (resolving `#488`), invoice/keysend above auto-threshold | `ENFORCING` or `RECOVERY` | **Physical Presence Gate** — renders destination address, amount (sats), fee, and channel ID on ST7789 screen; awaits physical `CONFIRM` vs `REJECT` button press. Times out to **deny** cleanly (never panics). |
| Modifying allowlist, raising velocity limits, Noise XK host re-pairing, or seed provisioning | `SETUP` (physical slide switch) | **Hardware-Locked** — impossible while slide switch is in `ENFORCING`. Requires sliding physical switch to `SETUP` + on-device button confirmation. |
| Emergency force-close / recovery sweep after host loss or rollback alert | `RECOVERY` (physical slide switch) | Enables dedicated on-device recovery flow with explicit screen verification. |

### 3.3 Transport & Galvanic Isolation (`vls-hw-transport`)

- **Primary Interface (Standard & Pro SKUs):** `LAN8720A-CP-TR` RMII Ethernet PHY coupled through an `HR911105A` MagJack providing **1500 Vrms** magnetic isolation across a full 4-layer keepout moat. Runs `smoltcp` TCP server listening solely for paired Noise XK handshakes.
- **Optional Secondary Interface (Pro Dual-Isolated SKU):** On the **Standard Isolated-Ethernet SKU**, `U7`/`U8`/`C38–C42` are DNP and `0 Ω` 1206 moat bypass jumpers (`R36–R39`) bridge USB-C cleanly for non-isolated bench use. On the **Pro Dual-Isolated SKU**, `R36–R39` are DNP and `ADuM3160BRWZ` USB isolator + `B0505S-1WR3` isolated 5V-to-5V DC-DC converter are populated across a full **`2.6 mm` 4-layer isolation moat** (**2500 Vrms** galvanic USB-C isolation), exposing interrupt/DMA-driven USB CDC-ACM carrying COBS+CRC32-framed Noise XK packets (no interrupt-disabled busy loops).
- **Noise XK + 1 MiB Wire Envelope:** Uses **`Noise_XK_25519_ChaChaPoly_BLAKE2s`** with domain prologue `b"btc-vls-hw-box/noise-xk/v1"`. TCP uses 2-byte big-endian length-framed Noise chunks (`NoiseStream`); USB/UART serial wraps each Noise packet in `[COBS(pkt || crc32_be)][0x00]` (`CobsNoiseChannel`). Inside the encrypted tunnel, `WireRequest` (`0xAA55` + 49 B header carrying `sequence`, `dbid`, `peer_id`, `payload`) and `WireResponse` (`0x5AA5` + 9 B header carrying status codes `Ok=0`, `TemporaryError=1`, `SigningError=2`, `PolicyError=3`, `HaltedRollback=4`, `ProtocolError=5`, `ModeRestricted=6`) enforce a hard **`MAX_FRAME_SIZE = 1 MiB`** bound (resolving upstream `#597`'s `128 KiB` panic and mitigating `#596`).

---

## 4. Hardware Architecture & Memory Map

### 4.1 STM32H743VIT6 (LQFP-100) Memory Layout

The STM32H743VIT6 provides **2 MiB ECC Flash** and **1 MiB SRAM** partitioned across dedicated buses:

| Memory Region | Address Range | Capacity | Firmware Allocation Role (`vls-hw-stm32h7`) |
| :--- | :--- | :--- | :--- |
| **Flash Bank 1 + 2 (ECC)** | `0x0800_0000 – 0x081F_FFFF` | 2,048 KiB | Active firmware `.vector_table`/`.text`/`.rodata` (incl. full `1,088 KiB` non-lowmemory secp256k1 tables) + verified-boot copy-swap stub (`50.5 KiB` / `51,672 B` free); A/B OTA images staged in external 8 MiB QSPI NOR (`W25Q64JV` `0x0020_0000..0x007F_FFFF`) |
| **DTCM RAM** | `0x2000_0000 – 0x2001_FFFF` | 128 KiB | Zero-wait-state execution stack (`127.9 KiB` free; `100 B` static `.data`/`.bss`) |
| **AXI SRAM (D1)** | `0x2400_0000 – 0x2407_FFFF` | 512 KiB | Primary `alloc` Heap Pool A (`504 KiB` of `696 KiB` dual-pool heap; `516,096 B` `.axisram` reserved) |
| **SRAM1 / SRAM2 (D2)** | `0x3000_0000 – 0x3003_FFFF` | 256 KiB | Secondary `alloc` Heap Pool B (`192 KiB`) + `32 KiB` `smoltcp` TCP rings (`230,048 B` `.sram12`) |
| **SRAM3 (D2)** | `0x3004_0000 – 0x3004_7FFF` | 32 KiB | MPU Non-Cacheable Ethernet RMII DMA rings (`12,424 B` `.sram3_eth`) |
| **SRAM4 (D3)** | `0x3800_0000 – 0x3800_FFFF` | 64 KiB | Lock-free USB2 CDC-ACM SPSC DMA rings (`12,304 B` `.sram4_dma`, fixing `#466` heap churn) |
| **ITCM RAM** | `0x0000_0000 – 0x0000_FFFF` | 64 KiB | Reserved for time-critical interrupt / crypto hot paths |
| **Backup SRAM** | `0x3880_0000 – 0x3880_0FFF` | 4 KiB | VBAT-backed volatile telemetry / tamper flags (`24 B` `.bkpsram`) |

### 4.2 Power, PCB & Pinout Contract Summary

- **Wide-Input DC Power (`6.0 V – 36.0 V` continuous, UVLO hold-up down to `4.5 V`):** 4-stage industrial protection (`F1` `1.1 A / 48 V` PPTC -> `D1` `SMBJ36A` 600 W TVS -> `Q1` `FDD5614P` `-60 V / -15 A` PMOS reverse-polarity with `D2` `BZT52C12` `12 V` Zener `|Vgs| <= 12.7 V` gate clamp -> `U1` `LM5164DDAR` synchronous buck to `4.992 V`), `SS34` Schottky OR'd with USB-C 5V (dual `5.1 kΩ` CC pulldowns + `500 mA` PPTC + `SMF5.0A` + `USBLC6-2SC6`), regulated to `3.318 V` via `U2` (`SY8089AAAC`, 2 A) with LC-filtered `+3V3A` (`FB1` `BLM18AG601SN1D`), input voltage telemetry on `PA0` (`ADC1_INP16`, `100 kΩ / 10 kΩ` = 1/11 scale), plus `CR1220` VBAT coin cell (`BT1` + `BAT54C` ORing) feeding hardware RTC + `32.768 kHz` LSE.
- **4-Layer PCB & Enclosure Summary:** **`85.0 × 65.0 mm`** 4-layer (`F.Cu / In1.Cu(GND) / In2.Cu(+3V3) / B.Cu`, JLC04161H-7628), 163 footprints (incl. `H1–H4` mounting holes), **2,499 trace segments, 483 vias, 17 filled zones** (including 8 `F.Cu` high-current power pours), and **159/159** VRML 2.0 3D models attached; 3-layer inner/bottom `HR911105A` magnetics copper-pour keepout (`In1.Cu/In2.Cu/B.Cu`, `X=68.9–84.5 mm, Y=19.5–37.8 mm` + `C34` `1 nF/2 kV` `2.60 mm` gap) + full 4-layer `>= 2.60 mm` USB isolation moat (`F.Cu=2.600 mm`, `In1.Cu=3.000 mm`, `In2.Cu=3.550 mm`, `B.Cu=3.000 mm`), verified via `kicad-cli 8.0.9` with **0 ERC errors/warnings** and **0 DRC errors/warnings/unconnected/schematic-parity issues**. Visual renders: [3D Top](../hardware/renders/pcb_3d_top.png), [3D Bottom](../hardware/renders/pcb_3d_bottom.png), [2D Top](../hardware/renders/pcb_top.png), [Inner Planes](../hardware/renders/pcb_inner_planes.png). Parametric enclosure (`90.6 × 70.6 × 25.4 mm`) passes **20/20** geometric, non-overlap, and anti-rattle checks at worst-case `85.10 × 65.10 × 1.72 mm`. Unassigned STM32H743 pins `PC10`/`PC11`/`PC12`/`PA15` (`SPI3`) are reserved for Rev 2.0 `TROPIC01` migration.
- **Canonical Verified STM32H743VIT6 (LQFP-100) Pinout Contract** *(68 active pins locked 100% pin-for-pin across [`hardware/PINOUT_AND_POWER.md`](../hardware/PINOUT_AND_POWER.md), `hardware/pcb/vls_hw_box.kicad_sch`, and `firmware/vls-hw-stm32h7/src/board.rs`, zero AF/EXTI conflicts)*:

| Subsystem | STM32H743VIT6 Pins (LQFP-100 Pin #) | AF / Hardware Details |
| :--- | :--- | :--- |
| **Clocks, Reset & Debug** | `PH0`(12)/`PH1`(13) HSE 25 MHz; `PC14`(8)/`PC15`(9) LSE 32.768 kHz; `NRST`(14); `BOOT0`(94, 10k PD); `PA13`(72) `SWDIO`, `PA14`(76) `SWCLK` | Hardware RTC on LSE + VBAT; unpopulated internal SWD header |
| **Ethernet RMII (`LAN8720A-CP-TR`)** | `PA1`(23) `REF_CLK`, `PA2`(24) `MDIO`, `PC1`(16) `MDC`, `PA7`(31) `CRS_DV`, `PC4`(32) `RXD0`, `PC5`(33) `RXD1`, `PB11`(47) `TX_EN`, `PB12`(51) `TXD0`, `PB13`(52) `TXD1`, `PB10`(46) `PHY_NRST` | AF11 (RMII), PHY addr 0, 50 MHz REF_CLK from PHY, `HR911105A` 1500 Vrms MagJack |
| **SPI1 FRAM (`FM25V10-GTR`, 128 KiB)** | `PB3`(89) `SCK`, `PB4`(90) `MISO`, `PB5`(91) `MOSI`, `PD6`(87) `FRAM_CS_N` | AF5 (SPI1, up to 40 MHz), active-low CS with 10 kΩ pull-up |
| **QUADSPI NOR (`W25Q64JVSSIQ`, 8 MiB)** | `PB2`(36) `CLK` (AF9), `PB6`(92) `BK1_NCS` (AF10), `PD11`(58) `IO0`, `PD12`(59) `IO1`, `PE2`(1) `IO2`, `PD13`(60) `IO3` | Bank 1 Quad-SPI (AF9/AF10), ChaCha20-Poly1305 encrypted cold spill |
| **I2C1 Secure Element (`ATECC608B`)** | `PB8`(95) `SCL`, `PB9`(96) `SDA` | AF4 (open-drain, 4.7 kΩ pull-ups), 7-bit addr `0x60` @ 400 kHz |
| **SPI4 Display (`ST7789` 240x320 IPS)** | `PE12`(42) `SCK`, `PE13`(43) `MISO` (opt), `PE14`(44) `MOSI` (AF5); `PE11`(41) `CS_N`, `PE10`(40) `DC`, `PE8`(38) `RST_N`, `PE9`(39) `BL_PWM` (`TIM1_CH1` AF1) | 0.5 mm FPC/ZIF connector; `BL_PWM` active-high with 10 kΩ pull-down |
| **USB OTG FS (Opt. `ADuM3160` Pro SKU)** | `PA11`(70) `DM`, `PA12`(71) `DP` (AF10); `PA9`(68) `USB_VBUS_SENS` | `10 kΩ / 10 kΩ` divider on local +5V USB rail; firmware uses `novbussens`/GPIO sense for isolated SKU compatibility |
| **Physical Buttons (EXTI0..3)** | `PD0`(81) `BTN_CONFIRM_N`, `PD1`(82) `BTN_REJECT_N`, `PD2`(83) `BTN_UP_N`, `PD3`(84) `BTN_DOWN_N` | Active-low, hardware RC (`10 kΩ / 100 nF`) debounce + ESD diodes |
| **3-Position Mode Switch (EXTI4..5)** | `PE4`(3) `MODE_SETUP_N`, `PE5`(4) `MODE_REC_N` | SP3T fail-safe active-low: `(1,1)=ENFORCING`, `(1,0)=SETUP`, `(0,1)=RECOVERY`, `(0,0)=FAULT_HALT` (tamper/short halts signing) |
| **Status LED & Buzzer (`TIM3`)** | `PC6`(63) `LED_GREEN` (`TIM3_CH1`), `PC7`(64) `LED_RED` (`TIM3_CH2`), `PC8`(65) `BUZZER_PWM` (`TIM3_CH3`) | AF2, active-high (NMOS drive on piezo buzzer) |
| **Telemetry & Bench UART** | `PA0`(22) `VIN_ADC_SENS` (`ADC1_INP16`), `PD8`(55) `USART3_TX` (AF7), `PD9`(56) `USART3_RX` (AF7) | Input voltage monitor (`100 kΩ / 10 kΩ`) & internal debug UART |

---

## 5. Measured Resource, Latency & Capacity Budget

All values below distinguish **Measured (verified in CI/local build & simulation)** from **Hardware Target Spec**.

### 5.1 Firmware Binary Footprint (`thumbv7em-none-eabihf --release`)

| Target Binary | Flash (`.vector_table`+`.text`+`.rodata`+`.data`) | Allocated Static RAM (incl. static heap pools & DMA rings) | Headroom | Source |
| :--- | :--- | :--- | :--- | :--- |
| `vls-hw-stm32h7` (Release, full secp256k1 tables) | **`2,045,480 B`** (`1,997.5 KiB` / `2,048 KiB` = `97.5%`, incl. full `1,088 KiB` secp256k1 tables) | **`770,996 B`** total static RAM (`770,972 B` = `752.9 KiB` / `1,024 KiB` main SRAM incl. `696 KiB` dual-pool heap + `24 B` `.bkpsram`) | Flash: `51,672 B` (`50.5 KiB`, QSPI NOR stages A/B OTA); SRAM: `271.1 KiB` | `sim/reports/latest_benchmark.json` (`rustc 1.100.1`, `arm-none-eabi-gcc 10.3.1`) |
| `vls-hw-qemu` (`selftest` / `uart_daemon`) | `2,093,084 B` (`selftest`) / `2,082,140 B` (`uart_daemon`) | `3,145,788 B` (`selftest`) / `3,014,716 B` (`uart_daemon`) total BSS+data (incl. `768 KiB` heap + `2.25 MiB` virtual FRAM/NOR backing) | Runs natively on QEMU `mps2-an500` (`4 MiB` Flash/RAM) | `sim/reports/latest_benchmark.json` |
| *Upstream `vls-signer-stm32` (Ref)* | *855–1,124 KiB (STM32F413, `secp-lowmemory` ON)* | *~320 KiB total RAM ceiling (OOM at ~100 channels)* | *Requires `secp-lowmemory`, `tracker_size_workaround`, `timeless_workaround`* | *Upstream `Cargo.toml`* |

### 5.2 Measured Signing Latency, Routing Throughput & Channel Capacity

All figures below are verbatim measured outputs from `sim/reports/latest_benchmark.json` (`6/6` suites `all_passed: true`, upstream VLS `fcdb7805bbdf5b4900ccee25ecb61dacafd2e5d4`, zero forbidden workarounds).

| Metric | Measured Value | Test Environment | Notes |
| :--- | :--- | :--- | :--- |
| Bare-Metal Cortex-M7 Boot & `HsmdInit` | Boot: **`218.2 ms`** (`218,156 µs`); `HsmdInit`: **`3.87 ms`** (`3,869 µs`) | QEMU `mps2-an500` (`cortex-m7`, 25 MHz emulated) | `MAX_REORG_SIZE = 100`, `alloc_failures = 0` |
| Bare-Metal Cortex-M7 ECDSA Heartbeat (Sign+Verify, x10) | **`min = 1.29 ms`**, **`avg = 2.80 ms`**, **`max = 15.64 ms`** | QEMU `mps2-an500` (`cortex-m7`, 25 MHz emulated) | Full secp256k1 tables (no `secp-lowmemory`) |
| Bare-Metal Cortex-M7 Commitment TX ECDSA Sign (x10) | **`avg = 17.53 ms`** (`commit_sign_avg_us = 17,534 µs`) | QEMU `mps2-an500` (`cortex-m7`, 25 MHz emulated) | ~88× faster than upstream `vls-signer-stm32` (`1,539 ms`) even at 25 MHz QEMU clock |
| Bare-Metal Noise XK + COBS-CRC32 Loopback & Live UART0 Daemon | Loopback: **`54.2 ms`** (`54,185 µs`); Live host `vls-hw-proxy --tcp-cobs` Ping to QEMU UART0: **`139.0 ms`** (`SAS=892876`) | QEMU `mps2-an500` + `vls-hw-proxy` | Full `Noise_XK_25519_ChaChaPoly_BLAKE2s` over COBS-CRC32 |
| 10-Channel Heap & Storage Telemetry | `heap_cur = 44,617 B`, `heap_peak = 58,317 B`, `fram_used = 18,398 B`, `nor_cold = 0 B` | QEMU `mps2-an500` (`selftest`) | `0` compactions |
| 50-Channel Heap & Storage Telemetry | `heap_cur = 198,682 B`, `heap_peak = 323,048 B`, `fram_used = 19,715 B`, `nor_cold = 25,223 B` | QEMU `mps2-an500` (`selftest`) | `2` encrypted NOR compactions |
| **100-Channel Heap & Storage Telemetry** | **`heap_cur = 390,366 B (381.2 KiB)`**, **`heap_peak = 633,272 B (618.4 KiB)`**, **`fram_used = 73,256 B`**, **`nor_cold = 49,475 B` (`495 B/ch`)** | QEMU `mps2-an500` (`selftest`) | Fits comfortably inside `696 KiB` STM32H7 heap & `128 KiB` FRAM (`7` compactions, `gen=113==se=113`) |
| Bare-Metal Rollback & Byte-Tearing Self-Tests | Strict **1-version rollback** (`stored_gen=113 < se=114`): **100% REJECTED & HALTED**; Tearing: **5/5 mid-commit cuts PASSED** | QEMU `mps2-an500` (`selftest`) | Verified on bare-metal `thumbv7em-none-eabihf` ELF |
| 120-Channel Host FRAM Hot Log & NOR Cold Spill | `max_fram_hot = 80,597 B` (< 128 KiB FRAM); `nor_cold_encrypted = 59,881 B` (**499 B/ch avg**, 10 compactions); host `live_heap = 532 KiB` / `peak_heap = 810 KiB` | `vls-hw-core/tests/ram_budget_test.rs` (`postcard`) | Real `vls-core` `v0.15.0-rc.1` channels (`18/18` workspace tests passing, `#![forbid(unsafe_code)]`) |
| **1,000-HTLC Routing Stress (Noise XK TCP, Linux)** | **`min = 0.661 ms`**, **`P50 = 0.890 ms`**, `P95 = 7.070 ms`, **`P99 = 15.671 ms`**, `max = 25.900 ms`, **`602.5 ops/s`**; Linux RSS **`18,532 -> 19,400 KB`** (`+868 KB`) | `sim_htlc_bench` + `vls-hw-emu` (WSL2 Linux release) | 1,000 BOLT #3 shachain HTLC updates (`fram=52,588/131,072 B`, `nor=13,062 B`, `44` compactions, `gen=se=2319`) |
| **100-Block Deep Reorg & `#597` Large Frame** | **100-block deep reorg** (`100 -> 0 -> 101`) **PASSED**; `#597` **`144,006 B`** (4,000 outpoints) reply **PASSED**; mutual & force-close **PASSED** | `sim_htlc_bench` (`MAX_REORG_SIZE = 100`) | Proves `tracker_size_workaround` disabled & `#597` `128 KiB` panic fixed |
| **Live 2-Node Core Lightning Regtest E2E** | **8/8 PASSED**: Noise XK TCP (`2.32 ms`) & COBS PTY (`0.51 ms`), 10 live HW-signed BOLT11 payments (`P50 = 2,170.43 ms` CLN end-to-end, `672` HW RPCs, `fram = 55,965 B`), mutual close + physical-Confirm on-chain sweep (2 confs), unilateral force-close (3 confs) + Schnorr heartbeat, live file-backed FRAM rollback (`212 < 227`) **HALTED** | `bitcoind v28.1.0 -regtest` + CLN `v25.02.2` + `vls-hw-proxy` + `vls-hw-emu` | Strict `enforce_balance = true` + real `vls-frontend` TXOO sync *(note: CLN `hsmd` wire v6 lacks `htlc_fulfilled(preimage)` for outbound pays under `enforce_balance = true`)* |
