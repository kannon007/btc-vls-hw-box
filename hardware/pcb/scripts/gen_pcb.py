"""Generate KiCad 8 4-layer PCB (vls_hw_box.kicad_pcb), routed nets, 3D models, BOM, CPL, and board_geometry.json.

4-layer stackup (JLCPCB JLC04161H-7628, 1.60mm nominal / 1.72mm max worst-case):
  L1 (F.Cu)   : Primary SMD components, high-current power pours, high-speed 45-deg signals, isolated islands
  L2 (In1.Cu) : Solid GND plane + isolated GND_USB_ISO island (cleared under moats)
  L3 (In2.Cu) : +3V3 power plane (cleared under moats)
  L4 (B.Cu)   : Secondary 45-deg signal routing + GND shield pour (cleared under moats)
"""

import csv
import json
import math
import uuid
from pathlib import Path
from typing import Dict, List, Optional, Tuple

from bom_data import (
    BOARD_CORNER_R,
    BOARD_H,
    BOARD_W,
    MOUNTING_HOLES,
    Component,
    build_components,
)
from gen_3d_models import generate_all_3d_models
from gen_schematic import get_symbol_spec
from router import route_board as route_board_v2

NAMESPACE = uuid.UUID("a19f4520-8d31-41e7-90c2-5f12bb913810")


def det_uuid(key: str) -> str:
    return str(uuid.uuid5(NAMESPACE, key))


def _make_lqfp100():
    pads = []
    for i in range(25):
        pads.append((str(i + 1), "smd", "rect", -7.85, round(-6.0 + i * 0.5, 3), 1.45, 0.28, 0.0))
    for i in range(25):
        pads.append((str(i + 26), "smd", "rect", round(-6.0 + i * 0.5, 3), 7.85, 0.28, 1.45, 0.0))
    for i in range(25):
        pads.append((str(i + 51), "smd", "rect", 7.85, round(6.0 - i * 0.5, 3), 1.45, 0.28, 0.0))
    for i in range(25):
        pads.append((str(i + 76), "smd", "rect", round(6.0 - i * 0.5, 3), -7.85, 0.28, 1.45, 0.0))
    return {"pads": pads, "body": (14.0, 14.0), "crtyd": (-8.80, -8.80, 8.80, 8.80), "pin1_dot": (-6.6, -6.6)}


def _make_qfn24():
    pads = []
    for i in range(6):
        pads.append((str(i + 1), "smd", "rect", -2.00, round(-1.25 + i * 0.5, 3), 0.70, 0.26, 0.0))
    for i in range(6):
        pads.append((str(i + 7), "smd", "rect", round(-1.25 + i * 0.5, 3), 2.00, 0.26, 0.70, 0.0))
    for i in range(6):
        pads.append((str(i + 13), "smd", "rect", 2.00, round(1.25 - i * 0.5, 3), 0.70, 0.26, 0.0))
    for i in range(6):
        pads.append((str(i + 19), "smd", "rect", round(1.25 - i * 0.5, 3), -2.00, 0.26, 0.70, 0.0))
    pads.append(("25", "smd", "rect", 0.0, 0.0, 2.20, 2.20, 0.0))
    return {"pads": pads, "body": (4.0, 4.0), "crtyd": (-2.60, -2.60, 2.60, 2.60), "pin1_dot": (-2.15, -2.15)}


def _make_soic8(xspan=2.70, ep=False):
    pads = []
    for i in range(4):
        pads.append((str(i + 1), "smd", "rect", -xspan, round(-1.905 + i * 1.27, 3), 1.45, 0.60, 0.0))
    for i in range(4):
        pads.append((str(i + 5), "smd", "rect", xspan, round(1.905 - i * 1.27, 3), 1.45, 0.60, 0.0))
    if ep:
        pads.append(("9", "smd", "rect", 0.0, 0.0, 2.30, 3.20, 0.0))
    return {"pads": pads, "body": (xspan * 1.45, 4.9), "crtyd": (-(xspan + 0.95), -2.70, xspan + 0.95, 2.70), "pin1_dot": (-(xspan - 1.05), -2.85)}


def _make_soic16w():
    pads = []
    for i in range(8):
        pads.append((str(i + 1), "smd", "rect", -4.65, round(-4.445 + i * 1.27, 3), 1.50, 0.60, 0.0))
    for i in range(8):
        pads.append((str(i + 9), "smd", "rect", 4.65, round(4.445 - i * 1.27, 3), 1.50, 0.60, 0.0))
    return {"pads": pads, "body": (7.4, 10.2), "crtyd": (-5.65, -5.35, 5.65, 5.35), "pin1_dot": (-3.25, -4.65)}


def _make_fpc12():
    pads = []
    for i in range(12):
        pads.append((str(i + 1), "smd", "rect", round(-2.75 + i * 0.5, 3), -1.60, 0.28, 1.25, 0.0))
    pads.append(("M1", "smd", "rect", -4.10, 0.85, 1.15, 1.60, 0.0))
    pads.append(("M2", "smd", "rect", 4.10, 0.85, 1.15, 1.60, 0.0))
    return {"pads": pads, "body": (8.6, 4.4), "crtyd": (-4.90, -2.45, 4.90, 2.00), "pin1_dot": (-3.40, -1.60)}


def _make_usbc16():
    pads = [
        ("A1", "smd", "rect", -4.045,  3.25, 1.45, 0.60, 0.0),
        ("A4", "smd", "rect", -4.045,  2.45, 1.45, 0.60, 0.0),
        ("B8", "smd", "rect", -4.045,  1.75, 1.45, 0.30, 0.0),
        ("A5", "smd", "rect", -4.045,  1.25, 1.45, 0.30, 0.0),
        ("B7", "smd", "rect", -4.045,  0.75, 1.45, 0.30, 0.0),
        ("A6", "smd", "rect", -4.045,  0.25, 1.45, 0.30, 0.0),
        ("A7", "smd", "rect", -4.045, -0.25, 1.45, 0.30, 0.0),
        ("B6", "smd", "rect", -4.045, -0.75, 1.45, 0.30, 0.0),
        ("A8", "smd", "rect", -4.045, -1.25, 1.45, 0.30, 0.0),
        ("B5", "smd", "rect", -4.045, -1.75, 1.45, 0.30, 0.0),
        ("B4", "smd", "rect", -4.045, -2.45, 1.45, 0.60, 0.0),
        ("B1", "smd", "rect", -4.045, -3.25, 1.45, 0.60, 0.0),
        ("S1", "thru_hole", "oval", -3.13,  4.32, 2.10, 1.00, (1.70, 0.60)),
        ("S2", "thru_hole", "oval", -3.13, -4.32, 2.10, 1.00, (1.70, 0.60)),
        ("S3", "thru_hole", "oval",  1.05,  4.32, 1.60, 1.00, (1.20, 0.60)),
        ("S4", "thru_hole", "oval",  1.05, -4.32, 1.60, 1.00, (1.20, 0.60)),
    ]
    npth = [(-2.60, 2.89, 0.65), (-2.60, -2.89, 0.65)]
    return {"pads": pads, "npth": npth, "body": (7.35, 8.94), "crtyd": (-4.95, -5.05, 3.35, 5.05)}


def _make_hr911105a():
    pads = [
        ("1",  "thru_hole", "rect",   -6.65,  4.44, 1.50, 1.50, 0.89),
        ("2",  "thru_hole", "circle", -9.19,  3.18, 1.50, 1.50, 0.89),
        ("3",  "thru_hole", "circle", -6.65,  1.90, 1.50, 1.50, 0.89),
        ("4",  "thru_hole", "circle", -9.19,  0.64, 1.50, 1.50, 0.89),
        ("5",  "thru_hole", "circle", -6.65, -0.64, 1.50, 1.50, 0.89),
        ("6",  "thru_hole", "circle", -9.19, -1.90, 1.50, 1.50, 0.89),
        ("7",  "thru_hole", "circle", -6.65, -3.18, 1.50, 1.50, 0.89),
        ("8",  "thru_hole", "circle", -9.19, -4.44, 1.50, 1.50, 0.89),
        ("9",  "thru_hole", "circle",  4.61,  6.625, 1.50, 1.50, 1.02),
        ("10", "thru_hole", "circle",  4.61,  4.085, 1.50, 1.50, 1.02),
        ("11", "thru_hole", "circle",  4.61, -4.085, 1.50, 1.50, 1.02),
        ("12", "thru_hole", "circle",  4.61, -6.625, 1.50, 1.50, 1.02),
        ("S1", "thru_hole", "circle", -3.34,  7.745, 2.50, 2.50, 1.63),
        ("S2", "thru_hole", "circle", -3.34, -7.745, 2.50, 2.50, 1.63),
    ]
    npth = [(-0.29, 5.715, 3.25), (-0.29, -5.715, 3.25)]
    return {"pads": pads, "npth": npth, "body": (21.4, 15.9), "crtyd": (-10.75, -9.20, 10.70, 9.20)}


