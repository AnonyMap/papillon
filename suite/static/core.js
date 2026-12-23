import { term, setTerminology } from './terms.js';
// Small shared toolkit: DOM building, API calls, routing, dialogs, sign-in.
export const $ = (s, r = document) => r.querySelector(s);

/** Builds an element. Text is always added as text, never as HTML. */
export function h(tag, props, ...kids) {
  const svg = /^(svg|g|path|rect|circle|line|polyline|polygon|text|defs|marker|title)$/.test(tag) && tag !== 'title';
  const e = svg ? document.createElementNS('http://www.w3.org/2000/svg', tag) : document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (k === 'class') e.setAttribute('class', v);
    else if (k === 'style' && typeof v === 'object') { for (const [a, b] of Object.entries(v)) if (b != null) a.startsWith('--') ? e.style.setProperty(a, b) : (e.style[a] = b); }
    else if (k === 'value' && !svg) e.value = v;
    else if (k === 'data') for (const [a, b] of Object.entries(v)) e.dataset[a] = b;
    else e.setAttribute(k, v === true ? '' : v);
  }
  e.append(...kids.flat(9).filter(k => k != null && k !== false && k !== true).map(k => k instanceof Node ? k : String(k)));
  return e;
}
/** Replaces what an element holds. Skips null and true/false, as h() does. */
export function fill(el, ...kids) { el.replaceChildren(...kids.flat(9).filter(k => k != null && k !== false && k !== true)); }

export const session = { user: null, csrf: null, version: '' };
// When this session ends, as far as this page knows: without use (`due`), and in any case (`limit`)
const timers = {};
let warning, told = false, ended = false, due = Infinity, limit = Infinity, since = 0;
function later(name, at, f) {
  clearTimeout(timers[name]);
  if (!Number.isFinite(at)) return;
  // Browsers limit a single timeout to a signed 32-bit millisecond count.
  const wait = Math.max(at - Date.now(), 0), long = wait > 2147483647;
  timers[name] = setTimeout(() => long ? later(name, at, f) : f(), long ? 2147483647 : wait);
}
/** Starts the clock again after use. Without seconds it stops. */
function keepTime(idle, ends) {
  warning?.close(); warning = null;
  if (!idle) { due = limit = Infinity; told = false; later('warn', due); later('end', due); return; }
  if (ends != null) limit = Date.now() + ends * 1000;
  since = Date.now(); due = Math.min(since + idle * 1000, limit);
  // For short idle limits, warn halfway through the session.
  const lead = (session.idleMinutes > 5 ? 5 : session.idleMinutes / 2) * 60000;
  if (due < limit) later('warn', due - lead, () => {
    warning = dialog('Still there?', 'Your session will end soon because of inactivity. Anything you haven’t sent or saved will then be cleared.', [
      ['Stay signed in', async () => { await api('GET', 'me'); }, 'primary']
    ]);
  });
  // No activity moves this limit, so say it once
  else later('warn', told ? Infinity : due - lead, () => {
    told = true;
    dialog('Your session ends soon', `Sessions have a time limit. Yours ends at ${new Date(limit).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}. Send or save your work before then. Anything left on the page will be cleared.`, [['OK', () => {}, 'primary']]);
  });
  later('end', due + 1000, stillIn);
}
/** Asks whether the session has ended, without extending it: another tab may have kept it alive. */
async function stillIn(tries = 0) {
  if (!session.user) return;
  let r, me;
  try { r = await fetch('/papillon/suite/api/me', { headers: { 'x-idle': '1' } }); if (r.ok) me = await r.json(); } catch { /* No answer */ }
  if (!session.user) return;
  if (me && me.user.username === session.user.username) { Object.assign(session, me); keepTime(me.idleSeconds, me.endsSeconds); return; }
  // Without an answer the page can't stay open for ever either
  if (me || r?.status === 401 || tries >= 4) endSession();
  else later('end', Date.now() + 15000, () => stillIn(tries + 1));
}
// Timers stand still while a computer sleeps, and Back can bring a whole page back as it was
for (const [on, name] of [[document, 'visibilitychange'], [window, 'pageshow']]) on.addEventListener(name, e => { if (!document.hidden && session.user && (e.persisted || Date.now() > due)) stillIn(); });
// Signing out in one tab ends the session of the others. Each asks the server before it clears itself
const tabs = window.BroadcastChannel && new BroadcastChannel('papillon-session');
if (tabs) tabs.onmessage = () => stillIn();
let sessions = 0;
/** Takes everything the person saw or did off the page, sent or not. */
function clearPage() {
  sessions++; places++; keepTime(); session.user = null; session.csrf = null; session.signIn = null; guard = null;
  // Screens stop, and close the tabs they opened
  dispatchEvent(new Event('papillon-cleared'));
  // Dialogs, menus and messages sit outside the page and may show its data
  document.querySelectorAll('dialog[open]').forEach(d => d.close());
  document.querySelector('.ctx')?._close(); $('#toasts')?.replaceChildren(); $('#app').replaceChildren();
  // Drafts and copied parts kept for this tab
  try { sessionStorage.clear(); } catch { /* storage disabled */ }
  tabs?.postMessage('ended');
}
/** The session is over: clears the page and shows the sign-in page. */
function endSession() { clearPage(); ended = true; route(); }
let used = Date.now(), asked = 0;
/** The person is doing something here, or in a tab this page runs. */
export function inUse(e) {
  // Not an event a redraw sends itself
  if (!e.isTrusted) return;
  used = Date.now();
  // Typing in a long field sends nothing, but the person is at work: tell the server, at most once a minute
  if (!session.user || used - Math.max(since, asked) < Math.min(session.idleMinutes * 15000, 60000)) return;
  asked = used; api('GET', 'me').catch(() => {});
}
for (const k of ['pointerdown', 'keydown', 'input']) addEventListener(k, inUse, true);
/** When the person last did something here. */
export const lastUse = () => used;
export class ApiError extends Error { constructor(m, code, at) { super(m); this.code = code; this.at = at; } }
/** `idle` marks a request the page makes by itself. It doesn't keep the session alive. */
export async function api(method, path, body, idle, signal) {
  if (path === 'screen' && body) body = { ...body, pageWidth: document.documentElement.clientWidth };
  const form = body instanceof FormData, mine = sessions;
  let r, t;
  try {
    r = await fetch('/papillon/suite/api/' + path, { method, signal, headers: { ...(body && !form && { 'content-type': 'application/json' }), ...(session.csrf && { 'x-csrf': session.csrf }), ...(idle && { 'x-idle': '1' }) }, body: form ? body : body && JSON.stringify(body) });
    t = await r.text();
  } catch { throw new ApiError('Papillon isn’t answering. Check your connection and try again.', 0); }
  // The answer belongs to someone who has signed out since
  if (mine !== sessions) throw new Left('Your session ended');
  let j; try { j = JSON.parse(t); } catch { j = t; }
  if (r.status === 401 && path !== 'login' && session.user) {
    endSession();
    throw new ApiError('Your session ended and the page was cleared. Sign in again.', 401);
  }
  if (!r.ok) throw new ApiError(j?.error || `Something went wrong (${r.status})`, r.status, j?.at);
  if (path === 'me') { session.idleMinutes = j.idleMinutes; keepTime(j.idleSeconds, j.endsSeconds); }
  else if (path === 'logout') keepTime();
  else if (session.user && !idle) keepTime(session.idleMinutes * 60);
  return j;
}

export function toast(m, bad) {
  const modal = bad && [...document.querySelectorAll('dialog[open]')].at(-1);
  const t = modal ? modal.querySelector('.dialog-messages') || modal.appendChild(h('div', { class: 'dialog-messages' }))
    : $('#toasts') || document.body.appendChild(h('div', { id: 'toasts' }));
  const e = h('div', { class: 'toast' + (bad ? ' bad' : ''), role: bad ? 'alert' : 'status' }, m);
  t.append(e); setTimeout(() => e.remove(), bad ? 9000 : 3500);
}
/** A process can stop at its very first step. Whoever started it should hear that instead of “Started”. */
export function stoppedNote(r) {
  if (!r?.stopped) return false;
  toast(`Started, but it stopped at “${r.stopped}”. ` + (r.reason || 'Ask the people who manage this app to look at it.'), true);
  return true;
}
/** Runs an action from a button, showing any problem. */
const running = new WeakMap();
export const act = f => async ev => {
  const b = ev?.currentTarget, button = b?.tagName === 'BUTTON';
  // Native disabled drops keyboard focus before an async action can show
  // its dialog. Keep the opener focusable and guard repeat activation.
  if (button && running.has(b)) return running.get(b) === ev ? f(ev) : undefined;
  if (button) { running.set(b, ev); b.setAttribute('aria-disabled', 'true'); }
  try { return await f(ev); }
  catch (e) { if (!(e instanceof Left)) toast(e.message, true); }
  finally { if (button) { running.delete(b); b.removeAttribute('aria-disabled'); } }
};
/** Thrown by a page that finished loading after the person went to another one. Nothing is shown for it. */
export class Left extends Error {}

