# Provider Setup Guide

Step-by-step instructions for connecting all **17 supported providers** in `llm-stats`.

To add any account, open the web dashboard → **Subscriptions** → **Add subscription**, choose the **Provider**, enter the **Secret**, and (when applicable) set **Config JSON**. All secrets are encrypted at rest with AES-256-GCM on the server and never sent to macOS or Android clients.

> **Security note:** No provider accepts a `base_url` override in `config_json`. All API hosts are fixed allowlists in the server so a dashboard write cannot redirect credentials to an untrusted host.

> **Security note:** CLI-backed providers (QwenCloud `bl`, Google Antigravity `agy`) execute a local process on the **server host** when their account is polled. `config_json.command` is restricted to the allowlisted executable name (`bl` / `agy`, matched by file name), `config_json.args` to the documented read-only usage invocations, and `config_json.home` must be an absolute path without `..` segments; execution is bounded by a timeout with `kill_on_drop`. Since only the admin can write `config_json`, this is a trusted configuration surface — do not expose the dashboard to untrusted users.

---

## Quick Reference

| # | Provider | ID (`aliases`) | Auth type | Required `Config JSON` | Primary metric |
|---|---|---|---|---|---|
| 1 | [Ollama Cloud](#1-ollama-cloud-ollama) | `ollama` | API key | `{}` | USD balance or 5h/weekly `%` |
| 2 | [DeepSeek](#2-deepseek-deepseek) | `deepseek` | API key | `{}` | USD / CNY balance |
| 3 | [QwenCloud Token Plan](#3-qwencloud-token-plan-qwen_token_plan) | `qwen_token_plan` (`qwen`) | `bl` CLI OAuth | `{"command":"bl",...}` | Monthly `%` + credits |
| 4 | [Kimi / Moonshot (PAYG)](#4-kimi--moonshot-payg-kimi) | `kimi` (`moonshot`) | API key | `{"region":"intl"}` or `"cn"` | USD / CNY balance |
| 5 | [Kimi For Coding](#5-kimi-for-coding-kimi_coding) | `kimi_coding` (`kimi-coding`, `kimi_code`) | `sk-kimi-*` key | `{}` | 5h / weekly / monthly `%` |
| 6 | [Xiaomi MiMo (PAYG & Token Plan)](#6-xiaomi-mimo-mimo) | `mimo` (`xiaomi_mimo`) | API key (or cookie) | `{}` (PAYG) or `{"product":"token_plan"}` | CNY/USD balance or monthly tokens |
| 7 | [MiniMax (PAYG & Token Plan)](#7-minimax-minimax) | `minimax` | API key | `{}` (optional `region`, `product`) | USD balance or 5h/weekly `%` |
| 8 | [Z.ai / Zhipu GLM Coding Plan](#8-zai--zhipu-glm-coding-plan-zai) | `zai` (`zhipu`, `glm`, `bigmodel`) | API key | `{"region":"intl"}` or `"cn"` | 5h / weekly / monthly tokens |
| 9 | [OpenCode Go](#9-opencode-go-opencode_go) | `opencode_go` (`opencode`, `zen_go`) | CLI API key | `{}` | 5h / weekly / monthly `%` |
| 10 | [Mistral](#10-mistral-mistral) | `mistral` (`mistral_ai`) | API key | `{}` | USD API budget + Vibe Code |
| 11 | [OpenAI Codex / ChatGPT](#11-openai-codex--chatgpt-openai_codex) | `openai_codex` (`codex`, `chatgpt`) | `auth.json` or token | `{}` (optional `home`, `account_id`) | Dynamic 5h / weekly / monthly `%` |
| 12 | [OpenRouter](#12-openrouter-openrouter) | `openrouter` (`open-router`) | `sk-or-v1-*` key | `{}` | USD credits (+ daily spend & key limit) |
| 13 | [OpenAI Platform API](#13-openai-platform-api-openai) | `openai` (`openai_api`) | Admin key (`sk-admin-*`) | `{}` (optional `monthly_budget`) | Month-to-date USD spend |
| 14 | [Google Antigravity CLI](#14-google-antigravity-cli-antigravity) | `antigravity` (`agy`) | `agy` CLI login | `{"command":"agy",...}` | Weekly (+ optional 5h) `%` per group |
| 15 | [SiliconFlow](#15-siliconflow-siliconflow) | `siliconflow` (`silicon-flow`) | API key | `{"region":"intl"}` or `"cn"` | USD / CNY balance |
| 16 | [xAI / Grok](#16-xai--grok-xai) | `xai` (`grok`) | Management key (`xai-mgmt-*`) | `{"team_id":"..."}` | USD prepaid balance |
| 17 | [Anthropic (Admin API)](#17-anthropic-admin-api-anthropic) | `anthropic` (`claude`) | Admin key (`sk-ant-admin-*`) | `{}` (optional `monthly_budget`, `workspace_id`) | Month-to-date USD spend |

---

## 1. Ollama Cloud (`ollama`)

Tracks your Ollama Cloud subscription balance or legacy 5h/weekly percentage windows.

1. Sign in at [ollama.com](https://ollama.com) and create an API key in account settings.
2. In `llm-stats`, select **Ollama Cloud**.
3. **Secret:** paste your Ollama API key.
4. **Config JSON:** `{}` (leave empty).

> Add each Ollama subscription as a separate account if you maintain more than one.

---

## 2. DeepSeek (`deepseek`)

Tracks your prepaid USD or CNY balance via `GET https://api.deepseek.com/user/balance`.

1. Open [platform.deepseek.com](https://platform.deepseek.com) → **API keys** and create a key.
2. In `llm-stats`, select **DeepSeek**.
3. **Secret:** paste your DeepSeek API key (`sk-...`).
4. **Config JSON:** `{}` (currency is read automatically from the response).

---

## 3. QwenCloud Token Plan (`qwen_token_plan`)

Uses the official `bailian-cli` (`bl`) on the server host because QwenCloud does not expose a public REST balance endpoint for Token Plans.

1. Make sure `bl` is installed on the server (included automatically in the Docker image; for bare-metal installs see `README.md` → *Runtime dependencies on the host*).
2. Authenticate an isolated `HOME` directory on the server:
   ```bash
   # Docker Compose
   docker compose exec llm-stats mkdir -p /var/lib/llm-stats/qwen/account-1
   docker compose exec -e HOME=/var/lib/llm-stats/qwen/account-1 llm-stats bl login

   # Native systemd service
   sudo mkdir -p /var/lib/llm-stats/qwen/account-1
   sudo chown -R llmstats:llmstats /var/lib/llm-stats/qwen
   sudo -u llmstats HOME=/var/lib/llm-stats/qwen/account-1 bl login
   ```
3. Verify the CLI outputs JSON:
   ```bash
   HOME=/var/lib/llm-stats/qwen/account-1 bl usage token-plan --output json
   ```
4. In `llm-stats`, select **QwenCloud Token Plan**:
   - **Secret:** `cli` (placeholder; required by the form, ignored by the adapter).
   - **Config JSON:**
     ```json
     {
       "command": "bl",
       "args": ["usage", "token-plan", "--output", "json"],
       "home": "/var/lib/llm-stats/qwen/account-1",
       "timeout_secs": 15
     }
     ```
   - Optional: add `"token_limit": 1000000` if you want a custom credit ceiling.

> **Common pitfall:** `command` must resolve to the `bl` binary name and `home` must be an absolute path without `..`. If the OAuth session expires, re-run `bl login` with the same `HOME`.

---

## 4. Kimi / Moonshot PAYG (`kimi`)

Tracks prepaid balance via `/v1/users/me/balance`. International (`.ai`, USD) and China (`.cn`, CNY) platforms are **separate** — keys do not work across regions.

1. Create an API key on [platform.moonshot.ai](https://platform.moonshot.ai) (`intl`) or [platform.moonshot.cn](https://platform.moonshot.cn) (`cn`).
2. In `llm-stats`, select **Kimi (Moonshot)**.
3. **Secret:** paste your Moonshot API key.
4. **Config JSON:**
   ```json
   { "region": "intl" }
   ```
   *(Use `"cn"` for Mainland China accounts.)*

> **Note:** Voucher balance is shown as secondary balance; negative `cash_balance` (debt) is preserved in `raw_json.llm_stats_cash_balance`.

---

## 5. Kimi For Coding (`kimi_coding`)

Tracks the Kimi For Coding subscription (`5h`, `Weekly`, `Monthly total`, `Monthly code` windows) via `GET https://api.kimi.com/coding/v1/usages`.

1. Generate your coding subscription key (`sk-kimi-...`) from the Kimi For Coding dashboard.
2. In `llm-stats`, select **Kimi For Coding**.
3. **Secret:** paste the `sk-kimi-...` key.
4. **Config JSON:** `{}`.

> **Common pitfall:** Regular Moonshot PAYG keys do **not** work here — add PAYG accounts under **Kimi (Moonshot)** instead. If your monthly membership cap freezes the plan (`totalQuota.used > 0`), it surfaces as a `"Monthly quota frozen"` window.

---

## 6. Xiaomi MiMo (`mimo`)

Supports both **PAYG balance** (default) and **Monthly Token Plan** under the same provider.

### 6a. PAYG Balance (default)
1. Create an API key on the Xiaomi MiMo platform.
2. In `llm-stats`, select **Xiaomi MiMo**.
3. **Secret:** paste your MiMo API key (`sk-...`).
4. **Config JSON:** `{}` (or `{"product": "payg"}`).

### 6b. Monthly Token Plan
1. Obtain your MiMo Token Plan Bearer key (or platform `api-platform_serviceToken` cookie if using cookie mode).
2. In `llm-stats`, select **Xiaomi MiMo**.
3. **Secret:** paste your key (or cookie token).
4. **Config JSON:**
   ```json
   {
     "product": "token_plan",
     "host": "sgp",
     "auth_mode": "bearer"
   }
   ```
   - `host`: `"sgp"` (default → `token-plan-sgp.xiaomimimo.com`) or `"platform"` (`platform.xiaomimimo.com`).
   - `auth_mode`: `"bearer"` (default) or `"cookie"`.

---

## 7. MiniMax (`minimax`)

Automatically detects PAYG vs Token Plan from the key prefix (`sk-api-*` → PAYG balance; any other key → Token Plan 5h + weekly windows).

1. Create an API key on [platform.minimax.io](https://platform.minimax.io) (`intl`) or [platform.minimaxi.com](https://platform.minimaxi.com) (`cn`).
2. In `llm-stats`, select **MiniMax**.
3. **Secret:** paste your MiniMax key.
4. **Config JSON:**
   - Default (international, auto-detected product): `{}`
   - Explicit override:
     ```json
     {
       "region": "intl",
       "product": "token_plan"
     }
     ```
     *(Valid `region`: `"intl"` or `"cn"`; valid `product`: `"payg"` or `"token_plan"`.)*

> **Common pitfall:** The CN surface (`api.minimaxi.com`) has historically rejected Bearer keys with business code `1004` on some Token Plan accounts. International (`api.minimax.io`) is the reliable surface.

---

## 8. Z.ai / Zhipu GLM Coding Plan (`zai`)

Tracks GLM Coding Plan token and MCP windows (`5h`, `Weekly`, `Monthly`) via `/api/monitor/usage/quota/limit`.

1. Create a **Coding Plan** API key on [z.ai](https://z.ai) (`intl`) or [open.bigmodel.cn](https://open.bigmodel.cn) (`cn`).
2. In `llm-stats`, select **Z.ai (GLM Coding Plan)**.
3. **Secret:** paste your Coding Plan API key.
4. **Config JSON:**
   - Personal account:
     ```json
     { "region": "intl" }
     ```
     *(Use `"cn"` for `open.bigmodel.cn`.)*
   - Team account (sends `Bigmodel-Organization` + `Bigmodel-Project` headers and `?type=2`):
     ```json
     {
       "region": "intl",
       "organization_id": "your-org-id",
       "project_id": "your-project-id"
     }
     ```

> **Common pitfall:** PAYG keys and Coding Plan keys are separate and not interchangeable. An empty `limits` list is treated as a configuration error rather than `0% used`.

---

## 9. OpenCode Go (`opencode_go`)

Tracks OpenCode Go subscription meters (`Session (5h)`, `Weekly`, `Monthly`) via `GET https://opencode.ai/zen/go/v1/usage`.

1. Sign in with the OpenCode CLI and copy your `OPENCODE_API_KEY`.
2. In `llm-stats`, select **OpenCode Go**.
3. **Secret:** paste your OpenCode Go API key.
4. **Config JSON:** `{}`.

> **Note:** OpenCode Zen prepaid credits use browser session cookies only and are not supported by this adapter.

---

## 10. Mistral (`mistral`)

Tracks monthly USD `api_budget`, `vibe_budget` ("Vibe Code monthly"), and plan name via `/v1/billing/budget` and `/v1/billing/subscription`.

1. Open [console.mistral.ai/api-keys](https://console.mistral.ai/api-keys) and create a key with **`see_org_inference_usage`** permission.
2. In `llm-stats`, select **Mistral**.
3. **Secret:** paste your Mistral API key.
4. **Config JSON:** `{}`.

> **Common pitfall:** HTTP `403` means the key is missing the `see_org_inference_usage` permission. HTTP `402` maps to `QuotaExhausted`.

---

## 11. OpenAI Codex / ChatGPT (`openai_codex`)

Tracks ChatGPT / Codex subscription rate-limit windows (`Session (5h)`, `Weekly`, or `Monthly` on Free plans) via `GET https://chatgpt.com/backend-api/wham/usage`.

### Option A: Server on the same machine as Codex CLI (recommended locally)
1. Run `codex login` locally so `~/.codex/auth.json` exists.
2. In `llm-stats`, select **OpenAI Codex**.
3. **Secret:** `local` *(or `auth.json` / `cli`)*.
4. **Config JSON:**
   - `{}` to use the server process's `$HOME/.codex/auth.json`, or
   - `{"home": "/Users/yourname"}` if the server runs under a different `HOME`.

### Option B: Remote server (no Codex CLI installed on the server)
1. Copy the contents of your local `~/.codex/auth.json` (or just `tokens.access_token`).
2. In `llm-stats`, select **OpenAI Codex**.
3. **Secret:** paste the entire `auth.json` JSON **or** just the raw `access_token`.
4. **Config JSON:** `{}` *(or `{"account_id": "<uuid>"}` if you pasted only the raw `access_token`)*.

> **Token expiration note:** The adapter deliberately **does not** rotate `refresh_token` because OpenAI refresh tokens are single-use (`refresh_token_invalidated`) and refreshing from a copy would sign out your local Codex CLI. When the `access_token` expires (~8–10 days), `llm-stats` reports `re-auth required` — update the secret with a fresh `auth.json` (or run `codex` locally if using Option A).

---

## 12. OpenRouter (`openrouter`)

Tracks account-wide USD credits via `/api/v1/credits` plus daily spend (`usage_24h_usd`) and key-scoped limits via `/api/v1/key`.

1. Open [openrouter.ai/settings/keys](https://openrouter.ai/settings/keys) and create an API key (`sk-or-v1-...`).
   - A **personal / management key** reads total account credits (`/api/v1/credits`) **and** enriches with `/api/v1/key`.
   - A **restricted sub-key** gets HTTP `403` on `/api/v1/credits` and automatically falls back to `/api/v1/key` (reporting key-scoped limit, remaining, and daily spend).
2. In `llm-stats`, select **OpenRouter**.
3. **Secret:** paste your `sk-or-v1-...` key.
4. **Config JSON:** `{}`.

---

## 13. OpenAI Platform API (`openai`)

Tracks month-to-date USD spend, today's UTC spend (`usage_24h_usd`), and per-line-item model breakdown via `GET https://api.openai.com/v1/organization/costs`.

1. As an OpenAI Organization Owner, open **Settings → Organization → Admin keys** on [platform.openai.com](https://platform.openai.com) and create an **Admin API Key** (`sk-admin-...`).
2. In `llm-stats`, select **OpenAI Platform API**.
3. **Secret:** paste your `sk-admin-...` key.
4. **Config JSON:**
   - Spend-only (no remaining cap): `{}`
   - With a monthly USD budget cap and optional filters:
     ```json
     {
       "monthly_budget": 50,
       "project_id": "proj_...",
       "api_key_id": "key_..."
     }
     ```

> **Common pitfall:** Standard project keys (`sk-proj-...`) cannot read `/v1/organization/costs` and will fail with HTTP `403`. OpenAI does not provide a public endpoint for remaining prepaid credit balance — use `monthly_budget` if you want a remaining-USD bar.

---

## 14. Google Antigravity CLI (`antigravity`)

Runs the official `agy` CLI (`agy usage --json`) on the server host to track per-model-group `Weekly` (and optional `Session (5h)`) quota percentages.

1. Install the `agy` CLI on the server host and sign in with your consumer account:
   ```bash
   agy login
   agy usage --json
   ```
   *(If running as a dedicated service user such as `llmstats`, run `agy login` with an isolated `HOME` directory just like QwenCloud `bl`.)*
2. In `llm-stats`, select **Google Antigravity CLI**.
3. **Secret:** `cli` (placeholder; ignored by the adapter).
4. **Config JSON:**
   ```json
   {
     "command": "agy",
     "args": ["usage", "--json"],
     "home": "/var/lib/llm-stats/antigravity/account-1",
     "timeout_secs": 15
   }
   ```
   *(Omit `"home"` to use the service user's default `$HOME`.)*

> **Note:** `agy usage` works only with consumer logins, not Gemini AI Studio API keys (`AIza...`). Free `Antigravity Starter` accounts return weekly buckets only (no 5h window), which is handled automatically.

---

## 15. SiliconFlow (`siliconflow`)

Tracks your prepaid balance (`totalBalance`, plus gift/promotional `balance` as secondary balance) via `GET /v1/user/info`.

1. Create an API key on [cloud.siliconflow.com](https://cloud.siliconflow.com) (`intl`, USD) or [cloud.siliconflow.cn](https://cloud.siliconflow.cn) (`cn`, CNY).
2. In `llm-stats`, select **SiliconFlow**.
3. **Secret:** paste your SiliconFlow API key.
4. **Config JSON:**
   ```json
   { "region": "intl" }
   ```
   *(Use `"cn"` for Mainland China CNY accounts.)*

---

## 16. xAI / Grok (`xai`)

Tracks your team's prepaid USD credit balance via `GET https://management-api.x.ai/v1/billing/teams/{team_id}/prepaid/balance`.

1. Open the xAI Console → **Settings → Management Keys** and create a **Management API Key** (`xai-mgmt-...`) with billing read permission.
2. Copy your **Team ID** from the xAI Console URL or team settings.
3. In `llm-stats`, select **xAI (Grok)**.
4. **Secret:** paste your `xai-mgmt-...` Management key.
5. **Config JSON:**
   ```json
   { "team_id": "your-team-id" }
   ```

> **Common pitfall:** Regular inference keys (`xai-...`) cannot access `management-api.x.ai` and will fail with HTTP `403`.

---

## 17. Anthropic Admin API (`anthropic`)

Tracks month-to-date USD spend, today's UTC spend (`usage_24h_usd`), and per-model breakdown via `GET https://api.anthropic.com/v1/organizations/cost_report`.

1. As an Anthropic Organization Admin, create an **Admin API Key** (`sk-ant-admin-...`) in the Anthropic Console.
2. In `llm-stats`, select **Anthropic (Admin API)**.
3. **Secret:** paste your `sk-ant-admin-...` key.
4. **Config JSON:**
   - Spend-only: `{}`
   - With a monthly USD budget cap and optional workspace filter:
     ```json
     {
       "monthly_budget": 50,
       "workspace_id": "ws_..."
     }
     ```

> **Common pitfall:** Standard workspace keys (`sk-ant-api...`) are rejected with HTTP `403`. Anthropic does not expose a public remaining prepaid balance endpoint (nor a Claude Pro/Max subscription quota API) — use `monthly_budget` if you want a remaining-USD bar.
