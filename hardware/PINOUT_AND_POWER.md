# BTC VLS Hardware Box (Rev 1.0) — Canonical Pinout, Power & Isolation Contract

> **Status**: Locked Rev 1.0 Hardware ↔ Firmware Interface Contract  
> **Target MCU**: `STM32H743VIT6` (LQFP-100, 14×14 mm, Cortex-M7 @ 480 MHz, 2 MB ECC Flash, 1 MB SRAM, TRNG, RMII MAC, USB OTG FS, VBAT RTC)  
> **Verification Source**: Programmatically verified 100% pin-for-pin and Alternate Function (AF) against STMicroelectronics official **DS12110** / STM32CubeMX `STM32H743VITx` LQFP-100 pin database — **zero pin conflicts, zero AF collisions, unique EXTI0..5 lines for all physical UI inputs**.

---

## 1. Master STM32H743VIT6 (LQFP-100) Pinout Contract

Every signal below MUST match `hardware/pcb/vls_hw_box.kicad_sch` and `firmware/vls-hw-stm32h7/src/board.rs` pin-for-pin.

### 1.1 Power, Reset, Boot, Clocks & Debug

| LQFP-100 Pin | STM32 Pin | Net Name | Electrical / Hardware Requirement |
|---:|---|---|---|
| 6 | `VBAT` | `VBAT` | CR1220 coin cell (`BT1`) ORed with `+3V3` via `BAT54C` (`D5`) + `100nF` decoupling (`C11`) |
| 10, 26, 49, 74, 99 | `VSS` | `GND` | Direct vias to solid Layer-2 `GND` plane |
| 11, 27, 50, 75, 100 | `VDD` | `+3V3` | Dedicated `100nF` 0402 decoupling cap per pin + `4.7uF` bulk; Pin 75 also supplies internal USB FS PHY on LQFP-100 |
| 19 | `VSSA` | `GND` | Star-coupled to `GND` plane under analog domain |
| 20 | `VREF+` | `+3V3A` | Tied to `+3V3A` with `1uF` + `100nF` local decoupling |
| 21 | `VDDA` | `+3V3A` | LC-filtered from `+3V3` via `600Ω@100MHz` ferrite bead (`FB1`, `BLM18AG601SN1D`) + `1uF` + `100nF` |
| 48 | `VCAP` | `VCAP1` | **Mandatory `2.2uF` low-ESR X5R/X7R** (`C14`) directly to Pin 49 `VSS` (per ST DS12110 & AN4938; total `C_VCAP = 4.4uF`) |
| 73 | `VCAP` | `VCAP2` | **Mandatory `2.2uF` low-ESR X5R/X7R** (`C15`) directly to Pin 74 `VSS` |
| 12 | `PH0` | `HSE_IN` | `25.000 MHz` crystal (`Y1`, SMD3225, `18pF` CL, `±10ppm`) + `22pF` C0G load cap |
| 13 | `PH1` | `HSE_OUT` | `25.000 MHz` crystal (`Y1`) + `22pF` C0G load cap |
| 8 | `PC14` | `LSE_IN` | `32.768 kHz` crystal (`Y2`, SMD3215, `12.5pF` CL, `±20ppm`) + `18pF` C0G load cap (VBAT RTC) |
| 9 | `PC15` | `LSE_OUT` | `32.768 kHz` crystal (`Y2`) + `18pF` C0G load cap |
| 14 | `NRST` | `NRST` | `10kΩ` pull-up to `+3V3`, `100nF` to `GND`, routed to internal 6-pin SWD header (`J5`) |
| 94 | `BOOT0` | `BOOT0` | `10kΩ` pull-down (`R51`) to `GND` (normal Flash boot; factory flashing & recovery via internal DNP SWD header `J5`) |
| 72 | `PA13` | `SWDIO` | Internal unpopulated 6-pin SWD header (`J5`), AF0 |
| 76 | `PA14` | `SWCLK` | Internal unpopulated 6-pin SWD header (`J5`), AF0 |