export function dialog(title, body, buttons = [], cls = '') {
  // In a site, dialogs take its branding; in Designer, its denser look
  const site = document.querySelector('.site-root, .portal-root');
  const classes = site ? [...site.classList].filter(k => k.startsWith('br-') || k.startsWith('pf-')).join(' ') : document.querySelector('.dz') ? 'dz-d' : '';
  const d = h('dialog', { class: `dialog ${cls} ${classes}`, 'aria-label': title });
  if (site) for (const key of site.style) {
    if (key === '--accent' || key === '--accent-ink' || key.startsWith('--profile-')) d.style.setProperty(key, site.style.getPropertyValue(key));
  }
  const close = () => { d.close(); d.remove(); };
  d.append(h('header', {}, h('h2', {}, title), h('button', { class: 'icon-btn', 'aria-label': 'Close', onclick: close, type: 'button' }, icon('times'))), h('div', { class: 'dialog-body' }, body),
    ...(buttons.length ? [h('footer', {}, buttons.map(([label, fn, kind]) => h('button', { type: 'button', class: 'btn ' + (kind || ''), onclick: act(async () => {
      // An earlier mistake may be fixed by now
      d.querySelector('.dialog-messages')?.replaceChildren();
      if (await fn() !== false) close();
    }) }, label)))] : []));
  // Only text the person edited counts. Ignore searches and fields removed by a redraw.
  const original = new WeakMap(), edited = new WeakSet();
  const typing = 'textarea, input:is([type=text], [type=email], [type=password], [type=url], [type=tel], [type=number], :not([type]))';
  d.querySelectorAll(typing).forEach(x => original.set(x, x.value));
  d.addEventListener('beforeinput', ({ target }) => {
    if (target.matches(typing) && !original.has(target)) original.set(target, target.value);
  });
  d.addEventListener('input', ({ target }) => { if (target.matches(typing)) edited.add(target); });
  d.hasDraft = () => [...d.querySelectorAll(typing)].some(x => edited.has(x) && x.value !== (original.get(x) ?? ''));
  // Closing a file picker sends a cancel event of its own
  d.addEventListener('cancel', e => { if (e.target === d && d.hasDraft() && !confirm('Discard your changes?')) e.preventDefault(); });
  d.addEventListener('close', () => d.remove());
  document.body.append(d); d.showModal();
  return { close, el: d };
}
export async function quickTasks(process) {
  const tasks = await stay(api('GET', 'quick-tasks' + (process ? '?process=' + process : '')));
  if (!tasks.length) return null;
  return h('section', { class: 'block' }, process && h('h3', {}, 'Quick tasks'), tasks.map(t =>
    btn(process ? t.name : `${t.name} · ${t.processName}`, async ev => {
      const box = ev.currentTarget.closest('dialog');
      const r = await stay(api('POST', `processes/${t.process}/quick/${t.node}`, {}));
      box?.close();
      go('/papillon/suite/tasks/' + r.task);
    }, 'small')));
}
export function pauseButton(p, reload) {
  if (!['active', 'paused'].includes(p.status)) return null;
  if (p.parentPaused) return h('span', { class: 'muted' }, 'Resume the parent first' + (p.parent ? ' (process ' + p.parent + ')' : ''));
  return btn(p.held ? 'Resume' : 'Pause', async e => {
    const box = e.currentTarget.closest('dialog');
    await stay(api('POST', 'processes/' + p.id + (p.held ? '/resume' : '/pause'), {}));
    box?.close();
    await reload();
  }, 'small');
}

export function processStatus(p) {
  if (p.held) return p.status === 'paused' ? 'Paused · Stopped on an error' : 'Paused';
  return p.status === 'paused' ? 'Stopped on an error' : p.status.replace(/^./, c => c.toUpperCase());
}

export function upgradeButton(p, reload) {
  if (p.held || !['active', 'paused'].includes(p.status) || !(p.latest > p.version)) return null;
  return btn('Upgrade', async () => {
    if (!await confirmBox('Upgrade process ' + p.id + '?', 'Move from version ' + p.version + ' to ' + p.latest + '. Existing tasks stay assigned. Anyone with a task open will need to reopen it.', 'Upgrade process')) return;
    await stay(api('POST', 'admin/processes/' + p.id + '/upgrade?version=' + p.latest));
    reload();
  }, 'small');
}

export const confirmBox = (title, text, label = 'Continue', dismiss = 'Cancel') => new Promise(ok => {
  const message = h('p', { id: uid() }, text);
  const d = dialog(title, message, [[dismiss, () => ok(false)], [label, () => ok(true), 'danger']]);
  d.el.setAttribute('aria-describedby', message.id);
  d.el.addEventListener('close', () => ok(false));
});

/**
 * Opens a menu under a button, or at {x, y}. Items: [icon, label, action, options]; null draws a line.
 * An item without an action can't be chosen. Arrow keys move, Escape closes.
 */
export function popMenu(at, items) {
  document.querySelector('.ctx')?._close();
  const from = document.activeElement, box = h('div', { class: 'ctx', role: 'menu' }, items.filter(i => i !== false && i !== undefined).map(i => i === null ? h('hr', {}) : typeof i === 'string' ? h('div', { class: 'ctx-h' }, i) : h('button', { type: 'button', role: 'menuitem', disabled: !i[2], class: i[3]?.danger ? 'danger' : '', onclick: e => { close(true); act(i[2])(e); } }, i[0] ? icon(i[0]) : h('span', { class: 'icon' }), h('span', { class: 'grow' }, i[1]), i[3]?.key && h('kbd', {}, i[3].key))));
  const close = back => { box.remove(); removeEventListener('pointerdown', away, true); removeEventListener('resize', close); if (back === true) from?.focus?.(); };
  const away = e => { if (!box.contains(e.target)) close(); };
  box._close = close; (at.closest?.('dialog') || document.body).append(box);
  const r = at.getBoundingClientRect?.() || { left: at.x, right: at.x, top: at.y, bottom: at.y }, w = box.offsetWidth, t = box.offsetHeight;
  box.style.left = Math.max(6, Math.min(r.left, innerWidth - w - 8)) + 'px'; box.style.top = (r.bottom + t + 8 > innerHeight && r.top > t ? r.top - t - 4 : Math.min(r.bottom + 4, Math.max(6, innerHeight - t - 8))) + 'px';
  box.onkeydown = e => { const b = [...box.querySelectorAll('button:not(:disabled)')], i = b.indexOf(document.activeElement); if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); b[(i + (e.key === 'ArrowDown' ? 1 : -1) + b.length) % b.length]?.focus(); } else if (e.key === 'Escape' || e.key === 'Tab') { e.preventDefault(); e.stopPropagation(); close(true); } };
  setTimeout(() => addEventListener('pointerdown', away, true)); addEventListener('resize', close); box.querySelector('button:not(:disabled)')?.focus();
}
/** A drag handle that changes a pane's width and remembers it. `side` is the edge of the pane it sits on. */
export function splitter(pane, key, side, min = 180, max = 640) {
  const clamp = w => Math.max(min, Math.min(max, w));
  const set = w => { pane.style.width = clamp(w) + 'px'; };
  const saved = +localStorage.getItem('pp-' + key); if (saved) set(saved);
  const e = h('div', { class: 'split', role: 'separator', 'aria-orientation': 'vertical', 'aria-label': 'Resize', 'aria-valuemin': min, 'aria-valuemax': max, 'aria-valuenow': min, tabindex: 0 });
  const keep = () => { report(); localStorage.setItem('pp-' + key, pane.offsetWidth); dispatchEvent(new Event('resize')); };
  e.onpointerdown = d => { d.preventDefault(); const x = d.clientX, w = pane.offsetWidth; e.setPointerCapture(d.pointerId); e.onpointermove = m => set(w + (m.clientX - x) * (side === 'right' ? 1 : -1)); e.onpointerup = () => { e.onpointermove = null; keep(); }; };
  e.onkeydown = k => { const d = { ArrowLeft: -20, ArrowRight: 20 }[k.key]; if (d) { k.preventDefault(); set(pane.offsetWidth + d * (side === 'right' ? 1 : -1)); keep(); } };
  const report = () => {
    const width = clamp(pane.offsetWidth || saved || min);
    e.setAttribute('aria-valuenow', width);
    e.setAttribute('aria-valuetext', width + ' pixels');
  };
  report();
  new ResizeObserver(report).observe(pane);
  return e;
}
/** Undo and redo over text snapshots. `get` reads the state; `put` restores one. */
export function undoStack(get, put, onchange) {
  const past = [], future = []; let now = get();
  const move = (a, b) => { if (!a.length) return; b.push(now); now = a.pop(); put(now); onchange?.(); };
  return { record() { const s = get(); if (s === now) return; past.push(now); if (past.length > 200) past.shift(); now = s; future.length = 0; onchange?.(); }, undo: () => move(past, future), redo: () => move(future, past), get canUndo() { return past.length > 0; }, get canRedo() { return future.length > 0; } };
}
let n = 0;
export const uid = () => 'i' + ++n;
/** A labelled control for Papillon's own screens. */
export function field(label, control, hint) { const id = control.id || (control.id = uid()); return h('div', { class: 'f' }, h('label', { for: id }, label), control, hint && h('small', {}, hint)); }
export const input = (value = '', p = {}) => h('input', { type: 'text', value, autocomplete: 'off', ...p });
export const select = (options, value, p = {}) => h('select', { ...p }, options.map(o => { const [v, l] = Array.isArray(o) ? o : [o, o]; return h('option', { value: v, selected: v === value }, l); }));
export const btn = (label, fn, cls = '', p = {}) => h('button', { type: 'button', class: 'btn ' + cls, onclick: act(fn), ...p }, label);
export const timeZone = () => session.portalZone || session.user?.zone || 'GMT';
export function zonePicker(value = '', inherit = true) {
  const ids = new Set(['GMT', 'UTC', ...Intl.supportedValuesOf('timeZone')]);
  if (value) ids.add(value);
  return select([...(inherit ? [['', 'Environment default']] : []), ...ids], value);
}
export const bytes = n => n == null ? '–' : n < 1048576 ? `${Math.ceil(n / 1024)} KB` : `${(n / 1048576).toFixed(1)} MB`;
export const ago = t => { if (!t) return 'never'; const s = (Date.now() - new Date(t)) / 1000; return s < 60 ? 'just now' : s < 3600 ? `${Math.floor(s / 60)} min ago` : s < 86400 ? `${Math.floor(s / 3600)} h ago` : new Date(t).toLocaleDateString(undefined, { timeZone: timeZone(), day: 'numeric', month: 'short', year: 'numeric' }); };
export function columnHead(label) {
  return h('th', { scope: 'col' }, label || h('span', { class: 'sr' }, 'Actions'));
}
export function table(heads, rows, empty = 'Nothing here yet.') {
  if (!rows.length) return h('p', { class: 'empty' }, empty);
  return h('div', { class: 'scroll' }, h('table', { class: 'table' }, h('thead', {}, h('tr', {}, heads.map(columnHead))), h('tbody', {}, rows.map(r => h('tr', {}, r.map((c, i) => h('td', { 'data-heading': typeof heads[i] === 'string' && heads[i] || null }, c)))))));
}

