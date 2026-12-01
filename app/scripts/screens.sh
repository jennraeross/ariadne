#!/usr/bin/env bash
# Pixel gate for the egui 0.37 migration (and any later UI change).
#
#   screens.sh capture <dir>      run each scene and write <scene>.png into <dir>
#   screens.sh compare <golden> <dir>   compare a captured dir against goldens
#
# Scenes: library, editor, split-side, split-stack, present-console, settings.
# "present" is the presenter console viewport only: the audience window is a
# second viewport and is NOT captured (it needs a viewport-targeted screenshot).
# The import dialog is a native rfd picker, not egui, and is not captured either.
#
# The library is copied per run, so a capture never writes to the fixture.
# A missing golden fails loudly: this script never creates baselines silently.
set -euo pipefail

APP_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${ARIADNE_BIN:-$APP_DIR/target/debug/ariadne}"
LIB="${ARIADNE_LIB:-/tmp/opencode/ariadne-desk}"
THEME="${ARIADNE_THEME_STATE:-/tmp/opencode/omarchy-state-dark}"
FRAMES="${ARIADNE_SCREENSHOT_FRAMES:-120}"
W=1100
H=900

usage() {
  sed -n '2,14p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
  exit 2
}

# A fixed window and scale, a fresh library copy, and the dark theme fixture.
run_scene() {
  local out="$1"; shift
  local work
  work="$(mktemp -d)"
  cp -a "$LIB/data" "$work/data"
  cp -a "$LIB/config" "$work/config" 2>/dev/null || true
  python3 - "$work/data/ariadne/window.json" "$W" "$H" <<'PY'
import json, sys
path, w, h = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
try:
    doc = json.load(open(path))
except Exception:
    doc = {}
doc.update({"width": w, "height": h, "maximized": False, "x": None, "y": None, "ui_scale": 1.0})
json.dump(doc, open(path, "w"))
PY
  XDG_DATA_HOME="$work/data" \
  XDG_CONFIG_HOME="$work/config" \
  XDG_STATE_HOME="$THEME" \
  ARIADNE_SCREENSHOT_DETERMINISTIC=1 \
  ARIADNE_SCREENSHOT_FRAMES="$FRAMES" \
    "$@" "$BIN" --screenshot "$out" >/dev/null 2>&1 || {
      rm -rf "$work"
      echo "scene failed: $*" >&2
      return 1
    }
  rm -rf "$work"
  [ -s "$out" ] || { echo "no screenshot written: $out" >&2; return 1; }
}

capture() {
  local dir="$1"
  mkdir -p "$dir"
  run_scene "$dir/library.png"
  run_scene "$dir/editor.png"
  run_scene "$dir/settings.png"   env ARIADNE_SCREENSHOT_SETTINGS=Appearance
  run_scene "$dir/split-side.png"  env ARIADNE_SCREENSHOT_SPLIT=side
  run_scene "$dir/split-stack.png" env ARIADNE_SCREENSHOT_SPLIT=stack
  run_scene "$dir/present-console.png" env ARIADNE_SCREENSHOT_PRESENT=1
  echo "captured into $dir"
}

compare() {
  local golden="$1" dir="$2"
  local fail=0
  for name in library editor split-side split-stack present-console settings; do
    local a="$golden/$name.png" b="$dir/$name.png"
    if [ ! -f "$a" ]; then
      echo "missing golden: $a (this script never writes baselines)" >&2
      fail=1
      continue
    fi
    [ -f "$b" ] || { echo "missing capture: $b" >&2; fail=1; continue; }
    local ae total pct
    ae=$(magick compare -metric AE -fuzz 1% "$a" "$b" null: 2>&1 | tr -d '[:space:]' || true)
    total=$(magick identify -format "%[fx:w*h]" "$a")
    pct=$(python3 -c "print(100.0*${ae:-0}/$total)")
    printf '%-16s %8s px  %6.3f%%\n' "$name" "$ae" "$pct"
    if python3 -c "import sys; sys.exit(0 if $pct <= 0.1 else 1)"; then :; else
      magick compare -metric AE -fuzz 1% "$a" "$b" "$dir/$name.diff.png" 2>/dev/null || true
      echo "  ^ over 0.1%: $dir/$name.diff.png" >&2
      fail=1
    fi
  done
  return $fail
}

case "${1:-}" in
  capture) [ $# -eq 2 ] || usage; capture "$2" ;;
  compare) [ $# -eq 3 ] || usage; compare "$2" "$3" ;;
  *) usage ;;
esac
