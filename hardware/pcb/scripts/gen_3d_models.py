"""Generate realistic VRML 2.0 (.wrl) 3D component models for every BTC VLS HW Box Rev 1.0 footprint.

KiCad VRML 2.0 standard unit is 1.0 unit = 2.54 mm (0.1 inch), Z-up, Y-up (flipped relative to KiCad PCB Y-down).
Writing coordinates directly in (mm / 2.54) with Y_vrml = -Y_kicad lets every footprint use clean (scale (xyz 1 1 1))
so models render accurately in BOTH KiCad 8/9 3D Viewer and `kicad-cli pcb export glb/vrml`!
"""

import math
from pathlib import Path
from typing import List, Tuple

S = 1.0 / 2.54  # mm -> KiCad VRML units (1 unit = 2.54 mm)

# Realistic PBR-friendly VRML material palette: (diffuse, specular, shininess, ambient, transparency)
MATS = {
    "epoxy_black":   ((0.08, 0.08, 0.09), (0.25, 0.25, 0.27), 0.35, 0.25, 0.0),
    "epoxy_dark":    ((0.14, 0.14, 0.16), (0.22, 0.22, 0.24), 0.30, 0.25, 0.0),
    "pin1_mark":     ((0.72, 0.72, 0.70), (0.10, 0.10, 0.10), 0.10, 0.35, 0.0),
    "lead_silver":   ((0.76, 0.78, 0.80), (0.85, 0.87, 0.90), 0.75, 0.30, 0.0),
    "steel_shell":   ((0.68, 0.70, 0.73), (0.80, 0.82, 0.85), 0.70, 0.30, 0.0),
    "gold_metal":    ((0.85, 0.68, 0.22), (0.90, 0.78, 0.38), 0.80, 0.30, 0.0),
    "brass_pin":     ((0.82, 0.66, 0.25), (0.85, 0.72, 0.35), 0.75, 0.30, 0.0),
    "ceramic_tan":   ((0.62, 0.44, 0.25), (0.30, 0.25, 0.18), 0.35, 0.30, 0.0),
    "ceramic_lt":    ((0.72, 0.56, 0.36), (0.25, 0.22, 0.16), 0.30, 0.30, 0.0),
    "res_black":     ((0.10, 0.10, 0.12), (0.20, 0.20, 0.22), 0.25, 0.25, 0.0),
    "ferrite_grey":  ((0.22, 0.23, 0.25), (0.25, 0.26, 0.28), 0.30, 0.25, 0.0),
    "term_green":    ((0.10, 0.48, 0.20), (0.25, 0.35, 0.25), 0.30, 0.25, 0.0),
    "fuse_green":    ((0.14, 0.42, 0.24), (0.25, 0.30, 0.25), 0.30, 0.25, 0.0),
    "white_plastic": ((0.88, 0.87, 0.83), (0.30, 0.30, 0.28), 0.35, 0.30, 0.0),
    "ivory_plastic": ((0.84, 0.80, 0.72), (0.28, 0.26, 0.24), 0.30, 0.30, 0.0),
    "led_green":     ((0.12, 0.78, 0.22), (0.50, 0.90, 0.50), 0.65, 0.40, 0.2),
    "led_yellow":    ((0.88, 0.72, 0.10), (0.95, 0.85, 0.40), 0.65, 0.40, 0.2),
    "led_lens":      ((0.92, 0.94, 0.92), (0.60, 0.65, 0.60), 0.70, 0.40, 0.35),
    "cavity_black":  ((0.03, 0.03, 0.04), (0.05, 0.05, 0.05), 0.10, 0.10, 0.0),
    "copper_ring":   ((0.76, 0.45, 0.24), (0.82, 0.58, 0.36), 0.65, 0.30, 0.0),
    "xtal_lid":      ((0.78, 0.76, 0.70), (0.85, 0.82, 0.75), 0.75, 0.30, 0.0),
    "cathode_band":  ((0.76, 0.76, 0.78), (0.30, 0.30, 0.30), 0.25, 0.35, 0.0),
}