const SETTING = { branding: 'Branding', calendar: 'Business calendar', 'css-profiles': 'CSS profiles', name: 'Name', accentColor: 'Accent colour', backgroundColor: 'Background', headerBackgroundColor: 'Header background', logoHash: 'Logo', days: 'Working days', start: 'Start', end: 'End', holidays: 'Holidays', zone: 'Time zone', default: 'Default' };
const WEEK = ['', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
/** The admin console settings a package brings, next to the ones here. Shows only what differs. */
export function settingReview(changes) {
  if (!changes?.length) return null;
  const text = (x, key) => x == null || x === '' || x.length === 0 ? '(empty)' : key === 'days' ? x.map(d => WEEK[d]).join(', ')
    : key === 'logoHash' ? 'Image ' + x.slice(0, 8) : Array.isArray(x) ? x.map(v => text(v)).join(', ') : typeof x === 'object' ? JSON.stringify(x, null, 2) : String(x);
  // Profiles compare by name, everything else field by field
  const fields = x => x == null || typeof x !== 'object' ? { '': x } : Array.isArray(x.profiles)
    ? { default: x.default, ...Object.fromEntries(x.profiles.map(p => ['Profile ' + p.name, p])) } : x;
  // A saved default, or profiles in another order, has nothing to pick out: show it whole
  const differs = (a, b) => { const [x, y] = [fields(a), fields(b)]; return Object.keys({ ...x, ...y }).some(k => JSON.stringify(x[k]) !== JSON.stringify(y[k])); };
  const side = (x, other) => {
    const mine = fields(x), theirs = fields(other);
    if (x == null) return '–';
    return h('div', { style: { whiteSpace: 'pre-wrap', overflowWrap: 'anywhere', maxWidth: '32em' } }, Object.keys({ ...mine, ...theirs })
      .filter(k => other == null || !differs(x, other) || JSON.stringify(mine[k]) !== JSON.stringify(theirs[k]))
      .map(k => h('div', {}, (k && (SETTING[k] || k) + ': ') + (k.startsWith('Profile ') && !mine[k] ? 'none' : text(mine[k], k)))));
  };
  const title = x => SETTING[x.name] || (x.name.startsWith('calendar.') ? 'Business calendar ' + (x.new?.name || x.name.slice(9)) : x.name);
  const same = changes.filter(x => x.status === 'UNCHANGED'), rest = changes.filter(x => x.status !== 'UNCHANGED');
  return h('div', { class: 'setting-review' }, h('div', { class: 'list-table' },
    rest.length > 0 && table(['Admin console setting', 'Current', 'Incoming', 'Result'], rest.map(x =>
      [title(x), side(x.old, x.new), side(x.new, x.old), x.error || x.warning || (x.status === 'SAVE DEFAULT' ? 'saves the default' : 'changes')])),
    same.length > 0 && h('p', { class: 'muted' }, 'Admin console settings that are the same here: ' + same.map(title).join(', ') + '.')));
}

// Administrative lists are snapshots. Filter the entire result before
// paging and reuse the original controls, including their event handlers.
// For expensive controls, a cell can be a factory. Only visible rows need
// these controls, and their options are not part of the searchable text.
export function listTable(heads, rows, empty, whole = false, place) {
  const box = h('div', { class: 'list-table' }), size = whole ? rows.length : 50;
  const pageTable = (slice, message) => {
    const view = table(heads, slice.map(row => row.map(c => typeof c === 'function' ? c() : c)), message);
    if (slice.length && !view.querySelector('a,button,input,select,summary')) {
      view.tabIndex = 0;
      view.setAttribute('role', 'region');
      view.setAttribute('aria-label', heads.filter(Boolean).join(', '));
    }
    return view;
  };
  if (rows.length <= 50) {
    fill(box, pageTable(rows, empty));
    return box;
  }
  const index = rows.map(row => row.flat(9).map(c => typeof c === 'function' ? '' : c instanceof Node ? c.textContent : c ?? '').join(' ').toLowerCase());
  const search = input('', { type: 'search', placeholder: 'Filter rows', 'aria-label': 'Filter rows by ' + heads.filter(Boolean).join(', ') });
  const results = h('div', {}), count = h('span', { role: 'status' });
  let page = 0, matches = rows;
  const prev = btn('Previous', () => draw(page - 1), 'small'), next = btn('Next', () => draw(page + 1), 'small');
  function draw(n) {
    page = n;
    const start = page * size, slice = matches.slice(start, start + size);
    const focused = document.activeElement;
    prev.disabled = !page; next.disabled = start + size >= matches.length;
    if (focused === prev && prev.disabled) next.focus();
    if (focused === next && next.disabled) prev.focus();
    count.textContent = matches.length ? `${start + 1}–${start + slice.length} of ${matches.length}` : '0 results';
    fill(results, pageTable(slice, 'No matching rows. Change or clear the filter.'));
  }
  const filter = at => {
    const term = search.value.trim().toLowerCase();
    matches = rows.filter((_, i) => index[i].includes(term));
    draw(Math.max(0, Math.min(at, Math.ceil(matches.length / size) - 1)));
  };
  search.oninput = () => filter(0);
  // For a page that loads its lists again after a change
  box.place = () => [search.value, page];
  box.restore = ([term, at]) => { search.value = term; filter(at); };
  if (place) box.restore(place); else draw(0);
  fill(box, h('div', { class: 'row wrap' }, search, count, !whole && [prev, next]), results);
  return box;
}

export function problemDetails(message, summary = 'Error details', open = false) {
  return message && h('details', { class: 'problem-details', open }, h('summary', { class: 'down' }, summary),
    h('pre', { class: 'out', tabindex: 0 }, message));
}

export function loadProblem(name, retry) {
  return h('section', { class: 'block' }, h('p', { role: 'alert' }, 'Could not load ' + name + '. Check your connection and access, then try again.'), btn('Try again', retry));
}

// Line icons drawn for Papillon, 24 x 24
const page = 'M4 2h11l5 5v15H4zM15 2v5h5';
const person = 'M12 8a4 4 0 1 1-8 0 4 4 0 1 1 8 0M2 21q1-9 12-5l1 5';
const ring = 'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0';
const month = 'M3 5h18v16H3zM3 10h18M8 3v4M16 3v4';
const I = {
  'file-archive': page + 'M10 3h2v2h-2v2h2v2h-2v2h2v2M9 14h4v4H9z',
  'file-code': page + 'M9 11l-3 3 3 3M15 11l3 3-3 3M13 10l-2 8',
  'file-audio': page + 'M11 17V9l5 1M11 17a2 2 0 1 1-4 0 2 2 0 1 1 4 0',
  'file-video': page + 'M9 10l7 4-7 4z',
  'file-upload': page + 'M12 19v-9M8 14l4-4 4 4',
  'file-download': page + 'M12 10v9M8 15l4 4 4-4',
  'file-csv': page + 'M7 11h10v7H7zM7 14h10M11 11v7',
  'file-signature': page + 'M7 17q6-13 4-4t3 2l3 1',
  'file-plus': page + 'M8 14h8M12 10v8',
  'file-check': page + 'M7 14l4 4 6-8',
  'folder-open': 'M3 19V5h7l2 3h8v3M3 19l3-8h16l-3 8z',
  'folder-plus': 'M3 19V5h7l2 3h9v11zM9 13h6M12 10v6',
  'arrow-circle-up': ring + 'M12 17V7M7 12l5-5 5 5',
  'arrow-circle-down': ring + 'M12 7v10M7 12l5 5 5-5',
  'arrow-circle-left': ring + 'M17 12H7M12 7l-5 5 5 5',
  'arrow-circle-right': ring + 'M7 12h10M12 7l5 5-5 5',
  'angle-double-left': 'M12 6l-6 6 6 6M19 6l-6 6 6 6',
  'angle-double-right': 'M5 6l6 6-6 6M12 6l6 6-6 6',
  'angle-double-up': 'M6 12l6-6 6 6M6 19l6-6 6 6',
  'angle-double-down': 'M6 5l6 6 6-6M6 12l6 6 6-6',
  'caret-left': 'M15 5L7 12l8 7z', 'caret-right': 'M9 5l8 7-8 7z',
  'caret-up': 'M5 16l7-8 7 8z', 'caret-down': 'M5 8l7 8 7-8z',
  'arrows-h': 'M2 12h20M7 7l-5 5 5 5M17 7l5 5-5 5',
  'arrows-v': 'M12 2v20M7 7l5-5 5 5M7 17l5 5 5-5',
  'user-minus': person + 'M15 9h7',
  'user-times': person + 'M16 6l6 6M16 12l6-6',
  'user-md': person + 'M16 11v-1a3 3 0 1 1 6 0v1q0 4-3 4v3q0 3-3 3',
  'user-lock': person + 'M15 9h7v6h-7zM17 9V7q2-4 4 0v2',
  'user-tie': person + 'M6 15l2 6 2-6',
  'id-card': 'M2 5h20v14H2zM10 10a2 2 0 1 1-4 0 2 2 0 1 1 4 0M5 16q3-6 6 0M14 10h5M14 14h3',
  'address-book': 'M5 3h15v18H5zM3 7h4M3 12h4M3 17h4M15 9a2 2 0 1 1-4 0 2 2 0 1 1 4 0M9 17q4-7 8 0',
  'check-square': 'M4 4h16v16H4zM7 12l4 4 6-8',
  'minus-square': 'M4 4h16v16H4zM8 12h8',
  'plus-square': 'M4 4h16v16H4zM8 12h8M12 8v8',
  square: 'M4 4h16v16H4z', exclamation: 'M12 4v10M12 19v1',
  'check-double': 'M2 12l5 5L17 6M10 14l3 3L23 6',
  'bell-slash': 'M3 3l18 18M7 7q-1 1-1 5l-2 5h13M11 4q7-1 7 8M10 20h4',
  tasks: 'M3 5l2 2 3-4M3 12l2 2 3-4M3 19l2 2 3-4M11 6h10M11 13h10M11 20h10',
  money: 'M2 6h20v12H2zM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0M5 10v4M19 10v4',
  coins: 'M3 7a6 3 0 1 1 12 0 6 3 0 1 1-12 0v8q1 3 6 3M3 11q1 3 6 3M15 7v4M10 14a6 3 0 1 1 12 0 6 3 0 1 1-12 0v4q6 6 12 0v-4',
  wallet: 'M3 7l14-4v4M3 7h17v13H3zM21 11h-6a2 2 0 0 0 0 5h6z',
  euro: 'M19 6C6-5 3 28 19 18M4 10h11M4 14h10',
  gbp: 'M18 8C18 1 7 2 9 10q2 7-4 9h14M5 12h10',
  percent: 'M5 19L19 5M9 7a2 2 0 1 1-4 0 2 2 0 1 1 4 0M19 17a2 2 0 1 1-4 0 2 2 0 1 1 4 0',
  receipt: 'M5 3h14v18l-4-2-3 2-3-2-4 2zM9 7h6M9 11h6M9 15h3',
  'calendar-plus': month + 'M8 15h8M12 12v6',
  'calendar-minus': month + 'M8 15h8',
  'calendar-times': month + 'M9 12l6 6M9 18l6-6',
  'calendar-day': month + 'M7 13h4v4H7z',
  'calendar-week': month + 'M6 13h12v4H6zM10 13v4M14 13v4',
  'area-chart': 'M3 3v18h19M6 17v-5l5-6 5 7 5-4v8z',
  'chart-line': 'M3 3v18h19M6 15l5-7 4 4 6-7',
  'chart-bar': 'M3 3v18h19M7 17v-6h3v6zM13 17V5h3v12zM19 17V9h3v8z',
  'chart-pie': 'M10 4a9 9 0 1 0 10 10H10zM14 2v8h8q-1-7-8-8z',
  pause: 'M6 4h4v16H6zM14 4h4v16h-4z', stop: 'M5 5h14v14H5z',
  smile: 'M21 12a9 9 0 11-18 0 9 9 0 0118 0M9 9v1M15 9v1M8 14q4 6 8 0',
  meh: 'M21 12a9 9 0 11-18 0 9 9 0 0118 0M9 9v1M15 9v1M8 15h8',
  frown: 'M21 12a9 9 0 11-18 0 9 9 0 0118 0M9 9v1M15 9v1M8 17q4-6 8 0',
  'file-word': page + 'M7 11l2 7 3-5 3 5 2-7',
  'file-excel': page + 'M9 11l6 7M15 11l-6 7',
  'file-powerpoint': page + 'M10 18v-8h3a2.5 2.5 0 010 5h-3',
  'file-image': page + 'M5 18l5-6 4 5 2-3 4 5M9 7v1',
  'file-text': page + 'M8 10h8M8 14h8M8 18h4',
  'paper-plane': 'M2 10l20-7-5 18-6-7-4 4v-6zM7 12L22 3 11 14',
  paperclip: 'M7 13l8-8a4 4 0 116 6l-9 9a6 6 0 01-9-9l9-9M9 11l-2 2a2 2 0 103 3l8-8',
  print: 'M6 8V3h12v5M6 17H3V8h18v9h-3M6 13h12v8H6zM17 10h1',
  camera: 'M3 7h5l2-3h4l2 3h5v13H3zM16 13a4 4 0 11-8 0 4 4 0 018 0',
  'credit-card': 'M2 5h20v14H2zM2 10h20M6 15h4',
  dollar: 'M17 7q-1-2-5-2c-7 0-7 7 0 7s7 7 0 7q-4 0-6-2M12 2v20',
  briefcase: 'M3 7h18v13H3zM9 7V4h6v3M3 12q9 4 18 0M12 13v3',
  university: 'M2 8l10-6 10 6zM5 11v7M10 11v7M14 11v7M19 11v7M2 21h20',
  'user-plus': 'M8 4a4 4 0 100 8 4 4 0 000-8M2 21q1-10 12-5l1 5M18 6v8M14 10h8',
  'user-circle': 'M21 12a9 9 0 11-18 0 9 9 0 0118 0M15 9a3 3 0 11-6 0 3 3 0 016 0M6 18q6-9 12 0',
  'sign-out': 'M10 4H4v16h6M9 12h12l-5-5M21 12l-5 5',
  'sign-in': 'M15 4h5v16h-5M3 12h12l-5-5M15 12l-5 5',
  unlock: 'M5 11h14v10H5zM9 11V7a4 4 0 018 0M12 15v2',
  'minus-circle': 'M21 12a9 9 0 11-18 0 9 9 0 0118 0M8 12h8',
  'exclamation-circle': 'M21 12a9 9 0 11-18 0 9 9 0 0118 0M12 7v6M12 16v.5',
  'thumbs-down': 'M4 14h4V4H4zM8 14l5 7q3 0 1-6h5q2 0 1-4l-2-7H8',
  ban: 'M21 12a9 9 0 11-18 0 9 9 0 0118 0M6 6l12 12',
  'chevron-up': 'M6 15l6-6 6 6', bars: 'M3 6h18M3 12h18M3 18h18',
  filter: 'M2 4h20l-8 9v6l-4 2v-8z', sort: 'M7 9l5-6 5 6zM7 15l5 6 5-6z',
  'ellipsis-h': 'M5 12h.5M12 12h.5M19 12h.5',
  'calendar-check': month + 'M8 15l3 3 5-5',
  history: 'M4 11a8 8 0 118 9q-5 0-7-4M4 5v6h6M12 8v5l3 2',
  hourglass: 'M5 3h14M5 21h14M7 3q0 7 5 9 5-2 5-9M7 21q0-7 5-9 5 2 5 9',
  map: 'M3 6l6-3 6 3 6-3v15l-6 3-6-3-6 3zM9 3v15M15 6v15',
  car: 'M3 11l3-6h12l3 6v7H3zM3 11h18M6 14h2M16 14h2M5 18v2M19 18v2',
  'check-circle': 'M21 12a9 9 0 11-18 0 9 9 0 0118 0M8 12l3 3 5-6',
  'times-circle': 'M21 12a9 9 0 11-18 0 9 9 0 0118 0M9 9l6 6M9 15l6-6',
  'thumbs-up': 'M4 10h4v10H4zM8 10l5-7q3 0 1 6h5q2 0 1 4l-2 7H8',
  'file-pdf-o': 'M5 3h10l4 4v14H5zM14 3v5h5M8 17q6-12 4-6t4 5q-6-3-8 1',
  'map-marker': 'M12 22Q4 13 5 9a7 7 0 1114 0q0 5-7 13M15 9a3 3 0 11-6 0 3 3 0 016 0',
  save: 'M5 4h11l3 3v13H5zM8 4v5h7V4M8 20v-6h8v6',
  'plus-circle': 'M12 4a8 8 0 100 16 8 8 0 000-16zM12 8v8M8 12h8',
  compass: 'M12 3a9 9 0 100 18 9 9 0 000-18zM15.500 8.500l-2 5-5 2 2-5z', shapes: 'M12 3l4 7H8zM4 14h6v6H4zM17 14a3 3 0 100 6 3 3 0 000-6z', package: 'M4 8l8-4 8 4v8l-8 4-8-4zM4 8l8 4 8-4M12 12v8', sparkle: 'M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8zM18 15l.8 2.2L21 18l-2.2.8L18 21l-.8-2.2L15 18l2.2-.8z', rocket: 'M9 15c0-6 4-11 11-11 0 7-5 11-11 11zM9 15l-3-3 3-3h3M9 15l3 3 3-3v-3M6 16c-2 1-2 4-2 4s3 0 4-2', gauge: 'M4 18a9 9 0 1116 0zM12 15l4-5', grid: 'M5 5h2v2H5zM11 5h2v2h-2zM17 5h2v2h-2zM5 11h2v2H5zM11 11h2v2h-2zM17 11h2v2h-2zM5 17h2v2H5zM11 17h2v2h-2zM17 17h2v2h-2z', tree: 'M4 4h8v4H4zM12 10h8v4h-8zM12 17h8v4h-8zM7 8v11h5M7 12h5', plug: 'M9 3v5M15 3v5M6 8h12v3a6 6 0 01-12 0zM12 17v4', help: 'M12 3a9 9 0 100 18 9 9 0 000-18zM9.500 9.500a2.500 2.500 0 113.500 2.300c-.7.400-1 .9-1 1.700M12 16.500v.5', palette: 'M12 3a9 9 0 100 18c2 0 2-1.500 1.500-2.500-.6-1.500.5-2.500 2-2.500H18c2 0 3-2 3-4 0-5-4-9-9-9zM7.500 11v.5M10 7.500V8M14.500 7.500V8M17 11v.5', phone: 'M7 3h10v18H7zM11 18h2', reset: 'M5 8a8 8 0 0114 2M19 5v5h-5M19 16a8 8 0 01-14-2M5 19v-5h5', circle: 'M12 5a7 7 0 100 14 7 7 0 000-14z', book: 'M5 4h12a2 2 0 012 2v14H7a2 2 0 01-2-2zM5 18a2 2 0 012-2h12M9 8h6', swap: 'M4 9h15l-4-4M20 15H5l4 4', cursor: 'M6 4l12 7-5 2-2 5z', chevrons: 'M11 6l-6 6 6 6M18 6l-6 6 6 6', shield: 'M12 3l8 3v6c0 5-4 8-8 9-4-1-8-4-8-9V6z', cloud: 'M7 18a4 4 0 010-8 6 6 0 0111-1 4.500 4.500 0 010 9z', server: 'M4 5h16v6H4zM4 13h16v6H4zM7 8h.5M7 16h.5', plan: 'M6 4h12v16H6zM9 8h6M9 12h6M9 16h3',
  flow: 'M4 15h4v4H4zM10 10h4v4h-4zM18 4a2 2 0 100 4 2 2 0 000-4zM6 15v-3h4M14 12h4V8', form: 'M4 4h16v16H4zM10 4v16M13 9h4M13 13h4M6.500 9H8M6.500 13H8', drawer: 'M4 4h16v16H4zM4 9.500h16M4 14.500h16M11 7h2M11 12h2M11 17h2', window: 'M4 5h16v14H4zM4 9h16M7 7h.5',
  external: 'M14 4h6v6M20 4l-9 9M18 14v6H4V6h6', undo: 'M9 14L4 9l5-5M4 9h10a6 6 0 010 12h-3', redo: 'M15 14l5-5-5-5M20 9H10a6 6 0 000 12h3', eye: 'M2 12c3-5 6-7 10-7s7 2 10 7c-3 5-6 7-10 7s-7-2-10-7zM12 9a3 3 0 100 6 3 3 0 000-6z', desktop: 'M3 4h18v12H3zM12 16v4M8 20h8', dots: 'M12 5v.5M12 12v.5M12 19v.5', tag: 'M4 4h8l8 8-8 8-8-8zM8 8v.5', grip: 'M9 5v.5M9 12v.5M9 19v.5M15 5v.5M15 12v.5M15 19v.5', columns: 'M4 5h16v14H4zM12 5v14', section: 'M4 5h16M4 9h10M4 14h16v5H4z', card: 'M4 6h16v12H4zM4 10h16', toggle: 'M8 7h8a5 5 0 010 10H8A5 5 0 018 7zM8 10a2 2 0 100 4 2 2 0 000-4z', radio: 'M12 4a8 8 0 100 16 8 8 0 000-16zM12 10a2 2 0 100 4 2 2 0 000-4z', checkbox: 'M5 5h14v14H5zM9 12l2 2 4-4', text: 'M5 6h14M12 6v13M9 19h6', number: 'M9 4L7 20M17 4l-2 16M4 9h16M3 15h16', database: 'M5 6c0-3 14-3 14 0v12c0 3-14 3-14 0zM5 6c0 3 14 3 14 0M5 12c0 3 14 3 14 0', globe: 'M12 4a8 8 0 100 16 8 8 0 000-16zM4 12h16M12 4c5 5 5 11 0 16M12 4c-5 5-5 11 0 16', key: 'M8 11a4 4 0 100 8 4 4 0 000-8zM11 12l8-8M16 7l3 3', pie: 'M12 4v8h8a8 8 0 11-8-8zM15 3a7 7 0 016 6h-6z', 'line-up': 'M4 19h16M5 15l4-5 4 3 6-8', archive: 'M4 5h16v4H4zM6 9v10h12V9M10 13h4',
  'circle-o': 'M12 3a9 9 0 100 18 9 9 0 000-18z', 'play-circle': 'M12 3a9 9 0 100 18 9 9 0 000-18zM10 8.500l5.500 3.500-5.500 3.500z', 'dot-circle': 'M12 3a9 9 0 100 18 9 9 0 000-18zM12 10a2 2 0 100 4 2 2 0 000-4zM12 11a1 1 0 100 2 1 1 0 000-2z',
  'stop-circle': 'M12 3a9 9 0 100 18 9 9 0 000-18zM9 9h6v6H9z', 'pause-circle': 'M12 3a9 9 0 100 18 9 9 0 000-18zM10 9v6M14 9v6', 'circle-large': 'M12 4a8 8 0 100 16 8 8 0 000-16zM12 5.5a6.5 6.5 0 100 13.0 6.5 6.5 0 000-13.0zM12 7a5 5 0 100 10 5 5 0 000-10zM12 8.5a3.5 3.5 0 100 7.0 3.5 3.5 0 000-7.0zM12 10a2 2 0 100 4 2 2 0 000-4zM12 11a1 1 0 100 2 1 1 0 000-2z', 'circle-o-large': 'M12 3a9 9 0 100 18 9 9 0 000-18z',
  'user-check': 'M9 12a4 4 0 100-8 4 4 0 000 8zM2 21c0-4 3-6 7-6 2 0 3.600.5 4.800 1.400M15 17l2.500 2.500L22 15', spinner: 'M12 3v4M12 17v4M3 12h4M17 12h4M5.600 5.600l2.900 2.900M15.500 15.500l2.900 2.900M5.600 18.400l2.900-2.900M15.500 8.500l2.900-2.900', share: 'M14 5l6 6-6 6M20 11h-9c-4 0-7 3-7 8',
  times: 'M6 6l12 12M18 6L6 18', check: 'M5 13l4 4L19 7', plus: 'M12 5v14M5 12h14', minus: 'M5 12h14', search: 'M11 4a7 7 0 100 14 7 7 0 000-14zM16 16l4 4', pencil: 'M4 20l1-4L16 5l3 3L8 19z', trash: 'M5 7h14M9 7V4h6v3M7 7l1 13h8l1-13',
  'arrow-left': 'M19 12H5M11 6l-6 6 6 6', 'arrow-right': 'M5 12h14M13 6l6 6-6 6', 'arrow-up': 'M12 19V5M6 11l6-6 6 6', 'arrow-down': 'M12 5v14M6 13l6 6 6-6', 'chevron-down': 'M6 9l6 6 6-6', 'chevron-right': 'M9 6l6 6-6 6', 'chevron-left': 'M15 6l-6 6 6 6', copy: 'M9 9h11v11H9zM5 15H4V4h11v1',
  user: 'M12 4a4 4 0 100 8 4 4 0 000-8zM4 21c1-5 4-7 8-7s7 2 8 7', users: 'M9 5a3.5 3.5 0 100 7 3.5 3.5 0 000-7zM2 20c1-4 3-6 7-6s6 2 7 6M16 5a3.5 3.5 0 010 7M18 14c2 1 3 3 4 6', cog: 'M10.2 5.2L10.4 2.7L13.6 2.7L13.8 5.2L15.5 5.9L17.4 4.3L19.7 6.6L18.1 8.5L18.8 10.2L21.3 10.4L21.3 13.6L18.8 13.8L18.1 15.5L19.7 17.4L17.4 19.7L15.5 18.1L13.8 18.8L13.6 21.3L10.4 21.3L10.2 18.8L8.5 18.1L6.6 19.7L4.3 17.4L5.9 15.5L5.2 13.8L2.7 13.6L2.7 10.4L5.2 10.2L5.9 8.5L4.3 6.6L6.6 4.3L8.5 5.9zM12 9a3 3 0 100 6 3 3 0 000-6z', file: 'M6 3h8l4 4v14H6zM14 3v4h4', folder: 'M3 6h6l2 2h10v11H3z', calendar: 'M4 6h16v14H4zM4 10h16M8 3v4M16 3v4', clock: 'M12 4a8 8 0 100 16 8 8 0 000-16zM12 8v4l3 2',
  envelope: 'M3 6h18v12H3zM3 7l9 7 9-7', bell: 'M6 16V11a6 6 0 0112 0v5l2 2H4zM10 21h4', flag: 'M5 21V4h13l-3 4 3 4H5', home: 'M4 11l8-7 8 7v9h-5v-6H9v6H4z', info: 'M12 4a8 8 0 100 16 8 8 0 000-16zM12 11v5M12 8v.5', warning: 'M12 4l9 16H3zM12 10v4M12 17v.5', download: 'M12 4v11M7 10l5 5 5-5M4 20h16', upload: 'M12 16V5M7 10l5-5 5 5M4 20h16', link: 'M10 14l4-4M8 11l-2 2a3.5 3.5 0 005 5l2-2M16 13l2-2a3.5 3.5 0 00-5-5l-2 2',
  star: 'M12 4l2.4 5 5.6.7-4 3.900 1 5.600-5-2.700-5 2.700 1-5.600-4-3.900 5.600-.7z', heart: 'M12 20C4 14 3 9 6 6.500c2-1.600 5-.7 6 2 1-2.700 4-3.600 6-2 3 2.500 2 7.500-6 13.500z', refresh: 'M19 8a8 8 0 10 1 6M20 4v5h-5', play: 'M7 5l11 7-11 7z', lock: 'M6 11h12v9H6zM9 11V8a3 3 0 016 0v3', list: 'M8 6h12M8 12h12M8 18h12M4 6h.5M4 12h.5M4 18h.5', table: 'M4 5h16v14H4zM4 10h16M10 10v9', sitemap: 'M9 4h6v4H9zM3 16h6v4H3zM15 16h6v4h-6zM12 8v4M6 16v-4h12v4', bolt: 'M13 3L5 14h6l-1 7 8-11h-6z', 'bar-chart': 'M5 20V11M12 20V5M19 20v-7', comment: 'M4 5h16v11H9l-5 4z', code: 'M8 7l-5 5 5 5M16 7l5 5-5 5', 'shopping-cart': 'M3 5h3l2 10h10l2-7H7M9 20h.5M17 20h.5', truck: 'M3 7h11v9H3zM14 10h4l3 3v3h-7M7 19h.5M17 19h.5', building: 'M6 21V4h12v17M10 8h1M14 8h1M10 12h1M14 12h1M10 16h4v5',
};
const ALIAS = { 'pencil-square-o-alt': 'pencil', 'pencil-square-o': 'pencil', 'share-alt': 'share',
  'file-zip': 'file-archive', 'file-zipper': 'file-archive', 'file-sound': 'file-audio', 'file-movie': 'file-video', 'files-o': 'copy', 'file-alt': 'file-text',
  'file-invoice': 'receipt', 'file-invoice-dollar': 'receipt', 'file-arrow-up': 'file-upload', 'file-arrow-down': 'file-download',
  'long-arrow-left': 'arrow-left', 'long-arrow-up': 'arrow-up', 'long-arrow-down': 'arrow-down', exchange: 'swap', 'exchange-alt': 'swap',
  'arrow-circle-o-left': 'arrow-circle-left', 'arrow-circle-o-right': 'arrow-circle-right', 'arrow-circle-o-up': 'arrow-circle-up', 'arrow-circle-o-down': 'arrow-circle-down',
  'chevron-circle-left': 'arrow-circle-left', 'chevron-circle-right': 'arrow-circle-right', 'chevron-circle-up': 'arrow-circle-up', 'chevron-circle-down': 'arrow-circle-down',
  group: 'users', people: 'users', 'user-friends': 'users', 'users-cog': 'users', 'user-cog': 'user', 'user-edit': 'user', 'user-xmark': 'user-times', 'address-card': 'id-card', 'id-badge': 'id-card',
  'calendar-alt': 'calendar', 'calendar-xmark': 'calendar-times', 'calendar-days': 'calendar-week', 'hourglass-half': 'hourglass', 'hourglass-start': 'hourglass', 'hourglass-end': 'hourglass',
  'money-bill': 'money', 'money-bill-wave': 'money', 'money-check': 'money', 'dollar-sign': 'dollar', 'euro-sign': 'euro', eur: 'euro', 'pound-sign': 'gbp',
  'chart-area': 'area-chart', 'bar-chart-o': 'bar-chart', 'chart-column': 'chart-bar', 'tachometer': 'gauge', dashboard: 'gauge',
  'triangle-exclamation': 'warning', 'circle-check': 'check-circle', 'circle-xmark': 'times-circle', 'circle-info': 'info', 'circle-exclamation': 'exclamation-circle', xmark: 'times', sync: 'refresh',
  'smile-o': 'smile', 'meh-o': 'meh', 'frown-o': 'frown',
  'file-word-o': 'file-word', 'file-excel-o': 'file-excel', 'file-powerpoint-o': 'file-powerpoint', 'file-image-o': 'file-image', 'file-text-o': 'file-text',
  'paper-plane-o': 'paper-plane', send: 'paper-plane', 'calendar-check-o': 'calendar-check', 'credit-card-alt': 'credit-card', bank: 'university', usd: 'dollar',
  'angle-left': 'chevron-left', 'angle-up': 'chevron-up', 'ellipsis-v': 'dots', 'thumbs-up-o': 'thumbs-up', 'thumbs-down-o': 'thumbs-down', 'user-circle-o': 'user-circle',
  'heart-o': 'heart', 'bell-o': 'bell', 'building-o': 'building', 'comment-o': 'comment', 'circle-o': 'circle', 'floppy-o': 'save',
  edit: 'pencil', remove: 'times', close: 'times', gear: 'cog', 'check-circle-o': 'check-circle', 'times-circle-o': 'times-circle', 'file-pdf': 'file-pdf-o', 'map-marker-alt': 'map-marker', 'exclamation-triangle': 'warning', 'info-circle': 'info', 'question-circle': 'help', 'user-o': 'user', 'envelope-o': 'envelope', 'file-o': 'file', 'calendar-o': 'calendar', 'clock-o': 'clock', 'external-link': 'external', 'long-arrow-right': 'arrow-right', 'angle-right': 'chevron-right', 'angle-down': 'chevron-down', 'trash-o': 'trash', 'star-o': 'star', comments: 'comment', 'line-chart': 'line-up', 'pie-chart': 'pie' };
export function icon(name, label) {
  const key = String(name).toLowerCase().replace(/^fa-/, '');
  const find = k => Object.hasOwn(I, k) ? I[k] : Object.hasOwn(ALIAS, k) ? I[ALIAS[k]] : null;
  // Font Awesome 4 writes outlines as -o, and Appian adds -large and -alt
  const p = find(key) || find(key.replace(/-(large|alt)$/, '')) || find(key.replace(/(-o)?(-(large|alt))?$/, ''));
  return h('svg', { class: 'icon', viewBox: '0 0 24 24', ...(label ? { role: 'img', 'aria-label': label } : { 'aria-hidden': 'true' }) }, h('path', { d: p || 'M5 5h14v14H5zM9 12h.1M12 12h.1M15 12h.1' }));
}
/** Appian names page and action icons by their Font Awesome code. These are the ones Papillon draws. */
export const PAGE_ICONS = { f015: 'home', f03a: 'list', f0ce: 'table', f0c0: 'users', f007: 'user', f013: 'cog', f002: 'search', f15b: 'file', f07b: 'folder', f073: 'calendar', f017: 'clock', f0e0: 'envelope', f0f3: 'bell', f024: 'flag', f05a: 'info', f071: 'warning', f019: 'download', f093: 'upload', f0c1: 'link', f005: 'star', f004: 'heart', f021: 'refresh', f04b: 'play', f023: 'lock', f0e8: 'sitemap', f0e7: 'bolt', f080: 'bar-chart', f201: 'line-up', f200: 'pie', f075: 'comment', f121: 'code', f07a: 'shopping-cart', f0d1: 'truck', f1ad: 'building', f040: 'pencil', f1f8: 'trash', f00c: 'check', f067: 'plus', f02b: 'tag', f1c0: 'database', f0ac: 'globe', f084: 'key', f108: 'desktop', f06e: 'eye', f187: 'archive', f08e: 'external' };
export const pageIcon = code => icon(PAGE_ICONS[code] || 'file');

const dark = c => { const [x, y, z] = [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16)); return .299 * x + .587 * y + .114 * z < 150; };
/** A site's branding as CSS variables and classes. */
export function brand(s = {}) {
  const hex = c => /^#[0-9a-f]{6}$/i.test(c || '') ? c : null, a = hex(s.accentColor);
  const vars = { '--accent': a, '--accent-ink': a && (dark(a) ? '#fff' : '#1c1a27') };
  const classes = [['b', s.buttonShape], ['i', s.inputShape], ['d', s.dialogShape], ['c', s.buttonCase]].filter(x => x[1]).map(([k, v]) => `br-${k}-${v.toLowerCase()}`);
  const p = s.cssProfile;
  for (const key of ['font', 'size', 'headingWeight', 'labelWeight', 'headingColor', 'labelColor', 'helpColor', 'linkColor']) {
    if (!p?.[key]) continue;
    vars['--profile-' + key] = key === 'font' && p.font === 'Georgia' ? 'Georgia, Cambria, "Liberation Serif", serif' : p[key];
    classes.push('pf-' + key);
  }
  return { vars, cls: classes.join(' '), hex, dark };
}

