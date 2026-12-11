#!/usr/bin/env bash
# End-to-end smoke test of the Android debug build against a live llm-stats server.
#
#   ./scripts/android-device-smoke.sh --preflight     # no phone needed
#   ./scripts/android-device-smoke.sh                  # local server via adb reverse
#   LLM_STATS_SERVER_URL=https://host LLM_STATS_TOKEN=... ./scripts/android-device-smoke.sh
#   ./scripts/android-device-smoke.sh --url https://host --token-file /path/to/token
#
# The token is never printed, never a command-line argument (it would land in the
# process list) and never stored in the repository. It is passed through an intent
# extra into the app's own debug-only configuration path, which is why no screen
# coordinates or IME assumptions are involved.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PKG=com.llmstats.android
MAIN="$PKG/.ui.MainActivity"
SERVER_URL=""
TOKEN_FILE=""
ALLOW_HTTP=0
FRESH=0
PREFLIGHT=0
BADGE_MODE=""
PREFERRED_ACCOUNT=""
SERIAL="${ANDROID_SERIAL:-}"
TMP_TOKEN=""

cleanup() {
    if [ -n "$TMP_TOKEN" ]; then
        rm -f "$TMP_TOKEN"
    fi
    return 0
}
trap cleanup EXIT

while [ $# -gt 0 ]; do
    case "$1" in
        --url) SERVER_URL="${2:?--url needs a value}"; shift 2 ;;
        --token-file) TOKEN_FILE="${2:?}"; shift 2 ;;
        --allow-http) ALLOW_HTTP=1; shift ;;
        --serial) SERIAL="${2:?}"; shift 2 ;;
        --mode) BADGE_MODE="${2:?}"; shift 2 ;;
        --account) PREFERRED_ACCOUNT="${2:?}"; shift 2 ;;
        --fresh) FRESH=1; shift ;;
        --preflight) PREFLIGHT=1; shift ;;
        -h|--help) sed -n '2,12p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

log() { printf '==> %s\n' "$*"; }
fail() { echo "error: $*" >&2; exit 1; }

# --- Resolve the server -------------------------------------------------------
# A locally running `make run` wins only when it actually answers; otherwise the
# caller must point at a real deployment. No personal domain is baked in.
if [ -z "$SERVER_URL" ]; then
    SERVER_URL="${LLM_STATS_SERVER_URL:-}"
    if [ -n "$SERVER_URL" ]; then
        log "using LLM_STATS_SERVER_URL"
    elif curl -fsS -m 2 http://127.0.0.1:8080/api/v1/health >/dev/null 2>&1; then
        SERVER_URL="http://127.0.0.1:8080"
        log "local server detected at $SERVER_URL"
    elif [ -f "$ROOT/android/local.properties" ]; then
        # Same machine-local file the Android build uses to prefill the setup
        # screen. No personal domain is committed to the repository.
        SERVER_URL=$(sed -n 's/^llmStats.defaultServerUrl=\(.*\)$/\1/p' \
            "$ROOT/android/local.properties" | head -n1)
        [ -n "$SERVER_URL" ] || \
            fail "no server: start 'make run', pass --url, set LLM_STATS_SERVER_URL, or add llmStats.defaultServerUrl to android/local.properties"
        log "using llmStats.defaultServerUrl from local.properties"
    else
        fail "no server: start 'make run', or pass --url / set LLM_STATS_SERVER_URL"
    fi
fi
SERVER_URL="${SERVER_URL%/}"

case "$SERVER_URL" in
    https://*) : ;;
    http://*)
        [ "$ALLOW_HTTP" = "1" ] || log "note: cleartext $SERVER_URL works only in a DEBUG build" ;;
    *) fail "--url must start with http:// or https://" ;;
esac

# --- Resolve the token --------------------------------------------------------
# Priority: explicit file > env file > env value > the repo's local .env (only for
# a loopback server, where it is the matching development token.
if [ -z "$TOKEN_FILE" ]; then
    TOKEN_FILE="${LLM_STATS_TOKEN_FILE:-}"
