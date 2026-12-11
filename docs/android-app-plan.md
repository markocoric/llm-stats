# Android App Plan — Persistent Quota Notification

> **Status:** plan only, nothing implemented.
> **Date:** 2026-12-08.
> **Goal:** an Android client for the existing `llm-stats` server with a
> persistent notification that shows the *pinned* metric (same idea as the
> macOS menu bar badge), and a full status list of every account when opened.
>
> **Non-goals for v0.1:** account CRUD, provider key management, on-device
> polling of providers. The server stays the only writer and the only holder of
> provider secrets — exactly as in the macOS app.
>
> **Decisions locked (2026-12-08):**
>
> | Topic | Choice |
> |---|---|
> | Reachability | VPS behind Caddy on the public HTTPS domain |
> | Surfaces in v0.1 | **Two**: persistent notification + Quick Settings tile (widget removed 2026-12-10) |
> | Sync interval | User-selectable 15 / 30 / 60 min, **default 15**; optional opt-in live mode |
> | Distribution | Sideload **and** Google Play; F-Droid-friendly so it can come later |
> | Auth | Reuse the existing shared `CLIENT_API_TOKEN` (risk accepted, see §10) |

---

## 0. Parity with the macOS app

| Concern | macOS today | Android v0.1 |
|---|---|---|
| Pinned metric in a strip | Menu bar text `O 81% · 75%` | **Collapsed notification row** (see §1 caveat) |
| Badge modes | `total`, `preferredProvider`, `lowestPercent`, `account` | Same four, ported 1:1 |
| Multi-window display | Every `PERCENT` window, server order, deduped | Same rule, shared vectors (§5) |
| All statuses | SwiftUI popover | Compose screen |
| Refresh | `Timer`, min 30 s, cached summary | `WorkManager` (§3) |
| Auth | `Authorization: Bearer <CLIENT_API_TOKEN>` | Same token, same header |
| Storage | `UserDefaults` + cached JSON | `DataStore` + cached JSON, token in Keystore |

No server API change is required for v0.1 (§10 lists optional additions).

---

## 1. The one platform caveat that changes the design

**Android cannot draw text in the status bar.** macOS gives us a text slot in
the menu bar; Android gives an app only an icon there, and it shows the app's
small icon — not `81% · 75%`. So the pinned metric has to live somewhere else:

| Placement | Can show text? | Always visible? | Cost |
|---|---|---|---|
| **Persistent notification (chosen)** | Yes — collapsed row shows short text | Yes, in the shade (top row, but inside the drawer) | Notification must survive Android 14+ dismissal (§2) |
| Quick Settings tile | Label ≤ 4 chars + state text | Yes, in the QS panel | Tile only refreshes when expanded/tapped |
| Status-bar icon with `setNumber()` | 1–3 digits, launcher-dependent | Partially | Not honoured by most launchers, digits only |
| Live wallpaper / overlay | Yes | Yes | `SYSTEM_ALERT_WINDOW`, battery, Play policy: reject |

**Decision (revised 2026-12-10):** v0.1 ships **two** surfaces on one shared
domain layer — the persistent notification (primary, as requested) and the Quick
Settings tile. The home-screen widget was attempted and removed because HyperOS
refused to render it for a sideloaded debug app (see §17); it is no longer part
of the codebase.

---

## 2. Platform constraints (verified 2026-12-08)

These drive §3. All are current for `targetSdk 36`.

1. **`setOngoing(true)` is no longer non-dismissible.** Since Android 14 the user
   can swipe away an ongoing foreground-service notification (still locked when
   the screen is locked, on *Clear all*, and for `CallStyle`/media/DPC).
   → Do not treat persistence as guaranteed; re-post deliberately (§4.4).
2. **`dataSync` foreground services have a 6 h / 24 h cap** for apps targeting
   Android 15+, with `Service.onTimeout()` required and
   `ForegroundServiceStartNotAllowedException` once exhausted. `BOOT_COMPLETED`
   receivers may not start one at all.
   → An always-on "dataSync service that polls every 5 min forever" is not a
   viable architecture.
3. **`specialUse` foreground services have no OS time cap**, but Google Play
   reviews the declared justification and rejects "we wanted a persistent
   notification".
   → Allowed only behind an explicit opt-in, and it must be justified in the
   Play Console.
4. **`PeriodicWorkRequest` minimum interval is 15 minutes** and runs are deferred
   by Doze; on Android 16 long-running workers can exhaust the job quota.
5. **`POST_NOTIFICATIONS` is a runtime permission** (API 33+). Without it the
   notification is silently dropped, so first-run must request it and settings
   must show its state.
6. **OEM battery killers** (Xiaomi/Huawei/Samsung) can stop workers entirely
   until the app is opened again.
   → Needs an explicit "disable battery optimization" guidance screen, not a
   silent assumption.

**Consequence:** the badge is updated by **WorkManager**, not by an always-on
foreground service. The server already polls providers every 5 minutes
(`POLL_INTERVAL_SECS=300`), and `/api/v1/summary` is a cheap DB read that never
touches providers, so 15-minute client polling costs the user nothing in
freshness that matters (quotas move slowly) and keeps the app out of every FGS
restriction.

---

### 2.1 Deployment prerequisite (blocks M0)

**Decided 2026-12-09: bare-metal install, no Docker.** The server runs from the
`.deb` with systemd on the VPS, TLS is terminated by the distribution's Caddy
package, and `scripts/install-bare.sh` automates the whole chain (it also installs
Rust and `cargo-deb`, because building the package without Docker means building it
on the host).

"Phone talks to the VPS" is a data decision, not only a URL decision:

- Your accounts and snapshots currently live in the **Mac** instance
  (`turso_database_url: "file:./dev.db"` in the running service log).
- The default server build supports **local `file:` databases only**; remote
  Turso is an opt-in compile feature (`make release CARGO_FEATURES=turso-remote`),
  deliberately excluded because the libsql remote transport pulls a TLS stack
  with open advisories.
