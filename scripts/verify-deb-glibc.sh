#!/usr/bin/env bash
# Fail if a generated .deb requires a newer glibc than DEB_GLIBC_MAX.
# Skipped automatically on macOS where dpkg-deb is unavailable.
set -euo pipefail

MAX="${DEB_GLIBC_MAX:-2.35}"

if ! command -v dpkg-deb >/dev/null 2>&1; then
    echo "verify-deb-glibc: dpkg-deb not available; skipping (run inside Docker or Linux)" >&2
    exit 0
fi

if [ "$#" -eq 0 ]; then
    echo "verify-deb-glibc: no .deb files supplied" >&2
    exit 0
fi

status=0

for deb in "$@"; do
    if [ ! -f "$deb" ]; then
        echo "verify-deb-glibc: missing $deb" >&2
        status=1
        continue
    fi

    depends="$(dpkg-deb -f "$deb" Depends 2>/dev/null || true)"
    glibc="$(
        printf '%s\n' "$depends" \
            | tr ',' '\n' \
            | sed -n 's/.*libc6 (>= \([0-9.]*\)).*/\1/p' \
            | sort -V \
            | tail -n1
    )"

    echo "== $(basename "$deb")"
    if [ -z "$glibc" ]; then
        echo "   no libc6 minimum found"
        continue
    fi

    echo "   libc6 >= $glibc (allowed max $MAX)"
    if [ "$(printf '%s\n%s\n' "$MAX" "$glibc" | sort -V | tail -n1)" != "$MAX" ]; then
        echo "   ERROR: glibc requirement exceeds $MAX" >&2
        status=1
    fi
done

exit "$status"
