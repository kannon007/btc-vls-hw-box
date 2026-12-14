# EasyEDA Pro & JLCPCB Import / Manufacturing Guide — BTC VLS Hardware Box (Rev 1.0)

This guide covers importing the native KiCad 8 hardware engineering package (`hardware/pcb/`) into **EasyEDA Pro (Standard / Professional Edition)** and submitting turnkey 4-layer PCB fabrication + single-sided SMT PCBA orders to **JLCPCB**.

---

## 1. Manufacturing Package Contents

| Artifact | Path | Purpose |
|---|---|---|
| KiCad 8 Project | `hardware/pcb/vls_hw_box.kicad_pro` | 4-layer stackup, JLCPCB design rules, ERC/DRC configuration |
| KiCad 8 Schematic | `hardware/pcb/vls_hw_box.kicad_sch` | Self-contained schematic with embedded symbols & LCSC/MPN/SKU fields |
| KiCad 8 4-Layer PCB | `hardware/pcb/vls_hw_box.kicad_pcb` | 85.0 × 65.0 mm 4-layer PCB with 1500 Vrms ETH + 2500 Vrms opt. USB isolation moats |
| Gerbers & Excellon Drill | `hardware/manufacturing/gerbers/` + `jlcpcb_gerbers.zip` | Production 4-layer Gerber X2 + drill files (pre-zipped for 1-click JLCPCB upload) |
| JLCPCB SMT BOM | `hardware/manufacturing/bom_jlcpcb.csv` | Verified LCSC `C`-numbers with separate **Standard ETH** vs. **Pro Dual-Isolated** SKU columns |
| JLCPCB Pick-and-Place CPL | `hardware/manufacturing/cpl_jlcpcb.csv` | Top-side single-sided SMD centroids & rotations (bottom-left JLCPCB origin) |
| Parametric Enclosure CAD | `hardware/enclosure/vls_box_enclosure.scad` + `.stl` | Worst-case positive PCB tolerance (`1.72 mm` thickness, `+0.10 mm` outline) |

---

## 2. Importing into EasyEDA Pro (Zero Missing Libraries)

All schematic symbols and PCB footprints are **100% embedded** inside `vls_hw_box.kicad_sch` and `vls_hw_box.kicad_pcb`, so EasyEDA Pro imports them cleanly with zero external library errors:

1. Zip the three native KiCad 8 files (`vls_hw_box.kicad_pro`, `vls_hw_box.kicad_sch`, `vls_hw_box.kicad_pcb`) into `vls_hw_box_kicad8.zip`.
2. Open **EasyEDA Pro** (Desktop or Web) → **File → Import → KiCad** and select `vls_hw_box_kicad8.zip`.
3. Verify the 4-layer stackup in **Design → Layer Manager**:
   - `TopLayer` (`F.Cu`): Signal & all SMD components (1 oz / 35 µm)
   - `Inner1` (`In1.Cu`): Solid `GND` plane + isolated `GND_USB_ISO` island (0.5 oz / 15.2 µm)
   - `Inner2` (`In2.Cu`): `+3V3` power plane (0.5 oz / 15.2 µm)
   - `BottomLayer` (`B.Cu`): Secondary signal routing + `GND` shield pour (1 oz / 35 µm)
4. **Confirm both 4-layer isolation moats remain strictly copper-free** on `Top`, `Inner1`, `Inner2`, and `Bottom` after repouring zones:
   - Ethernet 1500 Vrms magnetics keepout (`X = 68.9–84.5 mm`, `Y = 19.5–37.8 mm` on `Inner1`/`Inner2`/`Bottom` under `HR911105A`).
   - USB 2500 Vrms moat (`X = 62.7–65.3 mm`, `Y = 40.4–59.5 mm` continuous vertical + `U8` slit to `Y = 64.5 mm`, plus horizontal ETH↔USB divider `X = 62.7–84.5 mm`, `Y = 37.8–40.4 mm`; zero system plane copper anywhere in `X >= 62.5 mm, Y >= 37.8 mm`).
5. Bind LCSC parts automatically via **Tools → BOM / LCSC Part Binding** using the embedded `LCSC` property on every component.

---

## 3. JLCPCB 4-Layer Fabrication & Single-Sided SMT Order Settings

