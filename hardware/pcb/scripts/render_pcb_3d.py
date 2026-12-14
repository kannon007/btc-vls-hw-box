"""Photorealistic 3D Populated PCB Front & Back Renderer (Pure NumPy + PIL Perspective PBR Engine).

Reads:
  - Real KiCad 8 board `vls_hw_box.kicad_pcb` (exact 159 component footprints, coordinates, rotations, holes)
  - Real KiCad 8 high-res top/bottom layer textures (`vls_tex_top.png`, `vls_tex_bot.png`, `vls_metal_top.png`, `vls_metal_bot.png`)

Renders (2x supersampled anti-aliased Z-buffer + perspective texture mapping + Blinn-Phong metallic PBR +
soft cast component shadows + laser-etched IC markings + underside THT solder fillets):
  - hardware/renders/pcb_3d_top.png    (1800x1200 hero 3/4 isometric top populated view)
  - hardware/renders/pcb_3d_bottom.png (1800x1200 hero 3/4 isometric underside view with THT pins & B.Cu routing)
"""

import math
import re
import sys
from pathlib import Path
from typing import Dict, List, Optional, Tuple

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

BOARD_W = 85.0
BOARD_H = 65.0
BOARD_T = 1.60
BOARD_R = 2.0

MOUNTING_HOLES = [(4.0, 4.0), (81.0, 4.0), (4.0, 61.0), (81.0, 61.0)]

# PBR Material table: (base_rgb [0..1], ambient_k, diffuse_k, spec_k, shininess, metal_tint [0..1])
MATS = {
    "fr4_edge":   ((0.46, 0.44, 0.28), 0.32, 0.68, 0.14,  18.0, 0.0),
    "ic_epoxy":   ((0.11, 0.115, 0.125), 0.24, 0.66, 0.32,  36.0, 0.1),
    "ic_top":     ((0.15, 0.155, 0.17), 0.25, 0.65, 0.24,  24.0, 0.1),
    "pin1_dot":   ((0.76, 0.76, 0.74), 0.45, 0.55, 0.10,  12.0, 0.0),
    "silver":     ((0.78, 0.81, 0.85), 0.28, 0.56, 0.88,  72.0, 0.85),
    "solder":     ((0.80, 0.82, 0.85), 0.26, 0.50, 0.95,  96.0, 0.92),
    "steel":      ((0.68, 0.71, 0.75), 0.26, 0.56, 0.82,  58.0, 0.80),
    "gold":       ((0.90, 0.72, 0.26), 0.26, 0.52, 0.92,  80.0, 0.90),
    "ceramic":    ((0.58, 0.39, 0.22), 0.30, 0.64, 0.35,  32.0, 0.10),
    "ceramic_lt": ((0.69, 0.51, 0.31), 0.30, 0.64, 0.30,  28.0, 0.05),
    "ferrite":    ((0.20, 0.21, 0.23), 0.26, 0.64, 0.25,  22.0, 0.15),
    "term_green": ((0.09, 0.54, 0.22), 0.28, 0.66, 0.34,  34.0, 0.05),
    "fuse_green": ((0.12, 0.44, 0.24), 0.28, 0.66, 0.28,  26.0, 0.05),
    "ivory":      ((0.88, 0.85, 0.78), 0.34, 0.62, 0.28,  28.0, 0.0),
    "xtal_lid":   ((0.80, 0.77, 0.68), 0.28, 0.54, 0.78,  64.0, 0.78),
    "cavity":     ((0.03, 0.035, 0.04), 0.20, 0.30, 0.04,   8.0, 0.0),
    "led_green":  ((0.14, 0.88, 0.30), 0.58, 0.55, 0.65,  64.0, 0.1),
    "led_yellow": ((0.94, 0.76, 0.14), 0.58, 0.55, 0.65,  64.0, 0.1),
}

# Crisp laser-etched IC markings drawn onto top of major IC packages
IC_LABELS = {
    "U0": ("STM32H743", "VIT6"),
    "U1": ("LM5164", ""),
    "U3": ("FM25V10", ""),
    "U4": ("W25Q64", ""),
    "U5": ("ATECC608B", ""),
    "U6": ("8720A", ""),
    "U7": ("ADuM3160", "2500Vrms"),
    "U8": ("B0505S", "1WR3"),
    "L1": ("470", ""),
    "L2": ("4R7", ""),
    "BT1": ("CR1220 3V", "+"),
}


def parse_footprints_from_pcb(pcb_text: str):
    out = []
    blocks = re.split(r"\n\s*\(footprint\s+", pcb_text)
    for blk in blocks[1:]:
        fm = re.match(r'"(?:VLS:)?([^"]+)"', blk)
        am = re.search(r"\n\s*\(at\s+([-0-9.]+)\s+([-0-9.]+)(?:\s+([-0-9.]+))?\)", blk)
        rm = re.search(r'\(property\s+"Reference"\s+"([^"]+)"', blk)
        if not (fm and am and rm):
            continue
        out.append((rm.group(1), fm.group(1), float(am.group(1)), float(am.group(2)), float(am.group(3)) if am.group(3) else 0.0))
    return out


class Camera:
    def __init__(self, eye, target, up, fov_deg: float, w: int, h: int):
        self.eye = np.array(eye, dtype=np.float64)
        self.target = np.array(target, dtype=np.float64)
        fwd = self.target - self.eye
        fwd /= np.linalg.norm(fwd)
        right = np.cross(fwd, np.array(up, dtype=np.float64))
        right /= np.linalg.norm(right)
        true_up = np.cross(right, fwd)
        self.fwd = fwd
        self.right = right
        self.up = true_up
        self.w = w
        self.h = h
        self.focal = (0.5 * w) / math.tan(math.radians(fov_deg * 0.5))
        self.cx = w * 0.5
        self.cy = h * 0.5
        # World -> Camera basis matrix rows: [right, up, fwd]
        self.R = np.stack([right, true_up, fwd], axis=0)

    def project(self, pts: np.ndarray) -> Tuple[np.ndarray, np.ndarray, np.ndarray]:
        """Project (N, 3) world points -> (u, v, z_cam)."""
        rel = pts - self.eye[None, :]
        cam = rel @ self.R.T
        z = np.maximum(cam[:, 2], 1e-4)
        u = self.cx + self.focal * (cam[:, 0] / z)
        v = self.cy - self.focal * (cam[:, 1] / z)
        return u, v, z


