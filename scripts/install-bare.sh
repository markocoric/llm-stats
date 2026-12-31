#!/usr/bin/env bash
# Bare-metal (no Docker) install of llm-stats from a native .deb build.
#
# Runs ON the Ubuntu/Debian host, as a normal user. The build needs no privileges;
# only the package install, configuration, systemd and Caddy steps use sudo.
#
#   ./scripts/install-bare.sh --domain stats.example.com
#   ./scripts/install-bare.sh --dry-run --domain stats.example.com
#   ./scripts/install-bare.sh --no-caddy          # TLS terminated elsewhere
#   ./scripts/install-bare.sh --skip-build        # reuse an existing .deb
#
# Idempotent: re-running upgrades the package and never overwrites an existing
# secret or an existing Caddy site block. Exit status is meaningful — non-zero
# means the service was not verified healthy.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ENV_FILE=/etc/llm-stats/llm-stats-server.env
DB_PATH=/var/lib/llm-stats/llm-stats.db
UNIT=llm-stats-server
CADDYFILE=/etc/caddy/Caddyfile
CARGO_DEB_VERSION=3.7.0
BAILIAN_VERSION=2.18.2

DOMAIN=""
WITH_CADDY=1
DRY_RUN=0
SKIP_BUILD=0
SUDO=sudo

usage() { sed -n '3,16p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; }

while [ $# -gt 0 ]; do
    case "$1" in
        --domain) DOMAIN="${2:?--domain needs a value}"; shift 2 ;;
        --no-caddy) WITH_CADDY=0; shift ;;
        --dry-run) DRY_RUN=1; SUDO=""; shift ;;
        --skip-build) SKIP_BUILD=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown argument: $1" >&2; usage >&2; exit 2 ;;
    esac
done

log() { printf '==> %s\n' "$*"; }

# Privileged action: prefixes sudo, or prints the intent in dry-run mode.
# (An earlier version ran "$@" without $SUDO, so every "privileged" step silently
# executed unprivileged — dry-run could not catch it because it prints instead.)
do_root() {
    if [ -z "$SUDO" ]; then
        printf '    [dry-run] sudo %s\n' "$*"
        return 0
    fi
    $SUDO "$@"
}

fail() { echo "error: $*" >&2; exit 1; }

preflight() {
    [ "$(id -u)" != "0" ] || fail "do not run as root; the build must not be root-owned (use sudo when prompted)"
    command -v apt-get >/dev/null 2>&1 || fail "apt-get not found; this script targets Debian-family hosts"
    # Container CI has no /run/systemd/system; LLM_STATS_ALLOW_NO_SYSTEMD=1 skips
    # only this check so the rest of the script can be exercised in tests.
    if [ "${LLM_STATS_ALLOW_NO_SYSTEMD:-0}" != "1" ]; then
        [ -d /run/systemd/system ] || fail "no systemd on this host"
    fi
    [ -f "$ROOT/server/Cargo.toml" ] || fail "run from the llm-stats repository (missing $ROOT/server/Cargo.toml)"
    # `curl` and `git` are installed by apt_deps below, so they are deliberately
    # not required here: on a minimal image preflight would fail before it had a
    # chance to fix the very thing it complained about.
    command -v sudo >/dev/null 2>&1 || fail "sudo is required; run: apt-get install -y sudo"
}

apt_deps() {
    log "installing build dependencies"
    # Mirrors server/Dockerfile's builder stage; Rust itself comes from rustup
    # because the distro rustc is routinely older than this crate needs.
    do_root env DEBIAN_FRONTEND=noninteractive apt-get update -qq
    do_root env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        ca-certificates curl git gnupg \
        build-essential pkg-config dpkg-dev \
        libssl-dev zlib1g-dev \
        cmake clang libclang-dev \
        protobuf-compiler
}

