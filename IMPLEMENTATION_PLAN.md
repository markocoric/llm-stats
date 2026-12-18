# `llm-stats` — Implementation Plan & API Research Findings

> **Purpose:** Self-hosted multi-subscription LLM quota & balance tracker consisting of:
> 1. **Cloud Server (`server/`):** Rust (`axum` + `tokio` + `reqwest`) backend + **Turso (`libsql`)** database + embedded **Web Dashboard** (single `linux/arm64` binary/container behind Caddy HTTPS).
> 2. **macOS Menu Bar App (`macos/`):** Pure **Swift / SwiftUI (`MenuBarExtra`)** client that queries the cloud server API (no provider keys stored locally).
>
> **Multi-Subscription First:** Every provider supports **N subscriptions/accounts** (e.g., 2+ Ollama accounts, DeepSeek, QwenCloud Token Plan, and future providers).

---

## 1. Provider API Research Findings

> **Planned providers:** research for Kimi (PAYG + For Coding), Z.ai (GLM
> Coding Plan), Xiaomi MiMo, MiniMax, OpenCode (Go/Zen) and Mistral lives in
> [`docs/provider-research.md`](docs/provider-research.md). Kimi, Kimi For
> Coding, Z.ai, Xiaomi MiMo, MiniMax, OpenCode Go and Mistral are implemented;
> OpenCode Zen is still research only.

### 1.1 DeepSeek — Official REST API (Verified)
- **Endpoint:** `GET https://api.deepseek.com/user/balance`
- **Auth:** `Authorization: Bearer <DEEPSEEK_API_KEY>`
- **Response Schema:**
  ```json
  {
    "is_available": true,
    "balance_infos": [
      {
        "currency": "USD",
        "total_balance": "110.00",
        "granted_balance": "10.00",
        "topped_up_balance": "100.00"
      }
    ]
  }
  ```
- **Notes:**
  - Monetary values are returned as **strings** (`"110.00"`) — parse carefully (use `f64` or fixed-point cents / `rust_decimal` for display, never panic on malformed strings).
  - `balance_infos` is an array (can contain `USD`, `CNY`, or both).
  - Does not provide historical usage endpoints; history is built from our periodic snapshots in Turso.

---

### 1.2 Ollama (Ollama Cloud) — Official REST API (Verified)
- **Auth:** `Authorization: Bearer <OLLAMA_API_KEY>`
- **Endpoint 1 — Balance:** `GET https://ollama.com/api/balance`
  - **Standard Plan Response Schema:**
    ```json
    {
      "included": {
        "balance_usd": 72.5,
        "allowance_usd": 100.0,
        "period": {
          "from": "2026-09-15T09:30:00Z",
          "until": "2026-10-15T09:30:00Z"
        }
      },
      "purchased": {
        "balance_usd": 25.0
      }
    }
    ```
  - **Legacy Plan Response Schema (must also be supported via untagged enum / optional fields):**
    ```json
    {
      "included": {
        "session": {
          "remaining_percent": 75,
          "resets_at": "2026-10-01T07:00:00Z"
        },
        "weekly": {
          "remaining_percent": 40,
          "resets_at": "2026-10-05T00:00:00Z"
        }
      },
      "purchased": {
        "balance_usd": 25.0
      }
    }
    ```
- **Endpoint 2 — Usage History:** `GET https://ollama.com/api/usage?range=24h` (supports `24h`, `7d`, `30d`)
  ```json
  {
    "range": "24h",
    "scope": "self",
    "granularity": "hour",
    "from": "2026-09-30T02:00:00Z",
    "until": "2026-10-01T02:30:00Z",
    "totals": {
      "request_count": 15,
      "usage_usd": 0.01718,
      "input_tokens": 106000,
      "cached_input_tokens": 46000,
      "output_tokens": 13600
    },
    "buckets": [
      {
        "from": "2026-09-30T12:00:00Z",
        "until": "2026-09-30T13:00:00Z",
        "request_count": 4,
        "usage_usd": 0.0052,
        "input_tokens": 24000,
        "cached_input_tokens": 0,
        "output_tokens": 3200
      }
    ]
  }
  ```
- **Notes:**
  - Included plan credits are consumed before `purchased.balance_usd`.
  - Because the user has **2 Ollama subscriptions**, each Ollama account is stored as its own row in `accounts` with its own API key and label.

---