> **Tamper & Readout-Protection Note (`J5`)**: The 6-pin SWD header (`J5`: `1:+3V3, 2:SWDIO, 3:GND, 4:SWCLK, 5:NRST, 6:DBG_TX`) is **internal-only and unpopulated (DNP) in production**, hidden inside the sealed enclosure. Production firmware enables STM32H7 **RDP Level 2** (or Level 1 during field pilot) after deterministic hash verification.

---

### 1.2 Primary Host Interface — Isolated 10/100 Ethernet RMII (`LAN8720AI-CP-TR` + `HR911105A`)

| LQFP-100 Pin | STM32 Pin | AF | Net Name | LAN8720A Pin | Hardware Notes |
|---:|---|---|---|---|---|
| 23 | `PA1` | `AF11` | `ETH_RMII_REF_CLK` | Pin 14 (`nINT/REFCLKO`) | `50 MHz` clock output from PHY via `33Ω` series resistor (`R14`) |
| 24 | `PA2` | `AF11` | `ETH_MDIO` | Pin 12 (`MDIO`) | `1.5kΩ` pull-up (`R15`) to `+3V3` |
| 16 | `PC1` | `AF11` | `ETH_MDC` | Pin 13 (`MDC`) | Direct push-pull clock from MAC |
| 31 | `PA7` | `AF11` | `ETH_RMII_CRS_DV` | Pin 11 (`CRS_DV/MODE2`) | `33Ω` series damping (`R16`); internal pull-up (`MODE2=1`) |
| 32 | `PC4` | `AF11` | `ETH_RMII_RXD0` | Pin 8 (`RXD0/MODE0`) | `33Ω` series damping (`R17`); internal pull-up (`MODE0=1`) |
| 33 | `PC5` | `AF11` | `ETH_RMII_RXD1` | Pin 7 (`RXD1/MODE1`) | `33Ω` series damping (`R18`); internal pull-up (`MODE1=1`) |
| 47 | `PB11` | `AF11` | `ETH_RMII_TX_EN` | Pin 16 (`TXEN`) | `33Ω` series damping (`R19`) |
| 51 | `PB12` | `AF11` | `ETH_RMII_TXD0` | Pin 17 (`TXD0`) | `33Ω` series damping (`R20`) |
| 52 | `PB13` | `AF11` | `ETH_RMII_TXD1` | Pin 18 (`TXD1`) | `33Ω` series damping (`R21`) |
| 46 | `PB10` | `GPIO_OUT` | `ETH_PHY_NRST` | Pin 15 (`nRST`) | Active-low hardware reset; `10kΩ` pull-up + `100nF` POR delay |

**LAN8720A Hardware Strapping & Support Components**:
- **Clocking (`nINTSEL = 0`)**: Dedicated `25.000 MHz` crystal (`Y3`, `SMD3225`, `18pF`) on `XTAL1/XTAL2` (Pins 5/4) with `22pF` C0G load caps. `LED2/nINTSEL` (Pin 2) drives the yellow RJ45 LED active-high through `330Ω` to `GND` + `10kΩ` pull-down so `nINTSEL = 0` at reset (**REF_CLK Out Mode** -> 50 MHz generated on Pin 14).
- **Internal 1.2V Regulator (`REGOFF = 0`)**: `LED1/REGOFF` (Pin 3) drives the green RJ45 LED active-high through `330Ω` to `GND` + `10kΩ` pull-down so `REGOFF = 0` (internal 1.2V LDO enabled). `VDDCR` (Pin 6) decoupled with `1uF` + `100nF` directly to `GND`.
- **PHY Address (`PHYAD0 = 0`)**: `RXER/PHYAD0` (Pin 10) pulled low via `10kΩ` to `GND` -> **MDIO PHY Address = `0`**.
- **Analog Bias (`RBIAS`)**: `12.1 kΩ ±1%` precision resistor (`R22`, `C132157`) from Pin 24 to `GND`.
- **MDI Termination & Magnetics (`HR911105A`, `1500 Vrms` isolation)**: `TXP/TXN/RXP/RXN` (Pins 21/20/23/22) routed as `100Ω` differential pairs with four `49.9 Ω ±1%` pull-up resistors (`R23–R26`) to `+3V3` and `100nF` AC bypass caps on center taps (`TCT`, `RCT`). `HR911105A` integrates 1:1 magnetics + Bob Smith termination to Pin 8 (`CHS_GND`), bridged across the **Ethernet isolation moat** via `1nF 2kV` 1206 ceramic capacitor (`C34`, `C9196`) + `1MΩ` bleed resistor (or `75Ω` external Bob Smith tap per layout). **Strict copper keepout across all 4 layers under the HR911105A magnetics and isolation moat.**

