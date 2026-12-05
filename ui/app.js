// Saymuse's settings, onboarding and tutorial window. Plain JS, no build step.
// Outside Tauri (opened in a browser) it runs on demo data so the layout can be checked.

const TAURI = window.__TAURI__;
const invoke = TAURI ? TAURI.core.invoke : demoInvoke;
const listen = TAURI ? TAURI.event.listen : () => {};

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

let state = null;
let ollama = { running: false, models: [] };
let pull = null; // { model, progress, status }

// ───────────── State ─────────────

async function refresh() {
  state = await invoke('get_state');
  render();
}

async function save() {
  await invoke('save_settings', { settings: state.settings });
  state = await invoke('get_state');
  renderStatus();
  $$('.hk').forEach(k => (k.textContent = state.hotkeyLabel));
}

function osKey() {
  if (state.platform === 'windows') return 'windows';
  if (state.platform === 'linux') return state.wayland ? 'linux-wayland' : 'linux-x11';
  return state.platform;
}

function render() {
  const os = osKey();
  $$('[data-os]').forEach(el => {
    const want = el.dataset.os;
    el.hidden = !(want === os || (want === 'linux' && os.startsWith('linux')) || (os === 'macos' && want === 'windows'));
  });
  $$('.hk').forEach(k => (k.textContent = state.hotkeyLabel));
  $('#version').textContent = state.version;
  renderStatus();
  renderGeneral();
  renderModels();
  renderCleanup();
  renderTones();
  renderDictionary();
  renderHistory();
  renderTutorials();
  renderLimits();
  renderWayland();
}

function renderStatus() {
  const s = state.modelStatus;
  const ready = s.state === 'ready';
  $('#status-dot').classList.toggle('ok', ready);
  $('#status-text').textContent = ready ? `Ready – hold ${state.hotkeyLabel}` : state.modelStatusLabel;
  const err = $('#last-error');
  err.hidden = !state.lastError;
  err.textContent = state.lastError || '';
  for (const [label, bar, retry] of [['#model-label', '#model-progress', '#model-retry'], ['#ob-model-label', '#ob-model-progress', '#ob-model-retry']]) {
    $(label).textContent = ready ? `${modelName()} is ready.` : state.modelStatusLabel;
    const p = $(bar);
    p.hidden = !(s.state === 'downloading' || s.state === 'loading') && bar === '#model-progress';
    p.classList.toggle('indeterminate', s.state === 'loading');
    p.firstElementChild.style.width = s.state === 'downloading' ? `${Math.round(s.progress * 100)}%` : ready ? '100%' : '0';
    $(retry).hidden = s.state !== 'failed';
  }
}

function modelName() {
  return state.models.find(m => m.id === state.settings.model)?.name.replace(/ \(.*\)/, '') + ' model';
}

// ───────────── General ─────────────

function renderGeneral() {
  const sel = $('#hotkey-select');
  sel.innerHTML = state.hotkeys.map(h => `<option value="${h.id}">${esc(h.label)}</option>`).join('');
  $$('[data-setting]').forEach(el => {
    const v = state.settings[el.dataset.setting];
    if (el.type === 'checkbox') el.checked = !!v; else el.value = v;
  });
  $('#launch-at-login').checked = state.launchAtLogin;
  $('#key-backend').textContent = { evdev: '/dev/input', x11: 'X11', hook: 'keyboard hook' }[state.keyBackend] || '–';
}

document.addEventListener('change', async e => {
  const el = e.target;
  if (el.dataset.setting) {
    state.settings[el.dataset.setting] = el.type === 'checkbox' ? el.checked : el.value;
    await save();
  }
});

$('#launch-at-login').addEventListener('change', async e => {
  try { state.launchAtLogin = await invoke('set_launch_at_login', { enabled: e.target.checked }); }
  catch (err) { alert(`Couldn't change this: ${err}`); }
  e.target.checked = state.launchAtLogin;
});

// ───────────── Speech model ─────────────

