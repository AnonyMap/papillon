import { term, product } from './terms.js';
// Papillon Designer: the frame around every page, object editors, and the windows objects share.
import { where, visit, onPage, stay, Left, timeZone, fill, $, h, api, mount, link, icon, go, dialog, field, input, select, btn, toast, act, ago, table, settingReview, confirmBox, session, setGuard, uid, popMenu, account, lastUse } from './core.js';
import { exprEditor, catalog, forgetNames } from './expr.js';
import { describe } from './plan.js';
import * as V from './views.js';

export const KIND = { portal: 'Portal', processReport: 'Process Report', application: 'Application', rule: 'Expression Rule', interface: 'Interface', constant: 'Constant', decision: 'Decision', integration: 'Integration', get aiSkill() { return term('aiSkill'); }, connectedSystem: 'Connected System', recordType: 'Record Type', processModel: 'Process Model', site: 'Site', webApi: 'Web API', group: 'Group', groupType: 'Group Type', rulesFolder: 'Rule Folder', folder: 'Folder', processModelFolder: 'Process Model Folder', document: 'Document', dataStore: 'Data Store', datatype: 'Data Type', report: 'Report', translationSet: 'Translation Set', tempoFeed: 'Feed', communityKnowledgeCenter: 'Knowledge Center' };
const ICON = { portal: 'window', processReport: 'list', application: 'shapes', rule: 'code', interface: 'form', constant: 'tag', decision: 'table', integration: 'plug', aiSkill: 'sparkle', connectedSystem: 'server', recordType: 'drawer', processModel: 'flow', site: 'window', webApi: 'cloud', group: 'users', groupType: 'users', rulesFolder: 'folder', folder: 'folder', processModelFolder: 'folder', communityKnowledgeCenter: 'book', document: 'file', dataStore: 'database', datatype: 'list', report: 'bar-chart', translationSet: 'table', tempoFeed: 'comment' };
/** The New menu, in columns. A name without a kind is something Papillon can't create yet. */
export const MAKE = [[['Data', ['recordType', 'datatype']], ['Integration', ['connectedSystem', 'integration', 'webApi']], ['AI', ['aiSkill']]], [['User experience', ['interface', 'site', 'report', 'processReport', 'portal']], ['Logic', ['rule', 'decision', 'constant', 'translationSet']]], [['Workflow', ['processModel']], ['Organization', ['document', 'folder', 'rulesFolder', 'processModelFolder', 'communityKnowledgeCenter', 'group', 'groupType']], ['Other', ['dataStore', 'tempoFeed', 'Plug-ins']]]];
export const enc = encodeURIComponent;
export { exprEditor, catalog };
export const objects = app => api('GET', 'studio/objects' + (app ? '?app=' + enc(app) : ''));
export const kindIcon = k => h('span', { class: 'kind k-' + k, title: KIND[k] || k }, icon(ICON[k] || 'file'));
export const canCopy = k => ['rule', 'interface', 'constant', 'decision', 'integration', 'connectedSystem', 'recordType', 'processModel', 'site', 'webApi', 'report'].includes(k);
export const pathOf = (o, app) => o.kind === 'application' ? '/papillon/suite/design/app/' + enc(o.uuid) : app ? `/papillon/suite/design/app/${enc(app)}/${enc(o.uuid)}` : '/papillon/suite/design/object/' + enc(o.uuid);
/** Objects open in their own browser tab, so the list stays where it was. */
export const openObj = (o, app) => { const p = pathOf(o, app); if (o.kind === 'application' || !window.open(p, '_blank')) go(p); };
export const objLink = (o, app, label) => h('a', { href: pathOf(o, app), target: o.kind === 'application' ? null : '_blank', onclick: o.kind === 'application' ? e => { if (e.ctrlKey || e.metaKey || e.button) return; e.preventDefault(); go(pathOf(o)); } : null }, label || o.name);

const TYPE = { EncryptedText: 'EncryptedText', ProcessReport: 'Process Report', string: 'Text', int: 'Integer', double: 'Decimal', boolean: 'Boolean', dateTime: 'DateTime', Datetime: 'DateTime', date: 'Date', time: 'Time', Variant: 'Any Type', '': 'Any Type' };
let typeNames = new Map();
/** A short name for a stored type, with record types shown by name. */
export const typeName = t => { const list = /\?list$/.test(t || ''), b = (t || '').replace(/\?list$/, ''), u = /recordtype:datatype\}(.+)$/.exec(b)?.[1], s = b.replace(/^\{.*\}/, ''), n = u ? typeNames.get(u) || 'Record' : TYPE[s] || s; return n + (list ? ' (list)' : ''); };
/** A type chooser: simple types, then record types and data types. Read `.type`. */
export async function typeBox(value = 'Text') {
  const [c, all] = await stay(Promise.all([catalog(), objects()])), list = /\?list$/.test(value), base = value.replace(/\?list$/, ''), simple = TYPE[base.replace(/^\{.*\}/, '')] && !/recordtype/.test(base) ? TYPE[base.replace(/^\{.*\}/, '')] : base;
  const g = (l, o) => o.length > 0 && h('optgroup', { label: l }, o.map(([v, t]) => h('option', { value: v, selected: v === simple }, t))), recs = all.filter(o => o.kind === 'recordType').map(r => ['{urn:com:appian:recordtype:datatype}' + r.uuid, r.name]), dts = all.filter(o => o.kind === 'datatype').map(r => [r.uuid, r.name]), known = [...c.types, ...recs.map(x => x[0]), ...dts.map(x => x[0])].includes(simple);
  const s = h('select', { id: uid() }, g('Simple types', c.types.map(t => [t, t === 'EncryptedText' ? 'Encrypted Text' : t])), g('Record types', recs), g('Data types', dts), !known && h('option', { value: simple, selected: true }, typeName(simple))), l = h('input', { type: 'checkbox', checked: list });
  return { el: h('div', { class: 'f' }, h('label', { for: s.id }, 'Type'), s, h('label', { class: 'one', style: { marginTop: '8px' } }, l, 'List of these')), get type() { return s.value + (l.checked ? '?list' : ''); } };
}

// ---- Frame ----

/** What the whole environment, or one application, is made of. */
const NAV = { env: [['shapes', 'Applications', ''], ['list', 'Objects', 'objects'], ['package', 'Packages', 'packages'], ['rocket', 'Deploy', 'deploy'], ['gauge', 'Monitor', 'monitor'], ['users', 'Users', 'users', 'admin']], app: [['compass', 'Explore', 'explore'], ['shapes', 'Build', 'build'], ['package', 'Packages', 'packages'], ['rocket', 'Deploy', 'deploy'], ['gauge', 'Monitor', 'monitor']] };
const tool = (i, label, f, p = {}) => h('button', { type: 'button', class: 'icon-btn', title: label, 'aria-label': label, onclick: f, ...p }, icon(i));
/**
 * Draws Designer around `body`. `app` is the open application, `obj` the open object and `on` the page in the navigation pane.
 * `title` and `mark` come first in the header, `tools` sit on its right, and `settings` is the gear's menu.
 */