---

### 1.3 Anti-Rollback Storage & Secure Element (`SPI1`, `QUADSPI`, `I2C1`)

| Subsystem | LQFP-100 Pin | STM32 Pin | AF / Mode | Net Name | Device Pin & Pull-ups |
|---|---:|---|---|---|---|
| **SPI1 FRAM** (`FM25V10-GTR`, 1Mbit / 128KB, 40MHz) | 89 | `PB3` | `AF5` (`SPI1_SCK`) | `FRAM_SCK` | U3 Pin 6 (`SCK`) |
| | 90 | `PB4` | `AF5` (`SPI1_MISO`) | `FRAM_MISO` | U3 Pin 2 (`SO`) |
| | 91 | `PB5` | `AF5` (`SPI1_MOSI`) | `FRAM_MOSI` | U3 Pin 5 (`SI`) |
| | 87 | `PD6` | `GPIO_OUT` | `FRAM_CS_N` | U3 Pin 1 (`CS#`), `10kΩ` external pull-up to `+3V3` |
| *(FRAM control)* | — | — | — | `+3V3` | U3 Pin 3 (`WP#`) & Pin 7 (`HOLD#`) each pulled up via `10kΩ` to `+3V3` |
| **QSPI NOR** (`W25Q64JVSSIQ`, 64Mbit / 8MB, Bank 1) | 36 | `PB2` | `AF9` (`QUADSPI_CLK`) | `QSPI_CLK` | U4 Pin 6 (`CLK`) |
| | 92 | `PB6` | `AF10` (`QUADSPI_BK1_NCS`) | `QSPI_NCS` | U4 Pin 1 (`CS#`), `10kΩ` external pull-up to `+3V3` |
| | 58 | `PD11` | `AF9` (`QUADSPI_BK1_IO0`) | `QSPI_IO0` | U4 Pin 5 (`DI/IO0`) |
| | 59 | `PD12` | `AF9` (`QUADSPI_BK1_IO1`) | `QSPI_IO1` | U4 Pin 2 (`DO/IO1`) |
| | 1 | `PE2` | `AF9` (`QUADSPI_BK1_IO2`) | `QSPI_IO2` | U4 Pin 3 (`WP#/IO2`) |
| | 60 | `PD13` | `AF9` (`QUADSPI_BK1_IO3`) | `QSPI_IO3` | U4 Pin 7 (`HOLD#/IO3`) |
| **I2C1 SE** (`ATECC608B-SSHDA-T`, addr `0x60`, 400kHz) | 95 | `PB8` | `AF4` (`I2C1_SCL`, OD) | `SE_I2C_SCL` | U5 Pin 6 (`SCL`), `4.7kΩ` pull-up to `+3V3` |
| | 96 | `PB9` | `AF4` (`I2C1_SDA`, OD) | `SE_I2C_SDA` | U5 Pin 5 (`SDA`), `4.7kΩ` pull-up to `+3V3` |