class Scene3D:
    """Collects triangle primitives (v0, v1, v2, mat_key, optional label_info) in centered PCB mm coordinates:
       X_w = x_kicad - BOARD_W/2  (right)
       Y_w = BOARD_H/2 - y_kicad  (up in PCB top view)
       Z_w = 0 (bottom copper) .. BOARD_T (top copper) .. +Z (components)
    """

    def __init__(self):
        self.tris: List[Tuple[np.ndarray, str]] = []  # (3x3 verts, mat_key)
        self.shadows: List[Tuple[float, float, float, float, float]] = []  # (x1, y1, x2, y2, height) in KiCad mm
        self.labels: List[Tuple[np.ndarray, str, str]] = []  # (4x3 quad corners TL,TR,BR,BL, line1, line2)

    @staticmethod
    def _to_world(fx: float, fy: float, frot_deg: float, lx: float, ly: float, lz: float) -> np.ndarray:
        rad = math.radians(frot_deg)
        c, s = math.cos(rad), math.sin(rad)
        wx = fx + lx * c + ly * s
        wy = fy - lx * s + ly * c
        return np.array([wx - BOARD_W * 0.5, BOARD_H * 0.5 - wy, BOARD_T + lz], dtype=np.float64)

    def add_box(self, mat_key: str, fx: float, fy: float, frot: float, lx: float, ly: float, z0: float, sx: float, sy: float, sz: float, cast_shadow: bool = False):
        hx, hy = sx * 0.5, sy * 0.5
        z1 = z0 + sz
        # 8 corners in local KiCad coords (note local Y is down -> world Y is up)
        c = [
            self._to_world(fx, fy, frot, lx - hx, ly - hy, z0),  # 0: b TL
            self._to_world(fx, fy, frot, lx + hx, ly - hy, z0),  # 1: b TR
            self._to_world(fx, fy, frot, lx + hx, ly + hy, z0),  # 2: b BR
            self._to_world(fx, fy, frot, lx - hx, ly + hy, z0),  # 3: b BL
            self._to_world(fx, fy, frot, lx - hx, ly - hy, z1),  # 4: t TL
            self._to_world(fx, fy, frot, lx + hx, ly - hy, z1),  # 5: t TR
            self._to_world(fx, fy, frot, lx + hx, ly + hy, z1),  # 6: t BR
            self._to_world(fx, fy, frot, lx - hx, ly + hy, z1),  # 7: t BL
        ]
        # Outward CCW faces in right-handed world space (X right, Y up, Z out)
        # Note: ly-hy is +Y_world, ly+hy is -Y_world!
        # So top face (+Z normal): 7(-X,-Y) -> 6(+X,-Y) -> 5(+X,+Y) -> 4(-X,+Y)
        quads = [
            (7, 6, 5, 4),  # Top (+Z)
            (0, 1, 2, 3),  # Bottom (-Z)
            (3, 2, 6, 7),  # Front (-Y_world / +ly)
            (1, 0, 4, 5),  # Back (+Y_world / -ly)
            (2, 1, 5, 6),  # Right (+X)
            (0, 3, 7, 4),  # Left (-X)
        ]
        for a, b, d, e in quads:
            self.tris.append((np.stack([c[a], c[b], c[d]]), mat_key))
            self.tris.append((np.stack([c[a], c[d], c[e]]), mat_key))

        if cast_shadow and sz >= 0.45 and z0 >= -0.05:
            rad = math.radians(frot)
            ca, sa = math.cos(rad), math.sin(rad)
            pts_k = [
                (fx + (lx + dx) * ca + (ly + dy) * sa, fy - (lx + dx) * sa + (ly + dy) * ca)
                for dx in (-hx, hx) for dy in (-hy, hy)
            ]
            xs = [p[0] for p in pts_k]
            ys = [p[1] for p in pts_k]
            self.shadows.append((min(xs), min(ys), max(xs), max(ys), z1))

    def add_cyl(self, mat_key: str, fx: float, fy: float, frot: float, lx: float, ly: float, z0: float, radius: float, height: float, segs: int = 18):
        z1 = z0 + height
        ctr_b = self._to_world(fx, fy, frot, lx, ly, z0)
        ctr_t = self._to_world(fx, fy, frot, lx, ly, z1)
        ring_b = []
        ring_t = []
        for i in range(segs):
            a = 2.0 * math.pi * i / segs
            # Angle increasing CCW in world XY -> local_x = +r*cos(a), local_y = -r*sin(a)
            dx, dy = radius * math.cos(a), -radius * math.sin(a)
            ring_b.append(self._to_world(fx, fy, frot, lx + dx, ly + dy, z0))
            ring_t.append(self._to_world(fx, fy, frot, lx + dx, ly + dy, z1))
        for i in range(segs):
            j = (i + 1) % segs
            # Top cap (+Z)
            self.tris.append((np.stack([ctr_t, ring_t[i], ring_t[j]]), mat_key))
            # Bottom cap (-Z)
            self.tris.append((np.stack([ctr_b, ring_b[j], ring_b[i]]), mat_key))
            # Side wall (outward)
            self.tris.append((np.stack([ring_b[i], ring_b[j], ring_t[j]]), mat_key))
            self.tris.append((np.stack([ring_b[i], ring_t[j], ring_t[i]]), mat_key))

    def add_label_quad(self, fx: float, fy: float, frot: float, lx: float, ly: float, z: float, sx: float, sy: float, l1: str, l2: str):
        hx, hy = sx * 0.5, sy * 0.5
        quad = np.stack([
            self._to_world(fx, fy, frot, lx - hx, ly - hy, z),
            self._to_world(fx, fy, frot, lx + hx, ly - hy, z),
            self._to_world(fx, fy, frot, lx + hx, ly + hy, z),
            self._to_world(fx, fy, frot, lx - hx, ly + hy, z),
        ])
        self.labels.append((quad, l1, l2))

    def add_board_side_walls(self):
        """Add realistic olive-tan FR-4 fiberglass outer perimeter wall with 2.0mm rounded corners."""
        pts = []
        segs = 10
        corners = [
            (BOARD_W - BOARD_R, BOARD_R, -math.pi * 0.5, 0.0),
            (BOARD_W - BOARD_R, BOARD_H - BOARD_R, 0.0, math.pi * 0.5),
            (BOARD_R, BOARD_H - BOARD_R, math.pi * 0.5, math.pi),
            (BOARD_R, BOARD_R, math.pi, math.pi * 1.5),
        ]
        for cx, cy, a0, a1 in corners:
            for i in range(segs + 1):
                a = a0 + (a1 - a0) * (i / segs)
                pts.append((cx + BOARD_R * math.cos(a), cy + BOARD_R * math.sin(a)))
        n = len(pts)
        for i in range(n):
            j = (i + 1) % n
            x0, y0 = pts[i][0] - BOARD_W * 0.5, BOARD_H * 0.5 - pts[i][1]
            x1, y1 = pts[j][0] - BOARD_W * 0.5, BOARD_H * 0.5 - pts[j][1]
            b0 = np.array([x0, y0, 0.0])
            b1 = np.array([x1, y1, 0.0])
            t0 = np.array([x0, y0, BOARD_T])
            t1 = np.array([x1, y1, BOARD_T])
            # pts go CW in KiCad = CW in world XY -> outward normal uses (b1 -> b0 -> t0 -> t1)
            self.tris.append((np.stack([b1, b0, t0]), "fr4_edge"))
            self.tris.append((np.stack([b1, t0, t1]), "fr4_edge"))


