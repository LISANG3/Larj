#!/usr/bin/env bash
set -u

APP_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="$APP_DIR/target/debug/larj-rust"
LOG_DIR="$APP_DIR/logs"
RUN_LOG="$LOG_DIR/larj-hypr-popup.log"
FOCUS_GUARD_FILE="$LOG_DIR/hypr-follow-mouse.prev"
mkdir -p "$LOG_DIR"

log() {
  printf '%s %s\n' "$(date '+%F %T')" "$*" >>"$RUN_LOG"
}

if ! command -v hyprctl >/dev/null 2>&1; then
  log "hyprctl not found; running Larj without Hyprland placement"
  cd "$APP_DIR" && cargo run
  exit $?
fi

if [[ ! -x "$BIN" ]]; then
  log "debug binary missing; building"
  (cd "$APP_DIR" && cargo build --quiet) || exit $?
fi

if [[ -z "${WINIT_UNIX_BACKEND:-}" && -n "${DISPLAY:-}" ]]; then
  export WINIT_UNIX_BACKEND=x11
  log "using WINIT_UNIX_BACKEND=x11 for Hyprland popup"
fi

client_info() {
  hyprctl clients -j | python -c '
import json, sys
try:
    clients = json.load(sys.stdin)
except Exception:
    sys.exit(1)
for c in clients:
    if c.get("class") == "larj-rust" or c.get("title") == "Larj Rust":
        print(c.get("address", ""), str(bool(c.get("floating", False))).lower())
        sys.exit(0)
sys.exit(1)
'
}