### 1.3 QwenCloud Token Plan (Personal, Singapore `ap-southeast-1`) — Verified via `bl` CLI
> **Phase 0 Verified (2026-12-07):** `bl usage token-plan --output json` works for **International / Singapore Personal Token Plan** using `bl auth login --oauth --console-site international --no-browser`.

- **Command:** `bl usage token-plan --output json`
- **Auth:** `bl auth login --oauth --console-site international --no-browser` (OAuth 2.0 PKCE → STS session stored by `bl`, distinct from `sk-sp-...` inference key)
- **Verified JSON Output:**
  ```json
  {
    "per1MonthPercentage": 0.36755541402814196,
    "per1MonthResetTime": 1798300800000,
    "hasQuotaData": true
  }
  ```
- **Field Notes (Verified against `bl usage token-plan` human output):**
  - `per1MonthPercentage`: **ratio (`0.0..=1.0`) of USED monthly quota** (e.g., `0.367555...` = `36.8% used`).
    - Normalize as: `unit = "PERCENT"`, `limit_total = 100.0`, `used = per1MonthPercentage * 100.0`, `remaining = (1.0 - per1MonthPercentage) * 100.0` (clamped to `0.0..=100.0`).
  - `per1MonthResetTime`: Unix epoch in **milliseconds** (`1798300800000` → `2026-12-26T16:00:00Z`, i.e. `17:00:00` CET; convert to RFC3339 UTC for `snapshots.reset_at`).
  - `hasQuotaData`: boolean (`false` → treat as no quota data / warning).
  - Also support optional `per5HourPercentage` / `per7DayPercentage` / `per1WeekPercentage` fields if Alibaba returns them on other tiers.

- **Implementation Strategy in Rust (`server/src/providers/qwen.rs`):**
  - Primary mode `bl_cli`: execute `bl usage token-plan --output json` via `tokio::process::Command` with a strict 15s timeout, `kill_on_drop(true)`, and clean error handling if OAuth session expires (surface `"re-auth required"` in `error_message`).
  - `Dockerfile` (`linux/arm64`) installs Node.js + `bailian-cli` (`bl`) and mounts a persistent volume for `bl` auth state (or reads `config_json` profile name so multiple Qwen accounts can be isolated via `HOME` / config profile).

---

## 2. System Architecture

```text
┌──────────────────┐
│ DeepSeek API     │───┐
├──────────────────┤   │   Periodic Poller (tokio interval)
│ Ollama API (xN)  │───┼──▶  ┌────────────────────────────────────────────┐
├──────────────────┤   │     │  llm-stats-server (Rust / Axum / arm64)    │
│ Qwen Token Plan  │───┘     │  - Provider Trait (ollama, deepseek, qwen) │
└──────────────────┘         │  - AES-256-GCM Secret Encryption           │
                             │  - Embedded Web Dashboard (rust-embed)     │
                             └───────────────┬──────────────┬─────────────┘
                                             │              │
                                  libsql     ▼              │ HTTPS (Caddy)
                             ┌───────────────────┐          ├──────────────▶ Browser (Web Dashboard)
                             │   Turso Database  │          │
                             │ (accounts,        │          └──────────────▶ macOS Menu Bar App
                             │  snapshots,       │                           (Pure SwiftUI + Keychain)
                             │  usage_buckets)   │
                             └───────────────────┘
```

### Security Model
- **Zero provider keys on client devices:** All provider API keys (`Ollama`, `DeepSeek`, `Qwen`) live only on the server and are encrypted at rest in Turso using **AES-256-GCM** with a 32-byte `MASTER_KEY` environment variable (nonce stored alongside ciphertext).
- **Two clean auth boundaries on the server:**
  1. **Web Dashboard:** Single admin password (`ADMIN_PASSWORD_HASH` via Argon2id) → `HttpOnly; Secure; SameSite=Strict` signed session cookie.
  2. **API for Swift Menu Bar App & scripts:** Static `Authorization: Bearer <CLIENT_API_TOKEN>` (constant-time comparison via `subtle::ConstantTimeEq`).
