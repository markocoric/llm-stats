# Provider Research — Kimi, Z.ai, Xiaomi MiMo, MiniMax, OpenCode

> **Status:** Kimi PAYG, Xiaomi MiMo PAYG and MiniMax (balance + Token Plan) are
> implemented (`server/src/providers/*.rs`, provider ids `kimi`, `mimo`,
> `minimax`); the rest is research only. The fixtures in
> `server/tests/fixtures/` are **documented samples, not live captures** — no key
> for these providers exists on this machine, so re-verify against a real
> response before trusting a new field.
> **Research date:** 2026-12-08.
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
| Kimi | For Coding | `GET https://api.kimi.com/coding/v1/usages` | Bearer `sk-kimi-*` | 5h + weekly + monthly ratio | **Community** | medium |
| Z.ai | GLM Coding Plan | `GET https://api.z.ai/api/monitor/usage/quota/limit` | Bearer | 5h + weekly + monthly MCP | **Community** (stable) | low |
| Xiaomi | MiMo PAYG | `GET https://api.xiaomimimo.com/v1/platform/balance` | `api-key:` | cash / gift / frozen / credit | **Implemented** (documented shape) | done |
| Xiaomi | MiMo Token Plan | `GET https://token-plan-sgp.xiaomimimo.com/v1/tokenPlan/usage` | Bearer | monthly tokens `used/limit` | **Unverified** | low |
| MiniMax | PAYG | `GET https://api.minimax.io/account/query_balance` | Bearer `sk-api-*` | available / cash / voucher / owed | **Implemented** (community shape) | done |
| MiniMax | Token Plan | `GET https://api.minimax.io/v1/token_plan/remains` | Bearer | 5h + weekly request counts | **Implemented** (community shape) | done |
| OpenCode | Go (subscription) | `GET https://opencode.ai/zen/go/v1/usage` | Bearer | rolling + weekly + monthly % | **Community** | low |
| OpenCode | Zen (credits) | console only | **session cookie** | USD balance | **Unverified / no API** | defer |

**Key architectural takeaway:** four of these providers expose the same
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

### 1.2 Kimi For Coding — Community (undocumented, from `kimi-cli`)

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
  - `is_available` is computed as `total_available - frozen_balance > 0`.
  - `currency` is returned per entry — do not hardcode CNY.
  - `balance_infos` is an array but currently has exactly one element.

### 3.2 Token Plan — Unverified (bearer path)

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

PAYG → `unit = Usd`/`Cny` from `currency`, `remaining = total_available`,
`secondary_balance = gift_balance` (`secondary_label = "gift"`); expose
`cash_balance` / `frozen_balance` in `raw_json` only. Token Plan → one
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

## 6. Cross-cutting design notes

### 6.1 Units and shapes already covered

`Unit::{Usd, Cny, Credits, Tokens, Percent}` and `QuotaWindow` cover every case
above. No database or API schema change is required.

### 6.2 Credentials

Every API-key surface fits the existing encrypted `accounts.secret` column.
`config_json` needs:

| Provider | Config keys |
|---|---|
| Kimi PAYG | `region: "intl" \| "cn"` (currency + host) — **implemented** |
| Kimi Coding | `region`. No `base_url` override: see the note below. |
| Z.ai | `region: "zai" \| "bigmodel_cn"`; team: `organization_id`, `project_id` |
| Xiaomi MiMo PAYG | none needed (currency comes from the payload) — **implemented** |
| Xiaomi MiMo Token Plan | would need a host choice; blocked on a live capture |
| MiniMax | `region: "intl" \| "cn"`, optional `product: "payg" \| "token_plan"`; key type auto-detected from the prefix — **implemented** |
| OpenCode Go | `product: "go"` (Zen would need a separate `cookie` auth mode) |

**No `base_url` override for any provider.** `config_json` is writable through
the dashboard with any API credential, so a configurable host would let a
compromised or malicious dashboard write point the adapter at an attacker-controlled
server and exfiltrate the `Authorization` header. Regions are a fixed allowlist
instead.

### 6.3 Stability signalling

Add a per-provider `source` marker (`documented` / `community`) and surface it
in the dashboard card, e.g. "unofficial endpoint". Otherwise the first schema
change at Z.ai/Kimi/MiniMax reads as *our* bug.

### 6.4 Error handling

Reuse the Ollama pattern: a secondary/optional call must never hide a valid
primary reading; park its error in `raw_json` (e.g. `usage_error`) and log with
`tracing::warn!` without the secret. Provider payload errors are common
(`code != 0` / `base_resp.status_code != 0` on HTTP 200) and must map to
`ProviderError::InvalidResponse`, not `Ok`.

### 6.5 Polling

All endpoints are cheap single GETs. Keep the existing 5–15 minute default; no
provider above requires more frequent polling. Do not poll on every menu bar
refresh — the server's poller remains the only writer.

### 6.6 Verification before implementation

Every "Community"/"Unverified" row needs one captured response before the
adapter is written. Procedure:

1. `curl -sS -H "Authorization: Bearer $KEY" <url> | jq .`
2. Redact ids/tokens, keep field names, save as
   `server/tests/fixtures/<provider>_<surface>.json`.
3. Write the parser against the fixture (the Ollama tests are the template).
4. Record the capture date in this file; add a test that fails loudly if the
   top-level envelope changes shape.

### 6.7 Live probe log (2026-12-08, no valid keys)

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

---

## 7. Suggested order

1. **Kimi PAYG balance** — ✅ done (`server/src/providers/kimi.rs`).
2. **Xiaomi MiMo PAYG** — ✅ done (`server/src/providers/mimo.rs`).
3. **MiniMax** — ✅ done (`server/src/providers/minimax.rs`, both branches).
4. **Z.ai Coding Plan** — highest value (same 5h/weekly pattern as Ollama);
   capture a fixture first.
5. **Kimi For Coding** / **OpenCode Go** — multi-window, but shapes vary;
   defensive parsing plus per-region fixtures.
6. **OpenCode Zen** — defer until `/zen/v1/balance` exists, or add an explicit
   cookie auth mode.

---

## 8. Open questions

- Kimi: currency on `.ai` vs `.cn` — determined by account region or host?
  Needs a live probe on both.
- Kimi Code: token vs request units after the token-based billing switch; and
  whether OAuth access tokens work on `/usages`.
- Kimi Code: is `totalQuota` monthly anniversary-based or calendar-month? The
  observed freeze→healthy transition was mid-month.
- Z.ai: does `quota/limit` return anything useful for PAYG-only accounts?
  Exact path of the BigModel CN prepaid balance endpoint?
- Z.ai: weekly reset — rolling from activation or fixed window? `nextResetTime`
  suggests fixed.
- Xiaomi: does `tokenPlan/usage` accept a plain Bearer key, or is the platform
  cookie mandatory?
- MiniMax: does an OAuth access token work on the CN surface where Bearer keys
  return `1004`?
- OpenCode: is `/zen/go/v1/usage` stable enough to expose, or should we wait
  for the official `/zen/v1/balance`?

---

## 9. Sources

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
