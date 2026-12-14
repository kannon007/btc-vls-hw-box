"""Generate KiCad 8 project (vls_hw_box.kicad_pro) and ERC-clean schematic (vls_hw_box.kicad_sch)."""

import json
import uuid
from pathlib import Path
from typing import Dict, List, Tuple

from bom_data import STM32_PINS, build_components, Component

NAMESPACE = uuid.UUID("7e3a10b4-5c42-4e89-9a61-0a5b20d1f301")


def det_uuid(key: str) -> str:
    return str(uuid.uuid5(NAMESPACE, key))


def snap(val: float, grid: float = 2.54) -> float:
    return round(round(val / grid) * grid, 4)


# Symbol electrical pin metadata: symbol_key -> list of (pin_num, pin_name, pin_type, side)
# side in ('L', 'R')
def get_symbol_spec(comp: Component) -> Tuple[str, List[Tuple[str, str, str, str]]]:
    if comp.ref == "U0":
        pins = []
        for i in range(1, 51):
            nm, tp, _ = STM32_PINS[i]
            pins.append((str(i), nm, tp, "L"))
        for i in range(51, 101):
            nm, tp, _ = STM32_PINS[i]
            pins.append((str(i), nm, tp, "R"))
        return ("VLS:STM32H743VIT6", pins)

    if comp.ref == "U1":
        return ("VLS:LM5164DDAR", [
            ("2", "VIN", "power_in", "L"),
            ("3", "EN/UVLO", "input", "L"),
            ("4", "RON", "passive", "L"),
            ("1", "GND", "power_in", "L"),
            ("9", "EP_GND", "power_in", "L"),
            ("7", "BST", "passive", "R"),
            ("8", "SW", "power_out", "R"),
            ("5", "FB", "input", "R"),
            ("6", "PGOOD", "open_collector", "R"),
        ])

    if comp.ref == "U2":
        return ("VLS:SY8089AAAC", [
            ("4", "IN", "power_in", "L"),
            ("1", "EN", "input", "L"),
            ("2", "GND", "power_in", "L"),
            ("3", "LX", "power_out", "R"),
            ("5", "FB", "input", "R"),
        ])

    if comp.ref == "U3":
        return ("VLS:FM25V10_GTR", [
            ("8", "VDD", "power_in", "L"),
            ("4", "VSS", "power_in", "L"),
            ("3", "WP#", "input", "L"),
            ("7", "HOLD#", "input", "L"),
            ("1", "CS#", "input", "R"),
            ("6", "SCK", "input", "R"),
            ("5", "SI", "input", "R"),
            ("2", "SO", "output", "R"),
        ])

    if comp.ref == "U4":
        return ("VLS:W25Q64JVSSIQ", [
            ("8", "VCC", "power_in", "L"),
            ("4", "GND", "power_in", "L"),
            ("1", "CS#", "input", "L"),
            ("6", "CLK", "input", "L"),
            ("5", "DI/IO0", "bidirectional", "R"),
            ("2", "DO/IO1", "bidirectional", "R"),
            ("3", "WP#/IO2", "bidirectional", "R"),
            ("7", "HOLD#/IO3", "bidirectional", "R"),
        ])

    if comp.ref == "U5":
        return ("VLS:ATECC608B", [
            ("8", "VCC", "power_in", "L"),
            ("4", "GND", "power_in", "L"),
            ("1", "NC1", "passive", "L"),
            ("2", "NC2", "passive", "L"),
            ("6", "SCL", "input", "R"),
            ("5", "SDA", "bidirectional", "R"),
            ("3", "NC3", "passive", "R"),
            ("7", "NC7", "passive", "R"),
        ])

    if comp.ref == "U6":
        return ("VLS:LAN8720AI", [
            ("1", "VDD2A", "power_in", "L"),
            ("9", "VDDIO", "power_in", "L"),
            ("19", "VDD1A", "power_in", "L"),
            ("6", "VDDCR", "power_out", "L"),
            ("25", "EP_GND", "power_in", "L"),
            ("5", "XTAL1", "input", "L"),
            ("4", "XTAL2", "output", "L"),
            ("15", "nRST", "input", "L"),
            ("12", "MDIO", "bidirectional", "L"),
            ("13", "MDC", "input", "L"),
            ("14", "nINT/REFCLKO", "bidirectional", "L"),
            ("24", "RBIAS", "passive", "L"),
            ("11", "CRS_DV/MODE2", "bidirectional", "R"),
            ("8", "RXD0/MODE0", "bidirectional", "R"),
            ("7", "RXD1/MODE1", "bidirectional", "R"),
            ("10", "RXER/PHYAD0", "bidirectional", "R"),
            ("16", "TXEN", "input", "R"),
            ("17", "TXD0", "input", "R"),
            ("18", "TXD1", "input", "R"),
            ("21", "TXP", "bidirectional", "R"),
            ("20", "TXN", "bidirectional", "R"),
            ("23", "RXP", "bidirectional", "R"),
            ("22", "RXN", "bidirectional", "R"),
            ("3", "LED1/REGOFF", "bidirectional", "R"),
            ("2", "LED2/nINTSEL", "bidirectional", "R"),
        ])

    if comp.ref == "U7":
        return ("VLS:ADuM3160BRWZ", [
            ("1", "VBUS1", "power_in", "L"),
            ("3", "VDD1", "power_out", "L"),
            ("4", "PDEN", "input", "L"),
            ("5", "SPU", "input", "L"),
            ("7", "UD+", "bidirectional", "L"),
            ("6", "UD-", "bidirectional", "L"),
            ("2", "GND1", "power_in", "L"),
            ("8", "GND1", "power_in", "L"),
            ("16", "VBUS2", "power_in", "R"),
            ("14", "VDD2", "power_in", "R"),
            ("12", "PIN", "input", "R"),
            ("13", "SPD", "input", "R"),
            ("10", "DD+", "bidirectional", "R"),
            ("11", "DD-", "bidirectional", "R"),
            ("9", "GND2", "power_in", "R"),
            ("15", "GND2", "power_in", "R"),
        ])

    if comp.ref == "U8":
        return ("VLS:B0505S_1WR3", [
            ("2", "+Vin", "power_in", "L"),
            ("1", "GND_IN", "power_in", "L"),
            ("4", "+Vo", "power_out", "R"),
            ("3", "0V_OUT", "power_in", "R"),
        ])

    if comp.ref == "J1":
        return ("VLS:DC_TERM_2P", [
            ("1", "VIN+", "passive", "R"),
            ("2", "GND", "passive", "R"),
        ])

    if comp.ref == "J2":
        return ("VLS:USB_C_16P", [
            ("A4", "VBUS_A4B9", "passive", "L"),
            ("B4", "VBUS_B4A9", "passive", "L"),
            ("A5", "CC1", "passive", "L"),
            ("B5", "CC2", "passive", "L"),
            ("A6", "DP1", "passive", "L"),
            ("B6", "DP2", "passive", "L"),
            ("A7", "DN1", "passive", "L"),
            ("B7", "DN2", "passive", "L"),
            ("A8", "SBU1", "passive", "R"),
            ("B8", "SBU2", "passive", "R"),
            ("A1", "GND_A1B12", "passive", "R"),
            ("B1", "GND_B1A12", "passive", "R"),
            ("S1", "SHIELD1", "passive", "R"),
            ("S2", "SHIELD2", "passive", "R"),
            ("S3", "SHIELD3", "passive", "R"),
            ("S4", "SHIELD4", "passive", "R"),
        ])

    if comp.ref == "J3":
        return ("VLS:HR911105A", [
            ("1", "TD+", "passive", "L"),
            ("2", "TD-", "passive", "L"),
            ("4", "TCT", "passive", "L"),
            ("3", "RD+", "passive", "L"),
            ("6", "RD-", "passive", "L"),
            ("5", "RCT", "passive", "L"),
            ("7", "NC", "passive", "L"),
            ("8", "CHS_GND", "passive", "R"),
            ("S1", "SHIELD1", "passive", "R"),
            ("S2", "SHIELD2", "passive", "R"),
            ("9", "LED_G+", "passive", "R"),
            ("10", "LED_G-", "passive", "R"),
            ("12", "LED_Y+", "passive", "R"),
            ("11", "LED_Y-", "passive", "R"),
        ])

    if comp.ref == "J4":
        return ("VLS:FPC_12P_ST7789", [
            ("1", "GND1", "passive", "L"),
            ("2", "VDD", "passive", "L"),
            ("3", "SCK", "passive", "L"),
            ("4", "MOSI", "passive", "L"),
            ("5", "RST#", "passive", "L"),
            ("6", "DC", "passive", "L"),
            ("7", "CS#", "passive", "L"),
            ("8", "LEDA", "passive", "R"),
            ("9", "LEDK", "passive", "R"),
            ("10", "GND2", "passive", "R"),
            ("11", "MISO", "passive", "R"),
            ("12", "GND3", "passive", "R"),
            ("M1", "MTG1", "passive", "R"),
            ("M2", "MTG2", "passive", "R"),
        ])

    if comp.ref == "J5":
        return ("VLS:SWD_2x3", [
            ("1", "VDD", "passive", "L"),
            ("2", "SWDIO", "passive", "L"),
            ("3", "GND", "passive", "L"),
            ("4", "SWCLK", "passive", "R"),
            ("5", "NRST", "passive", "R"),
            ("6", "DBG_TX", "passive", "R"),
        ])

    if comp.ref == "TP1":
        return ("VLS:TESTPOINT", [("1", "TP", "passive", "L")])

    if comp.ref == "Q1":
        return ("VLS:PMOS_TO252", [
            ("1", "G", "passive", "L"),
            ("2", "D", "passive", "L"),
            ("3", "S", "passive", "R"),
        ])

    if comp.ref in ("Q2", "Q3"):
        return ("VLS:NMOS_SOT23", [
            ("1", "G", "passive", "L"),
            ("2", "S", "passive", "L"),
            ("3", "D", "passive", "R"),
        ])

    if comp.ref == "D5":
        return ("VLS:BAT54C", [
            ("1", "A1", "passive", "L"),
            ("2", "A2", "passive", "L"),
            ("3", "K", "passive", "R"),
        ])

    if comp.ref in ("D7", "D8"):
        return ("VLS:ESD_6P", [
            ("1", "IO1", "passive", "L"),
            ("2", "GND", "passive", "L"),
            ("3", "IO2", "passive", "L"),
            ("6", "IO4", "passive", "R"),
            ("5", "VDD", "passive", "R"),
            ("4", "IO3", "passive", "R"),
        ])

    if comp.ref == "D9":
        return ("VLS:LED_RG_4P", [
            ("1", "G_A", "passive", "L"),
            ("3", "R_A", "passive", "L"),
            ("2", "G_K", "passive", "R"),
            ("4", "R_K", "passive", "R"),
        ])

    if comp.ref in ("Y1", "Y3"):
        return ("VLS:XTAL_4P", [
            ("1", "X1", "passive", "L"),
            ("2", "GND1", "passive", "L"),
            ("3", "X2", "passive", "R"),
            ("4", "GND2", "passive", "R"),
        ])

    if comp.ref == "Y2":
        return ("VLS:XTAL_2P", [
            ("1", "X1", "passive", "L"),
            ("2", "X2", "passive", "R"),
        ])

    if comp.ref in ("SW1", "SW2", "SW3", "SW4"):
        return ("VLS:SW_TACT_4P", [
            ("1", "A1", "passive", "L"),
            ("2", "A2", "passive", "L"),
            ("3", "B1", "passive", "R"),
            ("4", "B2", "passive", "R"),
        ])

    if comp.ref == "SW5":
        return ("VLS:SW_SP3T", [
            ("1", "ENF_NC", "passive", "L"),
            ("2", "SETUP", "passive", "L"),
            ("4", "RECOV", "passive", "L"),
            ("3", "COM", "passive", "R"),
        ])

    if comp.ref == "BT1":
        return ("VLS:BATT_CR1220", [
            ("1", "+", "passive", "L"),
            ("2", "-", "passive", "R"),
        ])

    if comp.ref == "BZ1":
        return ("VLS:BUZZER_2P", [
            ("1", "+", "passive", "L"),
            ("2", "-", "passive", "R"),
        ])

    # Generic 2-pin passive (R, C, L, F, FB, D)
    prefix = comp.ref[0]
    if comp.ref.startswith("FB"):
        sname = "VLS:FERRITE_BEAD"
        pnames = ("1", "2")
    elif prefix == "R":
        sname = "VLS:R_STD"
        pnames = ("1", "2")
    elif prefix == "C":
        sname = "VLS:C_STD"
        pnames = ("1", "2")
    elif prefix == "L":
        sname = "VLS:L_STD"
        pnames = ("1", "2")
    elif prefix == "F":
        sname = "VLS:FUSE_PPTC"
        pnames = ("1", "2")
    elif prefix == "D":
        sname = "VLS:DIODE_2P"
        pnames = ("K", "A")
    else:
        sname = f"VLS:GEN_{len(comp.pins)}P"
        pnames = ("1", "2")
    return (sname, [
        ("1", pnames[0], "passive", "L"),
        ("2", pnames[1], "passive", "R"),
    ])