// Routing
export function go(path, replace) {
  if (!canLeave()) return;
  // Carry the Home entry through a task chain. The search itself stays in session storage.
  const { taskList, taskQuery } = history.state || {};
  const state = {};
  if (taskList && path.startsWith('/papillon/suite/tasks/')) Object.assign(state, { taskList, taskQuery });
  if (taskList && location.pathname.startsWith('/papillon/suite/tasks/') && path === '/papillon/suite/') {
    if (taskQuery) path += '?' + taskQuery;
    state.fromTasks = taskList;
  }
  history[replace ? 'replaceState' : 'pushState'](state, '', path);
  route();
}
let shown = location.href, shownState = history.state;
/** Changes this entry's state and address. Staying on the page puts these back. */
export function restate(state, url) { history.replaceState(state, '', url); shown = location.href; shownState = history.state; }
let guard = null;
/** `f` returns true while there are unsaved changes. */
export const setGuard = f => { guard = f; };
const dialogDraft = () => [...document.querySelectorAll('dialog[open]')].some(d => d.hasDraft?.());
const leavePage = dirty => !dirty || confirm('You have changes that aren’t saved. Leave anyway?');
export const canLeave = () => leavePage(guard?.());
export const link = (path, ...kids) => h('a', { href: path, onclick: e => { if (e.metaKey || e.ctrlKey || e.shiftKey || e.button) return; e.preventDefault(); go(path); } }, kids);
addEventListener('popstate', () => {
  // The browser has already changed the address: staying puts it back
  if (!leavePage(guard?.() || dialogDraft())) { history.pushState(shownState, '', shown); return; }
  guard = null; route();
});
addEventListener('beforeunload', e => { if (guard?.() || dialogDraft()) e.preventDefault(); });