def populate_component(sc: Scene3D, ref: str, fp: str, fx: float, fy: float, frot: float):
    if fp in ("PinHeader_2x03_2.54", "TestPoint_1.5mm", "MountingHole_3.2mm_M3"):
        return
    # Pro Dual-Isolated Hero Showcase: U7 ADuM3160 & U8 B0505S populated, R36-R39 DNP bare gold pads!
    if ref in ("R36", "R37", "R38", "R39"):
        return

    if fp == "LQFP-100_14x14":
        sc.add_box("ic_epoxy", fx, fy, frot, 0, 0, 0.12, 14.0, 14.0, 1.38, cast_shadow=True)
        sc.add_box("ic_top",   fx, fy, frot, 0, 0, 1.50, 13.2, 13.2, 0.10)
        sc.add_cyl("pin1_dot", fx, fy, frot, -5.2, -5.2, 1.59, 0.50, 0.04, 14)
        sc.add_label_quad(fx, fy, frot, 0, 0, 1.63, 11.5, 5.5, *IC_LABELS["U0"])
        for i in range(25):
            p = -6.0 + i * 0.5
            sc.add_box("silver", fx, fy, frot, -7.58, p, 0.0, 1.00, 0.22, 0.20)
            sc.add_box("silver", fx, fy, frot, -7.08, p, 0.14, 0.20, 0.22, 0.72)
            sc.add_box("silver", fx, fy, frot, p, 7.58, 0.0, 0.22, 1.00, 0.20)
            sc.add_box("silver", fx, fy, frot, p, 7.08, 0.14, 0.22, 0.20, 0.72)
            sc.add_box("silver", fx, fy, frot, 7.58, -p, 0.0, 1.00, 0.22, 0.20)
            sc.add_box("silver", fx, fy, frot, 7.08, -p, 0.14, 0.20, 0.22, 0.72)
            sc.add_box("silver", fx, fy, frot, -p, -7.58, 0.0, 0.22, 1.00, 0.20)
            sc.add_box("silver", fx, fy, frot, -p, -7.08, 0.14, 0.22, 0.20, 0.72)

    elif fp == "QFN-24-EP_4x4":
        sc.add_box("ic_epoxy", fx, fy, frot, 0, 0, 0.04, 4.0, 4.0, 0.88, cast_shadow=True)
        sc.add_cyl("pin1_dot", fx, fy, frot, -1.35, -1.35, 0.91, 0.24, 0.04, 12)
        if ref in IC_LABELS:
            sc.add_label_quad(fx, fy, frot, 0, 0, 0.94, 3.4, 2.0, *IC_LABELS[ref])
        for i in range(6):
            p = -1.25 + i * 0.5
            sc.add_box("silver", fx, fy, frot, -2.02, p, 0.0, 0.22, 0.24, 0.28)
            sc.add_box("silver", fx, fy, frot, p, 2.02, 0.0, 0.24, 0.22, 0.28)
            sc.add_box("silver", fx, fy, frot, 2.02, -p, 0.0, 0.22, 0.24, 0.28)
            sc.add_box("silver", fx, fy, frot, -p, -2.02, 0.0, 0.24, 0.22, 0.28)

    elif fp in ("SOIC-8", "SOIC-8-208", "SO-8-EP", "SOIC-16W"):
        bw, bh, bz, nps, lx = {
            "SOIC-8":     (3.9, 4.9, 1.45, 4, 2.65),
            "SO-8-EP":    (3.9, 4.9, 1.45, 4, 2.65),
            "SOIC-8-208": (5.3, 5.3, 1.75, 4, 3.35),
            "SOIC-16W":   (7.5, 10.3, 2.25, 8, 4.65),
        }[fp]
        sc.add_box("ic_epoxy", fx, fy, frot, 0, 0, 0.12, bw, bh, bz, cast_shadow=True)
        sc.add_cyl("pin1_dot", fx, fy, frot, -bw * 0.32, -(bh * 0.5 - 0.85), 0.12 + bz, 0.30, 0.05, 12)
        if ref in IC_LABELS:
            sc.add_label_quad(fx, fy, 0.0, 0, 0, 0.15 + bz, min(bw, bh) * 0.90, 2.6, *IC_LABELS[ref])
        y0 = -1.27 * (nps - 1) * 0.5
        for i in range(nps):
            py = y0 + i * 1.27
            for sg in (-1.0, 1.0):
                sc.add_box("silver", fx, fy, frot, sg * lx, py, 0.0, 0.92, 0.42, 0.22)
                sc.add_box("silver", fx, fy, frot, sg * (bw * 0.5 + 0.18), py, 0.14, 0.22, 0.42, bz * 0.50)

    elif fp == "HR911105A":
        sc.add_box("steel",      fx, fy, frot, 0.0, 0.0, 0.15, 21.3, 15.8, 13.2, cast_shadow=True)
        sc.add_box("cavity",     fx, fy, frot, 10.55, 0.0, 2.2, 0.45, 11.8, 8.6)
        sc.add_box("cavity",     fx, fy, frot, 10.60, 0.0, 10.6, 0.38, 6.2, 1.8)
        for i in range(8):
            sc.add_box("gold", fx, fy, frot, 10.32, -3.57 + i * 1.02, 2.6, 0.60, 0.34, 3.0)
        sc.add_box("led_green",  fx, fy, frot, 10.62,  5.35, 11.2, 0.35, 2.4, 1.5)
        sc.add_box("led_yellow", fx, fy, frot, 10.62, -5.35, 11.2, 0.35, 2.4, 1.5)
        sc.add_box("ic_top",     fx, fy, frot, -9.8, 0.0, 0.05, 1.8, 14.8, 12.6)
        # Underside THT solder pins & fillets protruding below bottom copper
        for px, py in [
            (-6.65, 4.44), (-9.19, 3.18), (-6.65, 1.90), (-9.19, 0.64),
            (-6.65, -0.64), (-9.19, -1.90), (-6.65, -3.18), (-9.19, -4.44),
            (4.61, 6.625), (4.61, 4.085), (4.61, -4.085), (4.61, -6.625),
        ]:
            sc.add_cyl("silver", fx, fy, frot, px, py, -BOARD_T - 1.6, 0.32, 1.65, 10)
            sc.add_cyl("solder", fx, fy, frot, px, py, -BOARD_T - 0.50, 0.62, 0.50, 12)
        for sy in (7.745, -7.745):
            sc.add_cyl("steel",  fx, fy, frot, -3.34, sy, -BOARD_T - 1.8, 0.58, 1.85, 12)
            sc.add_cyl("solder", fx, fy, frot, -3.34, sy, -BOARD_T - 0.65, 0.96, 0.65, 12)

    elif fp == "USB_C_16P":
        sc.add_box("steel",    fx, fy, frot, -0.32, 0.0, 0.05, 7.35, 8.94, 3.16, cast_shadow=True)
        sc.add_box("cavity",   fx, fy, frot, 3.26, 0.0, 0.40, 0.32, 8.20, 2.46)
        sc.add_box("ic_epoxy", fx, fy, frot, 1.90, 0.0, 1.38, 2.60, 6.60, 0.56)
        sc.add_box("gold",     fx, fy, frot, 2.00, 0.0, 1.94, 2.20, 5.80, 0.06)
        for lx, ly in ((-3.13, 4.32), (-3.13, -4.32), (1.05, 4.32), (1.05, -4.32)):
            sc.add_box("steel",  fx, fy, frot, lx, ly, -BOARD_T - 1.0, 1.0, 0.42, 1.05)
            sc.add_box("solder", fx, fy, frot, lx, ly, -BOARD_T - 0.42, 1.4, 0.72, 0.42)

    elif fp == "WJ15EDGK_2P":
        sc.add_box("term_green", fx, fy, frot, 0.0, 0.0, 0.05, 7.2, 8.6, 7.2, cast_shadow=True)
        sc.add_box("cavity",     fx, fy, frot, 3.45, 0.0, 0.85, 0.45, 7.2, 5.6)
        sc.add_box("gold",       fx, fy, frot, 1.8, -1.905, 3.4, 3.2, 0.8, 0.8)
        sc.add_box("gold",       fx, fy, frot, 1.8,  1.905, 3.4, 3.2, 0.8, 0.8)
        for py in (-1.905, 1.905):
            sc.add_cyl("gold",   fx, fy, frot, 0.0, py, -BOARD_T - 1.7, 0.44, 1.75, 10)
            sc.add_cyl("solder", fx, fy, frot, 0.0, py, -BOARD_T - 0.62, 0.88, 0.62, 12)

    elif fp == "SIP-4_B0505S":
        sc.add_box("ic_epoxy", fx, fy, frot, 0.0, 0.0, 0.20, 11.6, 5.8, 9.8, cast_shadow=True)
        sc.add_cyl("pin1_dot", fx, fy, frot, -4.4, -1.8, 10.0, 0.35, 0.06, 12)
        sc.add_label_quad(fx, fy, 0.0, 0, 0, 10.05, 9.8, 3.6, *IC_LABELS["U8"])
        for px in (-3.81, -1.27, 1.27, 3.81):
            sc.add_cyl("silver", fx, fy, frot, px, 0.0, -BOARD_T - 1.6, 0.28, 1.65, 10)
            sc.add_cyl("solder", fx, fy, frot, px, 0.0, -BOARD_T - 0.52, 0.62, 0.52, 12)

    elif fp == "TO-252-2":
        sc.add_box("silver",   fx, fy, frot, 0.0, -1.7, 0.0, 5.3, 5.1, 0.52)
        sc.add_box("ic_epoxy", fx, fy, frot, 0.0, 0.3, 0.12, 6.5, 6.0, 2.25, cast_shadow=True)
        for lx in (-2.28, 2.28):
            sc.add_box("silver", fx, fy, frot, lx, 3.9, 0.0, 0.85, 1.9, 0.45)
            sc.add_box("silver", fx, fy, frot, lx, 3.1, 0.20, 0.85, 0.5, 0.90)

    elif fp in ("SOT-23", "SOT-23-5", "SOT-23-6"):
        sc.add_box("ic_epoxy", fx, fy, frot, 0.0, 0.0, 0.12, 2.9, 1.5, 1.05, cast_shadow=True)
        pts = {
            "SOT-23":   [(-0.95, 1.0), (0.95, 1.0), (0.0, -1.0)],
            "SOT-23-5": [(-0.95, 1.15), (0.0, 1.15), (0.95, 1.15), (0.95, -1.15), (-0.95, -1.15)],
            "SOT-23-6": [(-0.95, 1.15), (0.0, 1.15), (0.95, 1.15), (0.95, -1.15), (0.0, -1.15), (-0.95, -1.15)],
        }[fp]
        for px, py in pts:
            sc.add_box("silver", fx, fy, frot, px, py, 0.0, 0.44, 0.55, 0.20)

    elif fp == "FPC_12P_0.5mm":
        sc.add_box("ivory",    fx, fy, frot, 0.0, 0.0, 0.05, 8.6, 4.2, 1.95, cast_shadow=True)
        sc.add_box("ic_epoxy", fx, fy, frot, 0.0, 1.35, 1.20, 7.4, 1.2, 0.85)
        sc.add_box("silver",   fx, fy, frot, -4.1, 0.85, 0.0, 1.0, 1.4, 0.40)
        sc.add_box("silver",   fx, fy, frot,  4.1, 0.85, 0.0, 1.0, 1.4, 0.40)
        for i in range(12):
            sc.add_box("gold", fx, fy, frot, -2.75 + i * 0.5, -1.60, 0.0, 0.22, 0.90, 0.22)

    elif fp == "SW_TACT_5.1":
        sc.add_box("ic_top",   fx, fy, frot, 0.0, 0.0, 0.05, 5.1, 5.1, 1.15, cast_shadow=True)
        sc.add_box("steel",    fx, fy, frot, 0.0, 0.0, 1.20, 4.8, 4.8, 0.18)
        sc.add_cyl("ic_epoxy", fx, fy, frot, 0.0, 0.0, 1.38, 1.45, 0.68, 18)
        for lx in (-2.55, 2.55):
            for ly in (-1.85, 1.85):
                sc.add_box("silver", fx, fy, frot, lx, ly, 0.0, 0.90, 0.65, 0.25)

    elif fp == "SW_SLIDE_SP3T":
        sc.add_box("steel",    fx, fy, frot, 0.0, 0.0, 0.10, 12.4, 4.2, 3.6, cast_shadow=True)
        sc.add_box("ic_epoxy", fx, fy, frot, 0.0, -3.2, 0.85, 2.2, 2.6, 2.0)
        for px in (-3.0, -1.0, 1.0, 3.0):
            sc.add_cyl("silver", fx, fy, frot, px, 0.0, -BOARD_T - 1.5, 0.28, 1.55, 10)
            sc.add_cyl("solder", fx, fy, frot, px, 0.0, -BOARD_T - 0.50, 0.58, 0.50, 10)

    elif fp == "CR1220_SMD":
        sc.add_box("ic_epoxy", fx, fy, frot, -0.6, 0.0, 0.05, 13.0, 12.2, 1.80, cast_shadow=True)
        sc.add_box("silver",   fx, fy, frot, -6.5, 0.0, 0.0, 1.8, 2.4, 0.35)
        sc.add_cyl("silver",   fx, fy, frot, 0.2, 0.0, 0.65, 5.85, 2.05, 28)
        sc.add_box("steel",    fx, fy, frot, 0.0, 0.0, 2.72, 11.4, 4.2, 0.30)
        sc.add_label_quad(fx, fy, 0.0, 0.2, 0.0, 3.05, 9.0, 3.2, *IC_LABELS["BT1"])

    elif fp == "BZ_7525":
        sc.add_box("ic_epoxy", fx, fy, frot, 0.0, 0.0, 0.05, 7.5, 7.5, 2.45, cast_shadow=True)
        sc.add_cyl("cavity",   fx, fy, frot, 0.0, 0.0, 2.46, 1.15, 0.08, 16)
        sc.add_cyl("pin1_dot", fx, fy, frot, -2.5, -2.5, 2.48, 0.32, 0.06, 12)
        sc.add_box("silver",   fx, fy, frot, -3.4, 0.0, 0.0, 1.0, 2.0, 0.25)
        sc.add_box("silver",   fx, fy, frot,  3.4, 0.0, 0.0, 1.0, 2.0, 0.25)

    elif fp == "LED_0606_RG":
        sc.add_box("ivory",     fx, fy, frot, 0.0, 0.0, 0.05, 1.6, 1.6, 0.35)
        sc.add_box("led_green", fx, fy, frot, 0.0, 0.0, 0.40, 1.25, 1.25, 0.42)

    elif fp in ("L_6045", "L_4030"):
        sz, h = (6.0, 4.4) if fp == "L_6045" else (4.0, 2.9)
        sc.add_box("ferrite", fx, fy, frot, 0.0, 0.0, 0.06, sz, sz, h, cast_shadow=True)
        sc.add_box("ic_top",  fx, fy, frot, 0.0, 0.0, h + 0.06, sz * 0.88, sz * 0.88, 0.14)
        if ref in IC_LABELS:
            sc.add_label_quad(fx, fy, 0.0, 0, 0, h + 0.22, sz * 0.72, sz * 0.42, *IC_LABELS[ref])
        sc.add_box("silver",  fx, fy, frot, -sz * 0.42, 0.0, 0.0, sz * 0.22, sz * 0.80, 0.30)
        sc.add_box("silver",  fx, fy, frot, +sz * 0.42, 0.0, 0.0, sz * 0.22, sz * 0.80, 0.30)

    elif fp in ("XTAL_3225", "XTAL_3215"):
        sx, sy = (3.2, 2.5) if fp == "XTAL_3225" else (3.2, 1.5)
        sc.add_box("ic_top",   fx, fy, frot, 0.0, 0.0, 0.02, sx, sy, 0.42, cast_shadow=True)
        sc.add_box("xtal_lid", fx, fy, frot, 0.0, 0.0, 0.44, sx * 0.92, sy * 0.90, 0.34)

    elif fp in ("D_SMB", "D_SMA", "D_SOD123"):
        lx, ly, lz, px, lw = {
            "D_SMB":    (4.5, 3.6, 2.15, 2.15, 1.90),
            "D_SMA":    (4.2, 2.6, 2.00, 2.00, 1.40),
            "D_SOD123": (2.7, 1.6, 1.10, 1.60, 0.65),
        }[fp]
        sc.add_box("ic_epoxy", fx, fy, frot, 0.0, 0.0, 0.12, lx, ly, lz, cast_shadow=True)
        sc.add_box("pin1_dot", fx, fy, frot, -lx * 0.34, 0.0, 0.12 + lz, lx * 0.13, ly * 0.96, 0.05)
        sc.add_box("silver",   fx, fy, frot, -px, 0.0, 0.0, 0.9, lw, 0.25)
        sc.add_box("silver",   fx, fy, frot, +px, 0.0, 0.0, 0.9, lw, 0.25)

    else:
        chip_spec = {
            "F_1812":  (4.5, 3.2, 0.95, 0.65, "fuse_green"),
            "F_1206":  (3.2, 1.6, 0.75, 0.50, "fuse_green"),
            "R_1206":  (3.2, 1.6, 0.55, 0.50, "ic_epoxy"),
            "C_1206":  (3.2, 1.6, 1.15, 0.55, "ceramic"),
            "C_0805":  (2.0, 1.25, 1.10, 0.42, "ceramic"),
            "C_0603":  (1.6, 0.80, 0.80, 0.35, "ceramic_lt"),
            "FB_0603": (1.6, 0.80, 0.80, 0.35, "ferrite"),
            "R_0402":  (1.0, 0.50, 0.38, 0.24, "ic_epoxy"),
            "C_0402":  (1.0, 0.50, 0.52, 0.24, "ceramic"),
        }.get(fp)
        if chip_spec:
            lx, ly, lz, cw, bmat = chip_spec
            sc.add_box(bmat,     fx, fy, frot, 0.0, 0.0, 0.02, max(0.2, lx - 2 * cw), ly * 0.96, lz * 0.96, cast_shadow=(lz >= 0.75))
            sc.add_box("silver", fx, fy, frot, -(lx - cw) * 0.5, 0.0, 0.0, cw, ly, lz)
            sc.add_box("silver", fx, fy, frot, +(lx - cw) * 0.5, 0.0, 0.0, cw, ly, lz)


