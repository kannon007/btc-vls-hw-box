# Hardware Manufacturing, Deterministic Flashing & Operator Deployment Guide

This guide covers end-to-end fabrication of the **BTC VLS Hardware Box (Rev 1.0)** PCB and enclosure, reproducible firmware compilation and verification, initial hardware flashing, and Core Lightning (`CLN`) deployment with `vls-hw-proxy`.

---

## 1. SKU Variants (Single Shared 4-Layer PCB)

Both variants share the exact same 4-layer KiCad 8 PCB (`hardware/pcb/vls_hw_box.kicad_pcb`), BOM structure, and enclosure, differing only in whether the optional isolated USB-C data section is populated during SMT assembly:

| SKU | Host Comms Isolation | SKU Population Differences | Verified Unit BOM (`bom_jlcpcb.csv`) | Target Operator |
| :--- | :--- | :--- | :--- | :--- |
| **Standard Isolated-Ethernet SKU** | **1500 Vrms** isolated RJ45 Ethernet (`LAN8720AI` + `HR911105A`) | 150 PCB parts: `0 Ω` moat bypass jumpers `R36–R39` **populated**; `U7` (`ADuM3160BRWZ`), `U8` (`B0505S-1WR3`), `C38–C42`, `J5` **DNP** | **`$31.54`** PCBA + **`$4.15`** off-PCB (`ST7789` `$3.80` + `CR1220` `$0.35`) = **`$35.69`** | Dedicated rack/home CLN routing nodes on isolated management VLAN. |
| **Pro Dual-Isolated SKU** | **1500 Vrms** isolated Ethernet **+** **2500 Vrms** isolated USB-C serial (`ADuM3160BRWZ` + `B0505S-1WR3`) | 153 PCB parts: `U7`, `U8`, `C38–C42` **populated**; `R36–R39` & `J5` **DNP** (preserves full `>= 2.60 mm` 4-layer USB isolation moat) | **`$38.39`** PCBA (`+$6.84`) + **`$4.15`** off-PCB = **`$42.54`** | Operators needing direct isolated USB serial (`remote_hsmd_serial` compatible) or desktop recovery without Ethernet. |

---

## 2. PCB Fabrication & SMT Assembly (JLCPCB / EasyEDA Pro)

### 2.1 Manufacturing Artifacts

All files are generated from the open-source KiCad 8 design (`CERN-OHL-S v2`):
- **Gerbers & Excellon Drill:** `hardware/manufacturing/gerbers/` (11 Gerber layers + metric Excellon `vls_hw_box.drl` + `.gbrjob`) and pre-zipped `hardware/manufacturing/jlcpcb_gerbers.zip`
- **1-Click Per-SKU JLCPCB Packs (Recommended for Ordering):**
  - **Standard Isolated-Ethernet SKU:** `hardware/manufacturing/jlcpcb_standard_eth/` (`bom_jlcpcb_standard_eth.csv` 150 PCB parts / `$31.54`, `cpl_jlcpcb_standard_eth.csv` 147 SMD centroids, `ORDER_SETTINGS.txt`)
  - **Pro Dual-Isolated SKU:** `hardware/manufacturing/jlcpcb_pro_dual_iso/` (`bom_jlcpcb_pro_dual_iso.csv` 153 PCB parts / `$38.39`, `cpl_jlcpcb_pro_dual_iso.csv` 149 SMD centroids — **strictly excludes `R36–R39`**, `ORDER_SETTINGS.txt`)
- **Master JLCPCB BOM & CPL:** `hardware/manufacturing/bom_jlcpcb.csv` (69 lines, 100% live-verified LCSC `C`-numbers + Standard/Pro SKU quantity columns) and `hardware/manufacturing/cpl_jlcpcb.csv` (153 single-sided top-layer SMD centroids)
- **Visual Renders & ERC/DRC Verification:** `hardware/renders/` — high-contrast matte-emerald ENIG 2D renders (`schematic.{svg,png}`, `pcb_top.{svg,png}`, `pcb_bottom.{svg,png}`, `pcb_inner_planes.{svg,png}`, `enclosure_preview.png`) plus populated 3D studio renders ([`pcb_3d_top.png`](../hardware/renders/pcb_3d_top.png) and [`pcb_3d_bottom.png`](../hardware/renders/pcb_3d_bottom.png), **159/159** VRML 3D models attached). Verified via `kicad-cli 8.0.9` (**2,499 trace segments, 483 vias, 17 filled zones** incl. 8 `F.Cu` power pours) with **0 ERC errors/warnings** (`erc_report.json`) and **0 DRC errors/warnings/unconnected/schematic-parity issues** (`drc_report.json`)
- **EasyEDA Pro Import Guide:** `hardware/EASYEDA_IMPORT.md`

