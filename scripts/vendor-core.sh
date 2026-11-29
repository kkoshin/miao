#!/bin/bash
# Preserve the core resources used by source builds. vendor/core is gitignored;
# run this once (or pass a source directory) so `make dev-core` stays usable.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SOURCE="${1:-$ROOT/target/dev-core}"
DEST="$ROOT/vendor/core"

for file in meow Country.mmdb; do
  if [ ! -f "$SOURCE/$file" ]; then
    echo "缺少 $SOURCE/$file" >&2
    exit 1
  fi
done

mkdir -p "$DEST"
install -m 755 "$SOURCE/meow" "$DEST/meow"
install -m 644 "$SOURCE/Country.mmdb" "$DEST/Country.mmdb"
echo "saved core resources to $DEST"
