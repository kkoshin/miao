#!/bin/bash
# Build meow-desktop and assemble a minimal .app bundle.
# The release build compiles GPUI from scratch once; later runs are incremental.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

cargo build --release --locked -p meow-desktop

APP="$ROOT/dist/meow-desktop.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/packaging/Info.plist" "$APP/Contents/Info.plist"
cp "$ROOT/target/release/meow-desktop" "$APP/Contents/MacOS/meow-desktop"
cp "$ROOT/assets/icons/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"

if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || \
    echo "warning: ad-hoc codesign failed; the app still runs locally" >&2
fi

echo "built $APP"
echo "open \"$APP\""
