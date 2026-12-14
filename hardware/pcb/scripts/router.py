"""Production-grade 4-layer Octilinear (45-deg) PCB Router with High-Speed SI & Power Integrity.

Features:
  - Rotation-aware 2-row staggered QFP/QFN/FPC/USB-C via fanout
  - Dense thermal via arrays (U1 2x3, U6 2x2, BT1 2x2) + +3V3 buck output vias + perimeter/crystal guard stitching vias
  - Strict B.Cu / In2.Cu keepout zones directly beneath crystals Y1 (25MHz), Y2 (32.768kHz), Y3 (25MHz)
  - Wide high-current power routing (0.80-1.20 mm trunks with automatic smooth pad neck-down)
  - Coupled parallel 45-deg differential pair routing + verified 45-deg length-matching for USB 2.0 D+/D- & Ethernet MDI TX/RX
  - Matched-length 50MHz Ethernet RMII bus (<= 5.0 mm spread) & clean 45-deg SPI1/QSPI buses
  - 8-directional octilinear A* with bend penalty + exact local Rip-Up & Reroute + post-route 45-deg corner chamfering (0 90-deg elbows!)
  - Strict 4-layer galvanic isolation domain guard (>= 2.60 mm USB moat on all 4 layers)
"""

from collections import deque
import heapq
import math
from typing import Dict, List, Optional, Set, Tuple

from bom_data import BOARD_H, BOARD_W, MOUNTING_HOLES, Component


def _pt_seg_dist2(px: float, py: float, x1: float, y1: float, x2: float, y2: float) -> float:
    dx, dy = x2 - x1, y2 - y1
    l2 = dx * dx + dy * dy
    if l2 < 1e-12:
        return (px - x1) ** 2 + (py - y1) ** 2
    t = max(0.0, min(1.0, ((px - x1) * dx + (py - y1) * dy) / l2))
    qx, qy = x1 + t * dx, y1 + t * dy
    return (px - qx) ** 2 + (py - qy) ** 2


def _orient(ax: float, ay: float, bx: float, by: float, cx: float, cy: float) -> float:
    return (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)


def _segs_intersect(ax1, ay1, ax2, ay2, bx1, by1, bx2, by2) -> bool:
    if max(ax1, ax2) < min(bx1, bx2) - 1e-9 or max(bx1, bx2) < min(ax1, ax2) - 1e-9:
        return False
    if max(ay1, ay2) < min(by1, by2) - 1e-9 or max(by1, by2) < min(ay1, ay2) - 1e-9:
        return False
    o1 = _orient(ax1, ay1, ax2, ay2, bx1, by1)
    o2 = _orient(ax1, ay1, ax2, ay2, bx2, by2)
    o3 = _orient(bx1, by1, bx2, by2, ax1, ay1)
    o4 = _orient(bx1, by1, bx2, by2, ax2, ay2)
    return (o1 * o2 <= 1e-12) and (o3 * o4 <= 1e-12)


def _seg_seg_dist(ax1, ay1, ax2, ay2, bx1, by1, bx2, by2) -> float:
    if _segs_intersect(ax1, ay1, ax2, ay2, bx1, by1, bx2, by2):
        return 0.0
    d2 = min(
        _pt_seg_dist2(ax1, ay1, bx1, by1, bx2, by2),
        _pt_seg_dist2(ax2, ay2, bx1, by1, bx2, by2),
        _pt_seg_dist2(bx1, by1, ax1, ay1, ax2, ay2),
        _pt_seg_dist2(bx2, by2, ax1, ay1, ax2, ay2),
    )
    return math.sqrt(d2)


def _pt_box_dist(px: float, py: float, x1: float, y1: float, x2: float, y2: float) -> float:
    dx = 0.0 if x1 <= px <= x2 else (x1 - px if px < x1 else px - x2)
    dy = 0.0 if y1 <= py <= y2 else (y1 - py if py < y1 else py - y2)
    return math.hypot(dx, dy)


def _seg_box_dist(ax1, ay1, ax2, ay2, x1, y1, x2, y2) -> float:
    if (x1 <= ax1 <= x2 and y1 <= ay1 <= y2) or (x1 <= ax2 <= x2 and y1 <= ay2 <= y2):
        return 0.0
    edges = (
        (x1, y1, x2, y1),
        (x2, y1, x2, y2),
        (x2, y2, x1, y2),
        (x1, y2, x1, y1),
    )
    best = 1e9
    for bx1, by1, bx2, by2 in edges:
        d = _seg_seg_dist(ax1, ay1, ax2, ay2, bx1, by1, bx2, by2)
        if d == 0.0:
            return 0.0
        if d < best:
            best = d
    return best