export function mount(el, title, brand = 'Papillon') {
  const favicon = $('link[rel=icon]');
  if (favicon && favicon.getAttribute('href') !== '/papillon/suite/static/logo.svg') favicon.href = '/papillon/suite/static/logo.svg';
  guard = null; $('#app').style.backgroundColor = ''; $('#app').replaceChildren(...[el].flat()); document.title = title ? `${title} · ${brand}` : brand; scrollTo(0, 0);
  // On a phone the menus scroll sideways: show where we are
  for (const a of document.querySelectorAll('nav [aria-current=page]')) {
    const nav = a.closest('nav');
    if (nav.scrollWidth > nav.clientWidth) nav.scrollLeft += a.getBoundingClientRect().left - nav.getBoundingClientRect().left - (nav.clientWidth - a.offsetWidth) / 2;
  }
}
/** Papillon's own top bar, used outside sites. */
export const ICONS = () => Object.keys(I);
function environment(b) {
  const { vars, hex, dark } = brand(b), bar = hex(b.headerBackgroundColor);
  return { ...vars, '--env-bg': hex(b.backgroundColor), '--env-bar': bar, '--env-ink': bar && (dark(bar) ? '#fff' : '#1c1a27'), '--wing': hex(b.accentColor) };
}
export function environmentLogo(b) {
  return b.logoHash ? '/papillon/suite/api/branding/logo/' + encodeURIComponent(b.logoHash) : '/papillon/suite/static/logo.svg';
}
export function shell(active, body, title, cls = '', b = {}) {
  const u = session.user;
  const tab = (p, l, k) => { const a = link(p, l); if (active === k) a.setAttribute('aria-current', 'page'); return a; };
  const style = environment(b);
  mount([h('header', { class: 'top' + (style['--env-bar'] ? ' branded' : ''), style }, h('a', { class: 'brand', href: '/papillon/suite/', onclick: e => { e.preventDefault(); go('/papillon/suite/'); } }, h('img', { src: environmentLogo(b), alt: '' }), b.name || 'Papillon'),
    h('nav', { 'aria-label': 'Main' }, tab('/papillon/suite/', 'Home', 'home'), tab('/papillon/suite/news', 'News', 'news'), u.role !== 'user' && tab('/papillon/suite/design', term('designer'), 'design'), u.role === 'admin' && tab('/papillon/suite/admin', 'Admin console', 'admin')), account()),
  h('main', { class: cls, style }, body)], title);
  if (b.name) document.title = title + ' · ' + b.name;
  $('#app').style.backgroundColor = style['--env-bg'] || '';
}
const initials = n => n.split(/\s+/).filter(Boolean).map(w => w[0]).slice(0, 2).join('').toUpperCase();
export function account(options = {}) {
  const u = session.user;
  return h('details', { class: 'menu' }, h('summary', { title: u.name }, h('span', { class: 'avatar me', 'aria-hidden': 'true' }, initials(u.name || u.username)), h('span', { class: 'sr' }, 'Your account: ', u.name)), h('div', { class: 'menu-list' }, h('div', { class: 'who' }, h('strong', {}, u.name), h('span', { class: 'muted' }, u.username)),
    options.homeLink && link('/papillon/suite/', 'Home'),
    options.showProfile && h('button', { type: 'button', onclick: () => dialog('Profile', [h('strong', {}, u.name), h('p', {}, u.username), h('p', {}, u.locale || 'Default language')]) }, 'Profile'),
    options.showSettings !== false && h('button', { type: 'button', onclick: () => {
    const locale = input(u.locale, { placeholder: 'fr_CA' });
    dialog('Language', field('Locale', locale, 'Leave blank to use each translation set’s default.'), [['Cancel', () => {}], ['Save', async () => {
      await api('POST', 'locale', { locale: locale.value.trim() }); u.locale = locale.value.trim(); toast('Language saved');
    }, 'primary']]);
  } }, 'Language'),
    options.showSettings !== false && h('button', { type: 'button', onclick: () => {
      const z = zonePicker(u.zone_override);
      dialog('Time zone', field('Time zone', z, 'Currently ' + timeZone()), [['Cancel', () => {}], ['Save', async () => {
        if (!canLeave()) return false;
        await stay(api('POST', 'zone', { zone: z.value })); guard = null; location.reload();
      }, 'primary']]);
    } }, 'Time zone'),
    options.showSettings !== false && session.oauth && h('button', { type: 'button', onclick: act(async () => {
      const systems = await stay(api('GET', 'oauth'));
      const panel = dialog('Connected systems', table(['System', 'Provider', 'Access'], systems.map(x => [x.name, x.provider,
        btn(x.connected ? 'Disconnect' : 'Connect', async () => {
          const path = 'oauth/' + encodeURIComponent(x.id);
          if (x.connected) { await api('DELETE', path); panel.close(); toast('Disconnected'); return; }
          if (canLeave()) location.assign((await stay(api('POST', path, {}))).url);
        })]), 'No systems available to connect.'));
    }) }, 'Connected systems'), h('button', { type: 'button', onclick: act(async () => {
    const enabled = h('input', { type: 'checkbox', checked: (await stay(api('GET', 'task-email'))).enabled });
    dialog('Task emails', h('label', { class: 'one' }, enabled, 'Email me when I get a task'), [['Cancel', () => {}], ['Save', async () => {
      await api('POST', 'task-email', { enabled: enabled.checked }); toast('Task email preference saved');
    }, 'primary']]);
  }) }, 'Task emails'), options.showSettings !== false && h('button', { type: 'button', onclick: () => passwordBox() }, 'Change password'), options.showSettings !== false && session.twoStep && h('button', { type: 'button', onclick: setup }, 'Two-step sign-in'), h('button', { type: 'button', onclick: act(async () => {
    if (!await confirmBox('Sign out of other devices?', 'Only this browser session will stay signed in to Papillon.', 'Sign out others')) return;
    await api('POST', 'logout/others'); toast('Signed out of other devices');
  }) }, 'Sign out of other devices'), h('button', { type: 'button', onclick: act(async () => { if (!canLeave()) return; guard = null; const r = await api('POST', 'logout'); clearPage(); if (r.redirect) { sessionStorage.setItem('papillonSignedOut', '1'); location.href = r.redirect; } else go('/papillon/suite/signed-out', true); }) }, 'Sign out')));
}
document.addEventListener('click', e => document.querySelectorAll('details.menu[open]').forEach(d => { if (!d.contains(e.target) || e.target.closest('.menu-list')) d.open = false; }));