> **Future `TROPIC01` Open-Silicon Secure Element Migration Note (Rev 2.0 Roadmap)**: `ATECC608B-SSHDA-T` (U5, SOIC-8) is populated in Rev 1.0 for immediate JLCPCB SMT availability (`C1518769`). Unassigned STM32H743 pins **`PC10` (Pin 78, `SPI3_SCK` AF6), `PC11` (Pin 79, `SPI3_MISO` AF6), `PC12` (Pin 80, `SPI3_MOSI` AF6), and `PA15` (Pin 77, `SPI3_NSS`)** are intentionally kept free and documented on the schematic/silkscreen for drop-in Rev 2.0 migration to Tropic Square **`TROPIC01`** (QFN-32 SPI open-source verifiable secure element) without changing any existing peripheral pins.

---

### 1.4 Physical UI — 2.0" ST7789 IPS TFT (`SPI4`), 4 Buttons, Mode Switch, Bi-Color LED & Buzzer (NO Touchscreen)

| Subsystem | LQFP-100 Pin | STM32 Pin | AF / Mode | Net Name | Hardware Notes |
|---|---:|---|---|---|---|
| **ST7789 TFT** (`J4`, 12-pin 0.5mm FPC ZIF) | 42 | `PE12` | `AF5` (`SPI4_SCK`) | `LCD_SCK` | Display SPI clock (up to 40 MHz) |
| | 43 | `PE13` | `AF5` (`SPI4_MISO`) | `LCD_MISO` | Optional readback / panel ID (FPC pin 11) |
| | 44 | `PE14` | `AF5` (`SPI4_MOSI`) | `LCD_MOSI` | Display SPI MOSI (`SDA`) |
| | 41 | `PE11` | `GPIO_OUT` | `LCD_CS_N` | Active-low chip select, `10kΩ` pull-up |
| | 40 | `PE10` | `GPIO_OUT` | `LCD_DC` | Data (`1`) / Command (`0`) |
| | 38 | `PE8` | `GPIO_OUT` | `LCD_RST_N` | Active-low display reset |
| | 39 | `PE9` | `AF1` (`TIM1_CH1`) | `LCD_BL_PWM` | Drives `2N7002K` (`Q3`) low-side backlight switch; `10kΩ` pull-down = OFF at boot |
| **4 Mechanical Buttons** (Unique EXTI0..3) | 81 | `PD0` | `GPIO_IN` (`EXTI0`) | `BTN_CONFIRM_N` | Active-low `SW1`; `10kΩ` PU + `10kΩ`/`100nF` RC debounce (`τ=1ms`) + `SRV05-4` ESD (`D8`) |
| | 82 | `PD1` | `GPIO_IN` (`EXTI1`) | `BTN_REJECT_N` | Active-low `SW2`; `10kΩ` PU + `10kΩ`/`100nF` RC debounce + `SRV05-4` ESD (`D8`) |
| | 83 | `PD2` | `GPIO_IN` (`EXTI2`) | `BTN_UP_N` | Active-low `SW3`; `10kΩ` PU + `10kΩ`/`100nF` RC debounce + `SRV05-4` ESD (`D8`) |
| | 84 | `PD3` | `GPIO_IN` (`EXTI3`) | `BTN_DOWN_N` | Active-low `SW4`; `10kΩ` PU + `10kΩ`/`100nF` RC debounce + `SRV05-4` ESD (`D8`) |
| **3-Pos Hardware Mode Switch** (`SW5`, `SS13D07VG4`, EXTI4..5) | 3 | `PE4` | `GPIO_IN` (`EXTI4`) | `MODE_SETUP_N` | Active-low when switch is in center `SETUP` position (`10kΩ` PU + `100nF`) |
| | 4 | `PE5` | `GPIO_IN` (`EXTI5`) | `MODE_REC_N` | Active-low when switch is in right `RECOVERY` position (`10kΩ` PU + `100nF`) |
| **Indicators & Alarm** (`TIM3`) | 63 | `PC6` | `AF2` (`TIM3_CH1`) | `LED_GREEN` | Active-high -> `330Ω` -> Bi-color LED (`D9`) Green anode |
| | 64 | `PC7` | `AF2` (`TIM3_CH2`) | `LED_RED` | Active-high -> `330Ω` -> Bi-color LED (`D9`) Red anode |
| | 65 | `PC8` | `AF2` (`TIM3_CH3`) | `BUZZER_PWM` | Drives `2N7002K` (`Q2`) gate (`10kΩ` PD) -> passive SMD buzzer `MLT-7525` (`BZ1`, 2.7 kHz) |

