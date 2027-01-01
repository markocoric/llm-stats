# Provider Research — Kimi, Z.ai, Xiaomi MiMo, MiniMax, OpenCode, Google Gemini, Mistral, OpenAI, OpenRouter

> **Status:** Kimi PAYG, Kimi For Coding, Xiaomi MiMo (PAYG + Token Plan),
> MiniMax (balance + Token Plan), Z.ai GLM Coding Plan, OpenCode Go, Mistral,
> OpenAI Codex, OpenAI Platform API, OpenRouter and Google Antigravity CLI are
> implemented (`server/src/providers/*.rs`); the rest is research / backlog
> only. The fixtures in `server/tests/fixtures/` are **documented samples, not
> live captures** — no key for these providers exists on this machine, so
> re-verify against a real response before trusting a new field. The Mistral
> budget sample (§11) and OpenAI Codex usage sample (§12.2) are live captures.
> **Research date:** 2026-12-08 (Gemini addendum: 2026-12-13, §6; Mistral addendum: 2026-12-18, §11; OpenAI addendum: 2026-12-31, §12).
> **Scope:** additional providers for `llm-stats`, evaluated against the existing
> provider contract in `server/src/providers/mod.rs`
> (`ProviderKind`, `Unit`, `NormalizedSnapshot`, `QuotaWindow`).
>
> **Confidence labels** (as in `IMPLEMENTATION_PLAN.md` §1):
> - **Verified** — official docs plus a captured response.
> - **Documented** — official docs, no live capture yet.
> - **Community** — reverse-engineered, confirmed by several independent tools.
> - **Unverified** — single source or inference; needs a live probe.

---

## 0. Summary

| Provider | Product | Endpoint | Auth | Payload | Status | Effort |
|---|---|---|---|---|---|---|
| Kimi | PAYG balance | `GET https://api.moonshot.ai/v1/users/me/balance` | Bearer | USD balance (+voucher, cash) | **Implemented** (documented shape) | done |
| Kimi | For Coding | `GET https://api.kimi.com/coding/v1/usages` | Bearer `sk-kimi-*` | 5h + weekly + monthly ratio | **Implemented** (community shape) | done |
| Z.ai | GLM Coding Plan | `GET https://api.z.ai/api/monitor/usage/quota/limit` | Bearer | 5h + weekly + monthly MCP | **Implemented** (community shape) | done |
| Xiaomi | MiMo PAYG | `GET https://api.xiaomimimo.com/v1/platform/balance` | `api-key:` | cash / gift / frozen / credit | **Implemented** (documented shape) | done |
| Xiaomi | MiMo Token Plan | `GET https://token-plan-sgp.xiaomimimo.com/v1/tokenPlan/usage` | Bearer (or `auth_mode: "cookie"`) | monthly tokens `used/limit` | **Implemented** (community shape, no live capture) | done |
| MiniMax | PAYG | `GET https://api.minimax.io/account/query_balance` | Bearer `sk-api-*` | available / cash / voucher / owed | **Implemented** (community shape) | done |
| MiniMax | Token Plan | `GET https://api.minimax.io/v1/token_plan/remains` | Bearer | 5h + weekly request counts | **Implemented** (community shape) | done |
| OpenCode | Go (subscription) | `GET https://opencode.ai/zen/go/v1/usage` | Bearer | rolling + weekly + monthly % | **Implemented** (community shape) | done |
| OpenCode | Zen (credits) | console only | **session cookie** | USD balance | **Unverified / no API** | defer |
| Mistral | API budget + Vibe Code | `GET https://api.mistral.ai/v1/billing/budget` (+ `/v1/billing/subscription`) | Bearer | USD budget, `windows[].used` | **Implemented** (live capture) | done |
| Google | Gemini (AI Studio API key) | **no public API** | Bearer `AIza…` | nothing — Google confirmed | **Deferred** (no API) | n/a |
| Google | Gemini CLI (Workspace/Standard/Enterprise) | `POST cloudcode-pa.googleapis.com/v1internal:retrieveUserQuota` | OAuth refresh token | `remainingFraction` per model | **Community** (verified by 3+ tools) | medium |
| Google | Antigravity CLI (consumer) | `agy usage --json` (official CLI) | local CLI session (`agy login`) | `groups[]` weekly (+ optional 5h) | **Implemented** (live verified) | done |
| OpenAI | Platform API (Costs / Usage) | `GET https://api.openai.com/v1/organization/costs` | Bearer `sk-admin-*` (Admin key) | daily/monthly USD spend (+ optional budget) | **Implemented** (documented shape, no live capture) | done |
| OpenAI | ChatGPT / Codex subscription | `GET https://chatgpt.com/backend-api/wham/usage` | OAuth Bearer + `ChatGPT-Account-Id` | dynamic windows (5h/weekly/monthly `used_percent` + `reset_at`) | **Implemented** (live capture) | done |
| OpenRouter | Credits + Key usage | `GET https://openrouter.ai/api/v1/credits` (+ `/api/v1/key`) | Bearer `sk-or-v1-*` | USD credits balance + key limit + daily/weekly/monthly spend | **Implemented** (documented shape) | done |
| SiliconFlow | User balance | `GET https://api.siliconflow.com/v1/user/info` (`.cn` for CN) | Bearer | `totalBalance` / `chargeBalance` / `balance` (USD or CNY) | **Implemented** (documented shape) | done |
| Anthropic | Organization Cost Report | `GET https://api.anthropic.com/v1/organizations/cost_report` | `x-api-key: sk-ant-admin-*` | daily USD **cents** spend buckets (no remaining balance) | **Implemented** (documented shape) | done |
| xAI (Grok) | Management API prepaid balance | `GET https://management-api.x.ai/v1/billing/teams/{team_id}/prepaid/balance` | Bearer `xai-mgmt-*` + `team_id` | inverted-sign USD **cents** (`total.val`) | **Implemented** (documented shape) | done |
| Fireworks AI | Account billing summary | `GET https://api.fireworks.ai/v1/accounts/{account_id}/billing/summary` | Bearer + `account_id` | monthly USD spend summary (no remaining balance) | **Documented** (no live capture) | medium |
| Together AI | Org billing usage | `GET https://api.together.ai/v1/org/billing/usage` | Bearer (org-admin key) | monthly USD `line_items[]` spend (no remaining balance) | **Documented** (no live capture) | medium |
| Groq | Cloud API | **no public API** | Bearer | nothing (dashboard only; only per-call `x-ratelimit-*` headers) | **Deferred** (no API) | n/a |

**Key architectural takeaway:** five of these providers expose the same
"short session + longer weekly/monthly window" shape as the Ollama legacy plan.
The existing `QuotaWindow` list, `visible_windows()` dedupe and `is_warning`
across windows in `server/src/routes/api.rs` already model this correctly — no
schema change is needed, only new adapters.

---

## 1. Kimi / Moonshot

Two independent products with independent credentials. Keys are **not**
interchangeable between platforms or regions (wrong combination → `401`).

### 1.1 PAYG balance — Implemented

> **Implementation:** `server/src/providers/kimi.rs` (provider id `kimi`, alias
> `moonshot`). Region comes from `config_json.region` (`intl` →
> `api.moonshot.ai`/USD, `cn` → `api.moonshot.cn`/CNY); an unknown region is a
> configuration error instead of a silent fallback. There is deliberately **no**
> `base_url` override: `config_json` is writable with any API credential, so a
> configurable host would let a dashboard write leak the Bearer secret to an
> attacker-controlled server. `code != 0` inside HTTP 200 maps to
> `ProviderError::InvalidResponse`; `cash_balance` is preserved as
> `llm_stats_cash_balance` in the raw payload because debt is invisible in
> `available_balance`.

- **Endpoint:** `GET https://api.moonshot.ai/v1/users/me/balance`
- **CN mirror:** `GET https://api.moonshot.cn/v1/users/me/balance`
- **Auth:** `Authorization: Bearer <MOONSHOT_API_KEY>`
- **Response:**
  ```json
  {
    "code": 0,
    "scode": "0x0",
    "status": true,
    "data": {
      "available_balance": 49.58894,
      "voucher_balance": 46.58893,
      "cash_balance": 3.00001
    }
  }
  ```
- **Notes:**
  - `available_balance <= 0` means the inference API rejects requests.
  - `cash_balance` **can be negative** (debt). When it is, `available_balance`
    equals `voucher_balance`.
  - Currency follows the account region: USD on `.ai`, CNY on `.cn`.
  - `code != 0` must be treated as an error even on HTTP 200.
  - No reset cycle — prepaid, depletes per token. History comes from our
    snapshots, same as DeepSeek.

### 1.2 Kimi For Coding — Implemented (community shape)

> **Implementation:** `server/src/providers/kimi_coding.rs` (provider id
> `kimi_coding`, aliases `kimi-coding`, `kimi_for_coding`, `kimicoding`,
> `kimi_code`). Primary metric is the 5h session (`usages.limit_5h.used_ratio`);
> `usage` and `limits[]` become `QuotaWindow`s, and `totalQuota.used > 0` is
> surfaced as a `"Monthly quota frozen"` window (remaining 0) plus the
> `llm_stats_frozen` raw flag rather than a percentage bar. `parallel.limit` is
> ignored and there is deliberately **no** `base_url`/region override (the
> Bearer secret must not follow a dashboard-writable host).

