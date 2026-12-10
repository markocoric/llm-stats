#!/usr/bin/env bash
# End-to-end smoke test of the Android debug build against a live llm-stats server.
#
#   ./scripts/android-device-smoke.sh                      # local server via adb reverse
#   ./scripts/android-device-smoke.sh --url https://stats.example.com
#   ./scripts/android-device-smoke.sh --url http://192.168.1.20:8080 --allow-http
#
# The token is never printed and never a command-line argument (it would land in the
# process list). It is passed through an intent extra into the app's own debug-only
# configuration path, which is why no screen coordinates or IME assumptions are
# involved.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PKG=com.llmstats.android
MAIN="$PKG/.ui.MainActivity"
SERVER_URL=""
TOKEN_FILE="$ROOT/.env"
ALLOW_HTTP=0
FRESH=0
BADGE_MODE=""
PREFERRED_ACCOUNT=""
SERIAL="${ANDROID_SERIAL:-}"

while [ $# -gt 0 ]; do
    case "$1" in
        --url) SERVER_URL="${2:?--url needs a value}"; shift 2 ;;
        --token-file) TOKEN_FILE="${2:?}"; shift 2 ;;
        --allow-http) ALLOW_HTTP=1; shift ;;
        --serial) SERIAL="${2:?}"; shift 2 ;;
        --mode) BADGE_MODE="${2:?}"; shift 2 ;;
        --account) PREFERRED_ACCOUNT="${2:?}"; shift 2 ;;
        --fresh) FRESH=1; shift ;;
        -h|--help) sed -n '2,10p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

log() { printf '==> %s\n' "$*"; }
fail() { echo "error: $*" >&2; exit 1; }

ADB="${ADB:-}"
if [ -z "$ADB" ]; then
    for candidate in "$HOME/Library/Android/sdk/platform-tools/adb" "$(command -v adb 2>/dev/null || true)"; do
        [ -n "$candidate" ] && [ -x "$candidate" ] && ADB="$candidate" && break
    done
fi
[ -n "$ADB" ] || fail "adb not found; set ADB=/path/to/adb"

# Target one device explicitly when more than one is attached (a running emulator
# plus a phone otherwise makes every adb call fail with "more than one device").
count=$("$ADB" devices | tail -n +2 | grep -c "[[:space:]]device$" || true)
if [ -z "$SERIAL" ] && [ "$count" -gt 1 ]; then
    "$ADB" devices -l | sed -n '2,$p' >&2
    fail "$count devices attached; pass --serial <id> or set ANDROID_SERIAL"
fi
if [ -n "$SERIAL" ]; then
    ADB="$ADB -s $SERIAL"
    log "targeting $SERIAL"
fi

"$ADB" get-state >/dev/null 2>&1 || fail "no device authorized (check 'adb devices' and the on-screen RSA prompt)"

APK="$ROOT/android/app/build/outputs/apk/debug/app-debug.apk"
[ -f "$APK" ] || fail "no debug APK; run: make android-build"

if [ -z "$SERVER_URL" ]; then
    SERVER_URL="http://127.0.0.1:8080"
    log "no --url: using $SERVER_URL through adb reverse"
    "$ADB" reverse tcp:8080 tcp:8080 >/dev/null
fi

case "$SERVER_URL" in
    https://*) : ;;
    http://*)
        [ "$ALLOW_HTTP" = "1" ] || log "note: cleartext $SERVER_URL works only in a DEBUG build"
        ;;
    *) fail "--url must start with http:// or https://" ;;
esac

# Read the token without ever echoing it.
[ -f "$TOKEN_FILE" ] || fail "token file not found: $TOKEN_FILE"
TOKEN=$(sed -n 's/^CLIENT_API_TOKEN=\(.*\)$/\1/p' "$TOKEN_FILE" | head -n1)
if [ -z "$TOKEN" ]; then
    TOKEN=$(cat "$TOKEN_FILE" | head -n1 | tr -d '[:space:]')
