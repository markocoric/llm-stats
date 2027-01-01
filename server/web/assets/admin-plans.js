'use strict';

(() => {
  const API_BASE = '/api/v1';

  const state = {
    providers: {},
    editing: null,
    creditsMode: 'usd',
  };

  const $ = (selector, root = document) => root.querySelector(selector);

  class AdminApiError extends Error {
    constructor(message, status) {
      super(message);
      this.name = 'AdminApiError';
      this.status = status;
    }
  }

  async function api(path, { method = 'GET', body } = {}) {
    const headers = { accept: 'application/json' };
    if (body !== undefined) headers['content-type'] = 'application/json';

    const response = await fetch(`${API_BASE}${path}`, {
      method,
      credentials: 'same-origin',
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
    });

    if (response.status === 401) {
      window.location.assign('/');
      throw new AdminApiError('Authentication required.', 401);
    }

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
      throw new AdminApiError(message, response.status);
    }
    return payload;
  }

  function setStatus(message, kind = 'ok') {
    const node = $('#admin-status');
    node.textContent = message;
    node.className = `admin-status ${kind}`;
    node.hidden = false;
  }

  function showFormError(message) {
    const node = $('#plan-form-error');
    node.textContent = message;
    node.hidden = false;
  }

  function hideFormError() {
    const node = $('#plan-form-error');
    node.textContent = '';
    node.hidden = true;
  }

  function planCreditsValue(plan) {
    if (plan.credits_usd !== null && plan.credits_usd !== undefined) {
      return plan.credits_usd;
    }
    if (plan.credits_tokens !== null && plan.credits_tokens !== undefined) {
      return plan.credits_tokens;
    }
    if (plan.api_credits !== null && plan.api_credits !== undefined) {
      return plan.api_credits;
    }
    return 0;
  }

  function planCreditsLabel(plan) {
    if (plan.credits_usd !== null && plan.credits_usd !== undefined) {
      return `$${plan.credits_usd}`;
    }
    if (plan.credits_tokens !== null && plan.credits_tokens !== undefined) {
      return `${plan.credits_tokens} tokens`;
    }
    if (plan.api_credits !== null && plan.api_credits !== undefined) {
      return `$${plan.api_credits} API + $${plan.vibe_credits ?? 0} Vibe`;
    }
    return '0';
  }

  async function loadPlans() {
    try {
      const pricing = await api('/admin/plans');
      state.providers = pricing?.providers && typeof pricing.providers === 'object'
        ? pricing.providers
        : {};
      renderPlans(state.providers);
    } catch (error) {
      if (error.status === 401) return;
      console.error('Error loading plans:', error);
      setStatus(`Failed to load plans: ${error.message}`, 'error');
    }
  }

  function renderPlans(providers) {
    const container = $('#plans-container');
    container.replaceChildren();

    let rendered = 0;
    for (const [provider, data] of Object.entries(providers)) {
      const plans = Array.isArray(data?.subscription_plans) ? data.subscription_plans : [];
      if (plans.length === 0) continue;
      rendered += 1;

      const section = document.createElement('section');
      section.className = 'provider-section';

      const heading = document.createElement('h2');
      heading.textContent = provider;
      section.appendChild(heading);

      const list = document.createElement('div');
      list.className = 'plans-list';

      for (const plan of plans) {
        const card = document.createElement('div');
        card.className = 'plan-card';

        const info = document.createElement('div');
        info.className = 'plan-info';

        const title = document.createElement('div');
        const strong = document.createElement('strong');
        strong.textContent = plan.name ?? plan.id;
        title.appendChild(strong);
        title.appendChild(document.createTextNode(` (${plan.id})`));
        info.appendChild(title);

        const details = document.createElement('div');
        details.textContent =
          `Cost: $${plan.cost_usd ?? 0}/mo | Credits: ${planCreditsLabel(plan)} | ` +
          `Rate: ${plan.conversion_rate ?? 1}`;
        info.appendChild(details);

        if (plan.note) {
          const note = document.createElement('small');
          note.className = 'muted';
          note.textContent = plan.note;
          info.appendChild(note);
        }

        const actions = document.createElement('div');
        actions.className = 'plan-actions';

        const editButton = document.createElement('button');
        editButton.type = 'button';
        editButton.className = 'btn';
        editButton.textContent = 'Edit';
        editButton.addEventListener('click', () => editPlan(provider, plan.id));

        const deleteButton = document.createElement('button');
        deleteButton.type = 'button';
        deleteButton.className = 'btn danger';
        deleteButton.textContent = 'Delete';
        deleteButton.addEventListener('click', () => deletePlan(provider, plan.id));

        actions.appendChild(editButton);
        actions.appendChild(deleteButton);

        card.appendChild(info);
        card.appendChild(actions);
        list.appendChild(card);
      }

      section.appendChild(list);
      container.appendChild(section);
    }

    if (rendered === 0) {
      const empty = document.createElement('p');
      empty.className = 'muted';
      empty.textContent = 'No subscription plans configured yet.';
      container.appendChild(empty);
    }
  }

  function populateProviderOptions(selected) {
    const select = $('#plan-provider');
    select.replaceChildren();

    const providers = Object.keys(state.providers);
    if (providers.length === 0) providers.push('ollama');

    for (const provider of providers) {
      const option = document.createElement('option');
      option.value = provider;
      option.textContent = provider;
      select.appendChild(option);
    }

    if (selected && providers.includes(selected)) {
      select.value = selected;
    }
  }

  function showModal(editing = null) {
    const modal = $('#plan-modal');
    const title = $('#modal-title');
    const form = $('#plan-form');

    hideFormError();
    state.editing = editing;

    if (editing) {
      const { provider, plan } = editing;
      title.textContent = 'Edit Plan';
      populateProviderOptions(provider);
      $('#plan-provider').disabled = true;
      $('#plan-id').value = plan.id ?? '';
      $('#plan-id').disabled = true;
      $('#plan-name').value = plan.name ?? '';
      $('#plan-cost').value = plan.cost_usd ?? 0;
      if (plan.credits_usd !== null && plan.credits_usd !== undefined) {
        state.creditsMode = 'usd';
      } else if (plan.credits_tokens !== null && plan.credits_tokens !== undefined) {
        state.creditsMode = 'tokens';
      } else if (plan.api_credits !== null && plan.api_credits !== undefined) {
        state.creditsMode = 'api';
      } else {
        state.creditsMode = 'usd';
      }
      $('#plan-credits').step = state.creditsMode === 'tokens' ? '1' : '0.01';
      $('#plan-credits').value = planCreditsValue(plan);
      $('#plan-rate').value = plan.conversion_rate ?? 1;
      $('#plan-note').value = plan.note ?? '';
    } else {
      title.textContent = 'Add Plan';
      form.reset();
      populateProviderOptions('ollama');
      $('#plan-provider').disabled = false;
      $('#plan-id').disabled = false;
      state.creditsMode = 'usd';
      $('#plan-credits').step = '0.01';
      $('#plan-cost').value = '0';
      $('#plan-credits').value = '0';
      $('#plan-rate').value = '1';
    }

    modal.hidden = false;
    window.setTimeout(() => {
      (editing ? $('#plan-name') : $('#plan-id')).focus();
    }, 0);
  }

  function hideModal() {
    $('#plan-modal').hidden = true;
    state.editing = null;
  }

  async function savePlan(event) {
    event.preventDefault();
    hideFormError();

    const provider = $('#plan-provider').value;
    const planId = $('#plan-id').value.trim();
    const name = $('#plan-name').value.trim();
    const cost = Number($('#plan-cost').value);
    const credits = Number($('#plan-credits').value);
    const rate = Number($('#plan-rate').value);
    const note = $('#plan-note').value.trim();
    const isEdit = Boolean(state.editing);

    if (!planId) return showFormError('Plan ID is required.');
    if (!name) return showFormError('Plan name is required.');
    if (!Number.isFinite(cost) || cost < 0) {
      return showFormError('Monthly cost must be a non-negative number.');
    }
    if (!Number.isFinite(credits) || credits < 0) {
      return showFormError('Credits must be a non-negative number.');
    }
    if (!Number.isFinite(rate) || rate < 0) {
      return showFormError('Conversion rate must be a non-negative number.');
    }

    const plan = isEdit
      ? { ...state.editing.plan }
      : { id: planId, name, cost_usd: cost, conversion_rate: rate };

    plan.id = planId;
    plan.name = name;
    plan.cost_usd = cost;
    plan.conversion_rate = rate;
    plan.note = note || null;

    if (state.creditsMode === 'tokens') {
      plan.credits_tokens = Math.round(credits);
    } else if (state.creditsMode === 'api') {
      plan.api_credits = credits;
    } else {
      plan.credits_usd = credits;
    }

    const saveButton = $('#plan-save-btn');
    saveButton.disabled = true;
    saveButton.textContent = 'Saving…';

    try {
      if (isEdit) {
        await api(`/admin/plans/${encodeURIComponent(provider)}/${encodeURIComponent(planId)}`, {
          method: 'PUT',
          body: { plan },
        });
        setStatus(`Plan ${planId} updated.`, 'ok');
      } else {
        await api('/admin/plans', {
          method: 'POST',
          body: { provider, plan },
        });
        setStatus(`Plan ${planId} created.`, 'ok');
      }
      hideModal();
      await loadPlans();
    } catch (error) {
      if (error.status === 401) return;
      console.error('Error saving plan:', error);
      showFormError(error.message);
    } finally {
      saveButton.disabled = false;
      saveButton.textContent = 'Save';
    }
  }

  async function deletePlan(provider, planId) {
    if (!window.confirm(`Are you sure you want to delete plan ${planId} for ${provider}?`)) {
      return;
    }

    try {
      await api(
        `/admin/plans/${encodeURIComponent(provider)}/${encodeURIComponent(planId)}`,
        { method: 'DELETE' },
      );
      setStatus(`Plan ${planId} deleted.`, 'ok');
      await loadPlans();
    } catch (error) {
      if (error.status === 401) return;
      console.error('Error deleting plan:', error);
      setStatus(`Failed to delete plan: ${error.message}`, 'error');
    }
  }

  function editPlan(provider, planId) {
    const plans = state.providers?.[provider]?.subscription_plans;
    const plan = Array.isArray(plans)
      ? plans.find((candidate) => candidate.id === planId)
      : null;
    if (!plan) {
      setStatus(`Plan ${provider}/${planId} not found.`, 'error');
      return;
    }
    showModal({ provider, plan });
  }

  function bindEvents() {
    $('#add-plan-btn').addEventListener('click', () => showModal());
    $('#cancel-btn').addEventListener('click', hideModal);
    $('#plan-form').addEventListener('submit', savePlan);
    $('#plan-modal').addEventListener('click', (event) => {
      if (event.target === event.currentTarget) hideModal();
    });
    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && !$('#plan-modal').hidden) hideModal();
    });
  }

  bindEvents();
  loadPlans();
})();