def build_lib_symbol_sexpr(sym_id: str, pins: List[Tuple[str, str, str, str]]) -> Tuple[str, Dict[str, Tuple[float, float, str]]]:
    """Generate clean rectangular KiCad 8 lib_symbol on 2.54mm grid and return pin tip offsets."""
    left_pins = [p for p in pins if p[3] == "L"]
    right_pins = [p for p in pins if p[3] == "R"]
    n_rows = max(len(left_pins), len(right_pins), 1)

    if len(pins) <= 2:
        half_w = 5.08
        pin_len = 2.54
    elif len(pins) <= 10:
        half_w = 10.16
        pin_len = 2.54
    elif len(pins) <= 30:
        half_w = 15.24
        pin_len = 2.54
    else:
        half_w = 17.78
        pin_len = 2.54

    pitch = 2.54
    half_h = snap(max(2.54, (n_rows * pitch) / 2.0 + 1.27), 2.54)
    top_y = half_h - 2.54
    if n_rows == 1:
        top_y = 0.0

    pin_tips: Dict[str, Tuple[float, float, str]] = {}
    pin_lines = []

    for idx, (pnum, pname, ptype, _) in enumerate(left_pins):
        py = round(top_y - idx * pitch, 4)
        px = round(-(half_w + pin_len), 4)
        pin_tips[pnum] = (px, py, "L")
        pin_lines.append(
            f'      (pin {ptype} line (at {px} {py} 0) (length {pin_len})\n'
            f'        (name "{pname}" (effects (font (size 1.0 1.0))))\n'
            f'        (number "{pnum}" (effects (font (size 1.0 1.0))))\n'
            f'      )'
        )

    for idx, (pnum, pname, ptype, _) in enumerate(right_pins):
        py = round(top_y - idx * pitch, 4)
        px = round(half_w + pin_len, 4)
        pin_tips[pnum] = (px, py, "R")
        pin_lines.append(
            f'      (pin {ptype} line (at {px} {py} 180) (length {pin_len})\n'
            f'        (name "{pname}" (effects (font (size 1.0 1.0))))\n'
            f'        (number "{pnum}" (effects (font (size 1.0 1.0))))\n'
            f'      )'
        )

    ref_prefix = sym_id.split(":")[1][0] if ":" in sym_id else "U"
    ref_y = round(half_h + 1.5, 4)
    val_y = round(-(half_h + 1.5), 4)

    sexpr = f'''  (symbol "{sym_id}"
    (pin_names (offset 1.016))
    (exclude_from_sim no)
    (in_bom yes)
    (on_board yes)
    (property "Reference" "{ref_prefix}" (at 0 {ref_y} 0) (effects (font (size 1.27 1.27))))
    (property "Value" "{sym_id.split(":")[1]}" (at 0 {val_y} 0) (effects (font (size 1.27 1.27))))
    (property "Footprint" "" (at 0 0 0) (effects (font (size 1.0 1.0)) hide))
    (property "Datasheet" "" (at 0 0 0) (effects (font (size 1.0 1.0)) hide))
    (symbol "{sym_id.split(":")[1]}_0_1"
      (rectangle (start {-half_w} {half_h}) (end {half_w} {-half_h})
        (stroke (width 0.254) (type default))
        (fill (type background))
      )
    )
    (symbol "{sym_id.split(":")[1]}_1_1"
{chr(10).join(pin_lines)}
    )
  )'''
    return sexpr, pin_tips