- So a fresh VPS instance starts with an **empty database** and the phone would
  show nothing.

Choose one before writing Android code:

| Option | How | Trade-off |
|---|---|---|
| **A. VPS becomes the source of truth** | Recreate the accounts on the VPS (provider keys entered once), and point the macOS app at the same URL | One poller, one set of numbers. The VPS also needs the `bl` CLI + per-account `home` for QwenCloud (README §5) |
| **B. Copy the DB to the VPS** | `sqlite3 dev.db ".backup …"` into the container volume, same `MASTER_KEY` | Fastest, but two databases drift unless the Mac stops polling |
| **C. Shared remote Turso** | Build with `turso-remote`, both instances on one database | Cleanest multi-client story, accepts the TLS stack the README excludes |
| **D. Phone reaches the Mac** | Tailscale HTTPS (`tailscale serve`) instead of the VPS | No migration at all, but not the chosen deployment answer |

Recommendation: **A**. Whatever is chosen, document it, because the notification
and the menu bar showing different numbers is the fastest way to lose trust in
the app.

Verification before M0: from a phone on mobile data,
`curl -H "authorization: Bearer $TOKEN" https://stats.<domain>/api/v1/summary`
returns the accounts, and the Caddy access log contains no `authorization`
header.

---

## 3. Sync architecture

```
WorkManager (periodic, 15 min, flex 5 min, network constraint)
   └─> SyncWorker ──> ApiClient ──> GET /api/v1/summary
                        │
                        ├─> Repository ──> cache (JSON) + DataStore
                        │                     └─> Compose StateFlow (UI)
                        └─> QuotaNotifier.update(summary, settings)
```

Triggers, all funnelling into the same worker (one in-flight sync,
`ExistingWorkPolicy.REPLACE` for one-time runs, `KEEP` for the periodic):

| Trigger | Kind | Why |
|---|---|---|
| Boot / app install | periodic resumed | persistence across reboots, no `BOOT_COMPLETED` FGS |
| App opened, pull-to-refresh | one-time expedited | instant feedback |
| Notification `Refresh` action | one-time expedited | no UI needed |
| Connectivity restored | `NetworkCapabilities` observe → one-time | recover after offline |
| Settings changed (URL/token/mode) | one-time + immediate repaint | the badge must change on touch |
| Battery/Doze | periodic as scheduled | accept up to 15 min lag |

State model (`sealed class`, never nullable-by-assertion):

- `Fresh(summary, fetchedAt)`
- `Stale(summary, ageSeconds)` — cached payload, network failed; the badge keeps
  its last value and the expanded text says `synced 2 h ago`, matching
  `Format.relative` in the macOS app.
- `Reauth` — HTTP 401/403: never clear the cache, notification switches to
  `Token rejected — open app`, alerting once.
- `Unreachable` — DNS/timeout/TLS: same cache-preserving behaviour.
- `Empty` — server reachable, zero accounts: point the user at the dashboard.

Retry: exponential backoff via `WorkRequest` backoff criteria; `RETRY` on 5xx and
IO errors, `success()` on 401/403 (do not hammer a bad token), 304 treated as
success (only if ETag is added, §10).

**Interval (locked):** user-selectable **15 / 30 / 60 minutes, default 15**,
applied by re-enqueuing the periodic work. The UI states the honest math:
worst-case freshness is `server poll (5 min) + client interval`, so the default
15 min means "up to ~20 min behind", which the badge shows explicitly as
`synced Xm ago`.

**Optional live mode (off by default):** a `specialUse` foreground service
polling every 5 min, gated behind a settings switch that explains the battery
cost, requires `FOREGROUND_SERVICE_SPECIAL_USE` + a written Play justification
(§13), ignores-battery-optimisation prompt, and degrades to the worker if the
service is killed. `dataSync` is not used at all, so the Android 15 six-hour cap
never applies.

**Every sync republishes both surfaces at once** (notification, tile) from the
same in-memory `SummaryState`, so they can never disagree:

```
SyncWorker ──> Repository.update(state)
                 ├─> QuotaNotifier.render(state)     # ongoing notification
                 └─> StatusTile.update(state)        # label + state, QS refresh
```

Single writer rule mirrors the server design: only the worker writes the cache;
UI only reads `StateFlow`.

---

## 4. Notification design

### 4.1 Channels

| Channel | Importance | Behaviour |
|---|---|---|
| `quota_badge` | `LOW` | silent, ongoing, the persistent metric; no sound, no heads-up |
| `quota_alerts` | `HIGH` | only on a warning *transition*; sound + vibration, auto-cancel |
| `quota_debug` | `MIN` | optional sync failures, off by default |

Channel choice is stable (channel ids never reused with different settings —
Android ignores post-creation changes).

### 4.2 Collapsed row (the "menu bar" equivalent)

- `setContentTitle(badge)` where badge is the exact string `Badge.kt` produces,
  e.g. `O 81% · 75%`, `K 49.59 USD`, `DS 7.56 USD`.
- Small icon: one monochrome/themed vector per provider (`ic_ollama`,
  `ic_deepseek`, `ic_qwen`, `ic_kimi`, `ic_mimo`, `ic_minimax`, fallback
  `ic_gauge`); Android 13+ tints it with the themed-icon pipeline, so the glyphs
  must be solid shapes on transparent, no colour.
- `setColor()` = the provider accent already in `ProviderCatalog`/`PROVIDERS`.
- `setShowWhen(false)`, `setOnlyAlertOnce(true)` so updates never buzz.
- Group: `setGroup("quota")` with the badge as the group summary (no second
  notification from the same sync).

### 4.3 Expanded (`BigTextStyle`)

All statuses, warnings first, then pinned provider, then the rest by
`sort_order`. One line per account:

```
Ollama Personal — 81% · 75% (Weekly resets in 2 d 6 h)
Ollama Backup — 0.00 USD
QwenCloud — 56% (115 k / 200 k tokens)
Kimi — 49.59 USD · 46.59 vouchers
MiniMax Plan — 7% · 78% (Session (5h) resets in 4 h)
—
Total 7.56 USD · 15.00 CNY · synced 3 m ago
```