function renderModels() {
  $('#model-choices').innerHTML = state.models.map(m => `
    <label class="choice ${m.id === state.settings.model ? 'selected' : ''}">
      <input type="radio" name="model" value="${m.id}" ${m.id === state.settings.model ? 'checked' : ''}>
      <div><b>${esc(m.name)} <span class="badge">${esc(m.size)}</span>${m.downloaded ? '<span class="badge ok">downloaded</span>' : ''}</b>
      <span class="small muted">ggml-${esc(m.id)}.bin</span></div>
    </label>`).join('');
  $$('#model-choices input').forEach(r => r.addEventListener('change', async () => {
    state.settings.model = r.value;
    await save();
    renderModels();
  }));
}
for (const id of ['#model-retry', '#ob-model-retry']) $(id).addEventListener('click', () => invoke('retry_model'));

// ───────────── Polish (cleanup) ─────────────

const PROVIDERS = [
  { id: 'off', title: 'Off', note: 'Only the instant filler removal. Fastest.' },
  { id: 'local', title: 'On this computer (Ollama)', note: 'Free, private and offline. Needs Ollama and a ~2 GB model.' },
  { id: 'claude', title: 'Claude API', note: 'Best quality. Sends the transcript text (never audio) to Anthropic. Billed per use to your API account.' },
  { id: 'gemini', title: 'Gemini API', note: 'Free tier available. Sends the transcript text (never audio) to Google.' },
];

function renderCleanup() {
  const p = state.settings.cleanupProvider;
  $$('[data-provider-choices]').forEach(box => {
    box.innerHTML = PROVIDERS.map(x => `
      <label class="choice ${x.id === p ? 'selected' : ''}">
        <input type="radio" name="provider-${box.closest('[data-step], section')?.dataset.step || 's'}" value="${x.id}" ${x.id === p ? 'checked' : ''}>
        <div><b>${esc(x.title)}</b><span class="small muted">${esc(x.note)}</span></div>
      </label>`).join('');
    $$('input', box).forEach(r => r.addEventListener('change', async () => {
      state.settings.cleanupProvider = r.value;
      await save();
      renderCleanup();
    }));
  });
  $$('[data-cleanup-panels]').forEach(box => {
    if (p === 'local') box.innerHTML = ollamaPanel();
    else if (p === 'claude') box.innerHTML = claudePanel();
    else if (p === 'gemini') box.innerHTML = geminiPanel();
    else box.innerHTML = '';
  });
  bindCleanupPanels();
}

function ollamaPanel() {
  const model = state.settings.ollamaModel;
  const installed = ollama.models.some(m => m === model || m === `${model}:latest`);
  const pulling = pull && pull.model === model && pull.status !== 'success' && pull.status !== 'error';
  return `<div class="card">
    <div class="row"><div class="label">Ollama ${ollama.running ? '<span class="badge ok">running</span>' : '<span class="badge bad">not running</span>'}
      <small>${ollama.running ? 'Saymuse talks to it at 127.0.0.1:11434.' : 'Install Ollama, start it, then come back. Dictation works without it in the meantime.'}</small></div>
      ${ollama.running ? '<button data-act="ollama-refresh">Check again</button>' : '<button class="primary" data-open="ollama">Get Ollama</button> <button data-act="ollama-refresh">Check again</button>'}</div>
    <div class="row"><div class="label">Model<small>${esc(state.ollamaModels.find(m => m.id === model)?.note || '')}</small></div>
      <select data-act="ollama-model">${state.ollamaModels.map(m => `<option value="${m.id}" ${m.id === model ? 'selected' : ''}>${esc(m.name)} · ${esc(m.size)}</option>`).join('')}</select></div>
    ${ollama.running ? `<div class="row"><div class="label">${installed ? `<span class="badge ok">downloaded</span>` : 'Not downloaded yet'}
      ${pulling ? `<div class="progress ${pull.progress < 0 ? 'indeterminate' : ''}"><div style="width:${Math.max(0, pull.progress) * 100}%"></div></div><small>${esc(pull.status)}</small>` : ''}
      ${pull?.status === 'error' && pull.model === model ? `<small class="bad-text">${esc(pull.error)}</small>` : ''}</div>
      ${installed || pulling ? '' : `<button class="primary" data-act="ollama-pull">Download ${esc(model)}</button>`}</div>` : ''}
  </div>`;
}