- **Endpoint:** `GET https://api.kimi.com/coding/v1/usages`
- **Auth:** `Authorization: Bearer <sk-kimi-… token>`
- **Response (observed shape, field variants exist):**
  ```json
  {
    "user": { "region": "REGION_OVERSEA", "membership": "…" },
    "usage":    { "limit": "100", "remaining": "100", "resetTime": "2026-07-20T09:59:07Z" },
    "usages": {
      "limit_5h":          { "used_ratio": 0,      "reset_time": "2026-09-23T04:08:05Z" },
      "limit_month_total": { "used_ratio": 0.1559, "reset_time": "2026-09-24T00:00:00Z" },
      "limit_month_code":  { "used_ratio": 0,      "reset_time": "2026-09-24T00:00:00Z" }
    },
    "limits": [{
      "window": { "duration": 300, "timeUnit": "TIME_UNIT_MINUTE" },
      "detail": { "limit": "100", "used": "57", "remaining": "43",
                  "resetTime": "2026-09-23T04:08:05Z" }
    }],
    "parallel":   { "limit": "20" },
    "totalQuota": { "limit": "100", "used": "1", "remaining": "99" }
  }
  ```
- **Notes / traps:**
  - Numbers arrive as **strings**; parse defensively, accept both.
  - `usage.used` and `totalQuota.used` may be **absent** (not `"0"`). Derive
    from `limit - remaining`, never assume `0`.
  - `timeUnit` carries a `TIME_UNIT_` prefix (`TIME_UNIT_MINUTE`); strip it.
    `duration: 300` + MINUTE = the 5-hour window.
  - Reset field is `resetTime`, but parsers in the wild also accept
    `reset_at` / `resetAt` / `reset_time`.
  - **`totalQuota` is a freeze flag, not a gauge:** `used` present and `> 0`
    means the monthly membership cap froze the plan; `remaining` stays sticky
    at `"99"` in both frozen and healthy states, so `limit - remaining` would
    false-alarm. Surface it as a boolean "frozen" note, not a percentage bar.
  - `parallel.limit` is a concurrency cap, not a time window — do not render.
  - Windows to expose: **5h session**, **weekly**, **monthly total**,
    **monthly code** (the last two only when `usages.*` is present).
  - The web console uses a different gateway
    (`POST https://www.kimi.com/apiv2/kimi.gateway.billing.v1.BillingService/GetUsages`)
    which needs a session token — not needed if the API key works.

### 1.3 Mapping

| Provider field | `NormalizedSnapshot` |
|---|---|
| PAYG `data.available_balance` | `unit = Usd` (CNY on `.cn`), `remaining` |
| PAYG `data.voucher_balance` | `secondary_balance`, `secondary_label = "voucher"` |
| PAYG `data.cash_balance` | `secondary_balance` alt / raw_json |
| Coding `usages.limit_5h.used_ratio` | primary: `unit = Percent`, `used = ratio*100`, `remaining = 100-used` |
| Coding `usage` (weekly) + `limits[]` | `QuotaWindow` labels `"Weekly"`, `"Rate (5h)"` |
| Coding `usages.limit_month_*` | `QuotaWindow` `"Monthly total"`, `"Monthly code"` |
| Coding `totalQuota.used > 0` | freeze flag → `QuotaWindow` with `remaining = 0` + note |

---

## 2. Z.ai / Zhipu (GLM Coding Plan) — Community, stable

The most direct fit for the existing model: multi-window percentages, exactly
like the Ollama legacy plan.

> **Implemented:** `server/src/providers/zai.rs` (provider id `zai`, aliases
> `z_ai` / `zhipu` / `glm` / `bigmodel` / `zai_coding_plan`).
> `config_json.region` selects `intl` (`api.z.ai`) or `cn`
> (`open.bigmodel.cn`); there is no `base_url` override, for the same reason as
> Kimi. Business errors inside HTTP 200 (`success: false` or `code` outside
> `{0, 200}`) map to `ProviderError::InvalidResponse`, codes `1308` / `1310` to
> `RateLimited`, and an empty `data.limits` to `ProviderError::Config` instead of
> a "0% used" reading. The primary metric is the tightest `TOKENS_LIMIT` window
> (fallback `CREDIT_LIMIT`, then `TIME_LIMIT`); every limit becomes a
> `QuotaWindow` labelled by `type`, with `unit = Tokens` (`TIME_LIMIT` →
> `Credits`) and `reset_at` from the epoch-millisecond `nextResetTime`.
> `percentage` is used-share and is never turned into `remaining`; the counts are
> authoritative. The fixture is a documented sample, not a live capture.

- **Endpoint (global):** `GET https://api.z.ai/api/monitor/usage/quota/limit`
- **Endpoint (CN):** `GET https://open.bigmodel.cn/api/monitor/usage/quota/limit`
- **Auth:** `Authorization: Bearer <api key>` + `accept: application/json`
- **Response:**
  ```json
  {
    "code": 200,
    "success": true,
    "data": {
      "level": "pro",
      "limits": [
        { "type": "5h Token", "rawType": "TOKENS_LIMIT", "unit": 3, "number": 5,
          "usage": 1000000, "currentValue": 72000, "remaining": 928000,
          "percentage": 7, "nextResetTime": 1712956800000 },
        { "type": "Weekly Token", "rawType": "TOKENS_LIMIT", "unit": 6, "number": 7,
          "usage": 5000000, "currentValue": 2650000, "remaining": 2350000,
          "percentage": 53, "nextResetTime": 1713388800000 },
        { "type": "MCP usage(1 Month)", "rawType": "TIME_LIMIT", "unit": 5, "number": 1,
          "usage": 1000, "currentValue": 42, "remaining": 958, "percentage": 4,
          "usageDetails": [ { "modelCode": "search-prime", "usage": 20 } ] }
      ]
    }
  }
  ```
- **Field semantics:**

  | Field | Meaning |
  |---|---|
  | `rawType` | `TOKENS_LIMIT` tokens, `CREDIT_LIMIT` credit plans, `TIME_LIMIT` MCP calls |
  | `unit` | `3` hours, `5` months, `6` weeks (`number` is the multiplier) |
  | `usage` | quota ceiling for the window |
  | `currentValue` | consumed in the window |
  | `remaining` | `usage - currentValue` |
  | `percentage` | integer 0–100 (**used**, not remaining) |
  | `nextResetTime` | **epoch milliseconds** |
  | `level` | plan tier `lite` / `pro` / `max` / `unknown` |
  | `usageDetails[]` | per-MCP-tool breakdown on `TIME_LIMIT` |

- **Notes / traps:**
  - Endpoints are **internal and undocumented**, but stable and used by many
    independent tools; Z.ai now ships an official usage-query plugin, which
    suggests the shape is settling.
  - Since **2026-10-16** PAYG keys and Coding Plan keys are created from
    different places and are **not interchangeable** → `config_json` needs a
    key type / region selector so the UI can explain a `401`.
  - Team usage requires `Bigmodel-Organization` and `Bigmodel-Project` headers
    plus `?type=2`. Missing either silently returns `data: {}` rather than an
    error — treat empty `limits` as "configuration incomplete", not "0% used".
  - Prepaid balance: only BigModel CN personal accounts can report CNY balance
    (undocumented account-balance endpoint, exact path unverified). The
    international `api.z.ai` has **no** verified balance endpoint.
  - Rate limiting is **concurrency-based**, not RPM/TPM; there are no
    documented `x-ratelimit-*` headers. Detect exhaustion from `429` business
    codes `1308` (5h/weekly exhausted) and `1310` (weekly/monthly exhausted).

### 2.1 Mapping

`limits[]` → `Vec<QuotaWindow>` one-to-one:
`label = type`, `unit = Tokens` (for `TOKENS_LIMIT`/`CREDIT_LIMIT`) or
`Credits`, `used = currentValue`, `limit_total = usage`, `remaining`,
`reset_at = nextResetTime / 1000 → RFC3339`. Pick the tightest token window as
the primary metric; keep the rest as windows. Never derive remaining from
`100 - percentage` when counts are present.

---

## 3. Xiaomi MiMo

### 3.1 PAYG balance — Implemented

> **Implementation:** `server/src/providers/mimo.rs` (provider id `mimo`, alias
> `xiaomi_mimo`). The request sends the documented `api-key` header (Bearer is
> accepted by the API too). Currency is read from the payload, never inferred
> from the host; an unknown currency code is an error rather than a silent
> `CNY`. `total_available` is the primary figure, `gift_balance` the secondary
> one, and `is_available: false` is stored as `llm_stats_blocked` in the raw
> payload because the API can report a positive balance while rejecting
> requests (frozen credit).

- **Endpoint:** `GET https://api.xiaomimimo.com/v1/platform/balance`
  (older path `/v1/user/balance` still observed)
- **Auth:** either header works:
  - `api-key: <sk-…>`
  - `Authorization: Bearer <sk-…>`
- **Response:**
  ```json
  {
    "object": "balance",
    "is_available": true,
    "balance_infos": [{
      "currency": "CNY",
      "cash_balance": "12.50",
      "gift_balance": "2.50",
      "frozen_balance": "0.00",
      "credit_limit": "0.00",
      "credit_available": "0.00",
      "total_available": "15.00"
    }]
  }
  ```
- **Notes:**
  - All amounts are **strings with 2 decimals** (same trap as DeepSeek).
  - `is_available` is computed as `total_available - frozen_balance > 0`, so
    `total_available` is the **gross** figure: it still contains
    `frozen_balance` (cash + gift, frozen included). It is not the spendable
    amount whenever `frozen_balance > 0`.
  - `currency` is returned per entry — do not hardcode CNY, and a **missing**
    currency is an error, not an implicit CNY.
  - `balance_infos` is an array but currently has exactly one element.

### 3.2 Token Plan — Implemented (community shape, no live capture)