def _mat_str(mname: str) -> str:
    d, sp, sh, amb, tr = MATS[mname]
    return (
        f"Material {{ diffuseColor {d[0]:.3f} {d[1]:.3f} {d[2]:.3f} "
        f"specularColor {sp[0]:.3f} {sp[1]:.3f} {sp[2]:.3f} "
        f"shininess {sh:.2f} ambientIntensity {amb:.2f} transparency {tr:.2f} }}"
    )


def box(cx: float, cy_kicad: float, z0: float, sx: float, sy: float, sz: float, mat: str) -> str:
    """Emit a VRML Box centered at (cx, -cy_kicad, z0 + sz/2) with dimensions in mm."""
    vx = cx * S
    vy = -cy_kicad * S
    vz = (z0 + sz * 0.5) * S
    return (
        f"Transform {{\n"
        f"  translation {vx:.5f} {vy:.5f} {vz:.5f}\n"
        f"  children [ Shape {{ appearance Appearance {{ material {_mat_str(mat)} }} "
        f"geometry Box {{ size {sx*S:.5f} {sy*S:.5f} {sz*S:.5f} }} }} ]\n"
        f"}}"
    )


def cyl_z(cx: float, cy_kicad: float, z0: float, radius: float, height: float, mat: str) -> str:
    """Emit a vertical (Z-axis) VRML Cylinder centered at (cx, -cy_kicad, z0 + height/2)."""
    vx = cx * S
    vy = -cy_kicad * S
    vz = (z0 + height * 0.5) * S
    # VRML Cylinder axis is Y; rotate +90 deg around X to align with Z
    return (
        f"Transform {{\n"
        f"  translation {vx:.5f} {vy:.5f} {vz:.5f}\n"
        f"  rotation 1 0 0 1.5707963\n"
        f"  children [ Shape {{ appearance Appearance {{ material {_mat_str(mat)} }} "
        f"geometry Cylinder {{ radius {radius*S:.5f} height {height*S:.5f} }} }} ]\n"
        f"}}"
    )


def _write_wrl(path: Path, parts: List[str]) -> None:
    content = "#VRML V2.0 utf8\n# BTC VLS Hardware Box Rev 1.0 procedural 3D model\n\n" + "\n".join(parts) + "\n"
    path.write_text(content, encoding="utf-8")


def _make_chip_2p(lx: float, ly: float, lz: float, cap_w: float, body_mat: str) -> List[str]:
    bw = max(0.2, lx - 2.0 * cap_w)
    return [
        box(0.0, 0.0, 0.02, bw, ly * 0.96, lz * 0.96, body_mat),
        box(-(lx - cap_w) * 0.5, 0.0, 0.0, cap_w, ly, lz, "lead_silver"),
        box(+(lx - cap_w) * 0.5, 0.0, 0.0, cap_w, ly, lz, "lead_silver"),
    ]


def _make_diode_2p(lx: float, ly: float, lz: float, pad_x: float, lead_w: float) -> List[str]:
    return [
        box(0.0, 0.0, 0.12, lx, ly, lz, "epoxy_black"),
        box(-lx * 0.34, 0.0, 0.12 + lz, lx * 0.12, ly * 0.96, 0.04, "cathode_band"),
        box(-pad_x, 0.0, 0.0, 0.9, lead_w, 0.25, "lead_silver"),
        box(+pad_x, 0.0, 0.0, 0.9, lead_w, 0.25, "lead_silver"),
        box(-(lx * 0.5 + 0.15), 0.0, 0.10, 0.30, lead_w, lz * 0.55, "lead_silver"),
        box(+(lx * 0.5 + 0.15), 0.0, 0.10, 0.30, lead_w, lz * 0.55, "lead_silver"),
    ]