FOOTPRINTS: Dict[str, dict] = {
    "LQFP-100_14x14": _make_lqfp100(),
    "QFN-24-EP_4x4":  _make_qfn24(),
    "SOIC-8":         _make_soic8(2.70, False),
    "SOIC-8-208":     _make_soic8(3.40, False),
    "SO-8-EP":        _make_soic8(2.70, True),
    "SOIC-16W":       _make_soic16w(),
    "FPC_12P_0.5mm":  _make_fpc12(),
    "USB_C_16P":      _make_usbc16(),
    "HR911105A":      _make_hr911105a(),
    "TO-252-2": {
        "pads": [
            ("1", "smd", "rect", -2.28,  4.10, 1.35, 2.00, 0.0),
            ("2", "smd", "rect",  0.00, -1.50, 5.60, 5.40, 0.0),
            ("3", "smd", "rect",  2.28,  4.10, 1.35, 2.00, 0.0),
        ],
        "body": (6.6, 9.8), "crtyd": (-3.40, -4.40, 3.40, 5.30), "pin1_dot": (-3.45, 4.10),
    },
    "SOT-23": {
        "pads": [
            ("1", "smd", "rect", -0.95,  1.05, 0.60, 0.85, 0.0),
            ("2", "smd", "rect",  0.95,  1.05, 0.60, 0.85, 0.0),
            ("3", "smd", "rect",  0.00, -1.05, 0.60, 0.85, 0.0),
        ],
        "body": (2.9, 1.4), "crtyd": (-1.55, -1.65, 1.55, 1.65), "pin1_dot": (-1.55, 1.05),
    },
    "SOT-23-5": {
        "pads": [
            ("1", "smd", "rect", -0.95,  1.25, 0.55, 0.95, 0.0),
            ("2", "smd", "rect",  0.00,  1.25, 0.55, 0.95, 0.0),
            ("3", "smd", "rect",  0.95,  1.25, 0.55, 0.95, 0.0),
            ("4", "smd", "rect",  0.95, -1.25, 0.55, 0.95, 0.0),
            ("5", "smd", "rect", -0.95, -1.25, 0.55, 0.95, 0.0),
        ],
        "body": (2.9, 1.6), "crtyd": (-1.55, -1.90, 1.55, 1.90), "pin1_dot": (-1.55, 1.25),
    },
    "SOT-23-6": {
        "pads": [
            ("1", "smd", "rect", -0.95,  1.25, 0.55, 0.95, 0.0),
            ("2", "smd", "rect",  0.00,  1.25, 0.55, 0.95, 0.0),
            ("3", "smd", "rect",  0.95,  1.25, 0.55, 0.95, 0.0),
            ("4", "smd", "rect",  0.95, -1.25, 0.55, 0.95, 0.0),
            ("5", "smd", "rect",  0.00, -1.25, 0.55, 0.95, 0.0),
            ("6", "smd", "rect", -0.95, -1.25, 0.55, 0.95, 0.0),
        ],
        "body": (2.9, 1.6), "crtyd": (-1.55, -1.90, 1.55, 1.90), "pin1_dot": (-1.55, 1.25),
    },
    "WJ15EDGK_2P": {
        "pads": [
            ("1", "thru_hole", "circle", 0.0, -1.905, 2.20, 2.20, 1.30),
            ("2", "thru_hole", "circle", 0.0,  1.905, 2.20, 2.20, 1.30),
        ],
        "body": (7.2, 8.6), "crtyd": (-3.70, -4.40, 3.70, 4.40),
    },
    "SIP-4_B0505S": {
        "pads": [
            ("1", "thru_hole", "circle", -3.81, 0.0, 1.50, 1.50, 0.85),
            ("2", "thru_hole", "circle", -1.27, 0.0, 1.50, 1.50, 0.85),
            ("3", "thru_hole", "circle",  1.27, 0.0, 1.50, 1.50, 0.85),
            ("4", "thru_hole", "circle",  3.81, 0.0, 1.50, 1.50, 0.85),
        ],
        "body": (11.6, 5.8), "crtyd": (-5.90, -2.90, 5.90, 2.90), "pin1_dot": (-5.10, -1.90),
    },
    "SW_TACT_5.1": {
        "pads": [
            ("1", "smd", "rect", -2.55, -1.85, 1.15, 0.85, 0.0),
            ("2", "smd", "rect",  2.55, -1.85, 1.15, 0.85, 0.0),
            ("3", "smd", "rect", -2.55,  1.85, 1.15, 0.85, 0.0),
            ("4", "smd", "rect",  2.55,  1.85, 1.15, 0.85, 0.0),
        ],
        "body": (5.1, 5.1), "crtyd": (-3.30, -2.75, 3.30, 2.75),
    },
    "SW_SLIDE_SP3T": {
        "pads": [
            ("1", "thru_hole", "circle", -3.00, 0.0, 1.40, 1.40, 0.85),
            ("2", "thru_hole", "circle", -1.00, 0.0, 1.40, 1.40, 0.85),
            ("3", "thru_hole", "circle",  1.00, 0.0, 1.40, 1.40, 0.85),
            ("4", "thru_hole", "circle",  3.00, 0.0, 1.40, 1.40, 0.85),
        ],
        "body": (12.6, 4.4), "crtyd": (-6.40, -2.30, 6.40, 2.30),
    },
    "CR1220_SMD": {
        "pads": [
            ("1", "smd", "rect", -6.50, 0.0, 2.00, 2.60, 0.0),
            ("2", "smd", "rect",  0.00, 0.0, 5.40, 5.40, 0.0),
        ],
        "body": (13.0, 12.2), "crtyd": (-7.70, -6.20, 6.60, 6.20),
    },
    "BZ_7525": {
        "pads": [
            ("1", "smd", "rect", -3.40, 0.0, 1.50, 2.40, 0.0),
            ("2", "smd", "rect",  3.40, 0.0, 1.50, 2.40, 0.0),
        ],
        "body": (7.5, 7.5), "crtyd": (-4.30, -3.90, 4.30, 3.90),
    },
    "LED_0606_RG": {
        "pads": [
            ("1", "smd", "rect", -0.60, -0.45, 0.60, 0.50, 0.0),
            ("2", "smd", "rect",  0.60, -0.45, 0.60, 0.50, 0.0),
            ("3", "smd", "rect", -0.60,  0.45, 0.60, 0.50, 0.0),
            ("4", "smd", "rect",  0.60,  0.45, 0.60, 0.50, 0.0),
        ],
        "body": (1.6, 1.6), "crtyd": (-1.10, -0.95, 1.10, 0.95), "pin1_dot": (-1.20, -0.45),
    },
    "PinHeader_2x03_2.54": {
        "pads": [
            ("1", "thru_hole", "rect",   -1.27, -2.54, 1.65, 1.65, 0.95),
            ("2", "thru_hole", "circle",  1.27, -2.54, 1.65, 1.65, 0.95),
            ("3", "thru_hole", "circle", -1.27,  0.00, 1.65, 1.65, 0.95),
            ("4", "thru_hole", "circle",  1.27,  0.00, 1.65, 1.65, 0.95),
            ("5", "thru_hole", "circle", -1.27,  2.54, 1.65, 1.65, 0.95),
            ("6", "thru_hole", "circle",  1.27,  2.54, 1.65, 1.65, 0.95),
        ],
        "body": (5.08, 7.62), "crtyd": (-2.65, -3.90, 2.65, 3.90), "pin1_dot": (-2.65, -2.54),
    },
    "TestPoint_1.5mm": {
        "pads": [("1", "smd", "circle", 0.0, 0.0, 1.40, 1.40, 0.0)],
        "body": (1.5, 1.5), "crtyd": (-0.90, -0.90, 0.90, 0.90),
    },
    "XTAL_3225": {
        "pads": [
            ("1", "smd", "rect", -1.10,  0.85, 1.10, 0.95, 0.0),
            ("2", "smd", "rect",  1.10,  0.85, 1.10, 0.95, 0.0),
            ("3", "smd", "rect",  1.10, -0.85, 1.10, 0.95, 0.0),
            ("4", "smd", "rect", -1.10, -0.85, 1.10, 0.95, 0.0),
        ],
        "body": (3.2, 2.5), "crtyd": (-1.85, -1.50, 1.85, 1.50), "pin1_dot": (-2.05, 0.85),
    },
    "XTAL_3215": {
        "pads": [
            ("1", "smd", "rect", -1.25, 0.0, 1.00, 1.60, 0.0),
            ("2", "smd", "rect",  1.25, 0.0, 1.00, 1.60, 0.0),
        ],
        "body": (3.2, 1.5), "crtyd": (-1.90, -0.95, 1.90, 0.95),
    },
    "L_6045": {
        "pads": [
            ("1", "smd", "rect", -2.35, 0.0, 1.60, 4.80, 0.0),
            ("2", "smd", "rect",  2.35, 0.0, 1.60, 4.80, 0.0),
        ],
        "body": (6.0, 6.0), "crtyd": (-3.30, -3.15, 3.30, 3.15),
    },
    "L_4030": {
        "pads": [
            ("1", "smd", "rect", -1.50, 0.0, 1.20, 3.40, 0.0),
            ("2", "smd", "rect",  1.50, 0.0, 1.20, 3.40, 0.0),
        ],
        "body": (4.0, 4.0), "crtyd": (-2.25, -2.15, 2.25, 2.15),
    },
    "F_1812": {
        "pads": [
            ("1", "smd", "rect", -2.10, 0.0, 1.35, 3.10, 0.0),
            ("2", "smd", "rect",  2.10, 0.0, 1.35, 3.10, 0.0),
        ],
        "body": (4.5, 3.2), "crtyd": (-2.95, -1.80, 2.95, 1.80),
    },
    "F_1206": {
        "pads": [
            ("1", "smd", "rect", -1.55, 0.0, 1.00, 1.65, 0.0),
            ("2", "smd", "rect",  1.55, 0.0, 1.00, 1.65, 0.0),
        ],
        "body": (3.2, 1.6), "crtyd": (-2.20, -1.00, 2.20, 1.00),
    },
    "D_SMB": {
        "pads": [
            ("1", "smd", "rect", -2.20, 0.0, 1.65, 2.15, 0.0),
            ("2", "smd", "rect",  2.20, 0.0, 1.65, 2.15, 0.0),
        ],
        "body": (4.6, 3.6), "crtyd": (-3.20, -1.95, 3.20, 1.95), "diode_k": True,
    },
    "D_SMA": {
        "pads": [
            ("1", "smd", "rect", -2.05, 0.0, 1.50, 1.70, 0.0),
            ("2", "smd", "rect",  2.05, 0.0, 1.50, 1.70, 0.0),
        ],
        "body": (4.3, 2.6), "crtyd": (-2.95, -1.45, 2.95, 1.45), "diode_k": True,
    },
    "D_SOD123": {
        "pads": [
            ("1", "smd", "rect", -1.65, 0.0, 0.90, 1.15, 0.0),
            ("2", "smd", "rect",  1.65, 0.0, 0.90, 1.15, 0.0),
        ],
        "body": (2.7, 1.6), "crtyd": (-2.25, -0.95, 2.25, 0.95), "diode_k": True,
    },
    "R_1206": {
        "pads": [
            ("1", "smd", "rect", -1.68, 0.0, 0.76, 1.65, 0.0),
            ("2", "smd", "rect",  1.68, 0.0, 0.76, 1.65, 0.0),
        ],
        "body": (3.2, 1.6), "crtyd": (-2.15, -0.90, 2.15, 0.90),
    },
    "C_1206": {
        "pads": [
            ("1", "smd", "rect", -1.68, 0.0, 0.76, 1.65, 0.0),
            ("2", "smd", "rect",  1.68, 0.0, 0.76, 1.65, 0.0),
        ],
        "body": (3.2, 1.6), "crtyd": (-2.15, -0.90, 2.15, 0.90),
    },
    "C_0805": {
        "pads": [
            ("1", "smd", "rect", -0.95, 0.0, 0.85, 1.25, 0.0),
            ("2", "smd", "rect",  0.95, 0.0, 0.85, 1.25, 0.0),
        ],
        "body": (2.0, 1.25), "crtyd": (-1.50, -0.80, 1.50, 0.80),
    },
    "C_0603": {
        "pads": [
            ("1", "smd", "rect", -0.80, 0.0, 0.75, 0.90, 0.0),
            ("2", "smd", "rect",  0.80, 0.0, 0.75, 0.90, 0.0),
        ],
        "body": (1.6, 0.8), "crtyd": (-1.30, -0.60, 1.30, 0.60),
    },
    "FB_0603": {
        "pads": [
            ("1", "smd", "rect", -0.80, 0.0, 0.75, 0.90, 0.0),
            ("2", "smd", "rect",  0.80, 0.0, 0.75, 0.90, 0.0),
        ],
        "body": (1.6, 0.8), "crtyd": (-1.30, -0.60, 1.30, 0.60),
    },
    "R_0402": {
        "pads": [
            ("1", "smd", "rect", -0.50, 0.0, 0.50, 0.55, 0.0),
            ("2", "smd", "rect",  0.50, 0.0, 0.50, 0.55, 0.0),
        ],
        "body": (1.0, 0.5), "crtyd": (-0.85, -0.45, 0.85, 0.45),
    },
    "C_0402": {
        "pads": [
            ("1", "smd", "rect", -0.50, 0.0, 0.50, 0.55, 0.0),
            ("2", "smd", "rect",  0.50, 0.0, 0.50, 0.55, 0.0),
        ],
        "body": (1.0, 0.5), "crtyd": (-0.85, -0.45, 0.85, 0.45),
    },
}


def xform_pt(lx: float, ly: float, cx: float, cy: float, rot_deg: float) -> Tuple[float, float]:
    rad = math.radians(rot_deg)
    c, s = math.cos(rad), math.sin(rad)
    return (round(cx + lx * c + ly * s, 4), round(cy - lx * s + ly * c, 4))


