"""Generate 1-click JLCPCB drag-and-drop per-SKU manufacturing packs from canonical master BOM/CPL.

Reads (read-only, never modifies):
  - hardware/manufacturing/bom_jlcpcb.csv
  - hardware/manufacturing/cpl_jlcpcb.csv

Writes:
  - hardware/manufacturing/jlcpcb_standard_eth/{bom_jlcpcb_standard_eth.csv, cpl_jlcpcb_standard_eth.csv, ORDER_SETTINGS.txt}
  - hardware/manufacturing/jlcpcb_pro_dual_iso/{bom_jlcpcb_pro_dual_iso.csv, cpl_jlcpcb_pro_dual_iso.csv, ORDER_SETTINGS.txt}

Strictly verifies exact part counts, exact USD totals, exact JLCPCB CPL columns, and zero DNP leaks
(especially ensuring R36-R39 0-ohm moat bypass jumpers NEVER appear in the Pro Dual-Isolated SKU!).
"""

import csv
from pathlib import Path
from typing import List, Set

MFG_DIR = Path(__file__).resolve().parent.parent.parent / "manufacturing"

STD_FORBIDDEN: Set[str] = {"U7", "U8", "C38", "C39", "C40", "C41", "C42", "J5", "DISP1", "CELL1"}
PRO_FORBIDDEN: Set[str] = {"R36", "R37", "R38", "R39", "J5", "DISP1", "CELL1"}


def _split_refs(designator_field: str) -> List[str]:
    return [r.strip() for r in designator_field.split(",") if r.strip()]


