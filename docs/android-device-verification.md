# Android device verification — 2026-12-10

First run on real hardware. Everything below was observed on the device, not
inferred from JVM tests.

> **Outcome 2026-12-10: the home-screen widget was REMOVED from the codebase.**
> HyperOS would not render it for a sideloaded debug app. Everything in the
> "Widget placeholder on HyperOS" section is retained as the investigation that
> led to that decision; none of it describes the shipped app. The persistent
> notification and the Quick Settings tile remain.

## Production device verification — 2026-12-11

The phone was reconnected over USB (`18c8c2fe`) and the debug APK pointed at the
production deployment. The token was supplied through
`LLM_STATS_TOKEN_FILE` from a temporary file outside the repository and deleted
afterwards; `--preflight` had already confirmed HTTP 200 and 6 accounts with no
device attached.

```bash
LLM_STATS_TOKEN_FILE=/path/to/token ./scripts/android-device-smoke.sh \
    --mode account --account 4b3073e4-528b-4dad-93d1-1692b06efc9f
```

| Check | Observed |
|---|---|
| Server | production HTTPS, 6 accounts; Settings shows `https://llm.coricfamily.com` |
| Badge (Specific account, Ollama Personal) | `O 96% · 39%` — both PERCENT windows, matching the macOS menu bar |
| Collapsed row | `6 accounts · 51.8 USD · synced just now` |
| Expanded body | `android.template=Notification$InboxStyle`, `android.textLines=CharSequence[] (6)`; the screenshot shows six short rows, warnings first and a `Refresh` action — no multi-line wall of text |
| Status screen | fixed dashboard palette (Ollama orange, DeepSeek blue, Qwen purple, MiMo teal), grouped by provider, warning cards in cream |
| Settings | single `Scaffold`, back arrow, `BADGE` / `SYNC` / `NOTIFICATIONS` / `CONNECTION` sections, Material 3 `ListItem` rows and toggles; badge preview `O 96% · 39%` |
| Quick Settings tile | `llm-stats` present and active in the first row; `cmd statusbar add-tile com.llmstats.android/.tile.QuotaTileService` works on Android 17 / API 37 |
| Sync | `Sync interval 15 min`, `last sync just now`, `SyncWorker` runs in `dumpsys jobscheduler`; WorkManager's floor is 15 min and there is no foreground service |

### Defect found and fixed: `app null`

The Settings footer printed `app null`. `android/app/build.gradle.kts` declared
locals named `versionName` and `versionCode` and then used the same names inside
`defaultConfig { }`, where Kotlin resolves them to the receiver's properties
(initially `null` / `-1`) rather than to the locals. The generated `BuildConfig`
contained `VERSION_CODE = -1` and `VERSION_NAME = "null"`. The locals were
renamed to `appVersionName` / `appVersionCode`; after rebuilding, the footer
reads `app 0.1.0 · last sync just now` and `BuildConfig.VERSION_CODE` is `1`.

### Defect found and fixed: gesture back closed the app from "Change server"

Reported from the device on 2026-12-11: Settings → Connection / "Change server"
opened "Connect to your server", but the swipe-back gesture closed the app. There
was no back arrow and the only exit was "Save and finish", which required
retyping the token, so leaving the screen meant force-stopping the app.

`AppRoot` kept a single `screen` value and registered `BackHandler` only for
`Screen.Settings`. On Setup no callback was registered, so the system finished
the Activity; a single value also cannot distinguish first-run Setup from Setup
opened on top of Settings. Replaced with an explicit `AppBackStack`
(`ui/AppBackStack.kt`, pure Kotlin with six JVM tests): any pushed screen gets the
platform back arrow and `BackHandler`, so back returns to Settings instead of
finishing the app. First-run Setup stays at the root with no back arrow. "Save"
from reconfigure pops back to Settings; first run goes to Status. `SetupScreen`
now preloads the existing token from `TokenStore` (still masked), so changing the
host no longer demands retyping the secret.

Verified by `make android-check` (lint + 39 existing and 6 new JVM tests +
14 Swift tests) and a debug install on the device. Replaying the gesture over
`adb` could not be completed in this session because the phone returned to its
lockscreen/AOD between steps; the swipe itself still needs a hand check.

### Platform notes

- Every non-foreground-service notification on this HyperOS build reports
  `timeout=PT72H` in `dumpsys notification` (9 of 10 records), so 72 h is a
  platform default rather than a value the app sets. The `PinPolicy` repost path
  covers a system-driven dismissal.