function claudePanel() {
  return `<div class="card">
    <div class="row"><div class="label">API key ${state.hasApiKey ? '<span class="badge ok">saved</span>' : '<span class="badge warn">none</span>'}
      <small>Kept in ${state.platform === 'windows' ? 'Windows Credential Manager' : 'your keyring (Secret Service)'}, never in a file. Get one at <span class="link" data-open="anthropic-console">console.anthropic.com</span>. A Claude Pro plan doesn't include API use.</small></div></div>
    <div class="row"><input type="password" placeholder="sk-ant-…" style="flex:1" data-act="api-key" autocomplete="off">
      <button class="primary" data-act="api-save">Save</button>
      ${state.hasApiKey ? '<button data-act="api-remove">Remove</button>' : ''}</div>
  </div>`;
}

function geminiPanel() {
  return `<div class="notice"><b>On Google's free tier, Google may use the text you send to improve its products, and human reviewers may read it.</b> Don't use the free tier for anything private. With billing turned on in AI Studio, Google doesn't use it to improve its products.</div>
  <div class="card">
    <div class="row"><div class="label">API key ${state.hasGeminiKey ? '<span class="badge ok">saved</span>' : '<span class="badge warn">none</span>'}
      <small>Kept in ${state.platform === 'windows' ? 'Windows Credential Manager' : 'your keyring (Secret Service)'}, never in a file. Get one at <span class="link" data-open="google-ai-studio">aistudio.google.com</span>.</small></div></div>
    <div class="row"><input type="password" placeholder="AIza…" style="flex:1" data-act="gemini-key" autocomplete="off">
      <button class="primary" data-act="gemini-save">Save</button>
      ${state.hasGeminiKey ? '<button data-act="gemini-remove">Remove</button>' : ''}</div>
    <div class="row"><div class="label">Model<small>The default is free and fast. You can enter another Gemini model ID.</small></div>
      <input type="text" style="flex:1" data-act="gemini-model" value="${esc(state.settings.geminiModel)}" autocomplete="off" spellcheck="false"></div>
  </div>`;
}

function bindCleanupPanels() {
  $$('[data-act="ollama-refresh"]').forEach(b => b.onclick = checkOllama);
  $$('[data-act="ollama-model"]').forEach(s => s.onchange = async () => { state.settings.ollamaModel = s.value; await save(); renderCleanup(); });
  $$('[data-act="ollama-pull"]').forEach(b => b.onclick = () => {
    pull = { model: state.settings.ollamaModel, progress: -1, status: 'starting' };
    invoke('ollama_pull', { model: state.settings.ollamaModel });
    renderCleanup();
  });
  $$('[data-act="api-save"]').forEach(b => b.onclick = async () => {
    const input = b.parentElement.querySelector('[data-act="api-key"]');
    try { state.hasApiKey = await invoke('set_api_key', { key: input.value }); input.value = ''; }
    catch (err) { alert(err); }
    renderCleanup();
  });
  $$('[data-act="api-remove"]').forEach(b => b.onclick = async () => {
    state.hasApiKey = await invoke('set_api_key', { key: null });
    renderCleanup();
  });
  $$('[data-act="gemini-save"]').forEach(b => b.onclick = async () => {
    const input = b.parentElement.querySelector('[data-act="gemini-key"]');
    try { state.hasGeminiKey = await invoke('set_gemini_api_key', { key: input.value }); input.value = ''; }
    catch (err) { alert(err); }
    renderCleanup();
  });
  $$('[data-act="gemini-remove"]').forEach(b => b.onclick = async () => {
    state.hasGeminiKey = await invoke('set_gemini_api_key', { key: null });
    renderCleanup();
  });
  $$('[data-act="gemini-model"]').forEach(s => s.onchange = async () => { state.settings.geminiModel = s.value; await save(); renderCleanup(); });
}

async function checkOllama() {
  ollama = await invoke('ollama_status');
  renderCleanup();
}

listen('ollama-pull', e => {
  pull = e.payload;
  if (pull.status === 'success') checkOllama(); else renderCleanup();
});

// ───────────── Style ─────────────