#### Fail-Safe Hardware Mode Switch Truth Table (`SW5`, SP3T Break-Before-Make)

| Physical Position | `MODE_REC_N` (`PE5`) | `MODE_SETUP_N` (`PE4`) | Firmware Mode | Security Rationale |
|---|---:|---:|---|---|
| **Left: ENFORCING** | `1` (High) | `1` (High) | **`ENFORCING`** | **Fail-safe default**: an open/broken switch trace stays locked in strict Enforcing mode and can NEVER silently unlock Setup or Recovery. |
| **Center: SETUP** | `1` (High) | `0` (Low) | **`SETUP`** | Provisioning, Noise XK pairing, policy allowlist editing (still requires physical `CONFIRM`). |
| **Right: RECOVERY** | `0` (Low) | `1` (High) | **`RECOVERY`** | Emergency sweep / seed backup verification (requires explicit multi-step physical confirmation). |
| **Invalid / Short** | `0` (Low) | `0` (Low) | **`FAULT_HALT`** | Impossible on healthy break-before-make SP3T switch -> indicates hardware short/tamper; firmware immediately halts all signing and sounds alarm! |

> **MANDATORY FPC ASSEMBLY WARNING (`J4`, `AFC01-S12FCA-00` 0.5mm 12-pin ZIF)**:  
> **Use BOTTOM HOT-PLATE reflow ONLY when hand-soldering or reworking the 0.5 mm FPC ZIF connector (`J4`) — NEVER use a top hot-air gun!** Direct top hot air melts the LCP/PA9T actuator latch and warps the 0.5 mm contact pitch. For JLCPCB PCBA, standard lead-free oven reflow handles `J4` cleanly.

---

### 1.5 Secondary Host Interface — Optional Galvanically Isolated USB-C (`USB_OTG_FS`) & Telemetry

| Subsystem | LQFP-100 Pin | STM32 Pin | AF / Mode | Net Name | Hardware Notes |
|---|---:|---|---|---|---|
| **USB OTG FS** (`J2`, `TYPE-C-31-M-12`) | 70 | `PA11` | `AF10` (`USB_OTG_FS_DM`) | `USB_FS_DM` | `22Ω` series (`R34`) -> `ADuM3160` Pin 11 (`DD-`) [or DNP bypass `R39`; on Standard SKU populate `R32/R33 = 0Ω` so total series termination is `22Ω`, or `22Ω` on Pro SKU for `ADuM3160` downstream termination] |
| | 71 | `PA12` | `AF10` (`USB_OTG_FS_DP`) | `USB_FS_DP` | `22Ω` series (`R35`) -> `ADuM3160` Pin 10 (`DD+`) [or DNP bypass `R38`; see `R32/R33` SKU note above] |
| | 68 | `PA9` | `GPIO_IN` / `VBUS` | `USB_VBUS_SENS` | `10kΩ`/`10kΩ` voltage divider from local `+5V_USB_LOCAL` (`2.5V` max; firmware configures OTG FS with `novbussens` + GPIO detect so both Standard & Pro Isolated SKUs enumerate cleanly!) |
| **Supply Telemetry** | 22 | `PA0` | `ADC1_INP16` | `VIN_ADC_SENS` | `100kΩ`/`10kΩ` divider (`1/11` ratio: `36V` -> `3.27V`) + `100nF` filter cap (`C12`) |
| **Internal Bench UART** | 55 | `PD8` | `AF7` (`USART3_TX`) | `DBG_UART_TX` | Routed to internal SWD/debug header `J5` Pin 6 (`115200 8N1`) |
| | 56 | `PD9` | `AF7` (`USART3_RX`) | `DBG_UART_RX` | Internal test point `TP1` |

