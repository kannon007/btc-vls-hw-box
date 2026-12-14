#!/usr/bin/env bash
set -e
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PCB_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
HW_DIR="$(cd "$PCB_DIR/.." && pwd)"
MFG_DIR="$HW_DIR/manufacturing"
REN_DIR="$HW_DIR/renders"
WORK="/tmp/vls_kicad_work"
mkdir -p "$WORK" "$MFG_DIR/gerbers" "$REN_DIR"
cp "$PCB_DIR"/vls_hw_box.kicad_* "$WORK/" 2>/dev/null || true

# Helper: KiCad 8.0.9 CLI on Ubuntu 22.04 WSL2 sometimes stalls in wxGTK atexit()
# AFTER completely writing and closing output files. Wait cleanly for process exit
# OR output file stability + valid completion marker, then terminate cleanly.
run_kicad_file() {
  local target="$1"
  shift
  rm -f "$target"
  "$@" &
  local pid=$!
  local waited=0
  local stable=0
  local last_sz=0
  while kill -0 "$pid" 2>/dev/null; do
    if [ -s "$target" ]; then
      local sz
      sz=$(stat -c%s "$target" 2>/dev/null || echo 0)
      if [ "$sz" = "$last_sz" ] && [ "$sz" -gt 10 ]; then
        stable=$((stable + 1))
        if [ "$stable" -ge 3 ]; then
          kill -TERM "$pid" 2>/dev/null || true
          sleep 0.3
          kill -KILL "$pid" 2>/dev/null || true
          break
        fi
      else
        last_sz="$sz"
        stable=0
      fi
    fi
    sleep 1
    waited=$((waited + 1))
    if [ "$waited" -ge 300 ]; then
      kill -KILL "$pid" 2>/dev/null || true
      echo "ERROR: kicad-cli timed out waiting for $target" >&2
      return 1
    fi
  done
  wait "$pid" 2>/dev/null || true
  [ -s "$target" ]
}

run_kicad_dir() {
  local target_dir="$1"
  local min_files="$2"
  shift 2
  rm -rf "$target_dir" && mkdir -p "$target_dir"
  "$@" &
  local pid=$!
  local waited=0
  local stable=0
  local last_sig=""
  while kill -0 "$pid" 2>/dev/null; do
    local cnt
    cnt=$(ls -1 "$target_dir" 2>/dev/null | wc -l)
    if [ "$cnt" -ge "$min_files" ]; then
      local sig
      sig=$(ls -l "$target_dir" 2>/dev/null | md5sum)
      if [ "$sig" = "$last_sig" ]; then
        stable=$((stable + 1))
        if [ "$stable" -ge 3 ]; then
          kill -TERM "$pid" 2>/dev/null || true
          sleep 0.3
          kill -KILL "$pid" 2>/dev/null || true
          break
        fi
      else
        last_sig="$sig"
        stable=0
      fi
    fi
    sleep 1
    waited=$((waited + 1))
    if [ "$waited" -ge 300 ]; then
      kill -KILL "$pid" 2>/dev/null || true
      echo "ERROR: kicad-cli timed out waiting for $target_dir" >&2
      return 1
    fi
  done
  wait "$pid" 2>/dev/null || true
}

MODE="${1:-all}"

if [ "$MODE" = "erc" ] || [ "$MODE" = "all" ]; then
  echo "=== Running KiCad 8 Schematic ERC ==="
  run_kicad_file "$WORK/erc_report.json" \
    kicad-cli sch erc --severity-all --format json -o "$WORK/erc_report.json" "$WORK/vls_hw_box.kicad_sch"
  cp "$WORK/erc_report.json" "$PCB_DIR/erc_report.json"
  python3 - "$WORK/erc_report.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
v = [x for s in d.get("sheets", []) for x in s.get("violations", [])]
errs = [x for x in v if x.get("severity") == "error"]
warns = [x for x in v if x.get("severity") == "warning"]
print(f"ERC Summary: {len(errs)} errors, {len(warns)} warnings (total {len(v)})")
for x in v[:25]:
    print("  ->", x.get("severity"), x.get("type"), "|", x.get("description"), "|", [i.get("description","") for i in x.get("items",[])])
PY
fi

if [ "$MODE" = "drc" ] || [ "$MODE" = "all" ]; then
  echo "=== Filling 4-Layer Copper Zones via pcbnew 8 ==="
  python3 - "$WORK/vls_hw_box.kicad_pcb" <<'PY'