def build_mounting_hole_lib_symbol() -> str:
    return '''  (symbol "VLS:MountingHole_3.2mm_M3"
    (exclude_from_sim yes)
    (in_bom no)
    (on_board yes)
    (property "Reference" "H" (at 0 3.0 0) (effects (font (size 1.27 1.27))))
    (property "Value" "M3_3.2mm" (at 0 -3.0 0) (effects (font (size 1.27 1.27))))
    (property "Footprint" "VLS:MountingHole_3.2mm_M3" (at 0 0 0) (effects (font (size 1.0 1.0)) hide))
    (property "Datasheet" "" (at 0 0 0) (effects (font (size 1.0 1.0)) hide))
    (symbol "MountingHole_3.2mm_M3_0_1"
      (circle (center 0 0) (radius 1.778) (stroke (width 0.254) (type default)) (fill (type none)))
      (circle (center 0 0) (radius 1.016) (stroke (width 0.15) (type default)) (fill (type none)))
    )
  )'''


def build_pwr_flag_lib_symbol() -> str:
    return '''  (symbol "power:PWR_FLAG"
    (power)
    (pin_numbers hide)
    (pin_names (offset 0) hide)
    (exclude_from_sim no)
    (in_bom yes)
    (on_board yes)
    (property "Reference" "#FLG" (at 0 1.905 0) (effects (font (size 1.27 1.27)) hide))
    (property "Value" "PWR_FLAG" (at 0 3.81 0) (effects (font (size 1.27 1.27))))
    (property "Footprint" "" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))
    (property "Datasheet" "" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))
    (symbol "PWR_FLAG_0_0"
      (polyline
        (pts (xy 0 0) (xy 0 1.27) (xy -1.016 1.905) (xy 0 2.54) (xy 1.016 1.905) (xy 0 1.27))
        (stroke (width 0) (type default))
        (fill (type none))
      )
    )
    (symbol "PWR_FLAG_0_1"
      (pin power_out line (at 0 0 90) (length 0)
        (name "pwr" (effects (font (size 1.27 1.27))))
        (number "1" (effects (font (size 1.27 1.27))))
      )
    )
  )'''