fi
if [ -z "$TOKEN_FILE" ] && [ -n "${LLM_STATS_TOKEN:-}" ]; then
    TMP_TOKEN="$(mktemp)"; chmod 600 "$TMP_TOKEN"
    printf '%s' "$LLM_STATS_TOKEN" > "$TMP_TOKEN"
    TOKEN_FILE="$TMP_TOKEN"
fi
if [ -z "$TOKEN_FILE" ]; then
    case "$SERVER_URL" in
        http://127.0.0.1*|http://localhost*) TOKEN_FILE="$ROOT/.env" ;;
        *) fail "no token: pass --token-file, or set LLM_STATS_TOKEN_FILE / LLM_STATS_TOKEN" ;;
    esac
fi

[ -f "$TOKEN_FILE" ] || fail "token file not found: $TOKEN_FILE"
TOKEN=$(sed -n 's/^CLIENT_API_TOKEN=\(.*\)$/\1/p' "$TOKEN_FILE" | head -n1)
if [ -z "$TOKEN" ]; then
    TOKEN=$(head -n1 "$TOKEN_FILE" | tr -d '[:space:]')
fi
[ ${#TOKEN} -ge 16 ] || fail "token shorter than 16 characters (got ${#TOKEN})"
log "token loaded from $TOKEN_FILE (${#TOKEN} chars, value not printed)"

# --- Preflight: verify the server and token without a device ------------------
health=$(curl -sS -m 10 -o /dev/null -w "%{http_code}" "$SERVER_URL/api/v1/health" || true)
[ "$health" = "200" ] || fail "health check failed at $SERVER_URL/api/v1/health (HTTP ${health:-no response})"

summary=$(curl -sS -m 10 -H "authorization: Bearer $TOKEN" "$SERVER_URL/api/v1/summary" || true)
printf '%s' "$summary" | python3 -c "
import json,sys
try:
    d=json.load(sys.stdin)
except Exception:
    print('  ERROR: summary is not valid JSON — wrong server or rejected token')
    raise SystemExit(1)
print('  server:   $SERVER_URL')
print('  accounts:', len(d.get('accounts',[])))
if not d.get('accounts'):
    print('  WARNING: 0 accounts — wrong token or an empty server?')
for a in d.get('accounts',[]):
    l=a.get('latest') or {}
    print('   ', a['id'], '|', a['provider'], '|', a['label'], '|', l.get('unit'), l.get('remaining'))
" || fail "could not read $SERVER_URL/api/v1/summary with this token"
if [ "$PREFLIGHT" = "1" ]; then
    log "preflight OK — server and token are usable; no device touched"
    exit 0
fi

# --- Device ------------------------------------------------------------------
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

if [[ "$SERVER_URL" == http://127.0.0.1:* ]] || [[ "$SERVER_URL" == http://localhost:* ]]; then
    log "using adb reverse for the local server"
    "$ADB" reverse tcp:8080 tcp:8080 >/dev/null
fi

if [ "$FRESH" = "1" ]; then
    log "fresh install: clearing app data (baseline-alert and pin state)"
    "$ADB" shell pm clear $PKG >/dev/null 2>&1 || true
fi

log "installing debug APK"
# No `-g`: Xiaomi/HyperOS rejects grant-all-at-install with a SecurityException
# unless the shell holds INSTALL_GRANT_RUNTIME_PERMISSIONS. Permissions are granted
# explicitly below instead, which works on both stock and OEM builds.
"$ADB" install -r "$APK" >/dev/null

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

log "capturing screenshot and notification state"
"$ADB" exec-out screencap -p > /tmp/android-smoke.png
printf '    screenshot: /tmp/android-smoke.png\n'
notif_state=$("$ADB" shell dumpsys notification --noredact 2>/dev/null \
    | grep -A10 "$PKG" | head -24 || true)
if [ -n "$notif_state" ]; then
    printf '%s\n' "$notif_state"
else
    log "no notification from $PKG yet"
fi

cat <<'EOF'

Now check the two surfaces by hand (this script cannot judge whether a number
"looks right", only that the pipeline ran):

  notification   shade -> the collapsed row is the badge string
  tile           pull down twice -> edit -> add "llm-stats"

The badge must equal what the macOS menu bar shows for the same pinned account;
that equality is enforced by tests/badge-cases.json, and a mismatch here means a
vector is missing, not that the test suite is wrong.
EOF