- HyperOS renders `InboxStyle` rows as plain text: the bold label and the
  provider-coloured dot added by `rowSpan()` appear white/unstyled in the shade.
  Row structure, ordering, the six-row cap and the short-line guarantee are
  preserved and unit-tested; colour remains a status-screen affordance.

### History screen (2026-12-11, build-verified, hand check pending)

The per-account history chart (plan `docs/android-app-plan.md` §18) was added and
shipped with `make android-check` clean: `lintDebug`, 64 JVM unit tests (19 new —
chart geometry, `ApiClient.history()` classification/parsing, `HistoryLoader`
range queries, and the `Screen.History` back-stack case) and 14 Swift tests.
`./gradlew :app:assembleDebug` builds the APK, and `adb install -r` succeeded on
the attached device, preserving the token in the Keystore.

**The chart itself was not rendered on hardware.** The phone returned to its
lockscreen/AOD between `adb` steps (`mWakefulness=Dozing`,
`mDreamingLockscreen=true`, stale `mCurrentFocus=NotificationShade`); a WAKEUP,
a shade collapse, two unlock swipes and `KEYCODE_MENU` all left the keyguard up,
so account taps could not reach the app. This is the same limitation as the
gesture-back replay above — it needs a hand check with the phone unlocked:

1. On Status, **tap any account card**.
2. The History screen should open with the account label in the top bar, the
   provider accent, `24h / 7d / 30d` chips (`7d` selected), a meta line and a
   line chart (or "No successful snapshots in this range yet." on a fresh
   range).
3. Switch `24h` → `30d` → `7d` and confirm the chart reloads without a stale
   range painting over a newer one.
4. **Swipe back / back arrow** returns to Status (not out of the app).

The temporary `stay_on_while_plugged_in` change used during the attempt was
reverted to `0`.

## Device

| | |
|---|---|
| Model | Xiaomi `2512BPNDAG` (codename `nezha`) |
| OS | Android **17**, API **37** |
| Skin | HyperOS **V816** |
| Display | 1200×2608 |
| Connection | USB + `adb reverse tcp:8080 tcp:8080` |

The app was pointed at the developer's local `http://127.0.0.1:8080` server
(debug build only; the release network config forbids cleartext), so no VPS,
domain or TLS was needed to exercise the full pipeline. Five live accounts were
served: Ollama Personal, DeepSeek PAYG, QwenCloud Private, Ollama Company and
Ollama Backup.

## Command

```bash
./scripts/android-device-smoke.sh --fresh --mode account --account <id>
```

`--fresh` clears app data first, which is what makes the first-sync alert and
pin-baseline paths observable.

## Results

| Check | Observed |
|---|---|
| Badge posted | `id=1001`, channel `quota_badge`, importance 2 (LOW), flags `ONGOING_EVENT\|ONLY_ALERT_ONCE\|SILENT`, `deleteIntent` present, 1 action |
| Badge text, Ollama Personal pinned | `O 97% · 44%` |
| Badge text, QwenCloud Private pinned | `Q 51%` |
| Collapsed second line | `5 accounts · 62.5 USD · synced just now` |
| Expanded body | `android.bigText` contains all account rows with windows, secondary balances, warnings and reset countdowns |
| Parity with macOS | macOS menu bar showed `O 97% · 44%` — **identical**. Note the two clients used *different servers* (`https://llm.coricfamily.com` vs local `127.0.0.1:8080`) with different account UUIDs tracking the same underlying subscription, which makes the match stronger, not weaker |
| Widget provider (since removed) | Was registered in `dumpsys appwidget` as `com.llmstats.android/.widget.QuotaWidgetReceiver` |
| Alert on first sync | **Was broken, fixed**: no `NotificationRecord` for `quota_alerts` after a fresh install |
| Swipe #1 | Delete intent fired (`dismissalCount: 1`), badge still posted 2 s later → repost works |
| Swipes #1–#4 | `dismissalCount: 4`, badge record gone → suppression works on a real gesture, not only a broadcast |
| "Hide until next sync" | Badge record count 0 |
| Refresh after suppression | Badge restored with `Q 51%`, burst counter reset |
| WorkManager | A sync completed despite `SmartPower: com.llmstats.android background->idle(3002ms)` |

## Expanded notification readability (2026-12-10)

A screenshot of the expanded badge showed the old `BigTextStyle` body: each
account was one long ` · `-separated sentence (label, value, secondary balance,
plan, warning text, reset), so six accounts wrapped into a dozen visual lines.
Replaced with `InboxStyle`: one short row per account, bold label,
provider-coloured dot, compact percent windows, warnings first and coloured,
capped at six rows with `+N more`. `expandedRows` is pure Kotlin so ordering,
the cap and a "every row stays short" regression guard are unit-tested on the JVM.
Visual confirmation on the device is still pending (adb disconnected).