fi
[ ${#TOKEN} -ge 16 ] || fail "token shorter than 16 characters (got ${#TOKEN})"
log "token loaded from $TOKEN_FILE (${#TOKEN} chars, value not printed)"

if [ "$FRESH" = "1" ]; then
    log "fresh install: clearing app data (baseline-alert and pin state)"
    "$ADB" shell pm clear $PKG >/dev/null 2>&1 || true
fi

log "installing debug APK"
# Two OEM constraints here:
#  - No `-g`: Xiaomi/HyperOS rejects grant-all-at-install with a SecurityException
#    unless the shell holds INSTALL_GRANT_RUNTIME_PERMISSIONS.
#  - `adb install -r` leaves installerPackageName=null, and HyperOS then treats
#    the app's widget as "not downloaded" -- a green Android robot with a download
#    button instead of the real RemoteViews. Use `pm install -i` with a real
#    installer package so the launcher will render the widget.
installer="${APK_INSTALLER:-}"
if [ -z "$installer" ]; then
    for candidate in com.miui.global.packageinstaller com.android.vending \
                     com.google.android.packageinstaller com.android.shell; do
        if "$ADB" shell pm path "$candidate" >/dev/null 2>&1; then
            installer=$candidate
            break
        fi
    done
fi
if [ -n "$installer" ]; then
    "$ADB" push "$APK" /data/local/tmp/llm-stats-debug.apk >/dev/null
    "$ADB" shell pm install -r -i "$installer" \
        /data/local/tmp/llm-stats-debug.apk >/dev/null
    log "installer set to $installer (required by HyperOS for widgets)"
else
    "$ADB" install -r "$APK" >/dev/null
fi

log "granting POST_NOTIFICATIONS"
grant_out=$("$ADB" shell pm grant $PKG android.permission.POST_NOTIFICATIONS 2>&1 | tr -d '\r' || true)
if [ -n "$grant_out" ]; then
    # An OEM refusing the grant must not be silent: without it the badge never
    # appears, which would look like an app bug rather than a device policy.
    printf '    %s\n' "$grant_out"
    log "grant failed — enable notifications for llm-stats manually: Settings > Apps > llm-stats > Notifications"
fi

log "seeding configuration and launching"
"$ADB" shell am force-stop $PKG
# Quotes survive the shell-on-device boundary; the extras never appear in logs.
start_cmd="am start -n $MAIN --es com.llmstats.android.extra.DEBUG_SERVER_URL $SERVER_URL --es com.llmstats.android.extra.DEBUG_TOKEN $TOKEN"
if [ -n "$BADGE_MODE" ]; then
    start_cmd="$start_cmd --es com.llmstats.android.extra.DEBUG_BADGE_MODE $BADGE_MODE"
fi
if [ -n "$PREFERRED_ACCOUNT" ]; then
    start_cmd="$start_cmd --es com.llmstats.android.extra.DEBUG_PREFERRED_ACCOUNT $PREFERRED_ACCOUNT"
fi
"$ADB" shell "$start_cmd" >/dev/null
sleep 6

log "server response the app should be showing"
curl -fsS -m 8 -H "authorization: Bearer $TOKEN" "$SERVER_URL/api/v1/summary" \
    | python3 -c "
import json,sys
d=json.load(sys.stdin)
print('  accounts:', len(d['accounts']))
for a in d['accounts']:
    l=a.get('latest') or {}
    print('   ', a['provider'], '|', a['label'], '|', l.get('unit'), l.get('remaining'), '| windows', len(l.get('windows') or []))
" 2>/dev/null || log "could not reach $SERVER_URL from this machine (device may still be syncing)"

log "capturing screenshot and notification state"
"$ADB" exec-out screencap -p > /tmp/android-smoke.png
printf '    screenshot: /tmp/android-smoke.png\n'
"$ADB" shell dumpsys notification --noredact 2>/dev/null \
    | grep -A10 "$PKG" | head -24 || log "no notification from $PKG yet"

cat <<'EOF'

Now check the three surfaces by hand (this script cannot judge whether a number
"looks right", only that the pipeline ran):

  notification   shade -> the collapsed row is the badge string
  widget         long-press home -> Widgets -> llm-stats
  tile           pull down twice -> edit -> add "llm-stats"

The badge must equal what the macOS menu bar shows for the same pinned account;
that equality is enforced by tests/badge-cases.json, and a mismatch here means a
vector is missing, not that the test suite is wrong.
EOF