const CATEGORIES = [
  ['messaging', 'Messages & chat', 'Slack, WhatsApp, Discord, Teams, Telegram, Signal'],
  ['email', 'Email', 'Outlook, Thunderbird, Gmail in a browser'],
  ['documents', 'Documents & notes', 'Word, Notepad, Notion, Obsidian, LibreOffice, Google Docs'],
  ['code', 'Code & terminal', 'VS Code, Cursor, JetBrains, terminals'],
  ['other', 'Everything else', 'Any app not listed above'],
];
const TONES = [
  ['formal', 'Formal', 'Hey, are you free for lunch tomorrow? Let\'s do 12 if that works.'],
  ['casual', 'Casual', 'Hey, are you free for lunch tomorrow? Let\'s do 12 if that works'],
  ['veryCasual', 'Very casual', 'hey, are you free for lunch tomorrow? let\'s do 12 if that works'],
];

function renderTones() {
  $('#tones').innerHTML = CATEGORIES.map(([id, title, examples]) => {
    const tone = state.settings.tones[id] || 'formal';
    return `<div class="row"><div class="label">${title}<small>${examples}</small><small><i>“${esc(TONES.find(t => t[0] === tone)[2])}”</i></small></div>
      <select data-tone="${id}">${TONES.map(([t, name]) => `<option value="${t}" ${t === tone ? 'selected' : ''}>${name}</option>`).join('')}</select></div>`;
  }).join('');
  $$('[data-tone]').forEach(s => s.onchange = async () => { state.settings.tones[s.dataset.tone] = s.value; await save(); renderTones(); });
}

// ───────────── Dictionary ─────────────

function renderDictionary() {
  const p = state.settings.personal;
  $('#vocab tbody').innerHTML = p.vocabulary.map((v, i) => `<tr>
    <td><input type="text" data-vocab="${i}" data-field="word" value="${esc(v.word)}" placeholder="Kathryn"></td>
    <td><input type="text" data-vocab="${i}" data-field="misheard" value="${esc(v.misheard.join(', '))}" placeholder="Catherine, Katherine"></td>
    <td class="x"><button class="icon-btn" data-vocab-del="${i}" title="Remove">✕</button></td></tr>`).join('')
    || '<tr><td colspan="3" class="muted small">No words yet.</td></tr>';
  $('#snippets tbody').innerHTML = p.snippets.map((s, i) => `<tr>
    <td><input type="text" data-snip="${i}" data-field="trigger" value="${esc(s.trigger)}" placeholder="my address"></td>
    <td><textarea rows="2" data-snip="${i}" data-field="expansion" placeholder="221B Baker Street, London">${esc(s.expansion)}</textarea></td>
    <td class="x"><button class="icon-btn" data-snip-del="${i}" title="Remove">✕</button></td></tr>`).join('')
    || '<tr><td colspan="3" class="muted small">No snippets yet.</td></tr>';
  $$('[data-vocab]').forEach(el => el.onchange = e => {
    e.stopPropagation();
    const entry = p.vocabulary[el.dataset.vocab];
    if (el.dataset.field === 'word') entry.word = el.value.trim();
    else entry.misheard = el.value.split(',').map(s => s.trim()).filter(Boolean);
    save();
  });
  $$('[data-snip]').forEach(el => el.onchange = e => { e.stopPropagation(); p.snippets[el.dataset.snip][el.dataset.field] = el.value; save(); });
  $$('[data-vocab-del]').forEach(b => b.onclick = () => { p.vocabulary.splice(b.dataset.vocabDel, 1); save().then(renderDictionary); });
  $$('[data-snip-del]').forEach(b => b.onclick = () => { p.snippets.splice(b.dataset.snipDel, 1); save().then(renderDictionary); });
}
$('#vocab-add').onclick = () => { state.settings.personal.vocabulary.push({ word: '', misheard: [] }); renderDictionary(); $$('#vocab [data-field="word"]').pop()?.focus(); };
$('#snippet-add').onclick = () => { state.settings.personal.snippets.push({ trigger: '', expansion: '' }); renderDictionary(); $$('#snippets [data-field="trigger"]').pop()?.focus(); };

// ───────────── History ─────────────

