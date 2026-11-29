#!/bin/bash
# Build meow-desktop and assemble a minimal .app bundle.
# The release build compiles GPUI from scratch once; later runs are incremental.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

cargo build --release --locked -p meow-desktop
cargo build --release --locked -p meow-service --bin meowctl

if [ -n "${MEOW_CORE_DIR:-}" ]; then
  CORE_DIR="$MEOW_CORE_DIR"
elif [ -x "$ROOT/vendor/core/meow" ] && [ -f "$ROOT/vendor/core/Country.mmdb" ]; then
  CORE_DIR="$ROOT/vendor/core"
elif [ -x "$ROOT/target/dev-core/meow" ] && [ -f "$ROOT/target/dev-core/Country.mmdb" ]; then
  CORE_DIR="$ROOT/target/dev-core"
else
  echo "缺少 core 资源：设置 MEOW_CORE_DIR、准备 vendor/core，或先运行 ./scripts/fetch-core.sh" >&2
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
  # --deep does not reliably sign loose executables under Resources.
  codesign --force --sign - "$APP/Contents/Resources/core/meow" >/dev/null 2>&1 || true
  codesign --force --sign - "$APP/Contents/Resources/core/meowctl" >/dev/null 2>&1 || true
  codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || \
    echo "warning: ad-hoc codesign failed; the app still runs locally" >&2
fi

echo "built $APP"
echo "open \"$APP\""