- **HTTPS:** Terminated by **Caddy** in `docker-compose.yml` (automatic Let's Encrypt once a domain is pointed at the arm64 VPS).

---

## 3. Repository Structure

```text
llm-stats/
├── IMPLEMENTATION_PLAN.md
├── README.md
├── docker-compose.yml            # llm-stats-server + Caddy (arm64 ready)
├── Caddyfile                     # Reverse proxy with automatic TLS
├── .env.example                  # All required env vars documented
├── server/                       # Rust workspace / crate
│   ├── Cargo.toml
│   ├── Dockerfile                # Multi-stage linux/arm64 build (+ optional bl CLI)
│   ├── migrations/
│   │   └── 001_initial.sql       # Turso / libSQL schema
│   ├── src/
│   │   ├── main.rs               # Entrypoint, graceful shutdown, router + poller
│   │   ├── config.rs             # Env config validation (fail-fast on missing keys)
│   │   ├── crypto.rs             # AES-256-GCM encrypt/decrypt for stored API keys
│   │   ├── db/
│   │   │   ├── mod.rs            # Turso/libsql connection (remote + local fallback)
│   │   │   ├── accounts.rs       # CRUD for accounts
│   │   │   └── snapshots.rs      # Insert/query snapshots & history
│   │   ├── providers/
│   │   │   ├── mod.rs            # Provider trait + unified NormalizedSnapshot model
│   │   │   ├── deepseek.rs       # DeepSeek /user/balance adapter
│   │   │   ├── ollama.rs         # Ollama /api/balance + /api/usage adapter
│   │   │   └── qwen.rs           # Qwen Token Plan (Singapore) adapter
│   │   ├── poller.rs             # Background tokio task + on-demand refresh trigger
│   │   ├── auth.rs               # Bearer token + Web session cookie middleware
│   │   └── routes/
│   │       ├── mod.rs
│   │       ├── api.rs            # /api/v1/summary, /accounts, /history, /refresh
│   │       └── web.rs            # Embedded static assets (rust-embed)
│   └── web/                      # Lightweight frontend (embedded into Rust binary)
│       ├── index.html
│       ├── app.js
│       └── styles.css
└── macos/                        # Pure Swift / SwiftUI Menu Bar App
    ├── Package.swift             # Or Xcode project (macOS 14+ Sonoma / 15+ Sequoia)
    └── Sources/LLMStatsMenuBar/
        ├── LLMStatsApp.swift     # @main App with MenuBarExtra (.window style)
        ├── Models.swift          # Codable structs matching /api/v1/summary
        ├── APIClient.swift       # URLSession async/await client
        ├── KeychainStore.swift   # Security.framework Keychain wrapper for token
        ├── StatusViewModel.swift # @Observable polling loop & state
        ├── MenuBarView.swift     # Popover UI: grouped by provider, progress bars, alerts
        └── SettingsView.swift    # Server URL, Bearer Token, refresh interval, thresholds
```

Planned third client (see `docs/android-app-plan.md`):

```
└── android/                      # Kotlin / Jetpack Compose client
    ├── gradle/libs.versions.toml # Pinned versions, Makefile-style single source
    └── app/src/main/kotlin/com/llmstats/android/
        ├── domain/               # Badge.kt, Format.kt, ProviderCatalog.kt (parity with macOS)
        ├── data/                 # OkHttp client, DTOs, cache, DataStore, Keystore token
        ├── sync/                 # WorkManager periodic sync (no always-on FGS)
        ├── notify/               # Persistent badge notification + alert channel
        └── ui/                   # Status list, account detail, settings
```

---

## 4. Database Schema (Turso / libSQL)

`server/migrations/001_initial.sql`:

```sql
CREATE TABLE IF NOT EXISTS accounts (
    id                TEXT PRIMARY KEY,              -- UUIDv4
    label             TEXT NOT NULL,                 -- e.g. "Ollama Personal", "Ollama Work", "Qwen SG"
    provider          TEXT NOT NULL,                 -- 'ollama' | 'deepseek' | 'qwen_token_plan'
    encrypted_secret  TEXT NOT NULL,                 -- base64(nonce || ciphertext) via AES-256-GCM
    config_json       TEXT NOT NULL DEFAULT '{}',    -- provider-specific options (e.g. region, mode)
    warn_threshold    REAL,                          -- optional low-balance or low-percent warning threshold
    enabled           INTEGER NOT NULL DEFAULT 1,
    sort_order        INTEGER NOT NULL DEFAULT 0,
    created_at        TEXT NOT NULL,                 -- RFC3339 UTC
    updated_at        TEXT NOT NULL                  -- RFC3339 UTC
);

CREATE TABLE IF NOT EXISTS snapshots (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id        TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    fetched_at        TEXT NOT NULL,                 -- RFC3339 UTC
    status            TEXT NOT NULL,                 -- 'ok' | 'error'
    error_message     TEXT,

    -- Normalized primary metric (e.g. remaining USD, remaining credits, or remaining %)
    unit              TEXT NOT NULL,                 -- 'USD' | 'CNY' | 'CREDITS' | 'PERCENT'
    remaining         REAL,                          -- current remaining balance / quota
    limit_total       REAL,                          -- plan allowance / total quota (nullable for PAYG)
    used              REAL,                          -- used amount in current window (if known)
    secondary_balance REAL,                          -- e.g. Ollama purchased_usd or DeepSeek granted_balance
    secondary_label   TEXT,                          -- e.g. 'purchased_usd', 'granted_balance'
    reset_at          TEXT,                          -- RFC3339 UTC when plan window resets (if applicable)

    -- 24h usage summary (populated for Ollama; computed from snapshot deltas for others)
    usage_24h_usd     REAL,
    usage_24h_tokens  INTEGER,

    raw_json          TEXT NOT NULL                  -- full raw provider payload for debugging/future fields
);

CREATE INDEX IF NOT EXISTS idx_snapshots_account_time
    ON snapshots(account_id, fetched_at DESC);
```

### Turso Connection Modes
- **Production:** `TURSO_DATABASE_URL=libsql://<db>-<org>.turso.io` + `TURSO_AUTH_TOKEN=<token>` via `libsql::Builder::new_remote(...)`.
- **Local Dev / Tests:** `TURSO_DATABASE_URL=file:./dev.db` via `libsql::Builder::new_local(...)` so developers and CI can run completely offline without touching production Turso.

---

## 5. REST API Contract (`/api/v1`)

All `/api/v1/*` endpoints require either a valid `Authorization: Bearer <CLIENT_API_TOKEN>` header **or** a valid Web Dashboard session cookie.

### `GET /api/v1/health` (Public)
Returns `200 OK` `{ "status": "ok", "version": "0.1.0" }`.

### `GET /api/v1/summary` (Primary endpoint for Web UI & macOS Menu Bar)
```json
{
  "generated_at": "2026-12-07T11:00:00Z",
  "totals_by_currency": {
    "USD": 142.50
  },
  "has_warnings": false,
  "accounts": [
    {
      "id": "uuid-1",
      "label": "Ollama Personal",
      "provider": "ollama",
      "enabled": true,
      "warn_threshold": 10.0,
      "is_warning": false,
      "latest": {
        "fetched_at": "2026-12-07T10:58:00Z",
        "status": "ok",
        "error_message": null,
        "unit": "USD",
        "remaining": 72.5,
        "limit_total": 100.0,
        "used": 27.5,
        "secondary_balance": 25.0,
        "secondary_label": "purchased_usd",
        "reset_at": "2026-12-15T09:30:00Z",
        "usage_24h_usd": 1.42,
        "usage_24h_tokens": 165600
      }
    }
  ]
}
```

### `GET /api/v1/accounts/{id}/history?range=7d`
- Query param `range`: `24h` | `7d` | `30d` (default `7d`).
- Returns time-series array of snapshots for charting.

### `POST /api/v1/accounts`
- Creates a new subscription account (encrypts `secret` before saving to Turso, immediately triggers a background poll).
- Body: `{ "label", "provider", "secret", "config_json", "warn_threshold" }`.

### `PATCH /api/v1/accounts/{id}`
- Updates `label`, `enabled`, `warn_threshold`, `config_json`, or rotates `secret` (only if non-empty).

### `DELETE /api/v1/accounts/{id}`
- Deletes account and cascades snapshots.

### `POST /api/v1/refresh` (and `POST /api/v1/accounts/{id}/refresh`)
- Triggers an immediate poll (rate-limited, e.g., max once per 15s per account) and returns updated summary.

---

## 6. Rust Server Engineering Standards

To keep the Rust server rock-solid in production:
- **Zero-panic production code:** No `.unwrap()` / `.expect()` / unchecked indexing in request handlers, providers, or poller; propagate typed errors via `thiserror` / `anyhow` and return structured JSON errors.
- **Cancellation & timeout discipline:**
  - Shared `reqwest::Client` with explicit connect timeout (5s) and request timeout (15s).
  - Concurrent polling across accounts using `tokio::task::JoinSet` or `futures::stream::buffer_unordered(5)` with per-account isolation (one failing provider never blocks others).
  - Graceful shutdown via `tokio::signal` (`SIGINT`/`SIGTERM`) cancelling the background poller via `CancellationToken`.
- **No secret leakage:** Never log `api_key`, `encrypted_secret`, `MASTER_KEY`, or `CLIENT_API_TOKEN`; implement custom `Debug` redacting secrets.
- **Binary size & arm64 build:**
  - `Cargo.toml` release profile: `lto = "thin"`, `codegen-units = 1`, `strip = true`.
  - Multi-stage `Dockerfile` using `rust:1-bookworm` → `debian:bookworm-slim` (with `ca-certificates`) supporting `--platform linux/arm64`.

---

## 7. Web Dashboard (`server/web/`)

Embedded into the Rust binary via `rust-embed` so deployment is a **single binary** (no Node runtime needed on the VPS):
- **Clean, dark-mode-first UI** (vanilla HTML + modern CSS + lightweight Chart.js CDN or vendored bundle — zero build-step bloat, or optional Vite build if preferred).
- **Views:**
  1. **Overview Grid:** Cards grouped by provider (showing multiple Ollama cards cleanly side-by-side), progress bars for plan allowance vs. remaining, reset countdown, 24h spend badge, and warning highlights.
  2. **History Drawer / Chart:** Clicking any account card expands a 24h / 7d / 30d trend chart from Turso snapshots.
  3. **Manage Subscriptions Modal:** Add / Edit / Pause / Delete subscriptions (including entering new API keys, setting `warn_threshold`, and testing connection).
  4. **Manual Refresh button** + "Last updated X min ago" indicator.

---

## 8. macOS Menu Bar App (`macos/`)

Pure **Swift 5.9+ / SwiftUI** targeting **macOS 14+**:
- **`MenuBarExtra`** with `.menuBarExtraStyle(.window)`:
  - Menu bar icon: SF Symbol (e.g. `gauge.with.dots.needle.67percent`) + optional compact text badge (e.g., lowest warning indicator or total USD).
  - Popover (340px wide):
    - Header: `llm-stats`, last refresh timestamp, Refresh button, Settings gear, Open Web Dashboard button.
    - Grouped list by provider (`Ollama`, `DeepSeek`, `QwenCloud`):
      - Each subscription row shows label, remaining balance / credits, progress bar (when `limit_total` exists), secondary balance (e.g. `+ $25 purchased`), reset countdown, and warning badge if below threshold.
    - Footer: connection status + Quit button.
- **Settings Window:**
  - Server Base URL (stored in `UserDefaults`).
  - Client Bearer Token (stored securely in **macOS Keychain** via `Security.framework`).
  - Refresh interval picker (`1m`, `5m`, `15m`).
  - Optional "Launch at Login" (`SMAppService.mainApp`).
- **Offline / Error handling:** Shows cached last-known values dimmed with an error banner if the VPS is unreachable.

### 8.1 Android Client (`android/`) — first implementation

Full build plan: [`docs/android-app-plan.md`](docs/android-app-plan.md); build and
usage in [`android/README.md`](android/README.md). Section §16 of the plan records
what the first build contradicted and is worth reading before touching the toolchain.

Status: compiles, lints clean, 28 JVM tests green, debug APK builds. Badge parity is
enforced by `tests/badge-cases.json`, read by both the Kotlin and Swift suites.
Not yet verified: any run on a device or against a live HTTPS endpoint.

- Kotlin / Jetpack Compose, `minSdk 26`, `targetSdk 36`, same
  `/api/v1` contract and the same `CLIENT_API_TOKEN` bearer as macOS.
- **Persistent notification** carries the pinned metric (same badge modes as the
  menu bar), the opened screen lists all accounts. Android cannot draw text in
  the status bar, so a Quick Settings tile reuses the same badge code for the
  "always visible" case.
- **WorkManager (15/30/60 min, default 15) + expedited on demand — v0.1 has no
  foreground service at all:** Android 15+ caps `dataSync` services at 6 h/24 h
  and Android 14+ lets users swipe `setOngoing` notifications away. An opt-in
  `specialUse` "live mode" is a later milestone.
- Three surfaces, one source of truth: the persistent notification, a Glance
  Quick Settings tile render from the same published state,
  because Android cannot draw text in the status bar.
- The badge logic is pinned by a shared vector file (`tests/badge-cases.json`) so
  Swift and Kotlin can never drift apart on the number users trust most.
- **Prerequisite:** the phone points at the VPS, and the VPS has no accounts
  until the data is migrated or recreated there (`docs/android-app-plan.md` §2.1).

---

## 9. Work Breakdown for Parallel Execution ("Radni Konji")

### Phase 0 — Provider Smoke Test (Completed for Qwen)
- [x] Verify **Qwen Token Plan (Personal, Singapore)** via `bl usage token-plan --output json` (verified 2026-12-07: returns `per1MonthPercentage`, `per1MonthResetTime` in ms, `hasQuotaData`).
- [ ] Optionally capture 1 redacted sample JSON from `ollama.com/api/balance`, `ollama.com/api/usage?range=24h`, and `api.deepseek.com/user/balance`.

### Track A — Rust Backend Core & Turso (`server/`)
- [x] Initialize Cargo project (`axum`, `tokio`, `reqwest`, `libsql`, `serde`, `aes-gcm`, `argon2`, `rust-embed`, `tracing`, `thiserror`, `chrono`, `uuid`).
- [x] Implement `config.rs`, `crypto.rs` (AES-256-GCM + unit tests), and `db/` (Turso/libSQL migrations + account & snapshot repositories + integration tests against local SQLite).
- [x] Implement `providers/` (`deepseek.rs`, `ollama.rs` supporting both standard & legacy schemas, `qwen.rs` per Phase 0 findings) with unit tests using mocked JSON fixtures.
- [x] Implement `poller.rs` (periodic polling + on-demand rate-limited refresh + graceful shutdown).
- [x] Implement `auth.rs` (Bearer token + Web session cookie) and `routes/api.rs`.

### Track B — Embedded Web Dashboard (`server/web/`)
- [x] Build login screen + main dashboard (`index.html`, `styles.css`, `app.js`) wired to `/api/v1/*`.
- [x] Multi-subscription grouped cards, progress bars, reset countdowns, 24h/7d/30d history chart, and Add/Edit/Delete account modal.
- [x] Embed via `rust-embed` in `routes/web.rs`.

### Track C — macOS Menu Bar App (`macos/`)
- [x] Scaffold Swift Package / Xcode project (`LLMStatsMenuBar`, `LSUIElement = true` so no Dock icon).
- [x] Implement `KeychainStore.swift`, `Models.swift`, `APIClient.swift`, `StatusViewModel.swift`.
- [x] Build `MenuBarView.swift` and `SettingsView.swift`.
- [x] Verify build & run on macOS (`swift build` / Xcode).

### Track D — Deployment & Ops (arm64 VPS)
- [x] Write multi-stage `server/Dockerfile` targeting `linux/arm64` (including `bl` CLI if Phase 0 selects `bl_cli` mode).
- [x] Write `docker-compose.yml`, `Caddyfile`, and `.env.example`.
- [x] Write concise `README.md` with local dev, Turso setup, and VPS deployment steps.

### Phase Final — Review & Polish
- [ ] End-to-end review: Rust zero-panic & cancellation-safety audit, Turso query audit, secret redaction check, Swift Keychain & UI polish, live test with real accounts (2x Ollama, DeepSeek, Qwen Token Plan).

---

## Implementation status (2026-12-07)

- Track A, B, C and D are implemented; the macOS app builds and the production
  image runs with the Compose secret, `bl` CLI, health endpoint, bearer API and
  admin login.
- Verified: 45 Rust unit tests, 11 API integration tests, 5 database tests;
  `cargo clippy --all-targets -- -D warnings`; `swift build` and the bundled
  `.app`; Docker Compose config; Caddyfile validation.
- Verified `.deb` flow: `DOCKER=1 make deb` and `make deb-debug` inside Ubuntu
  22.04 produce `0.1.0-1` arm64 packages; release `libc6 >= 2.34`; debug package
  is separate and contains full debug symbols.
- Not yet done: a live pull with real provider credentials (2× Ollama,
  DeepSeek, Qwen Token Plan) and a visual menu bar interaction test; the macOS
  app's network call and JSON decoding were verified, but the native menu bar
  was not screenshot-tested.
- Intentional deviations: 30d history is bucketed per 6 hours, 7d per hour and
  24h is raw; the Compose deployment keeps the Argon2 hash in a secret file
  because Compose interpolates `$` in `env_file`; the runtime image is based on
  `node:22-bookworm-slim` so the QwenCloud `bl` CLI is included.

