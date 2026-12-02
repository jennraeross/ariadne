#!/usr/bin/env bash
#
# Screenshot regression gate for the UI.
#
# The committed goldens are the CURRENT baseline (egui 0.37 since 8e798c7),
# not the 0.31 migration base. The trampoline below still knows how to build a
# 0.31 base, but after the migration merge `merge-base main HEAD` is HEAD, so
# it is historical only: the 0.31 images live in commit bcf2883 and are not
# enforceable by this gate.
#
# Scenes: library, sheets, editor, split-side, split-stack, present-console,
# settings-appearance.
#
# present-console is the presenter console (the "Ariadne" window) only. The
# audience window ("Present — ...") is a second viewport and is NOT captured;
# it is not part of the gate until there is a viewport-targeted capture.
#
# The Import manuscript dialog is the native rfd file picker, not egui, and is
# absent from the wasm build; it is deliberately not a scene.
#
# Wayland/Hyprland capture: eframe's own --screenshot path busy-repaints in
# screenshot mode, so a compositor capture starves. The gate instead launches
# the app in screenshot mode with ARIADNE_SCREENSHOT_IDLE=1 (the 0.31 base
# patch and the 0.37 branch both skip the per-frame repaint), waits for the
# "Ariadne" window, focuses it, and captures its tile with grim. It needs
# Hyprland (hyprctl) and grim.
#
# Every run copies the fixture library into a temporary XDG_DATA_HOME, so the
# fixture is never written to. `check` requires a complete golden set (PNGs and
# a manifest) and never creates a golden or the golden directory; a missing
# golden is an error. `capture` is the only writer.
#
# The window request is 1400x900, but the WM tiles the window; the actual
# captured size is recorded in golden/manifest.json. `check` compares against
# that size and stops with "re-capture" if the layout changed, rather than
# asking you to chase pixel diffs. Run capture and check in the same layout.
#
# This opens and focuses Ariadne windows in the current layout. Prefer an
# otherwise empty workspace so the tile size is stable and your layout is not
# rearranged.
#
# Usage:
#   scripts/screens.sh trampoline    # build the 0.31 base + its hooks, capture goldens
#   scripts/screens.sh check         # run the current binary and compare to goldens
#   scripts/screens.sh capture       # (re)write goldens from the current binary
#   scripts/screens.sh run           # write PNGs to checks/screens/run, no compare
#
# Options:
#   --binary PATH     binary to run (default: app/target/release/ariadne, then debug)
#   --scene NAME      only this scene (repeatable)
#   --out DIR         output directory for `run`
#
# Environment:
#   ARIADNE_SCREEN_BIN           default binary
#   ARIADNE_SCREEN_LIBRARY       fixture root or its data directory
#                                (default /tmp/opencode/ariadne-desk)
#   ARIADNE_SCREEN_STATE         Omarchy state fixture
#                                (default /tmp/opencode/omarchy-state-dark)
#   ARIADNE_SCREEN_GOLDEN        golden directory (default scripts/screens/golden)
#   ARIADNE_SCREEN_BASE          git ref for the trampoline
#                                (default: git merge-base main HEAD)
#   ARIADNE_SCREEN_THRESHOLD_PCT allowed differing pixels, percent (default 0.1)
#   ARIADNE_SCREEN_SETTLE        seconds for the window to settle (default 4)
#   ARIADNE_SCREEN_WINDOW_WAIT   seconds to wait for the window (default 20)
#   ARIADNE_SCREEN_GRIM_TIMEOUT  seconds for grim (default 20)
#   ARIADNE_SCREEN_WORK          base worktree/target directory
#                                (default $XDG_CACHE_HOME/ariadne-screens)
#   ARIADNE_SCREEN_WORKSPACE     empty workspace the gate uses (default 99)
#
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
SCRIPT_DIR="$ROOT/scripts/screens"
GOLDEN_DIR="${ARIADNE_SCREEN_GOLDEN:-$SCRIPT_DIR/golden}"
FIXTURE="${ARIADNE_SCREEN_LIBRARY:-/tmp/opencode/ariadne-desk}"
STATE="${ARIADNE_SCREEN_STATE:-/tmp/opencode/omarchy-state-dark}"
THRESHOLD_PCT="${ARIADNE_SCREEN_THRESHOLD_PCT:-0.1}"
SETTLE="${ARIADNE_SCREEN_SETTLE:-4}"
WINDOW_WAIT="${ARIADNE_SCREEN_WINDOW_WAIT:-20}"
GRIM_TIMEOUT="${ARIADNE_SCREEN_GRIM_TIMEOUT:-20}"
# The app is in screenshot mode (so it skips update checks and window writes),
# but its own screenshot request must never fire; grim takes the picture.
LIVE_FRAMES=1000000
# A dedicated workspace keeps the tile size stable and the user's layout
# untouched. It must be empty; pick another with ARIADNE_SCREEN_WORKSPACE.
GATE_WORKSPACE="${ARIADNE_SCREEN_WORKSPACE:-99}"
# The base worktree and its target are big; /tmp is often a small tmpfs.
WORK_ROOT="${ARIADNE_SCREEN_WORK:-${XDG_CACHE_HOME:-$HOME/.cache}/ariadne-screens}"