> **Implementation:** `server/src/providers/mimo.rs` (`config_json.product =
> "token_plan"`, optional `config_json.host = "sgp" | "platform"`, optional
> `config_json.auth_mode = "bearer" | "cookie"`). No `base_url` override: hosts
> are fixed to the two allowlisted URLs. `code != 0` inside HTTP 200 maps to
> `ProviderError::InvalidResponse`; `limit - used` is clamped at 0 and exposed
> as `Unit::Tokens` plus a `"Monthly"` `QuotaWindow` (falling back to
> `monthUsage.percent` if `items[]` is absent). Fixture
> `server/tests/fixtures/mimo_token_plan.json` is a documented sample, not a
> live capture.

- **Endpoints:**
  - `GET https://token-plan-sgp.xiaomimimo.com/v1/tokenPlan/usage`
  - `GET https://platform.xiaomimimo.com/api/v1/tokenPlan/usage`
- **Auth:** Bearer API key; the platform host also accepts a dashboard cookie
  (`Cookie: api-platform_serviceToken="<token>"`).
- **Response:**
  ```json
  {
    "code": 0,
    "message": "",
    "data": {
      "monthUsage": {
        "percent": 0.1661,
        "items": [{ "name": "month_total_token", "used": 265741632,
                    "limit": 1600000000, "percent": 0.1661 }]
      }
    }
  }
  ```
- **Notes:** `code != 0` on HTTP 200 is an error. Only a **monthly** token
  window — no 5h/weekly. `limit - used` must be clamped at 0. Probe both hosts
  before shipping; the docs only describe the PAYG balance endpoint.

### 3.3 Mapping

PAYG → `unit = Usd`/`Cny` from `currency`, `remaining = total_available` (the
**gross** balance, frozen included), `secondary_balance = gift_balance`
(`secondary_label = "gift_balance"`); expose `cash_balance` / `frozen_balance`
in `raw_json` only. Token Plan → one
`QuotaWindow { unit: Tokens, used, limit_total, remaining, reset_at: None }`
with a ~30-day period implied by the name, not by the payload.

---

## 4. MiniMax

> **Implemented:** `server/src/providers/minimax.rs` (provider id `minimax`).
> `config_json.product` selects the surface, otherwise the key prefix decides
> (`sk-api-*` → balance, anything else → Token Plan), mirroring the official CLI.
> `config_json.region` picks `intl` (`api.minimax.io`) or `cn`
> (`api.minimaxi.com`); there is no `base_url` override, for the same reason as
> Kimi. The Token Plan snapshot uses `Unit::Percent` with the tightest window as
> the primary metric and exposes `Session (5h)` / `Weekly` as `QuotaWindow`s
> (`*_remaining_percent` preferred; counters are only used as a fallback and are
> read as REMAINING because of the upstream naming bug). `base_resp.status_code
> != 0` maps to `ProviderError::InvalidResponse`, and `owed_amount` is mirrored
> into the raw payload as `llm_stats_owed_amount`. Both fixtures are documented
> samples, not live captures.


The endpoint depends on the **key type**. MiniMax's own CLI routes on the key
prefix, so mirror that logic instead of asking the user.

### 4.1 PAYG balance (`sk-api-*` keys) — Community

- **Endpoint:** `GET {base}/account/query_balance`
- **Base URLs:** `https://api.minimax.io` (international),
  `https://api.minimaxi.com` (CN)
- **Response:**
  ```json
  {
    "available_amount": "10.0000",
    "cash_balance": "8.0000",
    "voucher_balance": "2.0000",
    "credit_balance": "0.0000",
    "owed_amount": "0.0000",
    "balance_alert_switch": true,
    "balance_alert_threshold": "5.0000",
    "base_resp": { "status_code": 0, "status_msg": "" }
  }
  ```
- **Notes:** all values are strings; `base_resp.status_code != 0` is the real
  error signal (`1008` = insufficient balance). Not listed in the public API
  reference — found in the official CLI.

### 4.2 Token Plan (subscription keys) — Community

- **Endpoint:** `GET {base}/v1/token_plan/remains`
  (older path `/v1/api/openplatform/coding_plan/remains`)
- **Response:**
  ```json
  {
    "base_resp": { "status_code": 0, "status_msg": "" },
    "model_remains": [{
      "model_name": "MiniMax-M2.7",
      "start_time": 1712937600000, "end_time": 1712955600000, "remains_time": 14400000,
      "current_interval_total_count": 200,
      "current_interval_usage_count": 13,
      "current_interval_remaining_percent": 6.5,
      "current_weekly_total_count": 4000,
      "current_weekly_usage_count": 900,
      "current_weekly_remaining_percent": 77.5,
      "weekly_start_time": 1712534400000, "weekly_end_time": 1713139200000
    }]
  }
  ```
- **Notes / traps:**
  - **`current_interval_usage_count` is mislabeled — it holds the REMAINING
    count, not the consumed count** (documented bug). Prefer
    `current_interval_remaining_percent` / `current_weekly_remaining_percent`
    when present; otherwise compute `remaining = count`, `used = total - count`.
  - Text models use a **5-hour rolling window**; some plans add a **weekly**
    window (`current_weekly_*`). Non-text models are daily — out of scope.
  - CN surface (`api.minimaxi.com`) has repeatedly rejected Bearer keys with
    `1004 "cookie is missing"`; the international surface is the reliable one.
    Verify per account; a cookie/OAuth mode may be needed for CN.
  - Timestamps are epoch **milliseconds**.

### 4.3 Mapping

PAYG → `unit = Usd`, `remaining = available_amount`,
`secondary_balance = voucher_balance`. Token Plan → two `QuotaWindow`s
(`"Session (5h)"`, `"Weekly"`) with `limit_total = total_count`,
`remaining = remaining_count`, `reset_at = end_time / 1000`. Primary metric =
the lowest remaining percent, exactly like Ollama.

---

## 5. OpenCode

Two unrelated surfaces. Only one is usable with an API key.

### 5.1 OpenCode Go (subscription) — Community, API key works

> **Implementation:** `server/src/providers/opencode_go.rs` (provider id
> `opencode_go`, aliases `opencode-go` / `opencode` / `zen_go` / `opencodego`).
> No `base_url` override and no region: `config_json` is writable with any API
> credential, so a configurable host would leak the Bearer secret to an
> attacker-controlled server. **No live capture exists yet**, so the parser is
> defensive: the meters are found under `rolling`/`rollingUsage`/`rolling_usage`
> (same for weekly/monthly) inside `root`, `data`, `usage` or `data.usage`, and
> percents/resets are read from a list of key aliases, from numbers or numeric
> strings. `success: false` inside HTTP 200 maps to
> `ProviderError::InvalidResponse`; a payload without a single usable meter is
> an error rather than a "0%" reading. The raw payload is kept with
> `llm_stats_product: "go"`.
>
> The **direction** of `percent` / `usagePercent` is unconfirmed: those names
> read as *used*, so `percent` is treated as used (`remaining = 100 - percent`)
> unless an explicit *remaining* field (`remainingPercent`, `remaining_percent`,
> `remaining`, `availablePercent`) is present. A live capture can flip the
> fallback in `percent_pair` alone; the
> `percent_is_treated_as_used_until_live_capture_confirms` test pins the current
> assumption.
>
> Resets are relative seconds, so `normalize` stores `reset_at = now +
> resetInSec` as `llm_stats_reset_at` next to each meter in the raw payload.
> `quota_windows` only reads that absolute value, which keeps window rendering
> deterministic for a stored snapshot. Primary metric = the rolling (5h) meter,
> falling back to weekly and then monthly; the other meters become
> `QuotaWindow`s labeled `Session (5h)` / `Weekly` / `Monthly`.

- **Endpoint:** `GET https://opencode.ai/zen/go/v1/usage`
- **Auth:** `Authorization: Bearer <OPENCODE_API_KEY>` (also the key stored by
  the OpenCode CLI login)
- **Payload:** percentage meters with reset offsets — `rolling` / `weekly` /
  `monthly`, each `{ percent, resetInSec }` (wrapping keys vary between
  `usage.rolling.percent` and `rollingUsage.usagePercent` in the wild, so parse
  defensively).
- **Notes:**
  - Percentages are on a **0–100 scale** (`1` means 1%, not 100%). Do not
    reuse a generic 0–1 ratio parser.
  - Resets are relative seconds → `reset_at = now + resetInSec`.
  - No public documentation; used successfully by several trackers.

### 5.2 OpenCode Zen (prepaid credits) — no API key access

- **Only** via the web console, requires a browser session cookie
  (`__Host-console_session`) **plus** `x-org-id`:
  - `GET https://opencode.ai/console/api/orgs` — list workspaces (cookie only).
  - `GET https://opencode.ai/console/api/go/status` — Go meters (cookie only).
  - `GET https://opencode.ai/console/api/billing/status` — Zen balance;
    `balanceMicroCents` is a **signed string**, USD = value / `100_000_000`;
    `availableMicroCents` is a different credit value and must not be
    substituted.
- **Status:** an official `GET /zen/v1/balance` was **requested but does not
  exist** (open feature request). Cookie-only monitoring is the same kind of
  compromise as the Qwen `bl` CLI: it expires and needs re-authentication.

### 5.3 Mapping

Go → primary `unit = Percent` from the rolling (5h) meter; `QuotaWindow`s for
weekly and monthly; `reset_at` from `resetInSec`. Zen → `unit = Usd` if a
cookie auth mode is ever added; otherwise **defer**.

---

## 6. Google Gemini — mostly deferred

Three credential types, three different answers. Only the middle one exposes a
usable quota endpoint, and it does not cover the credential most users hold.
**No live success capture yet** (research date **2026-12-13**; only the AI
Studio key rejection was probed, §7.7) — the OAuth paths need a real refresh
token, so the shapes below are documented samples from the reference
implementations.

### 6.1 AI Studio API key (`AIza…`) — no API

