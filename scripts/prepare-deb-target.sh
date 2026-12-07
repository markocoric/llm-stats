#!/usr/bin/env bash
# Remove stale cargo-deb artifacts when the builder image (glibc floor) changes.
set -euo pipefail

ARCH="${1:?usage: $0 <rust-target-triple> <builder-image-id>}"
BUILDER_ID="${2:?usage: $0 <rust-target-triple> <builder-image-id>}"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
STAMP_DIR="$ROOT/server/target/.deb-stamps"
STAMP="$STAMP_DIR/$ARCH"

mkdir -p "$STAMP_DIR"

if [[ -f "$STAMP" && "$(cat "$STAMP")" != "$BUILDER_ID" ]]; then
    echo "deb builder changed for $ARCH ($(cat "$STAMP") -> $BUILDER_ID); cleaning stale artifacts"
    rm -rf \
        "$ROOT/server/target/$ARCH/release" \
        "$ROOT/server/target/$ARCH/debian" \
        "$ROOT/server/target/$ARCH/deb-debug" \
        "$ROOT/server/target/$ARCH/debian-debug"
fi

printf '%s\n' "$BUILDER_ID" > "$STAMP"