MODE="check"
LAYOUT_CHANGED=0
BIN="${ARIADNE_SCREEN_BIN:-}"
BIN_EXPLICIT=0
[ -n "$BIN" ] && BIN_EXPLICIT=1
OUT=""
ONLY=()

APP_PID=""
GATE_WORKSPACE_ACTIVE=0
NOTIFY_DND_WAS=""
ORIG_WORKSPACE_ID=""
ORIG_POINTER_X=""
ORIG_POINTER_Y=""
ORIG_WINDOW=""
CLEANUP_WORKTREE=""
CLEANUP_WORKTREE_PARENT=""
RUN_ROOT=""

SCENES=(library sheets editor split-side split-stack present-console settings-appearance)

die() {
  printf 'screens: %s\n' "$*" >&2
  exit 1
}

usage() {
  awk 'NR > 1 && /^set -euo/ { exit } NR > 1 { sub(/^# ?/, ""); print }' "$0"
}

cleanup() {
  if [ -n "${APP_PID:-}" ]; then
    kill "$APP_PID" 2>/dev/null || true
    sleep 0.2
    kill -9 "$APP_PID" 2>/dev/null || true
  fi
  if [ -n "${CLEANUP_WORKTREE:-}" ]; then
    git -C "$ROOT" worktree remove --force "$CLEANUP_WORKTREE" >/dev/null 2>&1 || true
    rm -rf "${CLEANUP_WORKTREE_PARENT:-}"
  fi
  if [ "$GATE_WORKSPACE_ACTIVE" -eq 1 ] && [ -n "${ORIG_WORKSPACE_ID:-}" ] && [ "$ORIG_WORKSPACE_ID" != "$GATE_WORKSPACE" ]; then
    hyprctl dispatch "hl.dsp.focus({ workspace = $ORIG_WORKSPACE_ID })" >/dev/null 2>&1 || true
  fi
  if [ -n "${ORIG_WINDOW:-}" ]; then
    hyprctl dispatch "hl.dsp.focus({ window = \"address:$ORIG_WINDOW\" })" >/dev/null 2>&1 || true
  fi
  if [ "$NOTIFY_DND_WAS" = "off" ]; then
    omarchy-shell notifications setDnd off >/dev/null 2>&1 || true
  fi
  if [ -n "${ORIG_POINTER_X:-}" ] && [ -n "${ORIG_POINTER_Y:-}" ]; then
    hyprctl dispatch "hl.dsp.cursor.move({ x = $ORIG_POINTER_X, y = $ORIG_POINTER_Y })" >/dev/null 2>&1 || true
  fi
  if [ -n "${RUN_ROOT:-}" ]; then
    rm -rf "$RUN_ROOT"
  fi
}

resolve_fixtures() {
  if [ -f "$FIXTURE/ariadne/library.json" ]; then
    SRC_DATA="$FIXTURE"
  elif [ -f "$FIXTURE/data/ariadne/library.json" ]; then
    SRC_DATA="$FIXTURE/data"
  else
    die "no fixture library under $FIXTURE (expected ariadne/library.json or data/ariadne/library.json)"
  fi
  if [ ! -f "$STATE/omarchy/current/theme/colors.toml" ]; then
    die "no Omarchy theme at $STATE/omarchy/current/theme/colors.toml"
  fi
}