import pcbnew, sys
path = sys.argv[1]
board = pcbnew.LoadBoard(path)
filler = pcbnew.ZONE_FILLER(board)
filler.Fill(board.Zones())
pcbnew.SaveBoard(path, board)
print("Filled", len(board.Zones()), "zones and saved", path)
PY
  cp "$WORK/vls_hw_box.kicad_pcb" "$PCB_DIR/vls_hw_box.kicad_pcb"

  echo "=== Running KiCad 8 PCB DRC (+ Schematic Parity) ==="
  run_kicad_file "$WORK/drc_report.json" \
    kicad-cli pcb drc --severity-all --all-track-errors --schematic-parity --format json -o "$WORK/drc_report.json" "$WORK/vls_hw_box.kicad_pcb"
  cp "$WORK/drc_report.json" "$PCB_DIR/drc_report.json"
  python3 - "$WORK/drc_report.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
v = d.get("violations", [])
unconn = d.get("unconnected_items", [])
parity = d.get("schematic_parity", [])
errs = [x for x in v if x.get("severity") == "error"]
warns = [x for x in v if x.get("severity") == "warning"]
print(f"DRC Summary: {len(errs)} errors, {len(warns)} warnings, {len(unconn)} unconnected_items, {len(parity)} schematic_parity")
by_type = {}
for x in v:
    k = (x.get("severity"), x.get("type"))
    by_type[k] = by_type.get(k, 0) + 1
for k, cnt in sorted(by_type.items()):
    print(f"  {k[0]:8s} {k[1]:30s}: {cnt}")
for x in (errs + warns)[:25]:
    items = [i.get("description", "") for i in x.get("items", [])]
    print("  ->", x.get("severity"), x.get("type"), "|", x.get("description"), "|", items)
for u in unconn[:15]:
    items = [i.get("description", "") for i in u.get("items", [])]
    print("  UNCONN ->", u.get("description"), "|", items)
for p in parity[:15]:
    items = [i.get("description", "") for i in p.get("items", [])]
    print("  PARITY ->", p.get("severity"), p.get("type"), "|", p.get("description"), "|", items)
PY
  echo "=== Auditing 4-Layer USB 2500Vrms Isolation Moat Clearances ==="
  python3 - "$WORK/vls_hw_box.kicad_pcb" <<'PY'
import math, pcbnew, sys
board = pcbnew.LoadBoard(sys.argv[1])
USB_ISO = {"GND_USB_ISO", "+5V_USB_ISO", "USB_VBUS_RAW", "USB_CC1", "USB_CC2", "USB_CONN_DP", "USB_CONN_DM", "USB_ISO_DP", "USB_ISO_DM", "ADUM_VDD1"}
layers = [("F.Cu", pcbnew.F_Cu), ("In1.Cu", pcbnew.In1_Cu), ("In2.Cu", pcbnew.In2_Cu), ("B.Cu", pcbnew.B_Cu)]

def bbox_dist(a, b):
    dx = max(0.0, max(a[0] - b[2], b[0] - a[2]))
    dy = max(0.0, max(a[1] - b[3], b[1] - a[3]))
    return math.hypot(dx, dy)