def _make_lqfp100_model() -> List[str]:
    parts = [
        # Main black epoxy body 14x14x1.4mm elevated 0.10mm above PCB
        box(0.0, 0.0, 0.10, 14.0, 14.0, 1.35, "epoxy_black"),
        # Top subtle chamfer bevel
        box(0.0, 0.0, 1.45, 13.4, 13.4, 0.12, "epoxy_dark"),
        # Laser Pin-1 dot (top-left corner in KiCad coords: x=-5.6, y=-5.6)
        cyl_z(-5.6, -5.6, 1.54, 0.45, 0.06, "pin1_mark"),
    ]
    # 100 gull-wing leads (25 per side)
    for i in range(25):
        pos = -6.0 + i * 0.5
        # Left (1..25)
        parts.append(box(-7.55, pos, 0.0, 0.95, 0.22, 0.18, "lead_silver"))
        parts.append(box(-7.08, pos, 0.12, 0.18, 0.22, 0.65, "lead_silver"))
        # Bottom (26..50)
        parts.append(box(pos, 7.55, 0.0, 0.22, 0.95, 0.18, "lead_silver"))
        parts.append(box(pos, 7.08, 0.12, 0.22, 0.18, 0.65, "lead_silver"))
        # Right (51..75)
        parts.append(box(7.55, -pos, 0.0, 0.95, 0.22, 0.18, "lead_silver"))
        parts.append(box(7.08, -pos, 0.12, 0.18, 0.22, 0.65, "lead_silver"))
        # Top (76..100)
        parts.append(box(-pos, -7.55, 0.0, 0.22, 0.95, 0.18, "lead_silver"))
        parts.append(box(-pos, -7.08, 0.12, 0.22, 0.18, 0.65, "lead_silver"))
    return parts


def _make_qfn24_model() -> List[str]:
    parts = [
        box(0.0, 0.0, 0.04, 4.0, 4.0, 0.85, "epoxy_black"),
        cyl_z(-1.35, -1.35, 0.88, 0.22, 0.04, "pin1_mark"),
    ]
    for i in range(6):
        p = -1.25 + i * 0.5
        parts.append(box(-2.02, p, 0.0, 0.22, 0.24, 0.28, "lead_silver"))
        parts.append(box(p, 2.02, 0.0, 0.24, 0.22, 0.28, "lead_silver"))
        parts.append(box(2.02, -p, 0.0, 0.22, 0.24, 0.28, "lead_silver"))
        parts.append(box(-p, -2.02, 0.0, 0.24, 0.22, 0.28, "lead_silver"))
    return parts


def _make_soic_model(body_w: float, body_h: float, body_z: float, n_per_side: int, pitch: float, lead_x: float) -> List[str]:
    parts = [
        box(0.0, 0.0, 0.12, body_w, body_h, body_z, "epoxy_black"),
        cyl_z(-body_w * 0.34, -(body_h * 0.5 - 0.85), 0.12 + body_z, 0.30, 0.05, "pin1_mark"),
    ]
    y0 = -pitch * (n_per_side - 1) * 0.5
    for i in range(n_per_side):
        py = y0 + i * pitch
        for sign in (-1.0, 1.0):
            parts.append(box(sign * lead_x, py, 0.0, 0.90, 0.42, 0.20, "lead_silver"))
            parts.append(box(sign * (body_w * 0.5 + 0.18), py, 0.14, 0.22, 0.42, body_z * 0.48, "lead_silver"))
    return parts