find_bin() {
  if [ -n "$BIN" ]; then
    [ -x "$BIN" ] || die "binary is not executable: $BIN"
    return
  fi
  for candidate in "$ROOT/app/target/release/ariadne" "$ROOT/app/target/debug/ariadne"; do
    if [ -x "$candidate" ]; then
      BIN="$candidate"
      for source in "$ROOT/app/src/main.rs" "$ROOT/app/Cargo.toml"; do
        if [ "$source" -nt "$BIN" ]; then
          die "$BIN is older than $source; rebuild it (cargo build --release in app/) or pass --binary PATH"
        fi
      done
      return
    fi
  done
  die "no ariadne binary; build one (cargo build --release in app/) or pass --binary PATH"
}

enter_gate_workspace() {
  local current windows
  current=$(hyprctl activeworkspace -j 2>/dev/null | python3 -c 'import json,sys; print(json.load(sys.stdin).get("id", ""))' 2>/dev/null || true)
  if [ "$current" = "$GATE_WORKSPACE" ]; then
    GATE_WORKSPACE_ACTIVE=1
    return
  fi
  windows=$(hyprctl workspaces -j 2>/dev/null | python3 -c "
import json,sys
for w in json.load(sys.stdin):
    if str(w.get('id')) == '$GATE_WORKSPACE':
        print(w.get('windows', 0))
        break
" 2>/dev/null || true)
  if [ -n "$windows" ] && [ "$windows" -gt 0 ]; then
    die "workspace $GATE_WORKSPACE already has $windows window(s); set ARIADNE_SCREEN_WORKSPACE to an empty workspace"
  fi
  hyprctl dispatch "hl.dsp.focus({ workspace = $GATE_WORKSPACE })" >/dev/null 2>&1 || die "could not switch to workspace $GATE_WORKSPACE"
  sleep 0.4
  GATE_WORKSPACE_ACTIVE=1
  # Desktop popups (the agent's "finished" cards, in particular) are layer
  # surfaces over the window and would land in the capture. Silence new ones
  # while the gate runs and restore the user's state after.
  if command -v omarchy-shell >/dev/null 2>&1; then
    local dnd
    dnd=$(omarchy-shell notifications isDnd 2>/dev/null || true)
    if [ "$dnd" = "off" ]; then
      omarchy-shell notifications setDnd on >/dev/null 2>&1 || true
      NOTIFY_DND_WAS="off"
    fi
  fi
}

prepare_run() {
  local scene=$1
  local run="$RUN_ROOT/$scene"
  local data="$run/data"
  mkdir -p "$run"
  cp -a "$SRC_DATA" "$data"
  cat > "$data/ariadne/window.json" <<'EOF'
{
  "width": 1400.0,
  "height": 900.0,
  "x": null,
  "y": null,
  "maximized": false,
  "ui_scale": 1.0,
  "scroll_speed": 1.75
}
EOF
  python3 "$SCRIPT_DIR/prepare.py" "$data/ariadne/library.json" "$scene"
  printf '%s\n' "$data"
}

scene_env() {
  local scene=$1 data=$2
  SCENE_ENV=(
    "XDG_DATA_HOME=$data"
    "XDG_STATE_HOME=$STATE"
    "ARIADNE_SCREENSHOT_DETERMINISTIC=1"
    "ARIADNE_SCREENSHOT_IDLE=1"
    "ARIADNE_SCREENSHOT_FRAMES=$LIVE_FRAMES"
    "RUST_BACKTRACE=1"
    "WINIT_X11_SCALE_FACTOR=1"
  )
  case "$scene" in
    split-side) SCENE_ENV+=("ARIADNE_SCREENSHOT_SPLIT=side") ;;
    split-stack) SCENE_ENV+=("ARIADNE_SCREENSHOT_SPLIT=stack") ;;
    present-console) SCENE_ENV+=("ARIADNE_SCREENSHOT_PRESENT=1") ;;
    settings-appearance) SCENE_ENV+=("ARIADNE_SCREENSHOT_SETTINGS=appearance") ;;
  esac
}