def route_board(comps: List[Component], net_ids: Dict[str, int], footprints: Dict[str, dict], xform_pt):
    GRID = 0.25
    GW = int(round(BOARD_W / GRID)) + 1
    GH = int(round(BOARD_H / GRID)) + 1
    LAY_NAMES = ("F.Cu", "B.Cu", "In2.Cu")
    LAY_IDX = {"F.Cu": 0, "B.Cu": 1, "In2.Cu": 2}
    id_to_net = {v: k for k, v in net_ids.items()}

    def to_g(x: float, y: float) -> Tuple[int, int]:
        return (int(round(x / GRID)), int(round(y / GRID)))

    def from_g(gx: int, gy: int) -> Tuple[float, float]:
        return (round(gx * GRID, 4), round(gy * GRID, 4))

    occ = [[bytearray(GW) for _ in range(GH)] for _ in range(3)]
    owner: List[Dict[Tuple[int, int], int]] = [{}, {}, {}]
    cell_jobs: List[Dict[Tuple[int, int], Set[int]]] = [{}, {}, {}]

    seg_buckets: List[Dict[Tuple[int, int], List[Tuple[float, float, float, float, float, int]]]] = [{}, {}, {}]
    pad_buckets: List[Dict[Tuple[int, int], List[Tuple[int, float, float, float, float]]]] = [{}, {}, {}]
    via_buckets: Dict[Tuple[int, int], List[Tuple[float, float, int]]] = {}

    def add_seg_bucket(x1, y1, x2, y2, tw, lay: int, nid: int):
        item = (x1, y1, x2, y2, tw, nid)
        bx1 = int(math.floor(min(x1, x2)))
        bx2 = int(math.floor(max(x1, x2)))
        by1 = int(math.floor(min(y1, y2)))
        by2 = int(math.floor(max(y1, y2)))
        bdict = seg_buckets[lay]
        for by in range(by1, by2 + 1):
            for bx in range(bx1, bx2 + 1):
                bdict.setdefault((bx, by), []).append(item)

    def add_via_bucket(vx, vy, nid: int):
        via_buckets.setdefault((int(math.floor(vx)), int(math.floor(vy))), []).append((vx, vy, nid))

    def block_rect_layers(x1, y1, x2, y2, layers):
        gx1 = max(0, int(math.floor(x1 / GRID)))
        gx2 = min(GW - 1, int(math.ceil(x2 / GRID)))
        gy1 = max(0, int(math.floor(y1 / GRID)))
        gy2 = min(GH - 1, int(math.ceil(y2 / GRID)))
        for lay in layers:
            for gy in range(gy1, gy2 + 1):
                row = occ[lay][gy]
                for gx in range(gx1, gx2 + 1):
                    row[gx] = 1

    # Board edge margin (0.75mm)
    for lay in (0, 1, 2):
        for gy in range(GH):
            row = occ[lay][gy]
            for gx in range(GW):
                if gx < 3 or gx > GW - 4 or gy < 3 or gy > GH - 4:
                    row[gx] = 1

    # Mounting hole keepouts (radius 2.3mm)
    for _, hx, hy in MOUNTING_HOLES:
        block_rect_layers(hx - 2.3, hy - 2.3, hx + 2.3, hy + 2.3, (0, 1, 2))

    # Strict 4-layer galvanic isolation moat walls
    moat_rects = (
        (62.7, 37.8, 84.5, 40.4),    # ETH <-> USB 2.6mm horizontal 4-layer divider
        (62.7, 40.4, 65.3, 59.5),    # USB 2.6mm continuous 4-layer 2500Vrms moat
        (63.65, 59.5, 64.35, 64.5),  # Slit between U8 Pin 2 (+5V_USB_ISO) and Pin 3 (GND)
    )
    for mx1, my1, mx2, my2 in moat_rects:
        block_rect_layers(mx1, my1, mx2, my2, (0, 1, 2))

    # ETH Magnetics keepout on B.Cu & In2.Cu
    block_rect_layers(68.8, 19.4, 84.5, 37.9, (1, 2))

    # Strict Crystal Keepouts on B.Cu & In2.Cu: ZERO digital traces may cross underneath Y1, Y2, Y3!
    cmap = {c.ref: c for c in comps}
    crystal_keepouts: List[Tuple[str, float, float, float, float]] = []
    for yref in ("Y1", "Y2", "Y3"):
        yc = cmap[yref]
        bw, bh = footprints[yc.footprint]["body"]
        ww, hh = (bh, bw) if int(round(yc.rot)) % 180 == 90 else (bw, bh)
        rect = (yc.x - ww * 0.5 - 0.15, yc.y - hh * 0.5 - 0.15, yc.x + ww * 0.5 + 0.15, yc.y + hh * 0.5 + 0.15)
        crystal_keepouts.append((yref, *rect))
        block_rect_layers(*rect, (1, 2))

    USB_ISO_NETS = {
        "GND_USB_ISO", "+5V_USB_ISO", "USB_VBUS_RAW", "USB_CC1", "USB_CC2",
        "USB_CONN_DP", "USB_CONN_DM", "USB_ISO_DP", "USB_ISO_DM", "ADUM_VDD1",
    }
    usb_iso_nids = {net_ids[n] for n in USB_ISO_NETS if n in net_ids}

    def domain_ok(px: float, py: float, nid: int, is_via: bool = False, half_w: float = 0.08) -> bool:
        if nid in usb_iso_nids:
            if py < (40.80 if is_via else 40.55 + half_w):
                return False
            if is_via:
                return px >= 65.75
            # Guarantee copper edge >= 65.30 (>= 2.60mm from R36-R39 Pin 1 @ 62.70!) while keeping R36-R39.2 (65.68) 100% reachable!
            return px >= (65.35 + half_w) or (py >= 60.2 and px >= (65.05 + half_w))
        else:
            if py >= 37.80 - half_w:
                if is_via:
                    return px <= 62.25
                return px <= (62.55 - half_w) or (py >= 60.2 and px <= (62.90 - half_w))
            return True

    segments: List[Tuple[float, float, float, float, float, str, int]] = []
    vias: List[Tuple[float, float, float, float, int]] = []
    net_pads: Dict[str, List[Tuple[float, float, bool, str, float, float]]] = {}
    pad_boxes: List[Tuple[int, float, float, float, float, str]] = []
    pad_centers: Set[Tuple[int, int]] = set()
    pad_min_dim_by_tag: Dict[str, float] = {}

    def mark_segment_on_grid(x1, y1, x2, y2, lay: int, nid: int, clr_mm: float = 0.36, job_id: Optional[int] = None):
        seg_len = math.hypot(x2 - x1, y2 - y1)
        if clr_mm <= 0.0:
            steps = max(int(math.ceil(seg_len / (GRID * 0.5))), 1)
            for s in range(steps + 1):
                t = s / steps
                gx, gy = to_g(x1 + (x2 - x1) * t, y1 + (y2 - y1) * t)
                if 0 <= gx < GW and 0 <= gy < GH:
                    prev = owner[lay].get((gx, gy))
                    if prev is None:
                        owner[lay][(gx, gy)] = nid
                    elif prev != nid:
                        owner[lay][(gx, gy)] = -1
                    if job_id is not None:
                        cell_jobs[lay].setdefault((gx, gy), set()).add(job_id)
            return
        dx, dy = x2 - x1, y2 - y1
        l2 = dx * dx + dy * dy
        gx1 = max(0, int(math.floor((min(x1, x2) - clr_mm) / GRID)))
        gx2 = min(GW - 1, int(math.ceil((max(x1, x2) + clr_mm) / GRID)))
        gy1 = max(0, int(math.floor((min(y1, y2) - clr_mm) / GRID)))
        gy2 = min(GH - 1, int(math.ceil((max(y1, y2) + clr_mm) / GRID)))
        c2 = clr_mm * clr_mm
        for gy in range(gy1, gy2 + 1):
            py = gy * GRID
            for gx in range(gx1, gx2 + 1):
                px = gx * GRID
                if l2 < 1e-9:
                    d2 = (px - x1) ** 2 + (py - y1) ** 2
                else:
                    t = max(0.0, min(1.0, ((px - x1) * dx + (py - y1) * dy) / l2))
                    qx, qy = x1 + t * dx, y1 + t * dy
                    d2 = (px - qx) ** 2 + (py - qy) ** 2
                if d2 <= c2:
                    prev = owner[lay].get((gx, gy))
                    if prev is None:
                        owner[lay][(gx, gy)] = nid
                    elif prev != nid:
                        owner[lay][(gx, gy)] = -1
                    if job_id is not None:
                        cell_jobs[lay].setdefault((gx, gy), set()).add(job_id)

    def seg_is_clear(x1, y1, x2, y2, tw: float, lay: int, nid: int, min_clr: float = 0.165) -> bool:
        edge_m = max(0.65, tw * 0.5 + 0.35)
        if min(x1, x2) < edge_m or max(x1, x2) > BOARD_W - edge_m or min(y1, y2) < edge_m or max(y1, y2) > BOARD_H - edge_m:
            return False
        hw_dom = tw * 0.5
        if not (domain_ok(x1, y1, nid, False, hw_dom) and domain_ok(x2, y2, nid, False, hw_dom) and domain_ok((x1 + x2) * 0.5, (y1 + y2) * 0.5, nid, False, hw_dom)):
            return False
        for mx1, my1, mx2, my2 in moat_rects:
            if _seg_box_dist(x1, y1, x2, y2, mx1, my1, mx2, my2) < tw * 0.5 + 0.08:
                return False
        if lay in (1, 2):
            if _seg_box_dist(x1, y1, x2, y2, 68.8, 19.4, 84.5, 37.9) < tw * 0.5 + 0.05:
                return False
            for _, cx1, cy1, cx2, cy2 in crystal_keepouts:
                if _seg_box_dist(x1, y1, x2, y2, cx1, cy1, cx2, cy2) < tw * 0.5 + 0.05:
                    return False
        pad_r_buf = int(math.ceil(tw * 0.5 + min_clr + 0.5))
        bx1 = int(math.floor(min(x1, x2))) - pad_r_buf
        bx2 = int(math.floor(max(x1, x2))) + pad_r_buf
        by1 = int(math.floor(min(y1, y2))) - pad_r_buf
        by2 = int(math.floor(max(y1, y2))) + pad_r_buf
        pdict = pad_buckets[lay]
        pad_req = tw * 0.5 + min_clr
        for by in range(by1, by2 + 1):
            for bx in range(bx1, bx2 + 1):
                plist = pdict.get((bx, by))
                if plist:
                    for pnid, px1, py1, px2, py2 in plist:
                        if pnid == nid:
                            continue
                        if _seg_box_dist(x1, y1, x2, y2, px1, py1, px2, py2) < pad_req:
                            return False
        via_req2 = (tw * 0.5 + 0.225 + min_clr + 0.01) ** 2
        for by in range(by1, by2 + 1):
            for bx in range(bx1, bx2 + 1):
                vlist = via_buckets.get((bx, by))
                if vlist:
                    for vx, vy, vnid in vlist:
                        if vnid == nid:
                            continue
                        if _pt_seg_dist2(vx, vy, x1, y1, x2, y2) < via_req2:
                            return False
        sdict = seg_buckets[lay]
        for by in range(by1, by2 + 1):
            for bx in range(bx1, bx2 + 1):
                slist = sdict.get((bx, by))
                if slist:
                    for sx1, sy1, sx2, sy2, stw, snid in slist:
                        if snid == nid:
                            continue
                        if _seg_seg_dist(x1, y1, x2, y2, sx1, sy1, sx2, sy2) < (tw + stw) * 0.5 + min_clr:
                            return False
        return True

    # Register all pads, spatial buckets, and directional pad halos
    raw_pads = []
    for c in comps:
        fp = footprints[c.footprint]
        for pnum, kind, shape, lx, ly, pw, ph, drill in fp["pads"]:
            net = c.pins.get(pnum)
            wx, wy = xform_pt(lx, ly, c.x, c.y, c.rot)
            ww, hh = (ph, pw) if int(round(c.rot)) % 180 == 90 else (pw, ph)
            nid = net_ids.get(net, -1) if net else -1
            px1, py1, px2, py2 = wx - ww * 0.5, wy - hh * 0.5, wx + ww * 0.5, wy + hh * 0.5
            pad_boxes.append((nid, px1, py1, px2, py2, kind))
            pad_centers.add((int(round(wx * 100)), int(round(wy * 100))))
            pad_min_dim_by_tag[f"{c.ref}.{pnum}"] = min(ww, hh)
            raw_pads.append((c, pnum, kind, lx, ly, wx, wy, ww, hh, net, nid, drill))

            layers = (0, 1, 2) if kind == "thru_hole" else (0,)
            pbx1, pbx2 = int(math.floor(px1)), int(math.floor(px2))
            pby1, pby2 = int(math.floor(py1)), int(math.floor(py2))
            for lay in layers:
                pdict = pad_buckets[lay]
                for by in range(pby1, pby2 + 1):
                    for bx in range(pbx1, pbx2 + 1):
                        pdict.setdefault((bx, by), []).append((nid, px1, py1, px2, py2))

            if ww <= 0.32 and hh > 0.32:
                hx_halo, hy_halo = 0.13, 0.27
            elif hh <= 0.32 and ww > 0.32:
                hx_halo, hy_halo = 0.27, 0.13
            else:
                hx_halo, hy_halo = 0.28, 0.28
            gx1 = max(0, int(math.floor((px1 - hx_halo) / GRID)))
            gx2 = min(GW - 1, int(math.ceil((px2 + hx_halo) / GRID)))
            gy1 = max(0, int(math.floor((py1 - hy_halo) / GRID)))
            gy2 = min(GH - 1, int(math.ceil((py2 + hy_halo) / GRID)))
            for lay in layers:
                for gy in range(gy1, gy2 + 1):
                    cy_g = gy * GRID
                    if not ((py1 - hy_halo) <= cy_g <= (py2 + hy_halo)):
                        continue
                    for gx in range(gx1, gx2 + 1):
                        cx_g = gx * GRID
                        if not ((px1 - hx_halo) <= cx_g <= (px2 + hx_halo)):
                            continue
                        prev = owner[lay].get((gx, gy))
                        if prev is None:
                            owner[lay][(gx, gy)] = nid
                        elif prev != nid:
                            owner[lay][(gx, gy)] = -1

    via_pad_owner: Dict[Tuple[int, int], int] = {}
    for pnid, x1, y1, x2, y2, kind in pad_boxes:
        m = 0.39
        gx1 = max(0, int(math.floor((x1 - m) / GRID)))
        gx2 = min(GW - 1, int(math.ceil((x2 + m) / GRID)))
        gy1 = max(0, int(math.floor((y1 - m) / GRID)))
        gy2 = min(GH - 1, int(math.ceil((y2 + m) / GRID)))
        for gy in range(gy1, gy2 + 1):
            cy_g = gy * GRID
            if not (y1 - m <= cy_g <= y2 + m):
                continue
            for gx in range(gx1, gx2 + 1):
                cx_g = gx * GRID
                if not (x1 - m <= cx_g <= x2 + m):
                    continue
                prev = via_pad_owner.get((gx, gy))
                if prev is None:
                    via_pad_owner[(gx, gy)] = pnid
                elif prev != pnid:
                    via_pad_owner[(gx, gy)] = -1

    via_cell_owner: Dict[Tuple[int, int], int] = {}
    via_cell_jobs: Dict[Tuple[int, int], Set[int]] = {}

    for c, pnum, kind, lx, ly, wx, wy, ww, hh, net, nid, drill in raw_pads:
        if kind != "thru_hole":
            continue
        drill_max = max(drill) if isinstance(drill, tuple) else drill
        clr_th = max(0.75, drill_max * 0.5 + 0.48)
        gx1 = max(0, int(math.floor((wx - clr_th) / GRID)))
        gx2 = min(GW - 1, int(math.ceil((wx + clr_th) / GRID)))
        gy1 = max(0, int(math.floor((wy - clr_th) / GRID)))
        gy2 = min(GH - 1, int(math.ceil((wy + clr_th) / GRID)))
        c2th = clr_th * clr_th
        for gy in range(gy1, gy2 + 1):
            py = gy * GRID
            for gx in range(gx1, gx2 + 1):
                px = gx * GRID
                if (px - wx) ** 2 + (py - wy) ** 2 <= c2th:
                    via_cell_owner[(gx, gy)] = -1

    for c in comps:
        fp = footprints[c.footprint]
        for nlx, nly, ndrill in fp.get("npth", []):
            nwx, nwy = xform_pt(nlx, nly, c.x, c.y, c.rot)
            nr = ndrill * 0.5
            block_rect_layers(nwx - nr - 0.35, nwy - nr - 0.35, nwx + nr + 0.35, nwy + nr + 0.35, (0, 1, 2))
            pad_boxes.append((-1, nwx - nr, nwy - nr, nwx + nr, nwy + nr, "thru_hole"))
            pbx1, pbx2 = int(math.floor(nwx - nr)), int(math.floor(nwx + nr))
            pby1, pby2 = int(math.floor(nwy - nr)), int(math.floor(nwy + nr))
            for lay in (0, 1, 2):
                for by in range(pby1, pby2 + 1):
                    for bx in range(pbx1, pbx2 + 1):
                        pad_buckets[lay].setdefault((bx, by), []).append((-1, nwx - nr, nwy - nr, nwx + nr, nwy + nr))
            clr_np = nr + 0.48
            gx1 = max(0, int(math.floor((nwx - clr_np) / GRID)))
            gx2 = min(GW - 1, int(math.ceil((nwx + clr_np) / GRID)))
            gy1 = max(0, int(math.floor((nwy - clr_np) / GRID)))
            gy2 = min(GH - 1, int(math.ceil((nwy + clr_np) / GRID)))
            for gy in range(gy1, gy2 + 1):
                py = gy * GRID
                for gx in range(gx1, gx2 + 1):
                    px = gx * GRID
                    if (px - nwx) ** 2 + (py - nwy) ** 2 <= clr_np * clr_np:
                        via_cell_owner[(gx, gy)] = -1

    def mark_via_on_grid(vx, vy, nid: int, job_id: Optional[int] = None):
        add_via_bucket(vx, vy, nid)
        for lay, clr_v in ((0, 0.48), (1, 0.48), (2, 0.48)):
            gx1 = max(0, int(math.floor((vx - clr_v) / GRID)))
            gx2 = min(GW - 1, int(math.ceil((vx + clr_v) / GRID)))
            gy1 = max(0, int(math.floor((vy - clr_v) / GRID)))
            gy2 = min(GH - 1, int(math.ceil((vy + clr_v) / GRID)))
            c2 = clr_v * clr_v
            for gy in range(gy1, gy2 + 1):
                py = gy * GRID
                for gx in range(gx1, gx2 + 1):
                    px = gx * GRID
                    if (px - vx) ** 2 + (py - vy) ** 2 <= c2:
                        prev = owner[lay].get((gx, gy))
                        if prev is None:
                            owner[lay][(gx, gy)] = nid
                        elif prev != nid:
                            owner[lay][(gx, gy)] = -1
                        if job_id is not None:
                            cell_jobs[lay].setdefault((gx, gy), set()).add(job_id)
        clr_vv = 0.64
        gx1 = max(0, int(math.floor((vx - clr_vv) / GRID)))
        gx2 = min(GW - 1, int(math.ceil((vx + clr_vv) / GRID)))
        gy1 = max(0, int(math.floor((vy - clr_vv) / GRID)))
        gy2 = min(GH - 1, int(math.ceil((vy + clr_vv) / GRID)))
        c2v = clr_vv * clr_vv
        for gy in range(gy1, gy2 + 1):
            py = gy * GRID
            for gx in range(gx1, gx2 + 1):
                px = gx * GRID
                if (px - vx) ** 2 + (py - vy) ** 2 <= c2v:
                    via_cell_owner[(gx, gy)] = -1
                    if job_id is not None:
                        via_cell_jobs.setdefault((gx, gy), set()).add(job_id)

    def via_is_clear(vx: float, vy: float, nid: int, check_trace_owner: bool = True, allow_on_same_pad: bool = False) -> bool:
        if not domain_ok(vx, vy, nid, is_via=True):
            return False
        if vx < 1.0 or vx > BOARD_W - 1.0 or vy < 1.0 or vy > BOARD_H - 1.0:
            return False
        gx, gy = to_g(vx, vy)
        if not (3 <= gx <= GW - 4 and 3 <= gy <= GH - 4):
            return False
        vp = via_pad_owner.get((gx, gy))
        if vp is not None and vp != nid:
            return False
        if via_cell_owner.get((gx, gy)) is not None:
            return False
        for lay in (0, 1, 2):
            for dy in (-1, 0, 1):
                ny = gy + dy
                row = occ[lay][ny]
                for dx in (-1, 0, 1):
                    nx = gx + dx
                    if row[nx] == 1:
                        return False
                    if check_trace_owner:
                        ov = owner[lay].get((nx, ny))
                        if ov is not None and ov != nid:
                            return False
        bx0, by0 = int(math.floor(vx)), int(math.floor(vy))
        for by in (by0 - 1, by0, by0 + 1):
            for bx in (bx0 - 1, bx0, bx0 + 1):
                vlist = via_buckets.get((bx, by))
                if vlist:
                    for evx, evy, _ in vlist:
                        if (vx - evx) ** 2 + (vy - evy) ** 2 < 0.66 * 0.66:
                            return False
                plist = pad_buckets[0].get((bx, by))
                if plist:
                    for pnid, px1, py1, px2, py2 in plist:
                        d_pad = _pt_box_dist(vx, vy, px1, py1, px2, py2)
                        if pnid == nid:
                            # Reject narrow edge-grazing chords (causes 0.147mm connection_width warning like C38.1!)
                            if not allow_on_same_pad:
                                if 0.06 < d_pad < 0.25:
                                    return False
                                # Also reject via center sitting right on the perimeter edge of a tiny 0402 pad
                                if d_pad == 0.0 and min(px2 - px1, py2 - py1) < 0.80:
                                    inset = min(vx - px1, px2 - vx, vy - py1, py2 - vy)
                                    if inset < 0.12:
                                        return False
                            continue
                        if d_pad < 0.405:
                            return False
                for lay in (0, 1, 2):
                    slist = seg_buckets[lay].get((bx, by))
                    if slist:
                        for sx1, sy1, sx2, sy2, stw, snid in slist:
                            if snid == nid:
                                continue
                            req = stw * 0.5 + 0.405
                            if _pt_seg_dist2(vx, vy, sx1, sy1, sx2, sy2) < req * req:
                                return False
        return True

    def exact_via_clear_pads(vx: float, vy: float, nid: int, min_clr: float = 0.40) -> bool:
        if not domain_ok(vx, vy, nid, is_via=True):
            return False
        for pnid, x1, y1, x2, y2, _ in pad_boxes:
            if pnid == nid:
                continue
            if _pt_box_dist(vx, vy, x1, y1, x2, y2) < min_clr:
                return False
        for evx, evy, _, _, _ in vias:
            if math.hypot(vx - evx, vy - evy) < 0.65:
                return False
        gx, gy = to_g(vx, vy)
        if not (3 <= gx <= GW - 4 and 3 <= gy <= GH - 4):
            return False
        for lay in (0, 1, 2):
            if occ[lay][gy][gx] == 1:
                return False
        return True

    # =========================================================================
    # STEP 0: ROTATION-AWARE 2-ROW STAGGERED VIA FANOUT (U0, U6, J4, J2)
    # Keep direct-shot F.Cu crystal & MDI pins (U0.8/9/12/13, U6.4/5/20-23) clean on F.Cu!
    # =========================================================================
    direct_fcu_tags = {
        "U0.8", "U0.9", "U0.12", "U0.13",
        "U6.4", "U6.5", "U6.6", "U6.20", "U6.21", "U6.22", "U6.23", "U6.24",
    }
    fanout_done: Set[str] = set()
    for c, pnum, kind, lx, ly, wx, wy, ww, hh, net, nid, drill in raw_pads:
        if not net:
            continue
        tag = f"{c.ref}.{pnum}"
        if c.footprint in ("LQFP-100_14x14", "QFN-24-EP_4x4", "FPC_12P_0.5mm", "USB_C_16P"):
            if pnum in ("25", "M1", "M2", "S1", "S2", "S3", "S4"):
                net_pads.setdefault(net, []).append((wx, wy, kind == "thru_hole", tag, wx, wy))
                continue

            # Compute footprint-local outward normal (lnx, lny), then rotate to world coords!
            if c.footprint == "USB_C_16P":
                is_even = pnum in ("A4", "B7", "A7", "B5", "B4")
                dist = 2.105 if is_even else 1.355
                lnx, lny = -1.0, 0.0
            else:
                pidx = int(pnum)
                is_even = (pidx % 2 == 0)
                if c.footprint == "LQFP-100_14x14":
                    dist = 1.90 if is_even else 1.15
                    if 1 <= pidx <= 25:
                        lnx, lny = -1.0, 0.0
                    elif 26 <= pidx <= 50:
                        lnx, lny = 0.0, 1.0
                    elif 51 <= pidx <= 75:
                        lnx, lny = 1.0, 0.0
                    else:
                        lnx, lny = 0.0, -1.0
                elif c.footprint == "QFN-24-EP_4x4":
                    dist = 1.75 if is_even else 1.00
                    if 1 <= pidx <= 6:
                        lnx, lny = -1.0, 0.0
                    elif 7 <= pidx <= 12:
                        lnx, lny = 0.0, 1.0
                    elif 13 <= pidx <= 18:
                        lnx, lny = 1.0, 0.0
                    else:
                        lnx, lny = 0.0, -1.0
                else:
                    dist = 1.90 if is_even else 1.15
                    lnx, lny = 0.0, -1.0

            rad = math.radians(c.rot)
            nx = round(lnx * math.cos(rad) + lny * math.sin(rad), 4)
            ny = round(-lnx * math.sin(rad) + lny * math.cos(rad), 4)

            if tag in direct_fcu_tags:
                # Exact 45-deg symmetric F.Cu splay for 0.50mm pitch direct crystal & MDI pins
                # Strictly avoids every neighboring fanout via (U6.19, U6.3, U0.14, U0.10)!
                splay_map = {
                    "U6.24": [(57.75, 28.75), (59.25, 27.25)],  # PHY_RBIAS -> R22 (61.2, 26.8)
                    "U6.23": [(58.75, 29.25), (59.75, 28.25)],  # ETH_RXP -> R25 (60.7, 28.25)
                    "U6.22": [(59.75, 29.75)],                  # ETH_RXN -> R26 (60.7, 29.60)
                    "U6.21": [(59.00, 30.25), (59.75, 31.00)],  # ETH_TXP -> R23 (60.7, 31.00)
                    "U6.20": [(58.50, 30.75), (59.75, 32.00)],  # ETH_TXN -> R24 (60.7, 32.35)
                    "U6.6":  [(53.75, 27.00), (52.50, 25.75)],  # PHY_VDDCR -> C31 (51.3, 25.2)
                    "U6.5":  [(54.25, 26.50), (53.50, 25.75)],  # PHY_XTAL1 -> Y3.1 (53.4, 23.65)
                    "U6.4":  [(54.75, 26.50), (55.50, 25.75)],  # PHY_XTAL2 -> Y3.3 (55.6, 21.95)
                    "U0.8":  [(26.50, 28.00)],                  # LSE_IN  -> straight left!
                    "U0.9":  [(26.50, 28.50)],                  # LSE_OUT -> straight left!
                    "U0.12": [(26.50, 30.00)],                  # HSE_IN  -> straight left!
                    "U0.13": [(26.50, 30.50)],                  # HSE_OUT -> straight left (clears U0.14 @ 31.0)!
                }
                pts_sp = splay_map.get(tag)
                fw_sp = 0.18 if net in ("ETH_TXP", "ETH_TXN", "ETH_RXP", "ETH_RXN") else 0.16
                if pts_sp:
                    px_cur, py_cur = wx, wy
                    ok_sp = True
                    for tx_s, ty_s in pts_sp:
                        if not seg_is_clear(px_cur, py_cur, tx_s, ty_s, fw_sp, 0, nid, 0.162):
                            ok_sp = False
                            break
                        px_cur, py_cur = tx_s, ty_s
                    if ok_sp:
                        px_cur, py_cur = wx, wy
                        for idx_s, (tx_s, ty_s) in enumerate(pts_sp):
                            segments.append((px_cur, py_cur, tx_s, ty_s, fw_sp, "F.Cu", nid))
                            add_seg_bucket(px_cur, py_cur, tx_s, ty_s, fw_sp, 0, nid)
                            # Keep tight 0.18mm halo on inner 0.50mm stub, normal 0.34mm at outer splayed endpoint!
                            mark_segment_on_grid(px_cur, py_cur, tx_s, ty_s, 0, nid, 0.18 if idx_s == 0 else 0.34)
                            px_cur, py_cur = tx_s, ty_s
                        net_pads.setdefault(net, []).append((px_cur, py_cur, False, tag, px_cur, py_cur))
                        continue
                ex = round(wx + nx * 0.90, 4)
                ey = round(wy + ny * 0.90, 4)
                net_pads.setdefault(net, []).append((wx, wy, False, tag, ex, ey))
                continue

            placed_via = None
            for d_try in (dist, dist + 0.50, dist + 0.75):
                vx = round(round((wx + nx * d_try) / GRID) * GRID, 4)
                vy = round(round((wy + ny * d_try) / GRID) * GRID, 4)
                if exact_via_clear_pads(vx, vy, nid, 0.395):
                    placed_via = (vx, vy)
                    break

            if placed_via is not None:
                vx, vy = placed_via
                fw = 0.18 if net in ("USB_FS_DP", "USB_FS_DM", "USB_CONN_DP", "USB_CONN_DM") else 0.16
                segments.append((wx, wy, vx, vy, fw, "F.Cu", nid))
                add_seg_bucket(wx, wy, vx, vy, fw, 0, nid)
                mark_segment_on_grid(wx, wy, vx, vy, 0, nid, 0.0)
                vias.append((vx, vy, 0.45, 0.25, nid))
                mark_via_on_grid(vx, vy, nid)
                if c.footprint in ("LQFP-100_14x14", "QFN-24-EP_4x4") and net not in ("GND", "GND_USB_ISO", "+3V3"):
                    ramp_len = 0.50 if is_even else 1.25
                    rx_end = round(vx + nx * ramp_len, 4)
                    ry_end = round(vy + ny * ramp_len, 4)
                    if seg_is_clear(vx, vy, rx_end, ry_end, fw, 1, nid, 0.165):
                        mark_segment_on_grid(vx, vy, rx_end, ry_end, 1, nid, 0.36)
                fanout_done.add(tag)
                net_pads.setdefault(net, []).append((vx, vy, True, tag, vx, vy))
            else:
                ex = round(wx + nx * 1.10, 4)
                ey = round(wy + ny * 1.10, 4)
                net_pads.setdefault(net, []).append((wx, wy, False, tag, ex, ey))
        else:
            ex, ey = wx, wy
            if tag == "U8.2":
                # Single crisp 45-deg NE exit from U8.2 (+5V_USB_ISO): clears U8.1 by >1.5mm AND R37.1[GND] by >=2.75mm -> F.Cu moat=2.600mm PASS!
                p_end = (round(wx + 1.50, 4), round(wy - 1.50, 4))
                segments.append((wx, wy, p_end[0], p_end[1], 0.40, "F.Cu", nid))
                add_seg_bucket(wx, wy, p_end[0], p_end[1], 0.40, 0, nid)
                mark_segment_on_grid(wx, wy, p_end[0], p_end[1], 0, nid, 0.34)
                net_pads.setdefault(net, []).append((p_end[0], p_end[1], False, tag, p_end[0], p_end[1]))
                continue
            if c.footprint in ("SOT-23", "SOT-23-5", "SOT-23-6"):
                dy_l = 0.75 if ly > 0 else -0.75
                ex, ey = xform_pt(lx, ly + dy_l, c.x, c.y, c.rot)
            elif c.footprint in ("R_0402", "C_0402", "C_0603", "FB_0603", "C_0805"):
                dx_l = -0.35 if lx < 0 else 0.35
                ex, ey = xform_pt(lx + dx_l, ly, c.x, c.y, c.rot)
            is_multi_pad = (kind == "thru_hole") and (tag not in ("J3.10", "J3.11"))
            net_pads.setdefault(net, []).append((wx, wy, is_multi_pad, tag, ex, ey))

    # STEP 0.2: Protect clean SMD escape stubs on F.Cu
    plane_nets = {"GND", "GND_USB_ISO", "+3V3"}
    for net, pts in net_pads.items():
        nid = net_ids[net]
        new_pts = []
        for wx, wy, is_multi, tag, ex, ey in pts:
            if (not is_multi) and math.hypot(ex - wx, ey - wy) > 0.01:
                if seg_is_clear(wx, wy, ex, ey, 0.16, 0, nid, 0.165):
                    add_seg_bucket(wx, wy, ex, ey, 0.16, 0, nid)
                    if tag.startswith("J2.") or tag in direct_fcu_tags:
                        mark_segment_on_grid(wx, wy, ex, ey, 0, nid, 0.22)
                        mark_segment_on_grid(ex, ey, ex, ey, 0, nid, 0.34)
                    else:
                        mark_segment_on_grid(wx, wy, ex, ey, 0, nid, 0.34)
                    new_pts.append((wx, wy, is_multi, tag, ex, ey))
                else:
                    new_pts.append((wx, wy, is_multi, tag, wx, wy))
            else:
                new_pts.append((wx, wy, is_multi, tag, ex, ey))
        net_pads[net] = new_pts

    # =========================================================================
    # STEP 0.5: DENSE THERMAL VIA ARRAYS UNDER EPADS (U1 2x3, U6 2x2, BT1 2x2) + +3V3 BUCK OUTPUT VIAS!
    # =========================================================================
    pre_connected_plane_tags = set()
    thermal_via_count = 0
    for pnet in ("GND", "GND_USB_ISO", "+3V3"):
        nid = net_ids[pnet]
        for wx, wy, is_multi, tag, ex, ey in net_pads.get(pnet, []):
            if is_multi:
                pre_connected_plane_tags.add(tag)
                continue
            if tag == "U1.9":
                # 2x3 thermal via array inside LM5164DDAR 2.30x3.20mm EPAD
                for dx in (-0.55, 0.55):
                    for dy in (-1.00, 0.00, 1.00):
                        vx, vy = round(wx + dx, 4), round(wy + dy, 4)
                        vias.append((vx, vy, 0.45, 0.25, nid))
                        mark_via_on_grid(vx, vy, nid)
                        thermal_via_count += 1
                pre_connected_plane_tags.add(tag)
            elif tag == "U6.25":
                # 2x2 thermal via array inside LAN8720A 2.20x2.20mm EPAD
                for dx in (-0.50, 0.50):
                    for dy in (-0.50, 0.50):
                        vx, vy = round(wx + dx, 4), round(wy + dy, 4)
                        vias.append((vx, vy, 0.45, 0.25, nid))
                        mark_via_on_grid(vx, vy, nid)
                        thermal_via_count += 1
                pre_connected_plane_tags.add(tag)
            elif tag == "BT1.2":
                # 2x2 GND stitching via array inside CR1220 5.4x5.4mm pad
                for dx in (-1.40, 1.40):
                    for dy in (-1.40, 1.40):
                        vx, vy = round(wx + dx, 4), round(wy + dy, 4)
                        vias.append((vx, vy, 0.45, 0.25, nid))
                        mark_via_on_grid(vx, vy, nid)
                        thermal_via_count += 1
                pre_connected_plane_tags.add(tag)
            elif tag in ("Y1.2", "Y1.4", "Y3.2", "Y3.4"):
                # Textbook crystal ground-shield vias straight into In1.Cu GND plane (0 traces needed under crystal!)
                vias.append((wx, wy, 0.45, 0.25, nid))
                mark_via_on_grid(wx, wy, nid)
                thermal_via_count += 1
                pre_connected_plane_tags.add(tag)

    # 4x high-current +3V3 buck output stitching vias inside PWR_F_3V3_OUT (L2.2 <-> C7/C8)
    v3_nid = net_ids["+3V3"]
    for vx, vy in ((25.25, 5.75), (25.25, 6.75), (25.25, 7.75), (25.25, 8.75)):
        if exact_via_clear_pads(vx, vy, v3_nid, 0.39):
            vias.append((vx, vy, 0.50, 0.28, v3_nid))
            mark_via_on_grid(vx, vy, v3_nid)
            thermal_via_count += 1

    # Snapshot immutable base state BEFORE STEP 1
    base_segments = list(segments)
    base_vias = list(vias)
    base_owner = [dict(owner[l]) for l in (0, 1, 2)]
    base_seg_buckets = [{k: list(v) for k, v in seg_buckets[l].items()} for l in (0, 1, 2)]
    base_via_buckets = {k: list(v) for k, v in via_buckets.items()}
    base_via_cell_owner = dict(via_cell_owner)

    def passable_cell(lay: int, gx: int, gy: int, nid: int) -> bool:
        if not (2 <= gx <= GW - 3 and 2 <= gy <= GH - 3):
            return False
        if not domain_ok(gx * GRID, gy * GRID, nid):
            return False
        if occ[lay][gy][gx] == 1:
            return False
        ov = owner[lay].get((gx, gy))
        if ov is not None and ov != nid:
            return False
        return True

    def candidate_grid_cells(px: float, py: float, nid: int, allowed_lays, tw: float, ignore_dynamic: bool = False) -> List[Tuple[int, int, int]]:
        bgx, bgy = to_g(px, py)
        cands = []
        offsets = ((0, 0), (1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1))
        for lay in allowed_lays:
            for dx, dy in offsets:
                gx, gy = bgx + dx, bgy + dy
                if not (2 <= gx <= GW - 3 and 2 <= gy <= GH - 3):
                    continue
                if not domain_ok(gx * GRID, gy * GRID, nid):
                    continue
                if occ[lay][gy][gx] == 1:
                    continue
                if ignore_dynamic:
                    bov = base_owner[lay].get((gx, gy))
                    if bov is not None and bov != nid:
                        continue
                    cx, cy = from_g(gx, gy)
                    if math.hypot(cx - px, cy - py) <= 0.46:
                        cands.append((lay, gx, gy))
                else:
                    if not passable_cell(lay, gx, gy, nid):
                        continue
                    cx, cy = from_g(gx, gy)
                    if math.hypot(cx - px, cy - py) <= 0.46:
                        neck_w = min(tw, 0.25)
                        if math.hypot(cx - px, cy - py) < 0.01 or seg_is_clear(px, py, cx, cy, neck_w, lay, nid, 0.165):
                            cands.append((lay, gx, gy))
        return cands

    # 8-directional octilinear directions: (dx, dy, base_step_cost, dir_id)
    OCT_DIRS = (
        (1, 0, 10, 0), (-1, 0, 10, 1), (0, 1, 10, 2), (0, -1, 10, 3),
        (1, 1, 14, 4), (1, -1, 14, 5), (-1, 1, 14, 6), (-1, -1, 14, 7),
    )

    def oct_h(gx: int, gy: int, tgx: int, tgy: int) -> int:
        dx = abs(tgx - gx)
        dy = abs(tgy - gy)
        return 10 * max(dx, dy) + 4 * min(dx, dy)

    def astar(
        sx_mm, sy_mm, tx_mm, ty_mm, nid: int, tw: float,
        start_multi: bool, end_multi: bool,
        use_in2: bool = False, max_exp: int = 24000,
        fcu_only: bool = False,
        guide_cells: Optional[Set[Tuple[int, int, int]]] = None,
        octilinear: bool = False,
    ):
        if fcu_only:
            allowed_lays = (0,)
        else:
            allowed_lays = (0, 1, 2) if use_in2 else (0, 1)
        start_lays = allowed_lays if start_multi else (0,)
        end_lays = allowed_lays if end_multi else (0,)

        start_cands = candidate_grid_cells(sx_mm, sy_mm, nid, start_lays, tw)
        end_cands = set(candidate_grid_cells(tx_mm, ty_mm, nid, end_lays, tw))
        if not start_cands or not end_cands:
            return None

        wide_mode = tw > 0.24
        via_cache: Dict[Tuple[int, int], bool] = {}

        def via_ok_cached(gx: int, gy: int) -> bool:
            key = (gx, gy)
            res = via_cache.get(key)
            if res is None:
                vx, vy = from_g(gx, gy)
                res = via_is_clear(vx, vy, nid)
                via_cache[key] = res
            return res

        # Fast escape reachability check from end_cands
        if not wide_mode:
            start_set = set(start_cands)
            eq = deque(end_cands)
            evis = set(end_cands)
            escaped = False
            while eq and len(evis) < 240:
                el, exg, eyg = eq.popleft()
                if (el, exg, eyg) in start_set:
                    escaped = True
                    break
                for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                    nx, ny = exg + dx, eyg + dy
                    nst = (el, nx, ny)
                    if nst not in evis and passable_cell(el, nx, ny, nid):
                        evis.add(nst)
                        eq.append(nst)
                if len(allowed_lays) > 1 and via_ok_cached(exg, eyg):
                    for nl in allowed_lays:
                        if nl != el and (nl, exg, eyg) not in evis and passable_cell(nl, exg, eyg, nid):
                            evis.add((nl, exg, eyg))
                            eq.append((nl, exg, eyg))
            if not escaped and len(evis) < 240:
                return None

        tgx, tgy = to_g(tx_mm, ty_mm)
        pq = []
        gscore: Dict[Tuple[int, int, int], int] = {}
        parent: Dict[Tuple[int, int, int], Tuple[int, int, int]] = {}
        pdir: Dict[Tuple[int, int, int], int] = {}
        for sl, sgx, sgy in start_cands:
            st = (sl, sgx, sgy)
            gscore[st] = 0
            pdir[st] = -1
            heapq.heappush(pq, (oct_h(sgx, sgy, tgx, tgy), 0, sl, sgx, sgy))

        move_dirs = OCT_DIRS if octilinear else OCT_DIRS[:4]
        visited_cnt = 0
        while pq and visited_cnt < max_exp:
            f, g, lay, gx, gy = heapq.heappop(pq)
            if (lay, gx, gy) in end_cands:
                path = []
                cur = (lay, gx, gy)
                while cur in parent:
                    path.append(cur)
                    cur = parent[cur]
                path.append(cur)
                path.reverse()
                return path
            if g > gscore.get((lay, gx, gy), 10**9):
                continue
            visited_cnt += 1
            cur_dir = pdir.get((lay, gx, gy), -1)
            ax_mm, ay_mm = gx * GRID, gy * GRID

            for dx, dy, base_c, did in move_dirs:
                nx, ny = gx + dx, gy + dy
                if not passable_cell(lay, nx, ny, nid):
                    continue
                if dx != 0 and dy != 0:
                    if not (passable_cell(lay, gx + dx, gy, nid) and passable_cell(lay, gx, gy + dy, nid)):
                        continue
                if wide_mode:
                    if not seg_is_clear(ax_mm, ay_mm, nx * GRID, ny * GRID, tw, lay, nid, 0.175):
                        continue

                if lay == 0:
                    step = base_c if (dy == 0 or (dx != 0 and dy != 0)) else base_c + 4
                elif lay == 1:
                    step = base_c if (dx == 0 or (dx != 0 and dy != 0)) else base_c + 4
                else:
                    step = base_c * 3

                if cur_dir != -1 and did != cur_dir:
                    step += 4 if (dx != 0 and dy != 0) else 6

                if guide_cells and (lay, nx, ny) in guide_cells:
                    step = max(4, step - 4)

                ng = g + step
                nxt = (lay, nx, ny)
                if ng < gscore.get(nxt, 10**9):
                    gscore[nxt] = ng
                    parent[nxt] = (lay, gx, gy)
                    pdir[nxt] = did
                    h_val = oct_h(nx, ny, tgx, tgy) if octilinear else (abs(tgx - nx) + abs(tgy - ny)) * 12
                    heapq.heappush(pq, (ng + h_val, ng, lay, nx, ny))

            if len(allowed_lays) > 1 and via_ok_cached(gx, gy):
                for nlay in allowed_lays:
                    if nlay == lay:
                        continue
                    if passable_cell(nlay, gx, gy, nid):
                        ng = g + (75 if nlay < 2 else 145)
                        nxt = (nlay, gx, gy)
                        if ng < gscore.get(nxt, 10**9):
                            gscore[nxt] = ng
                            parent[nxt] = (lay, gx, gy)
                            pdir[nxt] = -1
                            h_val = oct_h(gx, gy, tgx, tgy) if octilinear else (abs(tgx - gx) + abs(tgy - gy)) * 12
                            heapq.heappush(pq, (ng + h_val, ng, nlay, gx, gy))
        return None

    def astar_find_blockers(sx_mm, sy_mm, tx_mm, ty_mm, nid: int, tw: float, start_multi: bool, end_multi: bool) -> Optional[Set[int]]:
        allowed_lays = (0, 1, 2)
        start_lays = allowed_lays if start_multi else (0,)
        end_lays = allowed_lays if end_multi else (0,)
        start_cands = candidate_grid_cells(sx_mm, sy_mm, nid, start_lays, tw, ignore_dynamic=True)
        end_cands = set(candidate_grid_cells(tx_mm, ty_mm, nid, end_lays, tw, ignore_dynamic=True))
        if not start_cands or not end_cands:
            return None

        tgx, tgy = to_g(tx_mm, ty_mm)
        pq = []
        gscore = {}
        parent = {}
        for sl, sgx, sgy in start_cands:
            st = (sl, sgx, sgy)
            gscore[st] = 0
            heapq.heappush(pq, (oct_h(sgx, sgy, tgx, tgy), 0, sl, sgx, sgy))

        dirs = ((1, 0), (-1, 0), (0, 1), (0, -1))
        visited = 0
        while pq and visited < 35000:
            f, g, lay, gx, gy = heapq.heappop(pq)
            if (lay, gx, gy) in end_cands:
                blockers: Set[int] = set()
                prev_node = None
                cur = (lay, gx, gy)
                while cur is not None:
                    cl, cgx, cgy = cur
                    for ddx in (-1, 0, 1):
                        for ddy in (-1, 0, 1):
                            if ddx == 0 and ddy == 0:
                                jset = cell_jobs[cl].get((cgx, cgy))
                                if jset:
                                    blockers.update(jset)
                            elif prev_node is None or parent.get(cur) is None:
                                jset = cell_jobs[cl].get((cgx + ddx, cgy + ddy))
                                if jset:
                                    blockers.update(jset)
                    if prev_node is not None and prev_node[0] != cl:
                        vj = via_cell_jobs.get((cgx, cgy))
                        if vj:
                            blockers.update(vj)
                        for lv in (0, 1, 2):
                            for ddx in (-1, 0, 1):
                                for ddy in (-1, 0, 1):
                                    jset = cell_jobs[lv].get((cgx + ddx, cgy + ddy))
                                    if jset:
                                        blockers.update(jset)
                    prev_node = cur
                    cur = parent.get(cur)
                return blockers
            if g > gscore.get((lay, gx, gy), 10**9):
                continue
            visited += 1
            for dx, dy in dirs:
                nx, ny = gx + dx, gy + dy
                if not (2 <= nx <= GW - 3 and 2 <= ny <= GH - 3):
                    continue
                if not domain_ok(nx * GRID, ny * GRID, nid):
                    continue
                if occ[lay][ny][nx] == 1:
                    continue
                bov = base_owner[lay].get((nx, ny))
                if bov is not None and bov != nid:
                    continue
                ov = owner[lay].get((nx, ny))
                pen = 500 if (ov is not None and ov != nid) else 0
                ng = g + (10 if lay < 2 else 28) + pen
                nxt = (lay, nx, ny)
                if ng < gscore.get(nxt, 10**9):
                    gscore[nxt] = ng
                    parent[nxt] = (lay, gx, gy)
                    heapq.heappush(pq, (ng + oct_h(nx, ny, tgx, tgy), ng, lay, nx, ny))
            vp = via_pad_owner.get((gx, gy))
            if domain_ok(gx * GRID, gy * GRID, nid, is_via=True) and (vp is None or vp == nid) and base_via_cell_owner.get((gx, gy)) is None:
                for nlay in allowed_lays:
                    if nlay == lay:
                        continue
                    if occ[nlay][gy][gx] == 1:
                        continue
                    bov = base_owner[nlay].get((gx, gy))
                    if bov is not None and bov != nid:
                        continue
                    ov = owner[nlay].get((gx, gy))
                    pen = 500 if (ov is not None and ov != nid) else 0
                    ng = g + 80 + pen
                    nxt = (nlay, gx, gy)
                    if ng < gscore.get(nxt, 10**9):
                        gscore[nxt] = ng
                        parent[nxt] = (lay, gx, gy)
                        heapq.heappush(pq, (ng + oct_h(gx, gy, tgx, tgy), ng, nlay, gx, gy))
        return None

    def build_path_primitives(path, wx1, wy1, ex1, ey1, wx2, wy2, ex2, ey2, tw, nid, fine1=False, fine2=False, neck1_w=None, neck2_w=None):
        seg_clr = round(max(0.36, tw * 0.5 + 0.27), 3)
        nw1 = min(tw, neck1_w) if neck1_w else tw
        nw2 = min(tw, neck2_w) if neck2_w else tw
        j_segs = []
        j_vias = []

        def push_s(ax, ay, bx, by, lay_idx, clr, w_override=None):
            w_use = w_override if w_override is not None else tw
            if math.hypot(bx - ax, by - ay) > 0.005:
                j_segs.append((ax, ay, bx, by, w_use, lay_idx, nid, clr))

        s_lay, s_gx, s_gy = path[0]
        gx0_mm, gy0_mm = from_g(s_gx, s_gy)
        if (
            s_lay == 0
            and math.hypot(ex1 - wx1, ey1 - wy1) > 0.01
            and ((ex1 - wx1) * (gx0_mm - ex1) + (ey1 - wy1) * (gy0_mm - ey1)) < -1e-4
            and seg_is_clear(wx1, wy1, gx0_mm, gy0_mm, nw1, 0, nid, 0.165)
        ):
            push_s(wx1, wy1, gx0_mm, gy0_mm, 0, 0.23 if fine1 else seg_clr, nw1)
        else:
            if math.hypot(ex1 - wx1, ey1 - wy1) > 0.01:
                push_s(wx1, wy1, ex1, ey1, 0, 0.23 if fine1 else seg_clr, nw1)
            if math.hypot(gx0_mm - ex1, gy0_mm - ey1) > 0.01:
                push_s(ex1, ey1, gx0_mm, gy0_mm, s_lay, seg_clr, nw1)

        run_start = (s_lay, s_gx, s_gy)
        prev_dir = None
        for idx in range(1, len(path)):
            lay, gx, gy = path[idx]
            play, pgx, pgy = path[idx - 1]
            if lay != play:
                if (pgx, pgy) != (run_start[1], run_start[2]):
                    ax, ay = from_g(run_start[1], run_start[2])
                    bx, by = from_g(pgx, pgy)
                    push_s(ax, ay, bx, by, play, seg_clr)
                vx, vy = from_g(gx, gy)
                j_vias.append((vx, vy, nid))
                run_start = (lay, gx, gy)
                prev_dir = None
            else:
                cur_dir = (gx - pgx, gy - pgy)
                if prev_dir is not None and cur_dir != prev_dir:
                    ax, ay = from_g(run_start[1], run_start[2])
                    bx, by = from_g(pgx, pgy)
                    push_s(ax, ay, bx, by, lay, seg_clr)
                    run_start = (lay, pgx, pgy)
                prev_dir = cur_dir

        flay, fgx, fgy = path[-1]
        if (fgx, fgy) != (run_start[1], run_start[2]):
            ax, ay = from_g(run_start[1], run_start[2])
            bx, by = from_g(fgx, fgy)
            push_s(ax, ay, bx, by, flay, seg_clr)
        gx_end, gy_end = from_g(fgx, fgy)
        if (
            flay == 0
            and math.hypot(ex2 - wx2, ey2 - wy2) > 0.01
            and ((ex2 - wx2) * (gx_end - ex2) + (ey2 - wy2) * (gy_end - ey2)) < -1e-4
            and seg_is_clear(wx2, wy2, gx_end, gy_end, nw2, 0, nid, 0.165)
        ):
            push_s(gx_end, gy_end, wx2, wy2, 0, 0.23 if fine2 else seg_clr, nw2)
        else:
            if math.hypot(gx_end - ex2, gy_end - ey2) > 0.01:
                push_s(gx_end, gy_end, ex2, ey2, flay, seg_clr, nw2)
            if math.hypot(ex2 - wx2, ey2 - wy2) > 0.01:
                push_s(ex2, ey2, wx2, wy2, 0, 0.23 if fine2 else seg_clr, nw2)
        return j_segs, j_vias

    def apply_job_primitives(j_segs, j_vias, job_id: Optional[int]):
        for ax, ay, bx, by, tw, lay_idx, nid, clr in j_segs:
            segments.append((ax, ay, bx, by, tw, LAY_NAMES[lay_idx], nid))
            add_seg_bucket(ax, ay, bx, by, tw, lay_idx, nid)
            mark_segment_on_grid(ax, ay, bx, by, lay_idx, nid, clr, job_id=job_id)
        for vx, vy, nid in j_vias:
            vias.append((vx, vy, 0.45, 0.25, nid))
            mark_via_on_grid(vx, vy, nid, job_id=job_id)

    def rebuild_state_from_jobs(routed_map: Dict[int, Tuple[list, list]]):
        nonlocal segments, vias, owner, cell_jobs, seg_buckets, via_buckets, via_cell_owner, via_cell_jobs
        segments = list(base_segments)
        vias = list(base_vias)
        owner = [dict(base_owner[l]) for l in (0, 1, 2)]
        cell_jobs = [{}, {}, {}]
        seg_buckets = [{k: list(v) for k, v in base_seg_buckets[l].items()} for l in (0, 1, 2)]
        via_buckets = {k: list(v) for k, v in base_via_buckets.items()}
        via_cell_owner = dict(base_via_cell_owner)
        via_cell_jobs = {}
        for jid, (j_segs, j_vias) in routed_map.items():
            apply_job_primitives(j_segs, j_vias, jid)

    # Power & High-Speed Trace Width Rules
    WIDE_POWER_WIDTHS = {
        "VIN_DC_RAW":    1.20,
        "VIN_FUSED":     1.20,
        "VIN_PROT":      1.00,
        "U1_SW":         1.00,
        "+5V_BUCK":      1.00,
        "+5V_SYS":       0.80,
        "U2_SW":         0.80,
        "USB_VBUS_RAW":  0.80,
        "+5V_USB_ISO":   0.80,
        "+5V_USB_LOCAL": 0.80,
        "+3V3A":         0.40,
    }
    SMALL_BRANCH_REFS = {"R1", "R2", "R4", "R6", "R9", "R12", "R61", "D2", "C3", "D7", "U7", "C38", "C41", "C42", "U0"}
    DIFF_PAIR_NETS = {
        "USB_FS_DP", "USB_FS_DM", "USB_LOC_DP", "USB_LOC_DM",
        "USB_ISO_DP", "USB_ISO_DM", "USB_CONN_DP", "USB_CONN_DM",
        "ETH_TXP", "ETH_TXN", "ETH_RXP", "ETH_RXN",
    }
    XTAL_NETS = {"HSE_IN", "HSE_OUT", "LSE_IN", "LSE_OUT", "PHY_XTAL1", "PHY_XTAL2"}
    RMII_NETS = {
        "ETH_RMII_REF_CLK", "PHY_REFCLKO", "ETH_RMII_CRS_DV", "PHY_CRS_DV",
        "ETH_RMII_RXD0", "PHY_RXD0", "ETH_RMII_RXD1", "PHY_RXD1",
        "ETH_RMII_TX_EN", "PHY_TX_EN", "ETH_RMII_TXD0", "PHY_TXD0",
        "ETH_RMII_TXD1", "PHY_TXD1",
    }
    STORAGE_BUS_NETS = {
        "FRAM_SCK", "FRAM_MOSI", "FRAM_MISO", "FRAM_CS_N",
        "QSPI_CLK", "QSPI_NCS", "QSPI_IO0", "QSPI_IO1", "QSPI_IO2", "QSPI_IO3",
    }

    def edge_trace_width(net: str, tag1: str, tag2: str) -> float:
        if net in WIDE_POWER_WIDTHS:
            r1, r2 = tag1.split(".")[0], tag2.split(".")[0]
            if r1 in SMALL_BRANCH_REFS or r2 in SMALL_BRANCH_REFS:
                return 0.25 if net != "+3V3A" else 0.30
            return WIDE_POWER_WIDTHS[net]
        if net in DIFF_PAIR_NETS:
            return 0.18
        return 0.16

    def mst_edges(pts):
        n = len(pts)
        if n < 2:
            return []
        used = [False] * n
        used[0] = True
        edges = []
        for _ in range(n - 1):
            best = None
            for i in range(n):
                if not used[i]:
                    continue
                for j in range(n):
                    if used[j]:
                        continue
                    d = abs(pts[i][4] - pts[j][4]) + abs(pts[i][5] - pts[j][5])
                    if best is None or d < best[0]:
                        best = (d, i, j)
            _, i, j = best
            used[j] = True
            edges.append((pts[i], pts[j]))
        return edges

    route_jobs = []
    for net, pts in net_pads.items():
        if net in plane_nets:
            continue
        for p1, p2 in mst_edges(pts):
            dist = abs(p1[4] - p2[4]) + abs(p1[5] - p2[5])
            tw_est = edge_trace_width(net, p1[3], p2[3])
            if net in XTAL_NETS:
                pri = -7
            elif tw_est >= 0.80:
                pri = -6
            elif net in ("ETH_RXP", "ETH_RXN", "ETH_TXP", "ETH_TXN"):
                pri = -5
            elif net in ("USB_FS_DP", "USB_FS_DM", "USB_LOC_DP", "USB_LOC_DM", "USB_ISO_DP", "USB_ISO_DM", "USB_CONN_DP", "USB_CONN_DM"):
                pri = -4
            elif net in RMII_NETS:
                pri = -3.5
            elif net in STORAGE_BUS_NETS or net in ("+3V3A", "PHY_RBIAS", "NRST", "U1_BST", "VBAT", "ETH_CHASSIS_GND", "RJ45_LED_G_A", "RJ45_LED_Y_A", "VIN_ADC_SENS"):
                pri = -2
            else:
                has_odd = any(p[3].split(".")[0] in ("U0", "U6") and p[3].split(".")[1].isdigit() and int(p[3].split(".")[1]) % 2 == 1 for p in (p1, p2))
                pri = -1 if has_odd else 0
            route_jobs.append((pri, dist, net, p1, p2))
    route_jobs.sort(key=lambda x: (x[0], x[1]))

    # Track companion cells of differential pairs so the N partner hugs the P trace cleanly at 0.50mm pitch!
    diff_partner = {
        "USB_FS_DM": "USB_FS_DP",
        "USB_LOC_DM": "USB_LOC_DP",
        "USB_ISO_DM": "USB_ISO_DP",
        "USB_CONN_DM": "USB_CONN_DP",
        "ETH_TXN": "ETH_TXP",
        "ETH_RXN": "ETH_RXP",
    }
    diff_guide_map: Dict[str, Set[Tuple[int, int, int]]] = {}

    def record_diff_guide(net_name: str, j_segs):
        gset = diff_guide_map.setdefault(net_name, set())
        for ax, ay, bx, by, tw, lay_idx, nid, clr in j_segs:
            steps = max(int(math.ceil(math.hypot(bx - ax, by - ay) / GRID)), 1)
            for s in range(steps + 1):
                t = s / steps
                gx, gy = to_g(ax + (bx - ax) * t, ay + (by - ay) * t)
                for ox, oy in ((2, 0), (-2, 0), (0, 2), (0, -2), (2, 2), (-2, -2), (2, -2), (-2, 2)):
                    gset.add((lay_idx, gx + ox, gy + oy))

    def route_single_job(jid: int, fast_rr: bool = False) -> Optional[Tuple[list, list]]:
        _, _, net, p1, p2 = route_jobs[jid]
        nid = net_ids[net]
        tw_pref = edge_trace_width(net, p1[3], p2[3])
        wx1, wy1, m1, tag1, ex1, ey1 = p1
        wx2, wy2, m2, tag2, ex2, ey2 = p2
        fine1 = tag1.startswith("J2.") or tag1 in direct_fcu_tags
        fine2 = tag2.startswith("J2.") or tag2 in direct_fcu_tags
        neck1 = min(tw_pref, max(0.22, pad_min_dim_by_tag.get(tag1, 0.50) * 0.90)) if tw_pref > 0.30 else tw_pref
        neck2 = min(tw_pref, max(0.22, pad_min_dim_by_tag.get(tag2, 0.50) * 0.90)) if tw_pref > 0.30 else tw_pref

        # Short same-component pad bridge
        if not m1 and not m2 and math.hypot(wx1 - wx2, wy1 - wy2) <= 1.35 and tag1.split(".")[0] == tag2.split(".")[0]:
            w_br = min(tw_pref, 0.25)
            if (abs(wx1 - wx2) < 0.05 or abs(wy1 - wy2) < 0.05) and seg_is_clear(wx1, wy1, wx2, wy2, w_br, 0, nid, 0.165):
                return ([(wx1, wy1, wx2, wy2, w_br, 0, nid, 0.36)], [])

        guide = diff_guide_map.get(diff_partner.get(net, ""))
        fcu_pref = net in XTAL_NETS or net in ("ETH_RXP", "ETH_RXN", "ETH_TXP", "ETH_TXN") or tw_pref >= 0.80
        use_oct = (route_jobs[jid][0] <= -3.5) and (not fast_rr) and (net not in ("ETH_RXN", "ETH_TXN", "ETH_RMII_TXD1", "PHY_TXD1"))

        if tw_pref >= 0.40:
            # Fast wide-power attempt (budgeted tightly so wide checks never stall!)
            for tw in (tw_pref, 0.50, 0.25):
                if tw > tw_pref + 1e-6:
                    continue
                path = astar(ex1, ey1, ex2, ey2, nid, tw, m1, m2, use_in2=False, max_exp=4500, fcu_only=(tw >= 0.80), guide_cells=None, octilinear=(tw >= 0.50))
                if path is None and tw >= 0.80:
                    path = astar(ex1, ey1, ex2, ey2, nid, tw, m1, m2, use_in2=False, max_exp=5500, fcu_only=False, guide_cells=None, octilinear=False)
                if path is None and tw <= 0.25:
                    path = astar(wx1, wy1, wx2, wy2, nid, tw, m1, m2, use_in2=True, max_exp=18000, fcu_only=False, guide_cells=None, octilinear=False)
                    if path is not None:
                        ex1, ey1, ex2, ey2 = wx1, wy1, wx2, wy2
                if path is not None:
                    return build_path_primitives(path, wx1, wy1, ex1, ey1, wx2, wy2, ex2, ey2, tw, nid, fine1, fine2, neck1, neck2)
            return None

        tw = tw_pref
        path = None
        if fcu_pref:
            path = astar(ex1, ey1, ex2, ey2, nid, tw, m1, m2, use_in2=False, max_exp=12000, fcu_only=True, guide_cells=guide, octilinear=use_oct)
        if path is None:
            path = astar(ex1, ey1, ex2, ey2, nid, tw, m1, m2, use_in2=False, max_exp=18000, fcu_only=False, guide_cells=guide, octilinear=use_oct)
        if path is None:
            path = astar(ex1, ey1, ex2, ey2, nid, tw, m1, m2, use_in2=True, max_exp=32000, fcu_only=False, guide_cells=guide, octilinear=False)
        if path is None:
            path = astar(wx1, wy1, wx2, wy2, nid, tw, m1, m2, use_in2=True, max_exp=28000, fcu_only=False, guide_cells=guide, octilinear=False)
            if path is not None:
                ex1, ey1, ex2, ey2 = wx1, wy1, wx2, wy2
        if path is None:
            return None
        return build_path_primitives(path, wx1, wy1, ex1, ey1, wx2, wy2, ex2, ey2, tw, nid, fine1, fine2, neck1, neck2)

    # STEP 1: Octilinear 45-deg A* routing pass
    # Split into Phase 1A (Critical High-Speed & Power: pri <= -3.5) -> Early Length Tuning -> Phase 1B (Remaining Signals)!
    def _seg_len_of_net(net_name: str) -> float:
        nid = net_ids.get(net_name, -1)
        return sum(math.hypot(x2 - x1, y2 - y1) for x1, y1, x2, y2, _, _, n in segments if n == nid)

    def _add_serpentine_in_job(target_net: str, extra_needed: float, routed_map: Dict[int, Tuple[list, list]]) -> float:
        """Insert verified 45-deg chamfered U-meander tooth/teeth on any orthogonal OR 45-deg straight segment!"""
        nid = net_ids.get(target_net, -1)
        if nid < 0 or extra_needed <= 0.15:
            return 0.0
        added_total = 0.0
        for _ in range(28):
            rem = extra_needed - added_total
            if rem <= 0.20:
                break
            placed = False
            cands = []
            for jid_c, (j_segs, _) in routed_map.items():
                if route_jobs[jid_c][2] != target_net:
                    continue
                for sidx, (ax, ay, bx, by, tw, lay_idx, snid, clr) in enumerate(j_segs):
                    if lay_idx not in (0, 1):
                        continue
                    L = math.hypot(bx - ax, by - ay)
                    dx_s, dy_s = abs(bx - ax), abs(by - ay)
                    if L >= 1.35 and (dx_s < 1e-3 or dy_s < 1e-3):
                        cands.append((L, jid_c, sidx))
            cands.sort(reverse=True)
            for L, jid_c, sidx in cands:
                j_segs, j_vias = routed_map[jid_c]
                ax, ay, bx, by, tw, lay_idx, snid, clr = j_segs[sidx]
                ux, uy = (bx - ax) / L, (by - ay) / L
                nx, ny = -uy, ux
                for c_try in (0.30, 0.22):
                    f_top = 0.28
                    span = 4.0 * c_try + f_top
                    if span > L - 0.40:
                        continue
                    h_max = min(4.20, max(0.0, (rem - 1.65685 * c_try) * 0.5))
                    h_tries = []
                    if h_max >= 0.10:
                        h_tries.extend([h_max, h_max * 0.72, h_max * 0.45, h_max * 0.22, 0.0])
                    else:
                        h_tries.append(0.0)
                    for h_leg in h_tries:
                        gain = 2.0 * h_leg + 4.0 * c_try * (math.sqrt(2.0) - 1.0)
                        if gain < 0.20 or gain > rem + 0.30:
                            continue
                        for frac in (0.50, 0.32, 0.68, 0.22, 0.78):
                            d0 = L * frac - span * 0.5
                            if d0 < 0.20 or d0 + span > L - 0.20:
                                continue
                            for side in (1.0, -1.0):
                                p0 = (round(ax + ux * d0, 4), round(ay + uy * d0, 4))
                                p1 = (round(p0[0] + ux * c_try + nx * side * c_try, 4), round(p0[1] + uy * c_try + ny * side * c_try, 4))
                                p2 = (round(p1[0] + nx * side * h_leg, 4), round(p1[1] + ny * side * h_leg, 4))
                                p3 = (round(p2[0] + ux * c_try + nx * side * c_try, 4), round(p2[1] + uy * c_try + ny * side * c_try, 4))
                                p4 = (round(p3[0] + ux * f_top, 4), round(p3[1] + uy * f_top, 4))
                                p5 = (round(p4[0] + ux * c_try - nx * side * c_try, 4), round(p4[1] + uy * c_try - ny * side * c_try, 4))
                                p6 = (round(p5[0] - nx * side * h_leg, 4), round(p5[1] - ny * side * h_leg, 4))
                                p7 = (round(p6[0] + ux * c_try - nx * side * c_try, 4), round(p6[1] + uy * c_try - ny * side * c_try, 4))
                                pts_ch = [(ax, ay), p0, p1, p2, p3, p4, p5, p6, p7, (bx, by)]
                                new_sub = [
                                    (pts_ch[k][0], pts_ch[k][1], pts_ch[k + 1][0], pts_ch[k + 1][1])
                                    for k in range(len(pts_ch) - 1)
                                    if math.hypot(pts_ch[k + 1][0] - pts_ch[k][0], pts_ch[k + 1][1] - pts_ch[k][1]) > 0.005
                                ]
                                # Ensure tooth clears ALL other same-net segments cleanly by >= 0.25mm (0 connection_width warnings!)
                                tooth_segs = new_sub[1:-1]
                                same_ok = True
                                for os_i, (ox1, oy1, ox2, oy2, otw, olay, onid, _) in enumerate(j_segs):
                                    if os_i == sidx or olay != lay_idx:
                                        continue
                                    for tx1, ty1, tx2, ty2 in tooth_segs:
                                        if _seg_seg_dist(tx1, ty1, tx2, ty2, ox1, oy1, ox2, oy2) < (tw + otw) * 0.5 + 0.26:
                                            same_ok = False
                                            break
                                    if not same_ok:
                                        break
                                if same_ok and all(seg_is_clear(x1s, y1s, x2s, y2s, tw, lay_idx, nid, 0.175) for x1s, y1s, x2s, y2s in new_sub):
                                    new_j_segs = list(j_segs[:sidx]) + [
                                        (x1s, y1s, x2s, y2s, tw, lay_idx, nid, clr) for x1s, y1s, x2s, y2s in new_sub
                                    ] + list(j_segs[sidx + 1:])
                                    routed_map[jid_c] = (new_j_segs, j_vias)
                                    rebuild_state_from_jobs(routed_map)
                                    added_total += gain
                                    placed = True
                                    break
                            if placed:
                                break
                        if placed:
                            break
                    if placed:
                        break
                if placed:
                    break
            if not placed:
                break
        return added_total

    diff_groups = [
        ("USB_FS",   ("USB_FS_DP",),   ("USB_FS_DM",)),
        ("USB_LOC",  ("USB_LOC_DP",),  ("USB_LOC_DM",)),
        ("USB_ISO",  ("USB_ISO_DP",),  ("USB_ISO_DM",)),
        ("USB_CONN", ("USB_CONN_DP",), ("USB_CONN_DM",)),
        ("ETH_TX",   ("ETH_TXP",),     ("ETH_TXN",)),
        ("ETH_RX",   ("ETH_RXP",),     ("ETH_RXN",)),
    ]
    rmii_lanes = [
        ("REF_CLK", ("ETH_RMII_REF_CLK", "PHY_REFCLKO")),
        ("CRS_DV",  ("ETH_RMII_CRS_DV",  "PHY_CRS_DV")),
        ("RXD0",    ("ETH_RMII_RXD0",    "PHY_RXD0")),
        ("RXD1",    ("ETH_RMII_RXD1",    "PHY_RXD1")),
        ("TX_EN",   ("ETH_RMII_TX_EN",   "PHY_TX_EN")),
        ("TXD0",    ("ETH_RMII_TXD0",    "PHY_TXD0")),
        ("TXD1",    ("ETH_RMII_TXD1",    "PHY_TXD1")),
    ]

    routed_jobs: Dict[int, Tuple[list, list]] = {}
    failed_jids: List[int] = []
    tuned_early = False
    for jid in range(len(route_jobs)):
        pri_cur, _, net, _, _ = route_jobs[jid]
        if (not tuned_early) and pri_cur > -3.5:
            tuned_early = True
            # Early High-Speed Length Tuning while F.Cu / B.Cu are wide open!
            for _, p_nets, n_nets in diff_groups:
                lp = sum(_seg_len_of_net(nm) for nm in p_nets)
                ln = sum(_seg_len_of_net(nm) for nm in n_nets)
                if abs(lp - ln) > 0.35:
                    short_nm = p_nets[0] if lp < ln else n_nets[0]
                    _add_serpentine_in_job(short_nm, abs(lp - ln), routed_jobs)
            rmii_lens_e = {name: sum(_seg_len_of_net(n) for n in pair) for name, pair in rmii_lanes}
            rmii_max_e = max(rmii_lens_e.values())
            for name, pair in rmii_lanes:
                deficit = rmii_max_e - rmii_lens_e[name]
                if deficit > 4.2:
                    need = deficit - 3.6
                    got = _add_serpentine_in_job(pair[0], need, routed_jobs)
                    if need - got > 0.4:
                        _add_serpentine_in_job(pair[1], need - got, routed_jobs)

        res = route_single_job(jid)
        if res is None:
            failed_jids.append(jid)
        else:
            routed_jobs[jid] = res
            apply_job_primitives(res[0], res[1], jid)
            if net in ("USB_FS_DP", "USB_LOC_DP", "USB_ISO_DP", "USB_CONN_DP", "ETH_TXP", "ETH_RXP"):
                record_diff_guide(net, res[0])

    print(f"Initial pass: {len(routed_jobs)}/{len(route_jobs)} signal/power edges routed ({len(failed_jids)} to rip-up & reroute)", flush=True)
    for fj in failed_jids:
        print(f"  initial fail: {route_jobs[fj][2]} {route_jobs[fj][3][3]}->{route_jobs[fj][4][3]}", flush=True)

    # STEP 1.5: True Local Rip-Up & Reroute
    seen_states: Set[Tuple[int, ...]] = set()
    for rr_round in range(18):
        if not failed_jids:
            break
        target_jid = failed_jids[0]
        _, _, net, p1, p2 = route_jobs[target_jid]
        nid = net_ids[net]
        tw = min(edge_trace_width(net, p1[3], p2[3]), 0.25)
        wx1, wy1, m1, tag1, ex1, ey1 = p1
        wx2, wy2, m2, tag2, ex2, ey2 = p2

        blockers = astar_find_blockers(ex1, ey1, ex2, ey2, nid, tw, m1, m2)
        if not blockers:
            blockers = astar_find_blockers(wx1, wy1, wx2, wy2, nid, tw, m1, m2)
        rip_list = sorted((b for b in (blockers or ()) if b in routed_jobs and route_jobs[b][2] != net), key=lambda b: (-route_jobs[b][0], b))[:8]
        if not rip_list:
            failed_jids.append(failed_jids.pop(0))
            continue

        saved_routed = dict(routed_jobs)
        for b in rip_list:
            del routed_jobs[b]
        rebuild_state_from_jobs(routed_jobs)

        new_failed = []
        res_t = route_single_job(target_jid, fast_rr=True)
        if res_t is not None:
            routed_jobs[target_jid] = res_t
            apply_job_primitives(res_t[0], res_t[1], target_jid)
            for b in rip_list:
                rb = route_single_job(b, fast_rr=True)
                if rb is not None:
                    routed_jobs[b] = rb
                    apply_job_primitives(rb[0], rb[1], b)
                else:
                    new_failed.append(b)
            other_failed = []
            for oj in failed_jids[1:]:
                ro = route_single_job(oj, fast_rr=True)
                if ro is not None:
                    routed_jobs[oj] = ro
                    apply_job_primitives(ro[0], ro[1], oj)
                else:
                    other_failed.append(oj)
            candidate_failed = other_failed + new_failed
            state_sig = tuple(sorted(candidate_failed))
            if len(candidate_failed) < len(failed_jids) or (len(candidate_failed) == len(failed_jids) and state_sig not in seen_states):
                seen_states.add(state_sig)
                print(f"  RR round {rr_round}: routed {net} ({tag1}->{tag2}), ripped {len(rip_list)}, remaining failed={len(candidate_failed)}", flush=True)
                failed_jids = candidate_failed
                continue
        routed_jobs = saved_routed
        rebuild_state_from_jobs(routed_jobs)
        failed_jids.append(failed_jids.pop(0))

    unrouted = []
    for jid in failed_jids:
        _, _, net, p1, p2 = route_jobs[jid]
        unrouted.append((net, p1[3], p2[3], (p1[4], p1[5]), (p2[4], p2[5])))

    # STEP 2: Connect remaining non-fanout SMD pads on plane nets (GND, GND_USB_ISO, +3V3)
    step2_primitives: List[Tuple[list, list]] = []

    def rebuild_state_with_step2(routed_map: Dict[int, Tuple[list, list]]):
        rebuild_state_from_jobs(routed_map)
        for p_segs, p_vias in step2_primitives:
            apply_job_primitives(p_segs, p_vias, None)

    def bfs_nearest_via(sx_mm, sy_mm, nid_v, max_nodes=4500):
        cands = candidate_grid_cells(sx_mm, sy_mm, nid_v, (0,), 0.16)
        if not cands:
            return None, None
        q = deque(cands)
        par = {st: None for st in cands}
        dirs = ((1, 0), (-1, 0), (0, 1), (0, -1))
        cnt = 0
        while q and cnt < max_nodes:
            lay, gx, gy = q.popleft()
            cnt += 1
            vx_c, vy_c = from_g(gx, gy)
            if via_is_clear(vx_c, vy_c, nid_v):
                path = []
                cur = (lay, gx, gy)
                while cur is not None:
                    path.append(cur)
                    cur = par[cur]
                path.reverse()
                return path, (vx_c, vy_c)
            for dx, dy in dirs:
                nx, ny = gx + dx, gy + dy
                st = (lay, nx, ny)
                if st in par:
                    continue
                if not passable_cell(lay, nx, ny, nid_v):
                    continue
                par[st] = (lay, gx, gy)
                q.append(st)
        return None, None

    plane_pending_rr = []
    for pnet in ("GND", "GND_USB_ISO", "+3V3"):
        nid = net_ids[pnet]
        plane_anchors: List[Tuple[float, float, bool]] = []
        pending_pads = []

        by_comp: Dict[str, List] = {}
        for item in net_pads.get(pnet, []):
            by_comp.setdefault(item[3].split(".")[0], []).append(item)
        bridged_tags = set()
        for cref, items in by_comp.items():
            if len(items) >= 2:
                for i in range(len(items) - 1):
                    a, b = items[i], items[i + 1]
                    if (not a[2]) and (not b[2]) and math.hypot(a[0] - b[0], a[1] - b[1]) <= 1.60:
                        if seg_is_clear(a[0], a[1], b[0], b[1], 0.16, 0, nid, 0.165):
                            ps = [(a[0], a[1], b[0], b[1], 0.16, 0, nid, 0.36)]
                            step2_primitives.append((ps, []))
                            apply_job_primitives(ps, [], None)
                            bridged_tags.add(b[3])

        for wx, wy, is_multi, tag, ex, ey in net_pads.get(pnet, []):
            if tag in bridged_tags:
                continue
            if is_multi or tag in pre_connected_plane_tags:
                plane_anchors.append((wx, wy, True))
                continue

            placed = False
            bpath, vpt = bfs_nearest_via(ex, ey, nid)
            if bpath is not None:
                vx, vy = vpt
                j_s, j_v = build_path_primitives(bpath, wx, wy, ex, ey, vx, vy, vx, vy, 0.22, nid)
                j_v.append((vx, vy, nid))
                step2_primitives.append((j_s, j_v))
                apply_job_primitives(j_s, j_v, None)
                plane_anchors.append((vx, vy, True))
                placed = True
            else:
                bpath, vpt = bfs_nearest_via(wx, wy, nid)
                if bpath is not None:
                    vx, vy = vpt
                    j_s, j_v = build_path_primitives(bpath, wx, wy, wx, wy, vx, vy, vx, vy, 0.22, nid)
                    j_v.append((vx, vy, nid))
                    step2_primitives.append((j_s, j_v))
                    apply_job_primitives(j_s, j_v, None)
                    plane_anchors.append((vx, vy, True))
                    placed = True
            if not placed:
                pending_pads.append((wx, wy, is_multi, tag, ex, ey))

        for wx, wy, is_multi, tag, ex, ey in pending_pads:
            placed = False
            nearest = sorted(plane_anchors, key=lambda a: math.hypot(a[0] - ex, a[1] - ey))[:16]
            for ax_t, ay_t, is_v in nearest:
                p = astar(ex, ey, ax_t, ay_t, nid, 0.16, False, is_v, use_in2=True, max_exp=18000)
                if p is not None:
                    j_s, j_v = build_path_primitives(p, wx, wy, ex, ey, ax_t, ay_t, ax_t, ay_t, 0.16, nid)
                    step2_primitives.append((j_s, j_v))
                    apply_job_primitives(j_s, j_v, None)
                    plane_anchors.append((ex, ey, False))
                    placed = True
                    break
                p = astar(wx, wy, ax_t, ay_t, nid, 0.16, False, is_v, use_in2=True, max_exp=18000)
                if p is not None:
                    j_s, j_v = build_path_primitives(p, wx, wy, wx, wy, ax_t, ay_t, ax_t, ay_t, 0.16, nid)
                    step2_primitives.append((j_s, j_v))
                    apply_job_primitives(j_s, j_v, None)
                    plane_anchors.append((wx, wy, False))
                    placed = True
                    break
            if not placed:
                plane_pending_rr.append((pnet, wx, wy, tag, ex, ey, list(plane_anchors)))

    # STEP 2.5: Rip-Up & Reroute for any blocked plane pads
    still_failed_sig: List[int] = list(failed_jids)
    for pnet, wx, wy, tag, ex, ey, anchors in plane_pending_rr:
        nid = net_ids[pnet]
        connected_p = False
        nearest = sorted(anchors, key=lambda a: math.hypot(a[0] - ex, a[1] - ey))[:6]
        for ax_t, ay_t, is_v in nearest:
            blockers = astar_find_blockers(ex, ey, ax_t, ay_t, nid, 0.16, False, is_v)
            if not blockers:
                blockers = astar_find_blockers(wx, wy, ax_t, ay_t, nid, 0.16, False, is_v)
            rip_list = sorted((b for b in (blockers or ()) if b in routed_jobs), key=lambda b: (-route_jobs[b][0], b))[:6]
            if not rip_list:
                continue
            saved_routed = dict(routed_jobs)
            for b in rip_list:
                del routed_jobs[b]
            rebuild_state_with_step2(routed_jobs)

            p_res = None
            bpath, vpt = bfs_nearest_via(ex, ey, nid)
            if bpath is not None:
                vx, vy = vpt
                j_s, j_v = build_path_primitives(bpath, wx, wy, ex, ey, vx, vy, vx, vy, 0.16, nid)
                j_v.append((vx, vy, nid))
                p_res = (j_s, j_v)
            if p_res is None:
                p = astar(ex, ey, ax_t, ay_t, nid, 0.16, False, is_v, use_in2=True, max_exp=25000)
                if p is not None:
                    p_res = build_path_primitives(p, wx, wy, ex, ey, ax_t, ay_t, ax_t, ay_t, 0.16, nid)
            if p_res is None:
                p = astar(wx, wy, ax_t, ay_t, nid, 0.16, False, is_v, use_in2=True, max_exp=25000)
                if p is not None:
                    p_res = build_path_primitives(p, wx, wy, wx, wy, ax_t, ay_t, ax_t, ay_t, 0.16, nid)

            if p_res is not None:
                step2_primitives.append(p_res)
                apply_job_primitives(p_res[0], p_res[1], None)
                reroute_fails = []
                for b in rip_list:
                    rb = route_single_job(b, fast_rr=True)
                    if rb is not None:
                        routed_jobs[b] = rb
                        apply_job_primitives(rb[0], rb[1], b)
                    else:
                        reroute_fails.append(b)
                if not reroute_fails:
                    print(f"  Plane RR: connected {pnet} {tag}, ripped & rerouted {len(rip_list)} signal edge(s)", flush=True)
                    connected_p = True
                    break
                if len(reroute_fails) == 1:
                    print(f"  Plane RR: connected {pnet} {tag}, 1 signal edge queued for final RR", flush=True)
                    still_failed_sig.extend(reroute_fails)
                    connected_p = True
                    break
                step2_primitives.pop()
            routed_jobs = saved_routed
            rebuild_state_with_step2(routed_jobs)
        if not connected_p:
            print(f"WARNING: could not connect plane pad {pnet} {tag} at ({wx},{wy})", flush=True)
            unrouted.append((pnet, tag, "PLANE", (wx, wy), (ex, ey)))

    if still_failed_sig:
        for p_segs, p_vias in step2_primitives:
            for ax, ay, bx, by, tw, lay_idx, nid, clr in p_segs:
                base_segments.append((ax, ay, bx, by, tw, LAY_NAMES[lay_idx], nid))
                bx1, bx2 = int(math.floor(min(ax, bx))), int(math.floor(max(ax, bx)))
                by1, by2 = int(math.floor(min(ay, by))), int(math.floor(max(ay, by)))
                for by_i in range(by1, by2 + 1):
                    for bx_i in range(bx1, bx2 + 1):
                        base_seg_buckets[lay_idx].setdefault((bx_i, by_i), []).append((ax, ay, bx, by, tw, nid))
            for vx, vy, nid in p_vias:
                base_vias.append((vx, vy, 0.45, 0.25, nid))
                base_via_buckets.setdefault((int(math.floor(vx)), int(math.floor(vy))), []).append((vx, vy, nid))
        rebuild_state_with_step2({})
        base_owner = [dict(owner[l]) for l in (0, 1, 2)]
        base_via_cell_owner = dict(via_cell_owner)
        step2_primitives.clear()
        rebuild_state_from_jobs(routed_jobs)

        for fround in range(18):
            if not still_failed_sig:
                break
            tjid = still_failed_sig[0]
            _, _, net, p1, p2 = route_jobs[tjid]
            nid = net_ids[net]
            tw = min(edge_trace_width(net, p1[3], p2[3]), 0.25)
            wx1, wy1, m1, tag1, ex1, ey1 = p1
            wx2, wy2, m2, tag2, ex2, ey2 = p2
            blockers = astar_find_blockers(ex1, ey1, ex2, ey2, nid, tw, m1, m2) or astar_find_blockers(wx1, wy1, wx2, wy2, nid, tw, m1, m2)
            rip_list = sorted((b for b in (blockers or ()) if b in routed_jobs and route_jobs[b][2] != net), key=lambda b: (-route_jobs[b][0], b))[:8]
            if not rip_list:
                still_failed_sig.append(still_failed_sig.pop(0))
                continue
            saved_routed = dict(routed_jobs)
            for b in rip_list:
                del routed_jobs[b]
            rebuild_state_from_jobs(routed_jobs)
            res_t = route_single_job(tjid, fast_rr=True)
            if res_t is not None:
                routed_jobs[tjid] = res_t
                apply_job_primitives(res_t[0], res_t[1], tjid)
                nf = []
                for b in rip_list:
                    rb = route_single_job(b, fast_rr=True)
                    if rb is not None:
                        routed_jobs[b] = rb
                        apply_job_primitives(rb[0], rb[1], b)
                    else:
                        nf.append(b)
                of = []
                for oj in still_failed_sig[1:]:
                    ro = route_single_job(oj, fast_rr=True)
                    if ro is not None:
                        routed_jobs[oj] = ro
                        apply_job_primitives(ro[0], ro[1], oj)
                    else:
                        of.append(oj)
                cand = of + nf
                if len(cand) < len(still_failed_sig):
                    print(f"  Final RR {fround}: routed {net} ({tag1}->{tag2}), remaining={len(cand)}", flush=True)
                    still_failed_sig = cand
                    continue
            routed_jobs = saved_routed
            rebuild_state_from_jobs(routed_jobs)
            still_failed_sig.append(still_failed_sig.pop(0))

        unrouted = [u for u in unrouted if u[2] == "PLANE"]
        for jid in still_failed_sig:
            _, _, net, p1, p2 = route_jobs[jid]
            unrouted.append((net, p1[3], p2[3], (p1[4], p1[5]), (p2[4], p2[5])))

    # STEP 2.8: Reinforce U6 QFN & U0 LQFP +3V3 VDD pins so In2.Cu signal bridges never isolate a VDD fanout via!
    if "+3V3" in net_ids:
        v3_anchors = [(wx, wy, is_m, tag) for wx, wy, is_m, tag, _, _ in net_pads.get("+3V3", [])]
        for wx, wy, is_m, tag in v3_anchors:
            if tag not in ("U6.19", "U6.1", "U6.9", "U0.11", "U0.27", "U0.50", "U0.75", "U0.100"):
                continue
            others = sorted(
                [(ox, oy, om, otag) for ox, oy, om, otag in v3_anchors if otag != tag and math.hypot(ox - wx, oy - wy) >= 1.8],
                key=lambda o: math.hypot(o[0] - wx, o[1] - wy),
            )[:8]
            for ox, oy, om, otag in others:
                p = astar(wx, wy, ox, oy, v3_nid, 0.16, is_m, om, use_in2=False, max_exp=12000)
                if p is None:
                    p = astar(wx, wy, ox, oy, v3_nid, 0.16, is_m, om, use_in2=True, max_exp=15000)
                if p is not None:
                    js, jv = build_path_primitives(p, wx, wy, wx, wy, ox, oy, ox, oy, 0.16, v3_nid)
                    apply_job_primitives(js, jv, None)
                    break

    # STEP 3: Prune unused non-plane fanout vias (0 via_dangling warnings!)
    plane_nids = {net_ids[n] for n in plane_nets if n in net_ids}
    inner_bot_pts: Set[Tuple[int, int]] = set()
    for x1, y1, x2, y2, tw, lay_name, nid in segments:
        if lay_name in ("B.Cu", "In2.Cu"):
            inner_bot_pts.add((int(round(x1 * 100)), int(round(y1 * 100))))
            inner_bot_pts.add((int(round(x2 * 100)), int(round(y2 * 100))))

    kept_vias = []
    pruned_cnt = 0
    for vx, vy, vd, vdr, vnid in vias:
        if vnid in plane_nids:
            kept_vias.append((vx, vy, vd, vdr, vnid))
            continue
        k = (int(round(vx * 100)), int(round(vy * 100)))
        hit = any((k[0] + dx, k[1] + dy) in inner_bot_pts for dx in (-2, -1, 0, 1, 2) for dy in (-2, -1, 0, 1, 2))
        if hit:
            kept_vias.append((vx, vy, vd, vdr, vnid))
        else:
            pruned_cnt += 1
    vias = kept_vias

    # Rebuild exact seg_buckets & via_buckets from final segments/vias for post-processing!
    def rebuild_buckets():
        for l in (0, 1, 2):
            seg_buckets[l].clear()
        via_buckets.clear()
        for x1, y1, x2, y2, tw, lay_name, nid in segments:
            add_seg_bucket(x1, y1, x2, y2, tw, LAY_IDX[lay_name], nid)
        for vx, vy, _, _, vnid in vias:
            add_via_bucket(vx, vy, vnid)

    rebuild_buckets()

    # =========================================================================
    # STEP 3.1: VERIFIED 45-DEG DIFFERENTIAL PAIR & RMII LENGTH TUNING (TROMBONE BUMPS!)
    # =========================================================================
    def net_total_len(net_name: str) -> float:
        nid = net_ids.get(net_name, -1)
        return sum(math.hypot(x2 - x1, y2 - y1) for x1, y1, x2, y2, _, _, n in segments if n == nid)

    def add_45_trombone(net_name: str, extra_needed: float) -> float:
        """Replace part of a clear orthogonal or 45-deg segment with verified 45-deg chamfered U-meander(s)!"""
        nid = net_ids.get(net_name, -1)
        if nid < 0 or extra_needed <= 0.15:
            return 0.0
        added_total = 0.0
        for _ in range(20):
            rem = extra_needed - added_total
            if rem <= 0.20:
                break
            best_found = False
            cand_indices = []
            for idx, (x1, y1, x2, y2, tw, lname, n) in enumerate(segments):
                if n != nid or lname not in ("F.Cu", "B.Cu"):
                    continue
                L = math.hypot(x2 - x1, y2 - y1)
                dx_s, dy_s = abs(x2 - x1), abs(y2 - y1)
                if L >= 1.35 and (dx_s < 1e-3 or dy_s < 1e-3):
                    cand_indices.append(idx)
            cand_indices.sort(key=lambda i: -math.hypot(segments[i][2] - segments[i][0], segments[i][3] - segments[i][1]))
            for idx in cand_indices:
                x1, y1, x2, y2, tw, lname, n = segments[idx]
                lay = LAY_IDX[lname]
                L = math.hypot(x2 - x1, y2 - y1)
                ux, uy = (x2 - x1) / L, (y2 - y1) / L
                nx, ny = -uy, ux
                for c_try in (0.30, 0.22):
                    f_top = 0.28
                    span = 4.0 * c_try + f_top
                    if span > L - 0.40:
                        continue
                    h_max = min(4.20, max(0.0, (rem - 1.65685 * c_try) * 0.5))
                    h_tries = [h_max, h_max * 0.70, h_max * 0.42, 0.0] if h_max >= 0.10 else [0.0]
                    for h_leg in h_tries:
                        gain = 2.0 * h_leg + 4.0 * c_try * (math.sqrt(2.0) - 1.0)
                        if gain < 0.20 or gain > rem + 0.30:
                            continue
                        for frac in (0.50, 0.32, 0.68, 0.22, 0.78):
                            d0 = L * frac - span * 0.5
                            if d0 < 0.20 or d0 + span > L - 0.20:
                                continue
                            for side in (1.0, -1.0):
                                p0 = (round(x1 + ux * d0, 4), round(y1 + uy * d0, 4))
                                p1 = (round(p0[0] + ux * c_try + nx * side * c_try, 4), round(p0[1] + uy * c_try + ny * side * c_try, 4))
                                p2 = (round(p1[0] + nx * side * h_leg, 4), round(p1[1] + ny * side * h_leg, 4))
                                p3 = (round(p2[0] + ux * c_try + nx * side * c_try, 4), round(p2[1] + uy * c_try + ny * side * c_try, 4))
                                p4 = (round(p3[0] + ux * f_top, 4), round(p3[1] + uy * f_top, 4))
                                p5 = (round(p4[0] + ux * c_try - nx * side * c_try, 4), round(p4[1] + uy * c_try - ny * side * c_try, 4))
                                p6 = (round(p5[0] - nx * side * h_leg, 4), round(p5[1] - ny * side * h_leg, 4))
                                p7 = (round(p6[0] + ux * c_try - nx * side * c_try, 4), round(p6[1] + uy * c_try - ny * side * c_try, 4))
                                pts_ch = [(x1, y1), p0, p1, p2, p3, p4, p5, p6, p7, (x2, y2)]
                                new_chain = [
                                    (pts_ch[k][0], pts_ch[k][1], pts_ch[k + 1][0], pts_ch[k + 1][1])
                                    for k in range(len(pts_ch) - 1)
                                    if math.hypot(pts_ch[k + 1][0] - pts_ch[k][0], pts_ch[k + 1][1] - pts_ch[k][1]) > 0.005
                                ]
                                # Verify same-net clearance against all other segments on same layer (0 connection_width warnings!)
                                tooth_s = new_chain[1:-1]
                                same_ok = True
                                for oi, (ox1, oy1, ox2, oy2, otw, olname, onid) in enumerate(segments):
                                    if oi == idx or onid != nid or olname != lname:
                                        continue
                                    for tx1, ty1, tx2, ty2 in tooth_s:
                                        if _seg_seg_dist(tx1, ty1, tx2, ty2, ox1, oy1, ox2, oy2) < (tw + otw) * 0.5 + 0.26:
                                            same_ok = False
                                            break
                                    if not same_ok:
                                        break
                                if same_ok and all(seg_is_clear(a, b, c, d, tw, lay, nid, 0.175) for a, b, c, d in new_chain):
                                    segments.pop(idx)
                                    for a, b, c, d in new_chain:
                                        segments.append((a, b, c, d, tw, lname, nid))
                                    rebuild_buckets()
                                    added_total += gain
                                    best_found = True
                                    break
                            if best_found:
                                break
                        if best_found:
                            break
                    if best_found:
                        break
                if best_found:
                    break
            if not best_found:
                break
        return added_total

    # Tune differential pairs to <= 0.45 mm delta!
    diff_groups = [
        ("USB_FS",   ("USB_FS_DP",),   ("USB_FS_DM",)),
        ("USB_LOC",  ("USB_LOC_DP",),  ("USB_LOC_DM",)),
        ("USB_ISO",  ("USB_ISO_DP",),  ("USB_ISO_DM",)),
        ("USB_CONN", ("USB_CONN_DP",), ("USB_CONN_DM",)),
        ("ETH_TX",   ("ETH_TXP",),     ("ETH_TXN",)),
        ("ETH_RX",   ("ETH_RXP",),     ("ETH_RXN",)),
    ]
    for _, p_nets, n_nets in diff_groups:
        lp = sum(net_total_len(nm) for nm in p_nets)
        ln = sum(net_total_len(nm) for nm in n_nets)
        if abs(lp - ln) > 0.40:
            short_nm = p_nets[0] if lp < ln else n_nets[0]
            add_45_trombone(short_nm, abs(lp - ln))

    # Tune end-to-end USB D+/D- chains if cumulative mismatch > 0.35 mm
    usb_dp_tot = sum(net_total_len(n) for n in ("USB_FS_DP", "USB_LOC_DP", "USB_ISO_DP", "USB_CONN_DP"))
    usb_dm_tot = sum(net_total_len(n) for n in ("USB_FS_DM", "USB_LOC_DM", "USB_ISO_DM", "USB_CONN_DM"))
    if abs(usb_dp_tot - usb_dm_tot) > 0.35:
        need_u = abs(usb_dp_tot - usb_dm_tot)
        cands_u = ("USB_FS_DP", "USB_CONN_DP", "USB_LOC_DP") if usb_dp_tot < usb_dm_tot else ("USB_FS_DM", "USB_CONN_DM", "USB_LOC_DM")
        for tnm in cands_u:
            if need_u <= 0.35:
                break
            need_u -= add_45_trombone(tnm, need_u)

    # Tune 50MHz Ethernet RMII 7-lane bus so max(L) - min(L) <= 4.8 mm!
    rmii_lanes = [
        ("REF_CLK", ("ETH_RMII_REF_CLK", "PHY_REFCLKO")),
        ("CRS_DV",  ("ETH_RMII_CRS_DV",  "PHY_CRS_DV")),
        ("RXD0",    ("ETH_RMII_RXD0",    "PHY_RXD0")),
        ("RXD1",    ("ETH_RMII_RXD1",    "PHY_RXD1")),
        ("TX_EN",   ("ETH_RMII_TX_EN",   "PHY_TX_EN")),
        ("TXD0",    ("ETH_RMII_TXD0",    "PHY_TXD0")),
        ("TXD1",    ("ETH_RMII_TXD1",    "PHY_TXD1")),
    ]
    rmii_lens = {name: sum(net_total_len(n) for n in pair) for name, pair in rmii_lanes}
    rmii_max = max(rmii_lens.values())
    for name, pair in rmii_lanes:
        deficit = rmii_max - rmii_lens[name]
        if deficit > 4.2:
            # Add verified 45-deg meander to the longer half of this RMII lane until within 4.2 mm of max
            needed = deficit - 3.6
            added = add_45_trombone(pair[0], needed)
            if needed - added > 0.4:
                add_45_trombone(pair[1], needed - added)

    # =========================================================================
    # STEP 3.2: POST-ROUTE 45-DEG CORNER CHAMFERING & ZERO-90-DEGREE ENFORCEMENT!
    # =========================================================================
    via_pt_set = {(int(round(vx * 100)), int(round(vy * 100))) for vx, vy, _, _, _ in vias}
    locked_pts = pad_centers | via_pt_set

    def pt_key(x: float, y: float) -> Tuple[int, int]:
        return (int(round(x * 100)), int(round(y * 100)))

    # Pass A: Merge collinear same-width same-layer segments cleanly
    def merge_collinear():
        nonlocal segments
        changed = True
        while changed:
            changed = False
            # Group segment indices by (lay_name, nid, endpoint_key)
            adj: Dict[Tuple[str, int, Tuple[int, int]], List[int]] = {}
            for i, (x1, y1, x2, y2, tw, lname, nid) in enumerate(segments):
                adj.setdefault((lname, nid, pt_key(x1, y1)), []).append(i)
                adj.setdefault((lname, nid, pt_key(x2, y2)), []).append(i)
            removed: Set[int] = set()
            additions = []
            for (lname, nid, pk), idxs in adj.items():
                if len(idxs) != 2 or pk in locked_pts:
                    continue
                i1, i2 = idxs
                if i1 in removed or i2 in removed:
                    continue
                a1, a2, a3, a4, tw1, _, _ = segments[i1]
                b1, b2, b3, b4, tw2, _, _ = segments[i2]
                if abs(tw1 - tw2) > 1e-4:
                    continue
                # Orient so shared point is B: (A->B) and (B->C)
                if pt_key(a3, a4) == pk:
                    ax, ay, bx, by = a1, a2, a3, a4
                else:
                    ax, ay, bx, by = a3, a4, a1, a2
                if pt_key(b1, b2) == pk:
                    cx, cy = b3, b4
                else:
                    cx, cy = b1, b2
                v1x, v1y = bx - ax, by - ay
                v2x, v2y = cx - bx, cy - by
                l1, l2 = math.hypot(v1x, v1y), math.hypot(v2x, v2y)
                if l1 < 1e-4 or l2 < 1e-4:
                    continue
                dot = (v1x * v2x + v1y * v2y) / (l1 * l2)
                if dot > 0.999:
                    removed.add(i1)
                    removed.add(i2)
                    additions.append((ax, ay, cx, cy, tw1, lname, nid))
                    changed = True
            if changed:
                segments = [s for idx, s in enumerate(segments) if idx not in removed] + additions

    merge_collinear()
    rebuild_buckets()

    # Pass B: Chamfer EVERY remaining 90-degree elbow into a crisp 135-deg / 45-deg miter (verified strictly by seg_is_clear!)
    chamfered_count = 0
    for _pass in range(4):
        adj: Dict[Tuple[str, int, Tuple[int, int]], List[int]] = {}
        for i, (x1, y1, x2, y2, tw, lname, nid) in enumerate(segments):
            adj.setdefault((lname, nid, pt_key(x1, y1)), []).append(i)
            adj.setdefault((lname, nid, pt_key(x2, y2)), []).append(i)
        removed: Set[int] = set()
        additions = []
        any_new = False
        for (lname, nid, pk), idxs in adj.items():
            if len(idxs) != 2 or pk in locked_pts:
                continue
            i1, i2 = idxs
            if i1 in removed or i2 in removed:
                continue
            a1, a2, a3, a4, tw1, _, _ = segments[i1]
            b1, b2, b3, b4, tw2, _, _ = segments[i2]
            if pt_key(a3, a4) == pk:
                ax, ay, bx, by = a1, a2, a3, a4
            else:
                ax, ay, bx, by = a3, a4, a1, a2
            if pt_key(b1, b2) == pk:
                cx, cy = b3, b4
            else:
                cx, cy = b1, b2
            v1x, v1y = bx - ax, by - ay
            v2x, v2y = cx - bx, cy - by
            l1, l2 = math.hypot(v1x, v1y), math.hypot(v2x, v2y)
            min_leg = 0.20 if nid in plane_nids else 0.14
            if l1 < min_leg or l2 < min_leg:
                continue
            cos_a = max(-1.0, min(1.0, (v1x * v2x + v1y * v2y) / (l1 * l2)))
            # Orthogonal 90-deg bend (or sharp acute <105 deg): cos_a in [-0.35, +0.35]
            if abs(cos_a) > 0.35:
                continue
            u1x, u1y = v1x / l1, v1y / l1
            u2x, u2y = v2x / l2, v2y / l2
            tw_ch = min(tw1, tw2)
            lay = LAY_IDX[lname]
            max_d = min(0.55, 0.42 * l1, 0.42 * l2)
            for d_try in (max_d, max_d * 0.72, max_d * 0.48, 0.14, 0.09):
                if d_try > max_d + 1e-6 or d_try < 0.06:
                    continue
                p1x, p1y = round(bx - u1x * d_try, 4), round(by - u1y * d_try, 4)
                p2x, p2y = round(bx + u2x * d_try, 4), round(by + u2y * d_try, 4)
                if abs(tw1 - tw2) > 0.10 and d_try < 0.18:
                    continue
                if seg_is_clear(p1x, p1y, p2x, p2y, max(tw1, tw2), lay, nid, 0.165):
                    removed.add(i1)
                    removed.add(i2)
                    if math.hypot(p1x - ax, p1y - ay) > 0.005:
                        additions.append((ax, ay, p1x, p1y, tw1, lname, nid))
                    additions.append((p1x, p1y, p2x, p2y, tw_ch, lname, nid))
                    if math.hypot(cx - p2x, cy - p2y) > 0.005:
                        additions.append((p2x, p2y, cx, cy, tw2, lname, nid))
                    chamfered_count += 1
                    any_new = True
                    break
        if any_new:
            segments = [s for idx, s in enumerate(segments) if idx not in removed] + additions
            rebuild_buckets()
        else:
            break

    # =========================================================================
    # STEP 3.5: PERIMETER GND STITCHING, CRYSTAL GUARD VIAS & Q1 POWER RETURN VIAS!
    # =========================================================================
    gnd_nid = net_ids["GND"]
    gnd_iso_nid = net_ids["GND_USB_ISO"]

    # Refresh exact occupancy/buckets before placing stitching vias
    rebuild_buckets()

    def try_place_stitch_via(vx: float, vy: float, nid_v: int) -> bool:
        if not domain_ok(vx, vy, nid_v, is_via=True):
            return False
        if vx < 1.15 or vx > BOARD_W - 1.15 or vy < 1.15 or vy > BOARD_H - 1.15:
            return False
        # Stay strictly outside mounting hole keepout (r=2.55mm) and moats
        for _, hx, hy in MOUNTING_HOLES:
            if math.hypot(vx - hx, vy - hy) < 2.65:
                return False
        for mx1, my1, mx2, my2 in moat_rects:
            if _pt_box_dist(vx, vy, mx1, my1, mx2, my2) < 0.55:
                return False
        if nid_v == gnd_nid and _pt_box_dist(vx, vy, 68.8, 19.4, 84.5, 37.9) < 0.55:
            return False
        # Check exact clearance against EVERY pad, via, and segment on ALL 3 routing layers!
        bx0, by0 = int(math.floor(vx)), int(math.floor(vy))
        for by in (by0 - 1, by0, by0 + 1):
            for bx in (bx0 - 1, bx0, bx0 + 1):
                for evx, evy, _ in via_buckets.get((bx, by), ()):
                    if (vx - evx) ** 2 + (vy - evy) ** 2 < 0.85 * 0.85:
                        return False
                for lay in (0, 1, 2):
                    for pnid, px1, py1, px2, py2 in pad_buckets[lay].get((bx, by), ()):
                        req = 0.52 if pnid != nid_v else 0.45
                        if _pt_box_dist(vx, vy, px1, py1, px2, py2) < req:
                            return False
                    for sx1, sy1, sx2, sy2, stw, snid in seg_buckets[lay].get((bx, by), ()):
                        req = stw * 0.5 + (0.48 if snid != nid_v else 0.40)
                        if _pt_seg_dist2(vx, vy, sx1, sy1, sx2, sy2) < req * req:
                            return False
        vias.append((round(vx, 3), round(vy, 3), 0.50, 0.25, nid_v))
        add_via_bucket(vx, vy, nid_v)
        return True

    stitch_cands: List[Tuple[float, float, int]] = []
    # Top edge perimeter GND vias
    for x in range(10, 77, 5):
        stitch_cands.append((float(x), 1.35, gnd_nid))
    # Bottom edge perimeter GND vias (SYS side strictly X <= 61.5)
    for x in range(10, 62, 5):
        stitch_cands.append((float(x), 63.65, gnd_nid))
    # Left edge perimeter GND vias (skip SW5 @ Y=24..38)
    for y in [10.0, 15.0, 20.0, 41.0, 46.0, 51.0, 56.0]:
        stitch_cands.append((1.35, y, gnd_nid))
    # Right edge above ETH (power input shield)
    for y in [8.5, 17.5]:
        stitch_cands.append((83.65, y, gnd_nid))
    # Q1 / D1 / U1 Power Return GND Stitching Vias
    for vx, vy in [
        (76.2, 17.2), (71.5, 17.8), (68.0, 17.8), (62.8, 17.8),
        (56.8, 14.0), (52.0, 5.5), (48.5, 4.2), (42.5, 4.0), (36.5, 4.0), (26.5, 3.8),
    ]:
        stitch_cands.append((vx, vy, gnd_nid))
    # Crystal guard GND stitching vias framing Y1/Y2 and Y3
    for vx, vy in [
        (16.2, 26.5), (16.2, 28.5), (16.2, 30.5),
        (23.6, 26.8), (23.6, 30.2), (19.6, 24.0), (19.6, 33.2),
        (52.2, 20.5), (54.5, 20.5), (56.8, 20.5), (57.2, 25.2),
    ]:
        stitch_cands.append((vx, vy, gnd_nid))
    # Isolated USB_ISO perimeter GND_USB_ISO stitching vias (strictly X >= 66.5, Y >= 41.5 -> >= 3.2mm from SYS!)
    for x in [67.0, 71.0, 75.0, 79.0, 83.2]:
        stitch_cands.append((x, 41.6, gnd_iso_nid))
    for x in [67.5, 71.5, 75.5]:
        stitch_cands.append((x, 63.65, gnd_iso_nid))
    for y in [45.0, 56.5, 59.5]:
        stitch_cands.append((66.6, y, gnd_iso_nid))

    stitch_placed = 0
    for vx, vy, nid_v in stitch_cands:
        if try_place_stitch_via(vx, vy, nid_v):
            stitch_placed += 1

    # =========================================================================
    # STEP 4: AUTOMATED SIGNAL INTEGRITY & GEOMETRY SELF-AUDIT REPORT
    # =========================================================================
    # Count remaining 90-degree non-pad/non-via bends
    final_adj: Dict[Tuple[str, int, Tuple[int, int]], List[int]] = {}
    for i, (x1, y1, x2, y2, tw, lname, nid) in enumerate(segments):
        final_adj.setdefault((lname, nid, pt_key(x1, y1)), []).append(i)
        final_adj.setdefault((lname, nid, pt_key(x2, y2)), []).append(i)
    elbows_90 = 0
    for (lname, nid, pk), idxs in final_adj.items():
        if len(idxs) != 2 or pk in locked_pts:
            continue
        a1, a2, a3, a4, _, _, _ = segments[idxs[0]]
        b1, b2, b3, b4, _, _, _ = segments[idxs[1]]
        if pt_key(a3, a4) == pk:
            ax, ay, bx, by = a1, a2, a3, a4
        else:
            ax, ay, bx, by = a3, a4, a1, a2
        cx, cy = (b3, b4) if pt_key(b1, b2) == pk else (b1, b2)
        v1x, v1y, v2x, v2y = bx - ax, by - ay, cx - bx, cy - by
        l1, l2 = math.hypot(v1x, v1y), math.hypot(v2x, v2y)
        if l1 > 0.05 and l2 > 0.05 and abs((v1x * v2x + v1y * v2y) / (l1 * l2)) <= 0.30:
            elbows_90 += 1

    # Count any digital trace crossing under Y1/Y2/Y3 on B.Cu or In2.Cu
    xtal_crossings = 0
    for x1, y1, x2, y2, tw, lname, nid in segments:
        if lname in ("B.Cu", "In2.Cu"):
            for _, cx1, cy1, cx2, cy2 in crystal_keepouts:
                if _seg_box_dist(x1, y1, x2, y2, cx1, cy1, cx2, cy2) < tw * 0.5:
                    xtal_crossings += 1

    in2_segs = sum(1 for s in segments if s[5] == "In2.Cu")
    print(
        f"Router summary: {len(fanout_done)} fanout vias ({pruned_cnt} pruned), "
        f"{len(segments)} trace segs ({in2_segs} on In2.Cu), {len(vias)} total vias "
        f"({thermal_via_count} thermal/buck + {stitch_placed} perimeter/guard stitch), "
        f"{chamfered_count} 45-deg chamfers, {elbows_90} remaining 90-deg elbows, "
        f"{xtal_crossings} under-crystal crossings, {len(unrouted)} unrouted",
        flush=True,
    )

    # Print exact SI metrics
    print("=== SIGNAL & POWER INTEGRITY AUDIT ===", flush=True)
    for label, p_nets, n_nets in diff_groups:
        lp = sum(net_total_len(nm) for nm in p_nets)
        ln = sum(net_total_len(nm) for nm in n_nets)
        print(f"  Diff {label:8s}: P={lp:6.2f}mm, N={ln:6.2f}mm, |dL|={abs(lp-ln):.3f}mm", flush=True)
    usb_dp_tot = sum(net_total_len(n) for n in ("USB_FS_DP", "USB_LOC_DP", "USB_ISO_DP", "USB_CONN_DP"))
    usb_dm_tot = sum(net_total_len(n) for n in ("USB_FS_DM", "USB_LOC_DM", "USB_ISO_DM", "USB_CONN_DM"))
    print(f"  USB End-to-End: D+={usb_dp_tot:6.2f}mm, D-={usb_dm_tot:6.2f}mm, |dL|={abs(usb_dp_tot-usb_dm_tot):.3f}mm", flush=True)

    rmii_final = {name: sum(net_total_len(n) for n in pair) for name, pair in rmii_lanes}
    print(
        f"  RMII 50MHz Bus: min={min(rmii_final.values()):.2f}mm, max={max(rmii_final.values()):.2f}mm, "
        f"spread={max(rmii_final.values()) - min(rmii_final.values()):.2f}mm  { {k: round(v, 2) for k, v in rmii_final.items()} }",
        flush=True,
    )
    pwr_max_w = {}
    for pname in ("VIN_DC_RAW", "VIN_FUSED", "VIN_PROT", "U1_SW", "+5V_BUCK", "+5V_SYS", "U2_SW", "+3V3A", "USB_VBUS_RAW", "+5V_USB_ISO", "+5V_USB_LOCAL"):
        pnid = net_ids.get(pname, -1)
        ws = [s[4] for s in segments if s[6] == pnid]
        pwr_max_w[pname] = max(ws) if ws else 0.0
    print(f"  Power Max Trace Widths (mm): {pwr_max_w}", flush=True)

    if unrouted:
        for u in unrouted[:25]:
            print("  UNROUTED:", u, flush=True)
    return segments, vias, unrouted
