# llm-stats

Self-hosted multi-subscription LLM quota and balance tracker.

- **Server (`server/`)**: Rust (`axum` + `tokio`) + Turso/libSQL, with the web
  dashboard embedded in a single binary. Polls 17 providers (Ollama, DeepSeek,
  QwenCloud, Kimi, Kimi For Coding, Xiaomi MiMo, MiniMax, Z.ai, OpenCode Go,
  Mistral, OpenAI Codex, OpenRouter, OpenAI Platform API, Google Antigravity
  CLI, SiliconFlow, xAI and Anthropic), encrypts provider keys with AES-256-GCM,
  and serves `/api/v1`. See [`docs/providers-setup.md`](docs/providers-setup.md)
  for per-provider setup instructions.
- **Web dashboard**: embedded vanilla HTML/CSS/JS (no build step), dark-mode
  first, per-provider cards, history charts and account management.
- **macOS app (`macos/`)**: native SwiftUI menu bar client. It only holds the
  client API token; provider keys never leave the server.

## Why Docker?

Docker has three distinct roles here:

1. **Production runtime.** `docker-compose.yml` runs the server and Caddy. The
   server image contains the Rust binary **and** Node.js + the official
   `bailian-cli` (`bl`) used by the QwenCloud adapter, so the VPS needs neither
   Rust nor Node installed. Caddy terminates TLS and obtains certificates
   automatically.
2. **Reproducible Linux builds on macOS.** The server links libsql/SQLite and
   other native code. Building `linux/arm64` inside a container avoids
   cross-toolchain problems and gives a reproducible glibc baseline.
3. **`.deb` packaging.** On macOS there is no `dpkg-deb` or Ubuntu toolchain.
   `DOCKER=1 make deb` builds the package inside Ubuntu 22.04 (`jammy`), which
   keeps the `libc6` floor at 2.35 so the package also installs on 22.04+.

You do **not** need Docker for day-to-day development: `make build`, `make
test`, `make run`, and the macOS app work natively.

## Layout

```text
.
├── Makefile                 # build, test, .deb, Docker deploy, macOS targets
├── docker-compose.yml       # llm-stats + Caddy
├── Caddyfile                # automatic HTTPS reverse proxy
├── .env.example             # all runtime + deployment variables
├── server/                  # Rust server, embedded dashboard, migrations
│   ├── Dockerfile           # multi-stage linux image (server + bl CLI)
│   ├── debian/              # systemd unit, env template, maintainer scripts
│   └── ...
├── docs/                    # provider setup guide, API research, Android plan
├── macos/                   # SwiftUI menu bar app
└── scripts/                 # Docker .deb builder and verification helpers
```


## Local development

```bash
# Secrets (run on the host, not on the VPS if Rust is not installed)
cd server
cargo run -- gen-secrets
printf 'your-admin-password' | cargo run -- hash-password
cd ..

cp .env.example .env
chmod 600 .env
```

Edit `.env`:

```dotenv
TURSO_DATABASE_URL=file:./dev.db
COOKIE_SECURE=false
BIND_ADDR=127.0.0.1:8080
MASTER_KEY=...
CLIENT_API_TOKEN=...
ADMIN_PASSWORD_HASH='$argon2id$v=19$m=...'
```

`make run` executes `cargo run` from `server/`, so `file:./dev.db` becomes
`server/dev.db`. `dotenvy` loads the root `.env` from the parent directory.

```bash
make run
# open http://127.0.0.1:8080 and sign in with the admin password
```

Useful commands:

```bash
make build          # debug build
make release        # release build
make test           # all Rust tests (container tests skip offline)
make test-containers # OrbStack: `cargo test --tests` with DOCKER_HOST set
make lint           # clippy -D warnings
make check          # cargo check --all-targets
make fmt            # rustfmt
make all            # lint + check + test
make doctor         # toolchain / Docker / bl / Swift diagnostics
make macos-app      # build macos/build/LLM Stats.app
make macos-run      # build and open the menu bar app
```