### 2.2 Mandatory PCB Fabrication Parameters

Configure the following exact parameters when uploading Gerbers to JLCPCB (or importing into EasyEDA Pro):

| Parameter | Required Setting | Rationale |
| :--- | :--- | :--- |
| **Layers** | **4 Layers** (`F.Cu / In1.Cu(GND) / In2.Cu(+3V3) / B.Cu`) | Mandatory for clean RMII/`100 Ω` ETH/`90 Ω` USB impedance control, solid GND plane, inner/bottom 3-layer `HR911105A` magnetics keepout (`In1.Cu/In2.Cu/B.Cu`), and full 4-layer `2.60 mm` USB isolation moat. |
| **Board Dimensions** | **`85.0 mm × 65.0 mm`** (2.0 mm corner radius, 4× M3 mounting holes) | Single-sided top SMT assembly (153 centroids); matched 1:1 to parametric enclosure CAD. |
| **PCB Thickness** | **1.60 mm nominal** (tolerance `±10%`, worst-case **`1.72 mm`**) | Enclosure verified at worst-case `85.10 × 65.10 × 1.72 mm` (`20/20` checks passed). |
| **Stackup** | **JLC04161H-7628** (Standard FR-4 TG155, 1.6 mm 4-layer) | Matches Rev 1.0 layout impedance and stackup specification. |
| **Surface Finish** | **ENIG (Electroless Nickel Immersion Gold)** recommended (LeadFree HASL acceptable) | Flat pads strongly recommended for LQFP-100 (`0.5 mm` pitch) and 0.5 mm pitch ST7789 FPC ZIF connector. |
| **Copper Weight** | 1 oz outer / 0.5 oz inner | Sufficient for 3.3V/5V rails and `LM5164` buck current. |

### 2.3 Critical Assembly Rules & Soldering Warnings

> **CRITICAL — ST7789 0.5 mm FPC/ZIF Connector Soldering Rule:**
> If hand-soldering or reworking the 0.5 mm pitch display ZIF/FPC connector or ribbon cable, **ALWAYS use a temperature-controlled bottom hot-plate (preheater) or fine-tip micro-soldering iron — NEVER use a top-down hot-air gun!** Direct hot-air blast warps and melts the thin LCP/nylon ZIF housing and Kapton FPC film, causing intermittent display lines or permanent connector delamination.

Additional hand-assembly & QC checkpoints:
1. **Isolation Moat Visual Inspection:** Verify zero solder bridges, stray flux bridges, or copper pours crossing the **inner/bottom 3-layer `HR911105A` magnetics copper-pour keepout** (`In1.Cu`, `In2.Cu`, `B.Cu`, `X=68.9–84.5 mm, Y=19.5–37.8 mm`, `1500 Vrms` internal magnetics bridged only by `C34` `1 nF / 2 kV` with `2.60 mm` pad gap) or the **full 4-layer `2.60 mm` 2500 Vrms USB isolation moat** (verified copper clearance `F.Cu=2.600 mm`, `In1.Cu=3.000 mm`, `In2.Cu=3.550 mm`, `B.Cu=3.000 mm`, straddled only by `U7` `ADuM3160BRWZ` & `U8` `B0505S-1WR3` on Pro SKU; confirm `R36–R39` are strictly DNP on Pro SKU).
2. **Power Front-End Bring-Up Check (Before Connecting MCU Rail):**
   - Apply bench-limited `12 V` (current limit `150 mA`) to the `J1` DC terminal (`6.0 V – 36.0 V` continuous operating range, UVLO hold-up to `4.5 V`).
   - Verify `Q1` (`FDD5614P` `-60 V` PMOS + `D2` `BZT52C12` `12 V` Zener Vgs clamp) passes forward voltage cleanly and blocks a brief reversed-polarity test (`-12 V` at `50 mA` current limit -> `0 V` downstream).
   - Verify `U1` (`LM5164DDAR`) `+5V_BUCK` rail (`4.992 V` nominal) and `U2` (`SY8089AAAC`) `+3V3` rail (`3.318 V` nominal) are within `±2%` with low ripple before installing the `CR1220` coin cell into `BT1`.
