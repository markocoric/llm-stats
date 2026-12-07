#!/usr/bin/env bash
# Install/manage the llm-stats server as a per-user systemd service (Linux).
#
# Actions: install | uninstall | restart | status | logs
#
# No root privileges are required: the unit lives in ~/.config/systemd/user
# and runs as the logged-in user, with the repo's server/ directory as its
# working directory so dotenvy picks up the root .env like `make run`.
# For a system-wide daemon instead, install the .deb (see README).
#
# Overrides (mainly for testing):
#   LLM_STATS_SERVICE_NAME   unit name (default llm-stats-server)
#   LLM_STATS_WORKDIR        working directory (default <repo>/server)
#   LLM_STATS_SKIP_BUILD=1   reuse the existing release binary
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ACTION="${1:-install}"

NAME="${LLM_STATS_SERVICE_NAME:-llm-stats-server}"
WORKDIR="${LLM_STATS_WORKDIR:-$ROOT/server}"
UNIT_DIR="$HOME/.config/systemd/user"
UNIT="$UNIT_DIR/$NAME.service"
SOURCE_BIN="$ROOT/server/target/release/llm-stats-server"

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

# systemd user services do not inherit the login shell PATH, so resolve `bl`
# (npm/nvm shim) and the `node` it needs at install time.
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
    printf '%s' "/usr/local/bin:/usr/bin:/bin${extra:+:$extra}"
}

do_install() {
    if [[ ! -f "$WORKDIR/.env" && ! -f "$ROOT/.env" ]]; then
        echo "warning: no .env found near $WORKDIR; the server will fail to start until one exists" >&2
    fi

    build_binary
    mkdir -p "$UNIT_DIR"

    local resolved_path
    resolved_path="$(service_path)"

    cat > "$UNIT" <<UNIT_EOF
[Unit]
Description=llm-stats server (per-user)
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
WorkingDirectory=$WORKDIR
ExecStart=$SOURCE_BIN
Restart=on-failure
RestartSec=5
TimeoutStopSec=30
KillSignal=SIGTERM
Environment=RUST_LOG=llm_stats_server=info,tower_http=warn
Environment=PATH=$resolved_path

# Hardening (user scope)
NoNewPrivileges=true
PrivateTmp=true

[Install]
WantedBy=default.target
UNIT_EOF

    systemctl --user daemon-reload
    systemctl --user enable "$NAME.service" >/dev/null
    # Restart even when the unit was already running, so a re-install picks up a
    # new binary or a changed PATH (enable --now does not restart).
    systemctl --user restart "$NAME.service"
    echo "installed user service $NAME.service"
    echo "  workdir: $WORKDIR (loads .env like 'make run')"
    echo "  logs:    journalctl --user -u $NAME"
    echo "Stop any manually started server first if it already uses the same port."
    echo "Optional: 'loginctl enable-linger $USER' keeps it running after logout."
}

do_uninstall() {
    systemctl --user disable --now "$NAME.service" 2>/dev/null || true
    rm -f "$UNIT"
    systemctl --user daemon-reload
    echo "uninstalled user service $NAME.service"
}

do_restart() {
    systemctl --user restart "$NAME.service"
    echo "restarted $NAME.service"
}

do_status() {
    systemctl --user status "$NAME.service" --no-pager || true
}

do_logs() {
    journalctl --user -u "$NAME.service" -n 100 --no-pager
}

case "$ACTION" in
    install) do_install ;;
    uninstall) do_uninstall ;;
    restart) do_restart ;;
    status) do_status ;;
    logs) do_logs ;;
    *) echo "usage: $0 {install|uninstall|restart|status|logs}" >&2; exit 2 ;;
esac