def _make_hr911105a_model() -> List[str]:
    # Official HanRun HR911105A shielded RJ45 MagJack (21.4 x 15.9 x 13.5mm, cable opening at +X = +10.7mm)
    parts = [
        # Outer brushed metallic EMI shield enclosure
        box(0.0, 0.0, 0.15, 21.3, 15.8, 13.2, "steel_shell"),
        # Recessed dark interior jack opening at +X mouth
        box(10.55, 0.0, 2.2, 0.4, 11.8, 8.6, "cavity_black"),
        # Recessed keying slot at top of RJ45 opening
        box(10.60, 0.0, 10.6, 0.35, 6.2, 1.8, "cavity_black"),
        # 8 gold spring contacts visible inside mouth
        *[box(10.30, -3.57 + i * 1.02, 2.6, 0.6, 0.36, 3.0, "gold_metal") for i in range(8)],
        # Front-face Green (top-left) and Yellow (top-right) integrated status LEDs
        box(10.62,  5.35, 11.2, 0.30, 2.4, 1.5, "led_green"),
        box(10.62, -5.35, 11.2, 0.30, 2.4, 1.5, "led_yellow"),
        # Plastic black rear housing skirt
        box(-9.8, 0.0, 0.05, 1.8, 14.8, 12.6, "epoxy_dark"),
        # Bottom-side THT soldered pins protruding through PCB (-2.6mm below board bottom)
        *[cyl_z(px, py, -2.6, 0.35, 2.8, "lead_silver") for px, py in [
            (-6.65, 4.44), (-9.19, 3.18), (-6.65, 1.90), (-9.19, 0.64),
            (-6.65, -0.64), (-9.19, -1.90), (-6.65, -3.18), (-9.19, -4.44),
            (4.61, 6.625), (4.61, 4.085), (4.61, -4.085), (4.61, -6.625),
        ]],
        cyl_z(-3.34,  7.745, -2.8, 0.60, 3.0, "steel_shell"),
        cyl_z(-3.34, -7.745, -2.8, 0.60, 3.0, "steel_shell"),
    ]
    return parts


def _make_usbc16_model() -> List[str]:
    # HRO TYPE-C-31-M-12 right-angle USB-C receptacle (7.35 x 8.94 x 3.26mm, mouth at +X=+3.35)
    parts = [
        box(-0.32, 0.0, 0.05, 7.35, 8.94, 3.16, "steel_shell"),
        box(3.26, 0.0, 0.40, 0.30, 8.20, 2.46, "cavity_black"),
        # Inner black USB-C tongue with gold contact fingers
        box(1.90, 0.0, 1.38, 2.60, 6.60, 0.56, "epoxy_black"),
        box(2.00, 0.0, 1.94, 2.20, 5.80, 0.06, "gold_metal"),
        # 4 shell through-hole mounting legs protruding slightly below board
        box(-3.13,  4.32, -2.2, 1.2, 0.45, 2.4, "steel_shell"),
        box(-3.13, -4.32, -2.2, 1.2, 0.45, 2.4, "steel_shell"),
        box( 1.05,  4.32, -2.2, 0.9, 0.45, 2.4, "steel_shell"),
        box( 1.05, -4.32, -2.2, 0.9, 0.45, 2.4, "steel_shell"),
    ]
    return parts


def _make_wj15edgk_model() -> List[str]:
    # Green 2-pin 3.81mm right-angle pluggable DC terminal header (WJ15EDGRC-3.81-02P, mouth at +X)
    parts = [
        box(0.0, 0.0, 0.05, 7.2, 8.6, 7.2, "term_green"),
        box(3.45, 0.0, 0.85, 0.45, 7.2, 5.6, "cavity_black"),
        # Two brass horizontal contact pins inside socket
        box(1.8, -1.905, 3.6, 3.2, 0.8, 0.8, "brass_pin"),
        box(1.8,  1.905, 3.6, 3.2, 0.8, 0.8, "brass_pin"),
        # Vertical THT solder legs below board
        cyl_z(0.0, -1.905, -2.8, 0.45, 3.0, "brass_pin"),
        cyl_z(0.0,  1.905, -2.8, 0.45, 3.0, "brass_pin"),
    ]
    return parts


def _make_b0505s_model() -> List[str]:
    # Mornsun B0505S-1WR3 SIP-4 isolated DC-DC converter (11.6 x 6.0 x 10.0mm)
    parts = [
        box(0.0, 0.0, 0.20, 11.6, 5.8, 9.8, "epoxy_black"),
        cyl_z(-4.4, -1.8, 9.95, 0.35, 0.08, "pin1_mark"),
        *[cyl_z(px, 0.0, -2.6, 0.28, 3.0, "lead_silver") for px in (-3.81, -1.27, 1.27, 3.81)],
    ]
    return parts