3. **USB-C Power-Only Check:** Confirm both `5.1 kΩ` CC1/CC2 pulldown resistors (`R30`, `R31`) are populated so USB-C PD chargers supply 5 V reliably, and verify `SS34` ORing diodes (`D3`, `D4`) prevent backfeeding DC input into USB-C VBUS.

---

## 3. Enclosure Fabrication & Worst-Case Tolerance Verification

The two-piece mechanical enclosure (`hardware/enclosure/vls_box_enclosure.scad`) is designed for FDM (PETG/ABS/ASA) or SLA/MJF 3D printing and CNC-machined aluminum variants.

- **Worst-Case Positive Tolerance Engineering:** Every PCB pocket, mounting rail, and standoff height is verified via `hardware/enclosure/verify_tolerances.py` against worst-case PCB fab positive tolerances:
  - **PCB Thickness:** `1.72 mm` (nominal `1.60 mm` + `+0.12 mm` fab tolerance)
  - **PCB Outline:** `+0.10 mm` expansion on X/Y edges
  - **Cutout Alignment:** Exact coordinate alignment verified against KiCad PCB footprints for the 2.0" ST7789 IPS bezel, 4 mechanical button plungers (`CONFIRM`, `REJECT`, `UP`, `DOWN`), 3-position physical mode slide switch (`ENFORCING`/`RECOVERY`/`SETUP`), RJ45 MagJack, DC input jack, and USB-C port.
- **Verified Clearance Audit Results (`hardware/enclosure/tolerance_audit_report.json`):** **20/20 PASS** for outer enclosure **`90.6 × 70.6 × 25.4 mm`** at worst-case PCB **`85.10 × 65.10 × 1.72 mm`**:
  - Inner pocket `85.80 × 65.80 mm` -> **`+0.35 mm/side`** X/Y clearance over worst-case `+0.10 mm` PCB.
  - Vertical PCB bay `1.90 mm` -> **`+0.18 mm`** Z margin over worst-case `1.72 mm` thickness (zero PCB crushing).
  - Under-PCB standoff height `4.00 mm` (`>= 3.5 mm` THT lead clearance); RJ45 MagJack Z headroom **`+1.58 mm`** under lid inner ceiling (`23.00 mm`).
  - **0.0000 mm** max coordinate error across 4× M3 mounting holes, DC/RJ45/USB-C/Mode-Switch edge cutouts (`>= +0.70 mm/side` margin), 4× tactile button plungers (`+0.30 mm` radial bore clearance, **`0.20 mm`** anti-rattle vertical free-play), 2.0" ST7789 bezel (`+0.40 mm/side` pocket margin), LED lightpipe, and buzzer grille.
  - Verified lid non-overlap clearances vs display retention frame: M3 bosses **`+3.90 mm`**, LED bore **`+3.80 mm`**, buzzer vent grille **`+2.70 mm`** (100% solid lid wall), button collars **`+2.00 mm`**; **zero external cutout** over internal SWD header `J5`.
  - Pre-exported watertight STL meshes (`Simple: yes`) in `hardware/enclosure/`: `bottom`, `lid`, `buttons`, and `assembly`.

### Printing & Assembly Notes
- Recommended FDM settings: `0.2 mm` layer height, `0.4 mm` nozzle, PETG or ASA (minimum 3 perimeters, 25% gyroid infill).
- Dry-fit the PCB into the bottom shell before installing M2.5/M3 fasteners; verify the 4 tactile button plungers actuate with crisp travel and zero binding, and confirm the 3-position mode switch slides cleanly across all three detents.

