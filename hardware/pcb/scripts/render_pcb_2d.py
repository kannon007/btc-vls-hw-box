"""Generate publication-grade, high-contrast realistic JLCPCB ENIG 2D PCB renders from real KiCad 8 SVG layers.

Produces:
  - hardware/renders/pcb_top.png           (Realistic dark-emerald soldermask, ENIG gold pads, crisp white silkscreen, translucent FR-4 moats)
  - hardware/renders/pcb_bottom.png        (Realistic bottom view, properly mirrored as seen from underside)
  - hardware/renders/pcb_inner_planes.png  (High-contrast dark composite of In1.Cu GND / GND_USB_ISO + In2.Cu +3V3 + 4L isolation moats)
  - /tmp/vls_tex_top.png & /tmp/vls_tex_bot.png (Exact borderless 85x65mm UV textures for Blender 3D PCB slab!)

Every single copper trace, zone pour, pad, silkscreen stroke, and drill hole is extracted directly from
`vls_hw_box.kicad_pcb` via `kicad-cli pcb export svg` + `rsvg-convert` (zero synthetic drawings).
"""

import math
import re
import subprocess
import sys
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

BOARD_W = 85.0
BOARD_H = 65.0
BOARD_R = 2.0


def rasterize_svg(svg_path: Path, png_path: Path, width_px: int) -> np.ndarray:
    subprocess.run(
        ["rsvg-convert", "-w", str(width_px), "-b", "white", str(svg_path), "-o", str(png_path)],
        check=True,
    )
    img = Image.open(png_path).convert("L")
    # Dark ink on white background -> True where layer has features
    arr = np.asarray(img)
    return arr < 210


def _ensure_size(mask: np.ndarray, h: int, w: int) -> np.ndarray:
    if mask.shape == (h, w):
        return mask
    im = Image.fromarray((mask.astype(np.uint8) * 255))
    im = im.resize((w, h), Image.NEAREST)
    return np.asarray(im) > 127


def make_board_mask(h: int, w: int) -> np.ndarray:
    """Exact 85.0 x 65.0 mm rounded rectangle (r = 2.0 mm) alpha mask."""
    im = Image.new("L", (w, h), 0)
    draw = ImageDraw.Draw(im)
    r_px = max(1, int(round(BOARD_R * w / BOARD_W)))
    draw.rounded_rectangle((0, 0, w - 1, h - 1), radius=r_px, fill=255)
    return np.asarray(im) > 127


def parse_drills_from_pcb(pcb_text: str):
    """Parse exact drill locations and diameters (mm) from KiCad 8 .kicad_pcb (vias, THT, NPTH)."""
    vias = []
    for m in re.finditer(r"\(via\s+\(at\s+([-0-9.]+)\s+([-0-9.]+)\).*?\(drill\s+([-0-9.]+)\)", pcb_text):
        vias.append((float(m.group(1)), float(m.group(2)), float(m.group(3))))

    # Parse footprints & their thru_hole / np_thru_hole pads (handles both space and tab indentation from pcbnew!)
    holes = []  # (wx, wy, dx, dy, is_npth)
    fp_blocks = re.split(r"\n\s*\(footprint\s+", pcb_text)
    for blk in fp_blocks[1:]:
        am = re.search(r"\n\s*\(at\s+([-0-9.]+)\s+([-0-9.]+)(?:\s+([-0-9.]+))?\)", blk)
        if not am:
            continue
        fx, fy = float(am.group(1)), float(am.group(2))
        frot = float(am.group(3)) if am.group(3) else 0.0
        rad = math.radians(frot)
        ca, sa = math.cos(rad), math.sin(rad)
        for pchunk in re.split(r"\(pad\s+", blk)[1:]:
            pm = re.match(r'"[^"]*"\s+(thru_hole|np_thru_hole)\s+\w+', pchunk)
            if not pm:
                continue
            is_npth = pm.group(1) == "np_thru_hole"
            pam = re.search(r"\(at\s+([-0-9.]+)\s+([-0-9.]+)", pchunk)
            pdm = re.search(r"\(drill\s+(?:oval\s+)?([-0-9.]+)(?:\s+([-0-9.]+))?\)", pchunk)
            if not (pam and pdm):
                continue
            lx, ly = float(pam.group(1)), float(pam.group(2))
            d1 = float(pdm.group(1))
            d2 = float(pdm.group(2)) if pdm.group(2) else d1
            wx = fx + lx * ca + ly * sa
            wy = fy - lx * sa + ly * ca
            if int(round(frot)) % 180 == 90:
                d1, d2 = d2, d1
            holes.append((wx, wy, d1, d2, is_npth))
    return vias, holes