def bake_soft_shadows_into_top_tex(tex_img: Image.Image, shadows: List[Tuple[float, float, float, float, float]]) -> Image.Image:
    """Bake soft studio key-light drop shadows of every 3D component onto the top PCB texture!"""
    w, h = tex_img.size
    sx, sy = w / BOARD_W, h / BOARD_H
    sh = Image.new("L", (w, h), 0)
    dr = ImageDraw.Draw(sh)
    # Key light sits toward top-left-front -> shadows fall slightly +X / -Y (up-right in KiCad)
    for x1, y1, x2, y2, z_h in shadows:
        ox = min(3.8, z_h * 0.32)
        oy = min(2.8, z_h * 0.24)
        alpha = min(145, int(42 + z_h * 11))
        dr.rectangle(
            ((x1 + ox * 0.35) * sx, (y1 - oy) * sy, (x2 + ox) * sx, (y2 - oy * 0.20) * sy),
            fill=alpha,
        )
    sh = sh.filter(ImageFilter.GaussianBlur(radius=int(w * 0.0045)))
    sh_arr = np.asarray(sh, dtype=np.float32) / 255.0
    rgb = np.asarray(tex_img.convert("RGB"), dtype=np.float32)
    rgb *= (1.0 - 0.58 * sh_arr[:, :, None])
    return Image.fromarray(np.clip(rgb, 0, 255).astype(np.uint8), mode="RGB")