Rules:
- Secondary balances reuse the server `secondary_label` with the same word map
  as macOS (`purchased`, `granted`, `vouchers`, `gift`); an unmapped label falls
  back to the raw label, never to a guess.
- Windows in non-`PERCENT` units never mix into the percentage part (same guard
  as `percentWindows(of:)`).
- Hard cap ~14 lines, then `+N more` — `BigTextStyle` truncates silently, so
  truncation is computed, not left to the platform. With `MAX_ACCOUNTS = 64` on
  the server, the cap is mandatory.
- `fetched_at` from the server, not device clock, drives "synced Xm ago".

### 4.4 Persistence policy (handling constraint 1 in §2)

`setDeleteIntent()` fires when the user swipes the badge. **Decided 2026-12-09: the
badge is persistent by default**, because "always there" is the product requirement,
so the delete intent reposts from the cached state immediately.

That alone would be a nag machine, so `domain/PinPolicy.kt` bounds it:

- the first `GRACE_DISMISSALS` (3) swipes inside a 120 s burst are answered;
- the fourth rapid swipe is read as a deliberate "leave me alone" and the app stays
  quiet until the next sync, which clears the counter (`SyncWorker` on
  `RenderState.Fresh`);
- the notification's explicit `Hide until next sync` action jumps straight past the
  grace, and is not fought, because `cancel()` does not fire the delete intent.

Verified against current platform behaviour rather than assumed: there is **no**
"ongoing notifications auto-dismiss after 24 h" rule (searched, not found) — the real
constraint is the Android 14 change, and Microsoft's API notes state it precisely:
*"On Android 14 and later, ongoing notifications cannot be dismissed by the user on
locked devices, or by notification listeners, and some notifications (call, device
management, media) cannot be dismissed on unlocked devices."* The exempt categories
are not available to us honestly — claiming `CallStyle` or media to escape dismissal
would be abusing a protected category.

Android 15's notification cooldown was considered and does not apply: it demotes the
*alerting* of repeated notifications, while this badge is silent, `IMPORTANCE_LOW` and
`setOnlyAlertOnce`, so re-rendering it never raises a heads-up.

### 4.5 Alerts

- Compare `is_warning` per account between syncs; alert only on
  `false → true`, with a per-account daily cooldown stored in `DataStore`
  (survives reboots, so a restart cannot re-trigger a storm).
- Notification id = stable hash of account id, so an alert replaces itself
  instead of stacking.