def comp_world_bbox(c: Component, pad_margin: float = 0.0) -> Tuple[float, float, float, float]:
    fp = FOOTPRINTS[c.footprint]
    x1, y1, x2, y2 = fp["crtyd"]
    pts = [
        xform_pt(x1, y1, c.x, c.y, c.rot),
        xform_pt(x2, y1, c.x, c.y, c.rot),
        xform_pt(x1, y2, c.x, c.y, c.rot),
        xform_pt(x2, y2, c.x, c.y, c.rot),
    ]
    xs = [p[0] for p in pts]
    ys = [p[1] for p in pts]
    return (min(xs) - pad_margin, min(ys) - pad_margin, max(xs) + pad_margin, max(ys) + pad_margin)


def resolve_courtyard_overlaps(comps: List[Component]) -> None:
    """Apply production-grade functional floorplanning & verify ZERO courtyard/mounting-hole overlaps.

    Mechanical anchors (J1, J2, J3, J4, SW1-SW5, D9, BZ1, H1-H4) are strictly LOCKED to board_geometry.json!
    """
    for c in comps:
        # ---- LOCKED MECHANICAL ANCHORS (DO NOT MOVE — 20/20 ENCLOSURE TOLERANCE LOCK) ----
        if c.ref == "J1":
            c.x, c.y, c.rot = 81.0, 13.5, 0
        elif c.ref == "J3":
            c.x, c.y, c.rot = 74.3, 28.5, 0
        elif c.ref == "J2":
            c.x, c.y, c.rot = 81.65, 51.0, 0
        elif c.ref == "SW5":
            c.x, c.y, c.rot = 3.5, 31.0, 90
        elif c.ref == "J4":
            c.x, c.y, c.rot = 29.5, 47.0, 0
        elif c.ref == "D9":
            c.x, c.y, c.rot = 8.2, 5.2, 0
        elif c.ref == "BZ1":
            c.x, c.y, c.rot = 16.5, 5.5, 0
        elif c.ref == "SW1":
            c.x, c.y, c.rot = 14.0, 58.0, 0
        elif c.ref == "SW2":
            c.x, c.y, c.rot = 26.0, 58.0, 0
        elif c.ref == "SW3":
            c.x, c.y, c.rot = 38.0, 58.0, 0
        elif c.ref == "SW4":
            c.x, c.y, c.rot = 50.0, 58.0, 0

        # ---- TEXTBOOK STRAIGHT-LINE 6-36V -> 5V -> 3.3V POWER TREE (TOP EDGE) ----
        elif c.ref == "F1":
            c.x, c.y, c.rot = 74.2, 9.2, 180      # Pin 1 right -> J1.1, Pin 2 left -> Q1.2/D1.1
        elif c.ref == "D1":
            c.x, c.y, c.rot = 73.8, 15.2, 0       # Pin 1 left -> VIN_FUSED, Pin 2 right -> GND
        elif c.ref == "Q1":
            c.x, c.y, c.rot = 66.2, 10.0, 270     # Drain tab right -> VIN_FUSED, Source left -> VIN_PROT
        elif c.ref == "D2":
            c.x, c.y, c.rot = 66.0, 16.0, 0
        elif c.ref == "C1":
            c.x, c.y, c.rot = 59.0, 5.4, 0        # Pin 1 left -> U1.2 VIN_PROT
        elif c.ref == "C2":
            c.x, c.y, c.rot = 59.0, 7.6, 0        # HF bypass right beside U1.2 VIN_PROT
        elif c.ref == "R3":
            c.x, c.y, c.rot = 59.4, 9.6, 0
        elif c.ref == "R4":
            c.x, c.y, c.rot = 59.4, 11.2, 0
        elif c.ref == "R5":
            c.x, c.y, c.rot = 59.4, 12.8, 0
        elif c.ref == "R1":
            c.x, c.y, c.rot = 59.6, 15.2, 0
        elif c.ref == "R2":
            c.x, c.y, c.rot = 59.6, 16.8, 0
        elif c.ref == "U1":
            c.x, c.y, c.rot = 53.5, 10.0, 180     # VIN_PROT right facing Q1/C1/C2, U1_SW left facing L1!
        elif c.ref == "C3":
            c.x, c.y, c.rot = 50.8, 13.8, 0       # Tight bootstrap cap right below U1.7/8
        elif c.ref == "R6":
            c.x, c.y, c.rot = 54.0, 14.8, 0
        elif c.ref == "R7":
            c.x, c.y, c.rot = 54.0, 16.4, 0
        elif c.ref == "R8":
            c.x, c.y, c.rot = 54.0, 18.0, 0
        elif c.ref == "L1":
            c.x, c.y, c.rot = 45.5, 8.2, 180      # L1.1 right -> U1_SW, L1.2 left -> +5V_BUCK
        elif c.ref == "C4":
            c.x, c.y, c.rot = 39.8, 5.8, 180      # Pin 1 right -> L1.2 +5V_BUCK
        elif c.ref == "C5":
            c.x, c.y, c.rot = 39.8, 8.2, 180      # Pin 1 right -> L1.2 +5V_BUCK
        elif c.ref == "D3":
            c.x, c.y, c.rot = 44.5, 14.6, 0       # Pin 2 right -> +5V_BUCK, Pin 1 left -> +5V_SYS
        elif c.ref == "C6":
            c.x, c.y, c.rot = 38.6, 11.4, 0       # +5V_SYS input bypass right next to U2.4
        elif c.ref == "U2":
            c.x, c.y, c.rot = 33.8, 7.6, 270      # +5V_SYS right facing C6/D3, U2_SW left facing L2!
        elif c.ref == "R9":
            c.x, c.y, c.rot = 35.6, 11.2, 0
        elif c.ref == "R10":
            c.x, c.y, c.rot = 33.2, 11.2, 0
        elif c.ref == "R11":
            c.x, c.y, c.rot = 33.2, 12.6, 0
        elif c.ref == "L2":
            c.x, c.y, c.rot = 28.0, 7.0, 180      # L2.1 right -> U2_SW, L2.2 left -> +3V3
        elif c.ref == "C7":
            c.x, c.y, c.rot = 23.0, 5.6, 180      # Pin 1 right -> L2.2 +3V3
        elif c.ref == "C8":
            c.x, c.y, c.rot = 23.0, 8.2, 180      # Pin 1 right -> L2.2 +3V3

        # ---- MCU CORE, DECOUPLING & SYMMETRIC CRYSTALS ----
        elif c.ref == "U0":
            c.x, c.y, c.rot = 35.5, 30.5, 0
        elif c.ref == "C13":
            c.x, c.y, c.rot = 28.5, 19.2, 0
        elif c.ref == "R51":
            c.x, c.y, c.rot = 32.0, 18.6, 0
        elif c.ref == "C20":
            c.x, c.y, c.rot = 37.8, 18.8, 0       # Close to U0.100 VDD
        elif c.ref == "R12":
            c.x, c.y, c.rot = 46.8, 18.2, 0
        elif c.ref == "R13":
            c.x, c.y, c.rot = 46.8, 19.8, 0
        elif c.ref == "C12":
            c.x, c.y, c.rot = 43.2, 19.8, 0
        elif c.ref == "C15":
            c.x, c.y, c.rot = 46.8, 22.0, 0       # Tight VCAP2 (U0.73)
        elif c.ref == "C19":
            c.x, c.y, c.rot = 46.8, 24.0, 0       # Tight VDD (U0.75)
        elif c.ref == "C14":
            c.x, c.y, c.rot = 43.2, 42.4, 0       # Tight VCAP1 (U0.48)
        elif c.ref == "C18":
            c.x, c.y, c.rot = 39.2, 42.4, 0       # Tight VDD (U0.50)
        elif c.ref == "FB1":
            c.x, c.y, c.rot = 22.5, 19.2, 0
        elif c.ref == "C9":
            c.x, c.y, c.rot = 22.5, 21.4, 0
        elif c.ref == "C10":
            c.x, c.y, c.rot = 22.5, 23.4, 0
        elif c.ref == "C16":
            c.x, c.y, c.rot = 24.4, 22.2, 0       # Tight VDD (U0.11)
        elif c.ref == "C17":
            c.x, c.y, c.rot = 23.4, 32.4, 0       # Tight VDD (U0.27), clear of U0.20/22/24 fanout!
        elif c.ref == "R50":
            c.x, c.y, c.rot = 23.4, 34.0, 0       # Direct beside U0.14 NRST, clear of U0 fanout & D5!
        elif c.ref == "C25":
            c.x, c.y, c.rot = 23.6, 39.2, 0       # Clear of U0.20/22/24 fanout lane!
        elif c.ref == "Y1":
            c.x, c.y, c.rot = 21.2, 28.5, 0       # 25MHz HSE directly facing U0.12/13
        elif c.ref == "C21":
            c.x, c.y, c.rot = 21.2, 25.4, 0
        elif c.ref == "C22":
            c.x, c.y, c.rot = 21.2, 31.6, 0
        elif c.ref == "Y2":
            c.x, c.y, c.rot = 18.2, 28.5, 90      # 32.768kHz LSE directly facing U0.8/9
        elif c.ref == "C23":
            c.x, c.y, c.rot = 18.2, 25.2, 0
        elif c.ref == "C24":
            c.x, c.y, c.rot = 18.2, 31.8, 0

        # ---- STORAGE & SECURE ELEMENT (U3 FRAM, U4 QSPI, U5 ATECC608B) ----
        elif c.ref == "U3":
            c.x, c.y, c.rot = 11.5, 19.8, 0
        elif c.ref == "C26":
            c.x, c.y, c.rot = 17.4, 18.0, 0
        elif c.ref == "R52":
            c.x, c.y, c.rot = 17.4, 19.8, 0
        elif c.ref == "R53":
            c.x, c.y, c.rot = 17.4, 21.6, 0
        elif c.ref == "R54":
            c.x, c.y, c.rot = 13.0, 24.2, 0
        elif c.ref == "U4":
            c.x, c.y, c.rot = 26.5, 14.2, 0
        elif c.ref == "C27":
            c.x, c.y, c.rot = 33.2, 14.5, 0
        elif c.ref == "R55":
            c.x, c.y, c.rot = 22.8, 10.6, 0
        elif c.ref == "U5":
            c.x, c.y, c.rot = 12.2, 29.0, 0
        elif c.ref == "R56":
            c.x, c.y, c.rot = 10.5, 33.2, 0
        elif c.ref == "R57":
            c.x, c.y, c.rot = 13.5, 33.2, 0
        elif c.ref == "C28":
            c.x, c.y, c.rot = 17.5, 34.4, 0
        elif c.ref == "D5":
            c.x, c.y, c.rot = 22.6, 36.8, 0
        elif c.ref == "C11":
            c.x, c.y, c.rot = 25.6, 40.4, 0
        elif c.ref == "BT1":
            c.x, c.y, c.rot = 14.2, 43.8, 0

        # ---- ISOLATED ETHERNET PHY (U6 ROTATED 270°: MDI->RIGHT, XTAL->UP, RMII->LEFT/BOT!) ----
        elif c.ref == "U6":
            c.x, c.y, c.rot = 55.0, 30.0, 270
        elif c.ref == "Y3":
            c.x, c.y, c.rot = 54.5, 22.8, 0       # Directly above U6.4/5 PHY_XTAL1/2!
        elif c.ref == "C29":
            c.x, c.y, c.rot = 51.3, 22.0, 0
        elif c.ref == "C30":
            c.x, c.y, c.rot = 51.3, 23.6, 0
        elif c.ref == "C31":
            c.x, c.y, c.rot = 51.3, 25.2, 0       # Tight VDDCR cap next to U6.6
        elif c.ref == "C32":
            c.x, c.y, c.rot = 58.2, 22.2, 0
        elif c.ref == "C33":
            c.x, c.y, c.rot = 58.2, 23.8, 0       # Tight VDD cap next to U6.1
        elif c.ref == "C36":
            c.x, c.y, c.rot = 61.2, 25.2, 0       # HR911105A TCT bypass
        elif c.ref == "R22":
            c.x, c.y, c.rot = 61.2, 26.8, 0       # Precision 12.1k RBIAS right beside U6.24
        # Ordered top-to-bottom matching U6 MDI pins (RXP, RXN, TXP, TXN) & J3 MagJack! (rot=180 -> Pin 2 faces U6!)
        elif c.ref == "R25":
            c.x, c.y, c.rot = 61.2, 28.25, 180    # ETH_RXP 49.9R
        elif c.ref == "R26":
            c.x, c.y, c.rot = 61.2, 29.60, 180    # ETH_RXN 49.9R
        elif c.ref == "R23":
            c.x, c.y, c.rot = 61.2, 31.00, 180    # ETH_TXP 49.9R
        elif c.ref == "R24":
            c.x, c.y, c.rot = 61.2, 32.35, 180    # ETH_TXN 49.9R
        elif c.ref == "C37":
            c.x, c.y, c.rot = 61.2, 33.80, 0      # HR911105A RCT bypass
        elif c.ref == "R27":
            c.x, c.y, c.rot = 61.2, 35.20, 0      # RJ45 Green LED 330R
        elif c.ref == "R28":
            c.x, c.y, c.rot = 61.2, 36.60, 0      # RJ45 Yellow LED 330R
        # Clean ordered 50MHz RMII 33R series damping bank between U0 (left) and U6 (right)!
        # Rotate R14/R16/R17/R18 180 deg so MCU-side Pin 2 faces LEFT (U0) and PHY-side Pin 1 faces RIGHT (U6) -> ZERO crossovers!
        elif c.ref in ("R18", "R17", "R16", "R14", "R19", "R20", "R21"):
            ymap = {
                "R18": 27.00,  # RXD1
                "R17": 28.50,  # RXD0
                "R16": 30.00,  # CRS_DV
                "R14": 31.75,  # REF_CLK
                "R19": 33.50,  # TX_EN
                "R20": 35.00,  # TXD0
                "R21": 36.50,  # TXD1
            }
            c.x, c.y = 48.2, ymap[c.ref]
            c.rot = 180 if c.ref in ("R14", "R16", "R17", "R18") else 0
        elif c.ref == "R15":
            c.x, c.y, c.rot = 51.2, 38.6, 0       # MDIO pull-up (open corridor below RMII bank!)
        elif c.ref == "R29":
            c.x, c.y, c.rot = 51.3, 35.4, 0       # PHYAD0=0 strap
        elif c.ref == "R60":
            c.x, c.y, c.rot = 51.3, 37.0, 0       # PHY_NRST pull-up
        elif c.ref == "C35":
            c.x, c.y, c.rot = 54.4, 36.2, 0       # PHY_NRST cap
        elif c.ref == "R58":
            c.x, c.y, c.rot = 57.4, 35.2, 0       # nINTSEL=0 strap
        elif c.ref == "R59":
            c.x, c.y, c.rot = 57.4, 36.8, 0       # REGOFF=0 strap
        elif c.ref == "C34":
            c.x, c.y, c.rot = 69.2, 18.4, 0       # 1nF 2kV ETH moat bridge

        # ---- USB 2500Vrms ISOLATION MOAT (X=64.0 LOCKED FOR >=2.60mm 4-LAYER CREEPAGE!) ----
        elif c.ref == "R39":
            c.x, c.y, c.rot = 64.0, 41.3, 0       # 0R STD bypass D-
        elif c.ref == "R38":
            c.x, c.y, c.rot = 64.0, 43.2, 0       # 0R STD bypass D+
        elif c.ref == "U7":
            c.x, c.y, c.rot = 64.0, 49.6, 180     # ADuM3160 straddling 2500Vrms moat
        elif c.ref == "R36":
            c.x, c.y, c.rot = 64.0, 56.0, 0       # 0R STD bypass VBUS
        elif c.ref == "R37":
            c.x, c.y, c.rot = 64.0, 57.9, 0       # 0R STD bypass GND
        elif c.ref == "U8":
            c.x, c.y, c.rot = 64.0, 61.9, 180     # B0505S-1WR3 straddling moat
        # Local side of USB moat (strictly X <= 57.5)
        elif c.ref == "C40":
            c.x, c.y, c.rot = 55.8, 44.5, 0
        elif c.ref == "R35":
            c.x, c.y, c.rot = 55.8, 46.40, 0      # Dead-straight to U7.10 USB_LOC_DP!
        elif c.ref == "R34":
            c.x, c.y, c.rot = 55.8, 47.70, 0      # Dead-straight to U7.11 USB_LOC_DM!
        elif c.ref == "D4":
            c.x, c.y, c.rot = 55.8, 52.2, 270     # Pin 1 (+5V_SYS) UP, Pin 2 (+5V_USB_LOCAL) DOWN!
        elif c.ref == "C42":
            c.x, c.y, c.rot = 55.8, 56.6, 0
        elif c.ref == "R61":
            c.x, c.y, c.rot = 55.8, 58.6, 0
        elif c.ref == "R62":
            c.x, c.y, c.rot = 55.8, 60.2, 0
        # Isolated side of USB moat (strictly X >= 70.0)
        elif c.ref == "C38":
            c.x, c.y, c.rot = 71.2, 43.0, 0
        elif c.ref == "C39":
            c.x, c.y, c.rot = 71.2, 44.6, 0
        elif c.ref == "R32":
            c.x, c.y, c.rot = 71.4, 46.40, 180    # Dead-straight to U7.7 USB_ISO_DP!
        elif c.ref == "R33":
            c.x, c.y, c.rot = 71.4, 47.70, 180    # Dead-straight to U7.6 USB_ISO_DM!
        elif c.ref == "C41":
            c.x, c.y, c.rot = 71.2, 50.2, 0
        elif c.ref == "R30":
            c.x, c.y, c.rot = 71.0, 52.8, 0
        elif c.ref == "R31":
            c.x, c.y, c.rot = 71.0, 54.4, 0
        elif c.ref == "F2":
            c.x, c.y, c.rot = 74.6, 44.6, 90
        elif c.ref == "D6":
            c.x, c.y, c.rot = 74.6, 49.4, 90
        elif c.ref == "D7":
            c.x, c.y, c.rot = 74.2, 55.2, 0

        # ---- PHYSICAL UI, LED, BUZZER, SWD ----
        elif c.ref == "D10":
            c.x, c.y, c.rot = 4.5, 14.5, 90
        elif c.ref == "Q2":
            c.x, c.y, c.rot = 11.5, 13.2, 0
        elif c.ref == "R78":
            c.x, c.y, c.rot = 16.5, 13.2, 0
        elif c.ref == "R74":
            c.x, c.y, c.rot = 7.6, 27.0, 0
        elif c.ref == "C47":
            c.x, c.y, c.rot = 7.6, 28.6, 0
        elif c.ref == "R75":
            c.x, c.y, c.rot = 7.6, 30.2, 0
        elif c.ref == "C48":
            c.x, c.y, c.rot = 7.6, 31.8, 0
        elif c.ref == "R63":
            c.x, c.y, c.rot = 36.5, 45.2, 0
        elif c.ref == "R65":
            c.x, c.y, c.rot = 36.5, 47.0, 0
        elif c.ref == "Q3":
            c.x, c.y, c.rot = 40.5, 47.2, 0
        elif c.ref == "R64":
            c.x, c.y, c.rot = 40.5, 44.2, 0
        elif c.ref == "J5":
            c.x, c.y, c.rot = 48.0, 46.8, 0
        elif c.ref == "TP1":
            c.x, c.y, c.rot = 44.0, 49.5, 0
        elif c.ref == "D8":
            c.x, c.y, c.rot = 33.5, 52.8, 0
        elif c.ref in ("R66", "R70", "C43"):
            off = {"R66": -2.5, "R70": 0.0, "C43": 2.5}[c.ref]
            c.x, c.y, c.rot = 14.0 + off, 53.0, 0
        elif c.ref in ("R67", "R71", "C44"):
            off = {"R67": -2.5, "R71": 0.0, "C44": 2.5}[c.ref]
            c.x, c.y, c.rot = 26.0 + off, 53.0, 0
        elif c.ref in ("R68", "R72", "C45"):
            off = {"R68": -2.5, "R72": 0.0, "C45": 2.5}[c.ref]
            c.x, c.y, c.rot = 39.5 + off, 53.0, 0
        elif c.ref in ("R69", "R73", "C46"):
            off = {"R69": -2.5, "R73": 0.0, "C46": 2.5}[c.ref]
            c.x, c.y, c.rot = 50.0 + off, 53.0, 0
        elif c.ref == "R76":
            c.x, c.y, c.rot = 8.2, 8.4, 0
        elif c.ref == "R77":
            c.x, c.y, c.rot = 8.2, 10.2, 0

    overlaps = []
    for i in range(len(comps)):
        a = comps[i]
        ax1, ay1, ax2, ay2 = comp_world_bbox(a)
        for j in range(i + 1, len(comps)):
            b = comps[j]
            bx1, by1, bx2, by2 = comp_world_bbox(b)
            if ax1 < bx2 and ax2 > bx1 and ay1 < by2 and ay2 > by1:
                overlaps.append((a.ref, b.ref, (ax1, ay1, ax2, ay2), (bx1, by1, bx2, by2)))
        for hname, hx, hy in MOUNTING_HOLES:
            if ax1 < hx + 2.8 and ax2 > hx - 2.8 and ay1 < hy + 2.8 and ay2 > hy - 2.8:
                overlaps.append((a.ref, hname, (ax1, ay1, ax2, ay2), (hx - 2.8, hy - 2.8, hx + 2.8, hy + 2.8)))

    if overlaps:
        for o in overlaps[:20]:
            print("OVERLAP:", o)
        raise RuntimeError(f"Detected {len(overlaps)} courtyard/hole overlaps!")