- **Google has confirmed there is no public endpoint** for reading remaining
  quota on an AI Studio API key: the question came from community user
  `hyehwa`, and Google's `Sai_Deepika_K` answered that no public API, OAuth
  scope or rate-limit response header exists (AI Studio forum, 2026-12-01). The
  follow-up asking for a read-only usage widget got no new detail and **no
  ETA** — the answer only restated that no such API exists.
- The only runtime signal is `429 RESOURCE_EXHAUSTED` with `ErrorInfo` metadata
  inside `error.details[]` — and only **after** the quota is already spent.
- The same answer rules out a rate-limit response header, with **no free/paid
  split**, so a generic header scraper yields nothing.
- **Conclusion: dead end for `llm-stats`.** A user would paste a key and get an
  empty card that can only ever render zeros or a stale `429`. Do not ship it.

### 6.2 Gemini CLI OAuth path (Workspace / Standard / Enterprise) — Community, verified by 3+ tools

This is the `cloudcode-pa` backend of the official Gemini CLI. It works **only**
for Workspace / Standard / Enterprise seats: consumer Free/Pro/Ultra accounts
were sunset on **2026-06-18** (`code-assist-individuals` deprecation notice).
Standard and Enterprise are on a **separate** deprecation schedule
(`codeassist/sunset`) — existing subscriptions stay supported until the end of
the contract, with auto-renewal until 2027-01-31 (annual) / 2027-12-31
(monthly) — so both tiers still answer today.

- **Step 1 — tier lookup (best effort):**
  `POST https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist`
  Used for the plan/tier display (`currentTier.id`) and, in some clients, to
  read `cloudaicompanionProject`. `Win-CodexBar` calls it **first**, but treats
  a failure as non-fatal: it only logs a warning and continues to
  `retrieveUserQuota`, so the widely repeated "500 without `loadCodeAssist`"
  claim is not reliable.
- **Step 2 — quota:**
  `POST https://cloudcode-pa.googleapis.com/v1internal:retrieveUserQuota`
  `Win-CodexBar` sends the body `{}` and does **not** use the project returned by
  `loadCodeAssist`; `gemini-cli` sends
  `{"project": "<cloudaicompanionProject>"}` after its own `loadCodeAssist`.
  Which body the backend actually requires is unverified.
- **Project provisioning:** when `loadCodeAssist` returns no
  `cloudaicompanionProject`, `gemini-cli` calls `onboardUser` (a long-running
  operation) and uses the returned project id. That is account setup, not part
  of the quota read, and `Win-CodexBar` skips it.
- **Auth:** OAuth **refresh token**, exchanged at
  `POST https://oauth2.googleapis.com/token` with `grant_type=refresh_token`
  and the **public installed-app client** published in the
  `@google/gemini-cli-core` npm package:
  - `client_id`: `REDACTED`
  - `client_secret`: `REDACTED`
- **Response:**
  ```json
  {
    "buckets": [
      {
        "modelId": "gemini-2.5-pro",
        "remainingFraction": 0.4,
        "resetTime": "2026-06-14T00:00:00Z"
      },
      {
        "modelId": "gemini-2.5-flash",
        "remainingFraction": 0.9,
        "resetTime": "2026-06-14T00:00:00Z"
      }
    ]
  }
  ```
- **Notes / traps:**
  - `remainingFraction` is a **0.0–1.0 FRACTION REMAINING**, not a used count.
    Do **not** reuse the Z.ai `percentage` parser (0–100, **used**).
  - Multiple buckets for one `modelId` are normal (per-feature / per-tier
    pools). Take the **lowest** `remainingFraction` for that model, not the
    first or the sum.
  - `remainingAmount` (string) is optional and frequently **absent when
    `remainingFraction` is `1.0`** — known bug `gemini-cli#27363`. Never make it
    required, and never derive a count from a missing one.
  - `gemini-cli` sends `x-activity-request-id: <random 8-char base36>` and
    `User-Agent: GeminiCLI/0.57.0/...`; `Win-CodexBar` sends only
    `Authorization` + `Content-Type` and still gets a payload. Treat the extras
    as recommended (they may only influence throttling), not as a hard
    requirement, until a capture proves otherwise.
  - The OAuth client is **public but not ours** — Google can rotate or revoke
    it. Surface a failed refresh as `ProviderError::ReauthRequired` (its message
    asks for re-auth) or `InvalidResponse`, never as a silent zero.
  - Reference implementations: `usage-monitor-cli` (Rust, ~1000 LOC),
    `Win-CodexBar` (Rust), `CodexBar` (Swift).

### 6.3 Antigravity CLI (consumer replacement) — Implemented (`agy usage --json`, live verified)

> **Implementation:** `server/src/providers/antigravity.rs` (provider id
> `antigravity`, aliases `google_antigravity` / `google-antigravity` / `agy`).
> Runs the allowlisted `agy` executable (`agy usage --json` or
> `agy usage --output-format json`) with an explicit timeout (`default 15s`,
> `max 60s`), `kill_on_drop(true)`, and optional validated `config_json.home`
> for session isolation (mirroring `qwen.rs`). Parses `command.data.groups[]`
> (or `data.groups[]` / `groups[]`), checks bucket `status`, treats the 5h
> bucket as optional per group, and rejects unknown `window` values. Fixture
> `server/tests/fixtures/antigravity_usage.json` is a documented sample, not a
> live capture.

After the consumer sunset, personal accounts moved to Antigravity. There are two
ways in: the officially documented `agy usage` command and the private HTTP
endpoint it calls. The command itself is **Documented**; the endpoint is
**Community**.

#### Official CLI path (`agy usage --json`, documented since v1.5.22)

This is the supported, script-oriented path and the one to implement **if** the
provider ever ships. It fits the existing Qwen `bl` adapter shape: run an
allowlisted CLI with a JSON output flag and parse the result, instead of
re-implementing OAuth.

- **Command:** `agy usage --json`, or `agy usage --output-format json` /
  `stream-json`, are the documented machine-readable forms; plain `agy usage`
  prints one tab-separated row per limit. In every form it produces the same
  output as `agy -p "/usage"`.
- **Payload:** one row per **model group** × window. On a **paid** tier every
  group gets a **weekly** and a **five-hour** limit, and the models in a group
  share them; the free `Antigravity Starter` tier returns **weekly buckets
  only**, so the 5h window is optional and its absence is not an error. A row
  carries the group, the limit name, how much is left (a percentage or a count)
  and the reset time.
- **Sample (real text output, 2026-12-13, `agy` 1.5.27):**
  ```text
  Gemini Models           Weekly Limit Remaining     81%   2026-12-13T05:29:58Z
  Gemini Models           Five Hour Limit Remaining  100%  2026-12-10T06:11:18Z
  Claude and GPT models   Weekly Limit Remaining     97%   2026-12-10T23:10:04Z
  Claude and GPT models   Five Hour Limit Remaining  100%
  ```
  The text form leaves `reset_time` off an unused (100%) window; that is an
  output quirk, not an error.
