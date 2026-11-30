#!/bin/bash
# Build miao and assemble a minimal .app bundle.
# The release build compiles GPUI from scratch once; later runs are incremental.
#
# CI passes MIAO_BIN_DIR (prebuilt, possibly universal binaries), MIAO_VERSION
# and MIAO_BUILD_NUMBER so this script owns the bundle layout and signing.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

BIN_DIR="${MIAO_BIN_DIR:-$ROOT/target/release}"
if [ -z "${MIAO_BIN_DIR:-}" ]; then
  cargo build --release --locked -p miao-app
  cargo build --release --locked -p miao-service --bin miaoctl
fi

for binary in miao miaoctl; do
  if [ ! -x "$BIN_DIR/$binary" ]; then
    echo "缺少 $BIN_DIR/$binary：先构建，或用 MIAO_BIN_DIR 指定二进制目录" >&2
    exit 1
  fi
done

if [ -n "${MIAO_CORE_DIR:-}" ]; then
  CORE_DIR="$MIAO_CORE_DIR"
elif [ -x "$ROOT/vendor/core/meow" ] && [ -f "$ROOT/vendor/core/Country.mmdb" ]; then
  CORE_DIR="$ROOT/vendor/core"
elif [ -x "$ROOT/target/dev-core/meow" ] && [ -f "$ROOT/target/dev-core/Country.mmdb" ]; then
  CORE_DIR="$ROOT/target/dev-core"
else
  echo "缺少 core 资源：设置 MIAO_CORE_DIR、准备 vendor/core，或先运行 ./scripts/fetch-core.sh" >&2
  exit 1
fi

APP="$ROOT/dist/Miao.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/core"
cp "$ROOT/packaging/Info.plist" "$APP/Contents/Info.plist"
cp "$BIN_DIR/miao" "$APP/Contents/MacOS/miao"
cp "$ROOT/assets/icons/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
cp "$CORE_DIR/meow" "$APP/Contents/Resources/core/meow"
cp "$CORE_DIR/Country.mmdb" "$APP/Contents/Resources/core/Country.mmdb"
cp "$BIN_DIR/miaoctl" "$APP/Contents/Resources/core/miaoctl"
chmod 755 "$APP/Contents/MacOS/miao"
chmod 755 "$APP/Contents/Resources/core/meow" "$APP/Contents/Resources/core/miaoctl"
chmod 644 "$APP/Contents/Resources/core/Country.mmdb"

if [ -n "${MIAO_VERSION:-}" ]; then
  /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $MIAO_VERSION" \
    "$APP/Contents/Info.plist"
fi
if [ -n "${MIAO_BUILD_NUMBER:-}" ]; then
  /usr/libexec/PlistBuddy -c "Set :CFBundleVersion $MIAO_BUILD_NUMBER" \
    "$APP/Contents/Info.plist"
fi

if command -v codesign >/dev/null 2>&1; then
  # --deep does not reliably sign loose executables under Resources.
  codesign --force --sign - "$APP/Contents/Resources/core/meow" >/dev/null 2>&1 || true
  codesign --force --sign - "$APP/Contents/Resources/core/miaoctl" >/dev/null 2>&1 || true
  codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || \
    echo "warning: ad-hoc codesign failed; the app still runs locally" >&2
fi

echo "built $APP"
echo "open \"$APP\""