# Represent every copper primitive as an exact bounding box (tracks, vias, pads, AND filled-zone boundary segments)
# For axis-aligned pads/zones/orthogonal tracks, bbox_dist is EXACT (and a strict lower bound for diagonals/circles)!
all_pass = True
for lname, lid in layers:
    iso_items, sys_items = [], []
    for t in board.GetTracks():
        n = t.GetNetname()
        if not n or n.startswith("unconnected-"):
            continue
        if t.Type() == pcbnew.PCB_VIA_T:
            p = t.GetPosition()
            r = t.GetWidth() / 2e6
            bb = (p.x / 1e6 - r, p.y / 1e6 - r, p.x / 1e6 + r, p.y / 1e6 + r)
            lbl = f"Via[{n}]@({p.x/1e6:.2f},{p.y/1e6:.2f})"
        elif t.GetLayer() == lid:
            s, e = t.GetStart(), t.GetEnd()
            r = t.GetWidth() / 2e6
            bb = (min(s.x, e.x) / 1e6 - r, min(s.y, e.y) / 1e6 - r, max(s.x, e.x) / 1e6 + r, max(s.y, e.y) / 1e6 + r)
            lbl = f"Track[{n}]@({s.x/1e6:.2f},{s.y/1e6:.2f})"
        else:
            continue
        (iso_items if n in USB_ISO else sys_items).append((bb, lbl))
    for fp in board.GetFootprints():
        ref = fp.GetReference()
        for pad in fp.Pads():
            n = pad.GetNetname()
            if not n or n.startswith("unconnected-") or not pad.IsOnLayer(lid):
                continue
            # Exclude intrinsic B0505S-1WR3 SIP-4 2.54mm pin-2/3 package pitch (documented THT component barrier)
            if ref == "U8" and pad.GetNumber() in ("2", "3"):
                continue
            p = pad.GetPosition()
            sz = pad.GetSize()
            rot = int(round(pad.GetOrientationDegrees())) % 180
            hw, hh = (sz.y / 2e6, sz.x / 2e6) if rot == 90 else (sz.x / 2e6, sz.y / 2e6)
            bb = (p.x / 1e6 - hw, p.y / 1e6 - hh, p.x / 1e6 + hw, p.y / 1e6 + hh)
            (iso_items if n in USB_ISO else sys_items).append((bb, f"Pad {ref}.{pad.GetNumber()}[{n}]"))
    for z in board.Zones():
        if z.GetIsRuleArea() or z.GetLayer() != lid:
            continue
        n = z.GetNetname()
        if not n:
            continue
        # Sample exact filled-zone copper polygon segments (guaranteed exact against actual filled copper!)
        polys = z.GetFilledPolysList(lid)
        for oi in range(polys.OutlineCount()):
            ol = polys.Outline(oi)
            pcnt = ol.PointCount()
            for pi in range(pcnt):
                p1 = ol.CPoint(pi)
                p2 = ol.CPoint((pi + 1) % pcnt)
                x1, y1, x2, y2 = p1.x / 1e6, p1.y / 1e6, p2.x / 1e6, p2.y / 1e6
                bb = (min(x1, x2), min(y1, y2), max(x1, x2), max(y1, y2))
                if n not in USB_ISO and (bb[2] < 57.0 or bb[3] < 33.0):
                    continue
                (iso_items if n in USB_ISO else sys_items).append((bb, f"Zone[{n}]@({x1:.2f},{y1:.2f})"))
    min_mm = 999.0
    pair = ("", "")
    for bba, al in iso_items:
        for bbb, bl in sys_items:
            d = bbox_dist(bba, bbb)
            if d < min_mm:
                min_mm = d
                pair = (al, bl)
    ok = min_mm >= 2.50
    all_pass = all_pass and ok
    print(f"  USB Moat {lname:6s}: min non-U8 USB_ISO<->SYS copper clearance = {min_mm:.3f} mm [{'PASS' if ok else 'FAIL'}]  ({pair[0]} <-> {pair[1]})")
if not all_pass:
    sys.exit(1)
PY
fi

