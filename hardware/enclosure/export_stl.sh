#!/usr/bin/env bash
set -e
ORIG_DISPLAY="${DISPLAY:-}"
unset DISPLAY WAYLAND_DISPLAY
ENC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HW_DIR="$(cd "$ENC_DIR/.." && pwd)"
REN_DIR="$HW_DIR/renders"
WORK="/tmp/vls_scad"
mkdir -p "$WORK" "$REN_DIR"
cp "$ENC_DIR/vls_box_enclosure.scad" "$WORK/"

for p in bottom lid buttons assembly; do
  echo "Exporting vls_box_${p}.stl ..."
  openscad -D "part=\"${p}\"" -o "$WORK/vls_box_${p}.stl" "$WORK/vls_box_enclosure.scad"
  cp "$WORK/vls_box_${p}.stl" "$ENC_DIR/vls_box_${p}.stl"
done
if [ -n "${RENDER_PNG:-}" ] && [ -n "$ORIG_DISPLAY" ]; then
  DISPLAY="$ORIG_DISPLAY" openscad --imgsize=1600,1200 --autocenter --viewall --camera=42,32,12,58,0,38,185 --colorscheme=Tomorrow -o "$WORK/enclosure_preview.png" "$WORK/vls_box_enclosure.scad"
  cp "$WORK/enclosure_preview.png" "$REN_DIR/enclosure_preview.png"
fi
ls -lh "$ENC_DIR"/vls_box_*.stl
