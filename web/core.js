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
export class ApiError extends Error { constructor(m, code, at) { super(m); this.code = code; this.at = at; } }
export async function api(method, path, body) {
  const form = body instanceof FormData;
  let r;
  try {
    r = await fetch('/suite/api/' + path, { method, headers: { ...(body && !form && { 'content-type': 'application/json' }), ...(session.csrf && { 'x-csrf': session.csrf }) }, body: form ? body : body && JSON.stringify(body) });
  } catch { throw new ApiError('Papillon isn’t answering. Check your connection and try again.', 0); }
  const t = await r.text();
  let j; try { j = JSON.parse(t); } catch { j = t; }
  if (r.status === 401 && path !== 'login' && path !== 'me') { session.user = null; go(location.pathname + location.search, true); throw new ApiError('Please sign in again', 401); }
  if (!r.ok) throw new ApiError(j?.error || `Something went wrong (${r.status})`, r.status, j?.at);
  return j;
}

export function toast(m, bad) {
  let t = $('#toasts') || document.body.appendChild(h('div', { id: 'toasts', role: 'status' }));
  const e = h('div', { class: 'toast' + (bad ? ' bad' : '') }, m);
  t.append(e); setTimeout(() => e.remove(), bad ? 9000 : 3500);
}
/** Runs an action from a button, showing any problem. */
export const act = f => async ev => { const b = ev?.currentTarget; if (b?.tagName === 'BUTTON') b.disabled = true; try { return await f(ev); } catch (e) { toast(e.message, true); } finally { if (b?.tagName === 'BUTTON') b.disabled = false; } };

export function dialog(title, body, buttons = [], cls = '') {
  const d = h('dialog', { class: 'dialog ' + cls, 'aria-label': title });
  const close = () => { d.close(); d.remove(); };
  d.append(h('header', {}, h('h2', {}, title), h('button', { class: 'icon-btn', 'aria-label': 'Close', onclick: close, type: 'button' }, icon('times'))), h('div', { class: 'dialog-body' }, body),
    ...(buttons.length ? [h('footer', {}, buttons.map(([label, fn, kind]) => h('button', { type: 'button', class: 'btn ' + (kind || ''), onclick: act(async () => { if (await fn() !== false) close(); }) }, label)))] : []));
  d.addEventListener('close', () => d.remove());
  document.body.append(d); d.showModal();
  return { close, el: d };
}
export const confirmBox = (title, text, label = 'Continue') => new Promise(ok => { const d = dialog(title, h('p', {}, text), [['Cancel', () => ok(false)], [label, () => ok(true), 'danger']]); d.el.addEventListener('close', () => ok(false)); });

