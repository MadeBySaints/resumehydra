/* ResumeHydra UI. Local-first: talks only to the local server on the same origin. */
'use strict';

(function () {
  const LS_KEY = 'resumehydra.selected';
  const SAVE_DEBOUNCE_MS = 800;
  const CHECK_DEBOUNCE_MS = 700;
  const MAX_LIST = 5000;

  const state = {
    info: null,
    list: [],
    doc: null,
    selectedId: null,
    rev: 0,
    savedRev: 0,
    saveTimer: null,
    savePromise: null,
    saveFailed: false,
    docEpoch: 0,
    checksSeq: 0,
    checksTimer: null,
    findings: [],
    checksLoading: false,
    checksError: '',
    lengthSeq: 0,
    lengthTimer: null,
    lengthPages: null,
    lengthError: '',
    ai: {
      config: null,
      loading: false,
      loadError: '',
      asking: false,
      result: null,
      seq: 0,
    },
  };

  const els = {};
  let uidCounter = 0;
  let selecting = false;

  /* ---------------- small helpers ---------------- */

  function nextId(prefix) {
    uidCounter += 1;
    return (prefix || 'f') + '-' + uidCounter;
  }

  function newId() {
    try {
      if (window.crypto && typeof window.crypto.randomUUID === 'function') {
        return window.crypto.randomUUID();
      }
    } catch (err) { /* fall through */ }
    return 'id-' + Date.now().toString(36) + '-' + Math.random().toString(36).slice(2, 10);
  }

  function nonEmpty(value) {
    return String(value == null ? '' : value).trim();
  }

  function splitLines(text) {
    return String(text || '')
      .split(/\r?\n/)
      .map(function (line) { return line.trim(); })
      .filter(Boolean);
  }

  function splitList(text) {
    return String(text || '')
      .split(',')
      .map(function (part) { return part.trim(); })
      .filter(Boolean);
  }

  /**
   * Create an element. `attrs` keys: class, text, dataset, on<Event>, or any
   * attribute. Children go in as text nodes or nodes. User data never goes
   * through innerHTML.
   */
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
    for (let i = 2; i < arguments.length; i += 1) {
      appendChild(node, arguments[i]);
    }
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

  function clear(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
  }

  function formatWhen(iso) {
    if (!iso) return '';
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return '';
    try {
      return new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' }).format(date);
    } catch (err) {
      return date.toLocaleString();
    }
  }

  function displayTitle(item) {
    return nonEmpty(item && item.name) || nonEmpty(item && item.title) || 'Untitled resume';
  }

  function statusText(mode) {
    if (mode === 'saving') return 'Saving\u2026';
    if (mode === 'saved') return 'All changes saved';
    if (mode === 'unsaved') return 'Unsaved changes';
    if (mode === 'error') return 'Save failed';
    return '';
  }

  function setStatus(mode) {
    if (!els.status) return;
    els.status.dataset.mode = mode || 'idle';
    els.status.textContent = statusText(mode);
    els.status.classList.toggle('is-error', mode === 'error');
  }

  function showToast(message, kind) {
    if (!els.toasts) return;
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
    els.toasts.appendChild(toast);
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

  /* ---------------- save queue ---------------- */

  function edited() {
    if (!state.doc) return;
    state.rev += 1;
    scheduleSave(SAVE_DEBOUNCE_MS);
    renderPreview();
    scheduleChecks();
    scheduleLength();
  }

  function structuralChange(mutator) {
    if (!state.doc) return;
    mutator();
    edited();
    renderEditor();
  }

  function scheduleSave(delay) {
    if (!state.doc) return;
    if (state.rev > state.savedRev) setStatus('unsaved');
    clearTimeout(state.saveTimer);
    state.saveTimer = window.setTimeout(function () {
      state.saveTimer = null;
      doSave();
    }, typeof delay === 'number' ? delay : SAVE_DEBOUNCE_MS);
  }

  async function doSave() {
    clearTimeout(state.saveTimer);
    state.saveTimer = null;
    if (!state.doc) return true;

    if (state.savePromise) {
      const inFlight = state.savePromise;
      try { await inFlight; } catch (err) { /* handled in the owner */ }
      if (state.doc && state.rev > state.savedRev) return doSave();
      return !state.saveFailed;
    }

    const doc = state.doc;
    const id = doc.id;
    const epoch = state.docEpoch;
    const rev = state.rev;
    state.saveFailed = false;
    setStatus('saving');

    let ok = true;
    const request = (async function () {
      try {
        const response = await fetch('/api/resumes/' + encodeURIComponent(id), {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(doc),
        });
        if (!response.ok) throw new Error(await errorMessage(response));
        const saved = await response.json();
        if (epoch === state.docEpoch && state.doc && state.doc.id === id) {
          if (saved && saved.updated_at) doc.updated_at = saved.updated_at;
          if (saved && saved.format_version) doc.format_version = saved.format_version;
          state.savedRev = Math.max(state.savedRev, rev);
          updateListEntryFromDoc(state.doc);
          if (state.rev === state.savedRev) setStatus('saved');
          else setStatus('unsaved');
        }
      } catch (err) {
        ok = false;
        if (epoch === state.docEpoch) {
          state.saveFailed = true;
          setStatus('error');
        }
        showToast('Could not save: ' + err.message, 'error');
      } finally {
        state.savePromise = null;
      }
    })();
    state.savePromise = request;
    await request;

    if (
      ok &&
      epoch === state.docEpoch &&
      state.doc &&
      state.doc.id === id &&
      state.rev > state.savedRev &&
      !state.saveTimer
    ) {
      scheduleSave(350);
    }
    return ok;
  }

  async function ensureSaved() {
    clearTimeout(state.saveTimer);
    state.saveTimer = null;
    if (!state.doc) return true;
    const epoch = state.docEpoch;
    let guard = 0;
    while (
      guard < 25 &&
      epoch === state.docEpoch &&
      state.doc &&
      state.rev > state.savedRev
    ) {
      guard += 1;
      const ok = await doSave();
      if (!ok) return false;
      if (state.savePromise) {
        try { await state.savePromise; } catch (err) { return false; }
      }
    }
    return epoch !== state.docEpoch || !state.doc || state.rev <= state.savedRev;
  }

  function updateListEntryFromDoc(doc) {
    if (!doc || !doc.id) return;
    const entry = {
      id: doc.id,
      title: nonEmpty(doc.title),
      name: nonEmpty(doc.basics && doc.basics.name),
      updated_at: doc.updated_at || '',
    };
    const index = state.list.findIndex(function (item) { return item.id === doc.id; });
    if (index >= 0) state.list[index] = Object.assign({}, state.list[index], entry);
    else state.list.unshift(entry);
    renderList();
  }

  /* ---------------- checks ---------------- */

  function scheduleChecks() {
    clearTimeout(state.checksTimer);
    state.checksTimer = window.setTimeout(function () {
      state.checksTimer = null;
      runChecks();
    }, CHECK_DEBOUNCE_MS);
  }

  async function runChecks() {
    if (!state.doc) return;
    const seq = state.checksSeq + 1;
    state.checksSeq = seq;
    const epoch = state.docEpoch;
    const doc = state.doc;
    state.checksLoading = true;
    state.checksError = '';
    if (els.checksStatus) els.checksStatus.textContent = 'Checking\u2026';
    try {
      const response = await fetch('/api/check', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(doc),
      });
      if (!response.ok) throw new Error(await errorMessage(response));
      const findings = await response.json();
      if (seq === state.checksSeq && epoch === state.docEpoch) {
        state.findings = Array.isArray(findings) ? findings : [];
      }
    } catch (err) {
      if (seq === state.checksSeq && epoch === state.docEpoch) {
        state.findings = [];
        state.checksError = 'Could not run checks: ' + err.message;
      }
    }
    if (seq === state.checksSeq) {
      state.checksLoading = false;
      if (els.checksStatus) els.checksStatus.textContent = '';
      renderFindings();
    }
  }

  function pathCandidates(path) {
    const out = [];
    let current = String(path || '');
    if (!current) return out;
    out.push(current);
    for (let i = 0; i < 10; i += 1) {
      const before = current;
      current = current.replace(/\.[A-Za-z0-9_]+$/, '');
      if (current !== before) {
        out.push(current);
        continue;
      }
      current = current.replace(/\[\d+\]$/, '');
      if (current !== before) {
        out.push(current);
        continue;
      }
      break;
    }
    return out;
  }

  function focusField(path) {
    const candidates = pathCandidates(path);
    let target = null;
    for (let i = 0; i < candidates.length && !target; i += 1) {
      target = els.editor.querySelector('[data-path="' + candidates[i] + '"]');
    }
    if (!target) return;
    target.scrollIntoView({ block: 'center', behavior: 'smooth' });
    try { target.focus({ preventScroll: true }); } catch (err) { target.focus(); }
    target.classList.remove('flash');
    // Force a reflow so the animation restarts when the same field is clicked again.
    void target.offsetWidth;
    target.classList.add('flash');
    window.setTimeout(function () { target.classList.remove('flash'); }, 1400);
  }

  function renderFindings() {
    if (!els.findings) return;
    clear(els.findings);
    if (!state.doc) return;
    if (state.checksError) {
      els.findings.appendChild(el('p', { class: 'hint', text: state.checksError }));
      return;
    }
    if (!state.findings.length) {
      const text = state.checksLoading ? 'Checking\u2026' : 'No findings.';
      els.findings.appendChild(el('p', { class: 'hint', text: text }));
      return;
    }
    const list = el('ul', { class: 'finding-list' });
    state.findings.forEach(function (finding) {
      const severity = finding && (finding.severity === 'error' || finding.severity === 'warning' || finding.severity === 'info')
        ? finding.severity
        : 'info';
      const badge = severity === 'error' ? 'Error' : severity === 'warning' ? 'Warning' : 'Note';
      const button = el('button', {
        type: 'button',
        class: 'finding finding-' + severity,
        title: 'Show this field in the editor',
      },
        el('span', { class: 'finding-sev', text: badge }),
        el('span', { class: 'finding-msg', text: (finding && finding.message) || '' }),
        finding && finding.excerpt ? el('span', { class: 'finding-excerpt', text: '\u201c' + finding.excerpt + '\u201d' }) : null,
        finding && finding.path ? el('span', { class: 'finding-path', text: finding.path }) : null
      );
      button.addEventListener('click', function () {
        if (finding && finding.path) focusField(finding.path);
      });
      list.appendChild(el('li', null, button));
    });
    els.findings.appendChild(list);
  }

  /* ---------------- length guide ---------------- */

  const LENGTH_DEFAULT_TIP = 'A good place to stop for most people is 1 to 2 pages. You can write any length: there is no limit.';

  function scheduleLength() {
    clearTimeout(state.lengthTimer);
    state.lengthTimer = window.setTimeout(function () {
      state.lengthTimer = null;
      runLength();
    }, CHECK_DEBOUNCE_MS);
  }

  async function runLength() {
    if (!state.doc) return;
    const seq = state.lengthSeq + 1;
    state.lengthSeq = seq;
    const epoch = state.docEpoch;
    const doc = state.doc;
    try {
      const response = await fetch('/api/length', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(doc),
      });
      if (!response.ok) throw new Error(await errorMessage(response));
      const data = await response.json();
      if (seq === state.lengthSeq && epoch === state.docEpoch) {
        state.lengthPages = data && typeof data.pages === 'number' && data.pages > 0 ? data.pages : null;
        state.lengthError = '';
      }
    } catch (err) {
      if (seq === state.lengthSeq && epoch === state.docEpoch) {
        state.lengthPages = null;
        state.lengthError = err.message || 'unknown error';
      }
    }
    if (seq === state.lengthSeq) renderLength();
  }

  function lengthTip(pages) {
    if (!pages) return LENGTH_DEFAULT_TIP;
    if (pages === 1) return 'A good place to stop for most people is 1 to 2 pages. You can add more if it helps. There is no limit.';
    if (pages === 2) return '2 pages is a common length. A good place to stop for most people is 1 to 2 pages. Go past 2 pages only if the content needs it. There is no limit.';
    return pages + ' pages is long for most people. Trim what does not help, or keep it if the content matters. There is no limit: ResumeHydra never stops you.';
  }

  function renderLength() {
    if (!els.lengthPages || !els.lengthTip) return;
    if (!state.doc) {
      els.lengthPages.textContent = '';
      els.lengthTip.textContent = LENGTH_DEFAULT_TIP;
      return;
    }
    if (state.lengthPages) {
      els.lengthPages.textContent = state.lengthPages + (state.lengthPages === 1 ? ' page' : ' pages') + ' in the PDF export';
    } else if (state.lengthError) {
      els.lengthPages.textContent = 'Length not available';
    } else {
      els.lengthPages.textContent = 'Counting\u2026';
    }
    els.lengthTip.textContent = lengthTip(state.lengthPages);
  }

  function openGuide() {
    if (!els.guideDialog) return;
    if (!els.guideDialog.open) {
      try { els.guideDialog.showModal(); } catch (err) { els.guideDialog.setAttribute('open', ''); }
    }
  }

  function closeGuide() {
    if (!els.guideDialog || !els.guideDialog.open) return;
    if (typeof els.guideDialog.close === 'function') els.guideDialog.close();
    else els.guideDialog.removeAttribute('open');
  }

  /* ---------------- form helpers ---------------- */

  function labeled(labelText, control, opts) {
    const options = opts || {};
    if (!control.id) control.id = nextId('field');
    const wrap = el('div', { class: 'field' },
      el('label', { for: control.id, text: labelText }),
      control
    );
    if (options.hint) wrap.appendChild(el('p', { class: 'hint', text: options.hint }));
    return wrap;
  }

  function textInput(value, onInput, opts) {
    const options = opts || {};
    const input = el('input', {
      type: options.type || 'text',
      class: 'input',
      placeholder: options.placeholder || '',
      autocomplete: 'off',
      spellcheck: options.spellcheck === false ? 'false' : 'true',
    });
    input.value = value == null ? '' : String(value);
    if (options.path) input.dataset.path = options.path;
    if (options.label) input.setAttribute('aria-label', options.label);
    input.addEventListener('input', function () { onInput(input.value); });
    return input;
  }

  function textArea(value, onInput, opts) {
    const options = opts || {};
    const area = el('textarea', {
      class: 'input',
      rows: options.rows || 4,
      placeholder: options.placeholder || '',
      spellcheck: 'true',
    });
    area.value = value == null ? '' : String(value);
    if (options.path) area.dataset.path = options.path;
    if (options.label) area.setAttribute('aria-label', options.label);
    area.addEventListener('input', function () { onInput(area.value); });
    return area;
  }

  function card(title, subtitle) {
    const section = el('section', { class: 'card' },
      el('div', { class: 'card-head' },
        el('h2', { text: title }),
        subtitle ? el('span', { class: 'hint', text: subtitle }) : null
      )
    );
    for (let i = 2; i < arguments.length; i += 1) appendChild(section, arguments[i]);
    return section;
  }

  function addButton(label, onClick, ariaLabel) {
    return el('button', {
      type: 'button',
      class: 'btn btn-add',
      text: '+ ' + label,
      'aria-label': ariaLabel || ('Add ' + label.toLowerCase()),
      onClick: onClick,
    });
  }

  function moveItem(array, index, delta) {
    const target = index + delta;
    if (target < 0 || target >= array.length) return;
    const temp = array[index];
    array[index] = array[target];
    array[target] = temp;
  }

  function itemControls(array, index, opts) {
    const options = opts || {};
    const wrap = el('div', { class: 'item-controls' },
      el('span', { class: 'item-label', text: options.label || '' })
    );
    const buttons = el('div', { class: 'item-buttons' });
    if (options.reorder !== false) {
      buttons.appendChild(el('button', {
        type: 'button',
        class: 'btn btn-tiny',
        text: '\u2191',
        title: 'Move up',
        'aria-label': 'Move up',
        disabled: index === 0,
        onClick: function () { structuralChange(function () { moveItem(array, index, -1); }); },
      }));
      buttons.appendChild(el('button', {
        type: 'button',
        class: 'btn btn-tiny',
        text: '\u2193',
        title: 'Move down',
        'aria-label': 'Move down',
        disabled: index >= array.length - 1,
        onClick: function () { structuralChange(function () { moveItem(array, index, 1); }); },
      }));
    }
    if (typeof options.onRemove === 'function') {
      buttons.appendChild(el('button', {
        type: 'button',
        class: 'btn btn-tiny btn-remove',
        text: 'Remove',
        'aria-label': options.removeLabel || 'Remove',
        onClick: options.onRemove,
      }));
    }
    wrap.appendChild(buttons);
    return wrap;
  }

  /* ---------------- editor sections ---------------- */

  function renderBasics(doc) {
    const basics = doc.basics;
    const grid = el('div', { class: 'grid2' },
      labeled('Name', textInput(basics.name, function (v) { basics.name = v; edited(); }, { path: 'basics.name', placeholder: 'Your name' })),
      labeled('Headline', textInput(basics.headline, function (v) { basics.headline = v; edited(); }, { path: 'basics.headline', placeholder: 'Software Engineer' })),
      labeled('Email', textInput(basics.email, function (v) { basics.email = v; edited(); }, { path: 'basics.email', type: 'email', placeholder: 'name@example.com', spellcheck: false })),
      labeled('Phone', textInput(basics.phone, function (v) { basics.phone = v; edited(); }, { path: 'basics.phone', type: 'tel', placeholder: '+1 555 0100' })),
      labeled('Location', textInput(basics.location, function (v) { basics.location = v; edited(); }, { path: 'basics.location', placeholder: 'City, ST 00000' })),
      labeled('Website', textInput(basics.website, function (v) { basics.website = v; edited(); }, { path: 'basics.website', placeholder: 'example.com', spellcheck: false }))
    );

    const body = el('div', { class: 'sub-list' });
    basics.profiles.forEach(function (profile, index) {
      body.appendChild(el('div', { class: 'item' },
        itemControls(basics.profiles, index, {
          label: 'Profile ' + (index + 1),
          reorder: false,
          removeLabel: 'Remove profile ' + (index + 1),
          onRemove: function () { structuralChange(function () { basics.profiles.splice(index, 1); }); },
        }),
        el('div', { class: 'grid3' },
          labeled('Site', textInput(profile.network, function (v) { profile.network = v; edited(); }, { path: 'basics.profiles[' + index + '].network', placeholder: 'GitHub' })),
          labeled('Username', textInput(profile.username, function (v) { profile.username = v; edited(); }, { path: 'basics.profiles[' + index + '].username', placeholder: 'username', spellcheck: false })),
          labeled('URL', textInput(profile.url, function (v) { profile.url = v; edited(); }, { path: 'basics.profiles[' + index + '].url', placeholder: 'github.com/username', spellcheck: false }))
        )
      ));
    });
    body.appendChild(addButton('Add profile', function () {
      structuralChange(function () { basics.profiles.push({ network: '', username: '', url: '' }); });
    }));

    return card('Basics', 'Shown at the top of the resume', grid, body);
  }

  function renderHeadings(doc) {
    const headings = doc.headings;
    const fields = [
      ['summary', 'Summary heading', 'Summary'],
      ['skills', 'Skills heading', 'Skills'],
      ['experience', 'Experience heading', 'Experience'],
      ['earlier_work', 'Earlier work heading', 'Earlier Work'],
      ['projects', 'Projects heading', 'Projects'],
      ['education', 'Education heading', 'Education'],
      ['certifications', 'Certifications heading', 'Certifications'],
    ];
    const grid = el('div', { class: 'grid2' });
    fields.forEach(function (entry) {
      const key = entry[0];
      const fallback = entry[2];
      grid.appendChild(labeled(entry[1], textInput(
        headings[key] == null ? fallback : headings[key],
        function (v) { headings[key] = v; edited(); },
        { path: 'headings.' + key }
      )));
    });
    return el('details', { class: 'card details-card' },
      el('summary', null,
        el('span', { class: 'card-title', text: 'Section titles' }),
        el('span', { class: 'hint', text: 'Rename the headings on the resume' })
      ),
      grid
    );
  }

  function renderSummary(doc) {
    const area = textArea(doc.summary, function (v) { doc.summary = v; edited(); }, {
      rows: 4,
      path: 'summary',
      placeholder: 'A short paragraph about what you do and what you are good at.',
    });
    return card('Summary', 'Two or three sentences', labeled('Summary text', area, {
      hint: 'Two or three sentences: what you do, what you are good at, and one proof point. Example: "Software engineer who builds web apps end to end and explains technical work in plain English."',
    }));
  }

  function renderSkills(doc) {
    const body = el('div', { class: 'sub-list' });
    doc.skills.forEach(function (group, index) {
      body.appendChild(el('div', { class: 'item' },
        itemControls(doc.skills, index, {
          label: 'Skill group ' + (index + 1),
          removeLabel: 'Remove skill group ' + (index + 1),
          onRemove: function () { structuralChange(function () { doc.skills.splice(index, 1); }); },
        }),
        el('div', { class: 'grid2' },
          labeled('Group name', textInput(group.name, function (v) { group.name = v; edited(); }, { path: 'skills[' + index + '].name', placeholder: 'Languages' })),
          labeled('Keywords', textInput((group.keywords || []).join(', '), function (v) { group.keywords = splitList(v); edited(); }, { path: 'skills[' + index + '].keywords', placeholder: 'Rust, TypeScript, Go' }), { hint: 'Separate with commas.' })
        )
      ));
    });
    body.appendChild(addButton('Add skill group', function () {
      structuralChange(function () { doc.skills.push({ name: '', keywords: [] }); });
    }));
    return card('Skills', 'One line per group', body);
  }

  function renderExperience(doc) {
    const body = el('div', { class: 'sub-list' });
    doc.experience.forEach(function (entry, index) {
      let currentBox = null;
      let endInput = null;

      const startInput = textInput(entry.start, function (v) { entry.start = v; edited(); }, {
        path: 'experience[' + index + '].start',
        placeholder: '2021',
      });

      currentBox = el('input', { type: 'checkbox', class: 'checkbox' });
      currentBox.id = nextId('current');
      currentBox.checked = !!entry.is_current || nonEmpty(entry.end).toLowerCase() === 'present';
      currentBox.addEventListener('change', function () {
        entry.is_current = currentBox.checked;
        if (currentBox.checked) {
          entry.end = 'present';
          if (endInput) endInput.value = 'present';
        } else if (nonEmpty(entry.end).toLowerCase() === 'present') {
          entry.end = '';
          if (endInput) endInput.value = '';
        }
        edited();
      });

      endInput = textInput(entry.end, function (v) {
        entry.end = v;
        if (nonEmpty(v).toLowerCase() === 'present') {
          entry.is_current = true;
          currentBox.checked = true;
        } else if (entry.is_current) {
          entry.is_current = false;
          currentBox.checked = false;
        }
        edited();
      }, { path: 'experience[' + index + '].end', placeholder: 'present' });

      const label = nonEmpty(entry.role) || nonEmpty(entry.company) || ('Experience ' + (index + 1));
      body.appendChild(el('div', { class: 'item' },
        itemControls(doc.experience, index, {
          label: label,
          removeLabel: 'Remove experience ' + (index + 1),
          onRemove: function () { structuralChange(function () { doc.experience.splice(index, 1); }); },
        }),
        el('div', { class: 'grid2' },
          labeled('Company', textInput(entry.company, function (v) { entry.company = v; edited(); }, { path: 'experience[' + index + '].company', placeholder: 'Company or organization' })),
          labeled('Role', textInput(entry.role, function (v) { entry.role = v; edited(); }, { path: 'experience[' + index + '].role', placeholder: 'Job title' }))
        ),
        el('div', { class: 'grid3' },
          labeled('Location', textInput(entry.location, function (v) { entry.location = v; edited(); }, { path: 'experience[' + index + '].location', placeholder: 'City, ST' })),
          labeled('Start', startInput),
          labeled('End', endInput)
        ),
        el('div', { class: 'field field-check' },
          el('label', { class: 'check', for: currentBox.id },
            currentBox,
            el('span', { text: 'Current role' })
          )
        ),
        labeled('Short description', textArea(entry.summary, function (v) { entry.summary = v; edited(); }, {
          rows: 2,
          path: 'experience[' + index + '].summary',
          placeholder: 'Optional. One sentence before the bullets.',
        })),
        labeled('Bullets', textArea((entry.bullets || []).join('\n'), function (v) { entry.bullets = splitLines(v); edited(); }, {
          rows: 5,
          path: 'experience[' + index + '].bullets',
          placeholder: 'One bullet per line',
        }), { hint: 'One bullet per line. Press Enter to add another line. Start with an action verb and add the result when you know it. Two to five bullets is a good place to stop for one job. Open Resume guide for examples.' })
      ));
    });
    body.appendChild(addButton('Add experience', function () {
      structuralChange(function () {
        doc.experience.push({
          id: newId(), company: '', role: '', location: '',
          start: '', end: '', is_current: false, summary: '', bullets: [],
        });
      });
    }));
    return card('Experience', 'Jobs, contracts and independent work. Newest first; use + Add experience for each job.', body);
  }

  function renderEarlierWork(doc) {
    const body = el('div', { class: 'sub-list' });
    doc.earlier_work.forEach(function (entry, index) {
      body.appendChild(el('div', { class: 'item' },
        itemControls(doc.earlier_work, index, {
          label: 'Earlier role ' + (index + 1),
          removeLabel: 'Remove earlier role ' + (index + 1),
          onRemove: function () { structuralChange(function () { doc.earlier_work.splice(index, 1); }); },
        }),
        el('div', { class: 'grid3' },
          labeled('Role', textInput(entry.role, function (v) { entry.role = v; edited(); }, { path: 'earlier_work[' + index + '].role', placeholder: 'Role' })),
          labeled('Company', textInput(entry.company, function (v) { entry.company = v; edited(); }, { path: 'earlier_work[' + index + '].company', placeholder: 'Company' })),
          labeled('Dates', textInput(entry.dates, function (v) { entry.dates = v; edited(); }, { path: 'earlier_work[' + index + '].dates', placeholder: '2019 to 2022' }))
        )
      ));
    });
    body.appendChild(addButton('Add earlier role', function () {
      structuralChange(function () { doc.earlier_work.push({ role: '', company: '', dates: '' }); });
    }));
    return card('Earlier Work', 'Short lines for older roles', body);
  }

  function renderProjects(doc) {
    const body = el('div', { class: 'sub-list' });
    doc.projects.forEach(function (entry, index) {
      body.appendChild(el('div', { class: 'item' },
        itemControls(doc.projects, index, {
          label: nonEmpty(entry.name) || ('Project ' + (index + 1)),
          removeLabel: 'Remove project ' + (index + 1),
          onRemove: function () { structuralChange(function () { doc.projects.splice(index, 1); }); },
        }),
        el('div', { class: 'grid2' },
          labeled('Project name', textInput(entry.name, function (v) { entry.name = v; edited(); }, { path: 'projects[' + index + '].name', placeholder: 'Project name' })),
          labeled('URL', textInput(entry.url, function (v) { entry.url = v; edited(); }, { path: 'projects[' + index + '].url', placeholder: 'example.com/project', spellcheck: false }))
        ),
        labeled('Summary', textArea(entry.summary, function (v) { entry.summary = v; edited(); }, { path: 'projects[' + index + '].summary', rows: 2 })),
        labeled('Tech', textInput((entry.tech || []).join(', '), function (v) { entry.tech = splitList(v); edited(); }, { path: 'projects[' + index + '].tech', placeholder: 'Rust, React' }), { hint: 'Separate with commas.' }),
        labeled('Highlights', textArea((entry.highlights || []).join('\n'), function (v) { entry.highlights = splitLines(v); edited(); }, { path: 'projects[' + index + '].highlights', rows: 3, placeholder: 'One per line' }), { hint: 'One per line.' })
      ));
    });
    body.appendChild(addButton('Add project', function () {
      structuralChange(function () {
        doc.projects.push({ id: newId(), name: '', summary: '', highlights: [], tech: [], url: '' });
      });
    }));
    return card('Projects', 'Optional. Shown after experience.', body);
  }

  function renderEducation(doc) {
    const body = el('div', { class: 'sub-list' });
    doc.education.forEach(function (entry, index) {
      body.appendChild(el('div', { class: 'item' },
        itemControls(doc.education, index, {
          label: nonEmpty(entry.degree) || nonEmpty(entry.institution) || ('Education ' + (index + 1)),
          removeLabel: 'Remove education ' + (index + 1),
          onRemove: function () { structuralChange(function () { doc.education.splice(index, 1); }); },
        }),
        el('div', { class: 'grid2' },
          labeled('Institution', textInput(entry.institution, function (v) { entry.institution = v; edited(); }, { path: 'education[' + index + '].institution', placeholder: 'School or college' })),
          labeled('Degree', textInput(entry.degree, function (v) { entry.degree = v; edited(); }, { path: 'education[' + index + '].degree', placeholder: 'High school diploma' }))
        ),
        el('div', { class: 'grid3' },
          labeled('Location', textInput(entry.location, function (v) { entry.location = v; edited(); }, { path: 'education[' + index + '].location', placeholder: 'City, ST' })),
          labeled('Start', textInput(entry.start, function (v) { entry.start = v; edited(); }, { path: 'education[' + index + '].start', placeholder: '2019' })),
          labeled('End', textInput(entry.end, function (v) { entry.end = v; edited(); }, { path: 'education[' + index + '].end', placeholder: '2023' }))
        ),
        labeled('Details', textArea(entry.details, function (v) { entry.details = v; edited(); }, { path: 'education[' + index + '].details', rows: 2, placeholder: 'Optional notes' }))
      ));
    });
    body.appendChild(addButton('Add education', function () {
      structuralChange(function () {
        doc.education.push({ id: newId(), institution: '', degree: '', location: '', start: '', end: '', details: '' });
      });
    }));
    return card('Education', 'Degrees, courses and certificates of study', body);
  }

  function renderCertifications(doc) {
    const body = el('div', { class: 'sub-list' });
    doc.certifications.forEach(function (entry, index) {
      body.appendChild(el('div', { class: 'item' },
        itemControls(doc.certifications, index, {
          label: nonEmpty(entry.name) || ('Certification ' + (index + 1)),
          removeLabel: 'Remove certification ' + (index + 1),
          onRemove: function () { structuralChange(function () { doc.certifications.splice(index, 1); }); },
        }),
        el('div', { class: 'grid2' },
          labeled('Name', textInput(entry.name, function (v) { entry.name = v; edited(); }, { path: 'certifications[' + index + '].name', placeholder: 'Certification name' })),
          labeled('Issuer', textInput(entry.issuer, function (v) { entry.issuer = v; edited(); }, { path: 'certifications[' + index + '].issuer', placeholder: 'Issuing organization' })),
          labeled('Date', textInput(entry.date, function (v) { entry.date = v; edited(); }, { path: 'certifications[' + index + '].date', placeholder: '2024' })),
          labeled('URL', textInput(entry.url, function (v) { entry.url = v; edited(); }, { path: 'certifications[' + index + '].url', placeholder: 'example.com/cert', spellcheck: false }))
        )
      ));
    });
    body.appendChild(addButton('Add certification', function () {
      structuralChange(function () { doc.certifications.push({ name: '', issuer: '', date: '', url: '' }); });
    }));
    return card('Certifications', 'Optional', body);
  }

  function renderCustomSections(doc) {
    const body = el('div', { class: 'sub-list' });
    doc.custom_sections.forEach(function (section, index) {
      body.appendChild(el('div', { class: 'item' },
        itemControls(doc.custom_sections, index, {
          label: nonEmpty(section.title) || ('Custom section ' + (index + 1)),
          removeLabel: 'Remove custom section ' + (index + 1),
          onRemove: function () { structuralChange(function () { doc.custom_sections.splice(index, 1); }); },
        }),
        labeled('Title', textInput(section.title, function (v) { section.title = v; edited(); }, { path: 'custom_sections[' + index + '].title', placeholder: 'Volunteering' })),
        labeled('Lines', textArea((section.items || []).join('\n'), function (v) { section.items = splitLines(v); edited(); }, { path: 'custom_sections[' + index + '].items', rows: 3, placeholder: 'One line per item' }), { hint: 'One line per item.' })
      ));
    });
    body.appendChild(addButton('Add custom section', function () {
      structuralChange(function () { doc.custom_sections.push({ id: newId(), title: '', items: [] }); });
    }));
    return card('Custom sections', 'Any other headings and lines', body);
  }

  function ensureIds(doc) {
    if (!doc || typeof doc !== 'object') return;
    if (!doc.basics || typeof doc.basics !== 'object') doc.basics = {};
    if (!Array.isArray(doc.basics.profiles)) doc.basics.profiles = [];
    if (!doc.headings || typeof doc.headings !== 'object') doc.headings = {};
    ['skills', 'experience', 'earlier_work', 'projects', 'education', 'certifications', 'custom_sections'].forEach(function (key) {
      if (!Array.isArray(doc[key])) doc[key] = [];
    });
    doc.experience.forEach(function (entry) {
      if (!entry.id) entry.id = newId();
      if (!Array.isArray(entry.bullets)) entry.bullets = [];
    });
    doc.projects.forEach(function (entry) {
      if (!entry.id) entry.id = newId();
      if (!Array.isArray(entry.highlights)) entry.highlights = [];
      if (!Array.isArray(entry.tech)) entry.tech = [];
    });
    doc.education.forEach(function (entry) { if (!entry.id) entry.id = newId(); });
    doc.custom_sections.forEach(function (section) {
      if (!section.id) section.id = newId();
      if (!Array.isArray(section.items)) section.items = [];
    });
  }

  function renderEmptyEditor() {
    clear(els.editor);
    els.editor.appendChild(el('div', { class: 'empty' },
      el('h2', { text: 'Start your resume' }),
      el('p', { text: 'Create a new resume or import an existing file (.json, .docx or .pdf).' }),
      el('button', { type: 'button', class: 'btn btn-primary', text: 'New resume', onClick: newResume }),
      el('p', { class: 'empty-note', text: 'Your resumes stay on this computer. Nothing is uploaded unless you ask the AI assistant.' })
    ));
  }

  function renderEditor() {
    clear(els.editor);
    if (!state.doc) {
      renderEmptyEditor();
      return;
    }
    const doc = state.doc;
    ensureIds(doc);
    [
      renderBasics(doc),
      renderHeadings(doc),
      renderSummary(doc),
      renderSkills(doc),
      renderExperience(doc),
      renderEarlierWork(doc),
      renderProjects(doc),
      renderEducation(doc),
      renderCertifications(doc),
      renderCustomSections(doc),
    ].forEach(function (section) { els.editor.appendChild(section); });
  }

  /* ---------------- preview ---------------- */

  function contactParts(basics) {
    const parts = [];
    [basics.location, basics.phone, basics.email, basics.website].forEach(function (value) {
      const text = nonEmpty(value);
      if (text) parts.push(text);
    });
    (basics.profiles || []).forEach(function (profile) {
      if (!profile) return;
      const text = nonEmpty(profile.url) || nonEmpty(profile.username);
      if (text) parts.push(text);
    });
    return parts;
  }

  function dateRange(start, end, current) {
    const from = nonEmpty(start);
    const to = nonEmpty(end);
    const isPresent = !!current || to.toLowerCase() === 'present';
    if (isPresent) return from ? from + ' to present' : 'present';
    if (from && to) return from + ' to ' + to;
    return from || to;
  }

  function renderPreview() {
    const paper = els.paper;
    clear(paper);
    const doc = state.doc;
    if (!doc) {
      paper.appendChild(el('div', { class: 'paper-empty' },
        el('h1', { text: 'Your name' }),
        el('p', { text: 'Select or create a resume to see the live preview here.' })
      ));
      return;
    }
    const basics = doc.basics || {};
    const headings = doc.headings || {};
    const name = nonEmpty(basics.name) || nonEmpty(doc.title) || 'Your name';

    paper.appendChild(el('h1', { class: 'paper-name', text: name }));
    if (nonEmpty(basics.headline)) paper.appendChild(el('p', { class: 'paper-headline', text: nonEmpty(basics.headline) }));
    const contact = contactParts(basics);
    if (contact.length) paper.appendChild(el('p', { class: 'paper-contact', text: contact.join(' | ') }));

    function addSection(heading, nodes) {
      if (!nodes.length) return;
      paper.appendChild(el('h2', { class: 'paper-section-title', text: nonEmpty(heading) || 'Section' }));
      nodes.forEach(function (node) { paper.appendChild(node); });
    }

    if (nonEmpty(doc.summary)) {
      addSection(headings.summary || 'Summary', [el('p', { class: 'paper-text', text: nonEmpty(doc.summary) })]);
    }

    const skillNodes = [];
    (doc.skills || []).forEach(function (group) {
      const groupName = nonEmpty(group.name);
      const keywords = (group.keywords || []).map(nonEmpty).filter(Boolean);
      if (!groupName && !keywords.length) return;
      const item = el('li');
      if (groupName) item.appendChild(el('strong', { text: groupName + ':' + (keywords.length ? ' ' : '') }));
      if (keywords.length) item.appendChild(document.createTextNode(keywords.join(', ')));
      skillNodes.push(item);
    });
    if (skillNodes.length) addSection(headings.skills || 'Skills', [el('ul', { class: 'paper-list' }, skillNodes)]);

    const experienceNodes = [];
    (doc.experience || []).forEach(function (entry) {
      const title = [nonEmpty(entry.role), nonEmpty(entry.company), nonEmpty(entry.location)].filter(Boolean).join(', ');
      const dates = dateRange(entry.start, entry.end, entry.is_current);
      const bullets = (entry.bullets || []).map(nonEmpty).filter(Boolean);
      const summary = nonEmpty(entry.summary);
      if (!title && !dates && !summary && !bullets.length) return;
      const wrapper = el('div', { class: 'paper-entry' });
      if (title) wrapper.appendChild(el('h3', { class: 'paper-entry-title', text: title }));
      if (dates) wrapper.appendChild(el('p', { class: 'paper-dates', text: dates }));
      if (summary) wrapper.appendChild(el('p', { class: 'paper-text', text: summary }));
      if (bullets.length) wrapper.appendChild(el('ul', { class: 'paper-list' }, bullets.map(function (b) { return el('li', { text: b }); })));
      experienceNodes.push(wrapper);
    });
    if (experienceNodes.length) addSection(headings.experience || 'Experience', experienceNodes);

    const earlierNodes = [];
    (doc.earlier_work || []).forEach(function (entry) {
      const line = [nonEmpty(entry.role), nonEmpty(entry.company), nonEmpty(entry.dates)].filter(Boolean).join(', ');
      if (line) earlierNodes.push(el('p', { class: 'paper-line', text: line }));
    });
    if (earlierNodes.length) addSection(headings.earlier_work || 'Earlier Work', earlierNodes);

    const projectNodes = [];
    (doc.projects || []).forEach(function (entry) {
      const name = nonEmpty(entry.name);
      const url = nonEmpty(entry.url);
      const summary = nonEmpty(entry.summary);
      const tech = (entry.tech || []).map(nonEmpty).filter(Boolean);
      const highlights = (entry.highlights || []).map(nonEmpty).filter(Boolean);
      if (!name && !summary && !tech.length && !highlights.length && !url) return;
      const wrapper = el('div', { class: 'paper-entry' });
      const title = [name, url].filter(Boolean).join(' \u2014 ');
      if (title) wrapper.appendChild(el('h3', { class: 'paper-entry-title', text: title }));
      if (summary) wrapper.appendChild(el('p', { class: 'paper-text', text: summary }));
      if (tech.length) wrapper.appendChild(el('p', { class: 'paper-text' }, el('strong', { text: 'Tech: ' }), tech.join(', ')));
      if (highlights.length) wrapper.appendChild(el('ul', { class: 'paper-list' }, highlights.map(function (h) { return el('li', { text: h }); })));
      projectNodes.push(wrapper);
    });
    if (projectNodes.length) addSection(headings.projects || 'Projects', projectNodes);

    const educationNodes = [];
    (doc.education || []).forEach(function (entry) {
      const line = [
        nonEmpty(entry.degree),
        nonEmpty(entry.institution),
        dateRange(entry.start, entry.end, false),
      ].filter(Boolean).join(', ');
      const details = nonEmpty(entry.details);
      if (!line && !details) return;
      const wrapper = el('div', { class: 'paper-entry' });
      if (line) wrapper.appendChild(el('p', { class: 'paper-line', text: line }));
      if (details) wrapper.appendChild(el('p', { class: 'paper-text', text: details }));
      educationNodes.push(wrapper);
    });
    if (educationNodes.length) addSection(headings.education || 'Education', educationNodes);

    const certificationNodes = [];
    (doc.certifications || []).forEach(function (entry) {
      const line = [nonEmpty(entry.name), nonEmpty(entry.issuer), nonEmpty(entry.date)].filter(Boolean).join(', ');
      const url = nonEmpty(entry.url);
      if (!line && !url) return;
      certificationNodes.push(el('p', { class: 'paper-line', text: url ? (line ? line + ' \u2014 ' + url : url) : line }));
    });
    if (certificationNodes.length) addSection(headings.certifications || 'Certifications', certificationNodes);

    (doc.custom_sections || []).forEach(function (section) {
      const items = (section.items || []).map(nonEmpty).filter(Boolean);
      const title = nonEmpty(section.title);
      if (!items.length && !title) return;
      addSection(title || 'Section', items.map(function (item) { return el('p', { class: 'paper-line', text: item }); }));
    });
  }

  /* ---------------- list & document management ---------------- */

  function renderList() {
    if (!els.resumeList) return;
    clear(els.resumeList);
    if (els.resumeCount) els.resumeCount.textContent = state.list.length ? String(state.list.length) : '';
    if (!state.list.length) {
      els.resumeList.appendChild(el('p', { class: 'hint', text: 'No resumes yet.' }));
      return;
    }
    state.list.forEach(function (item) {
      const active = item.id === state.selectedId;
      const button = el('button', {
        type: 'button',
        class: 'resume-item' + (active ? ' active' : ''),
        'aria-current': active ? 'true' : null,
        title: displayTitle(item),
      },
        el('span', { class: 'resume-title', text: displayTitle(item) }),
        el('span', { class: 'resume-meta', text: formatWhen(item.updated_at) })
      );
      button.addEventListener('click', function () { selectResume(item.id); });
      els.resumeList.appendChild(button);
    });
  }

  async function refreshList() {
    const response = await fetch('/api/resumes', { headers: { Accept: 'application/json' } });
    if (!response.ok) throw new Error(await errorMessage(response));
    const list = await response.json();
    state.list = (Array.isArray(list) ? list : []).slice(0, MAX_LIST);
    renderList();
  }

  function updateControls() {
    const hasDoc = !!state.doc;
    if (els.btnSave) els.btnSave.disabled = !hasDoc;
    if (els.btnExport) els.btnExport.disabled = !hasDoc;
    if (els.btnDelete) els.btnDelete.disabled = !hasDoc;
    if (!hasDoc) closeMenu();
  }

  function loadDocument(doc) {
    state.doc = doc;
    state.selectedId = doc.id;
    state.rev = 0;
    state.savedRev = 0;
    state.docEpoch += 1;
    state.saveFailed = false;
    state.checksSeq += 1;
    state.checksLoading = false;
    state.checksError = '';
    state.findings = [];
    state.lengthSeq += 1;
    state.lengthPages = null;
    state.lengthError = '';
    clearTimeout(state.lengthTimer);
    state.lengthTimer = null;
    clearTimeout(state.saveTimer);
    state.saveTimer = null;
    clearTimeout(state.checksTimer);
    state.checksTimer = null;
    ensureIds(doc);
    updateListEntryFromDoc(doc);
    try { localStorage.setItem(LS_KEY, doc.id); } catch (err) { /* storage can be blocked */ }
    renderEditor();
    renderPreview();
    updateControls();
    setStatus('saved');
    renderFindings();
    renderLength();
    resetAiForDocument();
    runChecks();
    runLength();
  }

  async function selectResume(id) {
    if (!id || selecting) return;
    if (state.doc && state.doc.id === id && state.rev <= state.savedRev) return;
    selecting = true;
    try {
      if (state.doc && state.rev > state.savedRev) {
        const ok = await ensureSaved();
        if (!ok) return;
      }
      const response = await fetch('/api/resumes/' + encodeURIComponent(id), { headers: { Accept: 'application/json' } });
      if (response.status === 404) {
        showToast('That resume no longer exists.', 'error');
        if (state.selectedId === id) {
          state.doc = null;
          state.selectedId = null;
          state.docEpoch += 1;
          renderEditor();
          renderPreview();
          renderFindings();
          resetAiForDocument();
          updateControls();
          setStatus('idle');
        }
        await refreshList();
        return;
      }
      if (!response.ok) throw new Error(await errorMessage(response));
      const doc = await response.json();
      loadDocument(doc);
    } catch (err) {
      showToast('Could not open resume: ' + err.message, 'error');
    } finally {
      selecting = false;
    }
  }

  async function newResume() {
    try {
      if (state.doc && state.rev > state.savedRev) {
        const ok = await ensureSaved();
        if (!ok) return;
      }
      const response = await fetch('/api/resumes', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ title: 'Untitled resume' }),
      });
      if (!response.ok) throw new Error(await errorMessage(response));
      const doc = await response.json();
      state.doc = null;
      state.selectedId = null;
      await refreshList();
      loadDocument(doc);
      const nameInput = els.editor.querySelector('[data-path="basics.name"]');
      if (nameInput) nameInput.focus();
    } catch (err) {
      showToast('Could not create a resume: ' + err.message, 'error');
    }
  }

  async function deleteResume() {
    if (!state.doc) return;
    const title = displayTitle({ title: state.doc.title, name: state.doc.basics && state.doc.basics.name });
    if (!window.confirm('Delete "' + title + '"? This removes it from this computer.')) return;
    clearTimeout(state.saveTimer);
    state.saveTimer = null;
    if (state.savePromise) {
      try { await state.savePromise; } catch (err) { /* ignore */ }
    }
    const id = state.doc.id;
    try {
      const response = await fetch('/api/resumes/' + encodeURIComponent(id), { method: 'DELETE' });
      if (!response.ok && response.status !== 404) throw new Error(await errorMessage(response));
      state.doc = null;
      state.selectedId = null;
      state.docEpoch += 1;
      state.rev = 0;
      state.savedRev = 0;
      state.findings = [];
      state.checksSeq += 1;
      clearTimeout(state.checksTimer);
      state.checksTimer = null;
      resetAiForDocument();
      try { localStorage.removeItem(LS_KEY); } catch (err) { /* ignore */ }
      await refreshList();
      if (state.list.length) await selectResume(state.list[0].id);
      else {
        renderEditor();
        renderPreview();
        renderFindings();
        updateControls();
        setStatus('idle');
      }
      showToast('Deleted "' + title + '".', 'info');
    } catch (err) {
      showToast('Could not delete: ' + err.message, 'error');
    }
  }

  async function importFile(file) {
    if (!file) return;
    try {
      if (state.doc && state.rev > state.savedRev) {
        const ok = await ensureSaved();
        if (!ok) return;
      }
      const bytes = await file.arrayBuffer();
      const response = await fetch('/api/import?filename=' + encodeURIComponent(file.name || 'import'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/octet-stream' },
        body: bytes,
      });
      if (!response.ok) throw new Error(await errorMessage(response));
      const doc = await response.json();
      state.doc = null;
      state.selectedId = null;
      await refreshList();
      loadDocument(doc);
      showToast('Imported ' + (file.name || 'file') + '.', 'info');
    } catch (err) {
      showToast('Could not import: ' + err.message, 'error');
    }
  }

  /* ---------------- export ---------------- */

  function closeMenu() {
    if (!els.exportMenu || !els.btnExport) return;
    els.exportMenu.hidden = true;
    els.btnExport.setAttribute('aria-expanded', 'false');
  }

  function toggleMenu() {
    if (!state.doc) return;
    const willOpen = els.exportMenu.hidden;
    els.exportMenu.hidden = !willOpen;
    els.btnExport.setAttribute('aria-expanded', willOpen ? 'true' : 'false');
  }

  const EXPORT_FORMATS = {
    pdf: { ext: 'pdf', mime: 'application/pdf', description: 'PDF document' },
    docx: {
      ext: 'docx',
      mime: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
      description: 'Word document',
    },
    md: { ext: 'md', mime: 'text/markdown', description: 'Markdown file' },
    txt: { ext: 'txt', mime: 'text/plain', description: 'Plain text file' },
    html: { ext: 'html', mime: 'text/html', description: 'Web page' },
    json: { ext: 'json', mime: 'application/json', description: 'ResumeHydra backup', suffix: 'resumehydra.json' },
    jsonresume: { ext: 'json', mime: 'application/json', description: 'JSON Resume file', suffix: 'jsonresume.json' },
  };
  let exportBusy = false;

  function sanitizeFilename(name) {
    const cleaned = String(name == null ? '' : name)
      .replace(/[\\/:*?"<>|\u0000-\u001f]/g, '-')
      .replace(/\s+/g, ' ')
      .trim()
      .replace(/^\.+/, '')
      .replace(/[. ]+$/, '');
    return cleaned;
  }

  function exportFilenameFromResponse(response, format) {
    const header = response.headers.get('Content-Disposition') || '';
    let name = '';
    let match = /filename\*\s*=\s*(?:UTF-8'')?("?)([^";]+)\1/i.exec(header);
    if (match) {
      try { name = decodeURIComponent(match[2].trim()); } catch (err) { name = match[2].trim(); }
    }
    if (!name) {
      match = /filename\s*=\s*(?:"([^"]*)"|([^;]+))/i.exec(header);
      if (match) name = (match[1] || match[2] || '').trim();
    }
    name = sanitizeFilename(name);
    if (name) return name;
    const basics = (state.doc && state.doc.basics) || {};
    const base = sanitizeFilename(nonEmpty(basics.name) || nonEmpty(state.doc && state.doc.title) || 'resume') || 'resume';
    const info = EXPORT_FORMATS[format] || {};
    const suffix = info.suffix || info.ext || 'dat';
    return base + '.' + suffix;
  }

  function exportSaveTypes(mime, ext, description) {
    const baseMime = String(mime || '').split(';')[0].trim();
    if (!baseMime) return undefined;
    const accept = {};
    accept[baseMime] = ['.' + (ext || 'dat')];
    return [{ description: description || 'Export file', accept: accept }];
  }

  async function saveExportBlob(blob, filename, mime, description, format) {
    const info = EXPORT_FORMATS[format] || {};
    const ext = info.ext || 'dat';
    if (typeof window.showSaveFilePicker === 'function') {
      let handle = null;
      try {
        handle = await window.showSaveFilePicker({
          suggestedName: filename,
          types: exportSaveTypes(mime, ext, description),
          excludeAcceptAllOption: false,
        });
      } catch (err) {
        if (err && err.name === 'AbortError') {
          showToast('Export cancelled.', 'info');
          return false;
        }
        // The picker is unavailable or blocked: use the download fallback below.
        handle = null;
      }
      if (handle) {
        let writable = null;
        try {
          writable = await handle.createWritable();
          await writable.write(blob);
          await writable.close();
        } catch (err) {
          if (writable && typeof writable.abort === 'function') {
            try { await writable.abort(); } catch (abortErr) { /* keep the write error */ }
          }
          throw new Error('Could not write the file: ' + (err && err.message ? err.message : 'unknown error'));
        }
        showToast('Saved "' + (handle.name || filename) + '".', 'info');
        return true;
      }
    }
    const url = URL.createObjectURL(blob);
    const link = el('a', {
      href: url,
      download: filename,
      hidden: true,
      'aria-hidden': 'true',
    });
    document.body.appendChild(link);
    link.click();
    link.remove();
    window.setTimeout(function () { URL.revokeObjectURL(url); }, 1000);
    showToast('Download started \u2014 check your browser\'s download folder.', 'info');
    return true;
  }

  async function exportResume(format) {
    closeMenu();
    if (!state.doc || !format || exportBusy) return;
    exportBusy = true;
    try {
      const ok = await ensureSaved();
      if (!ok) {
        showToast('Save failed, so export was stopped. Fix the save error first.', 'error');
        return;
      }
      const doc = state.doc;
      if (!doc) return;
      const url = '/api/resumes/' + encodeURIComponent(doc.id) + '/export?format=' + encodeURIComponent(format);
      let response;
      try {
        response = await fetch(url, { headers: { Accept: '*/*' } });
      } catch (err) {
        showToast('Could not export: ' + (err && err.message ? err.message : 'network error'), 'error');
        return;
      }
      if (!response.ok) {
        let message = 'Export failed (' + response.status + ')';
        try { message = await errorMessage(response); } catch (err) { /* keep default */ }
        showToast('Could not export: ' + message, 'error');
        return;
      }
      const warning = (response.headers.get('X-ResumeHydra-Warning') || '').trim();
      const bytes = await response.arrayBuffer();
      const responseType = response.headers.get('Content-Type') || '';
      const info = EXPORT_FORMATS[format] || {};
      const mime = responseType.split(';')[0].trim() || info.mime || 'application/octet-stream';
      const filename = exportFilenameFromResponse(response, format);
      const blob = new Blob([bytes], { type: responseType || mime });
      try {
        const saved = await saveExportBlob(blob, filename, mime, info.description, format);
        if (saved && warning) showToast(warning, 'warning');
      } catch (err) {
        showToast('Could not save the export: ' + (err && err.message ? err.message : 'unknown error'), 'error');
      }
    } finally {
      exportBusy = false;
    }
  }

  /* ---------------- AI assistant ---------------- */

  function aiProviderInfo(id) {
    const list = (state.ai.config && state.ai.config.providers) || [];
    return list.find(function (p) { return p && p.id === id; }) || null;
  }

  function updateAiControls() {
    if (els.aiAsk) {
      els.aiAsk.disabled = !state.doc || state.ai.asking;
      els.aiAsk.textContent = state.ai.asking ? 'Thinking\u2026' : 'Ask AI';
    }
    if (els.aiInstruction) els.aiInstruction.disabled = state.ai.asking;
    if (els.aiHideContact) els.aiHideContact.disabled = state.ai.asking;
  }

  function renderAiStatus() {
    if (!els.aiStatus) return;
    const cfg = state.ai.config;
    let text = '';
    if (state.ai.asking) text = 'Thinking\u2026 this can take up to a minute.';
    else if (state.ai.loading) text = 'Loading settings\u2026';
    else if (state.ai.loadError) text = 'Could not load AI settings.';
    else if (cfg && cfg.has_key) {
      const info = aiProviderInfo(cfg.provider);
      text = 'Ready: ' + (info ? info.label : cfg.provider) + ' \u00b7 ' + cfg.model;
    } else {
      text = 'Not connected. Add your own key in AI settings.';
    }
    els.aiStatus.textContent = text;
  }

  function clearAiResult() {
    state.ai.result = null;
    if (els.aiResult) {
      clear(els.aiResult);
      els.aiResult.hidden = true;
    }
  }

  function resetAiForDocument() {
    state.ai.seq += 1;
    state.ai.asking = false;
    clearAiResult();
    renderAiStatus();
    updateAiControls();
  }

  function applyAiProposal(result) {
    if (!result || !result.proposal || !state.doc) return;
    ensureIds(result.proposal);
    state.doc = result.proposal;
    state.rev += 1;
    state.checksSeq += 1;
    clearTimeout(state.checksTimer);
    state.checksTimer = null;
    clearAiResult();
    updateListEntryFromDoc(state.doc);
    renderEditor();
    renderPreview();
    scheduleChecks();
    scheduleLength();
    scheduleSave(200);
    setStatus('unsaved');
    renderAiStatus();
    updateAiControls();
    showToast('Applied the AI suggestion. Review it, then save or keep editing.', 'info');
  }

  function renderAiResult() {
    if (!els.aiResult) return;
    clear(els.aiResult);
    const result = state.ai.result;
    if (!result) {
      els.aiResult.hidden = true;
      return;
    }
    els.aiResult.hidden = false;
    if (result.error) {
      els.aiResult.appendChild(el('div', { class: 'ai-box ai-box-error' },
        el('p', { text: 'AI request failed: ' + result.error })
      ));
      els.aiResult.appendChild(el('div', { class: 'ai-result-actions' },
        el('button', { type: 'button', class: 'btn btn-tiny', text: 'Dismiss', onClick: clearAiResult })
      ));
      return;
    }
    if (result.stale) {
      els.aiResult.appendChild(el('p', { class: 'hint', text: result.reply }));
      els.aiResult.appendChild(el('div', { class: 'ai-result-actions' },
        el('button', { type: 'button', class: 'btn btn-tiny', text: 'Dismiss', onClick: clearAiResult })
      ));
      return;
    }
    const info = aiProviderInfo(result.provider);
    els.aiResult.appendChild(el('p', {
      class: 'ai-result-meta',
      text: 'Suggestion from ' + (info ? info.label : result.provider) + (result.model ? ' (' + result.model + ')' : ''),
    }));
    if (nonEmpty(result.reply)) els.aiResult.appendChild(el('p', { class: 'ai-reply', text: nonEmpty(result.reply) }));
    if (!result.proposal) {
      els.aiResult.appendChild(el('p', { class: 'hint', text: 'No resume changes were proposed.' }));
      els.aiResult.appendChild(el('div', { class: 'ai-result-actions' },
        el('button', { type: 'button', class: 'btn btn-tiny', text: 'Dismiss', onClick: clearAiResult })
      ));
      return;
    }
    if (result.changes.length) {
      const list = el('ul', { class: 'ai-changes' });
      result.changes.forEach(function (line) { list.appendChild(el('li', { text: line })); });
      els.aiResult.appendChild(el('div', { class: 'ai-block' },
        el('h3', { text: 'What changed' }),
        list
      ));
    }
    if (result.flags.length) {
      const flags = el('ul', { class: 'ai-flags' });
      result.flags.forEach(function (flag) {
        flags.appendChild(el('li', null,
          el('span', { class: 'ai-flag-msg', text: (flag && flag.message) || 'New fact' }),
          flag && flag.path ? el('span', { class: 'ai-flag-path', text: flag.path }) : null
        ));
      });
      const confirmBox = el('input', { type: 'checkbox', class: 'checkbox' });
      confirmBox.id = nextId('ai-confirm');
      const applyButton = el('button', {
        type: 'button',
        class: 'btn btn-primary',
        text: 'Apply changes',
        disabled: true,
      });
      confirmBox.addEventListener('change', function () {
        applyButton.disabled = !confirmBox.checked;
      });
      applyButton.addEventListener('click', function () {
        if (state.ai.result !== result) return;
        if (!confirmBox.checked) return;
        applyAiProposal(result);
      });
      els.aiResult.appendChild(el('div', { class: 'ai-box ai-box-warn' },
        el('h3', { text: 'Check these facts before you apply' }),
        el('p', { class: 'hint', text: 'The AI added or changed details that were not in your resume. Confirm each one is true, or discard the suggestion.' }),
        flags
      ));
      els.aiResult.appendChild(el('label', { class: 'check ai-check', for: confirmBox.id },
        confirmBox,
        el('span', { text: 'I checked these facts and they are true.' })
      ));
      els.aiResult.appendChild(el('div', { class: 'ai-result-actions' },
        applyButton,
        el('button', { type: 'button', class: 'btn btn-ghost', text: 'Discard', onClick: clearAiResult })
      ));
    } else {
      els.aiResult.appendChild(el('p', { class: 'hint', text: 'No new facts were detected. Nothing is saved until you apply.' }));
      els.aiResult.appendChild(el('div', { class: 'ai-result-actions' },
        el('button', {
          type: 'button',
          class: 'btn btn-primary',
          text: 'Apply changes',
          onClick: function () { if (state.ai.result === result) applyAiProposal(result); },
        }),
        el('button', { type: 'button', class: 'btn btn-ghost', text: 'Discard', onClick: clearAiResult })
      ));
    }
  }

  async function askAi() {
    if (!state.doc || state.ai.asking) return;
    if (!state.ai.config || !state.ai.config.has_key) {
      openAiDialog('Add your own API key to use the AI assistant.');
      return;
    }
    const instruction = nonEmpty(els.aiInstruction && els.aiInstruction.value);
    if (!instruction) {
      showToast('Tell the AI what to do first.', 'error');
      if (els.aiInstruction) els.aiInstruction.focus();
      return;
    }
    if (state.rev > state.savedRev) {
      const ok = await ensureSaved();
      if (!ok) {
        showToast('Save failed, so the AI request was stopped. Fix the save error first.', 'error');
        return;
      }
    }
    if (!state.doc) return;
    const epoch = state.docEpoch;
    const docId = state.doc.id;
    const payload = {
      resume: state.doc,
      instruction: instruction,
      hide_contact: !!(els.aiHideContact && els.aiHideContact.checked),
    };
    const seq = state.ai.seq + 1;
    state.ai.seq = seq;
    state.ai.asking = true;
    clearAiResult();
    renderAiStatus();
    updateAiControls();
    try {
      const response = await fetch('/api/ai/assist', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      });
      if (!response.ok) throw new Error(await errorMessage(response));
      const data = await response.json();
      if (seq !== state.ai.seq) return;
      if (epoch !== state.docEpoch || !state.doc || state.doc.id !== docId) {
        state.ai.result = {
          stale: true,
          reply: 'The resume changed while the AI was working. Ask again to get a fresh suggestion.',
        };
      } else {
        state.ai.result = {
          stale: false,
          docId: docId,
          reply: nonEmpty(data.reply),
          proposal: data.proposal && typeof data.proposal === 'object' ? data.proposal : null,
          changes: Array.isArray(data.changes) ? data.changes : [],
          flags: Array.isArray(data.flags) ? data.flags : [],
          provider: data.provider || '',
          model: data.model || '',
        };
      }
      renderAiResult();
    } catch (err) {
      if (seq !== state.ai.seq) return;
      state.ai.result = { stale: false, error: err.message || 'The request failed.' };
      renderAiResult();
    } finally {
      if (seq === state.ai.seq) {
        state.ai.asking = false;
        renderAiStatus();
        updateAiControls();
      }
    }
  }

  function fillAiProviders() {
    if (!els.aiProvider) return;
    const providers = (state.ai.config && state.ai.config.providers) || [];
    const current = els.aiProvider.value;
    clear(els.aiProvider);
    providers.forEach(function (p) {
      els.aiProvider.appendChild(el('option', { value: p.id, text: p.label }));
    });
    if (current && providers.some(function (p) { return p.id === current; })) els.aiProvider.value = current;
  }

  function aiKeyFor(provider) {
    const cfg = state.ai.config;
    return !!(cfg && cfg.has_key && cfg.provider === provider);
  }

  function syncAiDialogFields() {
    const provider = els.aiProvider ? els.aiProvider.value : '';
    const info = provider ? aiProviderInfo(provider) : null;
    if (els.aiModelHint) {
      els.aiModelHint.textContent = info ? 'Default: ' + info.default_model + '. You can type another model name from your provider.' : '';
    }
    if (els.aiKeyHint) els.aiKeyHint.textContent = info ? info.key_hint : '';
    if (els.aiKeyState) {
      els.aiKeyState.textContent = aiKeyFor(provider)
        ? 'A key is saved for this provider. Leave the key box empty to keep it.'
        : 'No key is saved for this provider yet.';
    }
    if (els.aiRemove) els.aiRemove.disabled = !(state.ai.config && state.ai.config.has_key);
  }

  function setAiDialogMessage(message, isError) {
    if (!els.aiDialogMsg) return;
    els.aiDialogMsg.textContent = message || '';
    els.aiDialogMsg.classList.toggle('is-error', !!isError);
  }

  async function refreshAiConfig() {
    state.ai.loading = true;
    state.ai.loadError = '';
    renderAiStatus();
    try {
      const response = await fetch('/api/ai/config', { headers: { Accept: 'application/json' } });
      if (!response.ok) throw new Error(await errorMessage(response));
      const cfg = await response.json();
      state.ai.config = cfg;
      fillAiProviders();
      syncAiDialogFields();
    } catch (err) {
      state.ai.config = null;
      state.ai.loadError = err.message || 'Could not load AI settings.';
    } finally {
      state.ai.loading = false;
      renderAiStatus();
    }
  }

  function openAiDialog(message) {
    if (!els.aiDialog) return;
    fillAiProviders();
    const cfg = state.ai.config;
    const providers = (cfg && cfg.providers) || [];
    if (cfg) {
      if (els.aiProvider) {
        els.aiProvider.value = providers.some(function (p) { return p.id === cfg.provider; }) ? cfg.provider : (providers[0] ? providers[0].id : '');
      }
      if (els.aiModel) els.aiModel.value = cfg.model || '';
    }
    if (els.aiKey) els.aiKey.value = '';
    syncAiDialogFields();
    setAiDialogMessage(message || (state.ai.loadError ? 'Could not load AI settings: ' + state.ai.loadError : ''), !!state.ai.loadError);
    if (!els.aiDialog.open) {
      try { els.aiDialog.showModal(); } catch (err) { els.aiDialog.setAttribute('open', ''); }
    }
    if (els.aiKey) els.aiKey.focus();
  }

  function closeAiDialog() {
    if (!els.aiDialog || !els.aiDialog.open) return;
    if (typeof els.aiDialog.close === 'function') els.aiDialog.close();
    else els.aiDialog.removeAttribute('open');
  }

  async function saveAiSettings() {
    if (!els.aiProvider) return;
    const provider = els.aiProvider.value;
    const model = nonEmpty(els.aiModel && els.aiModel.value);
    const key = nonEmpty(els.aiKey && els.aiKey.value);
    setAiDialogMessage('Saving\u2026', false);
    try {
      const response = await fetch('/api/ai/config', {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ provider: provider, model: model, api_key: key || null }),
      });
      if (!response.ok) throw new Error(await errorMessage(response));
      const cfg = await response.json();
      state.ai.config = cfg;
      state.ai.loadError = '';
      fillAiProviders();
      if (els.aiProvider) els.aiProvider.value = cfg.provider;
      if (els.aiModel) els.aiModel.value = cfg.model;
      if (els.aiKey) els.aiKey.value = '';
      syncAiDialogFields();
      renderAiStatus();
      updateAiControls();
      setAiDialogMessage('Saved. The AI assistant is ready.', false);
    } catch (err) {
      setAiDialogMessage(err.message || 'Could not save the AI settings.', true);
    }
  }

  async function removeAiKey() {
    if (!window.confirm('Remove the saved AI key and settings from this computer?')) return;
    setAiDialogMessage('Removing\u2026', false);
    try {
      const response = await fetch('/api/ai/config', { method: 'DELETE' });
      if (!response.ok) throw new Error(await errorMessage(response));
      const cfg = await response.json();
      state.ai.config = cfg;
      state.ai.loadError = '';
      fillAiProviders();
      if (els.aiProvider) els.aiProvider.value = cfg.provider;
      if (els.aiModel) els.aiModel.value = cfg.model;
      if (els.aiKey) els.aiKey.value = '';
      syncAiDialogFields();
      renderAiStatus();
      updateAiControls();
      setAiDialogMessage('Removed the saved key from this computer.', false);
    } catch (err) {
      setAiDialogMessage(err.message || 'Could not remove the key.', true);
    }
  }

  function onAiProviderChange() {
    const info = aiProviderInfo(els.aiProvider && els.aiProvider.value);
    if (info && els.aiModel) els.aiModel.value = info.default_model;
    if (els.aiKey) els.aiKey.value = '';
    syncAiDialogFields();
    setAiDialogMessage('', false);
  }

  /* ---------------- events ---------------- */

  function bindEvents() {
    if (els.btnGuide) els.btnGuide.addEventListener('click', openGuide);
    if (els.guideClose) els.guideClose.addEventListener('click', closeGuide);
    if (els.guideDialog) {
      els.guideDialog.addEventListener('click', function (event) {
        if (event.target === els.guideDialog) closeGuide();
      });
    }
    if (els.btnAiSettings) els.btnAiSettings.addEventListener('click', function () { openAiDialog(); });
    if (els.aiAsk) els.aiAsk.addEventListener('click', askAi);
    if (els.aiDialogClose) els.aiDialogClose.addEventListener('click', closeAiDialog);
    if (els.aiSave) els.aiSave.addEventListener('click', saveAiSettings);
    if (els.aiRemove) els.aiRemove.addEventListener('click', removeAiKey);
    if (els.aiProvider) els.aiProvider.addEventListener('change', onAiProviderChange);
    if (els.aiChips) {
      els.aiChips.addEventListener('click', function (event) {
        const target = event.target && event.target.closest ? event.target.closest('[data-prompt]') : null;
        if (!target || !els.aiInstruction) return;
        els.aiInstruction.value = target.getAttribute('data-prompt') || '';
        els.aiInstruction.focus();
      });
    }
    if (els.aiDialog) {
      els.aiDialog.addEventListener('click', function (event) {
        if (event.target === els.aiDialog) closeAiDialog();
      });
    }
    if (els.aiInstruction) {
      els.aiInstruction.addEventListener('keydown', function (event) {
        if ((event.ctrlKey || event.metaKey) && event.key === 'Enter') {
          event.preventDefault();
          askAi();
        }
      });
    }
    els.btnNew.addEventListener('click', newResume);
    els.btnImport.addEventListener('click', function () { els.fileInput.click(); });
    els.fileInput.addEventListener('change', function () {
      const file = els.fileInput.files && els.fileInput.files[0];
      els.fileInput.value = '';
      if (file) importFile(file);
    });
    els.btnSave.addEventListener('click', function () { if (state.doc) ensureSaved(); });
    els.btnDelete.addEventListener('click', deleteResume);
    els.btnExport.addEventListener('click', function (event) {
      event.stopPropagation();
      toggleMenu();
    });
    els.exportMenu.addEventListener('click', function (event) {
      const target = event.target && event.target.closest ? event.target.closest('[data-format]') : null;
      if (target) exportResume(target.getAttribute('data-format'));
    });
    document.addEventListener('click', function (event) {
      if (!els.exportMenu || els.exportMenu.hidden) return;
      if (els.exportWrap && els.exportWrap.contains(event.target)) return;
      closeMenu();
    });
    document.addEventListener('keydown', function (event) {
      if (event.key === 'Escape') {
        closeMenu();
        return;
      }
      if ((event.ctrlKey || event.metaKey) && !event.altKey && (event.key === 's' || event.key === 'S')) {
        event.preventDefault();
        if (state.doc) ensureSaved();
      }
    });
    window.addEventListener('beforeunload', function (event) {
      if (state.doc && state.rev > state.savedRev) {
        event.preventDefault();
        event.returnValue = '';
      }
    });
    document.addEventListener('visibilitychange', function () {
      if (document.visibilityState === 'hidden' && state.doc && state.rev > state.savedRev) {
        ensureSaved();
      }
    });
  }

  async function boot() {
    try {
      const response = await fetch('/api/info', { headers: { Accept: 'application/json' } });
      if (response.ok) {
        state.info = await response.json();
        if (state.info && state.info.version) {
          if (els.version) els.version.textContent = 'v' + state.info.version;
          document.title = 'ResumeHydra ' + state.info.version;
        }
      }
    } catch (err) {
      showToast('Could not reach the local ResumeHydra server.', 'error');
    }

    try {
      await refreshList();
    } catch (err) {
      showToast('Could not load your resumes: ' + err.message, 'error');
    }

    await refreshAiConfig();

    let lastId = null;
    try { lastId = localStorage.getItem(LS_KEY); } catch (err) { /* ignore */ }
    const remembered = lastId ? state.list.find(function (item) { return item.id === lastId; }) : null;
    const pick = remembered || state.list[0] || null;

    if (pick) {
      await selectResume(pick.id);
      if (!state.doc) {
        renderEditor();
        renderPreview();
        renderFindings();
        updateControls();
        setStatus('idle');
      }
    } else {
      renderEditor();
      renderPreview();
      renderFindings();
      updateControls();
      setStatus('idle');
    }
  }

  function init() {
    els.version = document.getElementById('app-version');
    els.status = document.getElementById('save-status');
    els.btnNew = document.getElementById('btn-new');
    els.btnImport = document.getElementById('btn-import');
    els.fileInput = document.getElementById('file-import');
    els.btnSave = document.getElementById('btn-save');
    els.btnExport = document.getElementById('btn-export');
    els.exportWrap = document.getElementById('export-wrap');
    els.exportMenu = document.getElementById('export-menu');
    els.btnDelete = document.getElementById('btn-delete');
    els.resumeList = document.getElementById('resume-list');
    els.resumeCount = document.getElementById('resume-count');
    els.editor = document.getElementById('editor');
    els.paper = document.getElementById('paper');
    els.checksStatus = document.getElementById('checks-status');
    els.findings = document.getElementById('findings');
    els.toasts = document.getElementById('toasts');
    els.btnGuide = document.getElementById('btn-guide');
    els.guideDialog = document.getElementById('guide-dialog');
    els.guideClose = document.getElementById('guide-close');
    els.lengthPages = document.getElementById('length-pages');
    els.lengthTip = document.getElementById('length-tip');
    els.btnAiSettings = document.getElementById('btn-ai-settings');
    els.aiStatus = document.getElementById('ai-status');
    els.aiInstruction = document.getElementById('ai-instruction');
    els.aiChips = document.getElementById('ai-chips');
    els.aiHideContact = document.getElementById('ai-hide-contact');
    els.aiAsk = document.getElementById('ai-ask');
    els.aiResult = document.getElementById('ai-result');
    els.aiDialog = document.getElementById('ai-dialog');
    els.aiDialogClose = document.getElementById('ai-dialog-close');
    els.aiProvider = document.getElementById('ai-provider');
    els.aiModel = document.getElementById('ai-model');
    els.aiModelHint = document.getElementById('ai-model-hint');
    els.aiKey = document.getElementById('ai-key');
    els.aiKeyHint = document.getElementById('ai-key-hint');
    els.aiKeyState = document.getElementById('ai-key-state');
    els.aiSave = document.getElementById('ai-save');
    els.aiRemove = document.getElementById('ai-remove');
    els.aiDialogMsg = document.getElementById('ai-dialog-msg');

    if (!els.editor || !els.paper) return;
    bindEvents();
    updateControls();
    updateAiControls();
    renderAiStatus();
    renderLength();
    setStatus('idle');
    boot();
  }

  document.addEventListener('DOMContentLoaded', init);
})();