def _collect_all_exposed_boxes(comps: List[Component]) -> List[Tuple[float, float, float, float]]:
    """Return every exposed copper pad / NPTH / mounting hole bounding box in world coordinates."""
    boxes = []
    for c in comps:
        fp = FOOTPRINTS[c.footprint]
        for _, _, _, lx, ly, pw, ph, _ in fp["pads"]:
            wx, wy = xform_pt(lx, ly, c.x, c.y, c.rot)
            ww, hh = (ph, pw) if int(round(c.rot)) % 180 == 90 else (pw, ph)
            boxes.append((wx - ww * 0.5, wy - hh * 0.5, wx + ww * 0.5, wy + hh * 0.5))
        for nx, ny, nd in fp.get("npth", []):
            wx, wy = xform_pt(nx, ny, c.x, c.y, c.rot)
            r = nd * 0.5
            boxes.append((wx - r, wy - r, wx + r, wy + r))
    for _, hx, hy in MOUNTING_HOLES:
        boxes.append((hx - 2.1, hy - 2.1, hx + 2.1, hy + 2.1))
    return boxes


def _seg_clear_of_boxes(ax: float, ay: float, bx: float, by: float, boxes: List[Tuple[float, float, float, float]], margin: float = 0.25) -> bool:
    """Verify silkscreen segment (ax,ay)->(bx,by) clears board edge & every exposed pad by >= margin."""
    if min(ax, bx) < 0.75 or max(ax, bx) > BOARD_W - 0.75 or min(ay, by) < 0.75 or max(ay, by) > BOARD_H - 0.75:
        return False
    sx1, sy1, sx2, sy2 = min(ax, bx) - margin, min(ay, by) - margin, max(ax, bx) + margin, max(ay, by) + margin
    for px1, py1, px2, py2 in boxes:
        if sx1 < px2 and sx2 > px1 and sy1 < py2 and sy2 > py1:
            return False
    return True