def render_view(
    sc: Scene3D,
    cam: Camera,
    tex_rgb: np.ndarray,
    metal_mask: np.ndarray,
    board_z: float,
    is_top: bool,
    title: str,
    subtitle: str,
) -> Image.Image:
    W, H = cam.w, cam.h

    # 1. Refined radial dark studio backdrop + soft elliptical PCB ambient shadow
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    nx = (xx / W - 0.5) * 2.0
    ny = (yy / H - 0.5) * 2.0
    vign = np.clip(1.0 - 0.38 * (nx * nx + ny * ny), 0.52, 1.0)
    # Sleek charcoal-navy studio lighting gradient
    bg_top = np.array([26.0, 32.0, 40.0], dtype=np.float32)
    bg_bot = np.array([13.0, 17.0, 22.0], dtype=np.float32)
    t_y = (yy / H)[:, :, None]
    fb = (bg_top * (1.0 - t_y) + bg_bot * t_y) * vign[:, :, None]
    zb = np.full((H, W), 1e9, dtype=np.float32)

    # Studio lighting directions in world space
    l_key = np.array([-0.48, -0.52,  0.71 if is_top else -0.71], dtype=np.float64)
    l_key /= np.linalg.norm(l_key)
    l_fill = np.array([0.65,  0.38,  0.65 if is_top else -0.65], dtype=np.float64)
    l_fill /= np.linalg.norm(l_fill)
    l_rim = np.array([0.05,  0.82,  0.56 if is_top else -0.56], dtype=np.float64)
    l_rim /= np.linalg.norm(l_rim)

    # 2. Vectorized ray-plane intersection for the exact perspective-mapped PCB plane (Z = board_z)
    #    PLUS soft drop shadow on tabletop plane just behind the board!
    px_cam = (xx - cam.cx) / cam.focal
    py_cam = (cam.cy - yy) / cam.focal
    # Ray dir = px*right + py*up + fwd
    dx = px_cam * cam.right[0] + py_cam * cam.up[0] + cam.fwd[0]
    dy = px_cam * cam.right[1] + py_cam * cam.up[1] + cam.fwd[1]
    dz = px_cam * cam.right[2] + py_cam * cam.up[2] + cam.fwd[2]

    # Soft studio floor drop shadow (offset 3.5mm beneath board)
    z_sh = -3.8 if is_top else (BOARD_T + 3.8)
    t_sh = (z_sh - cam.eye[2]) / np.where(np.abs(dz) > 1e-6, dz, 1e-6)
    wx_sh = cam.eye[0] + t_sh * dx - 1.8
    wy_sh = cam.eye[1] + t_sh * dy + 1.8
    # Signed distance to rounded PCB rectangle for soft ambient floor shadow
    qx = np.maximum(np.abs(wx_sh) - (BOARD_W * 0.5 - BOARD_R), 0.0)
    qy = np.maximum(np.abs(wy_sh) - (BOARD_H * 0.5 - BOARD_R), 0.0)
    sd_sh = np.hypot(qx, qy) - BOARD_R
    sh_factor = np.where((t_sh > 0) & (sd_sh < 9.0), np.clip(1.0 - 0.52 * np.exp(-np.maximum(sd_sh, 0.0) * 0.36), 0.48, 1.0), 1.0)
    fb *= sh_factor[:, :, None]

    # Ray-plane hit on PCB face Z = board_z
    t_p = (board_z - cam.eye[2]) / np.where(np.abs(dz) > 1e-6, dz, 1e-6)
    wx = cam.eye[0] + t_p * dx
    wy = cam.eye[1] + t_p * dy
    qx_b = np.maximum(np.abs(wx) - (BOARD_W * 0.5 - BOARD_R), 0.0)
    qy_b = np.maximum(np.abs(wy) - (BOARD_H * 0.5 - BOARD_R), 0.0)
    in_board = (t_p > 0.0) & (np.hypot(qx_b, qy_b) <= BOARD_R)

    # Punch actual open holes through M3 corner mounting holes!
    kx = wx + BOARD_W * 0.5
    ky = BOARD_H * 0.5 - wy
    for mx, my in MOUNTING_HOLES:
        in_board &= ((kx - mx) ** 2 + (ky - my) ** 2) > (1.58 ** 2)

    th, tw = tex_rgb.shape[:2]
    ui = np.clip((kx[in_board] / BOARD_W * (tw - 1)), 0, tw - 1)
    vi = np.clip((ky[in_board] / BOARD_H * (th - 1)), 0, th - 1)
    # Bilinear texture lookup for razor-sharp anti-aliased PCB silkscreen & traces!
    u0 = np.floor(ui).astype(np.int32)
    v0 = np.floor(vi).astype(np.int32)
    u1 = np.minimum(u0 + 1, tw - 1)
    v1 = np.minimum(v0 + 1, th - 1)
    fu = (ui - u0)[:, None]
    fv = (vi - v0)[:, None]
    c_tex = (
        tex_rgb[v0, u0] * (1.0 - fu) * (1.0 - fv)
        + tex_rgb[v0, u1] * fu * (1.0 - fv)
        + tex_rgb[v1, u0] * (1.0 - fu) * fv
        + tex_rgb[v1, u1] * fu * fv
    )
    m_val = metal_mask[v0, u0]

    # Compute physically-inspired specular sheen on PCB soldermask & ENIG gold pads
    vx_r = -dx[in_board]
    vy_r = -dy[in_board]
    vz_r = -dz[in_board]
    vlen = np.sqrt(vx_r * vx_r + vy_r * vy_r + vz_r * vz_r) + 1e-8
    vx_r, vy_r, vz_r = vx_r / vlen, vy_r / vlen, vz_r / vlen
    nz_p = 1.0 if is_top else -1.0
    hx_k, hy_k, hz_k = vx_r + l_key[0], vy_r + l_key[1], vz_r + l_key[2]
    hlen = np.sqrt(hx_k * hx_k + hy_k * hy_k + hz_k * hz_k) + 1e-8
    ndh = np.maximum(0.0, (hz_k * nz_p) / hlen)
    spec_sm = (ndh ** 28.0) * 18.0
    spec_au = (ndh ** 42.0) * 68.0 * m_val
    # Gentle studio exposure across board
    board_lit = c_tex * (0.94 + 0.14 * m_val[:, None]) + (spec_sm + spec_au)[:, None]
    fb[in_board] = np.clip(board_lit, 0, 255)
    # Camera-space Z of board surface pixels: z_cam = dot((hit - eye), fwd) = t_p * dot(d, fwd) = t_p * 1.0!
    zb[in_board] = t_p[in_board].astype(np.float32)

    # 3. Rasterize ALL 3D triangles (FR-4 side walls + 159 components + THT underside pins) with exact Z-buffer!
    n_tris = len(sc.tris)
    all_v = np.empty((n_tris, 3, 3), dtype=np.float64)
    all_m = []
    for i, (tri, mk) in enumerate(sc.tris):
        all_v[i] = tri
        all_m.append(mk)

    # Compute face normals, backface cull, and Blinn-Phong PBR face shading vectorized in NumPy!
    e1 = all_v[:, 1] - all_v[:, 0]
    e2 = all_v[:, 2] - all_v[:, 0]
    nrm = np.cross(e1, e2)
    nlen = np.linalg.norm(nrm, axis=1, keepdims=True)
    valid = (nlen[:, 0] > 1e-9)
    nrm = np.where(nlen > 1e-9, nrm / np.maximum(nlen, 1e-9), 0.0)
    ctr = all_v.mean(axis=1)
    vdir = cam.eye[None, :] - ctr
    vdir /= np.maximum(np.linalg.norm(vdir, axis=1, keepdims=True), 1e-9)
    facing = np.sum(nrm * vdir, axis=1) > -0.02

    # Project all vertices
    flat_v = all_v.reshape(-1, 3)
    pu, pv, pz = cam.project(flat_v)
    pu = pu.reshape(n_tris, 3)
    pv = pv.reshape(n_tris, 3)
    pz = pz.reshape(n_tris, 3)

    # Precompute shaded RGB per triangle
    for i in range(n_tris):
        if not (valid[i] and facing[i]):
            continue
        z0, z1, z2 = pz[i, 0], pz[i, 1], pz[i, 2]
        if z0 <= 1.0 or z1 <= 1.0 or z2 <= 1.0:
            continue
        u0, u1, u2 = pu[i, 0], pu[i, 1], pu[i, 2]
        v0, v1, v2 = pv[i, 0], pv[i, 1], pv[i, 2]
        min_x = max(0, int(math.floor(min(u0, u1, u2))))
        max_x = min(W - 1, int(math.ceil(max(u0, u1, u2))))
        min_y = max(0, int(math.floor(min(v0, v1, v2))))
        max_y = min(H - 1, int(math.ceil(max(v0, v1, v2))))
        if min_x > max_x or min_y > max_y:
            continue
        area = (u1 - u0) * (v2 - v0) - (u2 - u0) * (v1 - v0)
        if abs(area) < 0.05:
            continue

        # PBR shading for this triangle
        base, ka, kd, ks, shin, mt = MATS[all_m[i]]
        n_vec = nrm[i]
        v_vec = vdir[i]
        d_key = max(0.0, float(np.dot(n_vec, l_key)))
        d_fill = max(0.0, float(np.dot(n_vec, l_fill))) * 0.48
        d_rim = max(0.0, float(np.dot(n_vec, l_rim))) * 0.30
        # Subtle vertical AO darkening right near the PCB surface
        z_above = max(0.0, ctr[i, 2] - BOARD_T) if is_top else max(0.0, -ctr[i, 2])
        ao = 0.78 + 0.22 * min(1.0, z_above / 2.2)

        h_key = l_key + v_vec
        h_key /= (np.linalg.norm(h_key) + 1e-9)
        s_key = (max(0.0, float(np.dot(n_vec, h_key))) ** shin) * ks

        h_fill = l_fill + v_vec
        h_fill /= (np.linalg.norm(h_fill) + 1e-9)
        s_fill = (max(0.0, float(np.dot(n_vec, h_fill))) ** (shin * 0.6)) * ks * 0.35

        diff_tot = (ka + kd * (d_key + d_fill + d_rim)) * ao
        col = np.array(base, dtype=np.float32) * diff_tot
        spec_col = (1.0 - mt) * np.array([1.0, 0.99, 0.96], dtype=np.float32) + mt * np.array(base, dtype=np.float32)
        col = np.clip((col + spec_col * (s_key + s_fill)) * 255.0, 0.0, 255.0)

        # Rasterize triangle into Z-buffer (fast vectorized bbox!)
        gx = np.arange(min_x, max_x + 1, dtype=np.float64)[None, :] + 0.5
        gy = np.arange(min_y, max_y + 1, dtype=np.float64)[:, None] + 0.5
        w0 = (u1 - u0) * (gy - v0) - (v1 - v0) * (gx - u0)
        w1 = (u2 - u1) * (gy - v1) - (v2 - v1) * (gx - u1)
        w2 = (u0 - u2) * (gy - v2) - (v0 - v2) * (gx - u2)
        if area > 0:
            inside = (w0 >= -1e-6) & (w1 >= -1e-6) & (w2 >= -1e-6)
        else:
            inside = (w0 <= 1e-6) & (w1 <= 1e-6) & (w2 <= 1e-6)
        if not np.any(inside):
            continue
        inv_a = 1.0 / area
        b2 = w0 * inv_a
        b0 = w1 * inv_a
        b1 = w2 * inv_a
        # Perspective-correct depth interpolation: 1/z is linear in screen space!
        z_interp = 1.0 / (b0 / z0 + b1 / z1 + b2 / z2)
        sub_z = zb[min_y:max_y + 1, min_x:max_x + 1]
        closer = inside & (z_interp < sub_z)
        if np.any(closer):
            sub_z[closer] = z_interp[closer]
            sub_fb = fb[min_y:max_y + 1, min_x:max_x + 1]
            sub_fb[closer] = col

    img = Image.fromarray(np.clip(fb, 0, 255).astype(np.uint8), mode="RGB")

    # 4. Project crisp laser-etched white IC package markings on top view!
    if is_top:
        draw = ImageDraw.Draw(img)
        for quad, l1, l2 in sc.labels:
            qu, qv, qz = cam.project(quad)
            cx_q = float(qu.mean())
            cy_q = float(qv.mean())
            span_px = math.hypot(qu[1] - qu[0], qv[1] - qv[0])
            fsize = max(12, min(42, int(span_px / max(5.5, len(l1) * 0.72))))
            try:
                fnt = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf", fsize)
            except Exception:
                fnt = ImageFont.load_default()
            # Slightly translucent laser-etched silver-grey ink
            col_ink = (212, 218, 222)
            if l2:
                draw.text((cx_q, cy_q - fsize * 0.55), l1, fill=col_ink, font=fnt, anchor="mm")
                draw.text((cx_q, cy_q + fsize * 0.55), l2, fill=(178, 188, 195), font=fnt, anchor="mm")
            else:
                draw.text((cx_q, cy_q), l1, fill=col_ink, font=fnt, anchor="mm")

    # Downsample supersampled render with LANCZOS -> buttery-smooth anti-aliasing!
    out_w, out_h = 1600, 1066
    img = img.resize((out_w, out_h), Image.LANCZOS)

    # Crisp presentation title & caption bar
    draw_f = ImageDraw.Draw(img)
    try:
        ft = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", 28)
        fs = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 17)
    except Exception:
        ft = ImageFont.load_default()
        fs = ImageFont.load_default()
    draw_f.text((42, 28), title, fill=(238, 244, 248), font=ft)
    draw_f.text((42, 66), subtitle, fill=(146, 176, 164), font=fs)
    draw_f.text(
        (42, out_h - 38),
        "85.0 x 65.0 x 1.60 mm  |  STM32H743VIT6 + FM25V10 FRAM + W25Q64 + ATECC608B + LAN8720A/HR911105A + ADuM3160/B0505S",
        fill=(132, 146, 156),
        font=fs,
    )
    return img