### Rust test layout

`server/tests/` is split by what each target exercises:

```text
server/tests/
├── common/                    # shared harness (never a standalone test target)
│   ├── app.rs                 # Config/router builder, in-process TestApp,
│   │                          # TestServer on 127.0.0.1:0 + real reqwest client
│   ├── db.rs                  # isolated migrated libSQL file + fixtures
│   └── containers.rs          # OrbStack/testcontainers mock upstream
├── integration_db.rs          # repository layer, concurrency/atomicity (JoinSet)
├── functional_api.rs         # /api/v1 contract matrix (fast, in-process)
├── functional_wire.rs         # end-to-end over real TCP, concurrent client races
└── integration_containers.rs  # container-backed end-to-end on OrbStack
```

The crate already exposes `src/lib.rs`, so tests import `llm_stats_server`
directly and `src/main.rs` stays a thin entrypoint. The database is an
embedded libSQL/SQLite file, so repository tests need no container; every test
gets its own temp directory/keyspace and runs safely in parallel.

Container tests start an ephemeral `python:3.12-alpine` mock provider on a
**dynamic** host port, wait for an explicit readiness message, and drive the
real QwenCloud CLI adapter through a host-side `bl` shim. They are opt-in so
day-to-day development stays offline:

```bash
make test                    # container tests skip themselves
make test-containers         # sets DOCKER_HOST to the OrbStack socket and runs them
# equivalent, from server/:
DOCKER_HOST="${DOCKER_HOST:-unix://$HOME/.orbstack/run/docker.sock}" cargo test --tests
```

Never hardcode `/var/run/docker.sock` in Rust code: `testcontainers` resolves
the daemon through `DOCKER_HOST` (or its standard fallbacks). Set
`LLM_STATS_CONTAINER_TESTS=1` to force the container tests on when
`DOCKER_HOST` is unset. Unit tests live in `src/` and run with `cargo test --lib`.

The macOS app is documented in [`macos/README.md`](macos/README.md).

## Production deploy (Docker Compose + Caddy)

### 1. VPS and DNS

- Ubuntu 22.04, 24.04 or 26.04 LTS, arm64 recommended (also works on amd64).
  On 26.04 prefer the distribution's `docker.io` + `docker-compose-v2` packages,
  or skip Docker entirely with `./scripts/install-bare.sh` (see
  "Optional: native `.deb` deployment").
- 2 GB RAM to run the stack; 4 GB recommended if you build the image on the
  VPS. Building on the Mac and pushing the image is also fine.
- A DNS `A` record (and `AAAA` if IPv6) for `DOMAIN` pointing at the VPS.
- Ports **80/tcp**, **443/tcp** and **443/udp** open. Caddy uses port 80 for
  ACME HTTP-01 and port 443 for TLS/HTTP3.
- If Cloudflare proxying is enabled, either set the record to DNS-only while
  the certificate is issued, or configure a DNS-01 challenge. HTTP-01 cannot
  complete through the orange cloud.

```bash
sudo apt-get update
sudo apt-get install -y ca-certificates curl
curl -fsSL https://get.docker.com | sudo sh
sudo usermod -aG docker "$USER"
newgrp docker
docker compose version
```

Firewall example:

```bash
sudo ufw allow OpenSSH
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp
sudo ufw allow 443/udp
sudo ufw enable
```

### 2. Turso

The server applies `server/migrations/001_initial.sql` automatically at
startup (idempotent).

**Remote Turso is opt-in at build time.** The default build supports local
`file:` databases only. libsql's remote transport pulls an older TLS stack
(hyper 0.14 / rustls 0.22) with unpatched advisories, so it is excluded unless
you explicitly enable it:

```bash
make release CARGO_FEATURES=turso-remote          # native
DOCKER=1 make deb CARGO_FEATURES=turso-remote     # .deb
docker build --build-arg CARGO_FEATURES=turso-remote server/   # image
```

