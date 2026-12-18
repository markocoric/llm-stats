# llm-stats — Android client

Kotlin / Jetpack Compose client for a self-hosted [llm-stats](../README.md) server.
Its job is one number, always visible:

- a **persistent notification** whose collapsed row shows the pinned metric
  (`O 83% · 75%`, `K 49.6 USD`), and whose expanded body lists **every** account;
- a **Quick Settings tile** rendering the same value, because Android cannot
  draw text in the status bar;
- a full status screen with per-account quota windows and reset countdowns.

Provider API keys never reach this app. It authenticates with the server's
`CLIENT_API_TOKEN` and only reads `/api/v1/summary`.

## Build

Requirements: JDK 17, Android SDK with `platforms;android-36`, network access on the
first build (Gradle 8.14.8 is fetched by the wrapper and verified against a pinned
SHA-256).

```bash
make android-build       # debug APK
make android-test        # JVM unit tests (incl. the shared badge vectors)
make android-lint        # Android Lint, errors abort
make android-check       # lint + Kotlin tests + Swift tests  ← parity gate
make android-install     # adb install -r the debug APK
make android-clean
```

`ANDROID_SDK_ROOT` defaults to `~/Library/Android/sdk`; override with
`make android-build ANDROID_SDK_ROOT=/path/to/sdk`.

## Connecting it to a server

Settings asks for a host and a token. The host may be entered without a scheme —
`stats.example.com` becomes `https://stats.example.com/api/v1/…`. Cleartext is
blocked by the shipped network security config, so HTTPS is required.

To develop against a local server:

```bash
make run                                   # server on 127.0.0.1:8080
adb reverse tcp:8080 tcp:8080              # device loopback → host
# server URL in the app: http://127.0.0.1:8080
```

`src/debug/res/xml/network_security_config.xml` allows cleartext to loopback and the
emulator host only; the release config has no exceptions.

## Layout

```
app/src/main/kotlin/com/llmstats/android/
  domain/   Badge.kt, BadgeMode.kt, Format.kt, History.kt, ProviderCatalog.kt, Models.kt
  data/     ApiClient.kt, HistoryLoader.kt, SummaryRepository.kt, SettingsStore.kt, TokenStore.kt
  sync/     SyncWorker.kt, SyncScheduler.kt
  notify/   QuotaNotifier.kt, AlertNotifier.kt, Channels.kt, BadgeActionReceiver.kt
  tile/     QuotaTileService.kt
  ui/       MainActivity.kt, AppRoot.kt, AppBackStack.kt, status/, settings/, setup/, history/
```

`domain/` has no Android imports. It is the badge contract and the pure history
chart geometry, and it is what the JVM tests drive.

## Pointing the app at a server

No host or token is committed to this repository.

- **Build-time URL prefill:** set `llmStats.defaultServerUrl=https://your-host` in
  the gitignored `android/local.properties` (or pass
  `-PllmStatsDefaultServerUrl=...`). It becomes `BuildConfig.DEFAULT_SERVER_URL`
  and the setup screen starts with that value; only the token needs typing. The
  token is entered at runtime and stored in the Android Keystore.
- **Smoke test:** `./scripts/android-device-smoke.sh --preflight` verifies the
  server and token **without a device**. Supply them through the environment,
  never through the repo:

  ```bash
  LLM_STATS_SERVER_URL=https://your-host \
  LLM_STATS_TOKEN=... ./scripts/android-device-smoke.sh --preflight
  ```

  `--token-file /path/to/file` and `LLM_STATS_TOKEN_FILE` work too. With no
  `--url`, the script prefers a live local `make run`, then
  `llmStats.defaultServerUrl` from `local.properties`, and fails clearly if
  neither exists. The token is never printed and never a command-line argument.

## Navigation

A single `Scaffold` in `AppRoot` owns Status, Settings, Setup and History. Its
`TopAppBar` changes title and actions per screen, and `contentPadding` is passed
to every screen so edge-to-edge content never sits under the status or navigation
bar. Setup adds `imePadding`.

Navigation is an explicit `AppBackStack` (`ui/AppBackStack.kt`, unit-tested on
the JVM), because Setup is reachable two ways: first run (nothing behind it) and
"Change server" from Settings (Settings is behind it). History is pushed by
tapping an account card on Status. Every screen pushed on the stack gets the
platform back arrow plus `BackHandler`, so a swipe-back gesture returns to the
previous screen instead of finishing the Activity; at the root, back belongs to
the system. Reconfiguring reuses the token already in the Keystore-backed store
(still masked), so changing the host does not require retyping the secret.

## History

Tapping an account card opens `ui/history/HistoryScreen.kt`: a per-account
remaining-balance chart with `24h / 7d / 30d` chips (default `7d`), parity with
the web dashboard's History dialog. It reads
`GET /api/v1/accounts/{id}/history?range=...` through `data/HistoryLoader.kt`
and `ApiClient.history()` — the same bearer token, no new auth, and **no server
change and no new dependency**.

Points decode straight into the existing `Snapshot` model (the server's
`HistoryPoint` is a subset of it). `domain/History.kt` turns the response into
normalized geometry in pure Kotlin; `ui/history/HistoryChart.kt` draws it on a
Compose `Canvas` — four grid lines, a provider-accent line over a vertical fill
gradient, and `spanGaps`-style breaks at failed snapshots. Only `status == "ok"`
readings with a finite `remaining` are plotted; `PERCENT` uses a fixed `0..100`
axis, other units a 6% grace. Loading, empty ("No successful snapshots in this
range yet."), and error states are all explicit. A `historySeq` counter (ported
from `app.js`) discards a slow `24h` response that lands after the user tapped
`30d`. A fresh install legitimately has no 30d data yet.