---

## 4. Deterministic Reproducible Firmware Build & Flashing

Operators **never need to trust precompiled binaries**. Anyone can reproduce the exact bit-for-bit STM32H743 firmware binary and verify its SHA-256 digest using `sim/reproducible/verify-reproducible.sh` (verified bit-for-bit in double-clean `local` mode, with a pinned `rust:1.88.0-bookworm` `Dockerfile` provided for containerized builds).

### 4.1 Reproducible Build & SHA-256 Verification

```bash
# Containerized deterministic build (pinned rust:1.88.0-bookworm Dockerfile)
./sim/reproducible/verify-reproducible.sh vls-hw-stm32h7 docker

# Or double-clean local toolchain verification (WSL2 / Linux — verified in CI/benchmarks)
./sim/reproducible/verify-reproducible.sh vls-hw-stm32h7 local
```

`verify-reproducible.sh` compiles `vls-hw-stm32h7` twice from clean target directories with fixed `SOURCE_DATE_EPOCH`, `--remap-path-prefix`, and locked `Cargo.lock`, asserts bit-for-bit identical `.elf` and `.bin` SHA-256 digests, and writes a JSON manifest (`sim/reports/reproducible/vls-hw-stm32h7.manifest.json`).

- **Verified Deterministic Output (`local` mode, `rustc 1.100.1` + `arm-none-eabi-gcc 10.3.1`):**
  - `.elf` SHA-256: `f9ab5beb18d1dd821914187c9400ca5acb7cddd36f1ba6dd6a0ef3ddd9eba2ce`
  - `.bin` SHA-256: `ac4be2c0fb28c0363440058792b3e64c50048185fd8a63ac154456b8311438d9` (`2,045,480 B`)
  - Verify locally with operator CLI (`MATCH_OK`):
    ```bash
    vls-hw-ctl verify-fw \
      --bin firmware/vls-hw-stm32h7/target/thumbv7em-none-eabihf/release/vls-hw-stm32h7.bin \
      --manifest sim/reports/reproducible/vls-hw-stm32h7.manifest.json
    ```

### 4.2 Initial Hardware Flashing (Internal SWD Header)

1. Open the enclosure to access the internal 6-pin SWD header (`SWDIO`, `SWCLK`, `NRST`, `GND`, `3V3` sense).
2. Connect an ST-Link V2/V3 or CMSIS-DAP probe (ensure host is offline/trusted during initial provisioning).
3. Flash the verified binary using `probe-rs`:

```bash
probe-rs download --chip STM32H743VITx --binary-format bin --base-address 0x08000000 \
  target/thumbv7em-none-eabihf/release/vls-hw-stm32h7.bin
probe-rs verify --chip STM32H743VITx --binary-format bin --base-address 0x08000000 \
  target/thumbv7em-none-eabihf/release/vls-hw-stm32h7.bin
```

4. **Production Hardening (Optional — Read Carefully Before Locking):**
   - After verifying boot, ST7789 display output, FRAM/ATECC608B self-test, and Ethernet/USB connectivity, enable STM32H7 **RDP Level 1** (prevents SWD Flash readout while allowing full-chip mass erase for recovery) via `STM32_Programmer_CLI`.
   - *Warning:* Only enable **RDP Level 2** if you intend to permanently disable SWD debugging forever (irreversible).
5. Bolt the enclosure closed and apply tamper-evident tape over fastener seams if deployed in a colocation facility.

---

## 5. First-Time Provisioning & CLN `vls-hw-proxy` Deployment

### 5.1 Hardware Provisioning (`SETUP` Mode)

1. Slide the physical 3-position mode switch to **`SETUP`**.
2. Power on the device (`6.0 V – 36.0 V` DC or USB-C 5 V). The ST7789 display guides you through:
   - Hardware TRNG entropy collection + 24-word BIP-39 mnemonic generation (write down offline on steel backup — **never** photograph or enter on an internet-connected host).
   - `ATECC608B` root secret wrapping and monotonic counter initialization.
   - Setting VBAT RTC clock time (cross-checked against chain-tip floor).
   - Configuring initial `SimplePolicy` limits (hourly/daily velocity cap, max feerate, TXOO oracle public key, and cold-storage sweep allowlist addresses).