def _rect_clear_of_boxes(rx1: float, ry1: float, rx2: float, ry2: float, boxes: List[Tuple[float, float, float, float]], margin: float = 0.28) -> bool:
    if rx1 < 0.90 or rx2 > BOARD_W - 0.90 or ry1 < 0.90 or ry2 > BOARD_H - 0.90:
        return False
    for px1, py1, px2, py2 in boxes:
        if (rx1 - margin) < px2 and (rx2 + margin) > px1 and (ry1 - margin) < py2 and (ry2 + margin) > py1:
            return False
    return True


def _clip_line_outside_boxes_1d(t0: float, t1: float, fixed: float, is_horiz: bool, boxes: List[Tuple[float, float, float, float]], margin: float = 0.26) -> List[Tuple[float, float]]:
    """Split a horizontal or vertical silkscreen line into clean sub-segments that clear every exposed pad."""
    segs = [(min(t0, t1), max(t0, t1))]
    for px1, py1, px2, py2 in boxes:
        if is_horiz:
            if not (py1 - margin <= fixed <= py2 + margin):
                continue
            b0, b1 = px1 - margin, px2 + margin
        else:
            if not (px1 - margin <= fixed <= px2 + margin):
                continue
            b0, b1 = py1 - margin, py2 + margin
        nxt = []
        for a, b in segs:
            if b <= b0 or a >= b1:
                nxt.append((a, b))
            else:
                if a < b0:
                    nxt.append((a, b0))
                if b > b1:
                    nxt.append((b1, b))
        segs = nxt
    return [(a, b) for a, b in segs if (b - a) >= 0.35]


def _build_pad_clipped_silk_outline(c: Component, all_boxes: List[Tuple[float, float, float, float]]) -> List[str]:
    """Generate crisp, pad-clipped F.SilkS body outline, Pin-1 dot, and diode cathode bar (0 silk_over_copper!)."""
    fp = FOOTPRINTS[c.footprint]
    if c.footprint in ("R_0402", "C_0402", "C_0603", "FB_0603", "TestPoint_1.5mm"):
        return []

    bw, bh = fp["body"]
    hw, hh = bw * 0.5, bh * 0.5
    # Footprint-local coordinates of the 4 body rectangle edges -> transform to world, clip against ALL exposed pads, transform back!
    out: List[str] = []
    rad = math.radians(-c.rot)
    ca, sa = math.cos(rad), math.sin(rad)

    def world_to_local(wx: float, wy: float) -> Tuple[float, float]:
        dx, dy = wx - c.x, wy - c.y
        return (round(dx * ca + dy * sa, 4), round(-dx * sa + dy * ca, 4))

    corners = [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)]
    w_corners = [xform_pt(lx, ly, c.x, c.y, c.rot) for lx, ly in corners]

    idx = 0
    for i in range(4):
        ax, ay = w_corners[i]
        bx, by = w_corners[(i + 1) % 4]
        # Clamp strictly inside board edge (0.65mm margin)
        if abs(ay - by) < 1e-3:
            fixed_y = ay
            if fixed_y < 0.75 or fixed_y > BOARD_H - 0.75:
                continue
            xa, xb = max(0.75, min(ax, bx)), min(BOARD_W - 0.75, max(ax, bx))
            for s0, s1 in _clip_line_outside_boxes_1d(xa, xb, fixed_y, True, all_boxes, 0.28):
                la = world_to_local(s0, fixed_y)
                lb = world_to_local(s1, fixed_y)
                idx += 1
                out.append(
                    f'    (fp_line (start {la[0]:.3f} {la[1]:.3f}) (end {lb[0]:.3f} {lb[1]:.3f}) '
                    f'(stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "{det_uuid(f"slk:{c.ref}:{idx}")}"))'
                )
        elif abs(ax - bx) < 1e-3:
            fixed_x = ax
            if fixed_x < 0.75 or fixed_x > BOARD_W - 0.75:
                continue
            ya, yb = max(0.75, min(ay, by)), min(BOARD_H - 0.75, max(ay, by))
            for s0, s1 in _clip_line_outside_boxes_1d(ya, yb, fixed_x, False, all_boxes, 0.28):
                la = world_to_local(fixed_x, s0)
                lb = world_to_local(fixed_x, s1)
                idx += 1
                out.append(
                    f'    (fp_line (start {la[0]:.3f} {la[1]:.3f}) (end {lb[0]:.3f} {lb[1]:.3f}) '
                    f'(stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "{det_uuid(f"slk:{c.ref}:{idx}")}"))'
                )

    # Pin-1 solid silkscreen dot (verified strictly clear of EVERY pad!)
    if "pin1_dot" in fp:
        dlx, dly = fp["pin1_dot"]
        dwx, dwy = xform_pt(dlx, dly, c.x, c.y, c.rot)
        r = 0.28 if c.footprint in ("LQFP-100_14x14", "SOIC-16W", "PinHeader_2x03_2.54") else 0.20
        if _rect_clear_of_boxes(dwx - r, dwy - r, dwx + r, dwy + r, all_boxes, 0.24):
            out.append(
                f'    (fp_circle (center {dlx:.3f} {dly:.3f}) (end {dlx + r:.3f} {dly:.3f}) '
                f'(stroke (width 0.12) (type solid)) (fill solid) (layer "F.SilkS") (uuid "{det_uuid(f"p1:{c.ref}")}"))'
            )

    # Diode cathode polarity bar on F.SilkS (at Pin 1 / cathode end, strictly clipped off pads!)
    if fp.get("diode_k"):
        kx = -hw * 0.55
        ka = xform_pt(kx, -hh * 0.85, c.x, c.y, c.rot)
        kb = xform_pt(kx, +hh * 0.85, c.x, c.y, c.rot)
        if _seg_clear_of_boxes(ka[0], ka[1], kb[0], kb[1], all_boxes, 0.26):
            out.append(
                f'    (fp_line (start {kx:.3f} {-hh*0.85:.3f}) (end {kx:.3f} {hh*0.85:.3f}) '
                f'(stroke (width 0.22) (type solid)) (layer "F.SilkS") (uuid "{det_uuid(f"dk:{c.ref}")}"))'
            )

    return out


def _plan_silkscreen_refs(
    comps: List[Component],
    all_boxes: List[Tuple[float, float, float, float]],
    reserved_text_boxes: List[Tuple[float, float, float, float]],
) -> Dict[str, Tuple[str, float, float, float]]:
    """Compute collision-free F.SilkS Reference text placements (world-verified against ALL pads, edges & text)."""
    silk_priority = set()
    for c in comps:
        if c.ref[0] in ("U", "J", "Q", "L", "F", "Y") or c.ref in ("BT1", "BZ1", "FB1", "D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9", "D10", "SW1", "SW2", "SW3", "SW4", "SW5"):
            silk_priority.add(c.ref)

    placed_texts = list(reserved_text_boxes)
    plan: Dict[str, Tuple[str, float, float, float]] = {}  # ref -> (layer, wx, wy, font_size)

    for c in comps:
        fp = FOOTPRINTS[c.footprint]
        if c.ref not in silk_priority:
            plan[c.ref] = ("F.Fab", c.x, c.y, 0.65)
            continue

        # Size of text box in world mm
        fs = 0.90 if c.ref in ("U0", "J3", "BT1", "BZ1") else 0.72
        tw = max(1.6, len(c.ref) * fs * 0.82)
        th = fs * 1.25

        bx1, by1, bx2, by2 = comp_world_bbox(c)
        cx, cy = (bx1 + bx2) * 0.5, (by1 + by2) * 0.5

        # Build smart candidate positions in world coordinates
        cands = []
        # For large components with open flat center (U0, J3, BT1, BZ1, L1, L2, U7, U8, SW1-4), center is ultra-clean!
        if c.ref in ("U0", "J3", "L1", "L2", "BZ1", "U7"):
            cands.append((c.x, c.y))
        if c.ref == "BT1":
            cands.append((c.x + 1.5, c.y - 4.4))
            cands.append((c.x + 1.5, c.y + 4.4))
        if c.ref == "U8":
            cands.append((c.x, by1 - 0.85))
            cands.append((bx1 - tw * 0.5 - 0.6, c.y))
        if c.ref == "J1":
            cands.append((bx1 - tw * 0.5 - 0.7, c.y))
            cands.append((c.x - 1.5, by1 - 0.85))
        if c.ref == "J2":
            cands.append((c.x - 2.0, by1 - 0.85))
            cands.append((c.x - 2.0, by2 + 0.85))
        if c.ref == "SW5":
            cands.append((bx2 + tw * 0.5 + 0.7, c.y))
            cands.append((c.x + 1.2, by1 - 0.90))
        if c.ref in ("SW1", "SW2", "SW3", "SW4"):
            cands.append((c.x, c.y))
            cands.append((c.x, by1 - 0.85))

        # General ring candidates around component bbox (and strictly clear of component's OWN F.SilkS outline!)
        bw_o, bh_o = fp["body"]
        if int(round(c.rot)) % 180 == 90:
            bw_o, bh_o = bh_o, bw_o
        own_silk_box = [(c.x - bw_o * 0.5 - 0.18, c.y - bh_o * 0.5 - 0.18, c.x + bw_o * 0.5 + 0.18, c.y + bh_o * 0.5 + 0.18)]
        for dy in (-0.95, -1.55):
            cands.append((cx, by1 + dy))
        for dy in (0.95, 1.55):
            cands.append((cx, by2 + dy))
        for dx in (-0.85, -1.45):
            cands.append((bx1 - tw * 0.5 + dx, cy))
        for dx in (0.85, 1.45):
            cands.append((bx2 + tw * 0.5 + dx, cy))
        cands.extend([
            (bx1 - tw * 0.5 - 0.5, by1 - 0.95),
            (bx2 + tw * 0.5 + 0.5, by1 - 0.95),
            (bx1 - tw * 0.5 - 0.5, by2 + 0.95),
            (bx2 + tw * 0.5 + 0.5, by2 + 0.95),
        ])

        chosen = None
        for idx_c, (tx, ty) in enumerate(cands):
            rx1, ry1, rx2, ry2 = tx - tw * 0.5, ty - th * 0.5, tx + tw * 0.5, ty + th * 0.5
            if not _rect_clear_of_boxes(rx1, ry1, rx2, ry2, all_boxes, 0.32):
                continue
            if not _rect_clear_of_boxes(rx1, ry1, rx2, ry2, placed_texts, 0.24):
                continue
            # Ensure outside-body references do not touch any component's F.SilkS outline!
            inside_large = (c.ref in ("U0", "J3", "L1", "L2", "BZ1", "U7", "BT1", "SW1", "SW2", "SW3", "SW4")) and (
                rx1 > c.x - bw_o * 0.5 + 0.35 and rx2 < c.x + bw_o * 0.5 - 0.35
                and ry1 > c.y - bh_o * 0.5 + 0.35 and ry2 < c.y + bh_o * 0.5 - 0.35
            )
            if (not inside_large) and (not _rect_clear_of_boxes(rx1, ry1, rx2, ry2, own_silk_box, 0.16)):
                continue
            chosen = (tx, ty)
            placed_texts.append((rx1, ry1, rx2, ry2))
            break

        if chosen is not None:
            plan[c.ref] = ("F.SilkS", chosen[0], chosen[1], fs)
        else:
            plan[c.ref] = ("F.Fab", c.x, c.y, 0.65)

    return plan