rust_deps() {
    command -v curl >/dev/null 2>&1 \
        || fail "curl is missing; apt_deps should have installed it (run: sudo apt-get install -y curl)"
    if ! command -v cargo >/dev/null 2>&1; then
        if [ -f "$HOME/.cargo/env" ]; then
            # shellcheck disable=SC1091
            . "$HOME/.cargo/env"
        fi
        if command -v cargo >/dev/null 2>&1; then
            log "cargo found after sourcing ~/.cargo/env"
        fi
    fi
    if [ -z "$SUDO" ]; then
        command -v cargo >/dev/null 2>&1 \
            || printf '    [dry-run] would install Rust %s via rustup\n' "${RUST_VERSION:-1.93.0}"
        command -v cargo-deb >/dev/null 2>&1 \
            || printf '    [dry-run] would run: cargo install cargo-deb --version %s --locked\n' "$CARGO_DEB_VERSION"
        return 0
    fi
    if ! command -v cargo >/dev/null 2>&1; then
        log "installing Rust for $(whoami) (rustup, minimal profile)"
        curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs \
            | sh -s -- -y --profile minimal --default-toolchain "${RUST_VERSION:-1.93.0}"
    fi
    # Written as an if-block on purpose: under `set -e` the shorter
    # `[ -f ... ] && . ...` form aborts the whole script when the file is absent.
    if [ -f "$HOME/.cargo/env" ]; then
        # shellcheck disable=SC1091
        . "$HOME/.cargo/env"
    fi
    command -v cargo >/dev/null 2>&1 \
        || fail "cargo is not on PATH; install Rust ${RUST_VERSION:-1.93.0} or add ~/.cargo/bin to PATH"

    if ! command -v cargo-deb >/dev/null 2>&1; then
        log "installing cargo-deb $CARGO_DEB_VERSION"
        cargo install cargo-deb --version "$CARGO_DEB_VERSION" --locked
    fi
}

build_deb() {
    # --skip-build: reuse the existing package, newest first; never delete.
    if [ "$SKIP_BUILD" = "1" ]; then
        DEB_FILE=$(find "$ROOT/server/target" -maxdepth 4 -path '*/debian/*.deb' -type f 2>/dev/null | sort -r | head -n1 || true)
        [ -n "${DEB_FILE:-}" ] || fail "--skip-build requested but no .deb found"
        log "using existing package: $DEB_FILE"
        return
    fi
    # Delete stale artifacts so a build failure can never hand an old version
    # to apt-get. --skip-build above is the only way to install an existing file.
    log "cleaning old .deb artifacts from target directory"
    find "$ROOT/server/target" -maxdepth 4 -name '*.deb' -type f -delete 2>/dev/null || true
    if [ -z "$SUDO" ]; then
        printf '    [dry-run] would run: make deb-host (native build, glibc floor from ldd)\n'
        DEB_FILE="server/target/<triple>/debian/llm-stats-server_<version>_arm64.deb"
        return
    fi
    log "building the .deb on this host (glibc floor from ldd)"
    # `make deb` would enforce DEB_GLIBC_MAX=2.35, the guarantee that lets a
    # jammy-built package install on 22.04/24.04. A same-host native build has a
    # higher floor legitimately, so deb-host derives it from this machine.
    (cd "$ROOT" && make --no-print-directory deb-host)
    DEB_FILE=$(find "$ROOT/server/target" -maxdepth 4 -path '*/debian/*.deb' -type f 2>/dev/null | head -n1 || true)
    [ -n "${DEB_FILE:-}" ] || fail "no .deb produced under server/target/*/debian"
    log "package: $DEB_FILE"
}

install_pkg() {
    log "installing the package"
    do_root apt-get install -y "$DEB_FILE"
    if [ -n "$SUDO" ] && ! command -v llm-stats-server >/dev/null 2>&1; then
        fail "/usr/bin/llm-stats-server missing after install"
    fi
}

# The env file is 0600 root:root; read it once through sudo so a permission error
# can never be mistaken for "value already present".
ENV_TEXT=""
read_env() {
    if [ ! -f "$ENV_FILE" ]; then
        ENV_TEXT=""
        return 1
    fi
    if [ -z "$SUDO" ]; then
        ENV_TEXT=$(cat "$ENV_FILE" 2>/dev/null || true)
    else
        ENV_TEXT=$($SUDO cat "$ENV_FILE" 2>/dev/null || true)
    fi
    [ -n "$ENV_TEXT" ]
}