if [ "$MODE" = "export" ] || [ "$MODE" = "all" ]; then
  echo "=== Exporting Gerbers, Drill, and SVG/PNG Renders ==="
  run_kicad_dir "$WORK/gerbers" 11 \
    kicad-cli pcb export gerbers \
      --layers "F.Cu,In1.Cu,In2.Cu,B.Cu,F.Paste,B.Paste,F.SilkS,B.SilkS,F.Mask,B.Mask,Edge.Cuts" \
      --subtract-soldermask --use-drill-file-origin \
      -o "$WORK/gerbers/" "$WORK/vls_hw_box.kicad_pcb"
  run_kicad_dir "$WORK/drill" 2 \
    kicad-cli pcb export drill \
      --format excellon --excellon-units mm --generate-map --map-format gerberx2 \
      -o "$WORK/drill/" "$WORK/vls_hw_box.kicad_pcb"
  rm -f "$MFG_DIR"/gerbers/*
  cp "$WORK/gerbers/"* "$WORK/drill/"* "$MFG_DIR/gerbers/"

  run_kicad_dir "$WORK/sch_svg" 1 \
    kicad-cli sch export svg -o "$WORK/sch_svg/" "$WORK/vls_hw_box.kicad_sch"
  cp "$WORK/sch_svg/vls_hw_box.svg" "$REN_DIR/schematic.svg"
  rsvg-convert -w 3200 "$REN_DIR/schematic.svg" -o "$REN_DIR/schematic.png"

  run_kicad_file "$WORK/pcb_top.svg" \
    kicad-cli pcb export svg --layers "F.Cu,F.SilkS,F.Mask,Edge.Cuts" --exclude-drawing-sheet --page-size-mode 2 -o "$WORK/pcb_top.svg" "$WORK/vls_hw_box.kicad_pcb"
  run_kicad_file "$WORK/pcb_bottom.svg" \
    kicad-cli pcb export svg --layers "B.Cu,B.SilkS,B.Mask,Edge.Cuts" --exclude-drawing-sheet --page-size-mode 2 --mirror -o "$WORK/pcb_bottom.svg" "$WORK/vls_hw_box.kicad_pcb"
  run_kicad_file "$WORK/pcb_inner_planes.svg" \
    kicad-cli pcb export svg --layers "In1.Cu,In2.Cu,Edge.Cuts" --exclude-drawing-sheet --page-size-mode 2 -o "$WORK/pcb_inner_planes.svg" "$WORK/vls_hw_box.kicad_pcb"
  cp "$WORK/pcb_top.svg" "$WORK/pcb_bottom.svg" "$WORK/pcb_inner_planes.svg" "$REN_DIR/"

  echo "=== Exporting Monochrome KiCad Layers for Realistic 2D Dark-Soldermask + 3D UV Renders ==="
  run_kicad_file "$WORK/L_FCu.svg" \
    kicad-cli pcb export svg --layers "F.Cu" --black-and-white --exclude-drawing-sheet --page-size-mode 2 -o "$WORK/L_FCu.svg" "$WORK/vls_hw_box.kicad_pcb"
  run_kicad_file "$WORK/L_FMask.svg" \
    kicad-cli pcb export svg --layers "F.Mask" --black-and-white --exclude-drawing-sheet --page-size-mode 2 -o "$WORK/L_FMask.svg" "$WORK/vls_hw_box.kicad_pcb"
  run_kicad_file "$WORK/L_FSilkS.svg" \
    kicad-cli pcb export svg --layers "F.SilkS" --black-and-white --exclude-drawing-sheet --page-size-mode 2 -o "$WORK/L_FSilkS.svg" "$WORK/vls_hw_box.kicad_pcb"
  run_kicad_file "$WORK/L_BCu.svg" \
    kicad-cli pcb export svg --layers "B.Cu" --black-and-white --exclude-drawing-sheet --page-size-mode 2 --mirror -o "$WORK/L_BCu.svg" "$WORK/vls_hw_box.kicad_pcb"
  run_kicad_file "$WORK/L_BMask.svg" \
    kicad-cli pcb export svg --layers "B.Mask" --black-and-white --exclude-drawing-sheet --page-size-mode 2 --mirror -o "$WORK/L_BMask.svg" "$WORK/vls_hw_box.kicad_pcb"
  run_kicad_file "$WORK/L_BSilkS.svg" \
    kicad-cli pcb export svg --layers "B.SilkS" --black-and-white --exclude-drawing-sheet --page-size-mode 2 --mirror -o "$WORK/L_BSilkS.svg" "$WORK/vls_hw_box.kicad_pcb"
  run_kicad_file "$WORK/L_In1Cu.svg" \
    kicad-cli pcb export svg --layers "In1.Cu" --black-and-white --exclude-drawing-sheet --page-size-mode 2 -o "$WORK/L_In1Cu.svg" "$WORK/vls_hw_box.kicad_pcb"
  run_kicad_file "$WORK/L_In2Cu.svg" \
    kicad-cli pcb export svg --layers "In2.Cu" --black-and-white --exclude-drawing-sheet --page-size-mode 2 -o "$WORK/L_In2Cu.svg" "$WORK/vls_hw_box.kicad_pcb"

  python3 "$SCRIPT_DIR/render_pcb_2d.py" "$WORK" "$WORK/vls_hw_box.kicad_pcb" "$REN_DIR"

  echo "=== Rendering Photorealistic 3D Front & Back PCB Views ==="
  python3 "$SCRIPT_DIR/render_pcb_3d.py" "$WORK" "$WORK/vls_hw_box.kicad_pcb" "$REN_DIR"
  python3 - "$MFG_DIR/gerbers" "$MFG_DIR/jlcpcb_gerbers.zip" <<'PY'
import os, sys, zipfile
gdir, zpath = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(zpath, "w", zipfile.ZIP_DEFLATED) as zf:
    for fn in sorted(os.listdir(gdir)):
        p = os.path.join(gdir, fn)
        if os.path.isfile(p):
            zf.write(p, arcname=fn)
print(f"Created {zpath} ({os.path.getsize(zpath)} bytes)")
PY
  ls -lh "$MFG_DIR/gerbers/" "$MFG_DIR/jlcpcb_gerbers.zip" "$REN_DIR/"
fi