let n = 0;
export const uid = () => 'i' + ++n;
/** A labelled control for Papillon's own screens. */
export function field(label, control, hint) { const id = control.id || (control.id = uid()); return h('div', { class: 'f' }, h('label', { for: id }, label), control, hint && h('small', {}, hint)); }
export const input = (value = '', p = {}) => h('input', { type: 'text', value, autocomplete: 'off', ...p });
export const select = (options, value, p = {}) => h('select', { ...p }, options.map(o => { const [v, l] = Array.isArray(o) ? o : [o, o]; return h('option', { value: v, selected: v === value }, l); }));
export const btn = (label, fn, cls = '', p = {}) => h('button', { type: 'button', class: 'btn ' + cls, onclick: act(fn), ...p }, label);
export const ago = t => { if (!t) return 'never'; const s = (Date.now() - new Date(t)) / 1000; return s < 60 ? 'just now' : s < 3600 ? `${Math.floor(s / 60)} min ago` : s < 86400 ? `${Math.floor(s / 3600)} h ago` : new Date(t).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' }); };
export function table(heads, rows, empty = 'Nothing here yet.') {
  if (!rows.length) return h('p', { class: 'empty' }, empty);
  return h('div', { class: 'scroll' }, h('table', { class: 'table' }, h('thead', {}, h('tr', {}, heads.map(x => h('th', { scope: 'col' }, x)))), h('tbody', {}, rows.map(r => h('tr', {}, r.map(c => h('td', {}, c)))))));
}

// Line icons drawn for Papillon, 24 x 24
const I = {
  times: 'M6 6l12 12M18 6L6 18', check: 'M5 13l4 4L19 7', plus: 'M12 5v14M5 12h14', minus: 'M5 12h14', search: 'M11 4a7 7 0 100 14 7 7 0 000-14zM16 16l4 4', pencil: 'M4 20l1-4L16 5l3 3L8 19z', trash: 'M5 7h14M9 7V4h6v3M7 7l1 13h8l1-13',
  'arrow-left': 'M19 12H5M11 6l-6 6 6 6', 'arrow-right': 'M5 12h14M13 6l6 6-6 6', 'arrow-up': 'M12 19V5M6 11l6-6 6 6', 'arrow-down': 'M12 5v14M6 13l6 6 6-6', 'chevron-down': 'M6 9l6 6 6-6', 'chevron-right': 'M9 6l6 6-6 6', copy: 'M9 9h11v11H9zM5 15H4V4h11v1',
  user: 'M12 4a4 4 0 100 8 4 4 0 000-8zM4 21c1-5 4-7 8-7s7 2 8 7', users: 'M9 5a3.5 3.5 0 100 7 3.5 3.5 0 000-7zM2 20c1-4 3-6 7-6s6 2 7 6M16 5a3.5 3.5 0 010 7M18 14c2 1 3 3 4 6', cog: 'M12 9a3 3 0 100 6 3 3 0 000-6zM12 2v4M12 18v4M2 12h4M18 12h4M5 5l3 3M16 16l3 3M19 5l-3 3M8 16l-3 3', file: 'M6 3h8l4 4v14H6zM14 3v4h4', folder: 'M3 6h6l2 2h10v11H3z', calendar: 'M4 6h16v14H4zM4 10h16M8 3v4M16 3v4', clock: 'M12 4a8 8 0 100 16 8 8 0 000-16zM12 8v4l3 2',
  envelope: 'M3 6h18v12H3zM3 7l9 7 9-7', bell: 'M6 16V11a6 6 0 0112 0v5l2 2H4zM10 21h4', flag: 'M5 21V4h13l-3 4 3 4H5', home: 'M4 11l8-7 8 7v9h-5v-6H9v6H4z', info: 'M12 4a8 8 0 100 16 8 8 0 000-16zM12 11v5M12 8v.5', warning: 'M12 4l9 16H3zM12 10v4M12 17v.5', download: 'M12 4v11M7 10l5 5 5-5M4 20h16', upload: 'M12 16V5M7 10l5-5 5 5M4 20h16', link: 'M10 14l4-4M8 11l-2 2a3.5 3.5 0 005 5l2-2M16 13l2-2a3.5 3.5 0 00-5-5l-2 2',
  star: 'M12 4l2.4 5 5.6.7-4 3.900 1 5.600-5-2.700-5 2.700 1-5.600-4-3.900 5.600-.7z', heart: 'M12 20C4 14 3 9 6 6.500c2-1.600 5-.7 6 2 1-2.700 4-3.600 6-2 3 2.500 2 7.500-6 13.500z', refresh: 'M19 8a8 8 0 10 1 6M20 4v5h-5', play: 'M7 5l11 7-11 7z', lock: 'M6 11h12v9H6zM9 11V8a3 3 0 016 0v3', list: 'M8 6h12M8 12h12M8 18h12M4 6h.5M4 12h.5M4 18h.5', table: 'M4 5h16v14H4zM4 10h16M10 10v9', sitemap: 'M9 4h6v4H9zM3 16h6v4H3zM15 16h6v4h-6zM12 8v4M6 16v-4h12v4', bolt: 'M13 3L5 14h6l-1 7 8-11h-6z', 'bar-chart': 'M5 20V11M12 20V5M19 20v-7', comment: 'M4 5h16v11H9l-5 4z', code: 'M8 7l-5 5 5 5M16 7l5 5-5 5', 'shopping-cart': 'M3 5h3l2 10h10l2-7H7M9 20h.5M17 20h.5', truck: 'M3 7h11v9H3zM14 10h4l3 3v3h-7M7 19h.5M17 19h.5', building: 'M6 21V4h12v17M10 8h1M14 8h1M10 12h1M14 12h1M10 16h4v5',
};
const ALIAS = { edit: 'pencil', remove: 'times', close: 'times', gear: 'cog', 'check-circle': 'check', 'plus-circle': 'plus', 'times-circle': 'times', 'exclamation-triangle': 'warning', 'exclamation-circle': 'info', 'info-circle': 'info', 'question-circle': 'info', save: 'download', 'user-o': 'user', 'envelope-o': 'envelope', 'file-text': 'file', 'file-o': 'file', 'calendar-o': 'calendar', 'clock-o': 'clock', 'external-link': 'link', 'long-arrow-right': 'arrow-right', 'angle-right': 'chevron-right', 'angle-down': 'chevron-down', 'trash-o': 'trash', 'star-o': 'star', comments: 'comment', 'line-chart': 'bar-chart', 'pie-chart': 'bar-chart' };
export function icon(name, label) {
  const p = I[name] || I[ALIAS[name]];
  return h('svg', { class: 'icon', viewBox: '0 0 24 24', ...(label ? { role: 'img', 'aria-label': label } : { 'aria-hidden': 'true' }) }, h('path', { d: p || 'M12 10a2 2 0 100 4 2 2 0 000-4z' }));
}

// Routing
export function go(path, replace) { if (!canLeave()) return; history[replace ? 'replaceState' : 'pushState']({}, '', path); route(); }
let guard = null;
/** `f` returns true while there are unsaved changes. */
export const setGuard = f => { guard = f; };
const canLeave = () => !guard?.() || confirm('You have changes that aren’t saved. Leave anyway?');
export const link = (path, ...kids) => h('a', { href: path, onclick: e => { if (e.metaKey || e.ctrlKey || e.shiftKey || e.button) return; e.preventDefault(); go(path); } }, kids);
addEventListener('popstate', () => { guard = null; route(); });
addEventListener('beforeunload', e => { if (guard?.()) e.preventDefault(); });

export function mount(el, title) { guard = null; $('#app').replaceChildren(...[el].flat()); document.title = title ? `${title} · Papillon` : 'Papillon'; scrollTo(0, 0); }
/** Papillon's own top bar, used outside sites. */
export function shell(active, body, title, cls = '') {
  const u = session.user;
  const tab = (p, l, k) => { const a = link(p, l); if (active === k) a.setAttribute('aria-current', 'page'); return a; };
  mount([h('header', { class: 'top' }, h('a', { class: 'brand', href: '/suite/', onclick: e => { e.preventDefault(); go('/suite/'); } }, h('img', { src: '/suite/static/logo.svg', alt: '' }), 'Papillon'),
    h('nav', { 'aria-label': 'Main' }, tab('/suite/', 'Home', 'home'), u.role !== 'user' && tab('/suite/studio', 'Studio', 'studio'), u.role === 'admin' && tab('/suite/admin', 'Admin console', 'admin')), account()),
  h('main', { class: cls }, body)], title);
}
export function account() {
  const u = session.user;
  return h('details', { class: 'menu' }, h('summary', {}, icon('user'), u.name), h('div', { class: 'menu-list' }, h('div', { class: 'muted' }, u.username), h('button', { type: 'button', onclick: () => passwordBox() }, 'Change password'), h('button', { type: 'button', onclick: act(async () => { if (!canLeave()) return; guard = null; await api('POST', 'logout'); session.user = null; session.csrf = null; go('/suite/'); }) }, 'Sign out')));
}
document.addEventListener('click', e => document.querySelectorAll('details.menu[open]').forEach(d => { if (!d.contains(e.target) || e.target.closest('.menu-list')) d.open = false; }));

function passwordForm(done) {
  const o = input('', { type: 'password', autocomplete: 'current-password', required: true }), p = input('', { type: 'password', autocomplete: 'new-password', required: true, minlength: 10 }), err = h('p', { class: 'error', role: 'alert' });
  return h('form', { onsubmit: async e => { e.preventDefault(); err.textContent = ''; try { await api('POST', 'password', { old: o.value, new: p.value }); await done(); } catch (x) { err.textContent = x.message; } } }, field('Current password', o), field('New password', p, 'At least 10 characters'), err, h('button', { class: 'btn primary' }, 'Change password'));
}
function passwordBox() { const d = dialog('Change password', passwordForm(() => { d.close(); toast('Password changed. Other devices were signed out'); })); }
function signIn() {
  const u = input('', { autocomplete: 'username', required: true, autofocus: true }), p = input('', { type: 'password', autocomplete: 'current-password', required: true }), err = h('p', { class: 'error', role: 'alert' });
  mount(h('main', { class: 'signin' }, h('form', { onsubmit: async e => { e.preventDefault(); err.textContent = ''; try { const r = await api('POST', 'login', { username: u.value, password: p.value }); Object.assign(session, r); await start(); } catch (x) { err.textContent = x.message; p.value = ''; p.focus(); } } },
    h('img', { src: '/suite/static/logo.svg', alt: '', width: 56 }), h('h1', {}, 'Papillon'), field('Username', u), field('Password', p), err, h('button', { class: 'btn primary wide' }, 'Sign in'))), 'Sign in');
  u.focus();
}

export async function route() {
  guard = null;
  if (!session.user) return signIn();
  if (session.user.must_change) return mount(h('main', { class: 'signin' }, h('div', {}, h('h1', {}, 'Choose a password'), h('p', {}, 'Your current one was made by an administrator.'), passwordForm(async () => { session.user.must_change = false; route(); }))), 'Choose a password');
  const seg = location.pathname.split('/').filter(Boolean).slice(1).map(decodeURIComponent);
  try {
    if (seg[0] === 'studio') return await (await import('./studio.js')).open(seg.slice(1));
    if (seg[0] === 'admin') return await (await import('./admin.js')).open(seg.slice(1));
    return await (await import('./run.js')).open(seg);
  } catch (e) { if (e.code !== 401) { console.error(e); shell('', h('div', { class: 'oops' }, h('h1', {}, 'This page can’t be shown'), h('p', {}, e.message), btn('Go to Home', () => go('/suite/'))), 'Problem'); } }
}
async function start() { try { Object.assign(session, await api('GET', 'me')); } catch (e) { if (e.code !== 401) toast(e.message, true); session.user = null; } await route(); }
start();