## Production preflight (remote, 2026-12-10)

With the phone disconnected and the local daemon uninstalled, the smoke script
gained a `--preflight` mode that verifies `health` and `summary` over HTTPS using
a token supplied through `LLM_STATS_TOKEN` / `LLM_STATS_TOKEN_FILE`. Ran against
the production deployment: HTTP 200, 6 accounts (Ollama Personal, Qwen Personal,
DeepSeek Personal, MiMo Personal, Ollama Company, Ollama Backup). No device was
touched. The token is not stored in the repository and was deleted from the
temporary file after the check.

The debug APK can also prefill the production host from the gitignored
`android/local.properties` (`llmStats.defaultServerUrl`), so only the token has
to be entered on the device.

## Defects found on device and fixed

1. **First-sync heads-up.** `AlertNotifier` treated "never seen" as a
   `false → true` warning transition, so an account already at 0 USD produced a
   HIGH-importance heads-up covering the top of the status screen immediately after
   install. `AlertLog` now persists each account's last `is_warning` state in a
   separate file; the first observation is a baseline. Stale alerts left by
   `pm clear` are cancelled too.

2. **Collapsed line showed one account's whole row.** It now shows a real summary
   while the full list stays in `BigTextStyle`.

3. **`adb install -r -g` fails on HyperOS** with
   `SecurityException: INSTALL_GRANT_RUNTIME_PERMISSIONS`. The smoke script
   installs without `-g` and grants `POST_NOTIFICATIONS` explicitly.

4. **`INSTALL_FAILED_USER_RESTRICTED`** until HyperOS's *Install via USB* /
   *USB debugging (Security settings)* toggle is enabled (requires a signed-in Mi
   account, a SIM and network access).

5. **An emulator left running** made every `adb` call fail with "more than one
   device". The script now rejects that explicitly and accepts `--serial` /
   `ANDROID_SERIAL`.

## Widget placeholder on HyperOS (2026-12-10)

After placing the widget, HyperOS rendered a generic green Android robot with a
download button instead of the Glance content. `dumpsys appwidget` showed a
`RemoteViews` had been delivered and `androidx.glance.session.SessionWorker` had
run, so this was the launcher failing to inflate the layout, not a missing update.

Two changes, both verified at the resource level
(`initialLayout=#7f0a0492` == `layout/widget_initial` in `aapt2 dump resources`):

- `initialLayout` now points at our own `res/layout/widget_initial.xml`, which uses
  only framework attributes. Glance's default loading layout references
  `@style/Glance.AppWidget.Background.Loading` from the library AAR, and that
  layout is inflated in the **launcher** process through `RemoteViews`.
- `previewLayout` is now a real static layout (`widget_preview.xml`) and the
  vector `previewImage` was removed; HyperOS's picker was using its generic
  fallback for that too.

**Root cause (found after the layout fix):** the placeholder is HyperOS's "widget
not downloaded" state, triggered by `installerPackageName=null`. `adb install -r`
leaves it null:

```
package:com.llmstats.android  installer=null          # via adb
org.telegram.messenger        installer=com.android.vending
com.miui.home                 installer=com.xiaomi.mipicks
```

Reinstalling with `pm install -r -i com.miui.global.packageinstaller` sets
`installer=com.miui.global.packageinstaller`. The smoke script now does this
automatically (it picks a real installer package present on the device, falling
back to `adb install -r` only when none exists), because every plain
`adb install -r` would otherwise re-break the widget. `am force-stop com.miui.home`
was used to drop the launcher's cached decision for the already-placed instance.

Re-adding the widget after that still showed the placeholder. Installing the
same APK from the Files app (so HyperOS's own installer registered it) also
failed. Rather than keep fighting the launcher, the widget was removed
entirely: code, XML resources, manifest receiver, Glance dependency and the
`pm install -i` workaround in the smoke script. The notification and QS tile
cover the requirement without depending on the launcher's widget host.

## Still not verified

- Quick Settings tile added and its subtitle/state on API 37 (the API was
  reworked in API 37; the app compiles against 36).
- The 15-minute periodic sync surviving a long idle period and a reboot on
  HyperOS. `SmartPower` shows the app is moved to idle quickly, so this needs an
  explicit battery-optimisation exemption and an overnight check.
- Any part of the app against the public HTTPS deployment.