- The alert body names the *binding* window (`warningSubject` port: "Weekly is
  below the warning threshold"), because the primary metric may look healthy.
- Recovery (`true → false`) cancels that account's alert silently.

### 4.6 Lock screen

`VISIBILITY_PRIVATE` with a public version showing only the badge string (it
contains no secrets, but the account labels are private). Ongoing notifications
are non-dismissible while locked (§2 constraint 1), which makes the lock screen the one
place the badge is genuinely sticky.

---

## 4a. Surfaces (as shipped)

The home-screen widget described in earlier revisions was **removed on
2026-12-10** after HyperOS refused to render it for a sideloaded debug app. Its
code, XML resources, manifest receiver and Glance dependency are gone. See §17
for the investigation.

### Quick Settings tile

- Label: `llm-stats`, with the metric in the tile's state text (`"81% · 75%"`)
  because QS labels are truncated aggressively.
- Tapping the tile refreshes (expedited worker); it makes no network call from
  `onClick` beyond enqueuing work.
- `TileService` requires no special permission and does not run in the
  background, so it adds no battery cost.

| Need | Use |
|---|---|
| Visible while the phone is locked or in the shade | Persistent notification |
| One-tap "what is my quota right now" | Quick Settings tile |
| All accounts with windows, resets and history | Status screen in the app |

---

## 5. Badge parity spec and shared vectors

The badge is the product. A Kotlin re-implementation that drifts from Swift is
the main risk, so the rules are ported explicitly and pinned by **shared test
vectors consumed by both test suites**.

New file `tests/badge-cases.json` (repo root, next to `docs/` — a new directory
shared by both clients):

```json
{
  "comment": "Cross-platform badge vectors. Consumed by macos Tests and android JUnit.",
  "cases": [
    {
      "name": "ollama_session_and_weekly",
      "mode": "account",
      "preferredProvider": "ollama",
      "preferredAccountId": "ollama-personal",
      "summary": { "generated_at": "...", "totals_by_currency": {}, "has_warnings": false, "accounts": [ ... ] },
      "expected": "O 98% · 75%"
    }
  ]
}
```

Rules to port from `MenuBarBadge.swift` (line-referenced so the port is auditable):

1. `account` mode: every `PERCENT` window, server order, joined with `" · "`;
   more than one window wins over the raw `remaining` (§114 `accountBadge`).
2. `representsPrimary`: skip a window whose `remaining` matches the primary
   within `0.005` **and** has the same `resetAt` — mirrors server
   `matches_primary`; prevents `98% · 98% · 75%`.
3. `lowestPercent` / `preferredProvider`: use the *lowest* percentage across
   accounts **and** their windows.
4. `total`: `USD` → `CNY` → lowest percent fallback; currency shown with 0
   decimals at ≥ 100, 1 below (`menuBarCurrency`).
5. Percent text: `Int(rounded)` + `%` (no decimals in the strip).
6. Provider codes: `O`, `DS`, `Q`, `K`, `M`, `MM`, `•` fallback.
7. Non-finite values are dropped, never rendered (`isFinite` guards).
8. Empty/absent preferred account falls back to `total`.

Both suites assert the same expected strings from the same JSON, so any future
change to the badge has to be made deliberately on both platforms.

How each suite finds the shared file (no symlinks, nothing generated):

- **Swift** (`macos/Tests/…`): derive the repo root from `#filePath` and append
  `tests/badge-cases.json`. Fails with a clear message if the file is missing, so
  a moved file is loud rather than a silently skipped test.
- **Kotlin** (`android/app/src/test/…`): resolve `projectDir/../../tests/…` from
  the Gradle module, exposed as a system property in `app/build.gradle.kts` so the
  test never hard-codes an absolute path.
- Both must **fail** on a missing file. A skipped parity test is worse than none.

---

## 6. Data layer

- `GET /api/v1/summary` decoded with `kotlinx.serialization` and **every**
  optional field defaulted (`errorMessage`, `remaining`, `resetAt`,
  `secondaryLabel`, `windows`). `windows` may be absent in older server
  versions → default to empty list, not null.
- Money values are `Double?`; treat `null` as "unknown", never `0.0`.
  `is_warning` comes from the server; the client does **not** recompute
  thresholds for alerting (single source of truth), it only uses `warn_threshold`
  for display.
- Cache: last successful `Summary` JSON on disk (Room if we also cache history
  per range, otherwise a single file is enough — prefer the file, less ceremony).
  On cold start paint the cache before the first network call, like the macOS
  cached summary.
- History: `GET /api/v1/accounts/{id}/history?range=24h|7d|30d`, fetched lazily
  on the detail screen only, never by the worker.
- Version skew guard: on an unknown `unit` string or unexpected field, render the
  raw value rather than crashing, and log a non-fatal diagnostic (no tokens).

---

## 7. Module layout and stack

```
android/
  settings.gradle.kts
  build.gradle.kts
  gradle/libs.versions.toml          # version catalog, mirrors Makefile single-source-of-truth style
  gradle.properties
  app/
    build.gradle.kts
    src/main/AndroidManifest.xml
    src/main/kotlin/com/llmstats/android/
      data/      ApiClient.kt SummaryDto.kt Repository.kt CacheStore.kt SettingsStore.kt TokenStore.kt
      domain/    Badge.kt Format.kt ProviderCatalog.kt AlertPolicy.kt SummaryState.kt
      sync/      SyncWorker.kt SyncScheduler.kt BootResumeReceiver.kt
      notify/    QuotaNotifier.kt Channels.kt BadgeActionReceiver.kt IconMap.kt
      tile/      StatusTileService.kt
      ui/        StatusScreen.kt AccountDetailScreen.kt SettingsScreen.kt FirstRunScreen.kt theme/
      MainActivity.kt App.kt
    src/test/kotlin/                 # BadgeTest (shared vectors), FormatTest, AlertPolicyTest, worker tests (Robolectric)
    src/androidTest/kotlin/          # Compose + MockWebServer smoke
```

Choices, with reasons:

- **Kotlin 2.2 + Jetpack Compose (Material 3)**, no XML layouts. Dynamic colour
  on Android 12+ for the theme; provider accents stay fixed so the badge colour
  matches the dashboard.
- **`minSdk 26`, `compileSdk`/`targetSdk 36`.** 26 covers notification channels
  and adaptive icons; it excludes nothing realistic in 2026.
- **OkHttp 5 + kotlinx.serialization + Retrofit** (or plain OkHttp + a typed
  facade; start with OkHttp only, fewer moving parts).
- **WorkManager 2.9+, DataStore (preferences + a file for the cache), Glance**
  only in M7.
- **No Hilt.** One `AppContainer` wired by hand — the app has four
  dependencies; the macOS app has no DI framework either.
- **No Firebase, no analytics, no Play services.** Keeps the APK honest about
  collecting nothing and sideloading trivial.
- R8 full mode on release, `debuggable false`, resource shrinking.

Repo integration:

- `android/` inside the existing repo, `.gitignore` additions:
  `/android/.gradle`, `/android/**/build`, `/android/app/release`, `*.keystore`,
  `local.properties`.
- Makefile targets in the existing style:
  `android-build`, `android-test`, `android-lint`, `android-apk`,
  `android-install`, and a `doctor` line reporting `ANDROID_HOME`/`adb`/JDK 17.
- Version single-source: read `android/gradle.properties` `VERSION_NAME`, and
  assert it starts with the server version (same idea as `check-version`).
- No CI file exists in this repo today; if added later, one job:
  `./gradlew lint test assembleRelease` on JDK 17.

---

## 8. Screens

1. **Status (default)** — the "opened" half of the request. Grouped by provider
   with `ProviderCatalog.order` first, unknown providers appended alphabetically
   (exactly the macOS grouping rule). Per account: label, plan kind
   (`Prepaid` / `Credit plan` / `Time limit`), primary value, progress bar, each
   window with its own bar and reset countdown, secondary balance, `synced Xm
   ago`, error rows in red with the server message. Pull-to-refresh, tap →
   detail.
2. **Account detail** — history chart (Compose `Canvas`, three ranges), window
   table, warn threshold, "Refresh now" (POST `/api/v1/accounts/{id}/refresh`,
   which the server throttles to 15 s — surface 429 as "wait a moment").
3. **Settings** — server URL, token (masked, `FLAG_SECURE` on this screen), test
   connection, badge mode (4), preferred provider + preferred account pickers,
   sync interval (15/30/60 min), `Pin badge`, alert toggles, notification
   permission state, battery-optimization link, tile shortcut, clear
   cache, app version + server version from `/api/v1/health`.
4. **First run** — URL, token, `POST_NOTIFICATIONS` request, badge mode choice.
   Explains plainly that provider keys never leave the server.

Accessibility is not optional here: TalkBack labels on every row
(`"Ollama Personal, 81 percent remaining, weekly window 75 percent, resets in 2
days"`), 200% font scaling without clipping, touch targets ≥ 48 dp, colour is
never the only warning signal (add a `!` glyph), and the notification text is
readable by the system TTS because it is real text, not a custom RemoteView.

---

## 9. Security plan

- HTTPS only. `network_security_config.xml` with `cleartextTrafficPermitted=
  "false"` and no exceptions; LAN-HTTP testing goes through an `debug`-only
  override, never shipped.
- Token: Android Keystore-backed `EncryptedFile` (or `security-crypto`) — not
  `DataStore` plaintext, not a notification extra. `CLIENT_API_TOKEN` grants the
  full write API (create/delete accounts), so a leaked token is a leaked server.
- Never put the token in a URL, in `Logcat`, in an exception message, or in a
  `toString()` of the client. OkHttp logging interceptor in debug builds with an
  `authorization` header redaction; release builds have no body logging.
- `android:allowBackup="false"` + `dataExtractionRules` excluding prefs, cache
  and token from cloud/device transfer — otherwise the token walks out in a
  Google Drive backup.
- Server messages are untrusted display text: rendered as plain text (Compose
  `Text`, never `Html`), and the server already truncates + redacts them
  (`sanitize_error_text`).
- Screenshots blocked on the settings screen (`FLAG_SECURE`); status screen stays
  screenshot-able because it holds no credential.
- Threats to state plainly in the README: **static shared token** (revoking it
  breaks every client — see §10), no per-device auth, no certificate pinning by
  default (pinning is a self-hosted footgun; document how to add it), and a
  LAN/Tailscale deployment still needs a real TLS name.
- Supply chain: version catalog pinned, `./gradlew dependencyUpdates` in the
  release checklist, no transitive Play services.

---

## 10. Optional server work (small, not blocking)

| Item | Why | Cost |
|---|---|---|
| ETag / `If-None-Match` on `/api/v1/summary` | 64 accounts × windows is a real body; 304s make 15-min polling nearly free | ~20 lines, plus tests |
| Per-device client tokens (or a token list with labels/revocation) | Today one bearer token = full write access, shared by the Mac, the phone and scripts; a lost phone revokes everything | **Decision 2026-12-08: not a prerequisite.** v0.1 reuses `CLIENT_API_TOKEN`; the risk is accepted and documented, and this becomes the first server follow-up (M9/M10). Until then: keep the token ≥ 32 chars, never screenshot the settings screen, and rotate on loss |
| `Cache-Control: no-store` already set | Nothing to do; confirms the phone will not cache a stale quota | — |
| Caddy `rate_limit` on `/api/*` | The Android client makes the API internet-reachable by design; a per-IP limit costs nothing and blunts token guessing | ~5 lines in `Caddyfile` |
| Access-log hygiene | Verify Caddy does not log the `authorization` header (it does not by default) and that `llm-stats` logs keep `[REDACTED]` | check only |
| `GET /api/v1/meta` (version, max accounts, poll interval) | Lets the app show "server 0.1.0, poll 5 min" for honest staleness math | nice-to-have |

---

## 11. Testing plan

- **Domain:** `BadgeTest` driven by `tests/badge-cases.json` (§5) — the parity
  guarantee; `FormatTest` for locale/`—`/compact/secondary labels;
  `AlertPolicyTest` for transition-only firing, cooldown across restarts, unit
  mismatch.
- **Network:** `MockWebServer` for 200/304/401/403/429/500/timeout/malformed
  JSON, asserting the cache is preserved on failure and cleared only on explicit
  user action.
- **Worker:** Robolectric + `TestDriver` — success/failure/retry, constraints,
  `REPLACE` vs `KEEP`, boot resume.
- **Notification:** Robolectric assertions on the built `Notification`:
  channel id, ongoing, `onlyAlertOnce`, collapse text = `Badge` output, expanded
  line cap, delete intent, group.
- **UI:** Compose semantics tests (labels exist and are correct), 200% font,
  dark/light, empty + error + stale states.
- **Manual matrix before release:** API 26, 29, 33 (permission denied path), 34
  (ongoing dismissal), 35/36 (`dataSync` caps, themed icons); one Chinese OEM
  (Xiaomi/Huawei) with battery saver on and off; airplane mode; server stopped;
  token rotated on the server; 64 accounts with all windows; device reboot.
- **Battery budget:** measure with `dumpsys batterystats` over 12 h idle with a
  15-min cadence — target < 1%/day. If a device blows that, raise the default
  interval rather than add an FGS.

---

## 12. Milestones

| # | Deliverable | Exit criterion | Est. |
|---|---|---|---|
| M0 | Gradle skeleton, `make android-*`, HTTPS GET with bearer against the VPS | Phone shows real server data | 0.5 d |
| M1 | `Models`/`Format`/`Badge` port + shared vectors | Swift and Kotlin suites pass the same JSON | 1 d |
| M2 | Repository, DataStore, cache, WorkManager, boot | Badge survives reboot; stale state visible | 1 d |
| M3 | Notification: channels, collapsed, expanded, actions, alerts | Matches macOS strings on all real accounts | 1 d |
| M4 | Compose screens + first run + settings | All statuses readable, token stored safely | 2 d |
| M5 | QS tile fed by the same state publish | Badge and tile agree after every sync | 0.5 d |
| M6 | Hardening: Keystore, network config, R8, backup rules, a11y, battery | §11 matrix green, §9 checklist green | 1 d |
| M7 | Release artefacts: signed AAB (Play) + signed APK + SHA256, `make android-apk` | Installable from both paths | 0.5 d |
| M8 | Docs: `android/README.md`, root README section, IMPLEMENTATION_PLAN update | A stranger can build and install it | 0.5 d |

**v0.1 = M0–M8, roughly 8.5 focused days.** Optional opt-in live mode
(`specialUse` FGS) is M9, deliberately outside v0.1 so the first release needs no
foreground-service justification at all.

---

## 13. Pre-release checklist

**Functional**
- [ ] Badge strings identical to macOS on the same live accounts
- [ ] Warning fires once per window per day, recovers silently
- [ ] Stale/reauth states never blank the badge
- [ ] Reboot + long Doze: badge returns without opening the app
- [ ] 64 accounts: no crash, expanded text capped, `+N more` shown

**Platform**
- [ ] `POST_NOTIFICATIONS` requested at first run, graceful when denied
- [ ] No `dataSync` FGS; v0.1 has **no foreground service at all**, so no Play
      FGS justification is required (live mode would be a separate, opt-in M9)
- [ ] `targetSdk 36`, `minSdk 26`, R8 full mode, no lint errors
- [ ] Tile renders from the same published state (test: change the badge
      mode and confirm the tile follows)

**Distribution (sideload + Play now, F-Droid later)**
- [ ] Release signing keys **outside** the repo (`*.keystore` is gitignored);
      upload key separate from the app signing key when Play is used
- [ ] Play artefacts: AAB, data-safety form ("no data collected"), privacy
      policy URL, on-device-storage declaration, `contentRating`, closed-testing
      track first
- [ ] Sideload artefacts: signed APK + published SHA256 + `versionName` in the
      settings screen
- [ ] F-Droid readiness: no proprietary dependencies or SDKs, no GMS, R8 allowed
      but reproducible builds documented, free-software licence stated
      (`LICENSE` exists), no obfuscation of network endpoints, `debuggable false`,
      no bundled telemetry; keep the Gradle build reproducible
      (`./gradlew assembleRelease` twice → identical APK hashes)

**Security**
- [ ] Token unreadable in `adb shell run-as`, absent from logs and backups
- [ ] Cleartext blocked, TLS verification on (no trust-anywhere debug code)
- [ ] `FLAG_SECURE` on settings, screenshots blocked
- [ ] Dependencies pinned, `dependencyUpdates` reviewed

**Docs**
- [ ] `android/README.md`: build, install, Makefile targets, OEM battery caveat
- [ ] Root README + `IMPLEMENTATION_PLAN.md` updated with the Android client
- [ ] Deployment note: the phone must reach the server (Caddy domain / Tailscale)

---

## 14. Risks

| Risk | Impact | Mitigation |
|---|---|---|
| No status-bar text (§1) | The "menu bar" feel is not identical | Shade row + QS tile; set expectations in the README |
| Badge drift vs Swift | Users distrust the number | Shared vector file, both suites |
| OEM killers stop sync | Silent staleness | Stale state in UI + battery guidance + last-sync time in the badge |
| Ongoing notification swiped | Badge "disappears" | Explicit, honest dismissal policy (§4.4) |
| Shared static token leaks | Full server write access | Accepted for v0.1 (§10): Keystore, no backups, `FLAG_SECURE`, rotate on loss; per-device tokens are the first follow-up |
| VPS starts with an empty database | Phone shows nothing and the plan looks broken | §2.1 is a hard prerequisite for M0 |
| Public HTTPS exposure of `/api/v1` | Token guessing and abuse are now internet-visible | Bearer compare is constant-time and the token is high-entropy; add Caddy `rate_limit` on `/api/*`, keep the login throttle, and confirm access logs drop `authorization` |
| Self-hosted URL friction | First-run failures dominate support | Test-connection button with a precise error, HTTPS-only message, plain docs |
| Play review of FGS | Rejected update | Default build has no FGS |

---

## 15. Sources (checked 2026-12-08)

The constraints in §2 were verified against these, and §16 records what the first build contradicted.

- Android 15 behaviour changes (foreground services, `dataSync` timeout,
  `BOOT_COMPLETED` restriction): <https://developer.android.com/about/versions/15/behavior-changes-15>
- Foreground service timeouts (6 h / 24 h, `onTimeout`):
  <https://developer.android.com/develop/background-work/services/fgs/timeout>
- Foreground service types incl. `dataSync`, `specialUse`, `shortService`:
  <https://developer.android.com/develop/background-work/services/fgs/service-types>
- Android 14 non-dismissible notification change (user can dismiss `setOngoing`):
  <https://developer.android.com/about/versions/14/behavior-changes-all>
- Zebra dev blog on persisting FGS notifications and `deleteIntent` practice:
  <https://developer.zebra.com/blog/persisting-fgs-notifications-newer-android-versions>
- `PeriodicWorkRequest` 15-minute minimum, flex intervals:
  <https://developer.android.com/reference/androidx/work/PeriodicWorkRequest>
- Long-running workers and the Android 16 job-quota caveat:
  <https://developer.android.com/develop/background-work/background-tasks/persistent/how-to/long-running>
- Data transfer option matrix (WorkManager vs FGS vs user-initiated job):
  <https://developer.android.com/develop/background-work/background-tasks/data-transfer-options>

---

## 16. Corrections from the first build (2026-12-09)

The plan above was written before any code compiled. These findings came from the
build itself and override the sections they touch.

**Android cannot show text in the status bar** (§1) — confirmed, and v0.1 ships
notification + tile as decided.

**WorkManager smuggles a foreground service into the manifest.** The plan said
"v0.1 declares no foreground-service permission". As built, that was false:
`androidx.work` merges `SystemForegroundService` and its own
`<uses-permission android:name="FOREGROUND_SERVICE">`. Removing the `<service>`
node was not enough, because the merger unions permission lists independently of
components. Both `tools:node="remove"` directives are now in the manifest and the
shipped APK was checked with `aapt2 dump xmltree` — `FOREGROUND_SERVICE` is absent.

**API 37 removed the Tile API this app needs.** `Tile` became final and lost
`setContentText`, `STATE_ALERTABLE` and `update()`; the surviving fields are
`label`, `subtitle` and `stateDescription`. `TileService.requestListeningBroker`
does not exist either — the real name is `requestListeningState`. Verified with
`javap` against both `android-36` and `android-37.0` stubs. This is the concrete
reason for staying on compileSdk 36 rather than adopting the newest BOM.

**`minSdk 26` needs guards inside the tile.** `setSubtitle` is API 29 and
`setStateDescription` is API 30; Lint flagged both as `NewApi`. They are now behind
version checks, which means the tile shows only its label on Android 8–10. That is
a real (acceptable) functional difference that the plan did not anticipate.

**The currency badge was locale-dependent — a live bug in the macOS app.** Writing
the shared vectors exposed that `Format.menuBarCurrency` used `.currency(code:)`,
which on this machine (`en_RS`) renders `7,56 US$` and `49,59 US$`. The existing
Swift tests never caught it because they compared `Format.value(...)` against
`Format.value(...)` — self-referential, so any locale passes. Replaced with an
explicit `Format.compactCurrency` on both platforms. **This changes the installed
menu bar's appearance** for currency badges (`$49.59` → `49.6 USD`); the app has not
been rebuilt/reinstalled yet.

**`setOngoing` dismissal (Android 14+) needs no code beyond the delete intent**, but
the plan's "re-post through a worker when pinned" was simplified: the receiver
re-renders from the cached state directly, and records the dismissal timestamp in
settings so the behaviour survives a reboot.

**Two vector expectations I wrote by hand were wrong, and the test was right.**
`1234.4999` renders `1234 USD` (not `1235`), and `warningSubject` returns `"Below
the warning threshold"` with a capital B, matching the macOS string. Both were
corrected in favour of the implementation.

**Lint `MissingPermission` does not follow data across functions.** A
`Channels.canPost()` guard was not credited; the `checkSelfPermission` call has to sit
in the same method as `notify()`. Kept as written (it also closes a genuine revoke-
between-check-and-post race, wrapped in `runCatching`).

**One lint suggestion broke the build.** `ObsoleteSdkInt` said to merge
`mipmap-anydpi-v26` into `mipmap-anydpi`; AAPT then could not find
`@mipmap/ic_launcher`. The folder was restored.

**Gradle/Kotlin facts worth keeping:**
- the version catalog is *not* in scope inside `settings.gradle.kts`' `plugins {}`;
  declare plugin aliases in the root `build.gradle.kts`;
- `PeriodicWorkRequestBuilder` flex interval is a constructor argument
  `(interval, unit, flexInterval, flexUnit)`, not a setter;
- OkHttp 5's `mockwebserver3` lives in package `mockwebserver3` and uses
  `MockResponse.Builder()`; there is no `setResponseCode`/`shutdown()`;
- `Glance`'s `ColorProvider` wraps a Compose `Color` or a resource id, not a
  `ColorStateList`;
- `TileService` has `onClick()` with no parameters;
- the vectors path from the Gradle module is
  `rootProject.projectDir.parentFile` (module lives in `<repo>/android`).

**Toolchain as shipped:** AGP 8.13.2, Gradle 8.14.8 (wrapper pinned by SHA-256),
Kotlin 2.5.0, Compose BOM 2026.06.00, compileSdk 36, targetSdk 36, minSdk 26,
JDK 17. Result: `assembleDebug`, `lintDebug` and 28 unit tests all green; the badge
vectors pass identically in Swift (14 tests) and Kotlin.

**Still unverified:** nothing has run on a device or against an HTTPS deployment,
and the account-detail history chart is not implemented.

---

## 17. Bare-metal deployment notes (2026-12-09)

Decided: no Docker. The VPS runs the `.deb` under systemd with the distribution's
Caddy package, via `scripts/install-bare.sh` (`make bare-install DOMAIN=...`).

Three defects surfaced while building that path, all silent failure modes:

- **The packaged env file pre-fills a bogus value.**
  `/etc/llm-stats/llm-stats-server.env` ships `TURSO_DATABASE_URL=libsql://CHANGE-ME.turso.io`.
  A "fill only what is empty" configuration pass therefore leaves it in place and
  the service dies at startup connecting to a host that does not exist. The
  installer now treats `CHANGE-ME` as unset and clears `TURSO_AUTH_TOKEN` when it
  switches to a local file database.
- **`make deb` rejects a valid same-host build.** It enforces `DEB_GLIBC_MAX=2.35`,
  which is the guarantee that lets a jammy-built package install on 22.04/24.04.
  Building natively on Ubuntu 26.04 legitimately links against a newer glibc, so the
  check fails a package destined for the very machine it was built on. Added
  `make deb-host`, which takes the floor from `ldd --version`, keeping the check
  useful (a binary needing more glibc than the host has still fails).
- **The repository Caddyfile was Docker-only:** `reverse_proxy llm-stats:8080` is a
  compose service name and does not resolve on a host install. It now reads
  `{$LLM_STATS_UPSTREAM:127.0.0.1:8080}` with compose setting the variable, and both
  modes were checked with `caddy validate` / `caddy adapt` — the colon inside the
  default value parses correctly, which was worth verifying rather than assuming.

Also worth remembering: under `set -euo pipefail`, a statement shaped
`[ -f x ] && . x` does not abort by itself, but as the **last statement of a
function** it makes the function return 1 and the script exits without a message.
Verified in bash, rewritten as explicit `if` blocks, and all 14 installer functions
were checked for the shape.

## 18. History screen (2026-12-11)

**Decision.** The user asked for "history" on Android and chose *"Grafikon po
nalogu (preporuka)"*: a per-account remaining-balance chart, parity with the web
dashboard's History dialog. Tap an account card on Status → a new History screen
on the back stack, with `24h / 7d / 30d` range chips. This is the only new
feature; no server changes and **no new dependency**.

### What already exists (researched, nothing to build on the server)

- `snapshots` table: every 5-minute poll is persisted; retention
  `SNAPSHOT_RETENTION_DAYS` (90 d), cap `MAX_HISTORY_POINTS` (5000).
- `GET /api/v1/accounts/{id}/history?range=24h|7d|30d`, already inside the
  protected `/api/v1` group → same bearer token, no new auth. Downsampling:
  `24h` `Bucket::Raw`, `7d` `Bucket::Hour` (~168 pts), `30d` `Bucket::SixHours`
  (~120 pts). `range_to_days` rejects anything else; the client sends only the
  three known values, so it never produces a 400.
- Response: `{account_id, range, points:[HistoryPoint]}`. `HistoryPoint` is a
  **strict subset** of the Android `Snapshot` model (`fetched_at`, `status`,
  `error_message`, `unit`, `remaining`, `limit_total`, `used`, `usage_24h_usd`,
  `usage_24h_tokens`, `windows`), so points decode straight into the existing
  `Snapshot`; only a thin `HistoryResponse` wrapper is added. `Snapshot` already
  defaults the extra fields (`secondary_balance`, `secondary_label`, `reset_at`)
  and `windows` to empty — `Json { ignoreUnknownKeys = true }` handles either side.
- Web `app.js` (`renderHistory` / `loadHistory`) is the behaviour to mirror:
  filters `status === 'ok' && remaining != null`, plots `remaining`, `PERCENT`
  axis fixed `0..100`, currency/token axis with a 6% grace, `spanGaps: false`
  (error/missing points break the line), provider accent with a vertical
  fill gradient (`accent @0.32 → @0.02`), a `historySeq` stale-response guard,
  "No successful snapshots in this range yet." empty state, and default `7d`.

### What is built on Android

| Layer | File | Change |
|---|---|---|
| domain | `domain/Models.kt` | `HistoryResponse(account_id, range, points: List<Snapshot>)` |
| domain | `domain/History.kt` (new) | `HistoryRange` enum (`24h/7d/30d`, default `7d`); pure `HistoryChartData` + `HistoryResponse.toChartData()` — filter OK points, sort by `fetched_at`, compute y-range and normalized `x/y` per point, keep nullable value for gaps. Pure Kotlin, JVM-testable. |
| domain | `domain/Format.kt` | reuse `dateFrom`; add `axisLabel(epochMillis)` for x-axis / min-max labels (java.time, minSdk 26). |
| data | `data/ApiClient.kt` | `history(accountId, range)` returning a new nested `HistoryOutcome`; generic `call` refactor (`Raw<T>`) so classification (401/403→Unauthorized, 429→Throttled, !2xx→Invalid, `IOException`→Unreachable, parse error→Invalid) is shared with `summary`/`refreshAll` instead of duplicated. |
| data | `data/HistoryLoader.kt` (new) | Thin `suspend fun load(id, range): HistoryOutcome` on `Dispatchers.IO`, reading `serverUrl` + `TokenStore`, with an injectable `clientFactory`. Constructed in `AppRoot` via `remember` — no `AppContainer`/`MainActivity` signature churn. |
| navigation | `ui/AppBackStack.kt` | add `Screen.History`; it is a *pushed* screen, so the existing `BackHandler` + back-arrow rule applies with no new logic. |
| navigation | `ui/AppRoot.kt` | `historyAccount` state + `onAccountClick`; Status tap sets the account and pushes `Screen.History`; TopAppBar title = account label; content branch renders `HistoryScreen`. |
| UI | `ui/status/StatusScreen.kt` | `onAccountClick: (AccountSummary) -> Unit`; make `AccountCard` clickable (whole card, clipped ripple, TalkBack action). |
| UI | `ui/history/HistoryScreen.kt` (new) | range `FilterChip`s, `LaunchedEffect(account.id, range)` load, `historySeq` stale guard, `Loading / Ready / Empty / Error` view state, meta line (`N readings · last 7 days`), provider + unit subtitle. |
| UI | `ui/history/HistoryChart.kt` (new) | custom Compose `Canvas`: 4 horizontal grid lines, area fill (vertical accent gradient) + 2dp line drawn as **segments** so gaps break the line, min/max labels and first/last time labels as plain `Text` overlay. No chart library (deps are pinned against API-37/AGP-9 compileSdk constraints; adding Vico/MPAndroidChart would break the pin). |

### Parity contract with the web

- Same three ranges, same default (`7d`), same "successful snapshots only" rule,
  same `0..100` PERCENT axis, same provider accent from the dashboard palette
  (`ProviderCatalog.accent` / `DashboardColors.providerColor`), same
  `spanGaps` behaviour, same empty text. Tooltips are dropped (a phone chart is a
  glance, not a hover) — the latest value is shown as a headline instead.
- `historySeq` guard translated to Compose: a `remember` sequence counter is
  incremented on every `(account, range)` change; a load only publishes if its
  sequence is still current. This mirrors `loadHistory` and protects against a
  slow `24h` response landing after the user tapped `30d`.

### Navigation (reuses §16's `AppBackStack` fix)

```
Status → (tap account) → History → (swipe/arrow) → Status
```

`Screen.History` is pushed onto the stack, so it automatically gets the
platform back arrow and `BackHandler`; at the root back still belongs to the
system. One `AppBackStackTest` case pins this.

### Tests (JVM, no device)

- `domain/HistoryChartDataTest.kt`: no OK points → `null` (empty state);
  PERCENT axis pinned `0..100`; currency axis with grace; gaps preserved as
  null values; single point; unsorted input sorted by time; monotonic x in 0..1.
- `data/ApiClientTest.kt`: `history()` path/query (`/api/v1/accounts/a1/history?range=7d`),
  200 parses `points` into `Snapshot`, 401/403→Unauthorized, 429→Throttled,
  500→Invalid, malformed→Invalid, blank token→Invalid without a request.
- `data/HistoryLoaderTest.kt`: each `HistoryRange` hits its own `range=` query
  through the real `::ApiClient` factory against MockWebServer; `DEFAULT == 7d`.
- `ui/AppBackStackTest.kt`: History pushed from Status can `pop()` back to Status.

Verification (2026-12-11): `make android-check` clean — `lintDebug`,
**64 JVM tests** (45 existing + 19 new), 14 Swift tests — and
`./gradlew :app:assembleDebug` builds `app-debug.apk`.

### Risks / edges

- A fresh install has no 30d data yet → empty state is expected and worded as
  such, not as an error.
- Blocking OkHttp calls are not interrupted by coroutine cancellation; the
  `historySeq` guard (not cancellation) is what prevents stale paints, matching
  the web. Call timeouts stay at 20 s read / 30 s call.
- Account ids come from the server summary (UUIDs) and are used verbatim in the
  path; no URL-encoding is needed for the server's own contract.
- No home-screen widget, no foreground service, no new permission, no new
  build dependency.