def write_kicad_pro(out_dir: Path) -> None:
    pro = {
        "board": {
            "3dviewports": [],
            "design_settings": {
                "defaults": {
                    "board_outline_line_width": 0.1,
                    "copper_line_width": 0.2,
                    "copper_text_italic": False,
                    "copper_text_size_h": 1.0,
                    "copper_text_size_v": 1.0,
                    "copper_text_thickness": 0.15,
                    "copper_text_upright": False,
                    "courtyard_line_width": 0.05,
                    "dimension_precision": 4,
                    "dimension_units": 3,
                    "dimensions": {
                        "arrow_length": 1270000,
                        "extension_offset": 500000,
                        "keep_text_aligned": True,
                        "suppress_zeroes": False,
                        "text_position": 0,
                        "units_format": 1
                    },
                    "fab_line_width": 0.1,
                    "fab_text_italic": False,
                    "fab_text_size_h": 1.0,
                    "fab_text_size_v": 1.0,
                    "fab_text_thickness": 0.15,
                    "fab_text_upright": False,
                    "other_line_width": 0.1,
                    "other_text_italic": False,
                    "other_text_size_h": 1.0,
                    "other_text_size_v": 1.0,
                    "other_text_thickness": 0.15,
                    "other_text_upright": False,
                    "pads": {
                        "drill": 0.8,
                        "height": 1.5,
                        "width": 1.5
                    },
                    "silk_line_width": 0.12,
                    "silk_text_italic": False,
                    "silk_text_size_h": 0.8,
                    "silk_text_size_v": 0.8,
                    "silk_text_thickness": 0.12,
                    "silk_text_upright": False,
                    "zones": {
                        "min_clearance": 0.25
                    }
                },
                "diff_pair_dimensions": [
                    {"gap": 0.15, "via_gap": 0.25, "width": 0.20}
                ],
                "drc_exclusions": [],
                "meta": {"version": 2},
                "rule_severities": {
                    "annular_width": "error",
                    "clearance": "error",
                    "connection_width": "warning",
                    "copper_edge_clearance": "error",
                    "copper_sliver": "warning",
                    "courtyards_overlap": "error",
                    "diff_pair_gap_out_of_range": "error",
                    "diff_pair_uncoupled_length_too_long": "error",
                    "drill_out_of_range": "error",
                    "duplicate_footprints": "warning",
                    "extra_footprint": "warning",
                    "footprint": "warning",
                    "footprint_symbol_mismatch": "warning",
                    "footprint_type_mismatch": "ignore",
                    "hole_clearance": "error",
                    "hole_near_hole": "error",
                    "hole_to_hole": "error",
                    "invalid_outline": "error",
                    "isolated_copper": "warning",
                    "item_on_disabled_layer": "error",
                    "items_not_allowed": "error",
                    "length_out_of_range": "error",
                    "lib_footprint_issues": "ignore",
                    "lib_footprint_mismatch": "ignore",
                    "malformed_courtyard": "error",
                    "microvia_drill_out_of_range": "error",
                    "missing_courtyard": "ignore",
                    "missing_footprint": "warning",
                    "net_conflict": "warning",
                    "npth_inside_courtyard": "ignore",
                    "padstack": "warning",
                    "pth_inside_courtyard": "ignore",
                    "shorting_items": "error",
                    "silk_edge_clearance": "warning",
                    "silk_over_copper": "warning",
                    "silk_overlap": "warning",
                    "skew_out_of_range": "error",
                    "solder_mask_bridge": "error",
                    "starved_thermal": "error",
                    "text_height": "warning",
                    "text_thickness": "warning",
                    "through_hole_pad_without_hole": "error",
                    "too_many_vias": "error",
                    "track_dangling": "warning",
                    "track_width": "error",
                    "tracks_crossing": "error",
                    "unconnected_items": "error",
                    "unresolved_variable": "error",
                    "via_dangling": "warning",
                    "via_diameter": "error",
                    "via_hole_larger_than_pad": "error",
                    "zones_intersect": "error"
                },
                "rules": {
                    "allow_blind_buried_vias": False,
                    "allow_microvias": False,
                    "max_error": 0.005,
                    "min_clearance": 0.127,
                    "min_connection": 0.15,
                    "min_copper_edge_clearance": 0.30,
                    "min_hole_clearance": 0.25,
                    "min_hole_to_hole": 0.25,
                    "min_microvia_diameter": 0.2,
                    "min_microvia_drill": 0.1,
                    "min_resolved_spokes": 1,
                    "min_silk_clearance": 0.1,
                    "min_text_height": 0.6,
                    "min_text_thickness": 0.1,
                    "min_through_hole_diameter": 0.25,
                    "min_track_width": 0.127,
                    "min_via_annular_width": 0.10,
                    "min_via_diameter": 0.45,
                    "solder_mask_clearance": 0.025,
                    "solder_mask_min_width": 0.08,
                    "solder_mask_to_copper_clearance": 0.0,
                    "use_height_for_length_calcs": True
                },
                "teardrop_options": [
                    {"td_onpadsmd": True, "td_onroundshapesonly": False, "td_ontrackend": False, "td_onviapad": True}
                ],
                "teardrop_parameters": [],
                "track_widths": [0.0, 0.15, 0.20, 0.30, 0.50, 0.80],
                "tuning_pattern_settings": {},
                "via_dimensions": [
                    {"diameter": 0.0, "drill": 0.0},
                    {"diameter": 0.50, "drill": 0.25},
                    {"diameter": 0.60, "drill": 0.30}
                ],
                "zones_allow_external_fillets": False
            },
            "ipc2581": {"dist": "", "distpn": "", "internal_id": "", "mfg": "", "mpn": ""},
            "layer_presets": [],
            "viewports": []
        },
        "boards": [],
        "cvpcb": {"equivalence_files": []},
        "erc": {
            "erc_exclusions": [],
            "meta": {"version": 0},
            "pin_map": [
                [0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 2],
                [0, 2, 0, 1, 0, 0, 1, 0, 2, 0, 1, 2],
                [0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 1, 2],
                [0, 1, 0, 0, 0, 0, 1, 1, 2, 0, 1, 2],
                [0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 2],
                [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2],
                [1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 2],
                [0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 2],
                [0, 2, 1, 2, 0, 0, 1, 0, 2, 0, 1, 2],
                [0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 2],
                [0, 1, 1, 1, 0, 0, 1, 0, 1, 0, 1, 2],
                [2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2]
            ],
            "rule_severities": {
                "bus_definition_conflict": "error",
                "bus_entry_needed": "error",
                "bus_to_bus_conflict": "error",
                "bus_to_net_conflict": "error",
                "conflicting_netclass": "error",
                "different_unit_footprint": "error",
                "different_unit_net": "error",
                "duplicate_reference": "error",
                "duplicate_sheet_names": "error",
                "endpoint_off_grid": "warning",
                "extra_units": "error",
                "footprint_link_issues": "ignore",
                "four_way_junction": "warning",
                "global_label_dangling": "warning",
                "hier_label_mismatch": "error",
                "label_dangling": "error",
                "lib_symbol_issues": "ignore",
                "lib_symbol_mismatch": "ignore",
                "missing_bidi_pin": "warning",
                "missing_input_pin": "warning",
                "missing_power_pin": "error",
                "missing_unit": "warning",
                "multiple_net_names": "warning",
                "net_not_bus_member": "error",
                "no_connect_connected": "warning",
                "no_connect_dangling": "warning",
                "pin_not_connected": "error",
                "pin_not_driven": "error",
                "pin_to_pin": "warning",
                "power_pin_not_driven": "error",
                "similar_labels": "warning",
                "simulation_model_issue": "ignore",
                "single_global_label": "warning",
                "unannotated": "error",
                "unit_value_mismatch": "error",
                "unresolved_variable": "error",
                "wire_dangling": "error"
            }
        },
        "libraries": {"pinned_footprint_libs": [], "pinned_symbol_libs": []},
        "meta": {"filename": "vls_hw_box.kicad_pro", "version": 1},
        "net_settings": {
            "classes": [
                {
                    "bus_width": 12,
                    "clearance": 0.127,
                    "diff_pair_gap": 0.15,
                    "diff_pair_via_gap": 0.25,
                    "diff_pair_width": 0.2,
                    "line_style": 0,
                    "microvia_diameter": 0.3,
                    "microvia_drill": 0.1,
                    "name": "Default",
                    "pcb_color": "rgba(0, 0, 0, 0.000)",
                    "schematic_color": "rgba(0, 0, 0, 0.000)",
                    "track_width": 0.15,
                    "via_diameter": 0.5,
                    "via_drill": 0.25,
                    "wire_width": 6
                },
                {
                    "bus_width": 12,
                    "clearance": 0.15,
                    "diff_pair_gap": 0.15,
                    "diff_pair_via_gap": 0.25,
                    "diff_pair_width": 0.2,
                    "line_style": 0,
                    "microvia_diameter": 0.3,
                    "microvia_drill": 0.1,
                    "name": "Power",
                    "pcb_color": "rgba(0, 0, 0, 0.000)",
                    "schematic_color": "rgba(0, 0, 0, 0.000)",
                    "track_width": 0.4,
                    "via_diameter": 0.6,
                    "via_drill": 0.3,
                    "wire_width": 6
                }
            ],
            "meta": {"version": 3},
            "net_colors": None,
            "netclass_assignments": {
                "+3V3": "Power",
                "+3V3A": "Power",
                "+5V_BUCK": "Power",
                "+5V_SYS": "Power",
                "+5V_USB_ISO": "Power",
                "+5V_USB_LOCAL": "Power",
                "GND": "Power",
                "GND_USB_ISO": "Power",
                "VIN_DC_RAW": "Power",
                "VIN_FUSED": "Power",
                "VIN_PROT": "Power"
            },
            "netclass_patterns": []
        },
        "pcbnew": {"last_paths": {}, "page_layout_descr_file": ""},
        "schematic": {
            "annotate_start_num": 0,
            "drawing": {
                "dashed_lines_dash_length_ratio": 12.0,
                "dashed_lines_gap_length_ratio": 3.0,
                "default_line_thickness": 6.0,
                "default_text_size": 50.0,
                "field_names": [],
                "intersheets_ref_own_page": False,
                "intersheets_ref_prefix": "",
                "intersheets_ref_short": False,
                "intersheets_ref_show": False,
                "intersheets_ref_suffix": "",
                "junction_size_choice": 3,
                "label_size_ratio": 0.375,
                "operating_point_overlay_i_precision": 3,
                "operating_point_overlay_i_range": "~A",
                "operating_point_overlay_v_precision": 3,
                "operating_point_overlay_v_range": "~V",
                "overbar_offset_ratio": 1.23,
                "pin_symbol_size": 25.0,
                "text_offset_ratio": 0.15
            },
            "legacy_lib_dir": "",
            "legacy_lib_list": [],
            "meta": {"version": 1},
            "net_format_name": "",
            "page_layout_descr_file": "",
            "plot_directory": "",
            "spice_current_sheet_as_root": False,
            "spice_external_command": "spice \"%I\"",
            "spice_model_current_sheet_as_root": True,
            "spice_save_all_currents": False,
            "spice_save_all_dissipations": False,
            "spice_save_all_voltages": False,
            "subpart_first_id": 65,
            "subpart_id_separator": 0
        },
        "sheets": [[det_uuid("root_sheet"), "Root"]],
        "text_variables": {}
    }
    (out_dir / "vls_hw_box.kicad_pro").write_text(json.dumps(pro, indent=2), encoding="utf-8")