function passwordForm(done) {
  const o = input('', { type: 'password', autocomplete: 'current-password', required: true }), p = input('', { type: 'password', autocomplete: 'new-password', required: true, minlength: 10 }), err = h('p', { class: 'error', role: 'alert' });
  return h('form', { onsubmit: async e => { e.preventDefault(); err.textContent = ''; try { await api('POST', 'password', { old: o.value, new: p.value }); await done(); } catch (x) { err.textContent = x.message; } } }, field('Current password', o), field('New password', p, 'Avoid common passwords and your username.'), err, h('button', { class: 'btn primary' }, 'Change password'));
}
export function passwordBox() { const d = dialog('Change password', passwordForm(() => { d.close(); toast('Password changed. Other devices were signed out'); })); }
function setup() {
  const p = input('', { type: 'password', autocomplete: 'current-password' });
  dialog('Two-step sign-in', [h('p', {}, 'Use an authenticator app with your Papillon password. Setup signs out other devices.'), field('Current password', p)], [
    ['Cancel', () => {}], ['Set up', () => authenticate({ username: session.user.username, password: p.value, enroll: true }), 'primary']
  ]);
}
async function authenticate(credentials) {
  const finish = async ({ user, csrf, recovery }) => {
    ended = false; noticeAccepted = false; // the next person to sign in on this page sees it again
    Object.assign(session, { user, csrf });
    if (recovery?.length) {
      const d = dialog('Save your recovery codes', [h('p', {}, 'Keep these somewhere safe. Each works once and won’t be shown again.'), h('pre', {}, recovery.join('\n'))], [['Done', () => {}]]);
      d.el.addEventListener('close', () => start(), { once: true });
    } else await start();
  };
  const r = await api('POST', 'login', credentials);
  if (!r.challenge) return finish(r);
  if (credentials.enroll && !r.seed) return toast('Already set up. Contact an administrator to reset it.');
  const code = input('', { autocomplete: 'one-time-code', required: true }), err = h('p', { class: 'error', role: 'alert' });
  const d = dialog('Two-step sign-in', h('form', { onsubmit: async e => {
    e.preventDefault();
    try {
      const result = await api('POST', 'login', { ...credentials, code: code.value });
      if (!result.challenge) { d.close(); await finish(result); }
    } catch (x) { err.textContent = x.message; code.select(); }
  } }, r.seed && [h('p', {}, 'Scan this QR code or enter the key in your authenticator app.'),
    h('img', { src: 'data:image/svg+xml;base64,' + r.qr, width: 240, alt: 'Authenticator QR code' }), h('p', {}, h('code', {}, r.seed))],
    field(r.seed ? 'Authenticator code' : 'Authenticator or recovery code', code), err, h('button', { class: 'btn primary' }, 'Verify')));
  code.focus();
}
let noticeAccepted = false;
async function signIn() {
  // Single sign-on buttons first. ?signin=native always shows the password form, as in Appian
  const [o, b] = await Promise.all([api('GET', 'login/options').catch(() => ({ providers: [], passwords: true })), api('GET', 'branding').catch(() => ({}))]);
  const style = environment(b);
  const q = new URLSearchParams(location.search), native = q.get('signin') === 'native', problem = q.get('signin-error'); q.delete('signin-error');
  const back = location.pathname + (q.size ? '?' + q : ''), form = native || o.passwords || !o.providers.length;
  if (problem) history.replaceState({}, '', back);
  const u = input('', { autocomplete: 'username', required: true, autofocus: true }), p = input('', { type: 'password', autocomplete: 'current-password', required: true }), err = h('p', { class: 'error', role: 'alert' }, problem || '');
  const over = ended && h('p', { class: 'notice', role: 'status' }, 'Your session ended, so the page was cleared. Sign in to go back to it.');
  // A notice to accept first, such as a system use notice. It is shown again on every visit to this page
  if (o.notice && !noticeAccepted) return mount(h('main', { class: 'signin' + (style['--env-bg'] ? ' branded' : ''), style }, h('div', { class: 'notice-gate', role: 'dialog', 'aria-labelledby': 'notice-title' },
    h('img', { src: environmentLogo(b), alt: '', height: 56 }), h('h1', { id: 'notice-title' }, o.notice.title || 'Notice'),
    h('div', { class: 'notice-text' }, o.notice.text.split(/\n\s*\n/).map(t => h('p', {}, t.trim()))),
    h('button', { class: 'btn primary wide', autofocus: true, onclick: () => { noticeAccepted = true; signIn(); } }, o.notice.button || 'I agree'))), o.notice.title || 'Notice');
  const sso = o.providers.map(x => h('a', { class: 'btn wide' + (form ? '' : ' primary'), href: `/papillon/suite/auth/${x.kind}/${encodeURIComponent(x.id)}?back=${encodeURIComponent(back)}${o.notice ? '&accepted=1' : ''}` }, 'Sign in with ' + x.name));
  mount(h('main', { class: 'signin' + (style['--env-bg'] ? ' branded' : ''), style }, h('form', { onsubmit: async e => { e.preventDefault(); err.textContent = ''; try { await authenticate({ username: u.value, password: p.value, ...(o.notice && { accepted: true }) }); } catch (x) { err.textContent = x.message; p.value = ''; p.focus(); } } },
    h('img', { src: environmentLogo(b), alt: '', height: 56 }), h('h1', {}, b.name || 'Papillon'), over, sso, sso.length > 0 && form && h('p', { class: 'muted or' }, 'or'), form && [field('Username', u), field('Password', p)], err, form && h('button', { class: 'btn primary wide' }, 'Sign in'))), 'Sign in');
  if (b.name) document.title = 'Sign in · ' + b.name;
  if (form) u.focus();
}