For a single-VPS setup the local file database is recommended — it is the
default and needs no extra features.

> Note: `cargo audit` scans `Cargo.lock`, which retains the opt-in remote
> dependencies even when they are not compiled. The advisories it lists for
> rustls 0.22 / rustls-webpki 0.102 / h2 0.3 apply **only** to builds with
> `--features turso-remote`; the default build links none of them (verify with
> `cargo tree -i rustls`).

```bash
curl -sSfL https://get.tur.so/install.sh | bash
turso auth login

turso db create llm-stats
turso db show llm-stats --url
turso db tokens create llm-stats
```

Put the URL and token into `.env` as `TURSO_DATABASE_URL` and
`TURSO_AUTH_TOKEN`. For a single-VPS setup you can instead use a local file:

```dotenv
TURSO_DATABASE_URL=file:/var/lib/llm-stats/llm-stats.db
```

That file lives in the `llm_stats_data` Docker volume and survives restarts.
Back it up as described below.

### 3. Configure secrets

Generate the secrets on your Mac (or anywhere with Rust):

```bash
cd server
cargo run -- gen-secrets          # MASTER_KEY + CLIENT_API_TOKEN
cd ..
mkdir -p .secrets && chmod 700 .secrets
printf 'your-admin-password' | (cd server && cargo run --quiet -- hash-password) \
  > .secrets/admin_password_hash
chmod 600 .secrets/admin_password_hash
```

Copy `.secrets/admin_password_hash` to the VPS if you generated it locally.

On the VPS:

```bash
git clone <your-repo-url> llm-stats
cd llm-stats
cp .env.example .env
chmod 600 .env
mkdir -p .secrets && chmod 700 .secrets
# place the generated hash at .secrets/admin_password_hash (mode 0600)
```

Fill in `.env`:

```dotenv
DOMAIN=stats.example.com
TARGET_PLATFORM=linux/arm64       # linux/amd64 on an x86_64 VPS
IMAGE_TAG=0.1.0

TURSO_DATABASE_URL=file:/var/lib/llm-stats/llm-stats.db
# Remote Turso instead (needs CARGO_FEATURES=turso-remote at build time):
# TURSO_DATABASE_URL=libsql://<db>-<org>.turso.io
# TURSO_AUTH_TOKEN=...

MASTER_KEY=...
CLIENT_API_TOKEN=...
```

Notes:

- The Argon2 hash is mounted as a Compose secret and exported by the container
  entrypoint. It is deliberately **not** in `.env`: Compose interpolates `$` in
  `env_file` values, which would corrupt the PHC string.
- `MASTER_KEY` encrypts provider secrets. **Back it up.** Losing or rotating it
  makes existing account secrets undecryptable; they must be re-entered.
- `CLIENT_API_TOKEN` is the bearer token for the macOS app and scripts.
- Set `SESSION_SECRET` to a separate 32-byte value if you want to invalidate
  dashboard sessions without touching `MASTER_KEY`.
- For a native `.deb` behind Caddy on the same host, set
  `BIND_ADDR=127.0.0.1:8080`. Compose forces `0.0.0.0:8080` inside the private
  Docker network.
- For native `make run`, put the hash in `.env` as
  `ADMIN_PASSWORD_HASH='$argon2id$...'`. For `.deb`, put it in
  `/etc/llm-stats/llm-stats-server.env`.
- Keep `.env` mode `0600` and never commit it or `.secrets/`.

### 4. Start the stack

```bash
make deploy
# equivalently:
# docker compose build --pull
# docker compose up -d --remove-orphans
```

The server container is not published to the host; only Caddy exposes 80/443.

```bash
make ps
make logs
curl -fsS "https://$DOMAIN/api/v1/health"
```

Then open `https://$DOMAIN`, sign in with the admin password, and add
subscriptions. Caddy obtains the TLS certificate on first request; watch
`docker compose logs -f caddy` if it does not appear within a minute.