position_for_cursor() {
  local width="$1"
  local height="$2"
  local cursor_json monitors_json
  cursor_json="$(hyprctl cursorpos -j)" || return 1
  monitors_json="$(hyprctl monitors -j)" || return 1
  CURSOR_JSON="$cursor_json" MONITORS_JSON="$monitors_json" python - "$width" "$height" <<'PY'
import json, os, sys

width = int(sys.argv[1])
height = int(sys.argv[2])
cursor = json.loads(os.environ["CURSOR_JSON"])
monitors = json.loads(os.environ["MONITORS_JSON"])
x = int(cursor["x"])
y = int(cursor["y"])
monitor = None
for item in monitors:
    mx, my = int(item["x"]), int(item["y"])
    mw, mh = int(item["width"]), int(item["height"])
    if mx <= x < mx + mw and my <= y < my + mh:
        monitor = (mx, my, mw, mh)
        break
if monitor is None:
    item = monitors[0]
    monitor = (int(item["x"]), int(item["y"]), int(item["width"]), int(item["height"]))
mx, my, mw, mh = monitor
margin = 18
px = max(mx + margin, min(x + margin, mx + mw - width - margin))
py = max(my + margin, min(y - height // 2, my + mh - height - margin))
print(px, py)
PY
}

clamp_int() {
  local value="$1"
  local min="$2"
  local max="$3"
  local fallback="$4"

  if [[ ! "$value" =~ ^[0-9]+$ ]]; then
    value="$fallback"
  fi
  if (( value < min )); then
    value="$min"
  elif (( value > max )); then
    value="$max"
  fi
  printf '%s\n' "$value"
}

read_launcher_layout() {
  local columns=5
  local rows=3
  if [[ -f "$APP_DIR/config/settings.toml" ]]; then
    read -r columns rows < <(awk -F'=' '
      BEGIN { section = ""; columns = 5; rows = 3 }
      /^\[/ { section = $0 }
      section == "[launcher]" && /^columns[[:space:]]*=/ {
        gsub(/[[:space:]]/, "", $2)
        columns = $2
      }
      section == "[launcher]" && /^rows[[:space:]]*=/ {
        gsub(/[[:space:]]/, "", $2)
        rows = $2
      }
      END { print columns, rows }
    ' "$APP_DIR/config/settings.toml")
  fi
  columns="$(clamp_int "$columns" 3 8 5)"
  rows="$(clamp_int "$rows" 1 6 3)"
  printf '%s %s\n' "$columns" "$rows"
}

launcher_window_size() {
  local columns="$1"
  local rows="$2"
  local width height

  columns="$(clamp_int "$columns" 3 8 5)"
  rows="$(clamp_int "$rows" 1 6 3)"
  width=$((29 + columns * 91 + (columns - 1) * 4))
  if (( width < 326 )); then
    width=326
  fi
  height=$((80 + rows * 76 + (rows - 1) * 6))
  printf '%s %s\n' "$width" "$height"
}

read_follow_mouse() {
  hyprctl getoption input:follow_mouse 2>/dev/null | awk -F': ' '/^int:/{print $2; exit}'
}

enable_focus_guard() {
  local current
  current="$(read_follow_mouse)"
  if [[ -z "$current" ]]; then
    log "could not read input:follow_mouse; focus guard disabled"
    return 0
  fi
  if [[ ! -f "$FOCUS_GUARD_FILE" ]]; then
    printf '%s\n' "$current" >"$FOCUS_GUARD_FILE"
  fi
  if [[ "$current" != "0" ]]; then
    hyprctl keyword input:follow_mouse 0 >/dev/null
    log "temporarily set input:follow_mouse 0 for click-to-close"
  fi
}

restore_focus_guard() {
  local previous
  if [[ ! -f "$FOCUS_GUARD_FILE" ]]; then
    return 0
  fi
  previous="$(cat "$FOCUS_GUARD_FILE")"
  if [[ -n "$previous" ]]; then
    hyprctl keyword input:follow_mouse "$previous" >/dev/null
    log "restored input:follow_mouse $previous"
  fi
  rm -f "$FOCUS_GUARD_FILE"
}

larj_client_exists() {
  local target_addr="$1"
  hyprctl clients -j | python - "$target_addr" <<'PY'
import json, sys

target = sys.argv[1]
try:
    clients = json.load(sys.stdin)
except Exception:
    sys.exit(1)
for c in clients:
    if c.get("address") == target:
        sys.exit(0)
sys.exit(1)
PY
}

restore_follow_mouse_when_gone() {
  local target_addr="$1"
  (
    for _ in $(seq 1 7200); do
      sleep 0.2
      if ! larj_client_exists "$target_addr"; then
        restore_focus_guard
        exit 0
      fi
    done
    restore_focus_guard
  ) &
}

launch_larj() {
  local width="$1"
  local height="$2"
  local pos_x pos_y launch_cmd

  launch_cmd="cd \"$APP_DIR\" && env WINIT_UNIX_BACKEND=${WINIT_UNIX_BACKEND:-x11} LARJ_SKIP_STARTUP_PLACEMENT=1 LARJ_CLOSE_ON_FOCUS_LOSS=1 \"$BIN\" >>\"$LOG_DIR/larj-rust.stdout.log\" 2>>\"$LOG_DIR/larj-rust.stderr.log\""
  if read -r pos_x pos_y < <(position_for_cursor "$width" "$height"); then
    if hyprctl dispatch exec "[float; size $width $height; move $pos_x $pos_y] $launch_cmd" >/dev/null; then
      log "launching Larj with pre-map rules at ${pos_x},${pos_y} size ${width}x${height}"
      return 0
    fi
    log "pre-map Hyprland exec failed; falling back to direct launch"
  fi

  log "launching Larj without pre-map rules"
  (
    cd "$APP_DIR" &&
      env WINIT_UNIX_BACKEND="${WINIT_UNIX_BACKEND:-x11}" LARJ_SKIP_STARTUP_PLACEMENT=1 LARJ_CLOSE_ON_FOCUS_LOSS=1 "$BIN" >>"$LOG_DIR/larj-rust.stdout.log" 2>>"$LOG_DIR/larj-rust.stderr.log"
  ) &
}

read -r columns rows < <(read_launcher_layout)
read -r width height < <(launcher_window_size "$columns" "$rows")

if info="$(client_info 2>/dev/null)"; then
  read -r addr floating <<<"$info"
  log "Larj already visible; closing address:$addr"
  hyprctl dispatch closewindow "address:$addr" >/dev/null
  restore_focus_guard
  exit 0
else
  enable_focus_guard
  launch_larj "$width" "$height"
  for _ in $(seq 1 80); do
    sleep 0.05
    if info="$(client_info 2>/dev/null)"; then
      read -r addr floating <<<"$info"
      break
    fi
  done
fi

if [[ "${addr:-}" == "" ]]; then
  log "Larj window not found after launch"
  restore_focus_guard
  exit 0
fi

hyprctl dispatch setfloating "address:$addr" >/dev/null
log "set floating for address:$addr"

if read -r pos_x pos_y < <(position_for_cursor "$width" "$height"); then
  hyprctl dispatch resizewindowpixel "exact $width $height,address:$addr" >/dev/null
  hyprctl dispatch movewindowpixel "exact $pos_x $pos_y,address:$addr" >/dev/null
  log "placed address:$addr at ${pos_x},${pos_y} size ${width}x${height}"
fi

hyprctl dispatch focuswindow "address:$addr" >/dev/null
log "focused address:$addr"
restore_follow_mouse_when_gone "$addr"