/** The parts of this page's address after /suite. The browser sample has a folder in front of it. */
export const where = () => location.pathname.replace(/^.*?\/suite(?=\/|$)/, '').split('/').filter(Boolean).map(decodeURIComponent);
let routing = 0, places = 0, leaving = false;
/** Tells a page being loaded whether the person has already gone to another one. Call it before the first await. */
export const visit = () => { const mine = routing; return () => { if (mine !== routing) throw new Left('This page was left'); }; };
/** The same for a dialog or a menu, which stays valid while its page only refreshes. */
export const onPage = () => { const mine = places; return () => { if (mine !== places) throw new Left('This page was left'); }; };
/** Waits for an answer, and stops there if the person has gone to another page meanwhile: what follows would open or change something on that one. */
export async function stay(answer) { const here = onPage(), x = await answer; here(); return x; }
addEventListener('pagehide', () => { leaving = true; });
addEventListener('pageshow', () => { leaving = false; });
addEventListener('unhandledrejection', e => { if (e.reason instanceof Left) e.preventDefault(); });
export async function route() {
  // A dialog belongs to the page that opened it. It stays when that page only refreshes, for example behind an import's result
  if (location.href !== shown) { places++; document.querySelectorAll('dialog[open]').forEach(d => d.close()); }
  guard = null; shown = location.href; shownState = history.state;
  const mine = ++routing;
  if (!session.user && sessionStorage.getItem('papillonSignedOut')) history.replaceState({}, '', '/papillon/suite/signed-out');
  sessionStorage.removeItem('papillonSignedOut');
  const marker = JSON.stringify([session.user?.username, session.signIn?.at]);
  if (session.user && session.signIn && sessionStorage.getItem('papillonLogin') !== marker) {
    sessionStorage.setItem('papillonLogin', marker);
    const { at, failed } = session.signIn;
    toast((at ? 'Last sign-in at ' + new Date(at).toLocaleString() : 'First sign-in') + ', ' + failed + ' failed attempts ' + (at ? 'since' : 'before sign-in'));
  }
  if (!session.user && location.pathname === '/papillon/suite/signed-out') {
    return mount(h('main', { class: 'signin' }, h('div', {}, h('h1', {}, 'Signed out'),
      h('p', {}, 'Your Papillon session has ended.'), btn('Sign in again', () => go('/papillon/suite/', true)))), 'Signed out');
  }
  if (!session.user) return signIn();
  if (session.user.must_change) return mount(h('main', { class: 'signin' }, h('div', {}, h('h1', {}, 'Choose a password'), h('p', {}, 'Choose your own password to go on. A one-time password works only once, and an old one can expire.'), passwordForm(async () => { session.user.must_change = false; route(); }))), 'Choose a password');
  const seg = where();
  try {
    // Designer used to be called Studio
    if (seg[0] === 'studio') { history.replaceState({}, '', location.pathname.replace('/studio', '/design').replace('/design/all', '/design/objects') + location.search); seg[0] = 'design'; if (seg[1] === 'all') seg[1] = 'objects'; }
    if (seg[0] === 'design') return await (await import('./studio.js')).open(seg.slice(1));
    if (seg[0] === 'admin') return await (await import('./admin.js')).open(seg.slice(1));
    return await (await import('./run.js')).open(seg);
  } catch (e) {
    // A page left before it finished loading: its error belongs to no one
    if (mine !== routing || leaving || e instanceof Left) return;
    if (e instanceof ApiError && (e.code === 0 || e.code >= 500)) {
      return shell('', h('div', { class: 'oops' }, loadProblem('this page', route), problemDetails(e.message), btn('Go to Home', () => go('/papillon/suite/'))), 'Problem');
    }
    if (e.code !== 401) { console.error(e); shell('', h('div', { class: 'oops' }, h('h1', {}, 'This page can’t be shown'), h('p', {}, e.message), btn('Go to Home', () => go('/papillon/suite/'))), 'Problem'); } }
}
// The system's marking, such as CUI, in a bar at the top and bottom of every page. Portals are public and don't show it
async function boot() {
  let m = null;
  try {
    const data = await api('GET', 'boot');
    setTerminology(data.terminology);
    m = data.marking;
  } catch (e) { console.error(e); }
  document.querySelectorAll('.marking').forEach(e => e.remove());
  document.documentElement.classList.toggle('marked', !!m);
  if (!m) return;
  const bar = place => h('div', { class: 'marking ' + place, role: place === 'top' ? 'banner' : 'contentinfo', 'aria-label': 'System marking', style: { background: m.background, color: m.color } }, m.text);
  document.body.prepend(bar('top')); document.body.append(bar('bottom'));
}
async function start() {
  // Portals are public: no one signs in
  session.portalZone = null;
  if (location.pathname.startsWith('/papillon/suite/portal/')) return (await import('./run.js')).portal();
  await boot();
  let known = true;
  try { Object.assign(session, await api('GET', 'me')); } catch (e) { known = e.code === 401; if (!known) toast(e.message, true); session.user = null; }
  // A session can end while no page is open. The next person shouldn't find the last one's searches
  try {
    if (known) for (const k of Object.keys(sessionStorage)) if (k.startsWith('pp-list-') && JSON.parse(sessionStorage.getItem(k)).user !== session.user?.username) sessionStorage.removeItem(k);
  } catch { /* storage disabled */ }
  await route(); }