function renderHistory() {
  const h = state.history;
  $('#history').innerHTML = h.length ? h.map((r, i) => `<div class="history-item">
      <div class="meta"><span>${new Date(r.date * 1000).toLocaleString()}</span>${r.appName ? `<span>${esc(r.appName)}</span>` : ''}
        ${r.cleaned ? '<span class="badge">polished</span>' : ''}<button data-copy="${i}">Copy</button></div>
      <div class="text">${esc(r.finalText)}</div>
      ${r.rawText !== r.finalText ? `<div class="raw">Heard: ${esc(r.rawText)}</div>` : ''}
    </div>`).join('')
    : `<p class="muted">Nothing yet. ${state.settings.keepHistory ? `Hold ${esc(state.hotkeyLabel)} and talk.` : 'History is turned off in General.'}</p>`;
  $$('[data-copy]').forEach(b => b.onclick = async () => {
    await invoke('copy_text', { text: state.history[b.dataset.copy].finalText });
    b.textContent = 'Copied';
    setTimeout(() => (b.textContent = 'Copy'), 1200);
  });
}
$('#history-clear').onclick = async () => { await invoke('clear_history'); await refresh(); };

// ───────────── Tutorial ("try it") ─────────────

const tutorial = { held: false, handsFree: false };

function renderTutorials() {
  const k = `<kbd>${esc(state.hotkeyLabel)}</kbd>`;
  $$('[data-tutorial]').forEach(box => {
    box.innerHTML = `
      <h2>Try it</h2>
      <p>Click in the box below, then follow the steps. Your words will appear here, exactly as they would in any other app.</p>
      ${state.modelStatus.state !== 'ready' ? `<div class="notice">${esc(state.modelStatusLabel)} Saymuse will be ready to try in a moment.</div>` : ''}
      <textarea class="try-area" placeholder="Your dictation lands here…"></textarea>
      <div class="card" style="margin-top:12px">
        <div class="check ${tutorial.held ? 'ok' : ''}"><span class="tick">✓</span><div><b>Hold ${k}, say “Hello from Saymuse”, and let go.</b>
          <div class="small muted">Keep holding while you talk. The pill at the bottom of the screen shows it's listening.</div></div></div>
        <div class="check ${tutorial.handsFree ? 'ok' : ''}"><span class="tick">✓</span><div><b>Double-tap ${k} to talk hands-free. Tap it once more to finish.</b>
          <div class="small muted">Handy for longer thoughts: no need to keep the key down.</div></div></div>
        <div class="check"><span class="tick">i</span><div><b>Changed your mind? Press <kbd>Esc</kbd> while it's listening.</b>
          <div class="small muted">Pressing any other key while holding ${k} cancels too, so shortcuts like ${k}+<kbd>C</kbd> still work.</div></div></div>
        <div class="check"><span class="tick">i</span><div><b>Lists: say “First…, second…, third…”.</b>
          <div class="small muted">Saymuse types them as bullet points, ready for Slack, Notion or an email.</div></div></div>
      </div>
      <p class="small muted">Saymuse lives in the ${state.platform === 'windows' ? 'system tray (bottom-right, maybe under the ^ arrow)' : 'system tray / top bar'}. Open this guide again from its menu: <b>How to use Saymuse</b>.</p>`;
  });
}

listen('dictation', e => {
  if (e.payload.handsFree) tutorial.handsFree = true; else tutorial.held = true;
  renderTutorials();
  refresh();
});

// ───────────── Limits per OS ─────────────

function renderLimits() {
  const os = osKey();
  const items = {
    windows: [
      'Works in any app that accepts <kbd>Ctrl</kbd>+<kbd>V</kbd>. Apps running as administrator can\'t receive it unless Saymuse runs as administrator too.',
      'Microphone access is controlled in Settings › Privacy &amp; security › Microphone ("Let desktop apps access your microphone").',
      'Your clipboard is put back after each dictation (text and images; other formats such as copied files are not restored).',
    ],
    'linux-x11': [
      'X11: the dictation key and pasting work everywhere. Terminals get <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd>.',
      'The tray icon needs an AppIndicator/StatusNotifier host (built into KDE, Ubuntu; on stock GNOME install the "AppIndicator" extension).',
    ],
    'linux-wayland': [
      `Wayland: the dictation key needs read access to /dev/input (the <code>input</code> group). Now: <b>${state.keyBackend === 'evdev' ? 'working' : 'not available, so the key only works while an X11 app has focus'}</b>.`,
      `Typing needs <code>wtype</code> (wlroots) or <code>ydotool</code>. Found: <b>${[state.pasteTools.wtype && 'wtype', state.pasteTools.ydotool && 'ydotool'].filter(Boolean).join(', ') || 'neither, so Saymuse copies the text and you press Ctrl+V'}</b>.`,
      'Per-app style can only see X11 (XWayland) windows; native Wayland apps use the "Everything else" style.',
      'The tray icon needs an AppIndicator/StatusNotifier host (on stock GNOME install the "AppIndicator" extension).',
    ],
  }[os] || ['This platform is not a target for this build; use the Mac app instead.'];
  $('#limits').innerHTML = `<ul style="margin:0;padding-left:18px">${items.map(i => `<li style="margin:4px 0">${i}</li>`).join('')}</ul>`;
}

