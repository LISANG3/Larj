#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(uname -m)"
NAME="larj-rust-${VERSION}-linux-${ARCH}"
STAGE="dist/${NAME}"

cargo build --release

rm -rf "$STAGE"
mkdir -p "$STAGE/bin" "$STAGE/share/larj-rust" "$STAGE/share/applications"
install -m 0755 target/release/larj-rust "$STAGE/bin/larj-rust"
install -m 0755 target/release/larj-trigger "$STAGE/bin/larj-trigger"

cat > "$STAGE/share/larj-rust/settings.default.toml" <<'SETTINGS'
[window]
placement = "auto"
compositor_integration = "auto"

[search]
max_results = 50
provider_preference = "auto"
fd_roots = ["~"]
kind = "all"
include_hidden = true
match_file_name_only = false
exclude_dirs = ["node_modules", "target", ".git"]
include_extensions = []
exclude_extensions = []

[launcher]
columns = 5
rows = 3

[clipboard]
enabled = true
max_items = 30
auto_paste = true

[hotkey]
trigger_key = "xbutton2"
fallback_keys = ["ctrl+space"]
enabled = true

[autostart]
enabled = false
SETTINGS

cat > "$STAGE/share/applications/larj-trigger.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Larj Trigger
Exec=/usr/bin/larj-trigger
Hidden=true
X-GNOME-Autostart-enabled=false
DESKTOP

tar -C dist -czf "dist/${NAME}.tar.gz" "$NAME"
echo "dist/${NAME}.tar.gz"