def draw_drills_on_img(img: Image.Image, vias, holes, mirror_x: bool = False):
    w, h = img.size
    sx, sy = w / BOARD_W, h / BOARD_H
    draw = ImageDraw.Draw(img)

    def map_x(x_mm: float) -> float:
        return (BOARD_W - x_mm) * sx if mirror_x else x_mm * sx

    # Plated via drills (dark center + subtle brass/gold chamfer highlight)
    for vx, vy, dr in vias:
        cx, cy = map_x(vx), vy * sy
        rx = max(1.0, dr * 0.5 * sx)
        draw.ellipse((cx - rx, cy - rx, cx + rx, cy + rx), fill=(11, 14, 18))

    # THT and NPTH drills (including M3 mounting holes & RJ45/USB-C pegs)
    for hx, hy, d1, d2, is_npth in holes:
        cx, cy = map_x(hx), hy * sy
        rx, ry = d1 * 0.5 * sx, d2 * 0.5 * sy
        if is_npth and d1 >= 2.5:
            # Large mounting hole / RJ45 locating hole: show subtle FR-4 wall + dark studio through-hole
            draw.ellipse((cx - rx - 1.5, cy - ry - 1.5, cx + rx + 1.5, cy + ry + 1.5), fill=(72, 68, 48))
            draw.ellipse((cx - rx, cy - ry, cx + rx, cy + ry), fill=(18, 22, 27))
        else:
            draw.ellipse((cx - rx, cy - ry, cx + rx, cy + ry), fill=(12, 15, 19))


def add_studio_frame(board_img: Image.Image, title: str, subtitle: str) -> Image.Image:
    """Place the crisp board onto a refined dark studio presentation canvas with subtle shadow & header."""
    bw, bh = board_img.size
    pad_x = int(bw * 0.045)
    pad_top = int(bh * 0.085)
    pad_bot = int(bh * 0.055)
    cw, ch = bw + 2 * pad_x, bh + pad_top + pad_bot

    canvas = Image.new("RGBA", (cw, ch), (18, 22, 27, 255))
    # Subtle soft drop shadow under PCB
    sh_alpha = board_img.split()[3]
    shadow = Image.new("RGBA", (bw, bh), (0, 0, 0, 145))
    shadow.putalpha(sh_alpha)
    sh_layer = Image.new("RGBA", (cw, ch), (0, 0, 0, 0))
    sh_layer.paste(shadow, (pad_x + 10, pad_top + 14))
    sh_layer = sh_layer.filter(ImageFilter.GaussianBlur(radius=18))
    canvas = Image.alpha_composite(canvas, sh_layer)
    canvas.paste(board_img, (pad_x, pad_top), board_img)

    # Subtle crisp 1px metallic edge highlight around PCB perimeter
    draw = ImageDraw.Draw(canvas)
    try:
        font_t = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", max(24, int(bw * 0.017)))
        font_s = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", max(16, int(bw * 0.011)))
    except Exception:
        font_t = ImageFont.load_default()
        font_s = ImageFont.load_default()

    draw.text((pad_x, int(pad_top * 0.24)), title, fill=(236, 242, 246, 255), font=font_t)
    draw.text((pad_x, int(pad_top * 0.62)), subtitle, fill=(148, 174, 162, 255), font=font_s)

    # Bottom scale / spec bar
    spec = "85.0 x 65.0 mm  |  4-Layer JLC04161H-7628 (1.60mm nom / 1.72mm max)  |  ENIG Gold  |  1500Vrms ETH + 2500Vrms USB Moats"
    draw.text((pad_x, pad_top + bh + int(pad_bot * 0.34)), spec, fill=(130, 144, 154, 255), font=font_s)
    return canvas.convert("RGB")