function renderWayland() {
  if (osKey() !== 'linux-wayland') return;
  const keysOk = state.keyBackend === 'evdev';
  const pasteOk = state.pasteTools.wtype || state.pasteTools.ydotool;
  const set = (id, ok) => {
    const el = $(id);
    el.classList.toggle('ok', ok); el.classList.toggle('bad', !ok);
    $('.ok-text', el).hidden = !ok; $('.bad-text', el).hidden = ok;
    $('.tick', el).textContent = ok ? '✓' : '!';
  };
  set('#wl-keys', keysOk);
  $('#wl-paste-ok').textContent = `Found ${state.pasteTools.wtype ? 'wtype' : 'ydotool'}.`;
  set('#wl-paste', !!pasteOk);
}

// ───────────── Navigation ─────────────

const OB_STEPS = ['welcome', 'mic', 'typing', 'model', 'cleanup', 'try'];
let obIndex = 0;

function showOnboarding(step = 0) {
  $('#app').hidden = true;
  $('#onboarding').hidden = false;
  obIndex = step;
  $$('.ob-step').forEach(s => (s.hidden = s.dataset.step !== OB_STEPS[obIndex]));
  $('#ob-steps').innerHTML = OB_STEPS.map((_, i) => `<i class="${i <= obIndex ? 'done' : ''}"></i>`).join('');
  $('#ob-back').style.visibility = obIndex === 0 ? 'hidden' : 'visible';
  $('#ob-next').textContent = obIndex === OB_STEPS.length - 1 ? 'Done' : obIndex === 0 ? 'Get started' : 'Next';
  if (OB_STEPS[obIndex] === 'cleanup') checkOllama();
  if (OB_STEPS[obIndex] === 'try') setTimeout(() => $('.ob-step[data-step="try"] .try-area')?.focus(), 50);
}

$('#ob-back').onclick = () => showOnboarding(Math.max(0, obIndex - 1));
$('#ob-next').onclick = async () => {
  if (obIndex < OB_STEPS.length - 1) return showOnboarding(obIndex + 1);
  await invoke('complete_onboarding');
  state.settings.onboardingComplete = true;
  showSection('general');
};

function showSection(name) {
  if (name === 'onboarding') return showOnboarding(0);
  if (name === 'settings') name = 'general';
  $('#onboarding').hidden = true;
  $('#app').hidden = false;
  $$('[data-section]').forEach(s => (s.hidden = s.dataset.section !== name));
  $$('[data-nav]').forEach(b => b.classList.toggle('active', b.dataset.nav === name));
  if (name === 'cleanup') checkOllama();
  if (name === 'history') refresh();
  if (name === 'tutorial') setTimeout(() => $('[data-section="tutorial"] .try-area')?.focus(), 50);
}
$$('[data-nav]').forEach(b => b.addEventListener('click', () => showSection(b.dataset.nav)));

document.addEventListener('click', e => {
  const target = e.target.closest('[data-open]');
  if (target) invoke('open_external', { target: target.dataset.open });
});

// ───────────── Microphone test ─────────────