def _fp_sexpr(
    c: Component,
    net_ids: Dict[str, int],
    pin_names: Dict[str, str],
    all_boxes: List[Tuple[float, float, float, float]],
    ref_plan: Tuple[str, float, float, float],
) -> str:
    fp = FOOTPRINTS[c.footprint]
    x1, y1, x2, y2 = fp["crtyd"]
    bw, bh = fp["body"]
    hw, hh = bw / 2.0, bh / 2.0

    ref_layer, rwx, rwy, rfs = ref_plan
    # Convert desired world reference coordinate (rwx, rwy) to footprint-local offset
    rad = math.radians(-c.rot)
    ca, sa = math.cos(rad), math.sin(rad)
    dx, dy = rwx - c.x, rwy - c.y
    rlx = round(dx * ca + dy * sa, 3)
    rly = round(-dx * sa + dy * ca, 3)
    r_rot = 0  # Keep text upright in world coordinates (KiCad footprint property angle is absolute!)

    silk_lines = _build_pad_clipped_silk_outline(c, all_boxes)

    lines = [
        f'  (footprint "VLS:{c.footprint}"',
        f'    (layer "F.Cu")',
        f'    (uuid "{det_uuid("fp:" + c.ref)}")',
        f'    (at {c.x:.4f} {c.y:.4f} {c.rot})',
        f'    (property "Reference" "{c.ref}" (at {rlx:.3f} {rly:.3f} {r_rot}) (layer "{ref_layer}") (uuid "{det_uuid("ref:" + c.ref)}") (effects (font (size {rfs:.2f} {rfs:.2f}) (thickness {round(rfs*0.17, 2):.2f}))))',
        f'    (property "Value" "{c.value}" (at 0 {round(y2 + 0.85, 3)} 0) (layer "F.Fab") (uuid "{det_uuid("val:" + c.ref)}") (effects (font (size 0.65 0.65) (thickness 0.11))))',
        f'    (property "LCSC" "{c.lcsc}" (at 0 0 0) (layer "F.Fab") (hide yes) (uuid "{det_uuid("lcsc:" + c.ref)}") (effects (font (size 0.6 0.6) (thickness 0.1))))',
        f'    (attr {"smd" if c.mount == "SMD" else "through_hole"})',
        f'    (fp_rect (start {-hw:.3f} {-hh:.3f}) (end {hw:.3f} {hh:.3f}) (stroke (width 0.1) (type solid)) (fill none) (layer "F.Fab") (uuid "{det_uuid("fab:" + c.ref)}"))',
        f'    (fp_rect (start {x1:.3f} {y1:.3f}) (end {x2:.3f} {y2:.3f}) (stroke (width 0.05) (type solid)) (fill none) (layer "F.CrtYd") (uuid "{det_uuid("crt:" + c.ref)}"))',
    ]
    lines.extend(silk_lines)

    for pnum, kind, shape, lx, ly, pw, ph, drill in fp["pads"]:
        net = c.pins.get(pnum)
        if net is None:
            pname = pin_names.get(pnum, pnum)
            net = f"unconnected-({c.ref}-{pname}-Pad{pnum})"
        net_clause = f'(net {net_ids[net]} "{net}")' if net in net_ids else '(net 0 "")'
        if kind == "smd":
            sm = " (solder_mask_margin 0.025)" if pw <= 0.30 or ph <= 0.30 else ""
            lines.append(
                f'    (pad "{pnum}" smd {shape} (at {lx:.3f} {ly:.3f} {c.rot}) (size {pw:.3f} {ph:.3f}) '
                f'(layers "F.Cu" "F.Paste" "F.Mask") {net_clause}{sm} (uuid "{det_uuid(f"pad:{c.ref}:{pnum}")}"))'
            )
        else:
            if isinstance(drill, tuple):
                drill_clause = f"(drill oval {drill[0]:.3f} {drill[1]:.3f})"
            else:
                drill_clause = f"(drill {drill:.3f})"
            lines.append(
                f'    (pad "{pnum}" thru_hole {shape} (at {lx:.3f} {ly:.3f} {c.rot}) (size {pw:.3f} {ph:.3f}) '
                f'{drill_clause} (layers "*.Cu" "*.Mask") {net_clause} (uuid "{det_uuid(f"pad:{c.ref}:{pnum}")}"))'
            )

    for idx_np, (nx, ny, ndrill) in enumerate(fp.get("npth", [])):
        lines.append(
            f'    (pad "" np_thru_hole circle (at {nx:.3f} {ny:.3f} {c.rot}) (size {ndrill:.3f} {ndrill:.3f}) '
            f'(drill {ndrill:.3f}) (layers "*.Cu" "*.Mask") (uuid "{det_uuid(f"npth:{c.ref}:{idx_np}")}"))'
        )

    # Attach real procedural VRML 2.0 3D model for KiCad 8/9 3D Viewer & GLB/VRML export!
    lines.append(
        f'    (model "${{KIPRJMOD}}/3dmodels/{c.footprint}.wrl"\n'
        f'      (offset (xyz 0 0 0))\n'
        f'      (scale (xyz 1 1 1))\n'
        f'      (rotate (xyz 0 0 0))\n'
        f'    )'
    )

    lines.append("  )")
    return "\n".join(lines)


def _mounting_hole_sexpr(name: str, x: float, y: float) -> str:
    return f'''  (footprint "VLS:MountingHole_3.2mm_M3"
    (layer "F.Cu")
    (uuid "{det_uuid("mh:" + name)}")
    (at {x:.4f} {y:.4f})
    (property "Reference" "{name}" (at 0 -3.2 0) (layer "F.Fab") (uuid "{det_uuid("mhref:" + name)}") (effects (font (size 0.8 0.8) (thickness 0.12))))
    (property "Value" "M3_3.2mm" (at 0 3.2 0) (layer "F.Fab") (uuid "{det_uuid("mhval:" + name)}") (effects (font (size 0.8 0.8) (thickness 0.12))))
    (attr exclude_from_pos_files exclude_from_bom)
    (fp_circle (center 0 0) (end 2.2 0) (stroke (width 0.12) (type solid)) (fill none) (layer "F.SilkS") (uuid "{det_uuid("mhslk:" + name)}"))
    (fp_circle (center 0 0) (end 2.8 0) (stroke (width 0.05) (type solid)) (fill none) (layer "F.CrtYd") (uuid "{det_uuid("mhcrt:" + name)}"))
    (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask") (uuid "{det_uuid("mhpad:" + name)}"))
  )'''


def _board_outline_sexpr() -> str:
    w, h, r = BOARD_W, BOARD_H, BOARD_CORNER_R
    d = round(r * (1.0 - math.sqrt(0.5)), 4)
    segs = [
        f'  (gr_line (start {r} 0) (end {w - r} 0) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts") (uuid "{det_uuid("ec1")}"))',
        f'  (gr_arc (start {w - r} 0) (mid {w - d:.4f} {d:.4f}) (end {w} {r}) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts") (uuid "{det_uuid("ec2")}"))',
        f'  (gr_line (start {w} {r}) (end {w} {h - r}) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts") (uuid "{det_uuid("ec3")}"))',
        f'  (gr_arc (start {w} {h - r}) (mid {w - d:.4f} {h - d:.4f}) (end {w - r} {h}) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts") (uuid "{det_uuid("ec4")}"))',
        f'  (gr_line (start {w - r} {h}) (end {r} {h}) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts") (uuid "{det_uuid("ec5")}"))',
        f'  (gr_arc (start {r} {h}) (mid {d:.4f} {h - d:.4f}) (end 0 {h - r}) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts") (uuid "{det_uuid("ec6")}"))',
        f'  (gr_line (start 0 {h - r}) (end 0 {r}) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts") (uuid "{det_uuid("ec7")}"))',
        f'  (gr_arc (start 0 {r}) (mid {d:.4f} {d:.4f}) (end {r} 0) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts") (uuid "{det_uuid("ec8")}"))',
    ]
    return "\n".join(segs)


def _zone_sexpr(
    net_id: int,
    net_name: str,
    layer: str,
    pts: List[Tuple[float, float]],
    name: str,
    priority: int = 0,
    clearance: float = 0.18,
    min_thick: float = 0.18,
    thermal_bridge: float = 0.25,
    island_mode: int = 0,
    solid_pads: bool = False,
) -> str:
    pts_str = " ".join(f"(xy {x:.3f} {y:.3f})" for x, y in pts)
    conn = f'(connect_pads yes (clearance {clearance:.2f}))' if solid_pads else f'(connect_pads (clearance {clearance:.2f}))'
    return f'''  (zone
    (net {net_id})
    (net_name "{net_name}")
    (layer "{layer}")
    (uuid "{det_uuid("zone:" + name)}")
    (name "{name}")
    (hatch edge 0.5)
    (priority {priority})
    {conn}
    (min_thickness {min_thick:.2f})
    (filled_areas_thickness no)
    (fill yes (thermal_gap 0.22) (thermal_bridge_width {thermal_bridge:.2f}) (island_removal_mode {island_mode}))
    (polygon (pts {pts_str}))
  )'''


def _keepout_sexpr(layers: List[str], pts: List[Tuple[float, float]], name: str) -> str:
    pts_str = " ".join(f"(xy {x:.3f} {y:.3f})" for x, y in pts)
    lays = " ".join(f'"{l}"' for l in layers)
    return f'''  (zone
    (net 0)
    (net_name "")
    (layers {lays})
    (uuid "{det_uuid("ko:" + name)}")
    (name "{name}")
    (hatch edge 0.5)
    (connect_pads (clearance 0))
    (min_thickness 0.25)
    (filled_areas_thickness no)
    (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour not_allowed) (footprints allowed))
    (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts {pts_str}))
  )'''


