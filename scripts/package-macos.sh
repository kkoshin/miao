#!/bin/bash
# Build meow-desktop and assemble a minimal .app bundle.
# The release build compiles GPUI from scratch once; later runs are incremental.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

cargo build --release --locked -p meow-desktop
cargo build --release --locked -p meow-service --bin meowctl

CORE_DIR="$ROOT/target/dev-core"
if [ ! -x "$CORE_DIR/meow" ] || [ ! -f "$CORE_DIR/Country.mmdb" ]; then
  echo "缺少 $CORE_DIR；先运行 ./scripts/fetch-core.sh" >&2
  exit 1
fi

APP="$ROOT/dist/meow-desktop.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/core"
cp "$ROOT/packaging/Info.plist" "$APP/Contents/Info.plist"
cp "$ROOT/target/release/meow-desktop" "$APP/Contents/MacOS/meow-desktop"
cp "$ROOT/assets/icons/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
cp "$CORE_DIR/meow" "$APP/Contents/Resources/core/meow"
cp "$CORE_DIR/Country.mmdb" "$APP/Contents/Resources/core/Country.mmdb"
cp "$ROOT/target/release/meowctl" "$APP/Contents/Resources/core/meowctl"
chmod 755 "$APP/Contents/Resources/core/meow" "$APP/Contents/Resources/core/meowctl"
chmod 644 "$APP/Contents/Resources/core/Country.mmdb"

if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || \
    echo "warning: ad-hoc codesign failed; the app still runs locally" >&2
fi

echo "built $APP"
echo "open \"$APP\""