export function frame({ app, obj, on, back, title, mark, tools, settings, body, full, keys, side }) {
  const root = app ? '/papillon/suite/design/app/' + enc(app.uuid) : '/papillon/suite/design', small = localStorage.getItem('pp-nav') === 'small';
  // A page that finished loading after the person went elsewhere must not replace the one they are on
  const at = where(), view = at[app ? 3 : 1] || '', same = [['monitor', 'insights'], ['objects', 'build', 'plugins', 'tags', 'deleted']].some(l => l.includes(view) && l.includes(on));
  if (obj ? !at.includes(obj.uuid) : at[0] !== 'design' || app && at[2] !== app.uuid || view !== (on || '') && !same) throw new Left('This page was left');
  const top = h('header', { class: 'dz-top' + (obj ? ' ed-head' : '') }, back && h('a', { class: 'icon-btn', href: back[0], title: 'Back to ' + back[1], 'aria-label': 'Back to ' + back[1], onclick: e => { if (e.ctrlKey || e.metaKey) return; e.preventDefault(); go(back[0]); } }, icon('chevron-left')), h('span', { class: 'dz-mark' }, obj || app ? kindIcon(obj?.kind || 'application') : h('img', { src: '/papillon/suite/static/logo.svg', alt: '' })), title, mark, tools,
    h('div', { class: 'dz-end' }, tool('search', 'Go to an object (Ctrl+K)', switcher), settings && tool('cog', obj ? 'Object settings' : app ? 'Application settings' : `${term('designer')} settings`, e => popMenu(e.currentTarget, settings()), { 'aria-haspopup': 'menu' }), tool('grid', 'Navigation menu', act(elsewhere), { 'aria-haspopup': 'menu' }), account(), h('span', { class: 'dz-word' }, h('img', { src: '/papillon/suite/static/logo.svg', alt: '' }), 'papillon')));
  const item = ([i, l, p, who]) => { if (who === 'admin' && session.user.role !== 'admin') return null; const a = link(p === 'users' ? '/papillon/suite/admin/users' : root + (p ? '/' + p : ''), icon(i), h('span', {}, l)); a.title = l; if ((on || '') === p) a.setAttribute('aria-current', 'page'); return a; };
  const nav = !obj && h('nav', { class: 'dz-nav' + (small ? ' small' : ''), 'aria-label': 'Navigation' }, NAV[app ? 'app' : 'env'].map(item), h('span', { class: 'grow' }), h('button', { type: 'button', class: 'dz-fold', 'aria-label': small ? 'Show names' : 'Show icons only', onclick: e => { const s = nav.classList.toggle('small'); localStorage.setItem('pp-nav', s ? 'small' : ''); e.currentTarget.setAttribute('aria-label', s ? 'Show names' : 'Show icons only'); } }, icon('chevron-left')));
  mount(h('div', { class: 'dz' }, top, h('div', { class: 'dz-body' }, nav, h('main', { class: full ? 'full' : 'dz-page' }, body), side)), obj?.name || [app?.name, NAV[app ? 'app' : 'env'].find(n => n[2] === (on || ''))?.[1]].filter(Boolean).join(' – '), product('designer'));
  document.onkeydown = e => {
    if (!top.isConnected) { document.onkeydown = null; return; }
    const c = (e.ctrlKey || e.metaKey ? 'ctrl+' : '') + (e.altKey ? 'alt+' : '') + (e.shiftKey ? 'shift+' : '') + e.key.toLowerCase();
    if (c === 'ctrl+k') { e.preventDefault(); if (!$('dialog[open]')) switcher(); return; }
    if ($('dialog[open]')) return; if (keys?.[c]?.(e)) e.preventDefault();
  };
}
/** The grid in the header: other places to go, and the sites people use. */
async function elsewhere(e) {
  const at = e.currentTarget, { sites } = await stay(api('GET', 'home')), tab = p => () => window.open(p, '_blank');
  popMenu(at, ['Go to', ['shapes', product('designer'), () => go('/papillon/suite/design')], session.user.role === 'admin' && ['cog', 'Admin Console', tab('/papillon/suite/admin')], ['home', 'Home and tasks', tab('/papillon/suite/')], sites.length > 0 && null, sites.length > 0 && 'Sites', ...sites.map(s => ['window', s.name, tab('/papillon/suite/sites/' + enc(s.url))]), null, ['info', 'About Papillon', () => dialog('About Papillon', [h('p', {}, `Papillon ${session.version || ''}`), h('p', { class: 'muted' }, 'An open source low-code platform, under the MIT licence. It isn’t made or endorsed by Appian.')])]]);
}
const recent = () => { try { return JSON.parse(localStorage.getItem('pp-recent')) || []; } catch { return []; } };
// Only ids, as they stay in the browser after signing out
const visited = (o, app) => localStorage.setItem('pp-recent', JSON.stringify([{ uuid: o.uuid, app }, ...recent().filter(r => r.uuid !== o.uuid).map(({ uuid, app }) => ({ uuid, app }))].slice(0, 12)));
async function switcher() {
  // Open before the first await so repeated Ctrl+K sees this dialog and
  // keystrokes during the lookup already go to the search field.
  const q = input('', { type: 'search', placeholder: 'Name of an object', 'aria-label': 'Find an object' }), out = h('div', { class: 'pal switch' }), hint = h('p', { class: 'muted', role: 'status' }, 'Loading objects…');
  const d = dialog('Go to an object', [q, hint, out]); q.focus();
  // Enter can come before the list does
  let all, at = 0, entered = false;
  q.onkeydown = e => { if (e.key === 'Enter') { e.preventDefault(); entered = true; } };
  q.oninput = () => { entered = false; };
  try { all = await stay(objects()); }
  catch (e) {
    if (d.el.open && !(e instanceof Left)) { hint.textContent = e.message; hint.setAttribute('role', 'alert'); }
    return;
  }
  if (!d.el.open) return;
  const old = recent().map(r => { const o = all.find(x => x.uuid === r.uuid); return o && { ...o, app: r.app }; }).filter(Boolean);
  const draw = () => { const t = q.value.toLowerCase(), l = t ? all.filter(o => o.name.toLowerCase().includes(t)).sort((a, b) => !a.name.toLowerCase().startsWith(t) - !b.name.toLowerCase().startsWith(t)).slice(0, 40) : old; hint.textContent = t ? (l.length ? '' : 'Nothing matches.') : old.length ? 'Opened recently' : 'Objects you open will be listed here.'; at = 0; fill(out, l.map((o, i) => h('button', { type: 'button', class: i ? '' : 'on', onclick: () => { d.close(); openObj(o, o.app || current); } }, kindIcon(o.kind), h('span', { class: 'grow' }, o.name), h('span', { class: 'muted' }, KIND[o.kind])))); };
  q.onkeydown = e => { const b = [...out.children]; if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); b[at]?.classList.remove('on'); at = (at + (e.key === 'ArrowDown' ? 1 : -1) + b.length) % (b.length || 1); b[at]?.classList.add('on'); b[at]?.scrollIntoView({ block: 'nearest' }); } else if (e.key === 'Enter') { e.preventDefault(); b[at]?.click(); } };
  q.oninput = draw; draw();
  if (entered && q.value) out.firstElementChild?.click();
}
export let current = null;

const APP_VIEWS = { explore: V.explore, build: V.build, packages: V.packages, deploy: V.deploy, monitor: V.monitor, insights: V.insights }, ENV_VIEWS = { objects: V.build, packages: V.packages, deploy: V.deploy, monitor: V.monitor, insights: V.insights, deleted: V.deleted, tags: V.tags, plugins: V.plugins };
export async function open([a, id, obj]) {
  // Someone who has already gone on mustn't be brought back: this page also changes the address
  const here = visit(), all = await objects(); here();
  typeNames = new Map(all.filter(o => o.kind === 'recordType').map(o => [o.uuid, o.name]));
  if (a === 'app' && id) {
    current = id;
    if (obj && !APP_VIEWS[obj]) return editor(obj, id);
    const app = await api('GET', 'studio/objects/' + enc(id)); here(); if (app.kind !== 'application') return go('/papillon/suite/design/object/' + enc(id), true);
    const seen = 'pp-app-' + id, view = obj || localStorage.getItem(seen) || 'explore';
    if (['explore', 'build'].includes(view)) localStorage.setItem(seen, view);
    if (!obj) history.replaceState({}, '', `/papillon/suite/design/app/${enc(id)}/${view}`);
    return APP_VIEWS[view](app);
  }
  current = null;
  if (a === 'object' && id) return editor(id, null);
  if (a && !ENV_VIEWS[a]) throw new Error('There is no such page.');
  return a ? ENV_VIEWS[a](null) : V.applications();
}

/** Lets the person choose an object. Resolves to it, or to null. */
export async function pick(title, test, reports = false) {
  // Inside an application, its own objects come first
  const app = /^\/suite\/design\/app\/([^/]+)/.exec(location.pathname)?.[1];
  const [every, mine] = await stay(Promise.all([objects(), app ? objects(app) : []])), own = new Set(mine.map(o => o.uuid));
  const all = every.filter(test).sort((a, b) => own.has(b.uuid) - own.has(a.uuid));
  if (reports) all.unshift({ kind: 'processReport', name: 'My Tasks', uuid: 'My Tasks' });
  return new Promise(done => {
    const box = h('div', { class: 'pal switch' }), q = input('', { type: 'search', placeholder: 'Find by name', 'aria-label': 'Find by name', oninput: () => draw() });
    const draw = () => { const t = q.value.toLowerCase(), r = all.filter(o => o.name.toLowerCase().includes(t)).slice(0, 80); fill(box, r.map(o => h('button', { type: 'button', onclick: () => { done(o); d.close(); } }, kindIcon(o.kind), h('span', { class: 'grow' }, o.name), h('span', { class: 'muted' }, KIND[o.kind] || o.kind))), !r.length && h('p', { class: 'muted' }, all.length ? 'Nothing matches.' : 'There is nothing to choose yet.')); };
    const d = dialog(title, [q, box]); d.el.addEventListener('close', () => done(null)); draw(); q.focus();
  });
}

// ---- Creating and copying ----