### 5. QwenCloud `bl` login

The image is built with `bailian-cli` and the command `bl`. OAuth state is kept
in the `llm_stats_data` volume. One HOME directory per Qwen subscription:

```bash
docker compose exec llm-stats mkdir -p /var/lib/llm-stats/qwen/sg-1
docker compose exec -e HOME=/var/lib/llm-stats/qwen/sg-1 llm-stats \
  bl auth login --oauth --console-site international --no-browser
```

Follow the printed OAuth instructions. Then create the account in the web UI
with this provider config:

```json
{
  "command": "bl",
  "args": ["usage", "token-plan", "--output", "json"],
  "home": "/var/lib/llm-stats/qwen/sg-1",
  "timeout_secs": 15
}
```

Repeat with a different `home` for each Qwen account. If a session expires, the
card shows `re-auth required`; run the login command again. Verify with:

```bash
docker compose exec -e HOME=/var/lib/llm-stats/qwen/sg-1 llm-stats bl usage token-plan --output json
```

The image runs as UID/GID `10001`. The named `llm_stats_data` volume inherits
that ownership from the image. If you switch to a host bind mount, run
`sudo chown -R 10001:10001 <data-dir>` first, otherwise `bl` cannot write its
OAuth session.

### 6. macOS menu bar app

Build the app and enter the dashboard URL (`https://$DOMAIN`) plus
`CLIENT_API_TOKEN` in Settings:

```bash
make macos-app
open "macos/build/LLM Stats.app"
```

See `macos/README.md` for Keychain, Launch at Login and development overrides.

## Operations

### Logs and status

```bash
make logs                 # docker compose logs -f --tail=100
make ps                   # container health and ports
docker compose logs -f llm-stats
docker compose logs -f caddy
```

### Upgrade

```bash
git pull
# bump IMAGE_TAG in .env, e.g. 0.1.1
make deploy
```

Migrations are idempotent and run at startup. To roll back, check out the
previous revision (or set the previous `IMAGE_TAG` if that image is still
local) and run `make deploy` again; if the server schema changed, restore the
Turso backup first.

### Backup

- **Turso**: use the Turso dashboard/backup feature, or a logical dump through
  your CLI version (`turso db shell <db> ".dump" > backup.sql`; check
  `turso db --help` for the export command available in your CLI).
- **Local file DB**: stop the stack and copy the volume out with a helper
  container (the volume name is `llm-stats_llm_stats_data` for the compose
  project in this repo):
  ```bash
  make down
  docker run --rm \
    -v llm-stats_llm_stats_data:/data:ro \
    -v "$PWD":/backup \
    alpine tar czf /backup/llm-stats-data.tgz -C /data .
  ```
  For a consistent SQLite copy you can also run `sqlite3 .backup` against a
  copy of the mounted database file.
- **Qwen OAuth state**: it lives in the same volume under
  `/var/lib/llm-stats/qwen/`. Treat a volume backup as sensitive; it contains
  login sessions.
- **`.env` / `MASTER_KEY`**: store in a password manager. Without `MASTER_KEY`,
  encrypted provider secrets are unrecoverable.

### Data retention

Each provider poll inserts a snapshot row. `SNAPSHOT_RETENTION_DAYS` (default
90) prunes older rows once per day. History queries are bucketed server-side:
24h raw, 7d hourly, 30d every 6 hours.

### Rotate credentials

- **Admin password**: generate a new hash, write it to
  `.secrets/admin_password_hash` (Compose) or update `ADMIN_PASSWORD_HASH`
  (native/.deb), then restart the server. Existing sessions remain valid until
  the session TTL (7 days by default) or a logout.
- **Logout**: the dashboard's Logout revokes **all** sessions server-side
  (the signed session epoch is bumped), so a copied or stolen cookie stops
  working immediately.
- **Force logout all dashboards**: use Logout, or set a new `SESSION_SECRET`
  (32 bytes) and restart.
