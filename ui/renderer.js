const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];

let config = {};
let template = {};

// ---------- Language ----------
// English unless Spanish is picked.
const t = (es, en) => (config.APP_LANG === 'es' ? es : en);
const locale = () => (config.APP_LANG === 'es' ? 'es' : 'en');
// The HTML is in English; data-es holds the Spanish. The English is remembered to switch back.
function applyLang() {
  document.documentElement.lang = locale();
  const swap = (attr, get, set) =>
    $$(`[${attr}]`).forEach((el) => {
      const key = `en${attr}`;
      el[key] ??= get(el);
      set(el, config.APP_LANG === 'es' ? el.getAttribute(attr) : el[key]);
    });
  swap('data-es', (el) => el.innerHTML, (el, v) => (el.innerHTML = v)); // the app's own HTML texts, never user input
  swap('data-es-ph', (el) => el.placeholder, (el, v) => (el.placeholder = v));
  swap('data-es-title', (el) => el.title, (el, v) => (el.title = v));
  $$('.console').forEach((box) => {
    if (!box.dataset.used) box.textContent = box.id === 'log-bot'
      ? t('El bot está apagado. Rellena el token y el ID del servidor y pulsa “Iniciar”.\n', 'The bot is off. Fill in the token and server ID and press “Start”.\n')
      : t('Los avisos están apagados. Rellena los datos y pulsa “Iniciar”.\n', 'Alerts are off. Fill in the details and press “Start”.\n');
  });
  setConsole();
  setStatusUI('bot', running.bot);
  setStatusUI('notifier', running.notifier);
  renderMods();
}

// ---------- Console pinned at the bottom, can be hidden ----------
function setConsole() {
  const open = config.CONSOLE_OPEN !== 'false';
  document.body.classList.toggle('console-hidden', !open);
  $$('[data-console-toggle]').forEach((b) => (b.textContent = open ? t('▾ Ocultar', '▾ Hide') : t('▴ Mostrar', '▴ Show')));
}

// ---------- Tabs ----------
$$('.nav').forEach((btn) =>
  btn.addEventListener('click', () => {
    $$('.nav').forEach((b) => b.classList.toggle('active', b === btn));
    $$('.tab').forEach((t) => t.classList.toggle('active', t.id === `tab-${btn.dataset.tab}`));
  }));

// ---------- Autosave ----------
let saveTimer;
function scheduleSave() {
  $('#saved').textContent = t('Guardando…', 'Saving…');
  clearTimeout(saveTimer);
  saveTimer = setTimeout(async () => {
    await window.api.save({ config, template });
    $('#saved').textContent = t('✓ Cambios guardados', '✓ Changes saved');
  }, 400);
}

function bindFields() {
  $$('[data-key]').forEach((el) => {
    const key = el.dataset.key;
    if (el.type === 'checkbox') el.checked = config[key] === 'true';
    else el.value = config[key] ?? '';
    el.addEventListener(el.type === 'checkbox' ? 'change' : 'input', () => {
      config[key] = el.type === 'checkbox' ? String(el.checked) : el.value.trim();
      if (key === 'APP_LANG') applyLang();
      scheduleSave();
    });
  });
  $$('[data-tpl]').forEach((el) => {
    const key = el.dataset.tpl;
    el.value = template[key] ?? '';
    el.addEventListener('input', () => {
      template[key] = el.value;
      // The same field appears on two tabs: keep them in sync.
      $$(`[data-tpl="${key}"]`).forEach((other) => other !== el && (other.value = el.value));
      renderPreview();
      scheduleSave();
    });
  });
}

// ---------- Buttons ----------
document.addEventListener('click', (e) => {
  const t = e.target.closest('button, a');
  if (!t) return;
  const d = t.dataset;
  if (d.start) window.api.start(d.start);
  if (d.stop) window.api.stop(d.stop);
  if (d.restart) window.api.restart(d.restart);
  if ('test' in d) window.api.test();
  if (d.open) window.api.open(d.open);
  if (d.clear) $(`#log-${d.clear}`).textContent = '';
  if (d.view) {
    config.MODS_VIEW = d.view;
    renderMods();
    scheduleSave();
  }
  if ('consoleToggle' in d) {
    config.CONSOLE_OPEN = String(config.CONSOLE_OPEN === 'false');
    setConsole();
    scheduleSave();
  }
  if (d.clear) $(`#log-${d.clear}`).dataset.used = '1';
  if ('reveal' in d) {
    const input = t.previousElementSibling;
    input.type = input.type === 'password' ? 'text' : 'password';
  }
});

// ---------- Console and status ----------
window.api.onLog((name, text) => {
  const box = $(`#log-${name}`);
  if (!box.dataset.used) box.textContent = '';
  box.dataset.used = '1';
  const atBottom = box.scrollHeight - box.scrollTop - box.clientHeight < 30;
  box.textContent += text;
  if (box.textContent.length > 100_000) box.textContent = box.textContent.slice(-80_000);
  if (atBottom) box.scrollTop = box.scrollHeight;
});

const running = { bot: false, notifier: false };