- **JSON envelope:** `command.data.groups[]`, captured live from
  `agy -p "/usage" --output-format json` on `agy` 1.3.1 (CodexBar #3789). Each
  bucket carries `remaining_fraction` (`0.0–1.0` **remaining**), `status`,
  `window` (`"weekly"` / `"5h"`) and `reset_time`. Unlike the text form,
  `reset_time` is present for **every** bucket in JSON, including one that is
  still unused at 100%: it is optional only in the text output, but keep the
  parser tolerant of a missing one anyway so a payload change cannot break the
  card.
  The parser must check `status` before accepting a bucket and read the window
  kind from `window`, **not** from the human-readable `name`; an unknown
  `window` value is an error, not a zero.
- **Mapping:** `unit = Percent`, `remaining = remaining_fraction * 100`, one
  `QuotaWindow` per group/window (`"Weekly"`, `"Session (5h)"`), primary = the
  lowest remaining across groups. Same "short session + longer weekly window"
  shape as Ollama, so no schema change.
- **Consumer credentials only:** `agy usage` "isn't available when you sign in
  with a Gemini API key" (official docs) — an API-key user has to use the AI
  Studio pages, which is the §6.1 dead end. Same credential wall as the HTTP
  path below.

#### Private HTTP endpoint (what `agy` calls)

- **Endpoint:**
  `POST https://daily-cloudcode-pa.googleapis.com/v1internal:retrieveUserQuotaSummary`
- **Auth:** OAuth with the **Antigravity client** credentials, not the Gemini
  CLI ones.
- **Payload:** `groups[]`, each holding `buckets[]` — the same **weekly** and
  **5h** windows `agy usage` prints, with the same tier caveat: a free
  `Antigravity Starter` account returns weekly buckets only.

#### Why it is still deferred (Dec 2026)

- The **five-hour bucket is not universal**: an account on the free
  `Antigravity Starter` tier only gets the **weekly** buckets, while paid tiers
  return both weekly and 5h (CodexBar #3789). A parser must therefore treat the
  5h window as optional per group and must not read a missing 5h bucket as
  either an error or "no quota left".
- `agy` is a **closed-source Go binary**, so the client credentials cannot be
  audited the way the Gemini CLI ones can. The stored token is read by
  `agy-cli-usage` from the **OS keychain** (macOS) or a plain **token file**
  (headless Linux) — not an encrypted blob bound to the client — but it is
  still a per-host interactive-login artifact that a server-side poller has no
  legitimate way to obtain.
- Every path needs an **Antigravity consumer account with the CLI signed in on
  the same host**; there is no API-key mode, so the provider would still be
  unusable for the credentials most `llm-stats` users hold.
- **Verdict: still defer.** The official `agy usage --json` command removes the
  "undocumented endpoint" objection, not the closed-source / consumer-account
  ones. When it does ship, implement the CLI path (mirroring `qwen.rs`: an
  allowlisted executable, no arbitrary arguments, a short timeout) rather than
  the private endpoint.

### 6.4 Cloud Monitoring / Billing / Quotas — wrong primitive

| API | Why it does not answer "how much is left" |
|---|---|
| Cloud Monitoring | returns request **counts**, not remaining quota; no AI Studio metric provides the remainder |
| Cloud Billing | has no prepaid-balance concept for AI Studio; reports spend, not consumption |
| Cloud Quotas | returns the quota **ceiling** (limit), not current usage — promising but incomplete |

### 6.5 Mapping (if it is ever implemented)

| Cloud Code field | `NormalizedSnapshot` |
|---|---|
| per-model `remainingFraction` (lowest per `modelId`) | `QuotaWindow` per tier (`Pro` / `Flash` / `Flash Lite`), `unit = Percent`, `used = (1.0 - fraction) * 100`, `remaining = fraction * 100`, `reset_at = resetTime` |
| primary metric | `unit = Percent`, `remaining` of the tightest tier |
| `loadCodeAssist.currentTier.id` | `raw_json.llm_stats_plan` |

The shape is a clean fit — percent windows with RFC3339 resets, exactly like the
Ollama legacy plan. **The blocker is credentials, not the schema.**

### 6.6 Why it is deferred

1. The most common Gemini credential — an AI Studio API key (`AIza…`) — has
   **no quota API** at all.
2. The Gemini CLI OAuth path only serves **Workspace / Standard / Enterprise**
   seats; consumer accounts were sunset in June 2026. Standard and Enterprise
   are on a later schedule but still answer today.
3. Its consumer replacement (Antigravity CLI) is **unstable** as of Dec 2026,
   and its portable path (`agy usage --json`) needs the closed-source CLI signed
   in with a consumer account — there is no API-key mode.
4. If it is ever implemented, `usage-monitor-cli`'s `gemini.rs` is the best
   reference: roughly **2–3 days** of work, OAuth mode included.

---

## 7. Cross-cutting design notes

### 7.1 Units and shapes already covered

`Unit::{Usd, Cny, Credits, Tokens, Percent}` and `QuotaWindow` cover every case
above. No database or API schema change is required.

### 7.2 Credentials

Every API-key surface fits the existing encrypted `accounts.secret` column.
`config_json` needs:

| Provider | Config keys |
|---|---|
| Kimi PAYG | `region: "intl" \| "cn"` (currency + host) — **implemented** |
| Kimi Coding | `region`. No `base_url` override: see the note below. |
| Z.ai | `region: "intl" \| "cn"` (aliases `zai` / `bigmodel_cn`), optional team pair `organization_id` + `project_id` (sends `Bigmodel-Organization` / `Bigmodel-Project` headers + `?type=2`) — **implemented** |
| Xiaomi MiMo PAYG | none needed (currency comes from the payload) — **implemented** |
| Xiaomi MiMo Token Plan | `product: "token_plan"`, optional `host: "sgp" \| "platform"`, optional `auth_mode: "bearer" \| "cookie"` — **implemented** (community shape, no live capture) |
| MiniMax | `region: "intl" \| "cn"`, optional `product: "payg" \| "token_plan"`; key type auto-detected from the prefix — **implemented** |
| OpenCode Go | none needed — **implemented**; no host or region, the key comes from the OpenCode CLI login (Zen would need a separate `cookie` auth mode) |
| Mistral | none needed — **implemented**; fixed `api.mistral.ai` host, no `base_url` override |
| Google Gemini CLI | `project` (optional; some clients send `{}` and still get quota) |
| OpenAI Platform API | optional `monthly_budget` (USD) and optional `project_id` / `api_key_id` filter; fixed `api.openai.com` host, no `base_url` override — **implemented** |
| Google Antigravity CLI | `command` (allowlisted `agy`), `args` (allowlisted JSON usage flags), optional `home`, `timeout_secs` — **implemented** |
| OpenAI ChatGPT / Codex | optional `home` (for local `<home>/.codex/auth.json` when secret is `"local"`/`"auth.json"`/`"cli"`), optional `account_id` override; fixed `chatgpt.com` host, no `base_url` override — **implemented** |
| OpenRouter | none needed; fixed `openrouter.ai` host, no `base_url` override — **implemented** |

The Gemini OAuth surfaces need an explicit **refresh-token** auth mode: the
`accounts.secret` column stores the refresh token, not an API key, and the
access token is derived per poll.

**No `base_url` override for any provider.** `config_json` is writable through
the dashboard with any API credential, so a configurable host would let a
compromised or malicious dashboard write point the adapter at an attacker-controlled
server and exfiltrate the `Authorization` header. Regions are a fixed allowlist
instead.

### 7.3 Stability signalling — Implemented

Community-endpoint providers (`minimax`, `zai`, `kimi_coding`, `opencode_go`,
`openai_codex`, and `mimo` Token Plan) display an `"Unofficial"` badge with a
tooltip on their web dashboard card so upstream schema changes are clearly
signalled.

### 7.4 Error handling

Reuse the Ollama pattern: a secondary/optional call must never hide a valid
primary reading; park its error in `raw_json` (e.g. `usage_error`) and log with
`tracing::warn!` without the secret. Provider payload errors are common
(`code != 0` / `base_resp.status_code != 0` on HTTP 200) and must map to
`ProviderError::InvalidResponse`, not `Ok`.

### 7.5 Polling

Most endpoints are cheap single GETs. The Google rows are the exception:
`retrieveUserQuota` is a POST that may need a `loadCodeAssist` lookup or an
OAuth refresh, and the Antigravity CLI path spawns a process. Budget those
accordingly. Keep the existing 5–15 minute default; no provider above requires
more frequent polling. Do not poll on every menu bar refresh — the server's
poller remains the only writer.

### 7.6 Verification before implementation

Every "Community"/"Unverified" row needs one captured response before the
adapter is written. Procedure:

1. `curl -sS -H "Authorization: Bearer $KEY" <url> | jq .`
2. Redact ids/tokens, keep field names, save as
   `server/tests/fixtures/<provider>_<surface>.json`.
3. Write the parser against the fixture (the Ollama tests are the template).
4. Record the capture date in this file; add a test that fails loudly if the
   top-level envelope changes shape.

**OpenCode Go is the documented exception:** it shipped without a capture
(2026-12-14) because only an active subscription can produce a success payload.
The parser reads a fixed list of key aliases, keeps the raw payload and treats
missing meters as an error instead of a zero reading, so a live capture only
needs to confirm the direction of `percent` (§5.1).

### 7.7 Live probe log (2026-12-08, no valid keys)

Every host above was reached with a deliberately fake key from this machine to
confirm the path, the auth scheme and the error envelope. These are **live
captures of error responses**; the success payloads are still documented
samples.

| Endpoint | HTTP | Body | Consequence for the adapter |
|---|---|---|---|
| `api.moonshot.ai/v1/users/me/balance` | 401 | `{"error":{"message":"Invalid Authentication","type":"invalid_authentication_error"}}` | OpenAI-style error body; `Unauthorized` mapping is right, and the path is confirmed. |
| `api.moonshot.cn/v1/users/me/balance` | 401 | same as above | The CN mirror exists and behaves identically. |
| `api.xiaomimimo.com/v1/platform/balance` | 401 | `{"error":{"message":"Invalid API key.","code":"invalid_api_key"}}` | Path and auth layer confirmed. A request with the `api-key` header and one with no header are indistinguishable (`401 invalid_api_key` for both, also for `Authorization: Bearer`), so the "either header" claim still needs a real key. |
| `api.minimax.io/v1/token_plan/remains` | **200** | `{"base_resp":{"status_code":1004,"status_msg":"login fail: Please carry the API secret key in the 'Authorization' field..."}}` | Confirms Bearer auth on the international surface **and** that business errors ride inside HTTP 200 — `base_resp.status_code` must be checked, which `minimax.rs` does. |
| `api.minimax.io/account/query_balance` | 400 | `{"base_resp":{"status_code":1000,"status_msg":"biz error: code=2013, msg=params error"}}` | The endpoint exists; a syntactically plausible `sk-api-*` key fails as a params error, not a 401, so surface it verbatim (already sanitized). |
| `api.z.ai/api/monitor/usage/quota/limit` | **200** | `{"code":401,"msg":"token expired or incorrect","success":false}` | The `code` / `success` envelope is confirmed live. A Z.ai adapter **must** treat HTTP 200 with `success: false` as an error; relying on the status code alone would store a bogus reading. |
| `opencode.ai/zen/go/v1/usage` | 401 | `{"type":"error","error":{"type":"AuthError","message":"Unauthorized"}}` | Anthropic-style error envelope; the endpoint is live and Bearer-authenticated. |

**Gemini: only the AI Studio key surface was probed (2026-12-08).** A fake
`AIza…` key sent to `generativelanguage.googleapis.com` is rejected with
**HTTP 400** (`API_KEY_INVALID`) before any quota logic runs, so there is no
`429`/`401` quota envelope to learn from — not a "not probed" gap, just nothing
to capture. Both `cloudcode-pa` surfaces were **not** probed: they need a real
OAuth refresh token and there is none on this machine. Treat §6 as documented
samples until a token is available.

---

## 8. Suggested order

1. **Kimi PAYG balance** — ✅ done (`server/src/providers/kimi.rs`).
2. **Xiaomi MiMo PAYG** — ✅ done (`server/src/providers/mimo.rs`).
3. **MiniMax** — ✅ done (`server/src/providers/minimax.rs`, both branches).
4. **Z.ai Coding Plan** — ✅ done (`server/src/providers/zai.rs`).
5. **Kimi For Coding** / **OpenCode Go** — multi-window, but shapes vary;
   defensive parsing plus per-region fixtures. **OpenCode Go** ✅ done
   (`server/src/providers/opencode_go.rs`, community shape, no live capture).
   **Kimi For Coding** ✅ done (`server/src/providers/kimi_coding.rs`, community
   shape, no live capture).
6. **OpenCode Zen** — defer until `/zen/v1/balance` exists, or add an explicit
   cookie auth mode.
7. **Google Gemini CLI** — deferred; the AI Studio key has no quota API and the
   OAuth path covers only Workspace / Standard / Enterprise. Wait for the
   Antigravity CLI (`agy usage --json`) to stabilise or for a public Google
   quota API.
8. **Mistral** — ✅ done (`server/src/providers/mistral.rs`, live capture of
   `/v1/billing/budget`; USD primary from `api_budget`, `vibe_budget` exposed
   as "Vibe Code monthly", `/v1/billing/subscription` adds
   `llm_stats_plan_name`).
9. **OpenAI** — **ChatGPT / Codex (`openai_codex`)** ✅ done
   (`server/src/providers/openai_codex.rs`, live capture of
   `chatgpt.com/backend-api/wham/usage`) and **OpenAI Platform API (`openai`)**
   ✅ done (`server/src/providers/openai.rs`, documented shape of
   `/v1/organization/costs`, paginated month-to-date USD spend, optional
   `monthly_budget`, line-item breakdown).
10. **OpenRouter** — ✅ done (`server/src/providers/openrouter.rs`, documented
    shape, no live capture).
11. **Google Antigravity CLI (`antigravity`)** — ✅ done
    (`server/src/providers/antigravity.rs`, allowlisted `agy usage --json`
    adapter mirroring `qwen.rs`, documented shape, no live capture).
12. **Popular providers backlog** — see §14 (Anthropic Admin API, xAI / Grok,
    SiliconFlow, Fireworks, Together, Groq) to research in detail and implement
    next.

---

## 9. Open questions

- Kimi: currency on `.ai` vs `.cn` — determined by account region or host?
  Needs a live probe on both.
- Kimi Code: token vs request units after the token-based billing switch; and
  whether OAuth access tokens work on `/usages`.
- Kimi Code: is `totalQuota` monthly anniversary-based or calendar-month? The
  observed freeze→healthy transition was mid-month. Note that `totalQuota` is a
  **freeze flag, not a gauge**: `remaining` is sticky at `"99"` in both the
  frozen and the healthy state, so only `used > 0` is meaningful.
- Z.ai: does `quota/limit` return anything useful for PAYG-only accounts?
  Exact path of the BigModel CN prepaid balance endpoint?
- Z.ai: weekly reset — rolling from activation or fixed window? `nextResetTime`
  suggests fixed.
- Xiaomi: does `tokenPlan/usage` accept a plain Bearer key, or is the platform
  cookie mandatory?
- MiniMax: does an OAuth access token work on the CN surface where Bearer keys
  return `1004`?
- OpenCode: is `/zen/go/v1/usage` stable enough to expose, or should we wait
  for the official `/zen/v1/balance`? (OpenCode Go is now implemented against
  the community shape — see §5.1 — but stability is still unconfirmed.)
- OpenCode Go: is `percent` / `usagePercent` the **used** or the **remaining**
  share? The adapter assumes *used* until a live capture confirms it; flipping
  the fallback in `percent_pair` is a one-line change.
- Gemini: does Google plan a public quota API for AI Studio keys? (no signal
  that it does)
- Gemini: when will the Antigravity CLI endpoints be stable, and will Google
  publish the OAuth client credentials?
- OpenAI Platform API: does OpenAI plan a public endpoint for remaining prepaid
  credit balance? Until then, should `remaining` be `None` (spend-only card) or
  derived from a user-configured `monthly_budget` (or linked to the existing
  server budgets table)?
- OpenAI Platform API: confirm whether `/v1/organization/costs` with
  `group_by=line_item` is sufficient for model breakdown, or whether a secondary
  call to `/v1/organization/usage/completions` is worth the extra request.
- OpenAI ChatGPT / Codex (`wham/usage`): how long do Codex CLI OAuth access
  tokens live before refresh is required, and does server-side polling trigger
  Cloudflare / session invalidation on `chatgpt.com`?

---

## 10. Sources

- Kimi balance: <https://platform.kimi.ai/docs/api/balance>
- Kimi usage: `MoonshotAI/kimi-cli` (`ui/shell/usage.py`, `auth/platforms.py`)
- Kimi shape/variants: <https://github.com/wez/quotas/blob/master/docs-usage/kimi.md>
- Z.ai quota: <https://raw.githubusercontent.com/steipete/CodexBar/main/docs/zai.md>
- Z.ai response/fields: <https://github.com/wez/quotas/blob/master/docs-usage/zai.md>
- Z.ai key separation: <https://docs.z.ai/devpack/notice/api-key-management>
- Xiaomi balance: <https://mimo.mi.com/docs/en-US/api/asset/balance-get>
- Xiaomi token plan: <https://docs.rs/quotas/latest/src/quotas/providers/mimo.rs.html>
- MiniMax endpoints: `MiniMax-AI/cli` (`src/client/endpoints.ts`, `src/sdk/quota`, `src/types/api.ts`)
- MiniMax field bug: <https://github.com/MiniMax-AI/MiniMax-M2/issues/99>
- OpenCode: <https://raw.githubusercontent.com/steipete/CodexBar/main/docs/opencode.md>
- OpenCode Zen request: <https://github.com/anomalyco/opencode/issues/10448>
- Gemini — Google staff confirmation (no AI Studio quota API), answered by `Sai_Deepika_K` to `hyehwa`: <https://discuss.ai.google.dev/t/official-way-to-check-own-usage-limits-gemini-subscription-ai-studio-api-key-for-a-read-only-widget/206986>
- Gemini — OAuth client: <https://github.com/google-gemini/gemini-cli/blob/main/packages/core/src/code_assist/oauth2.ts>
- Gemini — `usage-monitor-cli` provider: <https://docs.rs/usage-monitor-cli/latest/src/usage_monitor_cli/provider/gemini.rs.html>
- Gemini — `Win-CodexBar`: <https://github.com/nesszer/Win-CodexBar/blob/main/rust/src/providers/gemini/api.rs>
- Gemini — consumer sunset: <https://developers.google.com/gemini-code-assist/docs/deprecations/code-assist-individuals>
- Gemini — Standard / Enterprise sunset schedule: <https://docs.cloud.google.com/gemini/docs/codeassist/sunset>
- Gemini — `remainingAmount` bug: <https://github.com/google-gemini/gemini-cli/issues/27363>
- Gemini — Cloud Quotas API: <https://cloud.google.com/docs/quotas/reference/rest>
- Antigravity — official `/usage` docs (`agy usage`, `--json`, v1.5.22+): <https://antigravity.google/docs/cli/commands/usage/>
- Antigravity — CLI reference (`agy usage` subcommand): <https://antigravity.google/docs/cli/reference/>
- Antigravity — observed `agy usage` output and group behaviour: <https://ponymux.com/guides/antigravity-cli-usage-limits>
- Antigravity — `agy-cli-usage` (independent reader, native JSON migration notes): <https://github.com/abruption/agy-cli-usage>
- Antigravity — `CodexBar` quota report: <https://github.com/steipete/CodexBar/issues/3789>
- Antigravity — `usagenow` tracker: <https://github.com/usagenow/usagenow>
- OpenAI — Administration / Costs & Usage API reference: <https://platform.openai.com/docs/api-reference/usage>
- OpenAI — Billing overview dashboard (manual credit balance check): <https://platform.openai.com/settings/organization/billing/overview>
- OpenAI — Codex CLI (`wham/usage` internal endpoint): community-documented in Codex CLI / `CodexBar` trackers
- OpenRouter — Credits API: <https://openrouter.ai/docs/api/api-reference/credits/get-credits>
- OpenRouter — Key info API: <https://openrouter.ai/docs/api/api-reference/api-keys/get-current-api-key>

---

## 11. Mistral — live capture, implemented

> **Implementation:** `server/src/providers/mistral.rs` (provider id `mistral`,
> alias `mistral_ai`). There is deliberately **no** `base_url` override: both
> billing paths are fixed on `api.mistral.ai` so a dashboard-writable config
> cannot leak the Bearer key.

- **Endpoints:**
  - `GET https://api.mistral.ai/v1/billing/budget` — monthly budgets.
  - `GET https://api.mistral.ai/v1/billing/subscription` — plan name.
- **Auth:** `Authorization: Bearer <MISTRAL_API_KEY>`
- **Budget response (live sample, 2026-12-18):**
  ```json
  {
    "vibe_budget": {
      "usage_percentage": 0.0,
      "initial_budget": 300.0,
      "currency": "USD",
      "reset_at": "2027-01-18T00:00:00Z",
      "payg_enabled": false,
      "windows": [
        {
          "name": "month",
          "counts_for": "customer",
          "amount": 300.0,
          "used": 0.0,
          "usage_percentage": 0.0,
          "resets_at": "2027-01-18T00:00:00Z"
        }
      ]
    },
    "api_budget": {
      "usage_percentage": 1.4472115333333333,
      "initial_budget": 30.0,
      "currency": "USD",
      "reset_at": "2027-01-18T00:00:00Z",
      "payg_enabled": false,
      "windows": [
        {
          "name": "month",
          "counts_for": "customer",
          "amount": 30.0,
          "used": 0.43416346,
          "usage_percentage": 1.4472115333333333,
          "resets_at": "2027-01-18T00:00:00Z"
        }
      ]
    },
    "merged": false,
    "usage_percentage": 1.4472115333333333,
    "initial_budget": 30.0,
    "currency": "USD",
    "reset_at": "2027-01-18T00:00:00Z"
  }
  ```
- **Subscription response (live sample):**
  ```json
  {
    "plan_name": "INDIVIDUAL",
    "payg_enabled": false,
    "vibe_payg_enabled": false,
    "enterprise": false
  }
  ```
- **Mapping:**
  - Currency is **USD** (never EUR), so the primary unit is `Unit::Usd`.
  - Primary is `api_budget`: `limit_total = initial_budget`,
    `used = windows[0].used` (authoritative), `remaining = initial_budget - used`,
    `reset_at = api_budget.reset_at`. `usage_percentage * initial_budget / 100`
    is a fallback only when `windows[].used` is missing.
  - `vibe_budget` becomes the `"Vibe Code monthly"` window when its
    `initial_budget` or `used` is greater than zero.
  - Each `api_budget.windows[]` entry becomes a USD window named from `name`
    (`month` → "Monthly", `week` → "Weekly", `5h` → "Session (5h)").
  - `plan_name` from the subscription endpoint is stored as
    `raw_json.llm_stats_plan_name`; a subscription failure is non-fatal and is
    recorded as `raw_json.subscription_error`.
- **Error handling:** HTTP `402` maps to `ProviderError::QuotaExhausted`; HTTP
  `403` maps to `ProviderError::Config("Mistral API key lacks
  see_org_inference_usage permission")`.

---

## 12. OpenAI — both Codex (live capture) and Platform API (documented) implemented (2026-12-31)

Two completely separate surfaces with different credentials and data shapes.
Both **OpenAI Platform API (`openai`)** and **ChatGPT / Codex (`openai_codex`)**
are implemented.

### 12.1 Platform API (Costs & Usage) — Implemented (documented shape, no live capture)

> **Implementation:** `server/src/providers/openai.rs` (provider id `openai`,
> aliases `openai_api` / `openai-api` / `openai_platform`). Fixed host
> `https://api.openai.com` (no `base_url` override). Paginates
> `/v1/organization/costs` across the current UTC calendar month (up to 20
> pages), sums USD spend into `used` and today's UTC bucket into
> `usage_24h_usd`, computes `remaining` from optional
> `config_json.monthly_budget`, and exposes per-`line_item` USD breakdown via
> `model_usage`. HTTP `403` maps to an Admin-key `ProviderError::Config` hint.
> Fixture `server/tests/fixtures/openai_costs.json` is a documented sample.

Official organization-level billing and usage endpoints.

- **Endpoints:**
  - `GET https://api.openai.com/v1/organization/costs` — billed spend in USD
    (`bucket_width=1d`, required `start_time` as Unix seconds; supports
    `end_time`, `group_by=line_item|project_id|api_key_id`, pagination via
    `has_more` / `next_page`).
  - `GET https://api.openai.com/v1/organization/usage/completions` — optional
    secondary endpoint for token/request counts (`bucket_width=1m|1h|1d`,
    `group_by=model|project_id|api_key_id|user_id`).
- **Auth:** `Authorization: Bearer <OPENAI_ADMIN_KEY>`
  - Requires an **Admin API Key** (`sk-admin-...`) created by an organization
    owner under *Organization → Admin keys*.
  - Standard project keys (`sk-proj-...`) are rejected with `401`/`403` and
    cannot read organization costs.
  - Admin keys are read/management keys and cannot invoke inference models.
- **Costs response (documented shape):**
  ```json
  {
    "object": "page",
    "data": [
      {
        "object": "bucket",
        "start_time": 1797465600,
        "end_time": 1797552000,
        "results": [
          {
            "object": "organization.costs.result",
            "amount": {
              "value": 0.054,
              "currency": "usd"
            },
            "line_item": "gpt-4o, input_tokens",
            "project_id": "proj_abc123",
            "api_key_id": "key_xyz789"
          }
        ]
      }
    ],
    "has_more": false,
    "next_page": null
  }
  ```
- **Notes / traps:**
  - **No remaining credit balance endpoint:** as of Dec 2026, OpenAI still has
    **no** public API to query remaining prepaid USD credits. The Costs API
    reports **billed spend (`used`)**, not remaining balance. (Exhausted
    credits only surface on inference calls as HTTP `429` with
    `credit_balance_exhausted` / `insufficient_quota`.)
  - **Pagination:** querying a full calendar month (`bucket_width=1d`, up to
    31 buckets) with `group_by` can span multiple pages — follow `has_more` /
    `next_page` with a hard page cap to avoid unbounded loops.
  - **Currency:** returned lowercase (`"usd"`); validate it rather than
    silently assuming USD.
  - **Granularity:** Costs API is daily (`1d`); finer buckets (`1m`/`1h`) are
    only on `/v1/organization/usage/*` (tokens, not USD).
  - **No `base_url` override:** fix the host to `https://api.openai.com` so a
    dashboard-writable `config_json` cannot exfiltrate the Admin key.

### 12.2 ChatGPT Plus / Pro / Codex CLI (`wham/usage`) — Implemented (live capture, 2026-12-31)

> **Implementation:** `server/src/providers/openai_codex.rs` (provider id
> `openai_codex`, aliases `openai-codex` / `codex` / `chatgpt`). Host is fixed
> to `https://chatgpt.com` (no `base_url` override). Supports hybrid auth:
> entering `"local"` / `"auth.json"` / `"cli"` as the secret reads
> `<home>/.codex/auth.json` (`tokens.access_token` + `tokens.account_id`)
> without touching `refresh_token` (so single-use refresh-token rotation never
> invalidates the local Codex CLI session); otherwise `secret` accepts either a
> raw `access_token` or an `auth.json` JSON blob, with optional
> `config_json.account_id` override. PII fields (`email`, `user_id`,
> `account_id`) are scrubbed from stored `raw_json`; `plan_type` is stored as
> `llm_stats_plan_type`.

Internal ChatGPT backend endpoint used by the OpenAI Codex CLI (`/usage` /
`/status`) to report subscription rate-limit windows.

- **Endpoint:** `GET https://chatgpt.com/backend-api/wham/usage`
- **Auth:**
  - `Authorization: Bearer <chatgpt_oauth_access_token>`
  - `ChatGPT-Account-Id: <account_id>`
  - Credentials originate from `codex login` (stored locally in
    `~/.codex/auth.json`).
- **Response (redacted live capture, 2026-12-31, `plan_type: "free"`):**
  ```json
  {
    "user_id": "user-REDACTED",
    "account_id": "00000000-0000-0000-0000-000000000000",
    "email": "user@example.com",
    "plan_type": "free",
    "rate_limit": {
      "allowed": true,
      "limit_reached": false,
      "primary_window": {
        "used_percent": 1,
        "limit_window_seconds": 2592000,
        "reset_after_seconds": 2558463,
        "reset_at": 1801300051
      },
      "secondary_window": null
    },
    "code_review_rate_limit": null,
    "additional_rate_limits": null,
    "model_usage": {},
    "credits": {
      "has_credits": false,
      "unlimited": false,
      "overage_limit_reached": false,
      "balance": null,
      "approx_local_messages": null,
      "approx_cloud_messages": null
    },
    "spend_control": {
      "reached": false,
      "individual_limit": null
    },
    "rate_limit_reached_type": null,
    "promo": null,
    "rate_limit_reset_credits": {
      "available_count": 0,
      "applicable_available_count": 0
    }
  }
  ```
- **Notes / traps:**
  - **Undocumented internal route:** lives under `chatgpt.com/backend-api/`,
    carries no stability guarantee, and may change or be protected by
    anti-bot checks without notice.
  - **Single-use refresh-token rotation:** OpenAI rotates `refresh_token` on
    every refresh (`refresh_token_invalidated`). Reading `access_token` from
    `~/.codex/auth.json` without refreshing avoids invalidating the user's
    local Codex CLI session.
  - **Dynamic window durations:** on `free` plans, `primary_window` has
    `limit_window_seconds: 2592000` (30 days = Monthly) and `secondary_window`
    is `null`; on Plus/Pro plans, `18000` = 5h session and `604800` = 7d
    weekly. Labels must be derived from `limit_window_seconds`, not hardcoded.
  - `used_percent` is **used** (0–100), so `remaining = 100.0 - used_percent`.
  - `reset_at` is Unix **seconds** (unlike Z.ai / MiniMax epoch milliseconds).

### 12.3 Mapping (when implemented)

| Surface | `NormalizedSnapshot` mapping |
|---|---|
| **Platform API (`openai`)** | `unit = Usd`; sum month-to-date `results[].amount.value` into `used`; `reset_at` = start of next UTC month. If optional `config_json.monthly_budget` is set, `limit_total = monthly_budget` and `remaining = (monthly_budget - used).max(0.0)`; otherwise `limit_total = None`, `remaining = None` (spend-only). Per-`line_item` totals can be preserved in `raw_json` for model breakdown. |
| **ChatGPT / Codex (`openai_codex`)** | `unit = Percent`; `QuotaWindow` for `primary_window` (`"Session (5h)"`) and `secondary_window` (`"Weekly"`), `used = used_percent`, `remaining = (100.0 - used_percent).clamp(0.0, 100.0)`, `reset_at = reset_at → RFC3339`. Primary metric = tightest window (lowest `remaining`). `rate_limit.limit_reached == true` or `allowed == false` surfaced in `raw_json` / warning state. |

### 12.4 Error handling notes

- **Platform API:** HTTP `401` → `ProviderError::Unauthorized`; HTTP `403` →
  `ProviderError::Config("OpenAI Admin API key (sk-admin-...) is required for
  /v1/organization/costs")`; HTTP `429` → `ProviderError::RateLimited`.
- **ChatGPT / Codex:** HTTP `401` / `403` → `ProviderError::ReauthRequired`
  (expired OAuth session or missing `ChatGPT-Account-Id`).

---

## 13. OpenRouter — documented shape, implemented (2026-12-31)

> **Implementation:** `server/src/providers/openrouter.rs` (provider id
> `openrouter`, aliases `open_router` / `open-router`). Fixed host
> `https://openrouter.ai` (no `base_url` override). **No live capture yet** —
> fixtures in `server/tests/fixtures/openrouter_credits.json` and
> `server/tests/fixtures/openrouter_key.json` are documented samples.

- **Endpoints:**
  - `GET https://openrouter.ai/api/v1/credits` — account-level balance
    (`data.total_credits`, `data.total_usage`, in USD). Requires a personal or
    management key.
  - `GET https://openrouter.ai/api/v1/key` — key-scoped limit and
    daily/weekly/monthly spend (`data.limit`, `data.limit_remaining`,
    `data.limit_reset`, `data.usage`, `data.usage_daily`, `data.usage_weekly`,
    `data.usage_monthly`). Works with any `sk-or-v1-*` key.
- **Auth:** `Authorization: Bearer <OPENROUTER_API_KEY>`
- **Strategy & mapping:**
  - Calls `/api/v1/credits` first; when it succeeds, `unit = Usd`,
    `remaining = (total_credits - total_usage).max(0.0)`,
    `limit_total = total_credits`, `used = total_usage`, and `/api/v1/key` is
    fetched best-effort to populate `usage_24h_usd` (`usage_daily`) and any
    key-limit `QuotaWindow`.
  - If `/api/v1/credits` returns HTTP `403` (restricted sub-key), falls back to
    `/api/v1/key` and reports key-scoped `limit_remaining` / `limit` / `usage`
    and `usage_daily`.
  - `data.label` is removed from stored `raw_json` so partial key prefixes are
    not persisted.

---

## 14. Popular providers research (2027-01-01)

Detailed evaluation of the 6 popular providers outside the original list.
**No live captures yet** — all shapes below are documented samples from
official docs and verified reference implementations.

### 14.1 SiliconFlow (`siliconflow`) — Implemented (documented shape, no live capture)

True prepaid balance with a regular Bearer API key — identical in shape to
DeepSeek and Kimi PAYG.

- **Endpoints:**
  - Global (USD): `GET https://api.siliconflow.com/v1/user/info`
  - China mainland (CNY): `GET https://api.siliconflow.cn/v1/user/info`
- **Auth:** `Authorization: Bearer <SILICONFLOW_API_KEY>`
- **Response (documented shape):**
  ```json
  {
    "code": 20000,
    "message": "OK",
    "status": true,
    "data": {
      "id": "userid",
      "name": "username",
      "image": "user_avatar_image_url",
      "email": "user_email_address",
      "isAdmin": false,
      "balance": "0.88",
      "status": "normal",
      "chargeBalance": "88.00",
      "totalBalance": "88.88"
    }
  }
  ```
- **Notes / traps:**
  - Financial fields (`balance`, `chargeBalance`, `totalBalance`) are **strings**.
  - `balance` is promotional/gift credit, `chargeBalance` is paid cash credit,
    `totalBalance` is the combined usable total.
  - Check `code != 20000` or `status == false` inside HTTP 200 →
    `ProviderError::InvalidResponse`.
  - **PII scrubbing:** remove `email`, `id`, `name`, `image` from stored
    `raw_json`.
  - Region via `config_json.region` (`"intl"` → `.com`/USD, `"cn"` → `.cn`/CNY);
    no `base_url` override.
- **Mapping:** `unit = Usd` (or `Cny` on `cn`), `remaining = totalBalance`,
  `secondary_balance = balance` (`secondary_label = "gift_balance"`).

### 14.2 Anthropic (`anthropic`) — Implemented (documented shape, no live capture)

Official organization-level cost reporting — mirrors OpenAI Platform API
(§12.1) closely.

- **Endpoint:** `GET https://api.anthropic.com/v1/organizations/cost_report`
  *(Anthropic also offers newer `/v1/organizations/analytics/cost`; both require
  an Admin key and return spend in lowest currency units.)*
- **Auth:**
  - `x-api-key: sk-ant-admin-...` (Organization Admin API key; standard
    workspace keys are rejected with `401`/`403`)
  - `anthropic-version: 2023-06-01`
- **Response (documented shape):**
  ```json
  {
    "data": [
      {
        "starting_at": "2026-11-01T00:00:00Z",
        "ending_at": "2026-11-02T00:00:00Z",
        "results": [
          {
            "amount": "123.45",
            "currency": "USD",
            "workspace_id": "ws_01H9G7YQ1XK5S6T8V9W0",
            "description": "Claude API usage",
            "cost_type": "tokens",
            "model": "claude-3-5-sonnet-20241022"
          }
        ]
      }
    ],
    "has_more": false,
    "next_page": null
  }
  ```
- **Notes / traps:**
  - **CRITICAL UNIT TRAP:** `amount` is a decimal string in **USD cents**
    (lowest currency units), NOT dollars! `"41280.000000"` = `$412.80 USD`.
    Always divide by `100.0`!
  - **No remaining credit balance endpoint:** reports billed spend (`used`)
    only. Support optional `config_json.monthly_budget` (USD) to compute
    `remaining = (budget - used).max(0.0)`, just like `openai.rs`.
  - Follow `has_more` / `next_page` pagination with a hard page cap.
  - Claude Pro / Max consumer subscriptions have no official quota API.
- **Mapping:** `unit = Usd`, `used` = month-to-date sum of `amount / 100.0`,
  `usage_24h_usd` = today's UTC bucket, `reset_at` = next UTC month start,
  `model_usage` aggregated by `model` / `description`.

### 14.3 xAI / Grok (`xai`) — Implemented (documented shape, no live capture)

Official Management API exposes the team's prepaid USD credit balance.

- **Endpoint:**
  `GET https://management-api.x.ai/v1/billing/teams/{team_id}/prepaid/balance`
- **Auth:** `Authorization: Bearer xai-mgmt-...` (Management Key from xAI
  Console → *Settings → Management Keys*) + `config_json.team_id` (required).
- **Response (documented shape):**
  ```json
  {
    "changes": [
      {
        "teamId": "65c1e471-205f-4566-9c5a-07198bcdf4ce",
        "changeOrigin": "PURCHASE",
        "topupStatus": "SUCCEEDED",
        "amount": { "val": "-1000" },
        "createTime": "2025-02-24T15:28:02.308840Z"
      }
    ],
    "total": {
      "val": "-1000"
    }
  }
  ```
- **Notes / traps:**
  - **CRITICAL SIGN & UNIT TRAP:** `total.val` is a string in **USD cents**
    with an **inverted ledger sign** — negative values mean positive remaining
    credit! `"-1000"` → `+$10.00 USD` remaining (`remaining = (-val / 100.0).max(0.0)`).
  - Validate `config_json.team_id` strictly (alphanumeric / UUID / hyphen only,
    no `/` or `..`) before interpolating into the path.
  - Scrub `invoiceId` / `invoiceNumber` / `teamId` from stored `raw_json` if
    desired.
- **Mapping:** `unit = Usd`, `remaining = (-total.val / 100.0).max(0.0)`.

### 14.4 Fireworks AI (`fireworks`) — Documented, spend-only

- **Endpoint:**
  `GET https://api.fireworks.ai/v1/accounts/{account_id}/billing/summary?startTime=...&endTime=...`
- **Auth:** `Authorization: Bearer <FIREWORKS_API_KEY>` +
  `config_json.account_id` (required, strictly validated).
- **Notes / traps:**
  - Reports rated account spend for the requested time window (not remaining
    prepaid credits). Supports optional `config_json.monthly_budget`.
  - Exact response field names should be verified with a live capture before
    shipping (or parsed defensively across common summary fields).

### 14.5 Together AI (`together`) — Documented, spend-only (org-admin key)

- **Endpoint:** `GET https://api.together.ai/v1/org/billing/usage`
- **Auth:** `Authorization: Bearer <TOGETHER_ORG_ADMIN_KEY>` (project-scoped
  keys cannot read org billing).
- **Notes / traps:**
  - Returns monthly cost-annotated `line_items[]` (USD `cost`), finalized
    through yesterday (daily) or last completed hour (hourly).
  - No public remaining credit balance endpoint (exhausted credits surface as
    HTTP `402 Payment Required` on inference calls).
  - Supports optional `config_json.monthly_budget`.

### 14.6 Groq (`groq`) — Deferred (no public balance or billing API)

- **No public REST endpoint** exists for account balance, remaining credits, or
  billing usage history (dashboard-only under *Settings → Billing* and
  *Dashboard → Usage*).
- Only per-request `x-ratelimit-*` headers are returned on inference calls.
- **Verdict: defer / do not ship** (same dead-end as Google Gemini AI Studio
  §6.1).

### 14.7 Recommended implementation order (new batch)

1. **SiliconFlow (`siliconflow`)** — true prepaid balance, regular API key,
   trivial & super clean.
2. **xAI / Grok (`xai`)** — true prepaid balance (watch the inverted-sign cents
   ledger!), requires Management key + `team_id`.
3. **Anthropic (`anthropic`)** — official Admin Cost API (watch USD cents
   `/ 100`!), mirrors `openai.rs` with optional `monthly_budget` + model
   breakdown.
4. **Fireworks AI (`fireworks`)** / **Together AI (`together`)** — spend-only
   billing summaries; lower priority until a live capture confirms exact field
   names.
5. **Groq (`groq`)** — **skip** (no public billing/balance API).
