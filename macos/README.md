# llm-stats — macOS Menu Bar App

Pure SwiftUI menu bar client for the `llm-stats` server, displayed as
**LLM Stats** in Finder, Settings and login items. It only talks to the
server API; provider keys never leave the server.

## Requirements

- macOS 14 (Sonoma) or newer
- Xcode 15+ / Swift 5.9+

## Build & run

```bash
cd macos

# Compile only
swift build

# Build a menu-bar-only .app bundle (release)
./scripts/bundle.sh release

# Or via Make
make app
make run
```

The bundle is written to `macos/build/LLM Stats.app` and shows the name
**LLM Stats** with its app icon. `LSUIElement` in `Resources/Info.plist`
keeps it out of the Dock.

The icon is generated deterministically (no design tools needed):

```bash
./scripts/make-icon.sh    # re-renders Resources/AppIcon.icns
```

## First run

1. Open the app and click the menu bar icon.
2. Open **Settings**.
3. Enter the server **Base URL** (for example `https://stats.example.com`,
   or `http://localhost:8080` for local development) and the
   `CLIENT_API_TOKEN` value from the server `.env`.
4. Choose the refresh interval (1, 5 or 15 minutes) and optionally enable
   **Launch at login**.

The base URL must not include `/api/v1`; the client appends the API paths. A
trailing `/api/v1` is stripped automatically if pasted anyway.

## What it shows

- Menu bar icon plus an optional compact badge (total USD, or the lowest
  remaining percentage when no USD balance exists). Percentage badges never
  ignore a quota window: `Preferred provider` and `Lowest remaining %` show the
  tightest window, while `Specific account` lists every window of that account
  in order (`O 98% · 75%` for the Ollama 5-hour session and the 7-day limit).
  This keeps an almost exhausted weekly limit from hiding behind a healthy
  session value, which is also how the server decides `is_warning`. Hover the
  icon for the full per-window breakdown with reset countdowns. The icon
  switches to a warning triangle when the server reports low balances.
- **Menu bar default:** Settings → Menu bar lets you choose what the badge
  shows (`Total balance`, `Preferred provider`, `Lowest remaining %`, or a
  `Specific account`) and which provider is pinned first in the popover.
  Provider/account modes prefix the value with `O`, `DS` or `Q`.
- Accounts grouped by provider, including multiple Ollama subscriptions.
- Remaining balance/quota, progress bars, reset countdowns, 24h spend and
  token counts.
- Additional quota windows such as Ollama's legacy **Session** and **Weekly**
  limits, with the warning note naming the window that triggered it.
- **Click popover:** clicking the status item opens the full interactive
  popover. It closes on an outside click, with the X in the header, or by
  clicking the status item again.
- **No Tab focus in the popover:** action buttons remain mouse/keyboard
  clickable but do not take Tab focus or draw a focus ring. The Settings window
  keeps normal keyboard navigation.
- **Settings in front:** opening Settings activates the app and brings the
  lazily-created window to the front, even with many other windows open. No
  Settings window exists at launch.
- Paused subscriptions and provider errors.
- Cached last-known values dimmed with an error banner when the server is
  unreachable.

## Storage

- Server URL, refresh interval and display preference: `UserDefaults`
  (`com.llmstats.menubar`).
- Client API token: macOS Keychain (generic password, service
  `com.llmstats.menubar`, account `client-api-token`).
- Last successful summary: cached in `UserDefaults` for offline display.

The app is ad-hoc signed by the bundle script. Rebuilding changes the
signature, so macOS may ask for Keychain access again during development.
Use a stable Developer ID signature for distribution.

## Provider icons

Provider glyphs in the popover are monochrome SVGs from
[devicons.io](https://devicons.io) (MIT License), bundled under
`Sources/LLMStatsMenuBar/Resources/Icons/`. The Xiaomi MiMo glyph remains from
[gokuscraper/ai-icons](https://github.com/gokuscraper/ai-icons) (MIT License).
The originals and the license notice live in `assets/icons/` at the repository
root.
`ProviderCatalog.icon(for:)` maps providers to asset names and returns `nil` for
unknown providers, which keep the accent dot fallback. `bundle.sh` copies the
SwiftPM resource bundle into `LLM Stats.app/Contents/Resources/`.

## Development overrides

Environment variables override stored settings for the current process. They
are never persisted or logged:

```bash
LLM_STATS_SERVER_URL=http://localhost:8080 \
LLM_STATS_API_TOKEN=your-client-token \
LLM_STATS_REFRESH_SECONDS=60 \
./build/"LLM Stats.app"/Contents/MacOS/LLMStatsMenuBar
```

These are useful for testing against a local server without touching the
Keychain or your saved preferences.

## Transport security

`Info.plist` enables `NSAllowsLocalNetworking` and a `localhost` exception so
`http://localhost:8080` works during development. Remote deployments should
use HTTPS (Caddy in `docker-compose.yml`); arbitrary HTTP is not enabled.

## Structure

```text
macos/
├── Package.swift
├── Resources/Info.plist
├── Resources/AppIcon.icns
├── scripts/bundle.sh
├── scripts/make-icon.sh
├── scripts/render-icon.swift
└── Sources/LLMStatsMenuBar/
    ├── LLMStatsApp.swift      # @main AppKit entry (NSApplication)
    ├── AppDelegate.swift      # accessory app + custom NSStatusItem lifecycle
    ├── StatusItemController.swift  # status item + click popover
    ├── SettingsWindowController.swift  # Settings NSWindow
    ├── Models.swift           # Codable DTOs and presentation helpers
    ├── MenuBarBadge.swift     # pure total/provider/account badge calculation
    ├── APIClient.swift        # URLSession bearer client
    ├── KeychainStore.swift    # Security.framework token storage
    ├── AppSettings.swift      # UserDefaults, URL validation, cache
    ├── Formatting.swift       # Currency/percent/date formatting
    ├── StatusViewModel.swift  # @Observable polling and state
    ├── MenuBarView.swift      # Full click popover UI
    ├── ProviderIconView.swift # Provider SVG loader + tinted view
    ├── SettingsView.swift     # Settings form
    └── Resources/Icons/       # Provider SVGs (devicons.io, MIT)
```