- **macOS/API token**: update `CLIENT_API_TOKEN`, restart, then update the app.
- **`MASTER_KEY`**: do not rotate casually. Existing encrypted provider secrets
  become unreadable; re-enter every account's key after rotating.

### Stop / remove

```bash
make down                        # keeps volumes and data
docker compose down -v           # DANGER: deletes Qwen auth + local DB volume
```

## Optional: local per-user daemon (macOS / Linux)

If you want the statistics server running in the background on your own
machine (no Docker, no root), install it as a per-user daemon:

```bash
make service-install     # macOS: LaunchAgent · Linux: systemd user service
make service-status
make service-logs
make service-restart
make service-uninstall
```

Details:

- **macOS** — a LaunchAgent (`~/Library/LaunchAgents/com.llmstats.server.plist`)
  runs the release binary from
  `~/Library/Application Support/llm-stats/bin/`. `KeepAlive` restarts it after
  a crash (10s throttle); `RunAtLoad` starts it at login. Logs:
  `~/Library/Logs/llm-stats/server.log`.
- **Linux** — a systemd **user** unit (`~/.config/systemd/user/llm-stats-server.service`)
  with `Restart=on-failure`. Logs: `journalctl --user -u llm-stats-server`.
  Optional `loginctl enable-linger $USER` keeps it running after logout.
  For a system-wide daemon instead, use the `.deb` below.
- Both run with `server/` as the working directory, so the root `.env` is
  loaded exactly like `make run` (quote the Argon2 hash there). The installer
  builds the release binary if it is missing.
- **QwenCloud (`bl`)**: launchd/systemd user units do not inherit your shell
  `PATH`, so the installer resolves `bl` and `node` at install time and bakes
  them into the unit. Re-run `make service-install` after installing or
  upgrading bailian-cli / changing the nvm node version.
- Stop any manually started server first if it already binds the same port.
- The installer scripts also work standalone:
  `./scripts/install-macos-service.sh {install|uninstall|restart|status|logs}`
  (same for `install-linux-service.sh`).

## Optional: native `.deb` deployment

The Docker Compose path above is the recommended runtime. If you prefer a
systemd service on the host, the same server can be installed from a `.deb`.

### One command, no Docker

On the target host (Ubuntu 22.04 / 24.04 / 26.04 LTS, Debian 12+), as a normal
user with sudo:

```bash
git clone <this repo> && cd llm-stats
./scripts/install-bare.sh --domain stats.example.com
```

It installs build dependencies, Rust and `cargo-deb`, builds the package on that
host, `apt install`s it, generates `MASTER_KEY` / `CLIENT_API_TOKEN`, prompts for
the dashboard password, writes the local-database settings, enables the unit,
waits for `/api/v1/health`, opens `ufw`, and appends a Caddy site block that
reverse-proxies `127.0.0.1:8080`. It is idempotent: an existing secret, an
existing `ADMIN_PASSWORD_HASH`, or a Caddy block already serving your domain are
left untouched.

```bash
./scripts/install-bare.sh --dry-run --domain stats.example.com   # show, change nothing
./scripts/install-bare.sh --skip-build --no-caddy                # reuse an existing .deb
```

Requirements it does not satisfy for you: a DNS record for `DOMAIN` and open
80/443 — ACME cannot complete otherwise. If Cloudflare proxying is on, set the
record to DNS-only until the certificate is issued.

### Build

On macOS:

```bash
DOCKER=1 make deb          # release, Ubuntu 22.04, glibc <= 2.35
DOCKER=1 make deb-debug    # debug symbols, separate output directory
make deb-arm64             # arm64 release .deb via Docker
make deb-amd64             # amd64 release .deb via Docker
make deb-all-arch          # both architectures
DBGSYM=1 make deb          # also produce a -dbgsym.ddeb
```

On Linux with `cargo-deb` installed natively:

