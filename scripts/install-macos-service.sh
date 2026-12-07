#!/usr/bin/env bash
# Install/manage the llm-stats server as a per-user macOS LaunchAgent.
#
# Actions: install | uninstall | restart | status | logs
#
# The agent runs the release binary with the repo's server/ directory as its
# working directory, so dotenvy picks up the root .env exactly like `make run`.
# No root privileges are required; the service runs as the logged-in user.
#
# Overrides (mainly for testing):
#   LLM_STATS_SERVICE_LABEL  launchd label (default com.llmstats.server)
#   LLM_STATS_WORKDIR        working directory (default <repo>/server)
#   LLM_STATS_INSTALL_DIR    binary install dir (default ~/Library/Application Support/llm-stats/bin)
#   LLM_STATS_LOG_DIR        log directory (default ~/Library/Logs/llm-stats)
#   LLM_STATS_SKIP_BUILD=1   reuse the existing release binary
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ACTION="${1:-install}"

LABEL="${LLM_STATS_SERVICE_LABEL:-com.llmstats.server}"
WORKDIR="${LLM_STATS_WORKDIR:-$ROOT/server}"
INSTALL_DIR="${LLM_STATS_INSTALL_DIR:-$HOME/Library/Application Support/llm-stats/bin}"
LOG_DIR="${LLM_STATS_LOG_DIR:-$HOME/Library/Logs/llm-stats}"
BIN="$INSTALL_DIR/llm-stats-server"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
LOG_FILE="$LOG_DIR/server.log"
SOURCE_BIN="$ROOT/server/target/release/llm-stats-server"
UID_NUM="$(id -u)"

build_binary() {
    if [[ "${LLM_STATS_SKIP_BUILD:-0}" != "1" && ! -x "$SOURCE_BIN" ]]; then
        echo "==> building release binary"
        (cd "$ROOT/server" && cargo build --release)
    fi
    if [[ ! -x "$SOURCE_BIN" ]]; then
        echo "error: release binary missing; run 'make release' first" >&2
        exit 1
    fi
}

# launchd agents get a minimal PATH, so `bl` (npm/nvm shim) and the `node` it
# needs would be invisible. Resolve both at install time and bake them in.
service_path() {
    local extra="" dir
    if command -v bl >/dev/null 2>&1; then
        dir="$(dirname "$(command -v bl)")"
        extra="$dir"
    else
        echo "warning: 'bl' is not on PATH; Qwen accounts will fail until bailian-cli is installed or config.command uses an absolute path" >&2
    fi
    if command -v node >/dev/null 2>&1; then
        dir="$(dirname "$(command -v node)")"
        case ":$extra:" in
            *":$dir:"*) ;;
            *) extra="${extra:+$extra:}$dir" ;;
        esac
    fi
    printf '%s' "/usr/bin:/bin:/usr/sbin:/sbin${extra:+:$extra}"
}

do_install() {
    if [[ ! -f "$WORKDIR/.env" && ! -f "$ROOT/.env" ]]; then
        echo "warning: no .env found near $WORKDIR; the server will fail to start until one exists" >&2
    fi

    build_binary
    mkdir -p "$INSTALL_DIR" "$LOG_DIR" "$(dirname "$PLIST")"
    install -m 0755 "$SOURCE_BIN" "$BIN"

    local resolved_path
    resolved_path="$(service_path)"

    cat > "$PLIST" <<PLIST_EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>$LABEL</string>
    <key>ProgramArguments</key>
    <array>
        <string>$BIN</string>
    </array>
    <key>WorkingDirectory</key>
    <string>$WORKDIR</string>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <dict>
        <key>SuccessfulExit</key>
        <false/>
        <key>Crashed</key>
        <true/>
    </dict>
    <key>ThrottleInterval</key>
    <integer>10</integer>
    <key>ProcessType</key>
    <string>Background</string>
    <key>StandardOutPath</key>
    <string>$LOG_FILE</string>
    <key>StandardErrorPath</key>
    <string>$LOG_FILE</string>
    <key>EnvironmentVariables</key>
    <dict>
        <key>PATH</key>
        <string>$resolved_path</string>
        <key>RUST_LOG</key>
        <string>llm_stats_server=info,tower_http=warn</string>
    </dict>
</dict>
</plist>
PLIST_EOF

    plutil -lint "$PLIST" >/dev/null

    # Re-bootstrap so an updated binary/plist is picked up cleanly. bootout can
    # take a moment to release the job, so retry the bootstrap briefly.
    launchctl bootout "gui/$UID_NUM/$LABEL" 2>/dev/null || true
    local attempt
    for attempt in 1 2 3 4 5; do
        if launchctl bootstrap "gui/$UID_NUM" "$PLIST" 2>/dev/null; then
            break
        fi
        if [[ "$attempt" -eq 5 ]]; then
            echo "error: could not load $LABEL (is another server using the same port?)" >&2
            exit 1
        fi
        sleep 1
    done

    echo "installed LaunchAgent $LABEL"
    echo "  binary:  $BIN"
    echo "  workdir: $WORKDIR (loads .env like 'make run')"
    echo "  log:     $LOG_FILE"
    echo "Stop any manually started server first if it already uses the same port."
}

do_uninstall() {
    launchctl bootout "gui/$UID_NUM/$LABEL" 2>/dev/null || true
    rm -f "$PLIST"
    rm -f "$BIN"
    echo "uninstalled LaunchAgent $LABEL (logs kept at $LOG_FILE)"
}

do_restart() {
    launchctl kickstart -k "gui/$UID_NUM/$LABEL"
    echo "restarted $LABEL"
}

do_status() {
    if launchctl print "gui/$UID_NUM/$LABEL" >/dev/null 2>&1; then
        launchctl print "gui/$UID_NUM/$LABEL" | grep -E 'state =|pid =|last exit' || true
    else
        echo "$LABEL is not loaded"
    fi
}

do_logs() {
    if [[ -f "$LOG_FILE" ]]; then
        tail -n 100 "$LOG_FILE"
    else
        echo "no log file yet at $LOG_FILE"
    fi
}

case "$ACTION" in
    install) do_install ;;
    uninstall) do_uninstall ;;
    restart) do_restart ;;
    status) do_status ;;
    logs) do_logs ;;
    *) echo "usage: $0 {install|uninstall|restart|status|logs}" >&2; exit 2 ;;
esac