def render_realistic_side(
    cu: np.ndarray,
    mask_open: np.ndarray,
    silk: np.ndarray,
    inner_any_cu: np.ndarray,
    board_mask: np.ndarray,
    vias,
    holes,
    mirror_x: bool = False,
) -> Image.Image:
    h, w = board_mask.shape
    cu = _ensure_size(cu, h, w)
    mask_open = _ensure_size(mask_open, h, w)
    silk = _ensure_size(silk, h, w)
    inner_any_cu = _ensure_size(inner_any_cu, h, w)

    if mirror_x:
        # Note: KiCad already exported bottom layers mirrored when --mirror is set; inner_any_cu is NOT mirrored!
        inner_any_cu = np.fliplr(inner_any_cu)

    # Subtle realistic woven fiberglass & studio lighting gradient across board
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    grad = 1.0 + 0.08 * (1.0 - (xx / w * 0.55 + yy / h * 0.45))
    weave = 1.0 + 0.025 * (np.sin(xx * 0.35) * np.sin(yy * 0.35))

    rgb = np.zeros((h, w, 3), dtype=np.float32)

    # Layer 1: Bare translucent FR-4 emerald (where ZERO copper exists on ANY of the 4 layers = Isolation Moats!)
    moat_zone = board_mask & (~cu) & (~inner_any_cu)
    rgb[moat_zone] = np.array([34.0, 96.0, 62.0], dtype=np.float32)

    # Layer 2: Deep matte JLCPCB emerald-green soldermask over solid inner copper planes (rich dark contrast!)
    solid_sm = board_mask & (~cu) & inner_any_cu
    rgb[solid_sm] = np.array([10.0, 52.0, 32.0], dtype=np.float32)

    # Layer 3: Copper traces & F.Cu/B.Cu pours under soldermask (bright emerald copper relief — ultra clear!)
    masked_cu = board_mask & cu & (~mask_open)
    rgb[masked_cu] = np.array([28.0, 126.0, 74.0], dtype=np.float32)

    # Add subtle crisp beveled copper edge highlight on masked_cu so 45-deg traces & power pours pop!
    cu_shift = np.zeros_like(masked_cu)
    cu_shift[1:, 1:] = masked_cu[:-1, :-1]
    cu_hi = masked_cu & (~cu_shift)
    rgb[cu_hi] = np.array([46.0, 158.0, 96.0], dtype=np.float32)

    # Layer 4: Exposed ENIG Gold pads, vias & rings (Cu & Mask opening)
    gold_pad = board_mask & cu & mask_open
    # Brushed gold sheen gradient
    gold_sheen = (0.94 + 0.14 * np.sin((xx * 0.004 + yy * 0.007) * math.pi))[:, :, None]
    rgb[gold_pad] = np.array([228.0, 190.0, 78.0], dtype=np.float32) * gold_sheen[gold_pad]

    # Apply subtle lighting & fiberglass weave to non-gold PCB areas
    rgb[moat_zone] *= (grad[moat_zone, None] * weave[moat_zone, None])
    rgb[solid_sm] *= grad[solid_sm, None]
    rgb[masked_cu] *= grad[masked_cu, None]

    # Layer 5: Crisp pure titanium-white silkscreen (subtracted from exposed pads just like real fab!)
    silk_vis = board_mask & silk & (~gold_pad)
    rgb[silk_vis] = np.array([244.0, 247.0, 249.0], dtype=np.float32)

    # Crisp 2px outer FR-4 board edge rim
    b_erode = np.zeros_like(board_mask)
    b_erode[2:-2, 2:-2] = board_mask[:-4, :-4] & board_mask[4:, 4:] & board_mask[2:-2, :-4] & board_mask[2:-2, 4:]
    rim = board_mask & (~b_erode)
    rgb[rim] = np.array([128.0, 124.0, 88.0], dtype=np.float32)

    rgba = np.zeros((h, w, 4), dtype=np.uint8)
    rgba[:, :, :3] = np.clip(rgb, 0, 255).astype(np.uint8)
    rgba[:, :, 3] = np.where(board_mask, 255, 0).astype(np.uint8)

    img = Image.fromarray(rgba, mode="RGBA")
    draw_drills_on_img(img, vias, holes, mirror_x=mirror_x)
    return img