/** Which folders each type of object can be saved in. */
const HOLDS = { rule: ['rulesFolder'], interface: ['rulesFolder'], constant: ['rulesFolder'], decision: ['rulesFolder'], integration: ['rulesFolder'], aiSkill: ['rulesFolder'], rulesFolder: ['rulesFolder'], processModel: ['processModelFolder'], folder: ['communityKnowledgeCenter', 'folder'], document: ['folder', 'communityKnowledgeCenter'] };
/** Tags as chips to turn on and off. Read `.value`. */
export async function tagChooser(on) { const all = await api('GET', 'studio/tags'), set = new Set(on), box = h('div', { class: 'row tight-wrap' }), draw = () => fill(box, all.map(t => h('button', { type: 'button', class: 'tag-chip', 'aria-pressed': String(set.has(t.id)), style: { '--tag': t.color }, onclick: () => { set.has(t.id) ? set.delete(t.id) : set.add(t.id); draw(); } }, t.name))); draw(); return { el: h('div', { class: 'f' }, h('div', { class: 'lbl' }, 'Tags'), box), get value() { return [...set]; } }; }
/** Shown after an application is created: what was generated, and who can do what. */
// Match design::object_prefix for applications with missing or imported prefixes.
function objectPrefix(name, prefix = '') {
  const configured = prefix.replace(/[^a-z0-9]/gi, '').replace(/^\d+/, '').slice(0, 10);
  if (configured) return configured;
  let initials = '';
  for (const word of name.split(/\s+/)) {
    initials += word.match(initials ? /[a-z0-9]/i : /[a-z]/i)?.[0] || '';
    if (initials.length === 3) break;
  }
  return initials.toUpperCase() || 'APP';
}
function reviewApp(r, p) { if (!r.made.length) return; dialog('Review Application Security', [h('p', {}, r.made.some(m => m.kind === 'group') ? ['Administrators of the application can change and secure everything in it. Users can see and use it. Add people to these groups in ', h('a', { href: '/papillon/suite/admin/groups', target: '_blank' }, 'Users'), '.'] : 'These folders were created. No groups were made, because only administrators can create them.'), table(['Generated', 'Type', 'Purpose'], r.made.map(m => [h('span', { class: 'nm' }, kindIcon(m.kind), `${p} ${m.name}`), KIND[m.kind], { Users: 'Viewer of the application and its objects', Administrators: 'Administrator of the application and its objects', 'Process Models': 'Save process models here', 'Rules & Constants': 'Save rules, interfaces and constants here', 'Knowledge Center': 'Holds document folders', Artifacts: 'Pictures and icons', 'Application Documentation': 'Documents about the application' }[m.name]]))], [['Done', () => {}, 'primary']], 'big'); }
const SIMPLE = ['Text', 'Integer', 'Decimal', 'Boolean', 'Date', 'DateTime', 'Time', 'User'], REFS = { ProcessReport: 'processReport', Group: 'group', Document: 'document', Folder: 'folder', ProcessModel: 'processModel', RecordType: 'recordType', TempoFeed: 'tempoFeed' };
// Match create_object in studio.rs, including one underscore per Unicode character.
function databaseName(value) {
  return value.trim().replace(/[^a-zA-Z0-9]/gu, '_').toLowerCase();
}
/** Creates an object, then shows its security unless a folder decides it, then opens it. */
export async function createBox(kind, app, done, opener) {
  const here = onPage();
  const [all, mine, home] = await Promise.all([objects(), app ? objects(app) : [], app ? api('GET', 'studio/objects/' + enc(app)) : null]);
  const prefix = home ? objectPrefix(home.name, home.data.prefix || '') : '', code = ['rule', 'interface', 'constant', 'decision', 'integration', 'aiSkill', 'datatype', 'translationSet'].includes(kind);
  const n = input(prefix && kind !== 'application' ? prefix + (code ? '_' : ' ') : ''), desc = h('textarea', { rows: 2 }), parts = [field('Name', n, code ? 'Letters, numbers and _' : null), field('Description', desc)], get = {};
  const start = n.value; let named = false; n.addEventListener('input', () => { named = true; });
  const slug = () => n.value.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, ''), follow = (e, f) => { const s = () => { if (!e.dataset.own) e.value = f(); }; n.addEventListener('input', s); e.addEventListener('input', () => { e.dataset.own = 1; }); s(); };
  const inside = HOLDS[kind]; let inherits = () => false, newFolder = null, madeFolder = null;
  if (inside) { const here = all.filter(o => inside.includes(o.kind)), own = mine.filter(o => inside.includes(o.kind)), first = own.find(o => kind === 'document' ? o.kind === 'folder' : true) || own[0], must = kind === 'document', f = select([...(must ? [] : [['', kind === 'folder' ? 'No knowledge center' : 'No folder']]), ...here.map(x => [x.uuid, x.name])], ['rulesFolder'].includes(kind) ? '' : first?.uuid || ''); if (must) {
      // Documents need a folder. If this application has none, one is made with the document
      const nf = input((prefix ? prefix + ' ' : '') + 'Documents'), nfl = field('New folder', nf, 'Created in this application, with the document');
      f.append(h('option', { value: '+' }, 'New folder…')); if (!own.length) f.value = '+';
      const sync = () => { nfl.hidden = f.value !== '+'; }; f.addEventListener('change', sync);
      parts.push(field('Save In', f, 'The document gets its security from this folder'), nfl); sync();
      newFolder = () => f.value === '+' ? nf.value.trim() : null; get.parent = () => f.value === '+' ? '' : f.value; inherits = () => f.value !== '+';
    } else { parts.push(field('Save In', f, 'The object gets its security from this folder')); get.parent = () => f.value; inherits = () => !!f.value && kind !== 'processModel'; } }
  // A new group can go straight inside another, such as a role group inside the application's Users group
  if (kind === 'group') { const groups = all.filter(o => o.kind === 'group').sort((a, b) => a.name.localeCompare(b.name)), pg = select([['', 'None'], ...groups.map(g => [g.uuid, g.name])], ''); parts.push(field('Parent group', pg, 'Members of this group also count as members of the parent')); get.parent = () => pg.value;
    if (session.user.role === 'admin') {
      const members = new Map(), chosen = h('div', { class: 'row tight-wrap' }), q = input('', { placeholder: 'Type a name' }), results = h('div', { class: 'pal switch' });
      const label = x => x.$obj === 'user' && x.id !== x.label ? `${x.label} (${x.id})` : x.label;
      const draw = () => fill(chosen, ...Array.from(members, ([key, x]) => btn(label(x) + ' ×', () => {
        members.delete(key); draw(); q.focus();
      }, 'small', { 'aria-label': 'Remove ' + label(x) })));
      q.oninput = act(async () => {
        const term = q.value.trim(); fill(results);
        if (!term) return;
        const matches = await api('GET', 'people?q=' + enc(term));
        if (q.value.trim() !== term) return;
        if (!matches.length) return fill(results, h('p', { class: 'muted' }, 'No matching people or groups.'));
        fill(results, ...matches.map(x => h('button', { type: 'button', onclick: () => {
          members.set(x.$obj + ':' + x.id, x); draw(); q.value = ''; fill(results); q.focus();
        } }, icon(x.$obj === 'group' ? 'users' : 'user'), label(x))));
      });
      parts.push(field('Person or group', q, 'Select members to add when you create this group. Membership stays in this environment.'), results, chosen);
      get.members = () => Array.from(members.values(), x => ({ id: x.id, group: x.$obj === 'group' }));
    }
    const types = all.filter(o => o.kind === 'groupType'); if (types.length) { const gt = select([['', 'None'], ...types.map(t => [t.uuid, t.name])], ''); parts.push(field('Group type', gt)); get.groupType = () => gt.value; } }
  let file = null; if (kind === 'document') { file = h('input', { type: 'file', onchange: () => { if (!n.value.trim() || n.value === prefix + ' ') n.value = (file.files[0]?.name || '').replace(/\.[^.]+$/, ''); } }); parts.unshift(field('File', file)); }
  let appPrefix;
  if (kind === 'application') { const p = input('', { maxlength: 10 }), g = h('input', { type: 'checkbox', checked: true }), admin = session.user.role === 'admin'; appPrefix = p; follow(p, () => n.value.trim() ? objectPrefix(n.value) : ''); parts.splice(1, 0, field('Prefix', p, `Up to ten letters or numbers. ${term('designer')} suggests this at the start of object names, as in EQ_RequestForm.`)); parts.push(h('label', { class: 'one' }, g, admin ? 'Generate groups and folders to secure and organize objects' : 'Generate folders to organize objects'), !admin && h('p', { class: 'muted small' }, 'Only administrators can create groups. Ask one to set the application’s groups afterwards.')); get.prefix = () => p.value; get.generate = () => g.checked; }
  if (kind === 'constant') {
    const t = select([...SIMPLE, ['UserOrGroup', 'User or Group'], ...Object.keys(REFS).map(k => [k, k.replace(/([a-z])([A-Z])/g, '$1 $2')])], 'Text'), many = h('input', { type: 'checkbox' }), v = h('textarea', { rows: 1 }), ref = h('div', {}); let chosen = null;
    const draw = () => {
      const people = t.value === 'UserOrGroup', k = REFS[t.value];
      many.disabled = !!k; if (k) many.checked = false; v.parentNode && (v.parentNode.hidden = !!k || people);
      fill(ref, people ? h('p', { class: 'muted' }, 'Choose users and groups in the editor after creation.') : k && h('div', { class: 'row' }, h('span', {}, chosen?.name || 'Nothing chosen'), btn('Choose…', async () => { chosen = await pick('Choose', x => x.kind === k || (k === 'folder' && /older/.test(x.kind)), k === 'processReport') || chosen; draw(); }, 'small'))); };
    t.onchange = () => { chosen = null; draw(); }; parts.push(field('Type', t), h('label', { class: 'one f' }, many, 'List'), field('Value', v, 'For a list, put each item on its own line'), ref); draw();
    get.type = () => t.value + (many.checked ? '?list' : ''); get.value = () => t.value === 'UserOrGroup' ? [] : chosen ? [chosen.uuid] : many.checked ? v.value.split('\n').map(s => s.trim()).filter(Boolean) : v.value;
  }
  if (kind === 'recordType') {
    const p = input(), t = input();
    follow(p, () => n.value.trim() ? n.value.replace(/y$/, 'ie') + 's' : '');
    follow(t, () => n.value.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_|_$/g, ''));
    const hint = h('span', { role: 'status' }, 'An existing table, or a new one to create');
    const manual = field('Database table', t, hint);
    t.addEventListener('input', () => {
      const name = databaseName(t.value);
      hint.textContent = name && name !== t.value ? 'The database table will be named ' + name + '.' : 'An existing table, or a new one to create';
    });
    const source = select([['', 'Database table'], ...all.filter(o => o.kind === 'rule').map(o => [o.uuid, o.name])], '');
    const database = h('div', {}, manual);
    source.onchange = () => { database.hidden = !!source.value; };
    parts.push(field('Plural name', p), field('Data source', source, 'Most record types use a table. An expression rule must return data and totalCount.'), database);
    get.sourceRule = () => source.value;
    get.plural = () => p.value || n.value + 's';
    get.table = () => t.value;
    const tables = await api('GET', 'studio/tables?optional=true');
    if (tables) {
      const pick = select([['', 'Define fields manually'], ...tables], ''), preview = h('div', {});
      let fields, revision = 0;
      pick.onchange = async () => {
        const id = ++revision;
        manual.hidden = !!pick.value;
        fields = null;
        fill(preview);
        if (!pick.value) return;
        try {
          const data = await api('GET', 'studio/tables/' + enc(pick.value));
          if (id !== revision) return;
          fields = data;
          fill(preview, h('p', {}, 'This type will use existing rows. Review its security before sharing.'),
            table(['Column', 'Type', 'Key'], fields.map(f => [f.name, f.type, f.key ? 'Primary' : ''])));
        } catch (e) { if (id === revision) fill(preview, h('p', { class: 'error' }, e.message)); }
      };
      database.append(field('Use an existing table', pick), preview);
      get.importTable = () => !source.value && !!pick.value;
      get.table = () => pick.value || t.value;
      get.fields = () => { if (source.value) return; if (pick.value && !fields) throw new Error('Choose a supported table and review its fields'); return fields; };
    }
  }
  if (kind === 'site' || kind === 'webApi' || kind === 'portal') { const u = input(); follow(u, slug); parts.push(field('Web address', u, kind === 'site' ? 'Follows /suite/sites/' : kind === 'portal' ? 'Follows /suite/portal/. Anyone with the address can open a published portal' : 'Follows /suite/webapi/')); get.url = () => u.value; }
  if (kind === 'webApi') { const m = select(['GET', 'POST', 'PUT', 'PATCH', 'DELETE'], 'GET'); parts.push(field('Method', m)); get.method = () => m.value; get.expression = () => 'a!httpResponse(\n  statusCode: 200,\n  headers: a!httpHeader(name: "Content-Type", value: "application/json"),\n  body: a!toJson(a!map(hello: "world"))\n)'; }
  if (kind === 'connectedSystem') { const b = input('', { type: 'url', placeholder: 'https://api.example.com/v1' }); parts.push(field('Base URL', b)); get.baseUrl = () => b.value; }
  if (kind === 'integration') { const c = select([['', 'None, enter an address'], ...all.filter(o => o.kind === 'connectedSystem').map(o => [o.uuid, o.name])], mine.find(o => o.kind === 'connectedSystem')?.uuid || ''); parts.push(field('Connected system', c)); get.connectedSystem = () => c.value; }
  const tags = kind !== 'application' && await tagChooser([]); if (tags) parts.push(tags.el);
  const problem = h('div', { class: 'error', role: 'alert' });
  const invalid = (control, message) => {
    problem.textContent = message;
    control.focus();
    problem.scrollIntoView({ block: 'nearest' });
    return false;
  };
  if (kind === 'application') parts.unshift(btn('Describe it', async () => {
    created.close(); await describe(n.value, appPrefix.value, desc.value);
  }));
  here();
  const created = dialog('Create ' + (KIND[kind] || kind), h('form', { onsubmit: e => e.preventDefault() }, parts, problem), [['Cancel', () => {}], ['Create', async () => {
    // The prefix alone, as the box filled it in, isn't a name yet
    if (!named && prefix && n.value === start) return invalid(n, `Add a name after ${start.trim()}.`);
    if (!n.value.trim()) return invalid(n, 'Enter a name for this ' + (KIND[kind] || kind).toLowerCase() + '.');
    if (appPrefix && /[^\p{L}\p{N}]/u.test(appPrefix.value.trim())) return invalid(appPrefix, 'Use only letters and numbers in the prefix, for example FD.');
    const x = Object.fromEntries(Object.entries(get).map(([k, f]) => [k, f()])); let r;
    if (kind === 'application') {
      try { r = await api('POST', 'studio/apps', { name: n.value, description: desc.value, ...x }); }
      catch (e) { return invalid(n, e.message); }
      sessionStorage.removeItem('pp-apps');
      forgetNames(); here(); go('/papillon/suite/design/app/' + r.uuid); return void reviewApp(r, objectPrefix(n.value, x.prefix));
    }
    if (file && !file.files[0]) throw new Error('Choose a file');
    if (newFolder && newFolder() !== null && !madeFolder) { if (!newFolder()) throw new Error('Name the new folder'); madeFolder = (await api('POST', 'studio/objects', { kind: 'folder', name: newFolder(), description: '', app })).uuid; }
    if (madeFolder && newFolder() !== null) x.parent = madeFolder;
    try {
      if (file) { const f = new FormData(); f.append('file', file.files[0]); for (const [k, v] of Object.entries({ name: n.value, description: desc.value, app, parent: x.parent })) f.append(k, v); r = await api('POST', 'studio/documents', f); }
      else r = await api('POST', 'studio/objects', { kind: kind === 'aiSkill' ? 'integration' : kind, ...(kind === 'aiSkill' ? { type: 'ai' } : {}), name: n.value, description: desc.value, app, ...x });
    } catch (e) {
      if (/prefix|^Names? of |^The name |^Give it a name/i.test(e.message)) return invalid(n, e.message);
      throw e;
    }
    for (const g of tags.value) await api('POST', `studio/tags/${enc(g)}/objects`, { uuids: [r.uuid] });
    // Leaving the page also closes the security window, which must not bring anyone back
    const left = () => { try { here(); } catch { return true; } };
    forgetNames(); toast(`${n.value} created`); if (left()) return; const show = () => { if (left()) return; done?.(r.uuid); if (!/older|Center|group|document/i.test(kind)) openObj({ uuid: r.uuid, kind: kind === 'aiSkill' ? 'integration' : kind }, app); };
    // A new folder has no security yet; the document takes the folder's
    if (madeFolder && newFolder() !== null) securityBox(madeFolder, null, 'Review Folder Security', show); else if (inherits() || kind === 'group' || kind === 'datatype') show(); else securityBox(r.uuid, null, 'Review Object Security', show);
  }, 'primary']]);
  if (opener) created.el.addEventListener('close', () => {
    if (opener.isConnected && !document.querySelector('dialog[open]')) opener.focus();
  });
  n.focus(); n.setSelectionRange(n.value.length, n.value.length);
}
export function duplicateBox(o, app, done) {
  const here = onPage(), web = ['site', 'webApi'].includes(o.kind), n = input(o.name + (/\W/.test(o.name) ? ' copy' : '_copy')), d = input(o.description), u = input(n.value.toLowerCase().replace(/[^a-z0-9]+/g, '-'));
  dialog('Duplicate ' + o.name, [h('p', { class: 'muted' }, 'Copies the last saved version.'), field('Name', n), field('Description', d), web && field('Web address', u)], [['Cancel', () => {}], ['Duplicate', async () => { const r = await api('POST', `studio/objects/${enc(o.uuid)}/duplicate`, { name: n.value, description: d.value, app: app || '', url: u.value }); forgetNames(); toast('Duplicated'); here(); done?.(r.uuid); openObj({ uuid: r.uuid, kind: o.kind }, app); }, 'primary']]); n.select();
}
export function importBox(done) {
  const here = onPage(), p = h('input', { type: 'file', accept: '.zip' }), c = h('input', { type: 'file', accept: '.properties,.txt' }), out = h('div', {}), go1 = h('button', { type: 'button', class: 'btn primary', disabled: true }, 'Import');
  let generation = 0;
  p.onchange = c.onchange = () => { generation++; go1.disabled = true; fill(out); };
  const run = async go => {
    const current = ++generation;
    go1.disabled = true;
    if (!p.files[0]) return toast('Choose a package first', true);
    const f = new FormData(); f.append('package', p.files[0]); if (c.files[0]) f.append('customization', c.files[0]);
    fill(out, h('p', { role: 'status' }, go ? 'Importing…' : 'Inspecting…'));
    const { id } = await api('POST', 'studio/import' + (go ? '?go=1' : ''), f);
    let d; do { await new Promise(r => setTimeout(r, 400)); d = await api('GET', 'studio/deployment/' + id); } while (d.status === 'IN_PROGRESS');
    if (generation !== current) return;
    const s = d.summary, n = s.objects || s.objectsExpected, pr = s.problems;
    if (!n) return fill(out, h('p', { class: 'error' }, d.log));
    const msgs = (l, k, cls) => l.length > 0 && h('details', { open: cls === 'error' || l.length < 12 }, h('summary', {}, `${l.length} ${cls === 'error' ? 'errors' : 'warnings'}`), h('ul', {}, l.slice(0, 300).map(x => h('li', { class: cls === 'error' ? 'error' : '' }, h('strong', {}, x.objectName), ': ', x[k]))));
    const counts = (title, x) => h('p', {}, h('strong', {}, `${x.total} ${title}: ${x.imported} ${go ? 'imported' : 'to import'}, ${x.skipped} skipped, ${x.failed} failed`));
    const settings = s.adminConsoleSettings || s.adminConsoleSettingsExpected;
    fill(out, (n.total || !settings?.total) && counts('objects', n), settings?.total > 0 && counts('admin console settings', settings), settingReview(s.settingChanges), s.databaseScripts?.length > 0 && table(['Database script', 'Status', 'SHA-256'], s.databaseScripts.map(x => [x.fileName, x.status, h('code', {}, x.sha256)])), msgs(pr.errors, 'errorMessage', 'error') || '', msgs(pr.warnings, 'warningMessage', 'warn') || '');
    go1.disabled = go; if (go) { forgetNames(); toast('Import finished'); here(); done?.(); }
  };
  go1.onclick = act(() => run(true));
  dialog('Import Package', [h('p', { class: 'muted' }, 'Choose a ZIP exported from Appian or Papillon. Inspect shows what would change, and what Papillon can’t run yet.'), field('Package', p), field('Import customization file (optional)', c, 'Passwords, addresses and constants for this environment'), h('div', { class: 'row' }, btn('Inspect', () => run(false)), go1), h('div', { style: { marginTop: '14px' } }, out)], [], 'big');
}