start();

// The two monitoring surfaces use the same snapshot and stale-write check.
export function repairButton(p, reload) {
  if (p.held || !['active', 'paused'].includes(p.status)) return null;
  return btn('Repair', async () => {
    const here = onPage(), url = 'processes/' + p.id + '/repair', x = await api('GET', url);
    const { typeName } = await import("./studio.js");
    here();
    const edits = new Map(), choices = h('div'), details = h('div');
    const inputs = x.variables.map(v => {
      const original = JSON.stringify(v.value), box = input(original, { oninput: () => {
        if (box.value === original) edits.delete(v.name);
        else edits.set(v.name, box.value);
      } });
      return field(v.name + ' (' + typeName(v.type) + ')', box);
    });
    let action, path, selected;
    const step = select(x.tokens.map(t => [String(t.id), t.name + ' · ' + t.state + ' #' + t.id]), String(x.tokens[0]?.id), { onchange: show });
    function show() {
      const t = selected = x.tokens.find(t => String(t.id) === step.value);
      action = select([['edit', 'Save values only'], ...(t && ['rule', 'error'].includes(t.state) ? [['resume', 'Resume']] : []),
        ...(t ? [['skip', 'Skip node'], ['restart', 'Restart node']] : [])], 'edit', { onchange: explain });
      path = select([['', 'Choose a flow'], ...(t?.paths || []).map(([id, label]) => [String(id), label])], '');
      function explain() {
        fill(details, action.value === 'skip' && t.paths.length > 0 && field('Continue to', path),
          ['skip', 'restart'].includes(action.value) && h('p', { class: 'notice' },
            t.state === 'join' ? 'This releases a join without all incoming paths. ' : 'This closes the current task or synchronous subprocess. ', action.value === 'skip' ? 'Outputs are skipped.' : 'Running a step again can repeat external effects.'));
      }
      fill(choices, t?.error && h('p', { class: 'error' }, t.error), field('Action', action), details);
      explain();
    }
    show();
    // Saving the model doesn't change processes that already run, so trying again fails the same way
    const older = x.latest > x.version && h('p', { class: 'notice' }, `This process runs version ${x.version} of its model, and version ${x.latest} is published. Changes to the model don’t reach it until ${session.user.role === 'admin' ? 'you upgrade it with the Upgrade button.' : 'an administrator upgrades it.'}`);
    dialog('Repair process ' + p.id, [h('h3', {}, p.name), older, x.tokens.length > 0 && field('Step', step), choices,
      h('h3', {}, 'Process variables'), h('p', { class: 'muted' }, 'Use JSON values such as 42, true, "text", "2026-12-17", [1,2] or null. Quote usernames and document, group or folder IDs. For a list use ["id1","id2"]. Changes apply before the selected action.'), inputs],
    [['Cancel', () => {}], ['Apply', async () => {
      const variables = Object.fromEntries([...edits].map(([k, raw]) => {
        try { return [k, JSON.parse(raw)]; } catch { throw new Error('Enter valid JSON for ' + k); }
      }));
      const done = await api('POST', url, { revision: x.revision, variables, action: action.value, token: selected?.joinNode == null ? selected?.id : null, joinNode: selected?.joinNode, path: action.value === 'skip' && path.value ? +path.value : null });
      const again = ['resume', 'restart'].includes(action.value) && done.stopped?.find(t => t.name === selected?.name);
      if (again) toast(`Tried again, but “${again.name}” stopped again: ${again.error}`, true); else toast('Process updated');
      here(); reload();
    }, 'primary']]);
  }, 'small');
}

// A snapshot, like the surrounding process page. Older servers send only the three-column log.
export function processSteps(x) {
  const format = new Intl.DateTimeFormat(undefined, { timeZone: timeZone(), dateStyle: 'short', timeStyle: 'medium' });
  const when = t => t != null && Number.isFinite(+new Date(t)) ? format.format(new Date(t)) : '–';
  const now = Date.now();
  const waiting = s => s.finished != null ? s.result : ['assigned', 'accepted'].includes(s.result) && s.people?.length ? 'Waiting for ' + s.people.join(', ')
    : s.child ? `Waiting for the subprocess ${s.child.name} (process ${s.child.id})`
      : s.result === 'timer' ? 'Waiting' + (s.due ? ' until ' + when(s.due) : '') : s.result === 'message' ? 'Waiting for a message' : s.result;
  // While the process is stopped, the reason of its newest failed step is open
  const stopped = x.status === 'paused' && (x.steps || []).findLast(s => s.result === 'error');
  const rows = (x.steps || []).map(s => {
    const ms = s.started == null || (s.finished == null && s.result === 'error') ? null : Math.max(0, (s.finished ?? now) - s.started);
    const elapsed = ms == null ? '–' : ms < 1000 ? ms + ' ms' : ms < 60000 ? (ms / 1000).toFixed(2) + ' s' :
      Math.floor(ms / 3600000) + ' h ' + Math.floor(ms / 60000) % 60 + ' min ' + Math.floor(ms / 1000) % 60 + ' s';
    const run = s.instance ? 'Copy ' + s.instance.join(' of ') + (s.batch ? ' · batch ' + s.batch : '') : s.round ? 'Round ' + s.round : '';
    const handoffs = (s.handoffs || []).map(a => h('div', { class: 'muted' }, when(a.at), ' · ', a.by,
      a.action === 'task-return' ? ' returned it' : a.action === 'task-accept' ? ' accepted it' : a.action === 'task-cancel' ? ' cancelled it' : ' passed it to ' + a.to));
    return [[s.name || 'Step ' + s.node, run && h('div', { class: 'muted' }, run)],
      [s.detail ? problemDetails(s.detail, s.result === 'error' ? 'Step failed' : s.result, s === stopped) : waiting(s),
        s.due && s.result !== 'timer' && h('div', { class: 'muted' }, 'Due ' + when(s.due))],
      when(s.started), when(s.finished), elapsed, [s.actor || '–', ...handoffs]];
  });
  const log = x.state.log || [];
  const old = () => listTable(['Step', 'Result'], log.map(([node, result, text]) => [
    result === 'error' ? 'Step ' + node : text, result === 'error' ? problemDetails(text, 'Step failed') : result]));
  if (!rows.length) return old();
  return h('div', {}, listTable(['Step', 'Result', 'Started', 'Finished', 'Duration', 'Who'], rows),
    x.stepsTrimmed && h('p', { class: 'muted' }, 'This process has more steps. The latest 2,000 are shown.'),
    log.length > 0 && h('details', {}, h('summary', {}, 'Recent log (includes steps from older servers)'), old()));
}