def _make_to252_model() -> List[str]:
    # FDD5614P TO-252 (DPAK) Power MOSFET
    parts = [
        # Exposed tinned drain tab (pad 2 at y=-1.5)
        box(0.0, -1.7, 0.0, 5.3, 5.1, 0.52, "lead_silver"),
        # Main black molded body
        box(0.0, 0.3, 0.12, 6.5, 6.0, 2.20, "epoxy_black"),
        # Gate (pad 1) & Source (pad 3) bent leads
        box(-2.28, 3.9, 0.0, 0.85, 1.9, 0.45, "lead_silver"),
        box( 2.28, 3.9, 0.0, 0.85, 1.9, 0.45, "lead_silver"),
        box(-2.28, 3.1, 0.20, 0.85, 0.5, 0.90, "lead_silver"),
        box( 2.28, 3.1, 0.20, 0.85, 0.5, 0.90, "lead_silver"),
    ]
    return parts


def _make_sot23_model(n_pins: int) -> List[str]:
    parts = [
        box(0.0, 0.0, 0.12, 2.9, 1.5, 1.05, "epoxy_black"),
        cyl_z(-0.95, 0.35, 1.15, 0.18, 0.04, "pin1_mark"),
    ]
    if n_pins == 3:
        pts = [(-0.95, 1.0), (0.95, 1.0), (0.0, -1.0)]
    elif n_pins == 5:
        pts = [(-0.95, 1.15), (0.0, 1.15), (0.95, 1.15), (0.95, -1.15), (-0.95, -1.15)]
    else:
        pts = [(-0.95, 1.15), (0.0, 1.15), (0.95, 1.15), (0.95, -1.15), (0.0, -1.15), (-0.95, -1.15)]
    for px, py in pts:
        parts.append(box(px, py, 0.0, 0.44, 0.55, 0.20, "lead_silver"))
    return parts


def _make_fpc12_model() -> List[str]:
    # 12-pin 0.5mm pitch FPC ZIF connector (ivory body + black flip lock actuator)
    parts = [
        box(0.0, 0.0, 0.05, 8.6, 4.2, 1.90, "ivory_plastic"),
        box(0.0, 1.35, 1.15, 7.4, 1.2, 0.85, "epoxy_black"),
        box(-4.1, 0.85, 0.0, 1.0, 1.4, 0.40, "lead_silver"),
        box( 4.1, 0.85, 0.0, 1.0, 1.4, 0.40, "lead_silver"),
        *[box(-2.75 + i * 0.5, -1.60, 0.0, 0.22, 0.90, 0.22, "gold_metal") for i in range(12)],
    ]
    return parts


def _make_tact_sw_model() -> List[str]:
    # 5.1x5.1mm SMD tactile button with brushed stainless bezel & black actuator cap
    return [
        box(0.0, 0.0, 0.05, 5.1, 5.1, 1.15, "epoxy_dark"),
        box(0.0, 0.0, 1.20, 4.8, 4.8, 0.16, "steel_shell"),
        cyl_z(0.0, 0.0, 1.36, 1.45, 0.65, "epoxy_black"),
        box(-2.55, -1.85, 0.0, 0.90, 0.65, 0.25, "lead_silver"),
        box( 2.55, -1.85, 0.0, 0.90, 0.65, 0.25, "lead_silver"),
        box(-2.55,  1.85, 0.0, 0.90, 0.65, 0.25, "lead_silver"),
        box( 2.55,  1.85, 0.0, 0.90, 0.65, 0.25, "lead_silver"),
    ]