// ---- Windows every object shares ----

export async function removeBox(os, done) {
  const here = onPage(), one = os.length === 1, sure = h('input', { type: 'checkbox' }); let used = [];
  if (one) used = (await api('GET', `studio/objects/${enc(os[0].uuid)}/uses`)).usedBy;
  here();
  dialog(one ? `Delete ${os[0].name}?` : `Delete ${os.length} objects?`, [used.length > 0 && h('div', { class: 'notice' }, h('p', {}, `It is used by ${used.length} object${used.length === 1 ? '' : 's'}, which will stop working:`), h('ul', {}, used.slice(0, 10).map(u => h('li', {}, u.name, ', ', (KIND[u.kind] || u.kind).toLowerCase())))), h('p', {}, 'You can bring it back later from Deleted Objects, in the settings menu.'), !one && h('label', { class: 'one' }, sure, 'Delete them even if other objects use them')], [['Cancel', () => {}], ['Delete', async () => {
    const kept = []; for (const o of os) try { await api('DELETE', `studio/objects/${enc(o.uuid)}${one || sure.checked ? '?force=1' : ''}`); } catch (e) { if (one) throw e; kept.push(`${o.name}: ${e.message}`); }
    forgetNames(); kept.length ? toast('Not deleted. ' + kept.join('; '), true) : toast('Deleted'); here(); setGuard(null); done?.();
  }, 'primary danger']]);
}
/** What an object uses (precedents), and what uses it (dependents). `of` is a list of objects. */
export async function usesBox(of, first = 'usedBy') {
  const all = await stay(Promise.all(of.map(o => api('GET', `studio/objects/${enc(o.uuid)}/uses`)))), box = h('div', {}), join = k => [...new Map(all.flatMap(r => r[k]).map(o => [o.uuid, o])).values()];
  const show = k => { [...bar.children].forEach(b => b.setAttribute('aria-pressed', String(b.dataset.k === k))); const l = join(k); fill(box, table(['Name', 'Type', 'Description'], l.map(o => [h('span', { class: 'nm' }, kindIcon(o.kind), objLink(o, current)), KIND[o.kind] || o.kind, h('span', { class: 'clip' }, o.description)]), k === 'usedBy' ? 'Nothing uses it.' : 'It uses no other objects.')); };
  const bar = h('div', { class: 'tabs2', role: 'group' }, [['usedBy', 'Dependents'], ['uses', 'Precedents']].map(([k, l]) => h('button', { type: 'button', data: { k }, onclick: () => show(k) }, `${l} (${join(k).length})`)));
  dialog(of.length === 1 ? of[0].name : `${of.length} objects`, [h('p', { class: 'muted' }, 'Dependents use the object, and can break when it changes. Precedents are the objects it uses itself.'), bar, box], [], 'big'); show(first);
}
export async function propertiesBox(st, done) {
  const here = onPage(), { o } = st, ro = !st.can, n = input(o.name, { readonly: ro }), d = h('textarea', { rows: 3, value: o.description, readonly: ro }), code = ['rule', 'interface', 'constant', 'decision', 'integration'].includes(o.kind), all = code || o.kind === 'rulesFolder' ? (await objects()).filter(x => x.kind === 'rulesFolder' && x.uuid !== o.uuid) : [], had = /^SYSTEM_/.test(o.parent || '') ? '' : o.parent || '', f = select([['', 'No folder'], ...all.map(x => [x.uuid, x.name]), ...(had && !all.some(x => x.uuid === had) ? [[had, 'A folder that isn’t here']] : [])], had, { disabled: ro });
  here();
  dialog(`${KIND[o.kind] || o.kind} Properties`, [field('Name', n, code && !ro ? 'Objects that use it follow the new name' : null), field('Description', d), all.length > 0 && field('Save In', f), h('p', { class: 'muted small' }, 'UUID ', h('code', {}, o.uuid))], ro ? [] : [['Cancel', () => {}], ['Save', async () => {
    const r = await api('PUT', 'studio/objects/' + enc(o.uuid), { version: o.version, change: { name: n.value, description: d.value, ...(f.value && f.value !== had ? { fields: { parentUuid: f.value } } : {}) } });
    if (r.merged) {
      forgetNames();
      if (!st.dirty) { toast('Saved and merged'); here(); return (st.again || done)?.(); }
      // This tab doesn't hold the merged version: saving from it again could undo either change
      st.stale = true;
      toast('Properties merged. Copy your other edits and reload this tab to keep working on it.');
      return;
    }
    Object.assign(o, { version: r.version, name: n.value, description: d.value, parent: f.value || had }); if (o.model) Object.assign(o.model, { name: n.value, description: d.value }); if (o.kind === 'recordType') typeNames.set(o.uuid, o.name); forgetNames(); toast('Saved'); here(); done?.();
  }, 'primary']]);
}
export async function securityBox(id, st, title, after) {
  const here = onPage(), [o, all] = await stay(Promise.all([api('GET', 'studio/objects/' + enc(id)), objects()])), name = u => all.find(x => x.uuid === u)?.name || u, can = o.level === 'admin', roles = structuredClone(o.data.roles || {}), box = h('div', {}); let changed = false;
  if (!Object.keys(roles).length && after) return after();
  if (!Object.keys(roles).length) return dialog('Security of ' + o.name, h('p', {}, o.kind === 'group' ? 'Groups are managed in the admin console.' : 'This type of object has no security of its own.'));
  const label = r => r.replace(/^(record_type|site|web_api|report)_/, '').replace(/^deny(\w+)/, 'deny $1').replace(/_/g, ' ').replace(/([a-z])([A-Z])/g, '$1 $2').toLowerCase().replace(/readers/, 'viewers').replace(/authors/, 'editors').replace(/^./, c => c.toUpperCase());
  const parent = o.parent && all.find(x => x.uuid === o.parent), has = r => Object.entries(roles).some(([k, v]) => r.test(k) && !/^deny/i.test(k) && (v.groups.length || v.users.length || v.all || v.inherit));
  const rank = ([r]) => (/deny/i.test(r) ? 10 : 0) + (/admin/i.test(r) ? 0 : /edit|author/i.test(r) ? 1 : /manage/i.test(r) ? 2 : /initiat/i.test(r) ? 3 : 4);
  const draw = () => fill(box, o.kind === 'application' && h('p', { class: 'muted' }, 'This covers the application itself. Its sites, records and other objects have their own security, and people need a site to work in it.'), parent && h('p', { style: { marginBottom: '12px' } }, 'Folder: ', h('strong', {}, parent.name), '. Roles marked “Inherited” also include that folder’s people.'), !has(/admin/i) && h('p', { class: 'notice' }, 'No one is an administrator here, so only Papillon administrators can change this security.'), Object.entries(roles).some(([, v]) => v.users.length) && h('p', { class: 'notice' }, 'Individual people are listed. Groups are easier to look after, and move between environments.'),
    table(['Role', 'People and groups', 'From folder', ''], Object.entries(roles).sort((a, b) => rank(a) - rank(b)).map(([r, v]) => [label(r), h('div', { class: 'row' }, ...['groups', 'users'].flatMap(k => v[k].map(x => h('span', { class: 'chip' }, icon(k === 'groups' ? 'users' : 'user'), k === 'groups' ? name(x) : x, can && h('button', { type: 'button', 'aria-label': 'Remove ' + name(x), onclick: () => { v[k] = v[k].filter(y => y !== x); changed = true; draw(); } }, icon('times'))))), v.all && 'Everyone', !v.groups.length && !v.users.length && !v.all && h('span', { class: 'muted' }, 'No one')), v.inherit ? 'Inherited' : '–', can && btn('Add', () => add(v), 'small')])));
  const add = v => { const q = input('', { placeholder: 'Type a name', 'aria-label': 'Person or group' }), out = h('div', { class: 'pal switch' }), d = dialog('Add to role', [q, out]); const find = async () => { const term = q.value, r = await api('GET', 'people?q=' + enc(term)); if (q.value !== term) return; fill(out, r.map(x => h('button', { type: 'button', onclick: () => { const k = x.$obj === 'group' ? 'groups' : 'users'; if (!v[k].includes(x.id)) v[k].push(x.id); changed = true; d.close(); draw(); } }, icon(x.$obj === 'group' ? 'users' : 'user'), x.label))); }; q.oninput = act(find); q.focus(); };
  const save = async () => {
    if (!changed) return;
    const r = await api('PUT', 'studio/objects/' + enc(id), { version: o.version, roles: Object.fromEntries(Object.entries(roles).map(([r, v]) => [r, { users: v.users, groups: v.groups }])) });
    // The security dialog loaded its own snapshot. Do not advance an older editor.
    if (st && (r.merged || st.o.version !== o.version)) {
      if (!st.dirty) { toast('Security saved'); here(); return st.again(); }
      st.stale = true;
      toast('Security saved. Copy your other edits and reload before saving again.', true);
      return;
    }
    if (st) { st.o.version = r.version; st.o.data.roles = roles; }
    toast('Security saved');
  };
  draw();
  const d = dialog(title || 'Security of ' + o.name, box, can ? [['Cancel', () => {}], ['Save', save, 'primary']] : [], 'big');
  if (after) d.el.addEventListener('close', after);
}
export async function versionsBox(id, done, st) {
  const here = onPage(), u = 'studio/objects/' + enc(id), [o, r] = await stay(Promise.all([api('GET', u), api('GET', u + '/versions')])), all = [{ version: o.version, at: null, by: '' }, ...r.filter(v => v.version !== o.version)];
  const choices = all.map(v => [String(v.version), 'Version ' + v.version + (v.version === o.version ? ' (latest)' : '')]);
  const d = dialog('Versions of ' + o.name, [table(['Version', 'Replaced', 'Saved by', ''], all.map(v => [v.version === o.version ? h('strong', {}, `${v.version}, latest`) : String(v.version), v.at ? new Date(v.at).toLocaleString(undefined, { timeZone: timeZone() }) : '–', v.by, v.version !== o.version && o.level !== 'viewer' && btn('Restore', async () => { if (!await confirmBox('Restore version ' + v.version + '?', (st?.dirty ? 'Your unsaved changes will be lost. ' : '') + 'It becomes the newest version. The current one stays in this list.', 'Restore')) return; await api('POST', u + '/restore', { version: v.version }); forgetNames(); toast('Restored'); here(); d.close(); setGuard(null); done?.(); }, 'small')])), all.length > 1 ? h('section', { class: 'block' }, h('h3', {}, 'Compare versions'), V.versionComparison(u, choices)) : h('p', { class: 'muted' }, 'Save another version to compare changes.')], [], 'big');
}