### 3.1 PCB Fabrication Settings
- **Layers**: 4 Layers
- **Dimensions**: `85.0 mm × 65.0 mm`
- **PCB Thickness**: `1.6 mm` *(enclosure is verified to worst-case positive tolerance `1.72 mm` and `+0.10 mm` outline)*
- **Layer Stackup**: `JLC04161H-7628` (default FR-4 Tg155, controlled impedance compatible)
- **Surface Finish**: **ENIG** (recommended for 0.5 mm pitch `STM32H743VIT6`, `LAN8720AI`, `TYPE-C-31-M-12`, and `AFC01-S12FCA-00` FPC ZIF) or Lead-Free HASL
- **Min Track / Spacing**: ≥ `0.127 mm` (5 mil) — standard JLCPCB 4-layer capability (zero surcharge)
- **Min Via**: `0.45 mm` pad / `0.25 mm` drill (`0.10 mm` annular ring — standard JLCPCB 4-layer capability, zero surcharge)

### 3.2 Selecting Assembly SKU in `bom_jlcpcb.csv`

This single Rev 1.0 PCB supports **two assembly SKUs** with zero PCB respin:

| SKU | Populate (`Qty > 0`) | Do Not Populate (DNP) |
|---|---|---|
| **Standard Isolated-Ethernet** (Default) | All `BOTH` parts + `R36, R37, R38, R39` (`0 Ω` 1206 USB bypass jumpers; optional: swap `R32, R33` to `0 Ω` so total USB series = `22 Ω`) | `U7` (`ADuM3160BRWZ`), `U8` (`B0505S-1WR3`), `C38–C42`, `J5` |
| **Pro Dual-Isolated (ETH + USB-C)** | All `BOTH` parts (`R32, R33 = 22 Ω` for `ADuM3160` downstream termination) + `U7` (`ADuM3160BRWZ`), `U8` (`B0505S-1WR3`), `C38–C42` | **`R36, R37, R38, R39` MUST BE DNP** (preserves `>= 2.6 mm` 2500 Vrms moat!), `J5` |

> **CRITICAL SAFETY CHECK FOR PRO SKU**: Never populate `R36–R39` (`0 Ω` moat bypass jumpers) on the same board as `U7`/`U8` — doing so shorts out the 2500 Vrms USB isolation barrier!

### 3.3 SMT & Hand-Assembly Notes
1. **Single-Sided Top SMT**: All 153 SMD placements sit on **Top (`F.Cu`)** to avoid double-sided SMT setup surcharges.
2. **Through-Hole Parts**: `J1` (DC 6–36 V 3.81 mm terminal), `J3` (`HR911105A` RJ45), `SW5` (`SS13D07VG4` 3-position mode switch), and optional `U8` (`B0505S-1WR3` on Pro SKU) are wave/hand-soldered THT. Trim THT leads to `≤ 2.0 mm` (enclosure provides `4.0 mm` under-PCB standoff clearance).
3. **MANDATORY FPC ZIF REWORK RULE (`J4`, `AFC01-S12FCA-00`)**:
   - JLCPCB lead-free convection oven reflows `J4` safely during SMT PCBA.
   - If hand-assembling or reworking `J4` on a bare PCB, **use a BOTTOM HOT-PLATE preheater ONLY — NEVER apply a top hot-air gun** directly onto the 0.5 mm ZIF housing/latch!
4. **Internal SWD Header (`J5`)**: Leave **unpopulated (DNP)** in production units; use spring-loaded pogo pins during factory flashing before enabling STM32H7 RDP Level 2 and closing the enclosure.
5. **Final Enclosure Assembly**:
   - Install 4× M3×4 mm brass heat-set inserts into the top lid bosses.
   - Snap the 2.0" `ST7789` 240×320 IPS TFT into the top lid stepped bezel pocket and latch its 12-pin FPC ribbon cleanly into `J4`.
   - Drop the 4 printed tactile plungers into the top lid bores, seat the PCB onto the 4 bottom shell standoffs (fits smoothly even at `1.72 mm` / `+0.10 mm` worst-case PCB tolerance), insert a fresh `CR1220` cell into `BT1`, close the lid, and fasten 4× M3×12 mm countersunk screws from the bottom.