$('#mic-test').onclick = async () => {
  const btn = $('#mic-test');
  btn.disabled = true;
  btn.textContent = 'Listening…';
  $('#mic-result').textContent = 'Say something…';
  try {
    const peak = await invoke('test_microphone');
    $('#mic-level').style.width = `${Math.min(100, Math.round(Math.sqrt(peak) * 140))}%`;
    $('#mic-result').textContent = peak > 0.02 ? '✓ Heard you.' : peak > 0.004 ? 'Very quiet – move closer or raise the input volume.' : 'Silence. Check the tips below.';
  } catch (err) {
    $('#mic-result').textContent = String(err);
  }
  btn.disabled = false;
  btn.textContent = 'Test again';
};

// ───────────── Live updates ─────────────

listen('model-status', async e => {
  state.modelStatus = e.payload;
  state = await invoke('get_state');
  renderStatus();
  if (e.payload.state === 'ready') { renderModels(); renderTutorials(); }
});
listen('app-state', e => { state.lastError = e.payload.lastError; renderStatus(); });
listen('navigate', e => showSection(e.payload));

(async () => {
  await refresh();
  const hash = location.hash.slice(1) || (state.settings.onboardingComplete ? 'general' : 'onboarding');
  showSection(hash);
})();

// ───────────── Demo data (browser preview only) ─────────────

async function demoInvoke(cmd, args) {
  const params = new URLSearchParams(location.search);
  if (cmd === 'get_state') {
    window.__demo ??= {
      settings: { hotkey: 'rightCtrl', doubleTapHandsFree: true, model: 'base.en', cleanupProvider: 'local', ollamaModel: 'qwen2.5:3b',
        geminiModel: 'gemini-3.5-flash-lite',
        removeFillers: true, formatLists: true, skipCleanupInAiChat: true, trailingSpace: true, keepHistory: true,
        tones: { messaging: 'casual', email: 'formal', documents: 'formal', code: 'formal', other: 'formal' },
        personal: { vocabulary: [{ word: 'Kathryn', misheard: ['Catherine'] }], snippets: [{ trigger: 'my calendar link', expansion: 'https://cal.example/me' }] },
        onboardingComplete: !params.has('onboarding'), linuxKeySource: 'auto' },
      modelStatus: params.has('downloading') ? { state: 'downloading', progress: 0.42 } : { state: 'ready' },
      modelStatusLabel: params.has('downloading') ? 'Downloading speech model… 42%' : 'Ready', phase: 'idle', lastError: null,
      models: [{ id: 'tiny.en', name: 'Tiny (fastest)', size: '75 MB', downloaded: false }, { id: 'base.en', name: 'Base (recommended)', size: '142 MB', downloaded: true }, { id: 'small.en', name: 'Small (most accurate, slower)', size: '466 MB', downloaded: false }],
      hotkeys: [['rightCtrl', 'Right Ctrl'], ['rightAlt', 'Right Alt'], ['rightShift', 'Right Shift'], ['scrollLock', 'Scroll Lock'], ['pause', 'Pause']].map(([id, label]) => ({ id, label })),
      hotkeyLabel: 'Right Ctrl',
      ollamaModels: [{ id: 'qwen2.5:3b', name: 'Qwen 2.5 3B', size: '1.9 GB', note: 'Fast, follows instructions well' }, { id: 'llama3.2:3b', name: 'Llama 3.2 3B', size: '2.0 GB', note: 'Fast' }],
      platform: params.get('os') || 'windows', wayland: params.has('wayland'), keyBackend: params.has('wayland') ? 'x11' : 'hook', evdevAvailable: false,
      pasteTools: { wtype: false, ydotool: params.has('wayland') }, hasApiKey: false, hasGeminiKey: false, launchAtLogin: true, version: '0.1.0',
      history: [{ date: Date.now() / 1000 - 120, rawText: 'so the plan is first fix the login bug second add dark mode', finalText: 'So the plan is:\n- Fix the login bug\n- Add dark mode', appName: 'slack', cleaned: true, duration: 6.2 }],
    };
    return structuredClone(window.__demo);
  }
  if (cmd === 'save_settings') { window.__demo.settings = args.settings; return; }
  if (cmd === 'set_gemini_api_key') { window.__demo.hasGeminiKey = !!args.key; return window.__demo.hasGeminiKey; }
  if (cmd === 'ollama_status') return { running: true, models: [] };
  if (cmd === 'test_microphone') { await new Promise(r => setTimeout(r, 1500)); return 0.12; }
  return null;
}