// ---- Object editor ----

async function editor(id, app) {
  const here = visit(); let o;
  try { o = await api('GET', 'studio/objects/' + enc(id)); } catch (e) { if (e.code === 404) throw new Error('This object doesn’t exist, or you can’t see it.'); throw e; }
  here();
  if (o.kind === 'application') return go('/papillon/suite/design/app/' + enc(id), true);
  const st = { o, app, dirty: false, can: o.level === 'editor' || o.level === 'admin', change: {}, extra: {}, keys: {}, center: h('div', { class: 'ed-center' }), tools: h('div', { class: 'ed-tools' }) }, again = () => editor(id, app);
  const mark = h('span', { class: 'saved', role: 'status' }, `Version ${o.version}`), save = btn(o.kind === 'processModel' ? 'Save & Publish' : 'Save', () => st.save().finally(() => setTimeout(status)), 'primary', { disabled: true, title: 'Ctrl+S' }), hist = h('div', { class: 'row tight' }), title = h('h1', {}, o.name);
  const status = () => {
    const dirty = st.dirty || st.pending;
    mark.className = dirty ? 'dirty' : 'saved';
    mark.textContent = dirty ? (st.drafted ? 'Draft, not published' : 'Unsaved changes') : `Version ${o.version}`;
    save.disabled = saving || !dirty || !st.can;
  };
  st.status = () => status(); st.again = () => { here(); setGuard(null); return again(); };
  let edits = 0, saving = false;
  st.editNumber = () => edits;
  st.publishing = () => saving;
  st.touch = () => { if (!st.can) return; edits++; st.dirty = true; st.drafted = false; status(); };
  st.save = async () => {
    if (saving || !st.dirty || !st.can) return;
    if (st.savingDraft) return toast('Wait for the draft to finish saving', true);
    if (st.stale) {
      dialog('Reload before saving again', [h('p', {}, 'This tab doesn’t show the latest version. Another save could overwrite changes.'), h('p', {}, 'Copy the edits you still need, then reload.')], [['Keep editing', () => {}, 'primary']]);
      return;
    }
    saving = true; status();
    let r, submitted;
    try {
      if (st.beforeSave && !await st.beforeSave()) return;
      submitted = edits;
      r = await api('PUT', 'studio/objects/' + enc(id), { version: o.version, ...st.collect() });
    } catch (e) {
      if (e.code === 409) {
        dialog('Changes not saved', [h('p', {}, e.message), h('p', {}, 'Your edits are still in this tab. Copy them before reloading.')], [['Keep editing', () => {}, 'primary']]);
        return;
      }
      // A failed connection or server error says nothing about the expression.
      if (e.code === 0 || e.code >= 500) throw e;
      st.failed?.(e); throw e;
    } finally { saving = false; status(); }
    forgetNames();
    // The page open now may have unsaved changes of its own to guard
    try { here(); } catch { toast(o.name + ' saved'); return; }
    if (r.merged && edits === submitted && !st.pending) {
      st.dirty = false; setGuard(null); toast('Saved and merged'); return again();
    }
    if (!r.merged) { o.version = r.version; st.published?.(); }
    if (r.merged) { st.stale = true; toast('Saved and merged. Copy your newer edits and reload this tab before saving them.'); return; }
    if (edits === submitted) { st.dirty = false; st.drafted = false; status(); }
    if (edits !== submitted || st.pending) { toast('Saved, but newer edits are still unsaved'); return; }
    toast('Saved'); if (st.reload) { setGuard(null); return again(); } st.saved?.();
  };
  // By default, everything edited in `change` and `extra` is sent
  st.collect = () => ({ ...(Object.keys(st.change).length && { change: st.change }), ...st.extra });
  let past = null;
  st.historyChanged = () => { if (!past) return; const [a, b] = hist.children; a.disabled = !past.canUndo; b.disabled = !past.canRedo; };
  st.useHistory = x => { past = x; fill(hist, h('button', { type: 'button', class: 'icon-btn', title: 'Undo (Ctrl+Z)', 'aria-label': 'Undo', disabled: true, onclick: () => past.undo() }, icon('undo')), h('button', { type: 'button', class: 'icon-btn', title: 'Redo (Ctrl+Shift+Z)', 'aria-label': 'Redo', disabled: true, onclick: () => past.redo() }, icon('redo'))); };
  const typing = e => e.target.matches?.('input:not([type=checkbox]):not([type=radio]),textarea');
  Object.assign(st.keys, { 'ctrl+s': () => { if (st.dirty && st.can) act(st.save)(); return true; }, 'ctrl+z': e => past && !typing(e) && (past.undo(), true), 'ctrl+shift+z': e => past && !typing(e) && (past.redo(), true), 'ctrl+y': e => past && !typing(e) && (past.redo(), true) });
  const renamed = () => { title.textContent = o.name; document.title = o.name + ' · ' + product('designer'); st.renamed?.(); status(); };
  const home = app && (await objects()).find(x => x.uuid === app), xml = async () => { const r = await stay(fetch(`/papillon/suite/api/studio/objects/${enc(id)}/xml`)); dialog('XML of ' + o.name, [h('p', { class: 'muted' }, 'What an export contains, as last saved.'), h('pre', { class: 'out', style: { maxHeight: '65vh', whiteSpace: 'pre' } }, await r.text())], [], 'big'); };
  const settings = () => [...(st.settings?.() || []), ['pencil', 'Properties…', () => propertiesBox(st, renamed)], ['lock', 'Security…', () => securityBox(id, st).then(status)], ['clock', 'Versions…', () => versionsBox(id, again, st)], null, ['tree', 'Dependents…', () => usesBox([o])], ['tree', 'Precedents…', () => usesBox([o], 'uses')], null, st.saveAs !== undefined && ['copy', 'Save As…', st.saveAs], canCopy(o.kind) && ['copy', 'Duplicate…', () => duplicateBox(o, app)], ['download', 'Download', () => { location.href = '/papillon/suite/api/studio/export?ids=' + enc(id); }], ['code', 'View as XML', xml], null, o.level === 'admin' && ['trash', 'Delete…', () => removeBox([o], () => { st.dirty = false; go(app ? `/papillon/suite/design/app/${app}/build` : '/papillon/suite/design/objects'); }), { danger: true }]];
  const body = h('div', { class: 'ed-body' }), people = h('span', { class: 'ed-people', role: 'status', 'aria-label': 'Also here' }); st.newer = h('div', { class: 'ed-newer' });
  frame({ obj: o, app: home, back: home ? [`/papillon/suite/design/app/${app}/build`, home.name] : ['/papillon/suite/design/objects', 'Objects'], title: h('div', { class: 'dz-title' }, title, st.after = h('span', { class: 'ed-after' })), mark: [st.center, h('span', { class: 'grow' }), people, mark, !st.can && h('span', { class: 'chip' }, icon('eye'), 'Read only')], tools: [hist, st.tools, st.can && save], settings, full: true, keys: st.keys, body: h('div', { class: 'studio' }, st.bar = h('div', { class: 'ed-bar', hidden: true }), st.newer, body) });
  // Design guidance for the saved version, as a button beside the name
  const guide = async () => { const l = (await api('GET', 'studio/health?object=' + enc(id))).findings, w = l.filter(x => x.level === 'warning').length; fill(st.after, l.length > 0 && h('button', { type: 'button', class: 'guide' + (w ? ' warn' : ''), title: 'Design guidance', 'aria-label': `Design guidance: ${l.length}`, onclick: () => dialog('Design Guidance', [['warning', 'Warnings'], ['recommendation', 'Recommendations']].map(([k, n]) => { const s = l.filter(x => x.level === k); return s.length > 0 && h('section', { class: 'guide-list ' + k }, h('h3', {}, n), h('ul', {}, s.map(x => h('li', {}, h('strong', {}, x.group + ': '), x.text + '.')))); })) }, icon(w ? 'warning' : 'info'), l.length)); }, st_save = st.save; st.save = async () => { await st_save(); guide().catch(() => {}); }; guide().catch(() => {});
  setGuard(() => st.pending || st.dirty && !st.drafted); visited(o, app);
  // Others with this object open, and newer versions they save
  let told = 0;
  let pinged = 0;
  const present = async () => {
    if (!document.body.contains(body)) { clearInterval(ping); removeEventListener('focus', seen); api('POST', `studio/objects/${enc(id)}/presence`, { leaving: true }, true).catch(() => {}); return; }
    // Only a person at work keeps the session alive, not an editor left open
    const idle = lastUse() < pinged; pinged = Date.now();
    let r; try { r = await api('POST', `studio/objects/${enc(id)}/presence`, { editing: st.dirty }, idle); } catch { return; }
    fill(people, r.others.map(p => h('span', { class: 'chip' + (p.editing ? ' warn' : ''), title: p.editing ? `${p.name} has unsaved changes here. Separate edits can be merged on save` : `${p.name} has this open` }, icon('user'), p.name.split(' ')[0], p.editing && ' (editing)')));
    if (r.version > o.version && r.version !== told && !saving) {
      told = r.version;
      fill(st.newer, h('div', { class: 'notice warn row', role: 'alert' }, h('span', { class: 'grow' }, `${r.savedBy} saved version ${r.version}. ` + (st.dirty ? 'Save to merge separate edits. Conflicting changes will stay in this tab.' : 'Reload to see it.')), btn('Reload', () => { setGuard(null); again(); }, st.dirty ? '' : 'primary')));
    }
  };
  const ping = setInterval(present, 20000), seen = () => present(); present(); addEventListener('focus', seen);
  const touch0 = st.touch; st.touch = () => { const was = st.dirty; touch0(); if (!was && st.dirty) present(); };
  if (o.kind === 'document') {
    const path = 'documents/' + enc(id) + '/versions';
    const draw = async () => {
      const versions = await api('GET', path), file = h('input', { type: 'file', 'aria-label': 'New version' });
      const upload = async () => {
        if (!file.files.length) return toast('Choose a file first', true);
        const data = new FormData(); data.append('file', file.files[0]);
        await api('POST', path + '?version=' + versions[0].version, data);
        await draw(); toast('Version uploaded');
      };
      fill(body, h('div', { class: 'ed-pad' }, h('h2', {}, 'File versions'),
        st.can && h('div', { class: 'row' }, file, btn('Upload new version', upload, 'primary')),
        table(['Version', 'Uploaded by', 'When', 'Bytes'], versions.map(v => [
          h('a', { href: '/papillon/suite/api/' + path + '/' + v.version, download: '' }, 'Download version ' + v.version),
          v.by, ago(v.at), v.size]))));
    };
    return draw();
  }
  if (o.kind === 'interface') return (await import('./designer.js')).designer(st, body);
  if (o.kind === 'processModel') return (await import('./modeler.js')).modeler(st, body);
  return (await import('./objects.js')).editObject(st, body);
}