def _make_slide_sw_model() -> List[str]:
    # 3-pos SP3T slide switch (SS13D07VG4)
    return [
        box(0.0, 0.0, 0.10, 12.4, 4.2, 3.6, "steel_shell"),
        # Actuator slider knob protruding outward (-Y in local coords -> -X left board edge after rot=90!)
        box(0.0, -3.2, 0.85, 2.2, 2.6, 2.0, "epoxy_black"),
        *[cyl_z(px, 0.0, -2.6, 0.28, 2.8, "lead_silver") for px in (-3.0, -1.0, 1.0, 3.0)],
    ]


def _make_cr1220_model() -> List[str]:
    # CR1220 SMD coin cell holder with gleaming silver lithium cell seated inside
    return [
        # Plastic base frame
        box(-0.6, 0.0, 0.05, 13.0, 12.2, 1.80, "epoxy_black"),
        # Metal positive spring contact & retention bridge
        box(-6.5, 0.0, 0.0, 1.8, 2.4, 0.35, "lead_silver"),
        box(0.0, 0.0, 2.75, 11.4, 4.2, 0.30, "steel_shell"),
        # CR1220 lithium coin cell inside holder (12.0mm dia x 2.0mm thick)
        cyl_z(0.2, 0.0, 0.65, 5.85, 2.05, "lead_silver"),
    ]


def _make_buzzer_model() -> List[str]:
    # MLT-7525 7.5x7.5x2.5mm SMD magnetic piezo buzzer with acoustic center port
    return [
        box(0.0, 0.0, 0.05, 7.5, 7.5, 2.45, "epoxy_black"),
        cyl_z(0.0, 0.0, 2.46, 1.15, 0.08, "cavity_black"),
        cyl_z(-2.5, -2.5, 2.48, 0.32, 0.06, "pin1_mark"),
        box(-3.4, 0.0, 0.0, 1.0, 2.0, 0.25, "lead_silver"),
        box( 3.4, 0.0, 0.0, 1.0, 2.0, 0.25, "lead_silver"),
    ]


def _make_led_rg_model() -> List[str]:
    return [
        box(0.0, 0.0, 0.05, 1.6, 1.6, 0.35, "white_plastic"),
        box(0.0, 0.0, 0.40, 1.3, 1.3, 0.40, "led_lens"),
        box(-0.6, -0.45, 0.0, 0.45, 0.40, 0.16, "gold_metal"),
        box( 0.6, -0.45, 0.0, 0.45, 0.40, 0.16, "gold_metal"),
        box(-0.6,  0.45, 0.0, 0.45, 0.40, 0.16, "gold_metal"),
        box( 0.6,  0.45, 0.0, 0.45, 0.40, 0.16, "gold_metal"),
    ]


def _make_swd_header_model() -> List[str]:
    # Unpopulated DNP footprint — emit subtle silkscreen-only low-profile gold rings (unpopulated in prod!)
    parts = []
    for px in (-1.27, 1.27):
        for py in (-2.54, 0.0, 2.54):
            parts.append(cyl_z(px, py, -0.02, 0.80, 0.06, "gold_metal"))
    return parts


def _make_inductor_model(sz: float, h: float) -> List[str]:
    # Shielded wirewound ferrite power inductor (SWPA6045 / FNR4030)
    return [
        box(0.0, 0.0, 0.06, sz, sz, h, "ferrite_grey"),
        box(0.0, 0.0, h + 0.06, sz * 0.88, sz * 0.88, 0.12, "epoxy_dark"),
        box(-sz * 0.42, 0.0, 0.0, sz * 0.22, sz * 0.80, 0.30, "lead_silver"),
        box(+sz * 0.42, 0.0, 0.0, sz * 0.22, sz * 0.80, 0.30, "lead_silver"),
    ]


def _make_xtal_model(sx: float, sy: float, sz: float) -> List[str]:
    return [
        box(0.0, 0.0, 0.02, sx, sy, sz * 0.55, "epoxy_dark"),
        box(0.0, 0.0, sz * 0.57, sx * 0.92, sy * 0.90, sz * 0.43, "xtal_lid"),
        cyl_z(-sx * 0.30, sy * 0.24, sz, 0.16, 0.04, "epoxy_black"),
    ]


