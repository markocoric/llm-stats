# Android device verification — 2026-12-10

First run on real hardware. Everything below was observed on the device, not
inferred from JVM tests.

> **Outcome 2026-12-10: the home-screen widget was REMOVED from the codebase.**
> HyperOS would not render it for a sideloaded debug app. Everything in the
> "Widget placeholder on HyperOS" section is retained as the investigation that
> led to that decision; none of it describes the shipped app. The persistent
> notification and the Quick Settings tile remain.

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