// ---- Inputs and test values, shared by interfaces, rules, decisions and integrations ----

/** Loads saved test values. Returns the default set: {input: {expr, type}}. */
export async function defaults(st) { st.tests = await api('GET', `studio/objects/${enc(st.o.uuid)}/tests`); return structuredClone(st.tests.cases.find(c => c.default)?.inputs || {}); }
const keepTests = st => api('PUT', `studio/objects/${enc(st.o.uuid)}/tests`, st.tests);
export const testInputs = (st, tests) => Object.fromEntries((st.o.data.params || []).map(p => [p.name, { expr: tests[p.name]?.expr || '', type: p.type }]));
/** One expression box per input. */
export function valueRows(st, tests, onchange) { return (st.o.data.params || []).map(p => h('div', { class: 'test-row' }, h('div', {}, h('strong', {}, p.name), h('small', {}, typeName(p.type))), exprEditor(tests[p.name]?.expr || '', { compact: true, label: 'Test value for ' + p.name, placeholder: { Text: '"text"', Integer: '1', Decimal: '1.5', Date: 'today()', Boolean: 'true', User: 'loggedInUser()' }[typeName(p.type)] || 'null', onchange: v => { tests[p.name] = { expr: v, type: p.type }; onchange?.(); } }).el)); }
export function testBox(st, tests, done) {
  if (!(st.o.data.params || []).length) return toast('Add a rule input first. Then you can try different values here');
  const work = structuredClone(tests), rows = h('div', {}), draw = () => fill(rows, valueRows(st, work)), pickS = h('select', { class: 'slim', 'aria-label': 'Saved values' });
  const cases = () => fill(pickS, h('option', { value: '' }, st.tests.cases.length ? 'Load a test scenario…' : 'No test scenarios yet'), st.tests.cases.map((c, i) => h('option', { value: i }, c.name + (c.default ? ' (default)' : '')))); cases();
  pickS.onchange = () => { const c = st.tests.cases[pickS.value]; if (!c) return; for (const k of Object.keys(work)) delete work[k]; Object.assign(work, structuredClone(c.inputs)); draw(); };
  const saveAs = () => { const n = input(st.tests.cases[pickS.value]?.name || ''), d = h('input', { type: 'checkbox', checked: !st.tests.cases.length }); dialog('Save Test Scenario', [field('Name', n), h('label', { class: 'one' }, d, 'Use these when the object opens')], [['Cancel', () => {}], ['Save', async () => { if (!n.value.trim()) throw new Error('Give them a name'); const old = st.tests.cases.find(c => c.name === n.value), c = { assert: { kind: 'runs' }, ...old, name: n.value, inputs: structuredClone(work) }; if (d.checked) st.tests.cases.forEach(x => { x.default = false; }); c.default = d.checked || (old?.default ?? false); old ? Object.assign(old, c) : st.tests.cases.push(c); await keepTests(st); cases(); toast('Values saved'); }, 'primary']]); n.focus(); };
  const manage = () => { const out = h('div', {}), dr = () => fill(out, table(['Name', 'Default', ''], st.tests.cases.map((c, i) => [c.name, h('input', { type: 'radio', name: 'def', checked: c.default, 'aria-label': 'Use by default', onchange: act(async () => { st.tests.cases.forEach(x => { x.default = x === c; }); await keepTests(st); }) }), btn('Delete', async () => { st.tests.cases.splice(i, 1); await keepTests(st); dr(); cases(); }, 'small')]), 'Nothing saved yet.')); dr(); dialog('Manage Test Scenarios', out); };
  draw(); dialog('Configure Test Values', [h('p', { class: 'muted' }, 'Write each value as an expression. They are used for this preview only.'), h('div', { class: 'row', style: { marginBottom: '12px' } }, pickS, btn('Save As…', saveAs, 'small', { disabled: !st.can }), st.tests.cases.length > 0 && btn('Manage', manage, 'small ghost')), rows], [['Cancel', () => {}], ['Test', () => { for (const k of Object.keys(tests)) delete tests[k]; Object.assign(tests, work); done(); }, 'primary']], 'big');
}
export async function editRuleInput(st, p, changed, binding = false) {
  const ps = st.o.data.params ??= [];
  const t = await typeBox(p?.type || 'Text'), n = input(p?.name || '', { readonly: !st.can }), d = input(p?.description || '', { readonly: !st.can }), i = ps.indexOf(p);
  const put = again => () => { if (!/^[A-Za-z_]\w*$/.test(n.value)) throw new Error('Start the name with a letter, then use only letters, numbers and _'); if (ps.some(x => x !== p && x.name.toLowerCase() === n.value.toLowerCase())) throw new Error('That name is taken. Choose another one'); const from = p?.name; if (p) Object.assign(p, { name: n.value, type: t.type, description: d.value }); else ps.push({ name: n.value, type: t.type, description: d.value }); changed(from, n.value); if (again) setTimeout(() => editRuleInput(st, null, changed)); };
  const move = by => () => { ps.splice(i, 1); ps.splice(i + by, 0, p); changed(); };
  dialog(p ? 'Rule input' : 'New rule input', [field('Name', n, p ? 'Other objects that name this input when calling aren’t renamed' : null), t.el, field('Description', d)], st.can ? [...(p ? [['Delete', () => { ps.splice(i, 1); changed(p.name, null); }, 'danger'], ...(i > 0 ? [['Move up', move(-1)]] : [])] : binding ? [] : [['Add and add another', put(true)]]), ['Cancel', () => {}], [p ? 'Done' : 'Add', put(false), 'primary']] : []); n.focus();
}