## Notification

Collapsed: the pinned badge plus a compact summary line
(`6 accounts · 55.8 USD · synced just now`).

Expanded: `NotificationCompat.InboxStyle`, one short row per account with a bold
label, a provider-coloured dot (or a warning glyph) and the value with any extra
PERCENT windows as short numbers. Full secondary balances, plan labels and reset
countdowns stay in the status screen, not in the shade — a `BigTextStyle` line
carrying all of them wrapped into unreadable multi-line paragraphs. Warnings are
listed first and coloured; the list is capped at six rows with an explicit
`+N more` line.

## Colours

The status screen uses the same palette as the web dashboard
(`server/web/assets/styles.css`): fixed dark/light schemes instead of dynamic
Monet colour (which rendered as flat grey on HyperOS), a 3dp left stripe in the
provider accent, accent dots on group headers and account rows, and a progress
bar in that accent. Warnings tint the card but keep the provider stripe. The
per-provider hex values live in `ProviderCatalog.accent` and are shared by the
badge, the notification and the dashboard.

Settings follows the Material 3 preference pattern: `LazyColumn` of `ListItem`
rows with section headers, switches and single-choice `AlertDialog`s, and explicit
`onSurface`/`onSurfaceVariant` text colours so no label disappears against the
fixed palette.

## The badge parity contract

`tests/badge-cases.json` at the repository root holds the expected badge strings.
Both suites read it:

- Swift: `macos/Tests/LLMStatsMenuBarTests/BadgeVectorsTests.swift`
- Kotlin: `android/app/src/test/.../domain/BadgeVectorsTest.kt`

Both **fail** when the file is missing, so a moved file cannot quietly disable the
check. Adding a badge rule means adding a vector and implementing it on both
platforms.

Currency and percentages in the badge are deliberately **locale-independent**:
`Format.compactCurrency` (Kotlin) and `Format.compactCurrency` (Swift) render
`7.56 USD` with a mandatory `.` separator on every device. A localized formatter
would produce `7,56 US$` on a `sr-RS` phone and `$7.56` on an `en-US` Mac, which
makes the number unverifiable and its width unpredictable. The in-app list still
uses localized formatting.

## Provider icons

Provider glyphs in the status screen are monochrome vector drawables converted
from [devicons.io](https://devicons.io) (MIT License). The Xiaomi MiMo glyph
remains from [gokuscraper/ai-icons](https://github.com/gokuscraper/ai-icons)
(MIT License). The original SVGs and the license notice live in `assets/icons/`
at the repository root; the Android copies are `res/drawable/ic_<provider>.xml`.
`ProviderCatalog.iconRes` maps providers to drawables and returns `null` for
unknown providers, which fall back to the accent dot.

## Sync model

WorkManager, no foreground service:

- periodic: user-selected 15 / 30 / 60 min (default 15, WorkManager's floor), with a
  flex window at the end of each interval;
- one-time expedited: app open, pull-to-refresh, notification `Refresh` action,
  settings change;
- `FOREGROUND_SERVICE` is stripped from the merged manifest (`tools:node="remove"`),
  so the Play Console asks for no foreground-service justification.

Persistence: Android 14 lets a user swipe even an `setOngoing(true)` notification on an
unlocked device, so the badge re-posts itself from the delete intent. `PinPolicy`
answers the first three swipes in a burst and then stays quiet until the next sync —
insisting is treated as a real request for silence, and the explicit
"Hide until next sync" action is honored immediately.

Failures never blank the badge. A 401 switches it to `Token rejected`, a network
error to `Offline`, and in both cases the last known values stay on screen with a
`synced … ago` footer.

## Deliberate dependency pins

`gradle/libs.versions.toml` is pinned against each artifact's AAR metadata, not
"latest":

- Compose 1.12 / core 1.19 declare `minCompileSdk=37` and
  `minAndroidGradlePluginVersion=9.1.0`.
- API 37 also **removed `Tile.setContentText`, `Tile.STATE_ALERTABLE` and
  `Tile.update()`** — the QS tile surface this app uses. (`Tile` is final now and
  only exposes `label` / `subtitle` / `stateDescription`.)
- AGP 9 ships built-in Kotlin and crashes with a `BaseExtension`
  ClassCastException if `org.jetbrains.kotlin.android` is applied.

So the project builds against compileSdk 36 with BOM 2026.06.00 (compose ui 1.11.3).
The upgrade path is written at the top of that file.

`minSdk` is 26. `Tile.setSubtitle` (29) and `setStateDescription` (30) are guarded:
on Android 8–10 the tile shows only its label, while the notification still carries
the number.

## Not implemented yet

- Opt-in "live mode" (`specialUse` foreground service, 5 min cadence).
- Per-device tokens server-side; today the shared `CLIENT_API_TOKEN` grants the full
  write API, which is why the app deliberately implements no write endpoints.
- On-device verification against a real deployment: no device or HTTPS endpoint was
  available during development. The badge text, notification body, request
  classification and cache policy are covered by JVM unit tests, but nothing has
  been rendered on hardware or observed through a live Caddy TLS endpoint.