def main():
    work_dir = Path(sys.argv[1])
    pcb_path = Path(sys.argv[2])
    out_dir = Path(sys.argv[3])
    out_dir.mkdir(parents=True, exist_ok=True)

    sc = Scene3D()
    sc.add_board_side_walls()
    fps = parse_footprints_from_pcb(pcb_path.read_text(encoding="utf-8"))
    for ref, fp_name, fx, fy, frot in fps:
        populate_component(sc, ref, fp_name, fx, fy, frot)
    print(f"3D Scene built: {len(fps)} footprints, {len(sc.tris)} triangles, {len(sc.shadows)} shadow casters", flush=True)

    top_raw = Image.open(work_dir / "vls_tex_top.png").convert("RGB")
    top_sh = bake_soft_shadows_into_top_tex(top_raw, sc.shadows)
    top_tex = np.asarray(top_sh, dtype=np.float32)
    bot_tex = np.asarray(Image.open(work_dir / "vls_tex_bot.png").convert("RGB"), dtype=np.float32)
    top_metal = np.asarray(Image.open(work_dir / "vls_metal_top.png").convert("L"), dtype=np.float32) / 255.0
    bot_metal = np.asarray(Image.open(work_dir / "vls_metal_bot.png").convert("L"), dtype=np.float32) / 255.0

    # Render at 1.5x supersampling (2400x1600 -> LANCZOS downsample to 1600x1066) with full 4-corner framing!
    # 1. Hero 3D Top Populated Front-Isometric View (shows all 4 corners, RJ45 mouth, USB-C mouth & green 6-36V DC header!)
    cam_top = Camera(
        eye=(42.0, -96.0, 106.0),
        target=(1.5, -1.0, 2.0),
        up=(0.0, 0.0, 1.0),
        fov_deg=44.0,
        w=2400,
        h=1600,
    )
    img_top = render_view(
        sc, cam_top, top_tex, top_metal, BOARD_T, True,
        "BTC VLS HARDWARE BOX REV 1.0  —  3D ASSEMBLED TOP VIEW (PRO DUAL-ISOLATED SKU)",
        "4-Layer Matte Emerald ENIG  |  4-Stage 6-36V DC Input  |  1500Vrms ETH MagJack + 2500Vrms ADuM3160/B0505S USB Isolation Moat",
    )
    img_top.save(out_dir / "pcb_3d_top.png", optimize=True)

    # 2. Hero 3D Bottom Underside Isometric View (full 4-corner framing showing B.Cu routing, moat legends & soldered THT pins!)
    cam_bot = Camera(
        eye=(-34.0, -96.0, -106.0),
        target=(0.0, -0.5, -0.4),
        up=(0.0, 1.0, 0.0),
        fov_deg=44.0,
        w=2400,
        h=1600,
    )
    img_bot = render_view(
        sc, cam_bot, bot_tex, bot_metal, 0.0, False,
        "BTC VLS HARDWARE BOX REV 1.0  —  3D ASSEMBLED BOTTOM VIEW (B.Cu / THT SOLDER SIDE)",
        "Solid GND & Isolated GND_USB_ISO Shield Pours  |  45-deg High-Speed Routing  |  Zero Digital Traces Under Crystals",
    )
    img_bot.save(out_dir / "pcb_3d_bottom.png", optimize=True)
    print(f"Saved photorealistic 3D renders: {out_dir / 'pcb_3d_top.png'} & {out_dir / 'pcb_3d_bottom.png'}", flush=True)


if __name__ == "__main__":
    main()