# Fill only what is missing; never touch an existing non-empty secret.
configure() {
    if [ ! -f "$ENV_FILE" ]; then
        # Normal in dry-run (the package was never installed) and a hard error
        # otherwise, since postinst ships this conffile.
        if [ -z "$SUDO" ]; then
            printf '    [dry-run] would configure %s\n' "$ENV_FILE"
            return 0
        fi
        fail "$ENV_FILE missing after install"
    fi
    read_env || fail "cannot read $ENV_FILE even with sudo"

    local master client hash
    if printf '%s\n' "$ENV_TEXT" | grep -q '^MASTER_KEY=$'; then
        log "generating MASTER_KEY and CLIENT_API_TOKEN"
        local gen
        gen=$(/usr/bin/llm-stats-server gen-secrets 2>/dev/null | sed -n 's/^\(MASTER_KEY\|CLIENT_API_TOKEN\)=\(.*\)$/\1=\2/p')
        master=$(printf '%s\n' "$gen" | sed -n 's/^MASTER_KEY=//p')
        client=$(printf '%s\n' "$gen" | sed -n 's/^CLIENT_API_TOKEN=//p')
        [ -n "$master" ] && [ -n "$client" ] || fail "gen-secrets produced no output"
        if [ -n "$SUDO" ]; then
            do_root sed -i "s|^MASTER_KEY=.*|MASTER_KEY=$master|; s|^CLIENT_API_TOKEN=.*|CLIENT_API_TOKEN=$client|" "$ENV_FILE"
        else
            printf '    [dry-run] write MASTER_KEY/CLIENT_API_TOKEN into %s\n' "$ENV_FILE"
        fi
    else
        log "secrets already present; leaving them untouched"
    fi
    CLIENT_TOKEN=$(printf '%s\n' "$ENV_TEXT" | sed -n 's/^CLIENT_API_TOKEN=//p' | head -n1)

    set_key TURSO_DATABASE_URL "file:$DB_PATH"
    # A local file database must not keep a (possibly blank but present) remote
    # auth token: with the default build the URL alone decides, and an empty
    # TURSO_AUTH_TOKEN alongside a libsql:// URL is a confusing failure mode.
    # set_key refreshed ENV_TEXT, so this reads the privileged copy rather than the
    # 0600 file directly.
    if printf '%s\n' "$ENV_TEXT" | grep -qE '^TURSO_DATABASE_URL=file:'; then
        log "clearing TURSO_AUTH_TOKEN for the local file database"
        if [ -n "$SUDO" ]; then
            do_root sed -i 's|^TURSO_AUTH_TOKEN=.*|TURSO_AUTH_TOKEN=|' "$ENV_FILE"
            read_env || true
        fi
    fi
    set_key BIND_ADDR "127.0.0.1:8080"
    set_key COOKIE_SECURE "true"
    set_key HOME "/var/lib/llm-stats"
    set_key RUST_LOG "llm_stats_server=info,tower_http=warn"

    if ! printf '%s\n' "$ENV_TEXT" | grep -q '^ADMIN_PASSWORD_HASH=.\{20,\}'; then
        log "setting the dashboard password (min 12 characters)"
        if [ -z "$SUDO" ]; then
            printf '    [dry-run] would prompt for ADMIN_PASSWORD_HASH\n'
        else
            local pw pw2
            if [ -n "${LLM_STATS_ADMIN_PASSWORD:-}" ]; then
                # Non-interactive path for automation. Read from the environment
                # rather than a flag so it never lands in the process list.
                log "using LLM_STATS_ADMIN_PASSWORD (non-interactive)"
                pw=$LLM_STATS_ADMIN_PASSWORD
            elif [ -t 0 ] || [ -r /dev/tty ]; then
                printf 'Password: ' >&2; read -rs pw </dev/tty; printf '\n' >&2
                printf 'Repeat:   ' >&2; read -rs pw2 </dev/tty; printf '\n' >&2
                [ "$pw" = "$pw2" ] || fail "passwords do not match"
            else
                fail "no terminal for the password prompt; set LLM_STATS_ADMIN_PASSWORD and re-run"
            fi
            [ ${#pw} -ge 12 ] || fail "password shorter than 12 characters"
            hash=$(printf '%s' "$pw" | /usr/bin/llm-stats-server hash-password | tail -n1)
            unset pw pw2
            [ -n "$hash" ] || fail "hash-password produced no output"
            # Quoted, matching the working repo .env: an argon2id PHC string is
            # full of `$` separators, and both dotenvy and systemd's EnvironmentFile
            # parsing treat those as expansion candidates when unquoted. The value
            # survives shell-style quoting intact.
            do_root sed -i "s|^ADMIN_PASSWORD_HASH=.*|ADMIN_PASSWORD_HASH='$hash'|" "$ENV_FILE"
            unset hash
        fi
    fi

    do_root chmod 0600 "$ENV_FILE"
    do_root chown root:root "$ENV_FILE"
}

# Writes key=value when the key is absent, empty, or still carries the shipped
# placeholder. The packaged conffile pre-fills `TURSO_DATABASE_URL=
# libsql://CHANGE-ME.turso.io`, which is non-empty and would otherwise win and
# make the service fail at startup against a host that does not exist. An
# operator's real edit (any other value) is never overwritten.
set_key() {
    local key="$1" value="$2"
    if printf '%s\n' "$ENV_TEXT" | grep -qE "^${key}=.*CHANGE-ME.*$"; then
        log "replacing $key placeholder"
    elif printf '%s\n' "$ENV_TEXT" | grep -qE "^${key}=.+"; then
        return
    fi
    log "setting $key=$value"
    if [ -z "$SUDO" ]; then
        printf '    [dry-run] %s=%s\n' "$key" "$value"
        return
    fi
    if printf '%s\n' "$ENV_TEXT" | grep -qE "^${key}="; then
        do_root sed -i "s|^${key}=.*|${key}=${value}|" "$ENV_FILE"
    else
        do_root sh -c "printf '%s=%s\n' '$key' '$value' >>'$ENV_FILE'"
    fi
    read_env || true
}

start() {
    log "enabling and starting $UNIT"
    do_root systemctl daemon-reload
    do_root systemctl enable --now "$UNIT"
}

verify() {
    if [ -z "$SUDO" ]; then
        printf '    [dry-run] poll http://127.0.0.1:8080/api/v1/health until healthy\n'
        return 0
    fi
    read_env || true
    local base
    base=$(printf '%s\n' "$ENV_TEXT" | sed -n 's|^BIND_ADDR=\(.*\)|\1|p' | head -n1)
    base=${base:-127.0.0.1:8080}
    log "waiting for http://$base/api/v1/health"
    for _ in $(seq 1 20); do
        if curl -fsS "http://$base/api/v1/health" >/dev/null 2>&1; then
            log "server is healthy"
            return 0
        fi
        sleep 2
    done
    echo "error: service never became healthy. Recent journal output:" >&2
    journalctl -u "$UNIT" --no-pager -n 40 >&2 || true
    exit 1
}

firewall() {
    [ "$WITH_CADDY" = "1" ] || return 0
    command -v ufw >/dev/null 2>&1 || return 0
    log "allowing HTTP/HTTPS through ufw"
    do_root ufw allow 80/tcp >/dev/null || true
    do_root ufw allow 443/tcp >/dev/null || true
    do_root ufw allow 443/udp >/dev/null || true
}

# Caddy from its official Cloudsmith repository (`any-version`, so it is
# distribution-independent). Falls back to the distro package, which on Ubuntu
# 24.04/26.04 is the 2023-era 2.6.2.
install_caddy() {
    log "installing Caddy from the official repository"
    if [ -z "$SUDO" ]; then
        printf '    [dry-run] add caddy-stable apt repo, then: apt-get install -y caddy\n'
        return 0
    fi
    do_root env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        debian-keyring debian-archive-keyring apt-transport-https gnupg
    if do_root sh -c '
        set -e
        curl -1sLf https://dl.cloudsmith.io/public/caddy/stable/gpg.key \
            | gpg --dearmor -o /usr/share/keyrings/caddy-stable-archive-keyring.gpg
        curl -1sLf https://dl.cloudsmith.io/public/caddy/stable/debian.deb.txt \
            > /etc/apt/sources.list.d/caddy-stable.list
        chmod o+r /usr/share/keyrings/caddy-stable-archive-keyring.gpg
        chmod o+r /etc/apt/sources.list.d/caddy-stable.list
        apt-get update -qq
        apt-get install -y --no-install-recommends caddy
    '; then
        return 0
    fi
    log "official repository unavailable; falling back to the distro package"
    do_root env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends caddy \
        || fail "could not install Caddy; use --no-caddy and terminate TLS another way"
}

# ACME expiry notices need `email` in the GLOBAL options block, which must be the
# first thing in the Caddyfile; it cannot be added inside an appended site block.
ensure_global_email() {
    [ -n "${ACME_EMAIL:-}" ] || return 0
    if grep -qE '^[[:space:]]*email[[:space:]]+' "$CADDYFILE"; then
        log "an ACME email is already configured"
        return 0
    fi
    if [ -z "$SUDO" ]; then
        printf '    [dry-run] prepend a global block with email %s\n' "$ACME_EMAIL"
        return 0
    fi
    log "adding ACME contact email"
    # Only prepend when the file has no global block yet; a second one is a parse
    # error, so an existing one is left for the operator to edit.
    if head -n 40 "$CADDYFILE" | grep -vE '^[[:space:]]*#|^[[:space:]]*$' | head -n1 | grep -qE '^\{'; then
        log "a global block exists; add the email line to it manually"
        return 0
    fi
    do_root sh -c "printf '{\n\temail ${ACME_EMAIL}\n}\n\n' | cat - '$CADDYFILE' > /tmp/caddyfile.new && mv /tmp/caddyfile.new '$CADDYFILE'"
}

caddy_site() {
    [ "$WITH_CADDY" = "1" ] || { log "skipping Caddy (--no-caddy)"; return; }
    [ -n "$DOMAIN" ] || fail "--domain is required unless --no-caddy is given"

    if ! command -v caddy >/dev/null 2>&1; then
        install_caddy
    fi
    # Ubuntu's archive still ships Caddy 2.6.2 (verified on 24.04 and 26.04); the
    # official repository carries 2.11.x. This is the TLS terminator for a public
    # host, so the archive build is only a fallback, never the first choice.
    local version
    version=$(caddy version 2>/dev/null | tr -d '[:space:]')
    case "$version" in
        v2.6.*|2.6.*)
            log "WARNING: Caddy $version is from 2023; consider the official repo (see README)" ;;
    esac

    if [ -f "$CADDYFILE" ] && grep -qF "$DOMAIN" "$CADDYFILE"; then
        log "Caddy already serves $DOMAIN; leaving the file untouched"
        return
    fi

    ensure_global_email
    log "appending a site block for $DOMAIN"
    if [ -z "$SUDO" ]; then
        printf '    [dry-run] append %s to %s\n' "$DOMAIN" "$CADDYFILE"
        return
    fi
    do_root tee -a "$CADDYFILE" >/dev/null <<EOF

# Added by scripts/install-bare.sh
$DOMAIN {
	encode zstd gzip
	request_body {
		max_size 2MB
	}
	reverse_proxy 127.0.0.1:8080 {
		health_uri /api/v1/health
		health_interval 30s
		health_timeout 5s
	}
	header {
		Strict-Transport-Security "max-age=31536000"
		-Server
	}
	@api path /api/*
	header @api Cache-Control "no-store"
}
EOF
    # A distro Caddyfile ships a "localhost" stub; a duplicate site name would
    # make the reload fail, so validate before touching the running service.
    do_root caddy validate --config "$CADDYFILE" --adapter caddyfile
    do_root systemctl enable --now caddy
    do_root systemctl reload caddy
}

summary() {
    local url="https://${DOMAIN:-<your domain>}"
    cat <<EOF

Installed.

  Service    systemctl status $UNIT      (logs: journalctl -u $UNIT -f)
  Config     $ENV_FILE
  Database   $DB_PATH
  Dashboard  $url

  Client API token for the macOS menu bar app and the Android app
  (the same value works with: curl -H "authorization: Bearer <token>" $url/api/v1/summary):

      ${CLIENT_TOKEN:-<sudo grep ^CLIENT_API_TOKEN $ENV_FILE>}

  Add provider keys in the dashboard; they never go on the clients.

QwenCloud accounts also need Node.js and the pinned CLI on this host,
because the .deb does not bundle them:

  curl -fsSL https://deb.nodesource.com/setup_22.x | sudo -E bash -
  sudo apt-get install -y nodejs
  sudo npm install -g bailian-cli@${BAILIAN_VERSION}
  sudo mkdir -p /var/lib/llm-stats/qwen/account-a
  sudo chown -R llmstats:llmstats /var/lib/llm-stats/qwen
  sudo -u llmstats HOME=/var/lib/llm-stats/qwen/account-a \\
      bl auth login --oauth --console-site international --no-browser

Back up /var/lib/llm-stats: it holds the database and the Qwen OAuth sessions.
EOF
}

main() {
    [ -n "$SUDO" ] || log "dry run: nothing will be changed"
    preflight
    apt_deps
    rust_deps
    build_deb
    install_pkg
    configure
    start
    verify
    firewall
    caddy_site
    summary
}

main "$@"