function setStatus(name, isRunning) {
  running[name] = isRunning;
  setStatusUI(name, isRunning);
}

// ---------- Mod list ----------
const modList = () => config.mods;

async function saveMods() {
  clearTimeout(saveTimer);
  await window.api.save({ config, template });
  $('#saved').textContent = t('✓ Cambios guardados', '✓ Changes saved');
  renderPreview();
  // If alerts are on, restart them so they watch the new list.
  if (running.notifier) window.api.restart('notifier');
}

async function lookup(mod) {
  mod.status = 'loading';
  renderMods();
  const info = await window.api.lookupMod(mod.id, config.CF_API_KEY);
  if (info.error) Object.assign(mod, { status: 'error', error: info.error });
  else Object.assign(mod, info, { status: 'ok', error: '' });
  renderMods();
}

async function addMods() {
  const input = $('#mod-input');
  const ids = input.value.split(/[\s,;]+/).map((s) => s.trim()).filter(Boolean);
  if (!ids.length) return input.focus();
  const bad = ids.filter((id) => !/^\d+$/.test(id));
  if (bad.length) {
    alert(t('Esto no parece una ID (deben ser solo números): ', "This doesn't look like an ID (numbers only): ") + bad.join(', '));
    return;
  }
  input.value = '';
  const toCheck = ids.map((id) => {
    let mod = modList().find((m) => m.id === id);
    if (!mod) modList().push((mod = { id }));
    return mod;
  });
  await Promise.all(toCheck.map(lookup));
  await saveMods();
}

async function refreshAll() {
  if (!modList().length) return;
  await Promise.all(modList().map(lookup));
  await saveMods();
}

async function removeMod(id) {
  const mod = modList().find((m) => m.id === id);
  if (!confirm(t(`¿Quitar "${mod?.name || id}" de la lista?`, `Remove "${mod?.name || id}" from the list?`))) return;
  config.mods = modList().filter((m) => m.id !== id);
  renderMods();
  await saveMods();
}

const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
};

// Game icon (Minecraft, WoW, …) in the corner of the project icon.
function gameBadge(mod) {
  const img = el('img', 'game-badge');
  img.src = mod.gameIcon;
  img.alt = mod.game || '';
  img.title = mod.game || '';
  return img;
}

function renderMods() {
  if (!config.mods) return;
  const compact = config.MODS_VIEW === 'compact';
  $$('[data-view]').forEach((b) => b.classList.toggle('on', b.dataset.view === (compact ? 'compact' : 'list')));
  const list = $('#mod-list');
  list.classList.toggle('compact', compact);
  list.replaceChildren();
  $('#mod-count').textContent = modList().length ? `(${modList().length})` : '';
  if (!modList().length) {
    list.append(el('div', 'mod-empty', t('La lista está vacía. Pega una ID arriba y pulsa “Agregar”.', 'The list is empty. Paste an ID above and press “Add”.')));
    return;
  }
  for (const mod of modList()) {
    const remove = el('button', 'ghost mod-remove', compact ? '✕' : t('Quitar', 'Remove'));
    remove.title = t('Quitar de la lista', 'Remove from the list');
    remove.addEventListener('click', () => removeMod(mod.id));

    const icon = el(mod.url ? 'a' : 'div', 'mod-icon');
    if (mod.logo) {
      const img = el('img');
      img.src = mod.logo;
      img.alt = '';
      icon.append(img);
    } else icon.textContent = '🧩';
    if (mod.url) icon.dataset.open = mod.url;
    icon.title = mod.url ? t('Abrir en CurseForge', 'Open on CurseForge') : '';

    // Compact view: icon, name and downloads (full name on hover) and the remove button.
    if (mod.gameIcon) icon.append(gameBadge(mod));

    if (compact) {
      const tile = el('div', `mod-tile ${mod.status || 'pending'}`);
      const info = el('div', 'mod-info');
      const name = el(mod.url ? 'a' : 'div', 'mod-name', mod.name || `ID ${mod.id}`);
      if (mod.url) name.dataset.open = mod.url;
      name.title = [mod.name, mod.game, mod.status === 'error' ? mod.error : ''].filter(Boolean).join('\n');
      const dl = mod.status === 'error' ? el('div', 'mod-error', '✕ ' + t('Error', 'Error'))
        : el('div', 'mod-meta', `↓ ${(mod.downloads ?? 0).toLocaleString(locale(), { notation: 'compact' })}`);
      info.append(name, dl);
      tile.append(icon, info, remove);
      list.append(tile);
      continue;
    }
    const row = el('div', 'mod-row');

    const info = el('div', 'mod-info');
    const name = el(mod.url ? 'a' : 'div', 'mod-name', mod.name || `Mod ${mod.id}`);
    if (mod.url) name.dataset.open = mod.url;
    const meta = [mod.game, mod.projectType, `ID ${mod.id}`].filter(Boolean);
    if (mod.latest) meta.push(t('Última versión: ', 'Latest: ') + mod.latest);
    if (mod.latestDate) meta.push(new Date(mod.latestDate).toLocaleDateString(locale()));
    if (mod.downloads) meta.push(`${mod.downloads.toLocaleString(locale())} ${t('descargas', 'downloads')}`);
    info.append(name, el('div', 'mod-meta', meta.join(' · ')));
    if (mod.status === 'error') info.append(el('div', 'mod-error', mod.error));

    const status = el('div', `mod-status ${mod.status || 'pending'}`);
    status.textContent = { ok: '✓', error: '✕', loading: '⏳' }[mod.status] ?? '?';
    status.title = {
      ok: t('Encontrado en CurseForge', 'Found on CurseForge'),
      error: mod.error,
      loading: t('Buscando…', 'Searching…'),
    }[mod.status] ?? t('Sin comprobar, pulsa “Actualizar todos”', 'Not checked yet, press “Refresh all”');

    row.append(icon, info, status, remove);
    list.append(row);
  }
}

