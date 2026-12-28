/* ResumeHydra cover letter builder. Talks only to the local server. */
'use strict';

(function () {
  const LS_KEY = 'resumehydra.selected';
  const TEMPLATE_FALLBACK = [
    { id: 'classic', name: 'Classic professional', description: 'Clear and formal. Good for most jobs.' },
    { id: 'warm', name: 'Warm and personal', description: 'A friendly letter with a personal opening.' },
    { id: 'direct', name: 'Short and direct', description: 'Three short paragraphs that get to the point.' },
  ];

  const FORMATS = {
    pdf: {
      mime: 'application/pdf',
      ext: 'pdf',
      label: 'PDF',
      types: [{ description: 'PDF document', accept: { 'application/pdf': ['.pdf'] } }],
    },
    docx: {
      mime: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
      ext: 'docx',
      label: 'Word document',
      types: [{
        description: 'Word document',
        accept: { 'application/vnd.openxmlformats-officedocument.wordprocessingml.document': ['.docx'] },
      }],
    },
    md: {
      mime: 'text/markdown',
      ext: 'md',
      label: 'Markdown',
      types: [{ description: 'Markdown file', accept: { 'text/markdown': ['.md'] } }],
    },
    txt: {
      mime: 'text/plain',
      ext: 'txt',
      label: 'Plain text',
      types: [{ description: 'Text file', accept: { 'text/plain': ['.txt'] } }],
    },
    html: {
      mime: 'text/html',
      ext: 'html',
      label: 'Web page',
      types: [{ description: 'HTML page', accept: { 'text/html': ['.html'] } }],
    },
  };

  const FIELDS = [
    { key: 'full_name', label: 'Your name', placeholder: 'Alex Sample' },
    { key: 'email', label: 'Email', placeholder: 'alex@example.com', type: 'email', spellcheck: false },
    { key: 'phone', label: 'Phone', placeholder: '+1 555 0100', type: 'tel' },
    { key: 'location', label: 'Location', placeholder: 'City, ST' },
    { key: 'website', label: 'Website', placeholder: 'example.com', spellcheck: false },
    { key: 'date', label: 'Date', placeholder: 'December 23, 2026' },
    { key: 'company_name', label: 'Company name', placeholder: 'Acme Corp' },
    { key: 'job_title', label: 'Job title', placeholder: 'Software Engineer' },
    { key: 'recipient_name', label: 'Hiring manager name', placeholder: 'Jordan Lee' },
    { key: 'recipient_title', label: 'Their title', placeholder: 'Hiring Manager' },
    { key: 'company_location', label: 'Company location', placeholder: 'City, ST' },
    { key: 'job_source', label: 'Where you found the job', placeholder: 'LinkedIn' },
    {
      key: 'why_company',
      label: 'Why this company and role?',
      placeholder: 'What interests you about the company or the work?',
      multiline: true,
      rows: 3,
    },
    {
      key: 'relevant_experience',
      label: 'Relevant experience',
      placeholder: 'Skills and experience that fit this job.',
      multiline: true,
      rows: 3,
    },
    {
      key: 'top_achievement',
      label: 'One proof point',
      placeholder: 'One result or achievement from your resume.',
      multiline: true,
      rows: 2,
    },
    {
      key: 'closing_note',
      label: 'Closing note',
      placeholder: 'Availability, next step, or thank-you.',
      multiline: true,
      rows: 2,
    },
  ];

  const TEXT_FIELDS = ['id', 'title', 'template', 'updated_at', 'full_name', 'email', 'phone', 'location',
    'website', 'date', 'recipient_name', 'recipient_title', 'company_name', 'company_location', 'job_title',
    'job_source', 'why_company', 'relevant_experience', 'top_achievement', 'closing_note', 'body'];

  const state = {
    doc: null,
    templates: TEMPLATE_FALLBACK.slice(),
    loaded: false,
    loading: null,
    bodyDirty: false,
    templateBody: null,
    buildTimer: null,
    buildSeq: 0,
    saveTimer: null,
    draftSaving: false,
    draftQueued: false,
    draftDirty: false,
    savePromise: null,
    aiConfig: null,
    aiBusy: false,
    previousBody: null,
    exporting: false,
  };

  const els = {};

  /* ---------------- helpers ---------------- */

  function nonEmpty(value) {
    return String(value == null ? '' : value).trim();
  }

  function clear(node) {
    while (node && node.firstChild) node.removeChild(node.firstChild);
  }

  function el(tag, attrs) {
    const node = document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        const value = attrs[key];
        if (value === undefined || value === null || value === false) return;
        if (key === 'class') node.className = value;
        else if (key === 'text') node.textContent = String(value);
        else if (key === 'dataset') Object.assign(node.dataset, value);
        else if (key === 'value') node.value = value;
        else if (key === 'checked') node.checked = !!value;
        else if (key === 'disabled') node.disabled = !!value;
        else if (key.slice(0, 2) === 'on' && typeof value === 'function') {
          node.addEventListener(key.slice(2).toLowerCase(), value);
        } else if (value === true) node.setAttribute(key, '');
        else node.setAttribute(key, String(value));
      });
    }
    for (let i = 2; i < arguments.length; i += 1) appendChild(node, arguments[i]);
    return node;
  }

  function appendChild(node, child) {
    if (child === null || child === undefined || child === false) return;
    if (Array.isArray(child)) {
      child.forEach(function (item) { appendChild(node, item); });
      return;
    }
    if (child.nodeType) node.appendChild(child);
    else node.appendChild(document.createTextNode(String(child)));
  }

  function todayLabel() {
    try {
      return new Intl.DateTimeFormat('en-US', { month: 'long', day: 'numeric', year: 'numeric' }).format(new Date());
    } catch (err) {
      return new Date().toDateString();
    }
  }

  function normalizeTemplate(id) {
    const wanted = nonEmpty(id);
    if (state.templates.some(function (t) { return t.id === wanted; })) return wanted;
    if (wanted === 'classic' || wanted === 'warm' || wanted === 'direct') return wanted;
    return state.templates.length ? state.templates[0].id : 'classic';
  }

  function normalizeDoc(raw) {
    const source = raw && typeof raw === 'object' ? raw : {};
    const doc = {
      format_version: typeof source.format_version === 'number' && source.format_version > 0 ? source.format_version : 1,
      template: normalizeTemplate(source.template),
    };
    TEXT_FIELDS.forEach(function (key) {
      if (key === 'template') return;
      doc[key] = source[key] == null ? '' : String(source[key]);
    });
    if (!doc.date) doc.date = todayLabel();
    if (!doc.template) doc.template = 'classic';
    return doc;
  }

  function showToast(message, kind) {
    const host = document.getElementById('toasts');
    if (!host) return;
    const type = kind === 'error' ? 'error' : kind === 'warning' ? 'warning' : 'info';
    const toast = el('div', { class: 'toast toast-' + type, role: type === 'error' ? 'alert' : 'status' },
      el('span', { class: 'toast-msg', text: message }),
      el('button', {
        type: 'button',
        class: 'toast-close',
        'aria-label': 'Dismiss message',
        text: '\u00d7',
        onClick: function () { toast.remove(); },
      })
    );
    host.appendChild(toast);
    const timeout = type === 'error' || type === 'warning' ? 9000 : 4500;
    window.setTimeout(function () { if (toast.isConnected) toast.remove(); }, timeout);
  }

  async function errorMessage(response) {
    let message = 'Request failed (' + response.status + ')';
    try {
      const body = await response.json();
      if (body && typeof body.error === 'string' && body.error.trim()) message = body.error.trim();
    } catch (err) { /* keep default */ }
    return message;
  }

  function setStatus(node, text, kind) {
    if (!node) return;
    node.textContent = text || '';
    node.classList.toggle('is-ok', kind === 'ok');
    node.classList.toggle('is-error', kind === 'error');
    node.classList.toggle('is-busy', kind === 'busy');
  }

  function bodyEdited() {
    if (!state.doc) return false;
    const body = String(state.doc.body || '');
    if (!nonEmpty(body)) return false;
    if (state.bodyDirty) return true;
    if (state.templateBody === null) return true;
    return body !== state.templateBody;
  }

  /* ---------------- templates and fields ---------------- */

  function applyTemplate(templateId) {
    if (!state.doc) return;
    state.doc.template = templateId;
    state.bodyDirty = false;
    state.templateBody = null;
    clearTimeout(state.buildTimer);
    state.buildTimer = null;
    renderTemplates();
    renderPreview();
    buildLetter().then(function () {
      scheduleDraftSave();
    });
  }

  function renderTemplates() {
    if (!els.templates) return;
    clear(els.templates);
    state.templates.forEach(function (tpl) {
      const active = !!(state.doc && state.doc.template === tpl.id);
      const button = el('button', {
        type: 'button',
        class: 'cover-template' + (active ? ' active' : ''),
        'aria-pressed': active ? 'true' : 'false',
        dataset: { template: tpl.id },
        title: tpl.description || tpl.name || tpl.id,
      },
        el('span', { class: 'cover-template-name', text: tpl.name || tpl.id }),
        el('span', { class: 'cover-template-desc', text: tpl.description || '' })
      );
      button.addEventListener('click', function () {
        if (!state.doc || state.doc.template === tpl.id) return;
        if (bodyEdited() && !window.confirm('Replace your edited letter text with the "' + (tpl.name || tpl.id) + '" template?')) {
          return;
        }
        applyTemplate(tpl.id);
      });
      els.templates.appendChild(button);
    });
  }

  function buildFields() {
    if (!els.fields) return;
    clear(els.fields);
    const grid = el('div', { class: 'cover-fields-grid' });
    FIELDS.forEach(function (def) {
      const id = 'cover-field-' + def.key;
      const control = def.multiline
        ? el('textarea', {
          id: id,
          class: 'input',
          rows: def.rows || 3,
          placeholder: def.placeholder || '',
          spellcheck: 'true',
        })
        : el('input', {
          id: id,
          type: def.type || 'text',
          class: 'input',
          placeholder: def.placeholder || '',
          autocomplete: 'off',
          spellcheck: def.spellcheck === false ? 'false' : 'true',
        });
      control.value = state.doc && state.doc[def.key] != null ? String(state.doc[def.key]) : '';
      control.addEventListener('input', function () {
        if (!state.doc) return;
        state.doc[def.key] = control.value;
        state.buildSeq += 1;
        renderPreview();
        if (!state.bodyDirty) scheduleBuild();
        scheduleDraftSave();
      });
      grid.appendChild(el('div', { class: 'field cover-field' + (def.multiline ? ' cover-field-wide' : '') },
        el('label', { for: id, text: def.label }),
        control
      ));
    });
    els.fields.appendChild(grid);
  }

  function syncFieldValues() {
    if (!state.doc) return;
    FIELDS.forEach(function (def) {
      const input = document.getElementById('cover-field-' + def.key);
      if (input) input.value = state.doc[def.key] == null ? '' : String(state.doc[def.key]);
    });
    if (els.body) els.body.value = state.doc.body || '';
  }

  /* ---------------- loading and preview ---------------- */

  async function loadTemplates() {
    try {
      const response = await fetch('/api/cover-letter/templates', { headers: { Accept: 'application/json' } });
      if (!response.ok) throw new Error(await errorMessage(response));
      const list = await response.json();
      if (Array.isArray(list) && list.length) {
        state.templates = list.filter(function (t) { return t && typeof t.id === 'string' && t.id.trim(); });
      }
    } catch (err) {
      state.templates = TEMPLATE_FALLBACK.slice();
    }
    if (!state.templates.length) state.templates = TEMPLATE_FALLBACK.slice();
  }

  async function ensureLoaded() {
    if (state.loaded) return;
    if (state.loading) return state.loading;
    state.loading = (async function () {
      await loadTemplates();
      const response = await fetch('/api/cover-letter', { headers: { Accept: 'application/json' } });
      if (!response.ok) throw new Error(await errorMessage(response));
      const raw = await response.json();
      const brandNew = raw && typeof raw === 'object'
        && !nonEmpty(raw.updated_at) && !nonEmpty(raw.full_name) && !nonEmpty(raw.company_name) && !nonEmpty(raw.body);
      state.doc = normalizeDoc(raw);
      state.bodyDirty = false;
      state.templateBody = null;
      state.previousBody = null;
      state.draftDirty = false;
      buildFields();
      renderTemplates();
      syncFieldValues();
      renderPreview();
      setStatus(els.draftStatus, '', '');
      state.loaded = true;
      if (brandNew) {
        await useCurrentResume(true);
      }
      if (!nonEmpty(state.doc.body)) {
        await buildLetter();
      }
    })();
    try {
      await state.loading;
    } finally {
      state.loading = null;
    }
  }

  function previewPlaceholder() {
    clear(els.preview);
    els.preview.appendChild(el('h3', { class: 'cover-letter-name', text: 'Your Name' }));
    els.preview.appendChild(el('p', { class: 'cover-letter-contact', text: 'City, ST | phone | email' }));
    els.preview.appendChild(el('p', { class: 'cover-letter-date', text: todayLabel() }));
    els.preview.appendChild(el('div', { class: 'cover-letter-body' },
      el('p', { class: 'cover-placeholder', text: 'Choose a template and fill in the blanks to build your letter.' })
    ));
  }

  function renderPreview() {
    if (!els.preview) return;
    clear(els.preview);
    const doc = state.doc;
    if (!doc) {
      previewPlaceholder();
      return;
    }
    const name = nonEmpty(doc.full_name) || 'Your Name';
    const contact = [doc.location, doc.phone, doc.email, doc.website]
      .map(nonEmpty)
      .filter(Boolean);
    els.preview.appendChild(el('h3', { class: 'cover-letter-name', text: name }));
    els.preview.appendChild(el('p', {
      class: 'cover-letter-contact',
      text: contact.length ? contact.join(' | ') : 'City, ST | phone | email',
    }));
    els.preview.appendChild(el('p', { class: 'cover-letter-date', text: nonEmpty(doc.date) || todayLabel() }));

    const recipient = [];
    if (nonEmpty(doc.recipient_name)) recipient.push(nonEmpty(doc.recipient_name));
    if (nonEmpty(doc.recipient_title)) recipient.push(nonEmpty(doc.recipient_title));
    if (nonEmpty(doc.company_name)) recipient.push(nonEmpty(doc.company_name));
    if (nonEmpty(doc.company_location)) recipient.push(nonEmpty(doc.company_location));
    if (!recipient.length) {
      recipient.push('Hiring Manager');
      recipient.push('Company name');
    }
    els.preview.appendChild(el('p', { class: 'cover-letter-recipient', text: recipient.join('\n') }));

    const body = nonEmpty(doc.body);
    const bodyWrap = el('div', { class: 'cover-letter-body' });
    if (!body) {
      bodyWrap.appendChild(el('p', { class: 'cover-placeholder', text: 'Fill in the blanks and click Build from template to see your letter here.' }));
    } else {
      body.split(/\n\s*\n/).forEach(function (paragraph) {
        const text = paragraph.replace(/^\n+|\n+$/g, '');
        if (text.trim()) bodyWrap.appendChild(el('p', { text: text }));
      });
    }
    els.preview.appendChild(bodyWrap);
  }

  /* ---------------- build and draft save ---------------- */

  function scheduleBuild() {
    clearTimeout(state.buildTimer);
    state.buildTimer = window.setTimeout(function () {
      state.buildTimer = null;
      buildLetter();
    }, 450);
  }

  async function buildLetter() {
    if (!state.doc || state.bodyDirty) return false;
    const seq = state.buildSeq + 1;
    state.buildSeq = seq;
    const doc = state.doc;
    try {
      const response = await fetch('/api/cover-letter/build', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(doc),
      });
      if (!response.ok) throw new Error(await errorMessage(response));
      const data = await response.json();
      if (state.doc !== doc || state.bodyDirty || seq !== state.buildSeq) return false;
      if (data && typeof data.body === 'string') {
        state.doc.body = data.body;
        state.templateBody = data.body;
        if (els.body) els.body.value = data.body;
        renderPreview();
        scheduleDraftSave();
        return true;
      }
      return false;
    } catch (err) {
      showToast('Could not build the cover letter: ' + err.message, 'error');
      return false;
    }
  }

  function scheduleDraftSave() {
    if (!state.doc) return;
    state.draftDirty = true;
    setStatus(els.draftStatus, 'Unsaved changes', 'busy');
    clearTimeout(state.saveTimer);
    state.saveTimer = window.setTimeout(function () {
      state.saveTimer = null;
      saveDraft();
    }, 900);
  }

  function draftSnapshot() {
    const snapshot = JSON.parse(JSON.stringify(state.doc));
    if (!nonEmpty(snapshot.title)) {
      const company = nonEmpty(snapshot.company_name);
      snapshot.title = company ? 'Cover letter - ' + company : 'Cover letter';
    }
    return snapshot;
  }

  function saveDraft() {
    clearTimeout(state.saveTimer);
    state.saveTimer = null;
    if (!state.doc) return Promise.resolve(true);
    if (state.draftSaving) {
      state.draftQueued = true;
      return state.savePromise || Promise.resolve(true);
    }
    const snapshot = draftSnapshot();
    state.draftSaving = true;
    state.draftQueued = false;
    setStatus(els.draftStatus, 'Saving\u2026', 'busy');
    let ok = true;
    const request = (async function () {
      try {
        const response = await fetch('/api/cover-letter', {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(snapshot),
        });
        if (!response.ok) throw new Error(await errorMessage(response));
        const saved = await response.json();
        if (state.doc && saved && typeof saved === 'object') {
          if (saved.id) state.doc.id = saved.id;
          if (saved.updated_at) state.doc.updated_at = saved.updated_at;
          if (saved.title) state.doc.title = saved.title;
        }
        if (!state.draftQueued) {
          state.draftDirty = false;
          setStatus(els.draftStatus, 'Draft saved', 'ok');
        }
      } catch (err) {
        ok = false;
        setStatus(els.draftStatus, 'Save failed', 'error');
        showToast('Could not save the cover letter draft: ' + err.message, 'error');
      } finally {
        state.draftSaving = false;
        state.savePromise = null;
        if (state.draftQueued) {
          state.draftQueued = false;
          scheduleDraftSave();
        }
      }
    })();
    state.savePromise = request;
    return request.then(function () { return ok; });
  }

  async function flushDraft() {
    if (!state.doc) return;
    for (let attempt = 0; attempt < 3; attempt += 1) {
      clearTimeout(state.saveTimer);
      state.saveTimer = null;
      if (state.draftSaving && state.savePromise) {
        try { await state.savePromise; } catch (err) { /* handled in saveDraft */ }
      }
      if (!state.draftDirty) return;
      await saveDraft();
    }
  }

  function flushDraftKeepalive() {
    if (!state.doc || !state.draftDirty) return;
    clearTimeout(state.saveTimer);
    state.saveTimer = null;
    try {
      fetch('/api/cover-letter', {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(draftSnapshot()),
        keepalive: true,
      }).catch(function () { /* best effort on page hide or unload */ });
    } catch (err) { /* best effort on page hide or unload */ }
  }

  /* ---------------- resume prefill ---------------- */

  async function resolveResumeId() {
    let remembered = '';
    try { remembered = nonEmpty(localStorage.getItem(LS_KEY)); } catch (err) { /* storage can be blocked */ }
    try {
      const response = await fetch('/api/resumes', { headers: { Accept: 'application/json' } });
      if (!response.ok) return remembered;
      const list = await response.json();
      const items = Array.isArray(list) ? list.filter(function (item) { return item && typeof item.id === 'string'; }) : [];
      if (remembered && items.some(function (item) { return item.id === remembered; })) return remembered;
      return items.length ? items[0].id : '';
    } catch (err) {
      return remembered;
    }
  }

  async function useCurrentResume(silent) {
    if (!state.doc) return;
    const resumeId = await resolveResumeId();
    if (!resumeId) {
      if (!silent) showToast('Create or select a resume first.', 'error');
      return;
    }
    try {
      const response = await fetch('/api/cover-letter/prefill', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ cover_letter: state.doc, resume_id: resumeId }),
      });
      if (!response.ok) throw new Error(await errorMessage(response));
      const data = await response.json();
      if (!state.doc || !data) return;
      const wasDirty = state.bodyDirty;
      const next = normalizeDoc(data);
      next.id = state.doc.id;
      next.updated_at = state.doc.updated_at;
      next.title = state.doc.title;
      next.format_version = state.doc.format_version;
      next.body = state.doc.body;
      state.doc = next;
      state.templateBody = null;
      syncFieldValues();
      renderTemplates();
      renderPreview();
      if (!wasDirty) {
        state.bodyDirty = false;
        await buildLetter();
      }
      scheduleDraftSave();
      if (!silent) showToast('Filled contact details from your resume. Check each field before you send it.', 'info');
    } catch (err) {
      if (!silent) showToast('Could not use the resume: ' + err.message, 'error');
    }
  }

  /* ---------------- AI rewrite ---------------- */

  function providerLabel(id) {
    const list = (state.aiConfig && state.aiConfig.providers) || [];
    const info = list.find(function (p) { return p && p.id === id; });
    return info && info.label ? info.label : id;
  }

  function renderAiStatus(textOverride) {
    if (!els.aiStatus) return;
    if (textOverride) {
      els.aiStatus.textContent = textOverride;
      return;
    }
    const cfg = state.aiConfig;
    if (!cfg) {
      els.aiStatus.textContent = '';
    } else if (cfg.has_key) {
      els.aiStatus.textContent = 'Ready: ' + providerLabel(cfg.provider) + ' \u00b7 ' + cfg.model;
    } else {
      els.aiStatus.textContent = 'Not connected. Add your key in AI settings.';
    }
  }

  async function loadAiConfig() {
    try {
      const response = await fetch('/api/ai/config', { headers: { Accept: 'application/json' } });
      if (!response.ok) throw new Error(await errorMessage(response));
      const cfg = await response.json();
      state.aiConfig = cfg && typeof cfg === 'object' ? cfg : null;
    } catch (err) {
      state.aiConfig = null;
    }
    renderAiStatus();
  }

  function clearAiResult() {
    if (!els.aiResult) return;
    clear(els.aiResult);
    els.aiResult.hidden = true;
  }

  function renderAiError(message) {
    if (!els.aiResult) return;
    clear(els.aiResult);
    els.aiResult.hidden = false;
    els.aiResult.appendChild(el('div', { class: 'ai-box ai-box-error' },
      el('p', { text: 'AI request failed: ' + message })
    ));
    const actions = el('div', { class: 'ai-result-actions' });
    if (/key|provider|settings|connect/i.test(message)) {
      actions.appendChild(el('button', {
        type: 'button',
        class: 'btn btn-tiny',
        text: 'Open AI settings',
        onClick: function () {
          closeCover();
          const button = document.getElementById('btn-ai-settings');
          if (button) button.click();
        },
      }));
    }
    actions.appendChild(el('button', {
      type: 'button',
      class: 'btn btn-tiny',
      text: 'Dismiss',
      onClick: clearAiResult,
    }));
    els.aiResult.appendChild(actions);
  }

  function undoRewrite() {
    if (!state.doc || state.previousBody === null) return;
    state.doc.body = state.previousBody;
    state.previousBody = null;
    state.bodyDirty = true;
    if (els.body) els.body.value = state.doc.body;
    renderPreview();
    scheduleDraftSave();
    clearAiResult();
    showToast('Restored the previous letter.', 'info');
  }

  function renderAiSuccess(result) {
    if (!els.aiResult) return;
    clear(els.aiResult);
    els.aiResult.hidden = false;
    const label = providerLabel(result.provider || (state.aiConfig && state.aiConfig.provider) || '');
    const model = result.model || (state.aiConfig && state.aiConfig.model) || '';
    els.aiResult.appendChild(el('p', {
      class: 'ai-result-meta',
      text: 'Rewritten by ' + (label || 'AI') + (model ? ' (' + model + ')' : ''),
    }));
    if (nonEmpty(result.reply)) {
      els.aiResult.appendChild(el('p', { class: 'ai-reply', text: nonEmpty(result.reply) }));
    }
    const actions = el('div', { class: 'ai-result-actions' });
    if (state.previousBody !== null) {
      actions.appendChild(el('button', {
        type: 'button',
        class: 'btn btn-tiny',
        text: 'Undo rewrite',
        onClick: undoRewrite,
      }));
    }
    actions.appendChild(el('button', {
      type: 'button',
      class: 'btn btn-tiny',
      text: 'Dismiss',
      onClick: clearAiResult,
    }));
    els.aiResult.appendChild(actions);
  }

  function updateAiControls() {
    if (!els.ai) return;
    els.ai.disabled = state.aiBusy;
    els.ai.textContent = state.aiBusy ? 'Rewriting\u2026' : 'Rewrite with AI';
    if (els.hideContact) els.hideContact.disabled = state.aiBusy;
  }

  async function rewriteWithAi() {
    if (!state.doc || state.aiBusy) return;
    if (state.aiConfig && !state.aiConfig.has_key) {
      renderAiError('No AI provider is connected. Open AI settings and add your own API key.');
      return;
    }
    const requestBody = state.doc.body || '';
    const requestTemplate = state.doc.template;
    state.aiBusy = true;
    updateAiControls();
    renderAiStatus('Rewriting\u2026');
    state.previousBody = null;
    clearAiResult();
    try {
      const resumeId = await resolveResumeId();
      const response = await fetch('/api/cover-letter/assist', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          cover_letter: state.doc,
          resume_id: resumeId || '',
          hide_contact: !!(els.hideContact && els.hideContact.checked),
        }),
      });
      if (!response.ok) throw new Error(await errorMessage(response));
      const data = await response.json();
      if (!data || typeof data.body !== 'string' || !nonEmpty(data.body)) {
        throw new Error('The AI returned an empty cover letter.');
      }
      if (!state.doc) throw new Error('The cover letter is not loaded.');
      const currentBody = state.doc.body || '';
      const currentTemplate = state.doc.template;
      if (currentBody !== requestBody || currentTemplate !== requestTemplate) {
        const replace = window.confirm('The letter changed while the AI was working. Replace your current text with the AI draft?');
        if (!replace) {
          renderAiSuccess(data);
          showToast('Kept your current letter. The AI draft was not applied.', 'info');
          return;
        }
      }
      state.previousBody = state.doc.body || '';
      state.doc.body = data.body.trim();
      state.bodyDirty = true;
      state.buildSeq += 1;
      clearTimeout(state.buildTimer);
      state.buildTimer = null;
      if (els.body) els.body.value = state.doc.body;
      renderPreview();
      scheduleDraftSave();
      renderAiSuccess(data);
      showToast('Cover letter rewritten. Review it before use.', 'info');
    } catch (err) {
      renderAiError(err.message || 'The request failed.');
    } finally {
      state.aiBusy = false;
      updateAiControls();
      renderAiStatus();
    }
  }

  /* ---------------- save file ---------------- */

  function cleanPart(value) {
    return String(value == null ? '' : value)
      .normalize('NFKD')
      .replace(/[^\x00-\x7F]/g, '')
      .replace(/[^A-Za-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '');
  }

  function suggestedFilename(ext) {
    const doc = state.doc || {};
    const name = cleanPart(doc.full_name);
    const company = cleanPart(doc.company_name);
    let base = name ? name + '-Cover-Letter' : 'Cover-Letter';
    if (company) base += '-' + company;
    if (base.length > 80) base = base.slice(0, 80).replace(/-+$/g, '');
    return base + '.' + ext;
  }

  function fallbackDownload(blob, filename, statusNode) {
    const url = URL.createObjectURL(blob);
    const link = el('a', { href: url, download: filename, hidden: true, 'aria-hidden': 'true' });
    document.body.appendChild(link);
    link.click();
    link.remove();
    window.setTimeout(function () { URL.revokeObjectURL(url); }, 1500);
    setStatus(statusNode, 'Download started \u2014 check your browser\'s download folder.', '');
    showToast('Download started \u2014 check your browser\'s download folder.', 'info');
  }

  async function saveFile() {
    if (!state.doc || state.exporting) return;
    const formatKey = (els.format && els.format.value) || 'pdf';
    const meta = FORMATS[formatKey] || FORMATS.pdf;
    const filename = suggestedFilename(meta.ext);
    const statusNode = els.saveStatus;
    state.exporting = true;
    if (els.saveFile) els.saveFile.disabled = true;
    setStatus(statusNode, 'Preparing file\u2026', 'busy');

    let pickerHandle = null;
    if (typeof window.showSaveFilePicker === 'function') {
      try {
        pickerHandle = await window.showSaveFilePicker({
          suggestedName: filename,
          types: meta.types,
          excludeAcceptAllOption: false,
        });
      } catch (err) {
        if (err && err.name === 'AbortError') {
          setStatus(statusNode, 'Save cancelled.', '');
          state.exporting = false;
          if (els.saveFile) els.saveFile.disabled = false;
          return;
        }
        pickerHandle = null;
      }
    }

    try {
      const response = await fetch('/api/cover-letter/export?format=' + encodeURIComponent(formatKey), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(state.doc),
      });
      if (!response.ok) throw new Error(await errorMessage(response));
      const warning = (response.headers.get('X-ResumeHydra-Warning') || '').trim();
      const bytes = await response.arrayBuffer();
      const blob = new Blob([bytes], { type: meta.mime });

      if (pickerHandle) {
        const writable = await pickerHandle.createWritable();
        await writable.write(blob);
        await writable.close();
        const savedName = pickerHandle.name || filename;
        setStatus(statusNode, 'Saved to "' + savedName + '".', 'ok');
        showToast('Saved "' + savedName + '".', 'info');
        if (warning) showToast(warning, 'warning');
      } else {
        fallbackDownload(blob, filename, statusNode);
        if (warning) showToast(warning, 'warning');
      }
    } catch (err) {
      const message = err && err.message ? err.message : 'Could not save the file.';
      setStatus(statusNode, 'Save failed: ' + message, 'error');
      showToast('Could not save the cover letter: ' + message, 'error');
    } finally {
      state.exporting = false;
      if (els.saveFile) els.saveFile.disabled = false;
    }
  }

  /* ---------------- open and close ---------------- */

  function openCover() {
    if (!els.dialog) return;
    if (!els.dialog.open) {
      try { els.dialog.showModal(); } catch (err) { els.dialog.setAttribute('open', ''); }
    }
    loadAiConfig();
    ensureLoaded().then(function () {
      renderTemplates();
      renderPreview();
      renderAiStatus();
    }).catch(function (err) {
      showToast('Could not load the cover letter: ' + err.message, 'error');
    });
  }

  let closing = false;

  async function closeCover() {
    if (!els.dialog || !els.dialog.open || closing) return;
    closing = true;
    try {
      clearTimeout(state.buildTimer);
      state.buildTimer = null;
      await flushDraft();
    } finally {
      closing = false;
    }
    if (typeof els.dialog.close === 'function') els.dialog.close();
    else els.dialog.removeAttribute('open');
  }

  /* ---------------- init ---------------- */

  function init() {
    els.btnCover = document.getElementById('btn-cover-letter');
    els.dialog = document.getElementById('cover-dialog');
    if (!els.dialog) return;
    els.close = document.getElementById('cover-close');
    els.templates = document.getElementById('cover-templates');
    els.build = document.getElementById('cover-build');
    els.useResume = document.getElementById('cover-use-resume');
    els.draftStatus = document.getElementById('cover-draft-status');
    els.fields = document.getElementById('cover-fields');
    els.body = document.getElementById('cover-body');
    els.preview = document.getElementById('cover-preview');
    els.hideContact = document.getElementById('cover-hide-contact');
    els.ai = document.getElementById('cover-ai');
    els.aiStatus = document.getElementById('cover-ai-status');
    els.aiResult = document.getElementById('cover-ai-result');
    els.format = document.getElementById('cover-format');
    els.saveFile = document.getElementById('cover-save-file');
    els.saveStatus = document.getElementById('cover-save-status');

    if (els.btnCover) els.btnCover.addEventListener('click', openCover);
    if (els.close) els.close.addEventListener('click', closeCover);
    els.dialog.addEventListener('click', function (event) {
      if (event.target === els.dialog) closeCover();
    });
    els.dialog.addEventListener('close', function () {
      clearTimeout(state.buildTimer);
      state.buildTimer = null;
      if (state.draftDirty || state.saveTimer || state.draftSaving) flushDraft();
    });

    if (els.build) {
      els.build.addEventListener('click', function () {
        if (!state.doc) return;
        if (bodyEdited() && !window.confirm('Replace your edited letter text with the template text?')) {
          return;
        }
        state.bodyDirty = false;
        clearTimeout(state.buildTimer);
        state.buildTimer = null;
        buildLetter().then(function (built) {
          if (!built) scheduleDraftSave();
        });
      });
    }
    if (els.useResume) els.useResume.addEventListener('click', function () { useCurrentResume(false); });
    if (els.body) {
      els.body.addEventListener('input', function () {
        if (!state.doc) return;
        state.doc.body = els.body.value;
        state.bodyDirty = true;
        state.buildSeq += 1;
        clearTimeout(state.buildTimer);
        state.buildTimer = null;
        renderPreview();
        scheduleDraftSave();
      });
    }
    if (els.ai) els.ai.addEventListener('click', rewriteWithAi);
    if (els.saveFile) els.saveFile.addEventListener('click', saveFile);
    if (els.format) els.format.addEventListener('change', function () {
      setStatus(els.saveStatus, '', '');
    });

    window.addEventListener('beforeunload', function (event) {
      if (state.doc && (state.draftDirty || state.saveTimer || state.draftSaving)) {
        flushDraftKeepalive();
        event.preventDefault();
        event.returnValue = '';
      }
    });
    window.addEventListener('pagehide', function () {
      flushDraftKeepalive();
    });
    document.addEventListener('visibilitychange', function () {
      if (document.visibilityState === 'hidden' && state.doc && (state.draftDirty || state.saveTimer || state.draftSaving)) {
        flushDraft();
      }
    });

    renderTemplates();
    previewPlaceholder();
    updateAiControls();
  }

  document.addEventListener('DOMContentLoaded', init);
})();
