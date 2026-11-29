#!/bin/bash
# Stage the managed-core resources for `cargo run`.
# Production packaging copies the same files into Contents/Resources/core.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
HEADLESS_DIR="${MEOW_HEADLESS_DIR:-$ROOT/../meow-headless}"
DEST="$ROOT/target/dev-core"

for file in meow Country.mmdb; do
  if [ ! -f "$HEADLESS_DIR/$file" ]; then
    echo "缺少 $HEADLESS_DIR/$file（可用 MEOW_HEADLESS_DIR 指定目录）" >&2
    exit 1
  fi
done

cargo build --locked -p meow-service --bin meowctl

mkdir -p "$DEST"
install -m 755 "$HEADLESS_DIR/meow" "$DEST/meow"
install -m 644 "$HEADLESS_DIR/Country.mmdb" "$DEST/Country.mmdb"
install -m 755 "$ROOT/target/debug/meowctl" "$DEST/meowctl"

echo "staged $DEST"