def build_sku_pack(
    sku_key: str,
    out_dir: Path,
    bom_filename: str,
    cpl_filename: str,
    qty_col: str,
    ext_col: str,
    allowed_cpl_skus: Set[str],
    forbidden_refs: Set[str],
    expected_pcb_parts: int,
    expected_smd_parts: int,
    expected_tht_parts: int,
    expected_usd: float,
    order_settings_text: str,
) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    master_bom = MFG_DIR / "bom_jlcpcb.csv"
    master_cpl = MFG_DIR / "cpl_jlcpcb.csv"

    # 1. Generate per-SKU JLCPCB BOM (populated PCB parts only; off-PCB ASSY & DNP strictly excluded)
    bom_rows = []
    bom_refs_all: List[str] = []
    bom_smd_refs: Set[str] = set()
    bom_tht_refs: Set[str] = set()
    total_usd = 0.0

    with master_bom.open("r", encoding="utf-8", newline="") as f:
        for row in csv.DictReader(f):
            qty = int(row[qty_col])
            mount = row["Mount_Type"].strip()
            if qty <= 0 or mount == "ASSY":
                continue
            refs = _split_refs(row["Designator"])
            assert len(refs) == qty, f"{sku_key}: ref count mismatch in {row['Designator']} vs qty {qty}"
            leaked = set(refs) & forbidden_refs
            assert not leaked, f"{sku_key}: CRITICAL DNP/OFF-PCB LEAK in BOM: {sorted(leaked)}"
            bom_refs_all.extend(refs)
            if mount == "SMD":
                bom_smd_refs.update(refs)
            elif mount == "THT":
                bom_tht_refs.update(refs)
            else:
                raise RuntimeError(f"Unexpected Mount_Type {mount} for {refs}")
            ext = float(row[ext_col])
            total_usd += ext
            bom_rows.append([
                row["Comment"],
                row["Designator"],
                row["Footprint"],
                row["LCSC Part #"],
                row["MPN"],
                qty,
                row["Unit_Price_USD"],
                f"{ext:.4f}",
                mount,
                row["Description"],
            ])

    bom_path = out_dir / bom_filename
    with bom_path.open("w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow([
            "Comment", "Designator", "Footprint", "LCSC Part #",
            "MPN", "Qty", "Unit_Price_USD", "Ext_USD", "Mount_Type", "Description",
        ])
        w.writerows(bom_rows)

    # 2. Generate per-SKU JLCPCB CPL (exact 5 JLCPCB columns: Designator,Mid X,Mid Y,Layer,Rotation)
    cpl_rows = []
    cpl_refs: Set[str] = set()
    with master_cpl.open("r", encoding="utf-8", newline="") as f:
        for row in csv.DictReader(f):
            if row["SKU"].strip() not in allowed_cpl_skus:
                continue
            ref = row["Designator"].strip()
            assert ref not in forbidden_refs, f"{sku_key}: CRITICAL DNP LEAK in CPL: {ref}"
            cpl_refs.add(ref)
            cpl_rows.append([
                ref,
                row["Mid X"].strip(),
                row["Mid Y"].strip(),
                row["Layer"].strip(),
                row["Rotation"].strip(),
            ])

    cpl_path = out_dir / cpl_filename
    with cpl_path.open("w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["Designator", "Mid X", "Mid Y", "Layer", "Rotation"])
        w.writerows(cpl_rows)

    # 3. Write concise ORDER_SETTINGS.txt
    (out_dir / "ORDER_SETTINGS.txt").write_text(order_settings_text, encoding="utf-8")

    # 4. Strict programmatic verification
    assert len(bom_refs_all) == len(set(bom_refs_all)), f"{sku_key}: duplicate designators in BOM!"
    assert len(bom_refs_all) == expected_pcb_parts, f"{sku_key}: expected {expected_pcb_parts} PCB parts, got {len(bom_refs_all)}"
    assert len(bom_smd_refs) == expected_smd_parts, f"{sku_key}: expected {expected_smd_parts} SMD parts, got {len(bom_smd_refs)}"
    assert len(bom_tht_refs) == expected_tht_parts, f"{sku_key}: expected {expected_tht_parts} THT parts, got {len(bom_tht_refs)}"
    assert cpl_refs == bom_smd_refs, (
        f"{sku_key}: CPL/BOM SMD mismatch! extra_in_cpl={sorted(cpl_refs - bom_smd_refs)}, "
        f"missing_in_cpl={sorted(bom_smd_refs - cpl_refs)}"
    )
    assert abs(round(total_usd, 2) - expected_usd) < 1e-6, (
        f"{sku_key}: expected ${expected_usd:.2f}, got ${total_usd:.4f} (round ${round(total_usd, 2):.2f})"
    )

    print(
        f"[PASS] {sku_key}: {len(bom_refs_all)} PCB parts ({len(bom_smd_refs)} SMD + {len(bom_tht_refs)} THT), "
        f"{len(cpl_rows)} CPL rows (1:1 SMD match), PCBA=${total_usd:.4f} (${round(total_usd, 2):.2f}), "
        f"0 forbidden DNP leaks -> {out_dir.name}/"
    )


def main() -> None:
    std_settings = """BTC VLS Hardware Box (Rev 1.0) — JLCPCB Standard Isolated-Ethernet SKU Order Settings
=====================================================================================
Repository: https://github.com/kannon007/btc-vls-hw-box

1. Upload Files to JLCPCB (1-Click PCBA / 3D DFM Viewer)
   - Gerber ZIP : ../jlcpcb_gerbers.zip
   - BOM CSV    : ./bom_jlcpcb_standard_eth.csv
   - CPL CSV    : ./cpl_jlcpcb_standard_eth.csv

2. Mandatory PCB Fabrication Settings
   - Layers                 : 4 Layers
   - Dimensions             : 85.0 mm x 65.0 mm (rounded corners R=2.0 mm)
   - Material               : FR-4 TG155
   - Stackup                : JLC04161H-7628 (Impedance Controlled, 1.60 mm nominal / 1.72 mm worst-case max)
   - Outer / Inner Copper   : 1 oz (F.Cu, B.Cu) / 0.5 oz (In1.Cu GND, In2.Cu +3V3)
   - Surface Finish         : ENIG-RoHS (Immersion Gold)
   - Solder Mask / Silk     : Green (or Matte Black) / White
   - Confirm Production File: Yes (verify HR911105A 1500 Vrms magnetics keepout & 4-layer USB moat)

3. PCBA Assembly Configuration (Standard Isolated-Ethernet SKU)
   - Assembly Side          : Top Side ONLY (single-sided SMD + 3 THT connectors)
   - Populated PCB Parts    : 150 total (147 SMD + 3 THT: J1, J3, SW5)
   - Verified LCSC Parts Cost: $31.54 USD (PCBA components, excl. JLCPCB setup/stencil/shipping)
   - Strictly DNP (Excluded): U7 (ADuM3160), U8 (B0505S-1WR3), C38-C42, J5 (internal SWD dev header)
   - Populated Moat Jumpers : R36, R37, R38, R39 (0R 1206 jumpers bridging USB port to local MCU)
   - NOTE on R32/R33        : Standard SKU uses R34/R35 (22R) + R32/R33 (22R; may optionally substitute 0R
                              for 22R total series resistance; both operate within USB 2.0 FS 12 Mbps spec).

4. Off-PCB Final Assembly Items (Not in JLCPCB PCBA CSV; +$4.15 USD -> $35.69 Total Electronics)
   - DISP1 : 2.0" 240x320 ST7789 SPI4 IPS TFT Module (GMT020-02-FPC12, $3.80) — plugs into J4 FPC ZIF
   - CELL1 : CR1220 3V Lithium Coin Cell ($0.35) — snaps into BT1 holder for VBAT RTC backup

5. Critical Assembly Warnings
   - J4 (12-pin 0.5 mm FPC ZIF): Standard reflow profile OK; if hand-reworking, use BOTTOM HOT-PLATE ONLY
     (never direct hot-air gun, which melts the ZIF actuator latch).
   - J5 (2x3 2.54 mm SWD header): Leave UNPOPULATED in production units (sealed inside enclosure).
   - Confirm 3D DFM orientation of U0 (LQFP-100 Pin 1), U6 (QFN-24 rot 270 deg), U1 (SO-8-EP rot 180 deg),
     Q1 (TO-252 rot 270 deg), and polarized diodes D1-D6, D10 before placing order.
"""

    pro_settings = """BTC VLS Hardware Box (Rev 1.0) — JLCPCB Pro Dual-Isolated SKU Order Settings
============================================================================
Repository: https://github.com/kannon007/btc-vls-hw-box

!!! CRITICAL GALVANIC ISOLATION SAFETY WARNING !!!
  R36, R37, R38, and R39 (0R 1206 moat bypass jumpers) are STRICTLY EXCLUDED (DNP)
  from BOTH bom_jlcpcb_pro_dual_iso.csv AND cpl_jlcpcb_pro_dual_iso.csv!
  NEVER populate R36-R39 when U7 (ADuM3160) and U8 (B0505S-1WR3) are installed —
  doing so would short-circuit the 4-layer 2500 Vrms USB galvanic isolation barrier!
  Verify visually in JLCPCB 3D DFM viewer that the R36-R39 pads across the moat remain bare ENIG gold.

1. Upload Files to JLCPCB (1-Click PCBA / 3D DFM Viewer)
   - Gerber ZIP : ../jlcpcb_gerbers.zip
   - BOM CSV    : ./bom_jlcpcb_pro_dual_iso.csv
   - CPL CSV    : ./cpl_jlcpcb_pro_dual_iso.csv

2. Mandatory PCB Fabrication Settings
   - Layers                 : 4 Layers
   - Dimensions             : 85.0 mm x 65.0 mm (rounded corners R=2.0 mm)
   - Material               : FR-4 TG155
   - Stackup                : JLC04161H-7628 (Impedance Controlled, 1.60 mm nominal / 1.72 mm worst-case max)
   - Outer / Inner Copper   : 1 oz (F.Cu, B.Cu) / 0.5 oz (In1.Cu GND / GND_USB_ISO, In2.Cu +3V3)
   - Surface Finish         : ENIG-RoHS (Immersion Gold)
   - Solder Mask / Silk     : Green (or Matte Black) / White
   - Confirm Production File: Yes (verify 1500 Vrms ETH magnetics keepout & >= 2.60 mm 4-layer USB moat)

3. PCBA Assembly Configuration (Pro Dual-Isolated SKU: 1500 Vrms ETH + 2500 Vrms USB)
   - Assembly Side          : Top Side ONLY (single-sided SMD + 4 THT components)
   - Populated PCB Parts    : 153 total (149 SMD + 4 THT: J1, J3, SW5, U8)
   - Verified LCSC Parts Cost: $38.39 USD (PCBA components, +$6.85 over Standard SKU)
   - Populated Isolation Set: U7 (ADuM3160BRWZ SOIC-16W), U8 (B0505S-1WR3 SIP-4), C38-C42
   - Strictly DNP (Excluded): R36, R37, R38, R39 (0R moat jumpers), J5 (internal SWD dev header)

4. Off-PCB Final Assembly Items (Not in JLCPCB PCBA CSV; +$4.15 USD -> $42.54 Total Electronics)
   - DISP1 : 2.0" 240x320 ST7789 SPI4 IPS TFT Module (GMT020-02-FPC12, $3.80) — plugs into J4 FPC ZIF
   - CELL1 : CR1220 3V Lithium Coin Cell ($0.35) — snaps into BT1 holder for VBAT RTC backup

5. Critical Assembly Warnings
   - J4 (12-pin 0.5 mm FPC ZIF): Standard reflow profile OK; if hand-reworking, use BOTTOM HOT-PLATE ONLY
     (never direct hot-air gun, which melts the ZIF actuator latch).
   - J5 (2x3 2.54 mm SWD header): Leave UNPOPULATED in production units (sealed inside enclosure).
   - Confirm 3D DFM orientation of U7 (SOIC-16W rot 180 deg, Pin 1 on isolated USB side), U8 (SIP-4 rot 180 deg),
     U0 (LQFP-100), U6 (QFN-24 rot 270 deg), U1 (SO-8-EP rot 180 deg), and Q1 (TO-252 rot 270 deg).
"""

    build_sku_pack(
        sku_key="STANDARD_ETH",
        out_dir=MFG_DIR / "jlcpcb_standard_eth",
        bom_filename="bom_jlcpcb_standard_eth.csv",
        cpl_filename="cpl_jlcpcb_standard_eth.csv",
        qty_col="Qty_Standard_ETH_SKU",
        ext_col="Ext_Standard_USD",
        allowed_cpl_skus={"BOTH", "STD_ONLY"},
        forbidden_refs=STD_FORBIDDEN,
        expected_pcb_parts=150,
        expected_smd_parts=147,
        expected_tht_parts=3,
        expected_usd=31.54,
        order_settings_text=std_settings,
    )

    build_sku_pack(
        sku_key="PRO_DUAL_ISO",
        out_dir=MFG_DIR / "jlcpcb_pro_dual_iso",
        bom_filename="bom_jlcpcb_pro_dual_iso.csv",
        cpl_filename="cpl_jlcpcb_pro_dual_iso.csv",
        qty_col="Qty_Pro_Dual_Isolated_SKU",
        ext_col="Ext_Pro_USD",
        allowed_cpl_skus={"BOTH", "PRO_ONLY"},
        forbidden_refs=PRO_FORBIDDEN,
        expected_pcb_parts=153,
        expected_smd_parts=149,
        expected_tht_parts=4,
        expected_usd=38.39,
        order_settings_text=pro_settings,
    )


if __name__ == "__main__":
    main()