3. Pair the host's Noise XK static public key using `vls-hw-ctl` (generating `/etc/vls-hw-proxy/pairing.json` and verifying the 6-digit SAS code on the ST7789 screen):

```bash
# Generate host Noise XK static keypair & pairing bundle using the device's displayed X25519 pubkey
vls-hw-ctl pair \
  --device-pubkey <DEVICE_STATIC_X25519_PUBKEY_64HEX> \
  --output /etc/vls-hw-proxy/pairing.json

# Verify live Noise XK Ping & 6-digit SAS match on the ST7789 screen, then press CONFIRM
# (STM32H743 Ethernet firmware listens on TCP port 7700; default static IP: 192.168.77.2:7700)
vls-hw-proxy --test-ping \
  --tcp <BOX_LAN_IP>:7700 \
  --pairing /etc/vls-hw-proxy/pairing.json
```

4. Slide the physical mode switch firmly to **`ENFORCING`**. Policy mutations and re-pairing are now hardware-locked.

### 5.2 Core Lightning (`CLN`) Integration via `vls-hw-proxy`

`vls-hw-proxy` is a drop-in `hsmd` replacement for Core Lightning (`lightningd`), incorporating fixes for upstream `#575` (`clap` v4 `get_flag("version")`) and `#597`/`#596` (1 MiB bounded reply frames).

1. Build `vls-hw-proxy` and `vls-hw-ctl` on the CLN host:
   ```bash
   cargo build --release --manifest-path bridge/Cargo.toml --bin vls-hw-proxy --bin vls-hw-ctl
   ```
2. Configure `lightningd` (`~/.lightning/config` or `/etc/cln/config`) to launch `vls-hw-proxy` as its subdaemon:
   ```ini
   # Point Core Lightning to vls-hw-proxy instead of default hot lightning_hsmd
   subdaemon=hsmd:/usr/local/bin/vls-hw-proxy
   ```
3. Export `vls-hw-proxy` environment variables in your `lightningd` systemd unit or launcher script:
   ```bash
   # Primary Isolated Ethernet Noise XK mode (default static IP: 192.168.77.2:7700)
   export VLS_HW_TCP="<BOX_LAN_IP>:7700"
   export VLS_HW_PAIRING="/etc/vls-hw-proxy/pairing.json"
   export BITCOIND_RPC_URL="http://<RPC_USER>:<RPC_PASS>@127.0.0.1:8332"
   export TXOO_SOURCE_URL="<INDEPENDENT_TXOO_ORACLE_URL>"
   export VLS_NETWORK="bitcoin"
   export VLS_CLN_VERSION="v25.02.2"
   ```
   *(For Pro Dual-Isolated SKU over USB-C serial, set `VLS_SERIAL_PORT="/dev/ttyACM0"` instead of `VLS_HW_TCP`; for QEMU/Renode UART bench testing, use `VLS_HW_TCP_COBS="127.0.0.1:7701"`.)*
4. Verify live health, `TipInfo`, and cryptographically signed Schnorr `SignedHeartbeat`:
   ```bash
   vls-hw-ctl health --tcp "<BOX_LAN_IP>:7700" --pairing /etc/vls-hw-proxy/pairing.json
   ```

### 5.3 Emergency Recovery (`RECOVERY` Mode)

If the CLN host suffers catastrophic disk loss or the device flags an anti-rollback halt:
1. Slide the physical mode switch to **`RECOVERY`**.
2. Run a non-broadcasting dry-run verification via `vls-hw-ctl` and inspect the destination address and amount directly on the ST7789 screen before physically pressing `CONFIRM`:
   ```bash
   vls-hw-ctl recovery-dry-run \
     --dest <COLD_STORAGE_BTC_ADDRESS> \
     --amount-sats <SWEEP_AMOUNT_SATS> \
     --network bitcoin
   ```
3. Never leave the physical mode switch in `SETUP` or `RECOVERY` during normal 24/7 routing operation.
