#!/usr/bin/env bash
set -euo pipefail

# Shortcut target for Hyprland binds. The trigger daemon owns panel toggle logic.
APP_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RELEASE_TRIGGER="$APP_DIR/target/release/larj-trigger"
DEBUG_TRIGGER="$APP_DIR/target/debug/larj-trigger"

if [[ -x "$RELEASE_TRIGGER" ]]; then
  exec "$RELEASE_TRIGGER" toggle
fi

exec "$DEBUG_TRIGGER" toggle
