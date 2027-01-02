'use strict';

(() => {
  const AUTO_REFRESH_MS = 60_000;
  const REQUEST_TIMEOUT_MS = 20_000;

  const RANGE_LABELS = {
    '24h': 'last 24 hours',
    '7d': 'last 7 days',
    '30d': 'last 30 days',
    '90d': 'last 90 days',
  };

  const PROVIDERS = {
    ollama: { label: 'Ollama Cloud', accent: '#f97316' },
    deepseek: { label: 'DeepSeek', accent: '#3b82f6' },
    qwen_token_plan: { label: 'QwenCloud Token Plan', accent: '#a855f7' },
    kimi: { label: 'Kimi', accent: '#6366f1' },
    mimo: { label: 'Xiaomi MiMo', accent: '#0d9488' },
    minimax: { label: 'MiniMax', accent: '#db2777', unofficial: true },
    zai: { label: 'Z.ai', accent: '#16a34a', unofficial: true },
    kimi_coding: { label: 'Kimi For Coding', accent: '#4f46e5', unofficial: true },
    opencode_go: { label: 'OpenCode Go', accent: '#f43f5e', unofficial: true },
    mistral: { label: 'Mistral', accent: '#ff8205' },
    openai_codex: { label: 'OpenAI Codex', accent: '#10a37f', unofficial: true },
    openrouter: { label: 'OpenRouter', accent: '#7c3aed' },
    openai: { label: 'OpenAI Platform API', accent: '#059669' },
    antigravity: { label: 'Google Antigravity', accent: '#2563eb' },
    siliconflow: { label: 'SiliconFlow', accent: '#8b5cf6' },
    xai: { label: 'xAI (Grok)', accent: '#94a3b8' },
    anthropic: { label: 'Anthropic', accent: '#d97757' },
  };

  const PRICING_PROVIDERS = [
    { key: 'openai', label: 'OpenAI' },
    { key: 'anthropic', label: 'Anthropic' },
    { key: 'mistral', label: 'Mistral' },
    { key: 'deepseek', label: 'DeepSeek' },
    { key: 'ollama', label: 'Ollama' },
    { key: 'qwen', label: 'Qwen' },
    { key: 'kimi', label: 'Kimi' },
    { key: 'mimo', label: 'Xiaomi MiMo' },
    { key: 'minimax', label: 'MiniMax' },
    { key: 'zai', label: 'Z.ai' },
    { key: 'opencode_go', label: 'OpenCode Go' },
  ];

  const state = {
    summary: null,
    editingId: null,
    historyId: null,
    historyAccount: null,
    historyRange: '7d',
    historySeq: 0,
    chart: null,
    analyticsRange: '7d',
    analyticsSeq: 0,
    analyticsChart: null,
    costSeq: 0,
    planSeq: 0,
    pricingSeq: 0,
    pricingProvider: 'openai',
    pricingChart: null,
    view: 'subscriptions',
    summaryTimer: null,
    countdownTimer: null,
    loading: false,
    accountPlansSeq: 0,
  };

  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];

  // ------------------------------------------------------------------ API

  class ApiError extends Error {
    constructor(message, status, payload) {
      super(message);
      this.name = 'ApiError';
      this.status = status;
      this.payload = payload;
    }
  }

  async function api(path, { method = 'GET', body, timeoutMs = REQUEST_TIMEOUT_MS } = {}) {
    const controller = new AbortController();
    const timeoutId = window.setTimeout(() => controller.abort(), timeoutMs);
    const headers = { accept: 'application/json' };
    if (body !== undefined) headers['content-type'] = 'application/json';

    try {
      const response = await fetch(path, {
        method,
        credentials: 'same-origin',
        headers,
        body: body === undefined ? undefined : JSON.stringify(body),
        signal: controller.signal,
      });

      const text = await response.text();
      let payload = null;
      if (text) {
        try {
          payload = JSON.parse(text);
        } catch {
          payload = { raw: text };
        }
      }

      if (!response.ok) {
        const message =
          payload?.error?.message || `Request failed with HTTP ${response.status}`;
        throw new ApiError(message, response.status, payload);
      }

      return payload;
    } catch (error) {
      if (error && error.name === 'AbortError') {
        throw new ApiError('The request timed out.', 0, null);
      }
      throw error;
    } finally {
      window.clearTimeout(timeoutId);
    }
  }

  // -------------------------------------------------------------- helpers

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined && text !== null) node.textContent = String(text);
    return node;
  }

  function makeButton(label, className, onClick, title) {
    const button = el('button', className, label);
    button.type = 'button';
    if (title) button.title = title;
    if (onClick) {
      button.addEventListener('click', (event) => {
        event.stopPropagation();
        onClick(event);
      });
    }
    return button;
  }

  function hasValue(value) {
    return value !== null && value !== undefined;
  }

  function clamp(value, min, max) {
    return Math.min(max, Math.max(min, value));
  }

  function providerMeta(provider) {
    return PROVIDERS[provider] || { label: provider, accent: '#64748b' };
  }

  function formatNumber(value) {
    try {
      return new Intl.NumberFormat(undefined, { maximumFractionDigits: 2 }).format(value);
    } catch {
      return String(value);
    }
  }

  function formatCompact(value) {
    try {
      return new Intl.NumberFormat(undefined, {
        notation: 'compact',
        maximumFractionDigits: 1,
      }).format(value);
    } catch {
      return formatNumber(value);
    }
  }

  function formatUnitValue(value, unit) {
    if (!hasValue(value) || !Number.isFinite(Number(value))) return '—';
    const number = Number(value);

    if (unit === 'USD' || unit === 'CNY') {
      try {
        return new Intl.NumberFormat(undefined, {
          style: 'currency',
          currency: unit,
          maximumFractionDigits: 2,
        }).format(number);
      } catch {
        return `${number.toFixed(2)} ${unit}`;
      }
    }

    if (unit === 'PERCENT') return `${number.toFixed(1)}%`;
    if (unit === 'TOKENS') return `${formatCompact(number)} tokens`;
    return `${formatNumber(number)} credits`;
  }

  function formatAxisValue(value, unit) {
    if (!Number.isFinite(value)) return '';
    if (unit === 'PERCENT') return `${Math.round(value)}%`;
    if (unit === 'USD' || unit === 'CNY') {
      try {
        return new Intl.NumberFormat(undefined, {
          style: 'currency',
          currency: unit,
          notation: 'compact',
          maximumFractionDigits: 1,
        }).format(value);
      } catch {
        return `${Math.round(value)} ${unit}`;
      }
    }
    return formatCompact(value);
  }

  function formatSecondary(balance, label, primaryUnit) {
    const unit =
      label === 'purchased_usd'
        ? 'USD'
        : label === 'weekly_remaining_percent'
          ? 'PERCENT'
          : primaryUnit || 'USD';
    const name =
      label === 'purchased_usd'
        ? 'purchased'
        : label === 'granted_balance'
          ? 'granted'
          : label === 'voucher_balance'
            ? 'vouchers'
            : label === 'gift_balance'
              ? 'gift'
              : label || 'secondary';
    return `${formatUnitValue(balance, unit)} ${name}`;
  }

  function relativeTime(iso) {
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return '';
    const seconds = Math.round((Date.now() - date.getTime()) / 1000);
    if (seconds < 45) return 'just now';
    const minutes = Math.round(seconds / 60);
    if (minutes < 60) return `${minutes}m ago`;
    const hours = Math.round(minutes / 60);
    if (hours < 24) return `${hours}h ago`;
    return `${Math.round(hours / 24)}d ago`;
  }

  function resetText(iso) {
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return 'reset unknown';
    const diff = date.getTime() - Date.now();
    if (diff <= 0) return 'reset due';

    const minutes = Math.floor(diff / 60_000);
    const days = Math.floor(minutes / 1440);
    const hours = Math.floor((minutes % 1440) / 60);
    const mins = minutes % 60;

    if (days > 0) return `resets in ${days}d ${hours}h`;
    if (hours > 0) return `resets in ${hours}h ${mins}m`;
    return `resets in ${Math.max(1, mins)}m`;
  }

  function formatShortTime(iso) {
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return iso;
    const ageDays = (Date.now() - date.getTime()) / 86_400_000;
    if (ageDays > 2) {
      return date.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
    }
    return date.toLocaleString(undefined, {
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
    });
  }

  function hexToRgba(hex, alpha) {
    const match = /^#?([0-9a-f]{6})$/i.exec(hex);
    if (!match) return `rgba(99, 102, 241, ${alpha})`;
    const value = match[1];
    const red = parseInt(value.slice(0, 2), 16);
    const green = parseInt(value.slice(2, 4), 16);
    const blue = parseInt(value.slice(4, 6), 16);
    return `rgba(${red}, ${green}, ${blue}, ${alpha})`;
  }

  function setBusy(button, busy, busyLabel) {
    if (!button) return;
    if (busy) {
      if (!button.dataset.idleLabel) button.dataset.idleLabel = button.textContent;
      button.disabled = true;
      if (busyLabel) button.textContent = busyLabel;
    } else {
      button.disabled = false;
      if (button.dataset.idleLabel) {
        button.textContent = button.dataset.idleLabel;
        delete button.dataset.idleLabel;
      }
    }
  }

  function toast(message, kind = 'info') {
    const item = el('div', `toast ${kind}`, message);
    $('#toast-region').append(item);
    requestAnimationFrame(() => item.classList.add('show'));
    window.setTimeout(() => {
      item.classList.remove('show');
      window.setTimeout(() => item.remove(), 220);
    }, 4200);
  }

  function handleError(error, prefix) {
    if (error.status === 401) {
      showLogin();
      return;
    }
    toast(prefix ? `${prefix}: ${error.message}` : error.message, 'error');
  }

  function setBanner(message) {
    const banner = $('#offline-banner');
    banner.textContent = message;
    banner.hidden = false;
  }

  function clearBanner() {
    $('#offline-banner').hidden = true;
  }

  // ---------------------------------------------------------------- views

  function showLogin(message) {
    stopTimers();
    $('#app-view').hidden = true;
    $('#login-view').hidden = false;

    const errorNode = $('#login-error');
    if (message) {
      errorNode.textContent = message;
      errorNode.hidden = false;
    } else {
      errorNode.hidden = true;
    }

    window.setTimeout(() => $('#login-password')?.focus(), 0);
  }

  function showApp() {
    $('#login-view').hidden = true;
    $('#app-view').hidden = false;
    startTimers();
  }

  function startTimers() {
    stopTimers();
    state.countdownTimer = window.setInterval(updateCountdowns, 30_000);
    state.summaryTimer = window.setInterval(() => {
      if (!document.hidden) loadSummary({ silent: true });
    }, AUTO_REFRESH_MS);
  }

  function stopTimers() {
    if (state.summaryTimer) window.clearInterval(state.summaryTimer);
    if (state.countdownTimer) window.clearInterval(state.countdownTimer);
    state.summaryTimer = null;
    state.countdownTimer = null;
  }

  function updateCountdowns() {
    for (const node of $$('[data-reset-at]')) {
      node.textContent = resetText(node.dataset.resetAt);
    }
    for (const node of $$('[data-relative-at]')) {
      node.textContent = relativeTime(node.dataset.relativeAt);
    }
    if (state.summary?.generated_at) {
      $('#last-updated').textContent = `Updated ${relativeTime(state.summary.generated_at)}`;
    }
  }

  // -------------------------------------------------------------- summary

  async function loadSummary({ silent = false } = {}) {
    if (state.loading) return;
    state.loading = true;

    const container = $('#accounts');
    if (!silent) container.classList.add('loading');

    try {
      const summary = await api('/api/v1/summary');
      applySummary(summary);
      clearBanner();
      container.classList.remove('stale');
    } catch (error) {
      if (error.status === 401) {
        showLogin();
        return;
      }
      if (state.summary) {
        container.classList.add('stale');
        setBanner(`Could not refresh: ${error.message}. Showing the last known data.`);
      } else {
        setBanner(`Could not load data: ${error.message}`);
      }
    } finally {
      state.loading = false;
      container.classList.remove('loading');
    }
  }

  function applySummary(summary) {
    state.summary = summary;
    renderTotals(summary);
    renderAccounts(summary);
    updateCountdowns();
  }

  function accountStatusCounts(accounts) {
    const counts = { total: accounts.length, ok: 0, low: 0, error: 0, missing: 0, paused: 0 };
    for (const account of accounts) {
      if (!account.enabled) counts.paused += 1;
      else if (!account.latest) counts.missing += 1;
      else if (account.latest.status !== 'ok') counts.error += 1;
      else if (account.is_warning) counts.low += 1;
      else counts.ok += 1;
    }
    return counts;
  }

  function statusBreakdown(counts) {
    const wrap = el('span', 'status-breakdown');
    const parts = [
      [counts.low, 'low', 'status-warn'],
      [counts.error, 'error', 'status-danger'],
      [counts.missing, 'no data', 'status-muted'],
      [counts.paused, 'paused', 'status-muted'],
    ].filter(([count]) => count > 0);

    if (!parts.length) {
      wrap.append(el('span', 'status-ok', 'all OK'));
      return wrap;
    }

    for (const [count, label, tone] of parts) {
      if (wrap.childElementCount) wrap.append(el('span', 'status-sep', '·'));
      wrap.append(el('span', tone, `${count} ${label}`));
    }
    return wrap;
  }

  function renderTotals(summary) {
    const container = $('#totals');
    container.replaceChildren();

    const totals = summary.totals_by_currency || {};
    const entries = Object.entries(totals).filter(([, value]) => Number.isFinite(value));

    for (const [unit, value] of entries) {
      const chip = el('div', 'total-chip');
      chip.append(
        el('span', 'total-label', entries.length > 1 ? unit : 'TOTAL'),
        el('span', 'total-value', formatUnitValue(value, unit)),
      );
      container.append(chip);
    }

    if (!entries.length) {
      const chip = el('div', 'total-chip');
      chip.append(
        el('span', 'total-label', 'TOTAL'),
        el('span', 'total-value muted', 'No balances yet'),
      );
      container.append(chip);
    }

    const counts = accountStatusCounts(summary.accounts || []);
    const countChip = el('div', 'total-chip');
    countChip.append(
      el('span', 'total-label', 'ACCOUNTS'),
      el('span', 'total-value', String(counts.total)),
    );
    if (counts.total > 0) countChip.append(statusBreakdown(counts));
    container.append(countChip);
  }

  function renderAccounts(summary) {
    const container = $('#accounts');
    container.replaceChildren();

    const accounts = [...(summary.accounts || [])].sort(
      (left, right) =>
        (left.sort_order ?? 0) - (right.sort_order ?? 0) ||
        left.label.localeCompare(right.label),
    );

    if (!accounts.length) {
      container.append(emptyState());
      return;
    }

    const groups = new Map();
    for (const account of accounts) {
      if (!groups.has(account.provider)) groups.set(account.provider, []);
      groups.get(account.provider).push(account);
    }

    const knownOrder = Object.keys(PROVIDERS);
    const providers = [...groups.keys()].sort((left, right) => {
      const leftIndex = knownOrder.indexOf(left);
      const rightIndex = knownOrder.indexOf(right);
      if (leftIndex === -1 && rightIndex === -1) return left.localeCompare(right);
      if (leftIndex === -1) return 1;
      if (rightIndex === -1) return -1;
      return leftIndex - rightIndex;
    });

    for (const provider of providers) {
      const meta = providerMeta(provider);
      const list = groups.get(provider);

      const section = el('section', 'provider-group');
      const head = el('div', 'provider-head');
      const dot = el('span', 'provider-dot');
      dot.style.background = meta.accent;
      head.append(dot, el('h2', null, meta.label), el('span', 'count muted', String(list.length)));

      const aggregate = list.length > 1 ? groupAggregate(list) : null;
      if (aggregate) head.append(aggregate);

      const grid = el('div', 'card-grid');
      for (const account of list) grid.append(renderCard(account, meta));

      section.append(head, grid);
      container.append(section);
    }
  }

  // Aggregates a provider group: money units are summed, percentages show
  // the most constrained account (a sum of percentages would be meaningless).
  function groupAggregate(accounts) {
    const aggregates = new Map();
    for (const account of accounts) {
      if (!account.enabled || !account.latest || account.latest.status !== 'ok') continue;
      const remaining = account.latest.remaining;
      if (!Number.isFinite(remaining)) continue;

      const unit = account.latest.unit || 'USD';
      const current = aggregates.get(unit);
      if (!current) {
        aggregates.set(unit, { value: remaining, mode: unit === 'PERCENT' ? 'min' : 'sum' });
      } else if (current.mode === 'min') {
        current.value = Math.min(current.value, remaining);
      } else {
        const sum = current.value + remaining;
        if (Number.isFinite(sum)) current.value = sum;
      }
    }

    if (!aggregates.size) return null;

    const wrap = el('div', 'aggregate');
    wrap.title =
      'Remaining for this group: money is summed, percentages show the lowest account.';
    for (const [unit, entry] of aggregates) {
      const text =
        entry.mode === 'min'
          ? `min ${formatUnitValue(entry.value, unit)}`
          : formatUnitValue(entry.value, unit);
      wrap.append(el('span', 'aggregate-item', text));
    }
    return wrap;
  }

  function emptyState() {
    const wrap = el('div', 'empty-state');
    wrap.append(
      el('h2', null, 'No subscriptions yet'),
      el(
        'p',
        'muted',
        'Add your first Ollama, DeepSeek or QwenCloud subscription to start tracking balances and quota.',
      ),
    );
    wrap.append(makeButton('Add subscription', 'btn primary', () => openAccountDialog(), null));
    return wrap;
  }

  function statusBadge(account) {
    if (!account.enabled) return el('span', 'badge muted', 'Paused');
    if (!account.latest) return el('span', 'badge muted', 'No data');
    if (account.latest.status !== 'ok') return el('span', 'badge danger', 'Error');
    if (account.is_warning) return el('span', 'badge warn', 'Low');
    return el('span', 'badge ok', 'OK');
  }

  function planBadge(account) {
    const latest = account.latest;
    if (!latest || latest.status !== 'ok') return null;
    if (latest.unit === 'PERCENT') return el('span', 'badge info', 'Time limit');
    if (latest.unit === 'USD' || latest.unit === 'CNY') {
      return hasValue(latest.limit_total)
        ? el('span', 'badge info', 'Credit plan')
        : el('span', 'badge info', 'Prepaid');
    }
    return null;
  }

  function warningNote(account, latest) {
    const threshold = account.warn_threshold;
    const unit = latest?.unit || 'USD';
    let lowest = null;

    if (hasValue(latest?.remaining)) {
      lowest = { label: null, remaining: latest.remaining };
    }

    for (const quotaWindow of latest?.windows || []) {
      if (quotaWindow.unit !== unit || !hasValue(quotaWindow.remaining)) continue;
      if (!lowest || quotaWindow.remaining < lowest.remaining) {
        lowest = {
          label: quotaWindow.label || 'Quota',
          remaining: quotaWindow.remaining,
        };
      }
    }

    const subject = lowest?.label ? `${lowest.label} is` : 'Balance is';
    return `${subject} below the warning threshold (${formatUnitValue(threshold, unit)}).`;
  }

  function renderCard(account, meta) {
    const card = el('article', 'card');
    card.style.setProperty('--provider', meta.accent);
    card.dataset.accountId = account.id;
    if (account.is_warning) card.classList.add('warning');
    if (!account.enabled) card.classList.add('disabled');
    if (account.latest && account.latest.status !== 'ok') card.classList.add('error');

    const head = el('header', 'card-head');
    const titleWrap = el('div', 'card-title');
    const dot = el('span', 'provider-dot');
    dot.style.background = meta.accent;
    const title = el('h3', null, account.label);
    title.title = account.label;
    const badges = el('div', 'badges');
    badges.append(statusBadge(account));
    const plan = planBadge(account);
    if (plan) badges.append(plan);
    const isUnofficial =
      Boolean(meta.unofficial) ||
      (account.provider === 'mimo' && account.config && account.config.product === 'token_plan');
    if (isUnofficial) {
      const unofficial = el('span', 'badge muted', 'Unofficial');
      unofficial.title =
        'Uses an unofficial / community-documented endpoint; upstream schema changes may affect readings.';
      badges.append(unofficial);
    }
    titleWrap.append(dot, title, badges);
    head.append(titleWrap);
    card.append(head);

    const actions = el('div', 'card-actions');
    const refreshButton = makeButton(
      'Refresh',
      'btn',
      () => refreshAccount(account, refreshButton),
      'Fetch a fresh reading now',
    );
    refreshButton.disabled = !account.enabled;
    actions.append(
      makeButton('History', 'btn ghost', () => openHistoryDialog(account), 'View balance history'),
      refreshButton,
      makeButton('Edit', 'btn ghost', () => openAccountDialog(account), 'Edit subscription'),
      makeButton(
        account.enabled ? 'Pause' : 'Resume',
        'btn ghost',
        () => toggleAccount(account),
        account.enabled ? 'Pause polling' : 'Resume polling',
      ),
      makeButton('Delete', 'btn ghost danger-text', () => deleteAccount(account), 'Delete subscription'),
    );

    const latest = account.latest;
    if (!latest) {
      card.append(el('p', 'empty', 'No snapshot yet — refresh to fetch the first reading.'));
    } else if (latest.status !== 'ok') {
      const box = el('div', 'error-box');
      box.append(
        el('strong', null, 'Provider error'),
        el('p', null, latest.error_message || 'The provider call failed.'),
      );
      card.append(box);
    } else {
      card.append(renderMetric(latest));
    }

    if (account.is_warning && hasValue(account.warn_threshold)) {
      card.append(el('p', 'warn-note', warningNote(account, latest)));
    }

    const metaRow = el('div', 'meta-row');
    if (latest?.fetched_at) {
      const fetched = el('span', 'meta-item');
      fetched.dataset.relativeAt = latest.fetched_at;
      fetched.textContent = relativeTime(latest.fetched_at);
      metaRow.append(fetched);
    }
    if (latest?.reset_at) {
      const reset = el('span', 'meta-item');
      reset.dataset.resetAt = latest.reset_at;
      reset.textContent = resetText(latest.reset_at);
      metaRow.append(reset);
    }
    if (hasValue(latest?.secondary_balance)) {
      metaRow.append(
        el(
          'span',
          'meta-item',
          formatSecondary(latest.secondary_balance, latest.secondary_label, latest.unit),
        ),
      );
    }
    if (hasValue(latest?.usage_24h_usd)) {
      metaRow.append(el('span', 'meta-chip', `24h ${formatUnitValue(latest.usage_24h_usd, 'USD')}`));
    }
    if (hasValue(latest?.usage_24h_tokens)) {
      metaRow.append(el('span', 'meta-chip', `${formatCompact(latest.usage_24h_tokens)} tokens`));
    }
    for (const chip of renderRateLimit(latest)) metaRow.append(chip);
    if (metaRow.childElementCount) card.append(metaRow);
    card.append(actions);

    const open = () => openHistoryDialog(account);
    card.addEventListener('click', (event) => {
      if (event.target.closest('button')) return;
      open();
    });

    return card;
  }

  function renderRateLimit(latest) {
    const chips = [];

    const rpmRemaining = hasValue(latest?.rate_limit_remaining_requests)
      ? latest.rate_limit_remaining_requests
      : latest?.rate_limit_remaining;
    const rpmLimit = hasValue(latest?.rate_limit_limit_requests)
      ? latest.rate_limit_limit_requests
      : latest?.rate_limit_limit;
    if (hasValue(rpmRemaining) && hasValue(rpmLimit) && rpmLimit > 0) {
      const chip = el('span', 'meta-chip', `RPM: ${rpmRemaining}/${rpmLimit}`);
      if (rpmRemaining / rpmLimit < 0.2) chip.classList.add('warning');
      chips.push(chip);
    }

    const tpmRemaining = latest?.rate_limit_remaining_tokens;
    const tpmLimit = latest?.rate_limit_limit_tokens;
    if (hasValue(tpmRemaining) && hasValue(tpmLimit) && tpmLimit > 0) {
      const chip = el(
        'span',
        'meta-chip',
        `TPM: ${formatCompact(tpmRemaining)}/${formatCompact(tpmLimit)}`,
      );
      if (tpmRemaining / tpmLimit < 0.2) chip.classList.add('warning');
      chips.push(chip);
    }

    return chips;
  }

  function renderMetric(latest) {
    const wrap = el('div', 'metric');
    const unit = latest.unit || 'USD';

    const primary = el('div', 'primary');
    primary.append(el('span', 'primary-value', formatUnitValue(latest.remaining, unit)));
    const caption = primaryCaption(latest, unit);
    if (caption) primary.append(el('span', 'primary-caption', caption));
    wrap.append(primary);

    const limit = latest.limit_total;
    const used = hasValue(latest.used)
      ? latest.used
      : hasValue(limit) && hasValue(latest.remaining)
        ? limit - latest.remaining
        : null;

    if (hasValue(limit) && limit > 0 && hasValue(latest.remaining)) {
      const ratio = clamp(latest.remaining / limit, 0, 1);

      const bar = el('div', 'bar');
      bar.setAttribute('role', 'progressbar');
      bar.setAttribute('aria-valuemin', '0');
      bar.setAttribute('aria-valuemax', '100');
      bar.setAttribute('aria-valuenow', String(Math.round(ratio * 1000) / 10));
      bar.setAttribute('aria-label', unit === 'PERCENT' ? 'Quota remaining' : 'Allowance remaining');

      const fill = el('span');
      fill.style.width = `${ratio * 100}%`;
      bar.append(fill);
      wrap.append(bar);

      const captionRow = el('div', 'bar-caption');
      captionRow.append(
        el(
          'span',
          null,
          unit === 'PERCENT'
            ? `${formatUnitValue(used, unit)} used`
            : `${formatUnitValue(used, unit)} used of ${formatUnitValue(limit, unit)}`,
        ),
        el('span', null, `${formatUnitValue(latest.remaining, unit)} left`),
      );
      wrap.append(captionRow);
    }

    const windows = Array.isArray(latest.windows) ? latest.windows : [];
    if (windows.length) {
      const list = el('div', 'window-list');
      for (const quotaWindow of windows) list.append(renderWindow(quotaWindow));
      wrap.append(list);
    }

    return wrap;
  }

  function renderWindow(quotaWindow) {
    const row = el('div', 'window');

    const limit = quotaWindow.limit_total;
    const used = hasValue(quotaWindow.used)
      ? quotaWindow.used
      : hasValue(limit) && hasValue(quotaWindow.remaining)
        ? limit - quotaWindow.remaining
        : null;

    const isTokens = quotaWindow.unit === 'TOKENS';
    const head = el('div', 'window-head');
    head.append(el('span', 'window-label', quotaWindow.label || 'Quota'));
    head.append(
      el(
        'span',
        'window-meta',
        isTokens
          ? `${formatCompact(quotaWindow.remaining)} left`
          : `${formatUnitValue(quotaWindow.remaining, quotaWindow.unit)} left`,
      ),
    );
    if (isTokens && hasValue(limit) && hasValue(used)) {
      head.append(
        el('span', 'window-meta', `${formatCompact(used)} / ${formatCompact(limit)} used`),
      );
    }
    if (quotaWindow.reset_at) {
      const reset = el('span', 'window-meta');
      reset.dataset.resetAt = quotaWindow.reset_at;
      reset.textContent = resetText(quotaWindow.reset_at);
      head.append(reset);
    }
    row.append(head);

    // Token windows mirror the primary percentage (same plan), so a second
    // identical progress bar would be redundant.
    if (!isTokens && hasValue(limit) && limit > 0 && hasValue(quotaWindow.remaining)) {
      const ratio = clamp(quotaWindow.remaining / limit, 0, 1);
      const bar = el('div', 'bar bar-sm');
      bar.setAttribute('role', 'progressbar');
      bar.setAttribute('aria-valuemin', '0');
      bar.setAttribute('aria-valuemax', '100');
      bar.setAttribute('aria-valuenow', String(Math.round(ratio * 1000) / 10));
      bar.setAttribute('aria-label', `${quotaWindow.label || 'Quota'} remaining`);
      const fill = el('span');
      fill.style.width = `${ratio * 100}%`;
      bar.append(fill);
      row.append(bar);
    }

    return row;
  }

  function primaryCaption(latest, unit) {
    if (!hasValue(latest.remaining)) return 'no balance reported';
    if (unit === 'PERCENT') return 'remaining quota';
    if (unit === 'CREDITS') return 'credits remaining';
    if (hasValue(latest.limit_total)) {
      return `of ${formatUnitValue(latest.limit_total, unit)} allowance`;
    }
    return 'prepaid balance';
  }

  // --------------------------------------------------------------- actions

  async function refreshAll() {
    const button = $('#refresh-all');
    setBusy(button, true, 'Refreshing…');
    try {
      const summary = await api('/api/v1/refresh', { method: 'POST', timeoutMs: 90_000 });
      applySummary(summary);
      clearBanner();
      toast('All subscriptions refreshed.', 'ok');
    } catch (error) {
      if (error.status === 429) {
        const retry = error.payload?.error?.retry_after_secs;
        toast(`Rate limited — try again in ${retry ?? 'a few'}s.`, 'warn');
      } else {
        handleError(error, 'Refresh failed');
      }
    } finally {
      setBusy(button, false);
    }
  }

  async function refreshAccount(account, button) {
    setBusy(button, true, 'Refreshing…');
    try {
      const summary = await api(
        `/api/v1/accounts/${encodeURIComponent(account.id)}/refresh`,
        { method: 'POST', timeoutMs: 40_000 },
      );
      applySummary(summary);
      clearBanner();
      toast(`Refreshed “${account.label}”.`, 'ok');
    } catch (error) {
      if (error.status === 429) {
        const retry = error.payload?.error?.retry_after_secs;
        toast(`Rate limited — try again in ${retry ?? 'a few'}s.`, 'warn');
      } else {
        handleError(error, 'Refresh failed');
      }
    } finally {
      if (button.isConnected) setBusy(button, false);
    }
  }

  async function toggleAccount(account) {
    try {
      await api(`/api/v1/accounts/${encodeURIComponent(account.id)}`, {
        method: 'PATCH',
        body: { enabled: !account.enabled },
      });
      toast(account.enabled ? `Paused “${account.label}”.` : `Resumed “${account.label}”.`, 'ok');
      await loadSummary();
    } catch (error) {
      handleError(error, 'Could not update the subscription');
    }
  }

  async function deleteAccount(account) {
    const confirmed = await askConfirm(
      'Delete subscription',
      `Delete “${account.label}”? Its snapshots will be removed permanently.`,
      'Delete',
    );
    if (!confirmed) return;

    try {
      await api(`/api/v1/accounts/${encodeURIComponent(account.id)}`, { method: 'DELETE' });
      toast(`Deleted “${account.label}”.`, 'ok');
      await loadSummary();
    } catch (error) {
      handleError(error, 'Could not delete the subscription');
    }
  }

  async function logout() {
    try {
      await api('/api/v1/logout', { method: 'POST' });
    } catch {
      // The cookie may already be invalid; sign out locally regardless.
    }
    state.summary = null;
    state.analyticsSeq += 1;
    state.costSeq += 1;
    state.planSeq += 1;
    destroyAnalyticsChart();
    $('#accounts').replaceChildren();
    $('#totals').replaceChildren();
    $('#provider-list').replaceChildren();
    $('#cost-recommendations').replaceChildren();
    $('#cost-table').replaceChildren();
    $('#plan-cards').replaceChildren();
    showView('subscriptions');
    showLogin();
    toast('Signed out.', 'ok');
  }

  // ------------------------------------------------------- account dialog

  function defaultConfig(provider) {
    if (provider === 'qwen_token_plan') {
      return {
        command: 'bl',
        args: ['usage', 'token-plan', '--output', 'json'],
        timeout_secs: 15,
      };
    }
    if (provider === 'antigravity') {
      return {
        command: 'agy',
        args: ['usage', '--json'],
        timeout_secs: 15,
      };
    }
    if (provider === 'kimi') {
      return { region: 'intl' };
    }
    if (provider === 'zai') {
      return { region: 'intl' };
    }
    if (provider === 'siliconflow') {
      return { region: 'intl' };
    }
    return {};
  }

  function updateProviderHint(provider) {
    const hints = {
      ollama: 'API key from ollama.com. Add each Ollama subscription as its own account.',
      deepseek: 'API key from platform.deepseek.com; balance comes from /user/balance.',
      qwen_token_plan:
        'Uses the official bl CLI on the server. Set a per-account “home” path in the config to isolate OAuth sessions.',
      kimi:
        'API key from platform.kimi.ai (region "intl", USD) or platform.kimi.com (region "cn", CNY). Keys do not work across regions.',
      mimo:
        'API key from the Xiaomi MiMo platform. Defaults to PAYG balance (/v1/platform/balance); set {"product": "token_plan"} (optional "host": "sgp" | "platform", "auth_mode": "bearer" | "cookie") for the monthly Token Plan.',
      minimax:
        'Works for both products: an sk-api-* key reads the pay-as-you-go balance, any other key is treated as a Token Plan key. Override with product: "payg" or "token_plan".',
      zai:
        'GLM Coding Plan key from z.ai (region "intl") or open.bigmodel.cn (region "cn"). PAYG and Coding Plan keys are not interchangeable; a team account also needs its organization and project headers.',
      kimi_coding:
        'Kimi for Coding subscription (sk-kimi-… key). Uses /coding/v1/usages; PAYG Kimi is a separate account/provider.',
      opencode_go:
        'API key from the OpenCode CLI login (OpenCode Go subscription). Zen credits are a separate surface with no API key and are not tracked here.',
      mistral:
        'Mistral API key from console.mistral.ai/api-keys. Requires see_org_inference_usage permission.',
      openai_codex:
        'ChatGPT / Codex subscription (chatgpt.com/backend-api/wham/usage). Enter "local" to read ~/.codex/auth.json (optional config.home), or paste an access_token / auth.json payload.',
      openrouter:
        'OpenRouter API key (sk-or-v1-…). Uses /api/v1/credits for account balance (personal/management key) and falls back to /api/v1/key for restricted sub-keys.',
      openai:
        'OpenAI Organization Admin API key (sk-admin-…). Reports month-to-date USD spend from /v1/organization/costs; set optional {"monthly_budget": 50} (and optional project_id / api_key_id) in config.',
      antigravity:
        'Uses the official agy CLI (agy usage --json) on the server. Enter "cli" as secret; set optional {"home": "/path"} in config to isolate sessions.',
      siliconflow:
        'SiliconFlow API key. Set region "intl" (api.siliconflow.com, USD) or "cn" (api.siliconflow.cn, CNY).',
      xai:
        'xAI Management API key (xai-mgmt-…) from xAI Console → Settings → Management Keys. Requires {"team_id": "..."} in config.',
      anthropic:
        'Anthropic Organization Admin API key (sk-ant-admin-…). Reports month-to-date USD spend from /v1/organizations/cost_report; set optional {"monthly_budget": 50} (and optional workspace_id) in config.',
    };
    $('#account-provider-hint').textContent = hints[provider] || '';
  }

  async function loadPlansForProvider(provider, selectedPlanId = null) {
    const planField = $('#account-plan-field');
    const planSelect = $('#account-plan');
    const planNote = $('#account-plan-note');
    const seq = ++state.accountPlansSeq;

    if (!provider) {
      planField.hidden = true;
      planSelect.innerHTML = '';
      planNote.textContent = '';
      return;
    }

    try {
      const data = await api(`/api/v1/plans?provider=${encodeURIComponent(provider)}`);
      if (seq !== state.accountPlansSeq) return;

      const plans = Array.isArray(data?.plans) ? data.plans : [];
      planSelect.innerHTML = '';
      if (!plans.length) {
        planField.hidden = true;
        planNote.textContent = '';
        return;
      }

      for (const plan of plans) {
        const option = document.createElement('option');
        option.value = plan.id;
        option.textContent = plan.name;
        if (plan.cost_usd > 0) {
          option.textContent += ` ($${plan.cost_usd}/mo)`;
        }
        option.dataset.conversionRate = String(plan.conversion_rate ?? 1.0);
        option.dataset.note = plan.note || '';
        planSelect.appendChild(option);
      }

      planField.hidden = false;
      if (selectedPlanId && plans.some((plan) => plan.id === selectedPlanId)) {
        planSelect.value = selectedPlanId;
      } else {
        const paygOption = planSelect.querySelector('option[value="payg"]');
        if (paygOption) {
          planSelect.value = 'payg';
        } else if (planSelect.options.length) {
          planSelect.selectedIndex = 0;
        }
      }
      updatePlanNote();
    } catch (error) {
      if (seq !== state.accountPlansSeq) return;
      planField.hidden = true;
      planSelect.innerHTML = '';
      planNote.textContent = '';
      console.error('Failed to load plans:', error);
    }
  }

  function updatePlanNote() {
    const planSelect = $('#account-plan');
    const planNote = $('#account-plan-note');
    const selectedOption = planSelect.options[planSelect.selectedIndex];
    if (selectedOption && selectedOption.dataset.note) {
      planNote.textContent = selectedOption.dataset.note;
    } else {
      planNote.textContent = '';
    }
  }

  function showAccountError(message) {
    const node = $('#account-form-error');
    node.textContent = message;
    node.hidden = false;
  }

  function hideAccountError() {
    $('#account-form-error').hidden = true;
  }

  function openAccountDialog(account = null) {
    state.editingId = account ? account.id : null;

    const dialog = $('#account-dialog');
    const form = $('#account-form');
    form.reset();

    const provider = account?.provider || 'ollama';
    const providerSelect = $('#account-provider');

    $('#account-dialog-title').textContent = account ? 'Edit subscription' : 'Add subscription';
    providerSelect.disabled = Boolean(account);
    providerSelect.value = provider;

    $('#account-label').value = account?.label || '';
    $('#account-secret').value = '';
    $('#account-secret').required = !account;
    $('#account-secret').placeholder = account
      ? 'Leave blank to keep the current key'
      : 'Paste provider API key / token';
    $('#account-secret-hint').textContent = account
      ? 'Only fill this in to rotate the key.'
      : 'Encrypted with AES-256-GCM on the server.';

    const config =
      account && account.config && typeof account.config === 'object'
        ? account.config
        : defaultConfig(provider);
    $('#account-config').value = JSON.stringify(config, null, 2);
    $('#account-threshold').value = hasValue(account?.warn_threshold)
      ? String(account.warn_threshold)
      : '';
    $('#account-sort').value = String(account?.sort_order ?? 0);
    $('#account-enabled').checked = account ? Boolean(account.enabled) : true;
    $('#account-enabled-row').hidden = !account;

    $('#account-plan-field').hidden = true;
    $('#account-plan').innerHTML = '';
    $('#account-plan-note').textContent = '';

    updateProviderHint(provider);
    loadPlansForProvider(provider, account?.plan_id || null);
    hideAccountError();

    if (!dialog.open) dialog.showModal();
    window.setTimeout(() => $('#account-label').focus(), 0);
  }

  async function submitAccountForm(event) {
    event.preventDefault();

    const label = $('#account-label').value.trim();
    if (!label) return showAccountError('Label is required.');

    const provider = $('#account-provider').value;
    const secret = $('#account-secret').value.trim();
    if (!state.editingId && !secret) {
      return showAccountError('An API key / token is required.');
    }

    let config;
    try {
      config = JSON.parse($('#account-config').value || '{}');
    } catch (error) {
      return showAccountError(`Config is not valid JSON: ${error.message}`);
    }
    if (config === null || typeof config !== 'object' || Array.isArray(config)) {
      return showAccountError('Config must be a JSON object.');
    }

    const thresholdRaw = $('#account-threshold').value.trim();
    let threshold = null;
    if (thresholdRaw) {
      threshold = Number(thresholdRaw);
      if (!Number.isFinite(threshold) || threshold < 0) {
        return showAccountError('Warn threshold must be a non-negative number.');
      }
    }

    const sortOrder = Number($('#account-sort').value || 0);
    if (!Number.isInteger(sortOrder)) {
      return showAccountError('Sort order must be an integer.');
    }

    const planId = $('#account-plan-field').hidden
      ? null
      : $('#account-plan').value || null;

    const payload = {
      label,
      config_json: config,
      warn_threshold: threshold,
      sort_order: sortOrder,
      plan_id: planId,
    };

    if (state.editingId) {
      payload.enabled = $('#account-enabled').checked;
      if (secret) payload.secret = secret;
    } else {
      payload.provider = provider;
      payload.secret = secret;
    }

    const saveButton = $('#account-save');
    const editing = Boolean(state.editingId);
    setBusy(saveButton, true, 'Saving…');

    try {
      if (editing) {
        await api(`/api/v1/accounts/${encodeURIComponent(state.editingId)}`, {
          method: 'PATCH',
          body: payload,
        });
      } else {
        await api('/api/v1/accounts', { method: 'POST', body: payload });
      }

      $('#account-dialog').close();
      toast(editing ? 'Subscription updated.' : 'Subscription added.', 'ok');
      await loadSummary();
    } catch (error) {
      if (error.status === 401) {
        showLogin();
        return;
      }
      showAccountError(error.message);
    } finally {
      setBusy(saveButton, false);
    }
  }

  // ------------------------------------------------------- history dialog

  function setActiveRange(range) {
    for (const button of $$('#history-dialog .range-btn')) {
      const active = button.dataset.range === range;
      button.classList.toggle('active', active);
      button.setAttribute('aria-pressed', String(active));
    }
  }

  function openHistoryDialog(account) {
    state.historyAccount = account;
    state.historyId = account.id;
    state.historyRange = '7d';

    const meta = providerMeta(account.provider);
    $('#history-title').textContent = account.label;
    $('#history-subtitle').textContent = account.latest?.unit
      ? `${meta.label} · ${account.latest.unit}`
      : meta.label;

    setActiveRange(state.historyRange);

    const dialog = $('#history-dialog');
    if (!dialog.open) dialog.showModal();
    loadHistory();
  }

  async function loadHistory() {
    const account = state.historyAccount;
    if (!account) return;

    const seq = ++state.historySeq;
    const range = state.historyRange;

    $('#history-meta').textContent = 'Loading…';
    $('#history-empty').hidden = true;

    try {
      const data = await api(
        `/api/v1/accounts/${encodeURIComponent(account.id)}/history?range=${encodeURIComponent(range)}`,
      );
      if (seq !== state.historySeq) return;
      renderHistory(data, account);
    } catch (error) {
      if (seq !== state.historySeq) return;
      if (error.status === 401) {
        showLogin();
        return;
      }
      $('#history-meta').textContent = '';
      const empty = $('#history-empty');
      empty.textContent = error.message;
      empty.hidden = false;
    }
  }

  function renderHistory(data, account) {
    const points = Array.isArray(data.points) ? data.points : [];
    const okPoints = points.filter((point) => point.status === 'ok' && hasValue(point.remaining));
    const unit = okPoints.length
      ? okPoints[okPoints.length - 1].unit
      : account.latest?.unit || 'USD';
    const rangeLabel = RANGE_LABELS[data.range] || data.range || state.historyRange;

    $('#history-meta').textContent = okPoints.length
      ? `${okPoints.length} reading${okPoints.length === 1 ? '' : 's'} · ${rangeLabel}`
      : `No readings · ${rangeLabel}`;

    const canvas = $('#history-chart');
    const empty = $('#history-empty');

    if (state.chart) {
      state.chart.destroy();
      state.chart = null;
    }

    if (!okPoints.length) {
      empty.textContent = 'No successful snapshots in this range yet.';
      empty.hidden = false;
      canvas.hidden = true;
      return;
    }

    if (typeof Chart === 'undefined') {
      empty.textContent = 'Chart library failed to load.';
      empty.hidden = false;
      canvas.hidden = true;
      return;
    }

    empty.hidden = true;
    canvas.hidden = false;

    const css = getComputedStyle(document.documentElement);
    const muted = css.getPropertyValue('--text-muted').trim() || '#94a3b8';
    const grid = css.getPropertyValue('--chart-grid').trim() || 'rgba(148,163,184,.14)';
    const accent = providerMeta(account.provider).accent;

    const context = canvas.getContext('2d');
    const gradient = context.createLinearGradient(0, 0, 0, canvas.clientHeight || 300);
    gradient.addColorStop(0, hexToRgba(accent, 0.32));
    gradient.addColorStop(1, hexToRgba(accent, 0.02));

    state.chart = new Chart(context, {
      type: 'line',
      data: {
        labels: points.map((point) => formatShortTime(point.fetched_at)),
        datasets: [
          {
            label: 'Remaining',
            data: points.map((point) =>
              point.status === 'ok' && hasValue(point.remaining) ? point.remaining : null,
            ),
            borderColor: accent,
            backgroundColor: gradient,
            fill: true,
            borderWidth: 2,
            pointRadius: 0,
            pointHoverRadius: 4,
            pointHoverBackgroundColor: accent,
            tension: 0.28,
            spanGaps: false,
          },
        ],
      },
      options: {
        responsive: true,
        maintainAspectRatio: false,
        animation: { duration: 320 },
        interaction: { mode: 'index', intersect: false },
        plugins: {
          legend: { display: false },
          tooltip: {
            backgroundColor: 'rgba(8, 13, 26, 0.94)',
            borderColor: grid,
            borderWidth: 1,
            padding: 10,
            displayColors: false,
            callbacks: {
              label: (item) => `${formatUnitValue(item.parsed.y, unit)} remaining`,
            },
          },
        },
        scales: {
          x: {
            ticks: { color: muted, maxTicksLimit: 6, maxRotation: 0 },
            grid: { display: false },
          },
          y: {
            ...(unit === 'PERCENT'
              ? { min: 0, max: 100, beginAtZero: true }
              : { grace: '6%' }),
            ticks: {
              color: muted,
              maxTicksLimit: 5,
              callback: (value) => formatAxisValue(value, unit),
            },
            grid: { color: grid },
          },
        },
      },
    });
  }

  // ------------------------------------------------------------- analytics

  function showView(view) {
    state.view = view;
    const isAnalytics = view === 'analytics';

    $('#subscriptions-section').hidden = isAnalytics;
    $('#analytics-section').hidden = !isAnalytics;

    for (const [id, active] of [
      ['#nav-subscriptions', !isAnalytics],
      ['#nav-analytics', isAnalytics],
    ]) {
      const button = $(id);
      button.classList.toggle('active', active);
      button.setAttribute('aria-pressed', String(active));
    }

    if (isAnalytics) {
      loadAnalytics();
      loadCostIntelligence();
      loadPlanRecommendation();
      loadPricingHistory();
    }
  }

  function setActiveAnalyticsRange(range) {
    for (const button of $$('#analytics-section .range-btn')) {
      const active = button.dataset.range === range;
      button.classList.toggle('active', active);
      button.setAttribute('aria-pressed', String(active));
    }
  }

  async function loadAnalytics() {
    const seq = ++state.analyticsSeq;
    const range = state.analyticsRange;

    try {
      const data = await api(`/api/v1/analytics?range=${encodeURIComponent(range)}`);
      if (seq !== state.analyticsSeq) return;
      renderAnalytics(data);
    } catch (error) {
      if (seq !== state.analyticsSeq) return;
      if (error.status === 401) {
        showLogin();
        return;
      }
      destroyAnalyticsChart();
      $('#daily-spend-chart').hidden = true;
      $('#total-spend-value').textContent = '—';
      $('#total-tokens-value').textContent = '—';
      $('#total-tokens-breakdown').textContent = '—';
      $('#provider-list').replaceChildren();
      const empty = $('#analytics-empty');
      empty.textContent = `Could not load analytics: ${error.message}`;
      empty.hidden = false;
    }
  }

  function destroyAnalyticsChart() {
    if (state.analyticsChart) {
      state.analyticsChart.destroy();
      state.analyticsChart = null;
    }
  }

  function renderAnalytics(data) {
    const totalSpend = Number(data.total_spend_usd);
    const totalTokens = Number(data.total_tokens);

    $('#total-spend-value').textContent = formatUnitValue(
      Number.isFinite(totalSpend) ? totalSpend : 0,
      'USD',
    );
    const tokensEstimated = Boolean(data.is_estimated);
    const totalTokensText = formatCompact(
      Number.isFinite(totalTokens) ? totalTokens : 0,
    );
    const totalTokensEl = $('#total-tokens-value');
    totalTokensEl.textContent = tokensEstimated ? `≈ ${totalTokensText}` : totalTokensText;
    totalTokensEl.title = tokensEstimated ? 'Estimated from USD spend' : '';

    const inputTokens = Number(data.total_input_tokens);
    const outputTokens = Number(data.total_output_tokens);
    const inputTokensText = formatCompact(Number.isFinite(inputTokens) ? inputTokens : 0);
    const outputTokensText = formatCompact(Number.isFinite(outputTokens) ? outputTokens : 0);
    const breakdownEl = $('#total-tokens-breakdown');
    breakdownEl.textContent = `${tokensEstimated ? '≈ ' : ''}Input: ${inputTokensText} · Output: ${outputTokensText}`;
    breakdownEl.title = tokensEstimated ? 'Estimated from USD spend' : '';

    renderDailyChart(Array.isArray(data.daily_data) ? data.daily_data : []);
    renderProviderBreakdown(
      Array.isArray(data.provider_breakdown) ? data.provider_breakdown : [],
    );
  }

  function renderDailyChart(dailyData) {
    const canvas = $('#daily-spend-chart');
    const empty = $('#analytics-empty');

    destroyAnalyticsChart();

    if (!dailyData.length) {
      empty.textContent = 'No usage recorded in this range yet.';
      empty.hidden = false;
      canvas.hidden = true;
      return;
    }

    if (typeof Chart === 'undefined') {
      empty.textContent = 'Chart library failed to load.';
      empty.hidden = false;
      canvas.hidden = true;
      return;
    }

    empty.hidden = true;
    canvas.hidden = false;

    const css = getComputedStyle(document.documentElement);
    const muted = css.getPropertyValue('--text-muted').trim() || '#94a3b8';
    const grid = css.getPropertyValue('--chart-grid').trim() || 'rgba(148,163,184,.14)';
    const accent = css.getPropertyValue('--accent').trim() || '#6366f1';

    const context = canvas.getContext('2d');
    const gradient = context.createLinearGradient(0, 0, 0, canvas.clientHeight || 300);
    gradient.addColorStop(0, hexToRgba(accent, 0.32));
    gradient.addColorStop(1, hexToRgba(accent, 0.02));

    state.analyticsChart = new Chart(context, {
      type: 'line',
      data: {
        labels: dailyData.map((point) => point.date),
        datasets: [
          {
            label: 'Daily Spend',
            data: dailyData.map((point) =>
              Number.isFinite(point.spend_usd) ? point.spend_usd : 0,
            ),
            borderColor: accent,
            backgroundColor: gradient,
            fill: true,
            borderWidth: 2,
            pointRadius: 0,
            pointHoverRadius: 4,
            pointHoverBackgroundColor: accent,
            tension: 0.32,
          },
        ],
      },
      options: {
        responsive: true,
        maintainAspectRatio: false,
        animation: { duration: 320 },
        interaction: { mode: 'index', intersect: false },
        plugins: {
          legend: { display: false },
          tooltip: {
            backgroundColor: 'rgba(8, 13, 26, 0.94)',
            borderColor: grid,
            borderWidth: 1,
            padding: 10,
            displayColors: false,
            callbacks: {
              label: (item) => `${formatUnitValue(item.parsed.y, 'USD')} spend`,
            },
          },
        },
        scales: {
          x: {
            ticks: { color: muted, maxTicksLimit: 8, maxRotation: 0 },
            grid: { display: false },
          },
          y: {
            beginAtZero: true,
            ticks: {
              color: muted,
              maxTicksLimit: 5,
              callback: (value) => formatAxisValue(value, 'USD'),
            },
            grid: { color: grid },
          },
        },
      },
    });
  }

  function renderProviderBreakdown(providers) {
    const container = $('#provider-list');
    container.replaceChildren();

    if (!providers.length) {
      container.append(el('p', 'empty', 'No provider usage in this range yet.'));
      return;
    }

    for (const provider of providers) {
      const meta = providerMeta(provider.provider);
      const percentage = Number.isFinite(provider.percentage)
        ? clamp(provider.percentage, 0, 100)
        : 0;

      const item = el('div', 'provider-item');

      const name = el('div', 'provider-name');
      const dot = el('span', 'provider-dot');
      dot.style.background = meta.accent;
      name.append(dot, el('span', null, meta.label));

      const bar = el('div', 'provider-bar');
      const fill = el('span', 'provider-bar-fill');
      fill.style.width = `${percentage}%`;
      fill.style.background = meta.accent;
      bar.append(fill);

      item.append(
        name,
        bar,
        el('div', 'provider-amount', formatUnitValue(provider.spend_usd, 'USD')),
        el('div', 'provider-percentage', `${percentage.toFixed(1)}%`),
      );

      const entry = el('div', 'provider-entry');
      entry.append(item);

      const quotas = Array.isArray(provider.quotas) ? provider.quotas : [];
      if (quotas.length) {
        const quotaList = el('div', 'provider-quotas');
        for (const quota of quotas) {
          const parts = [
            `${quota.quota_label || quota.quota_type}: ${formatUnitValue(quota.usage_usd, 'USD')}`,
          ];
          if (Number(quota.usage_tokens) > 0) {
            const tokensLabel = `${formatCompact(Number(quota.usage_tokens))} tokens`;
            parts.push(quota.is_estimated ? `≈ ${tokensLabel}` : tokensLabel);
          }
          const quotaItem = el('span', 'provider-quota', parts.join(' · '));
          if (quota.is_estimated) quotaItem.title = 'Estimated from USD spend';
          quotaList.append(quotaItem);
        }
        entry.append(quotaList);
      }

      container.append(entry);
    }
  }

  // ------------------------------------------------------ cost intelligence

  async function loadCostIntelligence() {
    const seq = ++state.costSeq;
    try {
      const data = await api('/api/v1/cost-intelligence');
      if (seq !== state.costSeq) return;
      renderCostIntelligence(data);
    } catch (error) {
      if (seq !== state.costSeq) return;
      if (error.status === 401) {
        showLogin();
        return;
      }
      $('#cost-recommendations').replaceChildren();
      $('#cost-recommendations').hidden = true;
      $('#cost-table').replaceChildren();
      const empty = $('#cost-empty');
      empty.textContent = `Could not load cost intelligence: ${error.message}`;
      empty.hidden = false;
    }
  }

  function renderCostIntelligence(data) {
    const providers = Array.isArray(data?.providers) ? data.providers : [];
    const recommendations = $('#cost-recommendations');
    const table = $('#cost-table');
    const empty = $('#cost-empty');

    recommendations.replaceChildren();
    table.replaceChildren();

    if (!providers.length) {
      recommendations.hidden = true;
      empty.textContent = 'No provider cost data available for the last 30 days.';
      empty.hidden = false;
      return;
    }
    empty.hidden = true;

    const recs = providers.filter(
      (provider) =>
        typeof provider.recommendation === 'string' && provider.recommendation.trim(),
    );
    recommendations.hidden = recs.length === 0;
    for (const provider of recs) {
      const meta = providerMeta(provider.name);
      const expensive = provider.status === 'expensive';
      const item = el(
        'div',
        `cost-recommendation ${expensive ? 'bad' : 'good'}`,
      );
      item.append(
        el('strong', null, `${meta.label}: `),
        document.createTextNode(provider.recommendation),
      );
      recommendations.append(item);
    }

    const header = el('div', 'cost-row cost-row-head');
    header.append(
      el('span', 'cost-cell name', 'Provider'),
      el('span', 'cost-cell', 'Your Cost / 1M'),
      el('span', 'cost-cell', 'Market Avg / 1M'),
      el('span', 'cost-cell status', 'Status'),
    );
    table.append(header);

    for (const provider of providers) {
      const meta = providerMeta(provider.name);
      const expensive = provider.status === 'expensive';

      const row = el('div', 'cost-row');
      const name = el('div', 'cost-cell name');
      const dot = el('span', 'provider-dot');
      dot.style.background = meta.accent;
      name.append(dot, el('span', null, meta.label));

      row.append(
        name,
        el('div', 'cost-cell', formatUnitValue(provider.your_cost_per_m, 'USD')),
        el('div', 'cost-cell', formatUnitValue(provider.market_avg_per_m, 'USD')),
        el(
          'div',
          `cost-cell status ${expensive ? 'bad' : 'good'}`,
          expensive ? 'Expensive' : 'Good',
        ),
      );
      table.append(row);
    }
  }

  // ------------------------------------------------------ plan recommendations

  async function loadPlanRecommendation() {
    const seq = ++state.planSeq;
    try {
      const data = await api('/api/v1/plan-recommendation');
      if (seq !== state.planSeq) return;
      renderPlanRecommendation(data);
    } catch (error) {
      if (seq !== state.planSeq) return;
      if (error.status === 401) {
        showLogin();
        return;
      }
      $('#plan-cards').replaceChildren();
      const empty = $('#plan-empty');
      empty.textContent = `Could not load plan recommendations: ${error.message}`;
      empty.hidden = false;
    }
  }

  function renderPlanRecommendation(data) {
    const recommendations = Array.isArray(data?.recommendations) ? data.recommendations : [];
    const container = $('#plan-cards');
    const empty = $('#plan-empty');

    container.replaceChildren();

    if (!recommendations.length) {
      empty.textContent = 'No subscription plans available.';
      empty.hidden = false;
      return;
    }
    empty.hidden = true;

    for (const recommendation of recommendations) {
      const canSwitch = recommendation.action === 'switch';
      const meta = providerMeta(recommendation.provider);
      const card = el('div', `plan-card ${canSwitch ? 'save' : 'stay'}`);

      const head = el('div', 'plan-card-head');
      const title = el('div', 'plan-card-title');
      const dot = el('span', 'provider-dot');
      dot.style.background = meta.accent;
      title.append(dot, el('strong', null, recommendation.plan_name || meta.label));
      head.append(
        title,
        el('span', `plan-badge ${canSwitch ? 'good' : 'muted'}`, canSwitch ? 'Switch' : 'Stay on PAYG'),
      );

      const stats = el('div', 'plan-stats');
      stats.append(
        el('span', null, `Current: ${formatUnitValue(recommendation.current_avg_monthly_spend, 'USD')}/mo`),
        el('span', null, `Plan: ${formatUnitValue(recommendation.plan_cost, 'USD')}/mo`),
      );

      const savings = el(
        'div',
        `plan-savings ${canSwitch ? 'good' : 'muted'}`,
        `Potential savings: ${formatUnitValue(recommendation.potential_savings, 'USD')}/month`,
      );

      card.append(head, stats, savings);
      if (typeof recommendation.message === 'string' && recommendation.message.trim()) {
        card.append(el('p', 'plan-message', recommendation.message));
      }
      container.append(card);
    }
  }

  // ------------------------------------------------------- pricing history

  function populatePricingProviders() {
    const select = $('#pricing-history-provider');
    if (!select) return;
    select.replaceChildren();
    for (const provider of PRICING_PROVIDERS) {
      const option = el('option', null, provider.label);
      option.value = provider.key;
      select.append(option);
    }
    select.value = state.pricingProvider;
  }

  function destroyPricingChart() {
    if (state.pricingChart) {
      state.pricingChart.destroy();
      state.pricingChart = null;
    }
  }

  async function loadPricingHistory() {
    const seq = ++state.pricingSeq;
    const provider = state.pricingProvider;
    try {
      const data = await api(
        `/api/v1/pricing-history?provider=${encodeURIComponent(provider)}&range=90d`,
      );
      if (seq !== state.pricingSeq) return;
      renderPricingHistory(Array.isArray(data) ? data : []);
    } catch (error) {
      if (seq !== state.pricingSeq) return;
      if (error.status === 401) {
        showLogin();
        return;
      }
      destroyPricingChart();
      const canvas = $('#pricing-history-chart');
      if (canvas) canvas.hidden = true;
      const empty = $('#pricing-history-empty');
      if (empty) {
        empty.textContent = `Could not load pricing history: ${error.message}`;
        empty.hidden = false;
      }
    }
  }

  function renderPricingHistory(points) {
    const canvas = $('#pricing-history-chart');
    const empty = $('#pricing-history-empty');
    if (!canvas || !empty) return;

    destroyPricingChart();

    if (!points.length) {
      empty.textContent =
        'No pricing snapshots recorded yet. Use Record to save the current reference prices.';
      empty.hidden = false;
      canvas.hidden = true;
      return;
    }

    if (typeof Chart === 'undefined') {
      empty.textContent = 'Chart library failed to load.';
      empty.hidden = false;
      canvas.hidden = true;
      return;
    }

    empty.hidden = true;
    canvas.hidden = false;

    const css = getComputedStyle(document.documentElement);
    const muted = css.getPropertyValue('--text-muted').trim() || '#94a3b8';
    const grid = css.getPropertyValue('--chart-grid').trim() || 'rgba(148,163,184,.14)';
    const accent = css.getPropertyValue('--accent').trim() || '#6366f1';
    const outputColor = '#f97316';

    const context = canvas.getContext('2d');
    state.pricingChart = new Chart(context, {
      type: 'line',
      data: {
        labels: points.map((point) => String(point.date || '').slice(0, 10)),
        datasets: [
          {
            label: 'Input price',
            data: points.map((point) =>
              Number.isFinite(point.input_price) ? point.input_price : 0,
            ),
            borderColor: accent,
            backgroundColor: accent,
            borderWidth: 2,
            pointRadius: 2,
            pointHoverRadius: 4,
            tension: 0.25,
          },
          {
            label: 'Output price',
            data: points.map((point) =>
              Number.isFinite(point.output_price) ? point.output_price : 0,
            ),
            borderColor: outputColor,
            backgroundColor: outputColor,
            borderWidth: 2,
            pointRadius: 2,
            pointHoverRadius: 4,
            tension: 0.25,
          },
        ],
      },
      options: {
        responsive: true,
        maintainAspectRatio: false,
        animation: { duration: 320 },
        interaction: { mode: 'index', intersect: false },
        plugins: {
          legend: {
            display: true,
            labels: { color: muted, boxWidth: 10, boxHeight: 10 },
          },
          tooltip: {
            backgroundColor: 'rgba(8, 13, 26, 0.94)',
            borderColor: grid,
            borderWidth: 1,
            padding: 10,
            callbacks: {
              label: (item) =>
                `${item.dataset.label}: ${formatUnitValue(item.parsed.y, 'USD')} / 1M`,
            },
          },
        },
        scales: {
          x: {
            ticks: { color: muted, maxTicksLimit: 8, maxRotation: 0 },
            grid: { display: false },
          },
          y: {
            beginAtZero: true,
            ticks: {
              color: muted,
              maxTicksLimit: 5,
              callback: (value) => formatAxisValue(value, 'USD'),
            },
            grid: { color: grid },
          },
        },
      },
    });
  }

  async function recordPricing() {
    const button = $('#pricing-history-record');
    if (button) button.disabled = true;
    try {
      await api('/api/v1/admin/record-pricing', { method: 'POST' });
      await loadPricingHistory();
    } catch (error) {
      if (error.status === 401) {
        showLogin();
        return;
      }
      const empty = $('#pricing-history-empty');
      if (empty) {
        empty.textContent = `Could not record pricing: ${error.message}`;
        empty.hidden = false;
      }
    } finally {
      if (button) button.disabled = false;
    }
  }

  // ------------------------------------------------------------ confirm UI

  let confirmResolve = null;

  function askConfirm(title, message, confirmLabel = 'Confirm') {
    return new Promise((resolve) => {
      const dialog = $('#confirm-dialog');
      $('#confirm-title').textContent = title;
      $('#confirm-message').textContent = message;
      $('#confirm-ok').textContent = confirmLabel;

      if (confirmResolve) {
        const previous = confirmResolve;
        confirmResolve = null;
        previous(false);
      }

      confirmResolve = resolve;
      if (!dialog.open) dialog.showModal();
    });
  }

  function settleConfirm(value) {
    const resolve = confirmResolve;
    confirmResolve = null;

    const dialog = $('#confirm-dialog');
    if (dialog.open) dialog.close();
    if (resolve) resolve(value);
  }

  // ---------------------------------------------------------------- events

  function bindEvents() {
    $('#login-form').addEventListener('submit', submitLogin);
    $('#logout').addEventListener('click', logout);
    $('#refresh-all').addEventListener('click', refreshAll);
    $('#add-account').addEventListener('click', () => openAccountDialog());
    $('#account-form').addEventListener('submit', submitAccountForm);

    $('#account-provider').addEventListener('change', (event) => {
      const provider = event.target.value;
      updateProviderHint(provider);
      loadPlansForProvider(provider);
      if (!state.editingId) {
        $('#account-config').value = JSON.stringify(defaultConfig(provider), null, 2);
      }
    });

    $('#account-plan').addEventListener('change', updatePlanNote);

    for (const button of $$('#history-dialog .range-btn')) {
      button.addEventListener('click', () => {
        state.historyRange = button.dataset.range || '7d';
        setActiveRange(state.historyRange);
        loadHistory();
      });
    }

    for (const button of $$('#analytics-section .range-btn')) {
      button.addEventListener('click', () => {
        state.analyticsRange = button.dataset.range || '7d';
        setActiveAnalyticsRange(state.analyticsRange);
        loadAnalytics();
      });
    }

    const pricingSelect = $('#pricing-history-provider');
    if (pricingSelect) {
      pricingSelect.addEventListener('change', (event) => {
        state.pricingProvider = event.target.value || 'openai';
        loadPricingHistory();
      });
    }
    const recordButton = $('#pricing-history-record');
    if (recordButton) {
      recordButton.addEventListener('click', () => recordPricing());
    }

    $('#nav-subscriptions').addEventListener('click', () => showView('subscriptions'));
    $('#nav-analytics').addEventListener('click', () => showView('analytics'));

    for (const closer of $$('[data-close-dialog]')) {
      closer.addEventListener('click', () => {
        const dialog = closer.closest('dialog');
        if (dialog) dialog.close();
      });
    }

    for (const dialog of $$('dialog')) {
      dialog.addEventListener('click', (event) => {
        if (event.target === dialog) dialog.close();
      });
    }

    $('#history-dialog').addEventListener('close', () => {
      state.historyId = null;
      state.historyAccount = null;
      state.historySeq += 1;
      if (state.chart) {
        state.chart.destroy();
        state.chart = null;
      }
    });

    $('#confirm-cancel').addEventListener('click', () => settleConfirm(false));
    $('#confirm-ok').addEventListener('click', () => settleConfirm(true));
    $('#confirm-dialog').addEventListener('close', () => {
      if (confirmResolve) settleConfirm(false);
    });

    document.addEventListener('visibilitychange', () => {
      if (!document.hidden && state.summary) loadSummary({ silent: true });
    });
  }

  async function submitLogin(event) {
    event.preventDefault();

    const input = $('#login-password');
    const password = input.value;
    if (!password) return;

    const button = $('#login-submit');
    const errorNode = $('#login-error');
    errorNode.hidden = true;
    setBusy(button, true, 'Signing in…');

    try {
      await api('/api/v1/login', { method: 'POST', body: { password } });
      input.value = '';
      showApp();
      await loadSummary();
    } catch (error) {
      errorNode.textContent =
        error.status === 401 ? 'Incorrect password.' : error.message;
      errorNode.hidden = false;
      input.select();
    } finally {
      setBusy(button, false);
    }
  }

  async function boot() {
    bindEvents();
    populatePricingProviders();
    setActiveRange('7d');
    setActiveAnalyticsRange(state.analyticsRange);
    showView('subscriptions');

    try {
      const summary = await api('/api/v1/summary');
      showApp();
      applySummary(summary);
    } catch (error) {
      if (error.status === 401) {
        showLogin();
        return;
      }
      showLogin(`Unable to reach the server: ${error.message}`);
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot);
  } else {
    boot();
  }
})();