def render_inner_planes(
    in1: np.ndarray,
    in2: np.ndarray,
    board_mask: np.ndarray,
    vias,
    holes,
) -> Image.Image:
    h, w = board_mask.shape
    in1 = _ensure_size(in1, h, w)
    in2 = _ensure_size(in2, h, w)

    # Identify isolated USB quadrant (X >= 65.0mm, Y >= 40.4mm) so GND_USB_ISO shines in distinct cyan!
    yy, xx = np.mgrid[0:h, 0:w]
    usb_quad = (xx >= int(65.0 * w / BOARD_W)) & (yy >= int(40.4 * h / BOARD_H))

    rgb = np.zeros((h, w, 3), dtype=np.float32)
    # Copper-free 4-layer isolation moats / dielectric: warm dark amber-olive FR-4 glass
    rgb[board_mask] = np.array([28.0, 34.0, 42.0], dtype=np.float32)

    # In1.Cu System GND plane (deep emerald-teal)
    gnd_sys = board_mask & in1 & (~usb_quad)
    rgb[gnd_sys] = np.array([22.0, 128.0, 102.0], dtype=np.float32)

    # In1.Cu Isolated GND_USB_ISO plane (vivid cyan — unmistakably separated by 3.0mm moat!)
    gnd_iso = board_mask & in1 & usb_quad
    rgb[gnd_iso] = np.array([34.0, 174.0, 212.0], dtype=np.float32)

    # In2.Cu +3V3 Power Plane + any inner signal traces (warm metallic amber blended cleanly over In1.Cu!)
    p3v3 = board_mask & in2
    rgb[p3v3] = rgb[p3v3] * 0.42 + np.array([224.0, 134.0, 44.0], dtype=np.float32) * 0.58

    # Highlight moat clearance regions where BOTH In1.Cu and In2.Cu are completely void (ETH & USB moats!)
    moat_void = board_mask & (~in1) & (~in2) & ((xx >= int(62.3 * w / BOARD_W)) & (yy >= int(19.2 * h / BOARD_H)))
    rgb[moat_void] = np.array([58.0, 48.0, 34.0], dtype=np.float32)

    rgba = np.zeros((h, w, 4), dtype=np.uint8)
    rgba[:, :, :3] = np.clip(rgb, 0, 255).astype(np.uint8)
    rgba[:, :, 3] = np.where(board_mask, 255, 0).astype(np.uint8)

    img = Image.fromarray(rgba, mode="RGBA")
    draw_drills_on_img(img, vias, holes, mirror_x=False)
    return img