export function valueButton(name, value, onclick) {
  const button = h('button', { type: 'button', class: 'val', onclick }, value);
  { const v = button.textContent; button.setAttribute('aria-label', `Value of ${name} — ${v.length > 60 ? v.slice(0, 60) + '…' : v}`); }
  return button;
}

/** The list of rule inputs. `o.changed(from, to)` is told about additions, removals and new names. */
export function inputsPanel(st, o = {}) {
  const ps = st.o.data.params ??= [], changed = o.changed || (() => {});
  const edit = p => editRuleInput(st, p, changed);
  return pane('Rule Inputs', st.can && h('button', { type: 'button', class: 'icon-btn add-input', title: 'New rule input (Ctrl+I)', 'aria-label': 'Add rule input', onclick: act(() => edit(null)) }, icon('plus-circle')), ps.length ? h('table', { class: 'mini' }, h('thead', {}, h('tr', {}, h('th', {}, 'Name'), h('th', {}, o.show ? 'Value' : 'Type'))), h('tbody', {}, ps.map(p => h('tr', {}, h('td', { title: typeName(p.type) }, h('button', { type: 'button', class: 'linkish', onclick: act(() => edit(p)) }, p.name)), h('td', {}, o.show ? valueButton(p.name, o.show(o.vars[p.name.toLowerCase()]), () => o.see('ri!' + p.name, o.vars[p.name.toLowerCase()])) : typeName(p.type)))))) : h('p', { class: 'muted' }, 'None. Inputs are values passed in when this is used.'));
}
const folded = new Set(JSON.parse(localStorage.getItem('pp-folded') || '[]'));
/** A section of a side pane that folds away, and stays that way. */
export function pane(name, tools, ...body) { const e = h('details', { class: 'acc', open: !folded.has(name), ontoggle: () => { if (!e.isConnected) return; e.open ? folded.delete(name) : folded.add(name); localStorage.setItem('pp-folded', JSON.stringify([...folded])); } }, h('summary', {}, h('span', { class: 'grow' }, name)), tools && h('div', { class: 'acc-tools row tight' }, tools), h('div', { class: 'acc-in' }, body)); return e; }
/** The arrow that hides a side pane. */
export function handle(el, side, name) { const key = 'pp-hide-' + name, set = v => { el.classList.toggle('gone', v); b.setAttribute('aria-expanded', String(!v)); b.title = v ? `Show ${name}` : `Hide ${name}`; fill(b, icon((side === 'right') !== v ? 'chevron-left' : 'chevron-right')); localStorage.setItem(key, v ? '1' : ''); dispatchEvent(new Event('resize')); }, b = h('button', { type: 'button', class: 'pane-arrow ' + side, 'aria-label': `Show or hide ${name}`, onclick: () => set(!el.classList.contains('gone')) }); set(localStorage.getItem(key) === '1'); return b; }
/** Runs one test case. Gives ['pass' | 'fail' | 'error', result, why]. */
async function tryCase(params, c, run) {
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  try { const inputs = Object.fromEntries((params || []).map(p => [p.name, { expr: c.inputs[p.name]?.expr || '', type: p.type }])), r = await run(inputs); if (c.assert.kind === 'output') { const w = await api('POST', 'studio/test', { expression: c.assert.value }); return same(w.value, r.value) ? ['pass', r] : ['fail', r, `Expected ${w.text}`]; } if (c.assert.kind === 'expression') { const e = { ...inputs, output: { expr: 'a!fromJson(' + JSON.stringify(JSON.stringify(r.value)).replace(/\\"/g, '""').replace(/\\\\/g, '\\') + ')', type: 'Any Type' } }, w = await api('POST', 'studio/test', { expression: c.assert.value.replace(/\btest!output\b/g, 'ri!output'), inputs: e }); return w.value === true ? ['pass', r] : ['fail', r, 'The check wasn’t true']; } return ['pass', r]; } catch (e) { return ['error', null, e.message]; }
}
/** The same for a saved object, as `studio/objects/{id}` returns it. */
export const checkCase = (o, c) => tryCase(o.data.params, c, inputs => api('POST', `studio/objects/${enc(o.uuid)}/run`, { inputs }));
/** Test cases: saved inputs with what should come out. `run(inputs)` gives {value, text, type, ms}. */
export function testCases(st, run, current) {
  const out = h('div', {}), results = new Map();
  const one = c => tryCase(st.o.data.params, c, run);
  const edit = c => { const n = input(c?.name || ''), d = h('input', { type: 'checkbox', checked: !!c?.default }), vals = structuredClone(c?.inputs || current?.() || {}), k = select([['runs', 'It runs without an error'], ['output', 'The output equals…'], ['expression', 'This is true…']], c?.assert.kind || 'runs'), e = exprEditor(c?.assert.value || '', { label: 'Check', height: '110px' }), eb = h('div', { class: 'f' }, e.el, h('small', {}, 'In a check, test!output is the result and ri! holds the inputs.')), dr = () => { eb.hidden = k.value === 'runs'; }; k.onchange = dr; dr();
    dialog(c ? 'Test Case' : 'New Test Case', [field('Name', n), h('div', { class: 'lbl' }, 'Inputs'), valueRows(st, vals), field('Passes when', k), eb, h('label', { class: 'one' }, d, 'Use these inputs when the object opens')], [['Cancel', () => {}], ['Save', async () => { if (!n.value.trim()) throw new Error('Give it a name'); if (d.checked) st.tests.cases.forEach(x => { x.default = false; }); const v = { name: n.value, default: d.checked, inputs: vals, assert: { kind: k.value, value: e.value } }; c ? Object.assign(c, v) : st.tests.cases.push(v); await keepTests(st); draw(); }, 'primary']], 'big'); n.focus(); };
  const all = async () => { for (const c of st.tests.cases) { results.set(c, await one(c)); draw(); } const bad = st.tests.cases.filter(c => results.get(c)[0] !== 'pass').length; toast(bad ? `${bad} of ${st.tests.cases.length} didn’t pass` : 'Every test case passed', !!bad); };
  const draw = () => fill(out, h('div', { class: 'row', style: { marginBottom: '10px' } }, btn('Run All Tests', all, 'small', { disabled: !st.tests.cases.length }), st.can && btn('New Test Case', () => edit(null), 'small')), table(['Name', 'Result', ''], st.tests.cases.map((c, i) => { const r = results.get(c); return [[h('button', { type: 'button', class: 'linkish', onclick: () => edit(c) }, c.name + (c.default ? ' (default)' : '')), h('small', { class: 'muted block-s' }, { runs: 'It runs', output: 'Output matches', expression: 'Check is true' }[c.assert.kind])], r ? [h('span', { class: r[0] === 'pass' ? 'up' : 'down' }, { pass: 'Passed', fail: 'Failed', error: 'Error' }[r[0]]), h('small', { class: 'muted block-s' }, r[2] || `${r[1].ms.toFixed(1)} ms`)] : '–', st.can && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Actions for ' + c.name, onclick: e => popMenu(e.currentTarget, [['pencil', 'Edit…', () => edit(c)], ['copy', 'Duplicate', async () => { st.tests.cases.splice(i + 1, 0, { ...structuredClone(c), name: c.name + ' copy', default: false }); await keepTests(st); draw(); }], ['trash', 'Delete', async () => { st.tests.cases.splice(i, 1); await keepTests(st); draw(); }, { danger: true }]]) }, icon('dots'))]; }), 'Save inputs with what should come out, then run them all after each change.'));
  draw(); return out;
}