stop_app() {
  if [ -n "${APP_PID:-}" ]; then
    kill "$APP_PID" 2>/dev/null || true
    local _i
    for _i in 1 2 3 4 5 6 7 8 9 10; do
      kill -0 "$APP_PID" 2>/dev/null || break
      sleep 0.1
    done
    kill -9 "$APP_PID" 2>/dev/null || true
    wait "$APP_PID" 2>/dev/null || true
    APP_PID=""
  fi
}

run_scene() {
  local scene=$1 out=$2
  local data log png unused window x y w h addr i
  data=$(prepare_run "$scene") || return 1
  scene_env "$scene" "$data"
  log="$LOG_DIR/$scene.log"
  png="$out/$scene.png"
  unused="$RUN_ROOT/$scene/unused.png"
  rm -f "$png"
  mkdir -p "$(dirname "$png")"
  env "${SCENE_ENV[@]}" "$BIN" --screenshot "$unused" >"$log" 2>&1 &
  APP_PID=$!
  window=""
  for ((i = 0; i < WINDOW_WAIT * 10; i++)); do
    window=$(python3 "$SCRIPT_DIR/window.py" Ariadne 2>/dev/null || true)
    [ -n "$window" ] && break
    if ! kill -0 "$APP_PID" 2>/dev/null; then
      printf 'screens: %s exited before its window appeared; see %s\n' "$scene" "$log" >&2
      tail -20 "$log" >&2 || true
      stop_app
      return 1
    fi
    sleep 0.1
  done
  if [ -z "$window" ]; then
    printf 'screens: %s did not open an Ariadne window within %ss; see %s\n' "$scene" "$WINDOW_WAIT" "$log" >&2
    stop_app
    return 1
  fi
  sleep "$SETTLE"
  window=$(python3 "$SCRIPT_DIR/window.py" Ariadne 2>/dev/null || true)
  if [ -z "$window" ]; then
    printf 'screens: %s lost its Ariadne window; see %s\n' "$scene" "$log" >&2
    stop_app
    return 1
  fi
  read -r x y w h addr <<<"$window"
  hyprctl dispatch "hl.dsp.focus({ window = \"address:$addr\" })" >/dev/null 2>&1 || true
  sleep 0.3
  # Park the pointer outside the window: hover highlights and tooltips
  # otherwise make the capture depend on where the user left the mouse.
  local mon_w mon_h px py
  read -r mon_w mon_h <<<"$(hyprctl monitors -j 2>/dev/null | python3 -c 'import json,sys; m=json.load(sys.stdin)[0]; print(m["width"], m["height"])' 2>/dev/null || true)"
  [ -n "${mon_w:-}" ] || mon_w=1920
  [ -n "${mon_h:-}" ] || mon_h=1080
  px=$((x + w + 40))
  py=$((y + 40))
  if [ "$px" -ge "$mon_w" ] || [ "$py" -ge "$mon_h" ]; then
    px=$((mon_w - 40))
    py=$((mon_h - 40))
  fi
  if [ "$px" -ge "$x" ] && [ "$px" -lt "$((x + w))" ] && [ "$py" -ge "$y" ] && [ "$py" -lt "$((y + h))" ]; then
    px=1
    py=1
  fi
  hyprctl dispatch "hl.dsp.cursor.move({ x = $px, y = $py })" >/dev/null 2>&1 || true
  sleep 0.6
  window=$(python3 "$SCRIPT_DIR/window.py" Ariadne 2>/dev/null || true)
  if [ -z "$window" ]; then
    printf 'screens: %s lost its Ariadne window after focus; see %s\n' "$scene" "$log" >&2
    stop_app
    return 1
  fi
  read -r x y w h addr <<<"$window"
  if ! timeout "$GRIM_TIMEOUT" grim -g "$x,$y ${w}x${h}" "$png" >>"$log" 2>&1; then
    printf 'screens: grim failed for %s; see %s\n' "$scene" "$log" >&2
    tail -20 "$log" >&2 || true
    stop_app
    return 1
  fi
  stop_app
  if [ ! -s "$png" ]; then
    printf 'screens: %s produced no screenshot; see %s\n' "$scene" "$log" >&2
    return 1
  fi
}