```bash
cargo install cargo-deb --version 3.7.0 --locked
make deb                   # native, no Docker
```

Output directories:

- release: `server/target/<triple>/debian/`
- debug: `server/target/<triple>/debian-debug/`

`cargo-deb` takes `Version:` from `[package] version` plus `revision` in
`[package.metadata.deb]` (default `1`). Bump that revision for every rebuild
you publish; do not put a git hash in `Version:` because Debian's ordering is
lexicographic.

`deb-publish` uploads **only** the current release `.deb`:

```bash
make deb-publish DEB_PUBLISH_HOST=user@host DEB_PUBLISH_PATH=/srv/debs
```

### Native builds on a newer release: use `deb-host`

Plain `make deb` verifies the package against `DEB_GLIBC_MAX=2.35`. That floor is
the point when the package is *built on jammy and installed elsewhere*; building
natively on Ubuntu 26.04 legitimately links against a newer glibc, and the check
then fails even though the package is destined for that very machine. Use:

```bash
make deb-host      # floor comes from `ldd --version` on this host
```

If you want a package that still installs on older hosts, build it in the pinned
builder instead (`DOCKER=1 make deb` or `make deb-amd64`).

### Install (manual)

```bash
sudo dpkg -i llm-stats-server_0.1.0-1_arm64.deb
sudoedit /etc/llm-stats/llm-stats-server.env
sudo systemctl enable --now llm-stats-server
sudo systemctl status llm-stats-server
```

The package:

- installs `/usr/bin/llm-stats-server` and a systemd unit;
- creates the `llmstats` system user and `/var/lib/llm-stats`;
- ships `/etc/llm-stats/llm-stats-server.env` as a conffile (never overwritten
  on upgrade);
- does **not** start the service automatically, because the env file must be
  configured first.

Set in that file for a bare-metal host:

```bash
TURSO_DATABASE_URL=file:/var/lib/llm-stats/llm-stats.db
BIND_ADDR=127.0.0.1:8080        # Caddy terminates TLS on the same host
COOKIE_SECURE=true
HOME=/var/lib/llm-stats         # Qwen `bl` OAuth sessions live below this
```

### TLS without Docker

Certificates are obtained by Caddy itself: a bare hostname as the site address
turns on Automatic HTTPS, Caddy solves ACME challenges against Let's Encrypt
(falling back to ZeroSSL) and renews at two thirds of the certificate lifetime.
Nothing cron-like is involved, and the private key never leaves the host.

The Ubuntu archive ships **Caddy 2.6.2** on both 24.04 and 26.04 (verified), which
is a 2023 build for a public TLS terminator. `install-bare.sh` therefore prefers
the official repository (2.11.x, `any-version`, distribution-independent) and only
falls back to the distro package. To do it by hand:

```bash
sudo apt install -y debian-keyring debian-archive-keyring apt-transport-https
curl -1sLf https://dl.cloudsmith.io/public/caddy/stable/gpg.key \
  | sudo gpg --dearmor -o /usr/share/keyrings/caddy-stable-archive-keyring.gpg
curl -1sLf https://dl.cloudsmith.io/public/caddy/stable/debian.deb.txt \
  | sudo tee /etc/apt/sources.list.d/caddy-stable.list
sudo chmod o+r /usr/share/keyrings/caddy-stable-archive-keyring.gpg \
              /etc/apt/sources.list.d/caddy-stable.list
sudo apt update && sudo apt install -y caddy
```

