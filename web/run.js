// Where people use apps: home, sites, records, tasks and start forms.
import { h, api, shell, mount, link, icon, go, session, account, dialog, toast, ago, btn, pageIcon } from './core.js';
import { runScreen } from './render.js';

let live = null;
const enc = encodeURIComponent;
export async function open(seg) {
  live?.stop(); live = null;
  const [a, ...r] = seg;
  if (a === 'sites') return site(r);
  if (a === 'tasks' && r[0]) return lone({ kind: 'task', id: +r[0] }, 'home', 'Task finished');
  if (a === 'start' && r[0]) return lone({ kind: 'start', model: r[0] }, 'home', 'Started');
  if (a === 'records' && r[1]) return record(r, null);
  return home();
}
const taskList = t => t.length ? h('div', { class: 'scroll' }, h('table', { class: 'table' }, h('thead', {}, h('tr', {}, ['Task', 'From', 'Waiting since'].map(x => h('th', { scope: 'col' }, x)))), h('tbody', {}, t.map(x => h('tr', {}, h('td', {}, link('/suite/tasks/' + x.id, x.name)), h('td', {}, x.process), h('td', {}, ago(x.at))))))) : h('p', { class: 'muted' }, 'Nothing is waiting for you.');
async function home() {
  const d = await api('GET', 'home');
  shell('home', [h('div', { class: 'head' }, h('h1', {}, 'Home')),
    h('section', { class: 'block' }, h('h2', {}, `Your tasks${d.tasks.length ? ` (${d.tasks.length})` : ''}`), taskList(d.tasks)),
    h('section', { class: 'block' }, h('h2', {}, 'Apps'), d.sites.length ? h('div', { class: 'apps' }, d.sites.map(s => { const a = link('/suite/sites/' + enc(s.url), h('strong', {}, s.name), s.description && h('p', {}, s.description)); a.className = 'app-link'; return a; })) : h('p', { class: 'muted' }, session.user.role === 'user' ? 'You don’t have access to any apps yet. Ask an administrator.' : 'No sites yet. Build or import an application in Studio.'))], 'Home');
}
/** Links inside a screen, relative to the site it runs in. */
const nav = (base, extra = {}) => ({ to: go, recordPath: (t, id) => `${base}/record/${enc(t ?? '')}/${enc(id ?? '')}`.replace('/suite/records/record/', '/suite/records/'), ...extra });
async function lone(src, active, done) {
  const box = h('div', { class: 'screen' });
  const o = await api('POST', 'screen', src);
  shell(active, box, o.title);
  live = runScreen(box, o, { go: nav('/suite/records'), done: () => { toast(done); go('/suite/'); } });
}
function actionBar(list, src, after) {
  return list?.length ? h('div', { class: 'btn-row' }, list.map(a => btn(a.title, async () => {
    const box = h('div', { class: 'screen' }), o = await api('POST', 'screen', { kind: 'start', model: a.target, action: a.uuid, ...src });
    const d = dialog(a.title, box, [], 'big'), s = runScreen(box, o, { go: nav('/suite/records'), done: () => { d.close(); toast(`${a.title}: done`); after(); } });
    d.el.addEventListener('close', () => s.stop());
  }, 'primary'))) : null;
}
async function record([type, id, view], base) {
  const b = base || '/suite/records', key = /^\d+$/.test(id) ? +id : id, box = h('div', { class: 'screen' });
  const o = await api('POST', 'screen', { kind: 'record', type, id: key, view });
  const vs = o.record.views, here = `${base ? base + '/record' : b}/${enc(type)}/${enc(id)}`;
  const body = [h('div', { class: 'head' }, h('h1', {}, o.title), actionBar(o.record.actions, { recordType: type, id: key }, () => go(location.pathname, true))),
    vs.length > 1 && h('div', { class: 'tabs' }, h('div', { role: 'tablist' }, vs.map((v, i) => h('button', { type: 'button', role: 'tab', 'aria-selected': String(view ? v.url === view : !i), onclick: () => go(`${here}/${enc(v.url)}`) }, v.name)))), box];
  if (!base) shell('home', body, o.title);
  live = runScreen(box, o, { go: nav(b), done: () => {} });
  return { body, title: o.title };
}
async function site([stub, ...r]) {
  const s = await api('GET', 'site/' + enc(stub)), base = '/suite/sites/' + enc(stub);
  const page = r[0] === 'page' ? r[1] : s.pages[0]?.url;
  if (r[0] !== 'page' && page) return go(`${base}/page/${enc(page)}`, true);
  let body, title = s.name;
  const at = `${base}/page/${enc(page ?? '')}`;
  if (!page) body = h('p', { class: 'muted' }, 'This site has no pages you can see.');
  else if (r[2] === 'record') ({ body, title } = await record(r.slice(3), at));
  else {
    const box = h('div', { class: 'screen' }), o = await api('POST', 'screen', { kind: 'page', site: stub, page });
    title = o.title;
    const bar = o.record && actionBar(o.record.actions, { recordType: o.record.type }, () => go(at, true));
    body = [bar && h('div', { class: 'head' }, h('span', {}), bar), box];
    live = runScreen(box, o, { go: nav(at, { page: n => { const p = s.pages.find(x => x.name === n); if (p) go(`${base}/page/${enc(p.url)}`); } }), done: () => { toast('Sent'); go(`${base}/page/${enc(s.pages.find(p => p.url !== page)?.url ?? page)}`); } });
  }
  const hex = c => /^#[0-9a-f]{6}$/i.test(c || '') ? c : null, accent = hex(s.style.accentColor), dark = c => { const [x, y, z] = [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16)); return .299 * x + .587 * y + .114 * z < 150; };
  const head = hex(s.style.headerBackgroundColor);
  mount(h('div', { style: { display: 'contents', '--accent': accent && dark(accent) ? accent : null } }, h('header', { class: 'top', style: head && dark(head) ? { background: head } : null }, h('a', { class: 'brand', href: '/suite/', title: 'All apps', onclick: e => { e.preventDefault(); go('/suite/'); } }, h('img', { src: '/suite/static/logo.svg', alt: 'Home' }), s.name), h('nav', { 'aria-label': 'Pages' }, s.pages.map(p => { const a = link(`${base}/page/${enc(p.url)}`, p.icon && pageIcon(p.icon), p.name); if (p.url === page) a.setAttribute('aria-current', 'page'); return a; })), account()), h('main', {}, h('div', { class: 'page-' + (s.pages.find(p => p.url === page)?.width || 'wide').toLowerCase() }, body))), title);
}