compare_scene() {
  local scene=$1 golden current gw gh cw ch ew eh metric pct
  golden="$GOLDEN_DIR/$scene.png"
  current="$OUT/$scene.png"
  ew="${EXPECT_W[$scene]:-}"
  eh="${EXPECT_H[$scene]:-}"
  [ -n "$ew" ] && [ -n "$eh" ] || die "manifest has no size for $scene; re-capture"
  read -r cw ch <<<"$(magick identify -format '%w %h' "$current")"
  if [ "$ew $eh" != "$cw $ch" ]; then
    LAYOUT_CHANGED=1
    printf 'LAYOUT %-20s golden %sx%s, now %sx%s — re-capture (scripts/screens.sh capture)\n' \
      "$scene" "$ew" "$eh" "$cw" "$ch" >&2
    return 3
  fi
  read -r gw gh <<<"$(magick identify -format '%w %h' "$golden")"
  metric=$(magick compare -metric AE -fuzz 1% "$golden" "$current" "$DIFF_DIR/$scene.png" 2>&1 >/dev/null || true)
  # ImageMagick prints e.g. "4613.44(0.00239584)": the count, then the ratio.
  metric=$(printf '%s' "$metric" | tr -d '[:space:]' | sed -E 's/^([0-9]+(\.[0-9]+)?).*/\1/')
  case "$metric" in
    ''|*[!0-9.]*)
      printf 'FAIL %-20s could not compare\n' "$scene" >&2
      return 1
      ;;
  esac
  pct=$(awk -v n="$metric" -v total="$((gw * gh))" 'BEGIN { printf "%.4f", (total > 0 ? 100 * n / total : 0) }')
  if awk -v p="$pct" -v t="$THRESHOLD_PCT" 'BEGIN { exit !(p <= t) }'; then
    printf 'ok   %-20s %s px (%s%%)  diff: %s\n' "$scene" "$metric" "$pct" "$DIFF_DIR/$scene.png"
    rm -f "$DIFF_DIR/$scene.png"
    return 0
  fi
  printf 'FAIL %-20s %s px (%s%%) exceeds %s%%  diff: %s\n' \
    "$scene" "$metric" "$pct" "$THRESHOLD_PCT" "$DIFF_DIR/$scene.png" >&2
  return 1
}