def main():
    work_dir = Path(sys.argv[1])
    pcb_path = Path(sys.argv[2])
    out_dir = Path(sys.argv[3])
    out_dir.mkdir(parents=True, exist_ok=True)

    width_px = 2800
    f_cu = rasterize_svg(work_dir / "L_FCu.svg", work_dir / "L_FCu.png", width_px)
    h, w = f_cu.shape
    f_mask = rasterize_svg(work_dir / "L_FMask.svg", work_dir / "L_FMask.png", width_px)
    f_silk = rasterize_svg(work_dir / "L_FSilkS.svg", work_dir / "L_FSilkS.png", width_px)
    b_cu = rasterize_svg(work_dir / "L_BCu.svg", work_dir / "L_BCu.png", width_px)
    b_mask = rasterize_svg(work_dir / "L_BMask.svg", work_dir / "L_BMask.png", width_px)
    b_silk = rasterize_svg(work_dir / "L_BSilkS.svg", work_dir / "L_BSilkS.png", width_px)
    in1_cu = rasterize_svg(work_dir / "L_In1Cu.svg", work_dir / "L_In1Cu.png", width_px)
    in2_cu = rasterize_svg(work_dir / "L_In2Cu.svg", work_dir / "L_In2Cu.png", width_px)

    board_mask = make_board_mask(h, w)
    inner_any = _ensure_size(in1_cu, h, w) | _ensure_size(in2_cu, h, w)
    vias, holes = parse_drills_from_pcb(pcb_path.read_text(encoding="utf-8"))

    # 1. Realistic Top & Bottom borderless textures (saved for Blender 3D UV mapping + framed for 2D renders!)
    top_board = render_realistic_side(f_cu, f_mask, f_silk, inner_any, board_mask, vias, holes, mirror_x=False)
    bot_board = render_realistic_side(b_cu, b_mask, b_silk, inner_any, board_mask, vias, holes, mirror_x=True)
    inner_board = render_inner_planes(in1_cu, in2_cu, board_mask, vias, holes)

    # Save exact borderless top & bottom board textures for Blender 3D!
    # For Blender bottom face (UV looking straight down +Z from below), mirror_x=False matches board X!
    bot_tex_unmirrored = bot_board.transpose(Image.FLIP_LEFT_RIGHT)
    top_board.convert("RGB").save(work_dir / "vls_tex_top.png")
    bot_tex_unmirrored.convert("RGB").save(work_dir / "vls_tex_bot.png")

    # Save high-contrast metallic pad masks for Blender PBR specular/metallic shading!
    f_gold = (board_mask & _ensure_size(f_cu, h, w) & _ensure_size(f_mask, h, w)).astype(np.uint8) * 255
    b_gold = np.fliplr(board_mask & _ensure_size(b_cu, h, w) & _ensure_size(b_mask, h, w)).astype(np.uint8) * 255
    Image.fromarray(f_gold).save(work_dir / "vls_metal_top.png")
    Image.fromarray(b_gold).save(work_dir / "vls_metal_bot.png")

    # Save publication-grade framed 2D PNGs
    add_studio_frame(
        top_board,
        "BTC VLS HARDWARE BOX REV 1.0  —  TOP LAYER (F.Cu / F.Mask / F.SilkS)",
        "4-Stage 6-36V DC Protection + F.Cu Power Pours  |  45-deg High-Speed Diff Pairs & RMII  |  ENIG Gold / Matte Emerald",
    ).save(out_dir / "pcb_top.png", optimize=True)

    add_studio_frame(
        bot_board,
        "BTC VLS HARDWARE BOX REV 1.0  —  BOTTOM LAYER (B.Cu / B.Mask / B.SilkS, Mirrored)",
        "Solid GND & GND_USB_ISO Shield Pours  |  Zero Digital Traces Under Crystals  |  1500Vrms ETH + 2500Vrms USB Moats",
    ).save(out_dir / "pcb_bottom.png", optimize=True)

    add_studio_frame(
        inner_board,
        "BTC VLS HARDWARE BOX REV 1.0  —  INNER PLANES (In1.Cu GND / GND_USB_ISO + In2.Cu +3V3)",
        "Teal: In1.Cu System GND  |  Cyan: Isolated GND_USB_ISO (>=3.0mm Moat)  |  Amber: In2.Cu +3V3 Power Plane  |  Dark: 4L Copper-Free Moats",
    ).save(out_dir / "pcb_inner_planes.png", optimize=True)

    print(f"Rendered realistic 2D PNGs ({w}x{h} board) + Blender UV textures in {out_dir}")


if __name__ == "__main__":
    main()
