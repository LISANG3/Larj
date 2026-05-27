#!/usr/bin/env bash
set -euo pipefail

# Shortcut target for Hyprland binds. The trigger daemon owns panel toggle logic.
APP_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RELEASE_TRIGGER="$APP_DIR/target/release/larj-trigger"
DEBUG_TRIGGER="$APP_DIR/target/debug/larj-trigger"

if [[ -x "$RELEASE_TRIGGER" && (! -x "$DEBUG_TRIGGER" || "$RELEASE_TRIGGER" -nt "$DEBUG_TRIGGER") ]]; then
  TRIGGER="$RELEASE_TRIGGER"
else
  TRIGGER="$DEBUG_TRIGGER"
fi

cd "$APP_DIR"

wait_for_daemon() {
  for _ in {1..50}; do
    if "$TRIGGER" status >/dev/null 2>&1; then
      return 0
    fi
    sleep 0.05
  done
  return 1
}

ensure_daemon() {
  if "$TRIGGER" status >/dev/null 2>&1; then
    return 0
  fi

  nohup setsid "$TRIGGER" >/dev/null 2>&1 &
  disown
  wait_for_daemon
}

ensure_daemon
exec "$TRIGGER" toggle