Issued material lives under Caddy's data directory — for the packaged service that
is `/var/lib/caddy/.local/share/caddy` (the `caddy` system user's home), with ACME
certificates below `certificates/acme-v02.api.letsencrypt.org-directory/<domain>/`.

To see what is happening or what went wrong, watch the service rather than the
files:

```bash
journalctl -u caddy -f          # issuance attempts, challenge errors, renewals
sudo -u caddy caddy validate --config /etc/caddy/Caddyfile
```

Two operational constraints worth knowing before you rely on this:

- **Only HTTP-01 and TLS-ALPN-01 are available** with the official packages, so
  ports 80 and 443 must be reachable from the public internet. **DNS-01 (and
  therefore wildcard certificates) needs a DNS provider plugin**, which means
  building with `xcaddy`; neither the distro nor the official package includes one.
- **Let's Encrypt rate limits apply.** A validation failure is free to retry, but
  duplicate-issuance and registration limits can block a host for up to a week.
  While testing, point Caddy at the staging CA instead of requesting real certs
  repeatedly:

  ```caddyfile
  {
      email you@example.com          # expiry notices (global block, top of file)
      cert_issuer acme {
          ca https://acme-staging-v02.api.letsencrypt.org/directory
      }
  }
  ```

  `install-bare.sh` adds the `email` line for you when `ACME_EMAIL` is set, and
  only when the file has no global options block yet (a second one is a parse
  error).

The repository `Caddyfile` reads its upstream from `{$LLM_STATS_UPSTREAM:127.0.0.1:8080}`:
Docker Compose sets `LLM_STATS_UPSTREAM=llm-stats:8080` (service name), while a
bare-metal install gets the `127.0.0.1:8080` default. Both forms were validated
with `caddy validate`. `install-bare.sh` writes its own site block, so you do not
have to edit the repository Caddyfile by hand.

### Runtime dependencies on the host

The `.deb` does not bundle Node.js or `bl`, and it needs `ca-certificates`
(pulled automatically):

```bash
curl -fsSL https://deb.nodesource.com/setup_22.x | sudo -E bash -
sudo apt-get install -y nodejs
sudo npm install -g bailian-cli@2.18.2       # same pin as server/Dockerfile
sudo mkdir -p /var/lib/llm-stats/qwen/account-a
sudo chown -R llmstats:llmstats /var/lib/llm-stats/qwen
sudo -u llmstats HOME=/var/lib/llm-stats/qwen/account-a \
    bl auth login --oauth --console-site international --no-browser
```

Only QwenCloud accounts need this; Ollama, DeepSeek, Kimi, Kimi For Coding,
MiMo, MiniMax, Z.ai and OpenCode Go are plain HTTPS calls from the binary.

`bailian-cli` is pinned to **2.18.2** (the same pin as `server/Dockerfile`) because
the adapter parses its stdout. `bl update` moves you to whatever is current —
2.21.0 at the time of writing — and a changed payload shape surfaces as a broken
account, not a warning. To evaluate a newer release safely, run exactly what the
server runs and compare the keys:

```bash
sudo -u llmstats HOME=/var/lib/llm-stats/qwen/account-a \
  bl usage token-plan --output json
```

The adapter needs at least one of `per1MonthPercentage` / `per1WeekPercentage` /
`per5HourPercentage` — a **used** ratio, so `0.48` means 48% consumed and the card
shows 52% remaining — plus `hasQuotaData: true`, and it reads
`per1MonthResetTime` as epoch **milliseconds**. Non-JSON noise around the payload
(an `UPDATE_AVAILABLE` banner, which 2.18.2 prints on every run) is tolerated; a
renamed field is not.

### Why `DOCKER=1` for `.deb` on macOS?

Ubuntu 22.04 (`jammy`) guarantees a glibc floor of 2.35, so the package works
on 22.04 and 24.04 hosts. Building on macOS or on a newer distro can silently
raise the minimum glibc (or fail because `dpkg-deb`/cross-linkers are
missing). `scripts/verify-deb-glibc.sh` checks the generated package.

## Makefile reference

| Target | Purpose |
|---|---|
| `help` | list targets and detected values |
| `doctor` | Rust/Docker/node/bl/Swift/version diagnostics |
| `all` | `lint + check + test` |
| `build` / `release` | debug / release server build |
| `test` | `cargo test --all-targets` |
| `lint` | `cargo clippy --all-targets -- -D warnings` |
| `check` | `cargo check --all-targets` |
| `fmt` | `cargo fmt --all` |
| `run` | run the server |
| `clean` | cargo clean + macOS build outputs |
| `deb` / `deb-debug` | release / debug `.deb` |
| `deb-amd64` / `deb-arm64` / `deb-all-arch` | Docker cross-arch `.deb` |
| `deb-publish` | upload current release `.deb` via scp |
| `docker-build` / `up` / `down` / `logs` / `ps` / `restart` / `deploy` | Compose stack |
| `macos-build` / `macos-app` / `macos-run` | SwiftUI client |

Useful variables:

```text
DOCKER=1            build .deb inside Ubuntu jammy
DBGSYM=1            produce a separate debug-symbols .ddeb
DEB_ARCH=...        Rust target triple
DEB_UBUNTU=jammy    packaging base image
DEB_GLIBC_MAX=2.35  glibc guard
TARGET_PLATFORM=... Compose server platform
```

## Security checklist

- [ ] `.env` is `0600`, not committed, and backed up securely.
- [ ] `.secrets/admin_password_hash` is `0600`, not committed, and exists before `make up`.
- [ ] `DOMAIN` resolves to the VPS and Caddy serves valid HTTPS.
- [ ] Only SSH, 80/tcp, 443/tcp and 443/udp are exposed.
- [ ] Admin password is strong; Argon2id hash is quoted in `.env`.
- [ ] `CLIENT_API_TOKEN` and `MASTER_KEY` are random 32-byte values.
- [ ] `MASTER_KEY` is backed up; provider secrets were added after it was set.
- [ ] Turso token is scoped to the database and stored only in `.env`.
- [ ] Remote Turso (`CARGO_FEATURES=turso-remote`) is enabled only if actually
      used; the default local-file build excludes the older libsql TLS stack.
- [ ] Qwen auth volume is treated as sensitive.
- [ ] The Docker group is treated as root-equivalent (or use rootless Docker).
- [ ] Caddy and server log rotation is enabled (compose already sets it).

## Troubleshooting

| Symptom | Check |
|---|---|
| Caddy cannot get a certificate | DNS points to the VPS, ports 80/443 open, Cloudflare proxy off, `docker compose logs caddy` |
| `502 Bad Gateway` | `docker compose ps`; server unhealthy; `docker compose logs llm-stats` |
| Server exits at startup | Missing/empty required env vars; `docker compose logs llm-stats` |
| `401 Unauthorized` | Wrong `CLIENT_API_TOKEN`; quotes/whitespace in `.env`; test with `curl -H "Authorization: Bearer <token>"` |
| Qwen `re-auth required` | Session expired; rerun `bl auth login` with the account's `home` |
| Qwen `bl` cannot write its session | Named volume should be UID/GID 10001; for bind mounts `chown -R 10001:10001` |
| Qwen `bl` not found in `.deb` | Install Node.js + `bailian-cli` on the host, or use Docker Compose |
| Qwen `uv_interface_addresses returned Unknown system error 97` | `EAFNOSUPPORT`: the unit denied `AF_NETLINK`, which `getifaddrs()` needs. Fixed in the packaged unit; on an older install add `RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX AF_NETLINK` via `systemctl edit llm-stats-server`, then `daemon-reload` and restart |
| `.deb` requires newer glibc | Build with `DOCKER=1 make deb` (Ubuntu 22.04), not on 24.04/macOS directly |
| Compose pulls arm64 on amd64 | Set `TARGET_PLATFORM=linux/amd64` |
| macOS/Android app cannot connect over HTTP | Use HTTPS in production; only local hosts (loopback, private/LAN IPs, `.local`) may use cleartext HTTP in the apps |
| Turso errors | Verify `TURSO_DATABASE_URL` and `TURSO_AUTH_TOKEN`; migrations run automatically |

## License

MIT. See [`LICENSE`](LICENSE).