---

## 2. Mandatory Power & Protection Architecture ("4-Stage Iron Law")

### 2.1 Wide-Input DC Front-End (`J1`: `WJ15EDGRC-3.81-02P-14-00A`, LCSC `C8387`, PCB-Mount Right-Angle 3.81 mm Header, 300 V / 8 A)

Operating input specification: **`6.0 V – 36.0 V DC`** continuous (`LM5164DDAR` official operating range `6 V – 100 V`; hold-up/UVLO falling down to `4.5 V`; recommended 24/7 node supply: `12 V` or `24 V` DC adapter; `5 V` bench power supplied via USB-C `J2`).

All four protection stages are strictly enforced in series before the main Buck converter:

1. **Stage 1 — Overcurrent Resettable Fuse (`F1`)**: `1812L110/48QR` (LCSC `C19723490`), **1.1 A hold / 2.2 A trip, 48 V rated** SMD 1812 PPTC (strictly exceeds 36 V DC maximum).
2. **Stage 2 — Transient Surge Suppression (`D1`)**: `SMBJ36A` (LCSC `C19077588`), **36 V standoff, 600 W peak pulse, 58.1 V max clamping** unidirectional TVS diode (DO-214AA/SMB) placed immediately after `F1` to `GND`.
3. **Stage 3 — Reverse-Polarity Protection PMOS + Gate Zener Clamp (`Q1`, `D2`, `R1`, `R2`)**:
   - **Critical Engineering Safety Upgrade**: While `AO4407A` is a popular 30 V reverse-polarity PMOS, its `-30 V` $V_{DS(\max)}$ is **insufficient for a 36 V DC input / 58.1 V `SMBJ36A` clamping event**. We therefore specify **`FDD5614P`** (LCSC `C236892`, TO-252 DPAK, **`-60 V` $V_{DS}$**, `-15 A @ 25°C`, `130 mΩ @ -4.5 V`, $V_{GS(\max)} = \pm 20\text{ V}$) so the transistor safely withstands both `-36 V` reverse wiring AND `58.1 V` TVS clamping!
   - **Mandatory Gate Protection Clamp**: `BZT52C12` **12 V Zener diode (`D2`, LCSC `C2932744`)** connected cathode-to-Source / anode-to-Gate in parallel with `100 kΩ` pull-up resistor (`R1`), plus a `100 kΩ` current-limiting bias resistor (`R2`) from Gate to `GND`. Across the entire `4.5 V – 36 V` range (and up to `58 V` transients), $|V_{GS}|$ is strictly clamped to **`≤ 12.7 V`** (well below the `±20 V` maximum rating) with `< 0.45 mA` Zener current at 36 V.
4. **Stage 4 — Wide-Voltage Synchronous Buck (`U1`: `LM5164DDAR`, LCSC `C477928`, 100 V / 1 A)**:
   - Input decoupling: `4.7 µF / 50 V` 1206 X7R (`C1`, `C29823`) + `100 nF / 100 V` 0603 (`C2`, `C5137616`).
   - Switching frequency (`R_ON = R3 = 45.3 kΩ`, `C137977`): $f_{SW} = \frac{5.0\text{ V} \times 2500}{45.3\text{ k}\Omega} \approx 276\text{ kHz}$ ($t_{ON,\min} = 503\text{ ns} \gg 50\text{ ns}$ at 36 V).
   - Output voltage (`R_FB_TOP = 316 kΩ` `C25777`, `R_FB_BOT = 100 kΩ` `C2906859`): $V_{OUT} = 1.2\text{ V} \times (1 + 316/100) = \mathbf{4.992\text{ V}}$ (`+5V_BUCK`).
   - Inductor: `SWPA6045S470MT` (`L1`, `47 µH`, `1.2 A` Isat, `C36414`); Bootstrap cap: `2.2 nF / 50 V` (`C3`, `C1531`); Output cap: `2× 22 µF / 10 V` 0805 (`C4, C5`, `C380338`).

