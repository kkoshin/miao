#!/bin/bash
# Stage the managed-core resources for `cargo run`.
# Production packaging copies the same files into Contents/Resources/core.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
if [ -n "${MIAO_CORE_DIR:-}" ]; then
  SOURCE="$MIAO_CORE_DIR"
elif [ -f "$ROOT/vendor/core/meow" ] && [ -f "$ROOT/vendor/core/Country.mmdb" ]; then
  SOURCE="$ROOT/vendor/core"
else
  echo "缺少 core 资源：设置 MIAO_CORE_DIR，或先运行 ./scripts/vendor-core.sh <source-dir>" >&2
  exit 1
fi
DEST="$ROOT/target/dev-core"

for file in meow Country.mmdb; do
  if [ ! -f "$SOURCE/$file" ]; then
    echo "缺少 $SOURCE/$file" >&2
    echo "先运行 ./scripts/vendor-core.sh 保存内核，或用 MIAO_CORE_DIR 指定目录" >&2
    exit 1
  fi
done

cargo build --locked -p miao-service --bin miaoctl

mkdir -p "$DEST"
install -m 755 "$SOURCE/meow" "$DEST/meow"
install -m 644 "$SOURCE/Country.mmdb" "$DEST/Country.mmdb"
install -m 755 "$ROOT/target/debug/miaoctl" "$DEST/miaoctl"

echo "staged $DEST (core source: $SOURCE)"