def generate_all_3d_models(models_dir: Path) -> None:
    models_dir.mkdir(parents=True, exist_ok=True)
    catalog = {
        "LQFP-100_14x14":       _make_lqfp100_model(),
        "QFN-24-EP_4x4":        _make_qfn24_model(),
        "SOIC-8":               _make_soic_model(3.9, 4.9, 1.45, 4, 1.27, 2.65),
        "SOIC-8-208":           _make_soic_model(5.3, 5.3, 1.75, 4, 1.27, 3.35),
        "SO-8-EP":              _make_soic_model(3.9, 4.9, 1.45, 4, 1.27, 2.65),
        "SOIC-16W":             _make_soic_model(7.5, 10.3, 2.20, 8, 1.27, 4.65),
        "FPC_12P_0.5mm":        _make_fpc12_model(),
        "USB_C_16P":            _make_usbc16_model(),
        "HR911105A":            _make_hr911105a_model(),
        "TO-252-2":             _make_to252_model(),
        "SOT-23":               _make_sot23_model(3),
        "SOT-23-5":             _make_sot23_model(5),
        "SOT-23-6":             _make_sot23_model(6),
        "WJ15EDGK_2P":          _make_wj15edgk_model(),
        "SIP-4_B0505S":         _make_b0505s_model(),
        "SW_TACT_5.1":          _make_tact_sw_model(),
        "SW_SLIDE_SP3T":        _make_slide_sw_model(),
        "CR1220_SMD":           _make_cr1220_model(),
        "BZ_7525":              _make_buzzer_model(),
        "LED_0606_RG":          _make_led_rg_model(),
        "PinHeader_2x03_2.54":  _make_swd_header_model(),
        "TestPoint_1.5mm":      [cyl_z(0.0, 0.0, 0.0, 0.68, 0.06, "gold_metal")],
        "XTAL_3225":            _make_xtal_model(3.2, 2.5, 0.75),
        "XTAL_3215":            _make_xtal_model(3.2, 1.5, 0.75),
        "L_6045":               _make_inductor_model(6.0, 4.4),
        "L_4030":               _make_inductor_model(4.0, 2.9),
        "F_1812":               _make_chip_2p(4.5, 3.2, 0.95, 0.65, "fuse_green"),
        "F_1206":               _make_chip_2p(3.2, 1.6, 0.75, 0.50, "fuse_green"),
        "D_SMB":                _make_diode_2p(4.5, 3.6, 2.15, 2.15, 1.90),
        "D_SMA":                _make_diode_2p(4.2, 2.6, 2.00, 2.00, 1.40),
        "D_SOD123":             _make_diode_2p(2.7, 1.6, 1.10, 1.60, 0.65),
        "R_1206":               _make_chip_2p(3.2, 1.6, 0.55, 0.50, "res_black"),
        "C_1206":               _make_chip_2p(3.2, 1.6, 1.15, 0.55, "ceramic_tan"),
        "C_0805":               _make_chip_2p(2.0, 1.25, 1.10, 0.42, "ceramic_tan"),
        "C_0603":               _make_chip_2p(1.6, 0.80, 0.80, 0.35, "ceramic_lt"),
        "FB_0603":              _make_chip_2p(1.6, 0.80, 0.80, 0.35, "ferrite_grey"),
        "R_0402":               _make_chip_2p(1.0, 0.50, 0.35, 0.24, "res_black"),
        "C_0402":               _make_chip_2p(1.0, 0.50, 0.50, 0.24, "ceramic_tan"),
    }
    for name, parts in catalog.items():
        _write_wrl(models_dir / f"{name}.wrl", parts)
    print(f"Generated {len(catalog)} VRML 2.0 3D models in {models_dir}")


if __name__ == "__main__":
    root = Path(__file__).resolve().parent.parent
    generate_all_3d_models(root / "3dmodels")