### 2.2 Dual-Source Power ORing, 3.3 V Rail, `VDDA` Filter & `VBAT` RTC Domain

- **USB-C Secondary 5 V Input (`J2`, `TYPE-C-31-M-12`, `C165948`)**:
  - Dual dedicated **`5.1 kΩ ±1%`** CC1/CC2 pull-down resistors (`R30, R31`, `C2906874`) to `GND_USB_ISO` for standard 5 V USB-C sink negotiation.
  - USB input protection: `500 mA` PPTC fuse (`F2`, `1206L050/33NR`, `C19193043`) + `SMF5.0A` TVS (`D6`, `C2857263`) + `USBLC6-2SC6` (`D7`, `C2827654`) ESD protection on `D+/D-`.
- **Reverse-Current-Blocking Power ORing (`D3`, `D4`)**:
  - Two **`SS34` (40 V / 3 A Schottky, LCSC `C8678`)** ORing diodes merge `+5V_BUCK` (`D3`) and `+5V_USB_LOCAL` (`D4`) into `+5V_SYS`, strictly preventing backfeed between the DC Buck regulator and the USB-C host port!
- **3.3 V Synchronous Buck (`U2`: `SY8089AAAC`, LCSC `C78988`, 2 A, >92% eff.)**:
  - Converts `+5V_SYS` (`3.8 V – 5.5 V`) cleanly to **`+3V3`** (`R_TOP = 453 kΩ` `C47120275`, `R_BOT = 100 kΩ` `C2906859` -> $V_{OUT} = 0.6 \times 5.53 = \mathbf{3.318\text{ V}}$) with `4.7 µH` shielded inductor (`L2`, `FNR4030S4R7MT`, `C167874`) and `2× 22 µF` output caps (`C7, C8`). Total system load (`~260–340 mA @ 3.3 V`, `< 1.15 W`) dissipates `< 90 mW` in `U2` for cool 24/7 sealed-enclosure operation!
- **Analog `VDDA` Domain (`+3V3A`)**: Isolated from digital `+3V3` via `BLM18AG601SN1D` (`FB1`, `600 Ω @ 100 MHz`, `C19330`) + `1 µF` + `100 nF`.
- **VBAT RTC Backup (`BT1` + `D5`)**: `CR1220` SMD coin-cell holder (`BT1`, `XDCR-1220-006`, `C7498147`) ORed with `+3V3` through dual common-cathode Schottky **`BAT54C`** (`D5`, `C916424`), guaranteeing uninterrupted hardware RTC monotonic clock during power outages (`> 5 years` backup life at `< 1 µA` STM32H7 VBAT draw).

---

## 3. Two Assembly SKUs on One PCB (Standard Isolated-Ethernet vs. Pro Dual-Isolated)