$('#mod-add').addEventListener('click', addMods);
$('#mod-input').addEventListener('keydown', (e) => e.key === 'Enter' && addMods());
$('#mod-refresh').addEventListener('click', refreshAll);

$('#tpl-reset').addEventListener('click', async () => {
  if (!confirm(t('¿Volver al diseño original en inglés? Se mantienen tu nombre y tu foto.', 'Go back to the original design? Your name and picture are kept.'))) return;
  const { username, avatar_url } = template;
  template = { ...(await window.api.defaultTemplate()), username, avatar_url };
  $$('[data-tpl]').forEach((el) => (el.value = template[el.dataset.tpl] ?? ''));
  renderPreview();
  scheduleSave();
});

function setStatusUI(name, running) {
  $(`#dot-${name}`).classList.toggle('on', running);
  const pill = $(`#pill-${name}`);
  pill.classList.toggle('on', running);
  pill.textContent = running ? t('Encendido', 'On') : t('Apagado', 'Off');
  $(`[data-start="${name}"]`).disabled = running;
  $(`[data-stop="${name}"]`).disabled = !running;
}
window.api.onStatus(setStatus);

// ---------- Message preview ----------
const SAMPLE = {
  mod: 'My Mod',
  version: 'mymod-1.2.0.jar',
  game: 'Minecraft',
  projectType: 'Mod',
  gameVersions: '1.21.1',
  loaders: 'NeoForge',
  environment: 'Client & Server',
  type: 'Release',
  url: 'https://www.curseforge.com/minecraft/mc-mods/my-mod',
  changelog: '• Added a new example block\n• Fixed a crash when opening the inventory\n• **Better performance**',
};
const fill = (text = '') => text.replace(/\{(\w+)\}/g, (all, k) => SAMPLE[k] ?? all);
const escapeHtml = (s) => s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
const markdown = (s) =>
  escapeHtml(s)
    .replace(/\*\*(.+?)\*\*/g, '<b>$1</b>')
    .replace(/\*(.+?)\*/g, '<i>$1</i>')
    .replace(/`(.+?)`/g, '<code>$1</code>')
    .replace(/\[(.+?)\]\((.+?)\)/g, '<a>$1</a>');

function renderPreview() {
  // If there are mods in the list, the preview uses the first one.
  const first = config.mods?.find((m) => m.status === 'ok');
  SAMPLE.mod = first?.name || 'My Mod';
  SAMPLE.version = first?.latest || 'mymod-1.2.0.jar';
  SAMPLE.projectType = first?.projectType || 'Mod';
  const thumb = $('#pv-thumb');
  thumb.replaceChildren();
  if (first?.logo) {
    const img = document.createElement('img');
    img.src = first.logo;
    thumb.append(img);
  } else thumb.textContent = '🧩';

  $('#pv-name').textContent = template.username || 'Webhook';
  $('#pv-content').innerHTML = markdown(fill(template.content));
  $('#pv-title').textContent = fill(template.title);
  $('#pv-desc').innerHTML = markdown(fill(template.description));
  $('#pv-foot').textContent = template.footer || '';
  $('#pv-embed').style.borderLeftColor = template.color || '#f16436';
  const av = /^https:\/\//.test(template.avatar_url || '') ? `url("${template.avatar_url.replace(/"/g, '')}")` : '';
  $('#pv-avatar').style.backgroundImage = av;
}

// ---------- Startup ----------
window.api.load().then((data) => {
  config = data.config;
  template = data.template;
  bindFields();
  applyLang();
  $('#version').textContent = `ModSentinel v${data.version}`;
  const login = $('#open-at-login');
  login.checked = data.openAtLogin;
  const syncSub = () => ($('[data-key=START_HIDDEN]').disabled = !login.checked);
  syncSub();
  login.addEventListener('change', () => { window.api.setOpenAtLogin(login.checked); syncSub(); });
  window.api.onOpenAtLogin((on) => { login.checked = on; syncSub(); }); // when changed from the tray menu
  renderPreview();
  // Mods not checked yet (e.g. from an older version): look them up now.
  const pending = config.mods.filter((m) => m.status !== 'ok' || !m.projectType || !m.game);
  if (pending.length && config.CF_API_KEY) Promise.all(pending.map(lookup)).then(saveMods);
  setStatus('bot', data.running.bot);
  setStatus('notifier', data.running.notifier);
});