selected_scenes() {
  if [ ${#ONLY[@]} -eq 0 ]; then
    printf '%s\n' "${SCENES[@]}"
  else
    printf '%s\n' "${ONLY[@]}"
  fi
}

cmd_check() {
  local scene failures=0 manifest_lines
  declare -A EXPECT_W=()
  declare -A EXPECT_H=()
  # Preflight the whole golden set before running anything. This path must
  # never create the golden directory or a golden: if the set was never
  # captured/committed, stop with instructions.
  if ! manifest_lines=$(python3 "$SCRIPT_DIR/manifest.py" check "$GOLDEN_DIR" $(selected_scenes)); then
    exit 2
  fi
  while read -r scene w h; do
    EXPECT_W[$scene]=$w
    EXPECT_H[$scene]=$h
  done <<<"$manifest_lines"
  while IFS= read -r scene; do
    if run_scene "$scene" "$OUT" && compare_scene "$scene"; then
      :
    else
      failures=$((failures + 1))
    fi
  done < <(selected_scenes)
  if [ "$LAYOUT_CHANGED" -eq 1 ]; then
    printf 'screens: the window layout changed; re-capture the goldens (scripts/screens.sh capture)\n' >&2
    exit 3
  fi
  if [ "$failures" -ne 0 ]; then
    printf 'screens: %s scene(s) failed\n' "$failures" >&2
    exit 1
  fi
  printf 'screens: all scenes match\n'
}

cmd_capture() {
  local scene w h
  mkdir -p "$GOLDEN_DIR"
  if compgen -G "$GOLDEN_DIR/*.png" >/dev/null; then
    printf 'screens: replacing existing goldens in %s\n' "$GOLDEN_DIR" >&2
  fi
  if [ ${#ONLY[@]} -eq 0 ]; then
    python3 "$SCRIPT_DIR/manifest.py" reset "$GOLDEN_DIR"
  fi
  while IFS= read -r scene; do
    run_scene "$scene" "$GOLDEN_DIR"
    read -r w h <<<"$(magick identify -format '%w %h' "$GOLDEN_DIR/$scene.png")"
    python3 "$SCRIPT_DIR/manifest.py" write "$GOLDEN_DIR" "$scene" "$w" "$h"
    printf 'wrote %s (%sx%s)\n' "$GOLDEN_DIR/$scene.png" "$w" "$h"
  done < <(selected_scenes)
}

cmd_run() {
  local scene
  while IFS= read -r scene; do
    run_scene "$scene" "$OUT"
    printf 'wrote %s\n' "$OUT/$scene.png"
  done < <(selected_scenes)
}

cmd_trampoline() {
  local base wt_parent wt
  base="${ARIADNE_SCREEN_BASE:-$(git -C "$ROOT" merge-base main HEAD)}"
  [ -f "$SCRIPT_DIR/main-hooks.patch" ] || die "missing $SCRIPT_DIR/main-hooks.patch"
  mkdir -p "$WORK_ROOT"
  wt_parent=$(mktemp -d "$WORK_ROOT/base.XXXXXX")
  wt="$wt_parent/base"
  CLEANUP_WORKTREE_PARENT="$wt_parent"
  CLEANUP_WORKTREE="$wt"
  printf 'screens: preparing 0.31 base %s in %s\n' "$base" "$wt"
  git -C "$ROOT" worktree add --detach "$wt" "$base"
  git -C "$wt" apply "$SCRIPT_DIR/main-hooks.patch"
  (cd "$wt/app" && cargo build --release --locked)
  "$0" capture --binary "$wt/app/target/release/ariadne"
}

while (($#)); do
  case "$1" in
    check|capture|run|trampoline) MODE="$1" ;;
    --binary)
      [ $# -ge 2 ] || die "--binary needs a path"
      BIN="$2"
      BIN_EXPLICIT=1
      shift
      ;;
    --scene)
      [ $# -ge 2 ] || die "--scene needs a name"
      ONLY+=("$2")
      shift
      ;;
    --out)
      [ $# -ge 2 ] || die "--out needs a directory"
      OUT="$2"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "unknown argument: $1"
      ;;
  esac
  shift
done

command -v python3 >/dev/null || die "python3 is required"
command -v magick >/dev/null || die "ImageMagick (magick) is required"
command -v hyprctl >/dev/null || die "Hyprland (hyprctl) is required"
command -v grim >/dev/null || die "grim is required for the compositor capture"
command -v timeout >/dev/null || die "timeout is required"

resolve_fixtures
RUN_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/ariadne-screens.XXXXXX")
LOG_DIR="$ROOT/checks/screens/logs"
DIFF_DIR="$ROOT/checks/screens/diff"
mkdir -p "$LOG_DIR" "$DIFF_DIR"
ORIG_WORKSPACE_ID=$(hyprctl activeworkspace -j 2>/dev/null | python3 -c 'import json,sys; print(json.load(sys.stdin).get("id", ""))' 2>/dev/null || true)
ORIG_POINTER=$(hyprctl cursorpos 2>/dev/null || true)
if [[ "$ORIG_POINTER" =~ ^(-?[0-9]+),[[:space:]]*(-?[0-9]+)$ ]]; then
  ORIG_POINTER_X="${BASH_REMATCH[1]}"
  ORIG_POINTER_Y="${BASH_REMATCH[2]}"
fi
ORIG_WINDOW=$(hyprctl activewindow -j 2>/dev/null | python3 -c 'import json,sys; print(json.load(sys.stdin).get("address", ""))' 2>/dev/null || true)
trap cleanup EXIT
if [ "$MODE" != "trampoline" ]; then
  enter_gate_workspace
fi
if [ -z "$OUT" ]; then
  case "$MODE" in
    capture) OUT="$GOLDEN_DIR" ;;
    run) OUT="$ROOT/checks/screens/run" ;;
    *) OUT="$ROOT/checks/screens/current" ;;
  esac
fi
mkdir -p "$OUT"

case "$MODE" in
  check)
    find_bin
    cmd_check
    ;;
  capture)
    find_bin
    cmd_capture
    ;;
  run)
    find_bin
    cmd_run
    ;;
  trampoline)
    cmd_trampoline
    ;;
esac