| Feature | **SKU-A: Standard Isolated-Ethernet** (Default) | **SKU-B: Pro Dual-Isolated (ETH + USB-C)** |
|---|---|---|
| **Ethernet Isolation (`HR911105A` + `LAN8720AI`)** | Populated (`1500 Vrms` magnetic moat on all 4 layers) | Populated (`1500 Vrms` magnetic moat on all 4 layers) |
| **USB Digital Isolator (`U7`: `ADuM3160BRWZ`)** | **DNP** (not populated) | **Populated** (`2500 Vrms`, 12 Mbps Full-Speed, SOIC-16W) |
| **Isolated 5V DC-DC (`U8`: `B0505S-1WR3`)** | **DNP** (not populated) | **Populated** (`1500–3000 VDC` SIP-4, 1 W desktop USB recovery; drop-in compatible with `B0505S-2WR3` 2 W) |
| **Moat Bypass Jumpers (`R36–R39`, `0Ω` 1206)** | **Populated** (bridges `VBUS`, `GND`, `D+`, `D-` cleanly) | **DNP** (preserves full **≥ 2.5 mm** isolation moat across all 4 layers!) |
| **Primary 24/7 Power** | Wide DC `6–36 V` OR USB-C `5 V` | Wide DC `6–36 V` (24/7 full load) OR Isolated USB-C `5 V` (desktop recovery, PHY sleep `< 0.8 W`) |

---

## 4. 4-Layer PCB Stackup & Physical Dimensions

- **Board Dimensions**: **`85.0 mm × 65.0 mm`** (4× M3 mounting holes at `(4.0, 4.0)`, `(81.0, 4.0)`, `(4.0, 61.0)`, `(81.0, 61.0)` with 6.0 mm keepout pads; corner radius `2.0 mm`; single-sided top SMT assembly with 153 SMD placements).
- **Stackup (JLCPCB JLC04161H-7628, 1.60 mm nominal / `1.72 mm` worst-case max)**:
  - **L1 (`F.Cu`)**: Primary components, controlled-impedance `100 Ω` Ethernet MDI & `90 Ω` USB diff pairs, high-speed SPI1/QSPI/SPI4/RMII signals.
  - **L2 (`In1.Cu`)**: Continuous solid `GND` reference plane + isolated `GND_USB_ISO` island (**strictly cleared under Ethernet magnetics moat and USB isolation moat!**).
  - **L3 (`In2.Cu`)**: `+3V3` power plane (**strictly cleared under Ethernet & USB isolation moats!**).
  - **L4 (`B.Cu`)**: Secondary signal routing and `GND` shield pour (cleared under moats).
- **Isolation Moat Rules**:
  - **Ethernet Magnetics Keepout (`HR911105A` 1500 Vrms)**: Complete copper-pour keepout across inner & bottom layers (`In1.Cu`, `In2.Cu`, `B.Cu`) under `HR911105A` (`X = 68.9–84.5 mm, Y = 19.5–37.8 mm`), separating PHY primary pins (`1–7`) from `HR911105A` internal 1500 Vrms magnetics & shield tabs (`S1/S2`, `ETH_CHASSIS_GND`), bridged ONLY by `1 nF / 2 kV` isolation capacitor (`C34`, 2.60 mm pad gap).
  - **USB Isolation Moat (`2500 Vrms`, Verified `>= 2.50 mm` Across All 4 Layers)**: Continuous **`2.60 mm`** copper-free vertical moat across **all 4 layers** (`X = 62.7–65.3 mm, Y = 40.4–59.5 mm`, plus `U8` SIP-4 slit `Y = 59.5–64.5 mm`) and **`2.60 mm`** horizontal ETH↔USB divider (`X = 62.7–84.5 mm, Y = 37.8–40.4 mm`). System planes (`GND`, `+3V3`, `B.Cu` shield) terminate strictly at `X <= 62.4 mm` for `Y >= 37.8 mm`, while the isolated USB quadrant (`X >= 65.6 mm, Y >= 40.8 mm`) contains ONLY `USB_ISO` nets (`GND_USB_ISO`, `+5V_USB_ISO`, `USB_VBUS_RAW`, `USB_CC1/2`, `USB_CONN_DP/DM`, `USB_ISO_DP/DM`, `ADUM_VDD1`). Straddled ONLY by `U7` (`ADuM3160BRWZ`, 7.80 mm creepage), `U8` (`B0505S-1WR3`), and horizontal DNP 1206 bypass footprints (`R36–R39`, 2.60 mm pad gap).