def export_bom_and_cpl(comps: List[Component], mfg_dir: Path, pcb_dir: Path) -> None:
    mfg_dir.mkdir(parents=True, exist_ok=True)

    groups: Dict[Tuple[str, str, str, str, str], List[Component]] = {}
    for c in comps:
        if c.ref.startswith("TP"):
            continue
        key = (c.mpn, c.lcsc, c.value, c.footprint, c.sku)
        groups.setdefault(key, []).append(c)

    bom_path = mfg_dir / "bom_jlcpcb.csv"
    std_total = 0.0
    pro_total = 0.0
    with bom_path.open("w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow([
            "Comment", "Designator", "Footprint", "LCSC Part #", "MPN",
            "Qty_Standard_ETH_SKU", "Qty_Pro_Dual_Isolated_SKU", "Unit_Price_USD",
            "Ext_Standard_USD", "Ext_Pro_USD", "Mount_Type", "SKU_Note", "Description"
        ])
        for key in sorted(groups.keys(), key=lambda k: (k[4], groups[k][0].ref)):
            items = sorted(groups[key], key=lambda c: c.ref)
            c0 = items[0]
            refs = ",".join(i.ref for i in items)
            cnt = len(items)
            qty_std = cnt if c0.sku in ("BOTH", "STD_ONLY") else 0
            qty_pro = cnt if c0.sku in ("BOTH", "PRO_ONLY") else 0
            ext_std = round(qty_std * c0.unit_price, 4)
            ext_pro = round(qty_pro * c0.unit_price, 4)
            std_total += ext_std
            pro_total += ext_pro
            sku_note = {
                "BOTH": "Populated on both Standard & Pro SKUs",
                "PRO_ONLY": "Pro Dual-Isolated USB SKU ONLY (DNP on Standard)",
                "STD_ONLY": "Standard SKU ONLY (DNP on Pro Dual-Isolated)",
                "DNP_PROD": "Internal dev/bench header — DNP in production",
            }[c0.sku]
            w.writerow([
                c0.value, refs, c0.footprint, c0.lcsc, c0.mpn,
                qty_std, qty_pro, f"{c0.unit_price:.4f}",
                f"{ext_std:.4f}", f"{ext_pro:.4f}", c0.mount, sku_note, c0.desc
            ])
        off_pcb = [
            ("ST7789_2.0IN_IPS", "DISP1", "2.0in_240x320_FPC12", "OFF_PCB_MODULE", "GMT020-02-FPC12", 1, 1, 3.8000, "ASSY", "Off-PCB display module", "2.0in 240x320 SPI IPS TFT Module (plugs into J4 FPC ZIF)"),
            ("CR1220_3V_CELL",   "CELL1", "CR1220_LITHIUM",      "OFF_PCB_CELL",   "CR1220-3V",       1, 1, 0.3500, "ASSY", "Off-PCB battery cell",   "CR1220 3V 40mAh Lithium Coin Cell for VBAT RTC"),
        ]
        for row in off_pcb:
            w.writerow([
                row[0], row[1], row[2], row[3], row[4],
                row[5], row[6], f"{row[7]:.4f}",
                f"{row[5]*row[7]:.4f}", f"{row[6]*row[7]:.4f}", row[8], row[9], row[10]
            ])

    cpl_path = mfg_dir / "cpl_jlcpcb.csv"
    smd_count = 0
    with cpl_path.open("w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["Designator", "Mid X", "Mid Y", "Layer", "Rotation", "SKU"])
        for c in sorted(comps, key=lambda x: x.ref):
            if c.mount != "SMD" or c.ref.startswith("TP"):
                continue
            w.writerow([c.ref, f"{c.x:.3f}mm", f"{BOARD_H - c.y:.3f}mm", "Top", int(c.rot) % 360, c.sku])
            smd_count += 1

    cmap = {c.ref: c for c in comps}
    geom = {
        "board_nominal_mm": {"width": BOARD_W, "height": BOARD_H, "thickness": 1.60, "corner_radius": BOARD_CORNER_R},
        "board_worst_case_positive_mm": {
            "width": round(BOARD_W + 0.10, 3),
            "height": round(BOARD_H + 0.10, 3),
            "thickness": 1.72,
            "outline_tolerance_plus": 0.10,
            "thickness_tolerance_max": 1.72,
        },
        "coordinate_system": "KiCad top-left origin (X right 0..85mm, Y down 0..65mm); OpenSCAD maps Y_cad = BOARD_H - Y_kicad",
        "mounting_holes": [{"ref": h, "x": x, "y": y, "y_cad": round(BOARD_H - y, 3), "drill_mm": 3.2} for h, x, y in MOUNTING_HOLES],
        "connectors": {
            "DC_6_36V_J1":   {"ref": "J1",  "edge": "right", "x": cmap["J1"].x,  "y": cmap["J1"].y,  "y_cad": round(BOARD_H - cmap["J1"].y, 3),  "width": 9.0,  "height_above_pcb": 7.4},
            "ETH_RJ45_J3":   {"ref": "J3",  "edge": "right", "x": cmap["J3"].x,  "y": cmap["J3"].y,  "y_cad": round(BOARD_H - cmap["J3"].y, 3),  "width": 16.0, "height_above_pcb": 13.5},
            "USB_C_J2":      {"ref": "J2",  "edge": "right", "x": cmap["J2"].x,  "y": cmap["J2"].y,  "y_cad": round(BOARD_H - cmap["J2"].y, 3),  "width": 9.0,  "height_above_pcb": 3.3},
            "MODE_SW_SW5":   {"ref": "SW5", "edge": "left",  "x": cmap["SW5"].x, "y": cmap["SW5"].y, "y_cad": round(BOARD_H - cmap["SW5"].y, 3), "width": 12.6, "height_above_pcb": 4.8},
        },
        "buttons": [
            {"ref": r, "label": cmap[r].value, "x": cmap[r].x, "y": cmap[r].y, "y_cad": round(BOARD_H - cmap[r].y, 3), "switch_height_mm": 1.5}
            for r in ("SW1", "SW2", "SW3", "SW4")
        ],
        "indicators": {
            "STATUS_LED_D9": {"ref": "D9",  "x": cmap["D9"].x,  "y": cmap["D9"].y,  "y_cad": round(BOARD_H - cmap["D9"].y, 3)},
            "BUZZER_BZ1":    {"ref": "BZ1", "x": cmap["BZ1"].x, "y": cmap["BZ1"].y, "y_cad": round(BOARD_H - cmap["BZ1"].y, 3)},
            "FPC_LCD_J4":    {"ref": "J4",  "x": cmap["J4"].x,  "y": cmap["J4"].y,  "y_cad": round(BOARD_H - cmap["J4"].y, 3)},
        },
        "display_module_lid_mount": {
            "model": "2.0in ST7789 240x320 IPS TFT (Landscape orientation in lid)",
            "center_x": 36.0,
            "center_y_kicad": 30.5,
            "center_y_cad": round(BOARD_H - 30.5, 3),
            "active_area_w": 40.8,
            "active_area_h": 30.6,
            "module_outline_w": 51.0,
            "module_outline_h": 35.8,
        },
        "bom_summary_usd": {
            "pcba_standard_eth_sku_usd": round(std_total, 2),
            "pcba_pro_dual_isolated_sku_usd": round(pro_total, 2),
            "off_pcb_display_and_battery_usd": 4.15,
            "total_elec_standard_sku_usd": round(std_total + 4.15, 2),
            "total_elec_pro_sku_usd": round(pro_total + 4.15, 2),
            "smd_placements": smd_count,
        },
    }
    (pcb_dir / "board_geometry.json").write_text(json.dumps(geom, indent=2), encoding="utf-8")
    print(f"Exported BOM ({bom_path.name}): Standard PCBA=${std_total:.2f} (+$4.15 LCD/Cell = ${std_total+4.15:.2f}), Pro PCBA=${pro_total:.2f} (+$4.15 = ${pro_total+4.15:.2f})")
    print(f"Exported CPL ({cpl_path.name}): {smd_count} SMD parts")


def generate_pcb(pcb_dir: Path, mfg_dir: Path) -> None:
    comps = build_components()
    resolve_courtyard_overlaps(comps)
    generate_all_3d_models(pcb_dir / "3dmodels")

    comp_pin_names: Dict[str, Dict[str, str]] = {}
    all_net_set = set()
    for c in comps:
        _, sym_pins = get_symbol_spec(c)
        pmap = {pnum: pname for pnum, pname, _, _ in sym_pins}
        comp_pin_names[c.ref] = pmap
        for pnum, n in c.pins.items():
            if n:
                all_net_set.add(n)
            else:
                all_net_set.add(f"unconnected-({c.ref}-{pmap.get(pnum, pnum)}-Pad{pnum})")
    all_nets = sorted(all_net_set)
    net_ids = {n: i + 1 for i, n in enumerate(all_nets)}

    segments, vias, unrouted = route_board_v2(comps, net_ids, FOOTPRINTS, xform_pt)

    all_boxes = _collect_all_exposed_boxes(comps)

    # Board-level silkscreen labels (strictly clear of ALL exposed pads, silk outlines & edges!)
    board_f_labels = [
        ("st1",  "BTC VLS HW BOX  REV 1.0", 39.5, 2.0,  0, 1.05, 0.16),
        ("st2",  "6-36V DC",                71.0, 2.3,  0, 0.90, 0.14),
        ("st2p", "+",                       79.2, 11.6, 0, 0.95, 0.15),
        ("st2m", "-",                       79.2, 15.4, 0, 0.95, 0.15),
        ("st3f", "1500Vrms ETH",            76.5, 19.3, 0, 0.72, 0.12),
        ("st4f", "2500Vrms USB ISO",        74.5, 39.1, 0, 0.72, 0.12),
        ("st5",  "FPC: HOT-PLATE ONLY!",    29.5, 50.2, 0, 0.70, 0.12),
        ("st6",  "ENF / SET / REC",          3.5, 42.5, 90, 0.72, 0.12),
        ("st7a", "OK",                      14.0, 62.6, 0, 0.95, 0.15),
        ("st7b", "REJ",                     26.0, 62.6, 0, 0.95, 0.15),
        ("st7c", "UP",                      38.0, 62.6, 0, 0.95, 0.15),
        ("st7d", "DN",                      50.0, 62.6, 0, 0.95, 0.15),
        ("stbt", "+",                        5.8, 40.5, 0, 0.90, 0.14),
        ("stbz", "+",                       11.4, 2.3,  0, 0.85, 0.14),
    ]
    reserved_text_boxes = []
    silk_texts = []
    for uid, txt, tx, ty, ang, fs, th in board_f_labels:
        w = len(txt) * fs * 0.85
        h = fs * 1.35
        if ang % 180 == 90:
            w, h = h, w
        reserved_text_boxes.append((tx - w * 0.5, ty - h * 0.5, tx + w * 0.5, ty + h * 0.5))
        silk_texts.append(
            f'  (gr_text "{txt}" (at {tx:.2f} {ty:.2f} {ang}) (layer "F.SilkS") (uuid "{det_uuid(uid)}") '
            f'(effects (font (size {fs:.2f} {fs:.2f}) (thickness {th:.2f}))))'
        )

    # Bottom silkscreen isolation legends & open-hardware license mark (strictly clear of THT pads & moat dashes!)
    silk_texts.extend([
        f'  (gr_text "1500Vrms ETH" (at 74.2 28.5 0) (layer "B.SilkS") (uuid "{det_uuid("st3b")}") (effects (font (size 0.75 0.75) (thickness 0.13)) (justify mirror)))',
        f'  (gr_text "2500Vrms USB MOAT" (at 64.0 49.6 90) (layer "B.SilkS") (uuid "{det_uuid("st4b")}") (effects (font (size 0.72 0.72) (thickness 0.12)) (justify mirror)))',
        f'  (gr_text "BTC VLS HW BOX REV 1.0 | REV2 TROPIC01 SPI3 RESERVED | CERN-OHL-S v2" (at 32.0 62.8 0) (layer "B.SilkS") (uuid "{det_uuid("st8b")}") (effects (font (size 0.80 0.80) (thickness 0.14)) (justify mirror)))',
    ])

    # Crisp dashed F.SilkS & B.SilkS isolation moat demarcation lines (strictly cleared of ALL text & pads!)
    moat_dashes = []
    # Vertical USB 2500Vrms moat centerline dashes on B.SilkS (strictly outside text span Y=43.0..56.4!)
    for y0 in [40.4, 41.6, 56.8, 58.0]:
        moat_dashes.append((64.0, y0, 64.0, y0 + 0.75, "B.SilkS"))
    # Horizontal ETH<->USB divider dashes along Y=39.1 (strictly outside F.SilkS label X=67.8..81.2!)
    for x0 in [63.2, 65.0, 81.8]:
        if _seg_clear_of_boxes(x0, 39.1, x0 + 1.1, 39.1, all_boxes, 0.30):
            moat_dashes.append((x0, 39.1, x0 + 1.1, 39.1, "F.SilkS"))
    for x0 in [63.2, 65.6, 68.0, 70.4, 72.8, 75.2, 77.6, 80.0, 82.4]:
        moat_dashes.append((x0, 39.1, x0 + 1.2, 39.1, "B.SilkS"))
    for i_m, (mx1, my1, mx2, my2, mlay) in enumerate(moat_dashes):
        silk_texts.append(
            f'  (gr_line (start {mx1:.2f} {my1:.2f}) (end {mx2:.2f} {my2:.2f}) '
            f'(stroke (width 0.14) (type solid)) (layer "{mlay}") (uuid "{det_uuid(f"mdash:{i_m}")}"))'
        )

    ref_plans = _plan_silkscreen_refs(comps, all_boxes, reserved_text_boxes)

    net_decls = ['  (net 0 "")'] + [f'  (net {nid} "{n}")' for n, nid in net_ids.items()]
    fp_blocks = [_fp_sexpr(c, net_ids, comp_pin_names[c.ref], all_boxes, ref_plans[c.ref]) for c in comps]
    mh_blocks = [_mounting_hole_sexpr(h, x, y) for h, x, y in MOUNTING_HOLES]

    # ---- 4-LAYER COPPER PLANES + HIGH-CURRENT F.Cu POWER TREE POLYGON POURS ----
    sys_poly = [
        (0.6, 0.6), (84.4, 0.6), (84.4, 19.3), (68.7, 19.3),
        (68.7, 37.8), (62.4, 37.8), (62.4, 64.4), (0.6, 64.4)
    ]
    usb_iso_poly = [
        (65.6, 40.8), (84.4, 40.8), (84.4, 64.4), (65.6, 64.4)
    ]

    zones = [
        # Core 4-layer solid reference & power planes
        _zone_sexpr(net_ids["GND"], "GND", "In1.Cu", sys_poly, "GND_PLANE_L2", priority=1),
        _zone_sexpr(net_ids["GND_USB_ISO"], "GND_USB_ISO", "In1.Cu", usb_iso_poly, "GND_USB_ISO_L2", priority=2),
        _zone_sexpr(net_ids["+3V3"], "+3V3", "In2.Cu", sys_poly, "PWR_3V3_PLANE_L3", priority=1),
        _zone_sexpr(net_ids["GND"], "GND", "B.Cu", sys_poly, "GND_SHIELD_L4", priority=0, min_thick=0.25),
        _zone_sexpr(net_ids["GND_USB_ISO"], "GND_USB_ISO", "B.Cu", usb_iso_poly, "GND_USB_ISO_L4", priority=0, min_thick=0.25),

        # High-current F.Cu Power Tree Copper Pours (island_removal_mode=0 removes any disconnected slivers -> 0 isolated_copper!)
        _zone_sexpr(net_ids["VIN_DC_RAW"], "VIN_DC_RAW", "F.Cu",
                    [(75.0, 7.2), (82.8, 7.2), (82.8, 13.0), (75.0, 13.0)],
                    "PWR_F_VIN_DC_RAW", priority=2, clearance=0.20, min_thick=0.25, thermal_bridge=0.40, island_mode=0, solid_pads=True),
        _zone_sexpr(net_ids["VIN_FUSED"], "VIN_FUSED", "F.Cu",
                    [(64.2, 6.8), (73.4, 6.8), (73.4, 16.6), (70.0, 16.6), (70.0, 13.0), (64.2, 13.0)],
                    "PWR_F_VIN_FUSED", priority=2, clearance=0.20, min_thick=0.25, thermal_bridge=0.40, island_mode=0, solid_pads=True),
        _zone_sexpr(net_ids["VIN_PROT"], "VIN_PROT", "F.Cu",
                    [(55.2, 4.4), (63.4, 4.4), (63.4, 13.6), (55.2, 13.6)],
                    "PWR_F_VIN_PROT", priority=2, clearance=0.20, min_thick=0.25, thermal_bridge=0.35, island_mode=0, solid_pads=True),
        _zone_sexpr(net_ids["U1_SW"], "U1_SW", "F.Cu",
                    [(46.6, 5.4), (51.5, 5.4), (51.5, 12.6), (46.6, 12.6)],
                    "PWR_F_U1_SW", priority=2, clearance=0.20, min_thick=0.25, thermal_bridge=0.35, island_mode=0, solid_pads=True),
        _zone_sexpr(net_ids["+5V_BUCK"], "+5V_BUCK", "F.Cu",
                    [(39.8, 4.6), (47.8, 4.6), (47.8, 16.0), (44.8, 16.0), (44.8, 11.4), (39.8, 11.4)],
                    "PWR_F_5V_BUCK", priority=2, clearance=0.20, min_thick=0.25, thermal_bridge=0.35, island_mode=0, solid_pads=True),
        _zone_sexpr(net_ids["+5V_SYS"], "+5V_SYS", "F.Cu",
                    [(34.2, 7.6), (43.6, 7.6), (43.6, 16.0), (34.2, 16.0)],
                    "PWR_F_5V_SYS", priority=2, clearance=0.20, min_thick=0.25, thermal_bridge=0.35, island_mode=0, solid_pads=True),
        _zone_sexpr(net_ids["U2_SW"], "U2_SW", "F.Cu",
                    [(28.5, 4.8), (33.5, 4.8), (33.5, 9.6), (28.5, 9.6)],
                    "PWR_F_U2_SW", priority=2, clearance=0.20, min_thick=0.25, thermal_bridge=0.35, island_mode=0, solid_pads=True),
        _zone_sexpr(net_ids["+3V3"], "+3V3", "F.Cu",
                    [(22.8, 4.4), (27.6, 4.4), (27.6, 9.6), (22.8, 9.6)],
                    "PWR_F_3V3_OUT", priority=2, clearance=0.20, min_thick=0.25, thermal_bridge=0.35, island_mode=0, solid_pads=True),

        # Explicit 4-layer copper keepouts for both isolation moats!
        _keepout_sexpr(["In1.Cu", "In2.Cu", "B.Cu"], [(68.9, 19.5), (84.5, 19.5), (84.5, 37.8), (68.9, 37.8)], "KEEPOUT_ETH_MAGNETICS"),
        _keepout_sexpr(["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"], [(62.7, 37.8), (84.5, 37.8), (84.5, 40.4), (62.7, 40.4)], "MOAT_ETH_USB_DIVIDER_4L"),
        _keepout_sexpr(["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"], [(62.7, 40.4), (65.3, 40.4), (65.3, 59.5), (62.7, 59.5)], "MOAT_USB_2500VRMS_4L"),
        _keepout_sexpr(["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"], [(63.65, 59.5), (64.35, 59.5), (64.35, 64.5), (63.65, 64.5)], "MOAT_USB_U8_SLIT_4L"),
    ]

    seg_lines = [
        f'  (segment (start {x1:.4f} {y1:.4f}) (end {x2:.4f} {y2:.4f}) (width {w:.3f}) (layer "{lay}") (net {nid}) (uuid "{det_uuid(f"seg:{i}")}"))'
        for i, (x1, y1, x2, y2, w, lay, nid) in enumerate(segments)
    ]
    via_lines = [
        f'  (via (at {vx:.4f} {vy:.4f}) (size {dia:.3f}) (drill {drl:.3f}) (layers "F.Cu" "B.Cu") (net {nid}) (uuid "{det_uuid(f"via:{i}")}"))'
        for i, (vx, vy, dia, drl, nid) in enumerate(vias)
    ]

    pcb_content = f'''(kicad_pcb
  (version 20240108)
  (generator "vls_hw_box_gen")
  (generator_version "1.1")
  (general
    (thickness 1.6)
    (legacy_teardrops no)
  )
  (paper "A4")
  (title_block
    (title "BTC VLS Hardware Box — Rev 1.0 (4-Layer)")
    (date "2026-12-13")
    (rev "1.0")
    (company "Open-Source Hardware (CERN-OHL-S v2)")
  )
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" power "GND")
    (2 "In2.Cu" power "+3V3")
    (31 "B.Cu" signal)
    (32 "B.Adhes" user "B.Adhesive")
    (33 "F.Adhes" user "F.Adhesive")
    (34 "B.Paste" user)
    (35 "F.Paste" user)
    (36 "B.SilkS" user "B.Silkscreen")
    (37 "F.SilkS" user "F.Silkscreen")
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (40 "Dwgs.User" user "User.Drawings")
    (41 "Cmts.User" user "User.Comments")
    (42 "Eco1.User" user "User.Eco1")
    (43 "Eco2.User" user "User.Eco2")
    (44 "Edge.Cuts" user)
    (45 "Margin" user)
    (46 "B.CrtYd" user "B.Courtyard")
    (47 "F.CrtYd" user "F.Courtyard")
    (48 "B.Fab" user)
    (49 "F.Fab" user)
  )
  (setup
    (stackup
      (layer "F.SilkS" (type "Top Silk Screen"))
      (layer "F.Paste" (type "Top Solder Paste"))
      (layer "F.Mask" (type "Top Solder Mask") (thickness 0.01))
      (layer "F.Cu" (type "copper") (thickness 0.035))
      (layer "dielectric 1" (type "prepreg") (thickness 0.2104) (material "FR4") (epsilon_r 4.4) (loss_tangent 0.02))
      (layer "In1.Cu" (type "copper") (thickness 0.0152))
      (layer "dielectric 2" (type "core") (thickness 1.065) (material "FR4") (epsilon_r 4.4) (loss_tangent 0.02))
      (layer "In2.Cu" (type "copper") (thickness 0.0152))
      (layer "dielectric 3" (type "prepreg") (thickness 0.2104) (material "FR4") (epsilon_r 4.4) (loss_tangent 0.02))
      (layer "B.Cu" (type "copper") (thickness 0.035))
      (layer "B.Mask" (type "Bottom Solder Mask") (thickness 0.01))
      (layer "B.Paste" (type "Bottom Solder Paste"))
      (layer "B.SilkS" (type "Bottom Silk Screen"))
      (copper_finish "ENIG")
      (dielectric_constraints no)
    )
    (pad_to_mask_clearance 0.025)
    (allow_soldermask_bridges_in_footprints no)
    (pcbplotparams
      (layerselection 0x00010fc_ffffffff)
      (plot_on_all_layers_selection 0x0000000_00000000)
      (disableapertmacros no)
      (usegerberextensions yes)
      (usegerberattributes yes)
      (usegerberadvancedattributes yes)
      (creategerberjobfile yes)
      (outputformat 1)
      (plotreference yes)
      (plotvalue yes)
      (plotfptext yes)
      (plotinvisibletext no)
      (subtractmaskfromsilk yes)
      (outputdirectory "../manufacturing/gerbers/")
    )
  )
{chr(10).join(net_decls)}
{_board_outline_sexpr()}
{chr(10).join(silk_texts)}
{chr(10).join(fp_blocks)}
{chr(10).join(mh_blocks)}
{chr(10).join(seg_lines)}
{chr(10).join(via_lines)}
{chr(10).join(zones)}
)
'''
    pcb_path = pcb_dir / "vls_hw_box.kicad_pcb"
    pcb_path.write_text(pcb_content, encoding="utf-8")
    print(f"Generated {pcb_path} ({len(comps)} footprints, {len(all_nets)} nets, {len(segments)} segs, {len(vias)} vias)")
    export_bom_and_cpl(comps, mfg_dir, pcb_dir)


if __name__ == "__main__":
    root = Path(__file__).resolve().parent.parent
    generate_pcb(root, root.parent / "manufacturing")