def generate_schematic(out_dir: Path) -> None:
    comps = build_components()

    # Check netlist sanity: unique refs and >=2 pins per net
    seen_refs = set()
    net_counts: Dict[str, int] = {}
    for c in comps:
        assert c.ref not in seen_refs, f"Duplicate ref {c.ref}"
        seen_refs.add(c.ref)
        for pnum, net in c.pins.items():
            if net:
                net_counts[net] = net_counts.get(net, 0) + 1
    single_nets = [n for n, cnt in net_counts.items() if cnt < 2]
    assert not single_nets, f"Single-pin dangling nets detected: {single_nets}"

    # Build unique lib_symbols
    lib_syms_sexpr: Dict[str, str] = {}
    lib_pin_tips: Dict[str, Dict[str, Tuple[float, float, str]]] = {}
    comp_sym_id: Dict[str, str] = {}

    for c in comps:
        sid, pins = get_symbol_spec(c)
        comp_sym_id[c.ref] = sid
        if sid not in lib_syms_sexpr:
            sexpr, tips = build_lib_symbol_sexpr(sid, pins)
            lib_syms_sexpr[sid] = sexpr
            lib_pin_tips[sid] = tips

    # Organize schematic layout into clean visual zones on A1 sheet (841 x 594 mm)
    # Section bounding boxes: (title, x0, y0, cols, col_w, row_h)
    sections_cfg = {
        "MCU_CORE":      ("1. STM32H743VIT6 MCU CORE, CLOCKS (25MHz HSE / 32.768kHz LSE) & INTERNAL SWD", 35.56, 35.56, 4, 58.42, 27.94),
        "POWER_DC":      ("2. WIDE-INPUT DC (6-36V) 4-STAGE PROTECTION: PPTC + SMBJ36A + -60V PMOS/ZENER + LM5164 BUCK", 294.64, 35.56, 4, 58.42, 25.40),
        "POWER_3V3":     ("3. POWER ORING (SS34) + 3.3V SY8089 BUCK + VDDA FILTER + CR1220 VBAT RTC", 294.64, 213.36, 4, 58.42, 22.86),
        "STORAGE_SE":    ("4. ANTI-ROLLBACK STORAGE (FM25V10 SPI1 FRAM + W25Q64 QSPI NOR) & ATECC608B SE (REV2 TROPIC01 NOTE)", 558.80, 35.56, 4, 58.42, 27.94),
        "ETHERNET":      ("5. GALVANICALLY ISOLATED ETHERNET (LAN8720AI RMII PHY + HR911105A 1500Vrms MAGJACK + 1nF/2kV MOAT)", 294.64, 345.44, 5, 55.88, 25.40),
        "USB_ISO":       ("6. USB-C SECONDARY PORT + OPTIONAL 2500Vrms ISOLATION (ADuM3160 + B0505S-1WR3 / STD DNP BYPASS)", 584.20, 218.44, 4, 55.88, 27.94),
        "UI_DISPLAY":    ("7. 2.0in ST7789 IPS TFT (SPI4 + FPC ZIF - BOTTOM HOT-PLATE REFLOW ONLY!)", 35.56, 355.60, 4, 55.88, 27.94),
        "UI_BUTTONS":    ("8. PHYSICAL UI: 4x RC-DEBOUNCED BUTTONS (EXTI0..3) + SRV05-4 ESD + 3-POS FAIL-SAFE MODE SWITCH", 35.56, 439.42, 6, 43.18, 22.86),
        "UI_INDICATORS": ("9. BI-COLOR RED/GREEN STATUS LED & PIEZO BUZZER ALARM", 584.20, 449.58, 4, 55.88, 25.40),
    }

    by_sec: Dict[str, List[Component]] = {k: [] for k in sections_cfg}
    for c in comps:
        by_sec[c.section].append(c)

    sch_items: List[str] = []
    wire_items: List[str] = []
    label_items: List[str] = []
    nc_items: List[str] = []
    text_items: List[str] = []

    def add_wire(x1: float, y1: float, x2: float, y2: float, key: str):
        wire_items.append(
            f'  (wire (pts (xy {x1:.4f} {y1:.4f}) (xy {x2:.4f} {y2:.4f}))\n'
            f'    (stroke (width 0) (type default))\n'
            f'    (uuid "{det_uuid("w:" + key)}")\n'
            f'  )'
        )

    def add_label(net: str, x: float, y: float, angle: int, justify: str, key: str):
        label_items.append(
            f'  (global_label "{net}" (shape bidirectional) (at {x:.4f} {y:.4f} {angle})\n'
            f'    (fields_autoplaced yes)\n'
            f'    (effects (font (size 1.0 1.0)) (justify {justify}))\n'
            f'    (uuid "{det_uuid("lbl:" + key)}")\n'
            f'  )'
        )

    def add_nc(x: float, y: float, key: str):
        nc_items.append(
            f'  (no_connect (at {x:.4f} {y:.4f}) (uuid "{det_uuid("nc:" + key)}"))'
        )

    def place_component(c: Component, sx: float, sy: float):
        sx = snap(sx, 2.54)
        sy = snap(sy, 2.54)
        sid = comp_sym_id[c.ref]
        tips = lib_pin_tips[sid]
        # Place component symbol (Note: KiCad schematic Y axis is DOWN, symbol Y axis is UP!)
        # So symbol local (lx, ly) maps to schematic (sx + lx, sy - ly).
        # DNP flag: keep schematic ERC checking everything except mark SKU property clearly!
        dnp_flag = "no"
        pin_uuids = "\n".join(
            f'    (pin "{pnum}" (uuid "{det_uuid(f"pin:{c.ref}:{pnum}")}"))'
            for pnum in tips.keys()
        )
        max_ly = max(abs(t[1]) for t in tips.values()) + 5.08
        sch_items.append(f'''  (symbol (lib_id "{sid}") (at {sx:.4f} {sy:.4f} 0) (unit 1)
    (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp {dnp_flag})
    (uuid "{det_uuid("sym:" + c.ref)}")
    (property "Reference" "{c.ref}" (at {sx:.4f} {sy - max_ly:.4f} 0) (effects (font (size 1.27 1.27))))
    (property "Value" "{c.value}" (at {sx:.4f} {sy + max_ly:.4f} 0) (effects (font (size 1.0 1.0))))
    (property "Footprint" "VLS:{c.footprint}" (at {sx:.4f} {sy:.4f} 0) (effects (font (size 1.0 1.0)) hide))
    (property "Datasheet" "" (at {sx:.4f} {sy:.4f} 0) (effects (font (size 1.0 1.0)) hide))
    (property "LCSC" "{c.lcsc}" (at {sx:.4f} {sy:.4f} 0) (effects (font (size 1.0 1.0)) hide))
    (property "MPN" "{c.mpn}" (at {sx:.4f} {sy:.4f} 0) (effects (font (size 1.0 1.0)) hide))
    (property "SKU" "{c.sku}" (at {sx:.4f} {sy:.4f} 0) (effects (font (size 1.0 1.0)) hide))
{pin_uuids}
    (instances (project "vls_hw_box" (path "/{det_uuid("root_sheet")}" (reference "{c.ref}") (unit 1))))
  )''')

        stub = 7.62
        _, sym_pins = get_symbol_spec(c)
        pin_type_map = {p[0]: p[2] for p in sym_pins}
        for pnum, (lx, ly, side) in tips.items():
            px = round(sx + lx, 4)
            py = round(sy - ly, 4)
            net = c.pins.get(pnum)
            if net is None:
                if pin_type_map.get(pnum) != "no_connect":
                    add_nc(px, py, f"{c.ref}:{pnum}")
            else:
                if side == "L":
                    wx = round(px - stub, 4)
                    add_wire(px, py, wx, py, f"{c.ref}:{pnum}")
                    add_label(net, wx, py, 180, "right", f"{c.ref}:{pnum}")
                else:
                    wx = round(px + stub, 4)
                    add_wire(px, py, wx, py, f"{c.ref}:{pnum}")
                    add_label(net, wx, py, 0, "left", f"{c.ref}:{pnum}")

    # Place each section cleanly without any overlap
    for sec_key, (title, x0, y0, cols, col_w, row_h) in sections_cfg.items():
        text_items.append(
            f'  (text "{title}" (exclude_from_sim no)\n'
            f'    (at {x0:.4f} {y0 - 7.62:.4f} 0)\n'
            f'    (effects (font (size 2.54 2.54) bold) (justify left bottom))\n'
            f'    (uuid "{det_uuid("hdr:" + sec_key)}")\n'
            f'  )'
        )
        sec_comps = by_sec[sec_key]
        if sec_key == "MCU_CORE":
            # Place U0 big MCU on the left of MCU_CORE, then support parts to its right
            u0 = [c for c in sec_comps if c.ref == "U0"][0]
            others = [c for c in sec_comps if c.ref != "U0"]
            place_component(u0, x0 + 38.10, y0 + 81.28)
            for idx, c in enumerate(others):
                col = idx % 3
                row = idx // 3
                place_component(c, x0 + 109.22 + col * 48.26, y0 + 15.24 + row * 27.94)
        elif sec_key == "ETHERNET":
            u6 = [c for c in sec_comps if c.ref == "U6"][0]
            j3 = [c for c in sec_comps if c.ref == "J3"][0]
            others = [c for c in sec_comps if c.ref not in ("U6", "J3")]
            place_component(u6, x0 + 38.10, y0 + 48.26)
            place_component(j3, x0 + 114.30, y0 + 43.18)
            for idx, c in enumerate(others):
                col = idx % 5
                row = idx // 5
                place_component(c, x0 + 25.40 + col * 50.80, y0 + 101.60 + row * 20.32)
        elif sec_key == "USB_ISO":
            big = [c for c in sec_comps if c.ref in ("J2", "U7", "U8")]
            others = [c for c in sec_comps if c.ref not in ("J2", "U7", "U8")]
            bx = x0 + 33.02
            for c in big:
                place_component(c, bx, y0 + 33.02)
                bx += 71.12
            for idx, c in enumerate(others):
                col = idx % 4
                row = idx // 4
                place_component(c, x0 + 25.40 + col * 53.34, y0 + 86.36 + row * 22.86)
        elif sec_key == "UI_DISPLAY":
            j4 = [c for c in sec_comps if c.ref == "J4"][0]
            others = [c for c in sec_comps if c.ref != "J4"]
            place_component(j4, x0 + 35.56, y0 + 30.48)
            for idx, c in enumerate(others):
                place_component(c, x0 + 96.52 + (idx % 2) * 53.34, y0 + 17.78 + (idx // 2) * 25.40)
        else:
            for idx, c in enumerate(sec_comps):
                col = idx % cols
                row = idx // cols
                # Extra vertical spacing for multi-pin ICs in first row
                y_off = 20.32 if row == 0 else 25.40 + row * row_h
                place_component(c, x0 + 25.40 + col * col_w, y0 + y_off)

    # Add power:PWR_FLAG for every power rail fed through passive components (no power_out pin on rail)
    # Note: VCAP1, VCAP2 (U0 power_out), PHY_VDDCR (U6 power_out), ADUM_VDD1 (U7 power_out),
    # +5V_USB_LOCAL (U8 power_out), U1_SW (U1 power_out), U2_SW (U2 power_out) ALREADY have power_out pins!
    pwr_flag_nets = [
        "GND", "GND_USB_ISO", "ETH_CHASSIS_GND",
        "VIN_PROT", "+5V_BUCK", "+5V_SYS", "+5V_USB_ISO",
        "+3V3", "+3V3A", "VBAT"
    ]
    fx0, fy0 = 533.40, 513.08
    text_items.append(
        f'  (text "10. POWER DOMAIN REFERENCE FLAGS (ERC POWER-DRIVEN VERIFICATION)" (exclude_from_sim no)\n'
        f'    (at {fx0:.4f} {fy0 - 7.62:.4f} 0)\n'
        f'    (effects (font (size 2.0 2.0) bold) (justify left bottom))\n'
        f'    (uuid "{det_uuid("hdr:PWR_FLAGS")}")\n'
        f'  )'
    )
    for i, net in enumerate(pwr_flag_nets):
        fx = snap(fx0 + (i % 5) * 35.56 + 10.16, 2.54)
        fy = snap(fy0 + (i // 5) * 20.32 + 7.62, 2.54)
        fref = f"#FLG{i + 1:02d}"
        sch_items.append(f'''  (symbol (lib_id "power:PWR_FLAG") (at {fx:.4f} {fy:.4f} 0) (unit 1)
    (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) (fields_autoplaced yes)
    (uuid "{det_uuid("flg:" + net)}")
    (property "Reference" "{fref}" (at {fx:.4f} {fy - 3.81:.4f} 0) (effects (font (size 1.0 1.0)) hide))
    (property "Value" "PWR_FLAG" (at {fx:.4f} {fy - 2.54:.4f} 0) (effects (font (size 1.0 1.0))))
    (property "Footprint" "" (at {fx:.4f} {fy:.4f} 0) (effects (font (size 1.0 1.0)) hide))
    (property "Datasheet" "" (at {fx:.4f} {fy:.4f} 0) (effects (font (size 1.0 1.0)) hide))
    (pin "1" (uuid "{det_uuid("flgpin:" + net)}"))
    (instances (project "vls_hw_box" (path "/{det_uuid("root_sheet")}" (reference "{fref}") (unit 1))))
  )''')
        add_wire(fx, fy, fx, round(fy + 5.08, 4), f"flg:{net}")
        add_label(net, fx, round(fy + 5.08, 4), 0, "left", f"flg:{net}")

    # 4x Mechanical Mounting Holes (H1..H4, M3 3.2mm NPTH) for 100% Schematic <-> PCB Parity!
    for idx, href in enumerate(("H1", "H2", "H3", "H4")):
        hx = snap(203.20 + idx * 17.78, 2.54)
        hy = snap(378.46, 2.54)
        sch_items.append(f'''  (symbol (lib_id "VLS:MountingHole_3.2mm_M3") (at {hx:.4f} {hy:.4f} 0) (unit 1)
    (exclude_from_sim yes) (in_bom no) (on_board yes) (dnp no)
    (uuid "{det_uuid("sym:" + href)}")
    (property "Reference" "{href}" (at {hx:.4f} {hy - 3.81:.4f} 0) (effects (font (size 1.0 1.0))))
    (property "Value" "M3_3.2mm" (at {hx:.4f} {hy + 3.81:.4f} 0) (effects (font (size 1.0 1.0))))
    (property "Footprint" "VLS:MountingHole_3.2mm_M3" (at {hx:.4f} {hy:.4f} 0) (effects (font (size 0.8 0.8)) hide))
    (property "Datasheet" "" (at {hx:.4f} {hy:.4f} 0) (effects (font (size 0.8 0.8)) hide))
    (instances (project "vls_hw_box" (path "/{det_uuid("root_sheet")}" (reference "{href}") (unit 1))))
  )''')

    # Mandatory Engineering Notes Block on Schematic
    notes = (
        "BTC VLS HARDWARE BOX REV 1.0 — MANDATORY MANUFACTURING & SECURITY NOTES:\\n"
        "1. POWER IRON LAW (J1 C8387 6-36V DC): F1 (1.1A/48V PPTC) -> D1 (SMBJ36A TVS) -> Q1 (FDD5614P -60V/-15A PMOS + D2 BZT52C12 12V Vgs clamp) -> U1 (LM5164DDAR 100V Buck).\\n"
        "2. GALVANIC ISOLATION: HR911105A (1500Vrms Ethernet moat + C34 1nF/2kV) + Optional Pro SKU ADuM3160BRWZ/B0505S-1WR3 (2500Vrms USB moat; populate R36-R39 0R ONLY on Standard SKU!).\\n"
        "3. FPC ASSEMBLY WARNING (J4 AFC01-S12FCA-00): USE BOTTOM HOT-PLATE ONLY IF HAND-SOLDERING — NEVER USE TOP HOT-AIR GUN!\\n"
        "4. FUTURE TROPIC01 MIGRATION (REV 2.0): Spare SPI3 pins PC10(78)/PC11(79)/PC12(80)/PA15(77) reserved for open-silicon TROPIC01 QFN-32 secure element.\\n"
        "5. SWD TAMPER PROTECTION: J5 is internal-only and DNP in production; enable STM32H7 RDP Level 2 after deterministic SHA-256 verification."
    )
    text_items.append(
        f'  (text "{notes}" (exclude_from_sim no)\n'
        f'    (at 35.56 551.18 0)\n'
        f'    (effects (font (size 1.65 1.65)) (justify left top))\n'
        f'    (uuid "{det_uuid("eng_notes")}")\n'
        f'  )'
    )

    all_lib_syms = "\n".join(list(lib_syms_sexpr.values()) + [build_pwr_flag_lib_symbol(), build_mounting_hole_lib_symbol()])

    sch_content = f'''(kicad_sch
  (version 20231120)
  (generator "vls_hw_box_gen")
  (generator_version "1.0")
  (uuid "{det_uuid("root_sheet")}")
  (paper "A1")
  (title_block
    (title "BTC VLS Hardware Box — Rev 1.0")
    (date "2026-12-13")
    (rev "1.0")
    (company "Open-Source Hardware (CERN-OHL-S v2)")
    (comment 1 "STM32H743VIT6 + FM25V10 FRAM + W25Q64 QSPI + ATECC608B SE + LAN8720A/HR911105A + Opt ADuM3160 USB")
    (comment 2 "4-Stage 6-36V DC Protection | 1500Vrms ETH + 2500Vrms Opt USB Isolation | ST7789 2.0in IPS + 4 Buttons + 3-Pos Mode Switch")
  )
  (lib_symbols
{all_lib_syms}
  )
{chr(10).join(text_items)}
{chr(10).join(wire_items)}
{chr(10).join(label_items)}
{chr(10).join(nc_items)}
{chr(10).join(sch_items)}
  (sheet_instances
    (path "/" (page "1"))
  )
)
'''
    write_kicad_pro(out_dir)
    (out_dir / "vls_hw_box.kicad_sch").write_text(sch_content, encoding="utf-8")
    print(f"Generated {out_dir / 'vls_hw_box.kicad_pro'} and {out_dir / 'vls_hw_box.kicad_sch'} ({len(comps)} symbols, {len(net_counts)} nets)")


if __name__ == "__main__":
    out = Path(__file__).resolve().parent.parent
    generate_schematic(out)
