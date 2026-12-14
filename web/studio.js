// Papillon Studio: applications, object lists, and the frame around every designer.
import { fill, $, h, api, mount, link, icon, go, dialog, field, input, select, btn, toast, act, ago, table, confirmBox, session, setGuard, uid, popMenu, account } from './core.js';
import { exprEditor, catalog, forgetNames } from './expr.js';

export const KIND = { application: 'Application', rule: 'Expression rule', interface: 'Interface', constant: 'Constant', decision: 'Decision', integration: 'Integration', connectedSystem: 'Connected system', recordType: 'Record type', processModel: 'Process model', site: 'Site', webApi: 'Web API', group: 'Group', groupType: 'Group type', rulesFolder: 'Rule folder', folder: 'Folder', processModelFolder: 'Process model folder', document: 'Document', dataStore: 'Data store', datatype: 'Data type', report: 'Report', tempoFeed: 'Feed', communityKnowledgeCenter: 'Knowledge center' };
const ICON = { application: 'archive', rule: 'code', interface: 'desktop', constant: 'tag', decision: 'table', integration: 'bolt', connectedSystem: 'link', recordType: 'database', processModel: 'sitemap', site: 'globe', webApi: 'external', group: 'users', groupType: 'users', rulesFolder: 'folder', folder: 'folder', processModelFolder: 'folder', communityKnowledgeCenter: 'folder', document: 'file', dataStore: 'database', datatype: 'list', report: 'bar-chart' };
/** What New offers, in groups, with a line on what each is for. */
const MAKE = [['Data', ['recordType', 'connectedSystem', 'integration', 'webApi']], ['Process and rules', ['processModel', 'rule', 'decision', 'constant']], ['Screens', ['interface', 'site']], ['Organising', ['rulesFolder', 'folder', 'group']]];
const ABOUT = { recordType: 'Data people work with, its list, views and actions', connectedSystem: 'The address and sign-in of another system', integration: 'One call to another system', webApi: 'Lets other systems call this application', processModel: 'Steps, forms and decisions over time', rule: 'A reusable calculation or query', decision: 'A table of conditions and results', constant: 'One value used in many places', interface: 'A form, page or part of one', site: 'Pages gathered for people to use', rulesFolder: 'Holds rules, interfaces and constants', folder: 'Holds documents', group: 'People who share permissions' };
export const enc = encodeURIComponent;
export { exprEditor, catalog };
export const objects = app => api('GET', 'studio/objects' + (app ? '?app=' + enc(app) : ''));
export const kindIcon = k => h('span', { class: 'kind k-' + k, title: KIND[k] || k }, icon(ICON[k] || 'file'));
const canCopy = k => ['rule', 'interface', 'constant', 'decision', 'integration', 'connectedSystem', 'recordType', 'processModel', 'site', 'webApi', 'report'].includes(k);
const pathOf = (o, app) => o.kind === 'application' ? '/suite/studio/app/' + enc(o.uuid) : app ? `/suite/studio/app/${enc(app)}/${enc(o.uuid)}` : '/suite/studio/object/' + enc(o.uuid);

const TYPE = { string: 'Text', int: 'Integer', double: 'Decimal', boolean: 'Boolean', dateTime: 'DateTime', Datetime: 'DateTime', date: 'Date', time: 'Time', Variant: 'Any Type', '': 'Any Type' };
let typeNames = new Map();
/** A short name for a stored type, with record types shown by name. */
export const typeName = t => { const list = /\?list$/.test(t || ''), b = (t || '').replace(/\?list$/, ''), u = /recordtype:datatype\}(.+)$/.exec(b)?.[1], s = b.replace(/^\{.*\}/, ''), n = u ? typeNames.get(u) || 'Record' : TYPE[s] || s; return n + (list ? ' (list)' : ''); };
/** A type chooser: simple types, then record types and data types. Read `.type`. */
export async function typeBox(value = 'Text') {
  const [c, all] = await Promise.all([catalog(), objects()]), list = /\?list$/.test(value), base = value.replace(/\?list$/, ''), simple = TYPE[base.replace(/^\{.*\}/, '')] && !/recordtype/.test(base) ? TYPE[base.replace(/^\{.*\}/, '')] : base;
  const g = (l, o) => o.length > 0 && h('optgroup', { label: l }, o.map(([v, t]) => h('option', { value: v, selected: v === simple }, t))), recs = all.filter(o => o.kind === 'recordType').map(r => ['{urn:com:appian:recordtype:datatype}' + r.uuid, r.name]), dts = all.filter(o => o.kind === 'datatype').map(r => [r.uuid, r.name]), known = [...c.types, ...recs.map(x => x[0]), ...dts.map(x => x[0])].includes(simple);
  const s = h('select', { id: uid() }, g('Simple types', c.types.map(t => [t, t])), g('Record types', recs), g('Data types', dts), !known && h('option', { value: simple, selected: true }, typeName(simple))), l = h('input', { type: 'checkbox', checked: list });
  return { el: h('div', { class: 'f' }, h('label', { for: s.id }, 'Type'), s, h('label', { class: 'one', style: { marginTop: '8px' } }, l, 'List of these')), get type() { return s.value + (l.checked ? '?list' : ''); } };
}

// ---- Frame ----

/** Draws Studio around `body`. `nav` is a list of [icon, label, path or action, current]. */
function frame({ crumbs = [], nav, body, title, full, keys }) {
  const top = h('header', { class: 'top studio-top' }, h('a', { class: 'brand', href: '/suite/studio', onclick: e => { e.preventDefault(); go('/suite/studio'); } }, h('img', { src: '/suite/static/logo.svg', alt: '' }), 'Studio'),
    h('nav', { class: 'crumb', 'aria-label': 'Location' }, crumbs.map(([l, p]) => [h('span', { 'aria-hidden': 'true' }, '/'), p ? link(p, l) : h('span', { 'aria-current': 'page' }, l)])), h('span', { class: 'grow' }),
    h('button', { type: 'button', class: 'goto', onclick: () => switcher() }, icon('search'), h('span', {}, 'Go to an object'), h('kbd', {}, 'Ctrl+K')),
    h('button', { type: 'button', class: 'top-btn', 'aria-haspopup': 'menu', onclick: e => popMenu(e.currentTarget, [['home', 'Home', () => go('/suite/')], session.user.role === 'admin' && ['cog', 'Admin console', () => go('/suite/admin')]]) }, icon('table'), h('span', { class: 'sr' }, 'Other parts of Papillon')), account());
  mount([top, h('main', { class: full ? 'full' : 'studio-main' }, nav && h('nav', { class: 'rail', 'aria-label': 'Studio' }, nav.map(n => n === null ? h('hr', {}) : typeof n[2] === 'string' ? (() => { const a = link(n[2], icon(n[0]), h('span', {}, n[1])); if (n[3]) a.setAttribute('aria-current', 'page'); return a; })() : h('button', { type: 'button', onclick: act(n[2]) }, icon(n[0]), h('span', {}, n[1])))), nav ? h('div', { class: 'studio-page' }, body) : body)], title);
  document.onkeydown = e => {
    if (!top.isConnected) { document.onkeydown = null; return; }
    const c = (e.ctrlKey || e.metaKey ? 'ctrl+' : '') + (e.altKey ? 'alt+' : '') + (e.shiftKey ? 'shift+' : '') + e.key.toLowerCase();
    if (c === 'ctrl+k') { e.preventDefault(); if (!$('dialog[open]')) switcher(); return; }
    if ($('dialog[open]')) return; if (keys?.[c]?.(e)) e.preventDefault();
  };
}
const homeNav = on => [['archive', 'Applications', '/suite/studio', on === 'apps'], ['list', 'All objects', '/suite/studio/all', on === 'all'], ['trash', 'Deleted objects', '/suite/studio/deleted', on === 'deleted'], ...(session.user.role === 'admin' ? [null, ['sitemap', 'Processes', '/suite/admin/processes'], ['upload', 'Deployments', '/suite/admin/deployments']] : [])];
const recent = () => { try { return JSON.parse(localStorage.getItem('pp-recent')) || []; } catch { return []; } };
const visited = (o, app) => localStorage.setItem('pp-recent', JSON.stringify([{ uuid: o.uuid, kind: o.kind, name: o.name, app }, ...recent().filter(r => r.uuid !== o.uuid)].slice(0, 12)));
async function switcher() {
  const all = await objects(), old = recent().map(r => { const o = all.find(x => x.uuid === r.uuid); return o && { ...o, app: r.app }; }).filter(Boolean);
  const q = input('', { type: 'search', placeholder: 'Type part of a name', 'aria-label': 'Find an object' }), out = h('div', { class: 'pal switch' }), hint = h('p', { class: 'muted' }); let at = 0;
  const draw = () => { const t = q.value.toLowerCase(), l = t ? all.filter(o => o.name.toLowerCase().includes(t)).sort((a, b) => !a.name.toLowerCase().startsWith(t) - !b.name.toLowerCase().startsWith(t)).slice(0, 40) : old; hint.textContent = t ? (l.length ? '' : 'Nothing matches.') : old.length ? 'Opened recently' : 'Objects you open will be listed here.'; at = 0; fill(out, l.map((o, i) => h('button', { type: 'button', class: i ? '' : 'on', onclick: e => { const p = pathOf(o, o.app || current); if (e.ctrlKey || e.metaKey) return open(p, '_blank', 'noopener'); d.close(); go(p); } }, kindIcon(o.kind), h('span', { class: 'grow' }, o.name), h('span', { class: 'muted' }, KIND[o.kind])))); };
  q.onkeydown = e => { const b = [...out.children]; if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); b[at]?.classList.remove('on'); at = (at + (e.key === 'ArrowDown' ? 1 : -1) + b.length) % (b.length || 1); b[at]?.classList.add('on'); b[at]?.scrollIntoView({ block: 'nearest' }); } else if (e.key === 'Enter') { e.preventDefault(); b[at]?.click(); } };
  const d = dialog('Go to an object', [q, hint, out]); q.oninput = draw; draw(); q.focus();
}
let current = null;

export async function open([a, id, obj]) {
  typeNames = new Map((await objects()).filter(o => o.kind === 'recordType').map(o => [o.uuid, o.name]));
  if (a === 'app' && id) { current = id; return obj ? editor(obj, id) : buildView(id); }
  current = null;
  if (a === 'object' && id) return editor(id, null);
  if (a === 'all') return buildView(null);
  if (a === 'deleted') return deletedView();
  const apps = (await objects()).filter(o => o.kind === 'application'), q = input('', { type: 'search', class: 'slim', placeholder: 'Find an application', 'aria-label': 'Find an application', oninput: () => draw() }), box = h('div', {});
  const draw = () => { const l = apps.filter(x => (x.name + x.description).toLowerCase().includes(q.value.toLowerCase())); fill(box, l.length ? h('div', { class: 'apps' }, l.map(x => { const e = link('/suite/studio/app/' + x.uuid, h('strong', {}, x.name), h('p', {}, x.description || 'No description'), h('small', {}, `Changed ${ago(x.updatedAt)}`)); e.className = 'app-link'; return e; })) : h('p', { class: 'empty' }, apps.length ? 'Nothing matches.' : 'No applications yet. Create one, or import a package.')); };
  frame({ nav: homeNav('apps'), title: 'Studio', body: [h('div', { class: 'head' }, h('h1', {}, 'Applications'), h('div', { class: 'row' }, q, session.user.role === 'admin' && btn('Import package', importBox), btn('New application', () => createBox('application', ''), 'primary'))), box] });
  draw();
}

// ---- Object grid ----

async function buildView(id) {
  const [all, app] = await Promise.all([objects(id), id && api('GET', 'studio/objects/' + enc(id))]);
  const list = all.filter(o => o.uuid !== id), picked = new Set(), types = new Set(), saved = JSON.parse(sessionStorage.getItem('pp-view-' + id) || '{}'); let sort = saved.sort || ['updatedAt', -1], tab = 'All objects', unused = null, who = '';
  (saved.types || []).forEach(t => types.add(t));
  const reload = () => buildView(id), chosen = () => list.filter(o => picked.has(o.uuid));
  const q = input(saved.q || '', { type: 'search', class: 'slim', placeholder: 'Find by name or description', 'aria-label': 'Find objects', oninput: () => draw() }), box = h('div', {}), bar = h('div', { class: 'grid-tools' }), side = h('div', { class: 'filters' });
  const kinds = [...new Set(list.map(o => o.kind))].sort((a, b) => (KIND[a] || a).localeCompare(KIND[b] || b)), people = [...new Set(list.map(o => o.updatedBy).filter(Boolean))].sort();
  const uses = o => usesBox(o.uuid, o.name), each = async (f, done) => { let n = 0; for (const o of chosen()) { await f(o); n++; } toast(`${n} object${n === 1 ? '' : 's'} ${done}`); forgetNames(); reload(); };
  const removeFrom = os => confirmBox(`Remove ${os.length === 1 ? os[0].name : os.length + ' objects'} from this application?`, 'The objects themselves stay in Papillon.', 'Remove').then(y => { if (!y) return; picked.clear(); os.forEach(o => picked.add(o.uuid)); return each(o => api('POST', `studio/apps/${enc(id)}/members`, { uuid: o.uuid, remove: true }), 'removed'); });
  const rowMenu = (o, at) => popMenu(at, [['pencil', 'Open', () => go(pathOf(o, id))], ['external', 'Open in a new tab', () => window.open(pathOf(o, id), '_blank', 'noopener')], null, canCopy(o.kind) && ['copy', 'Duplicate…', () => duplicateBox(o, id, reload)], ['link', 'Where it’s used…', () => uses(o)], ['clock', 'Versions…', () => versionsBox(o.uuid, reload)], ['lock', 'Security…', () => securityBox(o.uuid)], null, id && ['minus', 'Remove from application', () => removeFrom([o])], ['trash', 'Delete…', () => removeBox([o], reload), { danger: true }]]);
  const order = { name: o => o.name.toLowerCase(), kind: o => KIND[o.kind] || o.kind, updatedAt: o => o.updatedAt, description: o => o.description.toLowerCase() };
  function shown() { const t = q.value.toLowerCase(); return list.filter(o => (!types.size || types.has(o.kind)) && (!who || o.updatedBy === who) && (tab !== 'Unreferenced' || unused?.has(o.uuid)) && (o.name + ' ' + o.description).toLowerCase().includes(t)).sort((a, b) => { const [x, y] = [order[sort[0]](a), order[sort[0]](b)]; return (x < y ? -1 : x > y ? 1 : 0) * sort[1]; }); }
  function draw() {
    sessionStorage.setItem('pp-view-' + id, JSON.stringify({ q: q.value, types: [...types], sort }));
    const r = shown(), some = chosen(), one = some.length === 1 && some[0], allOn = r.length > 0 && r.every(o => picked.has(o.uuid));
    fill(side, h('h2', {}, 'Object type'), kinds.map(k => h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: types.has(k), onchange: e => { e.target.checked ? types.add(k) : types.delete(k); draw(); } }), kindIcon(k), h('span', { class: 'grow' }, KIND[k] || k), h('span', { class: 'muted' }, list.filter(o => o.kind === k).length))), types.size > 0 && h('button', { type: 'button', class: 'linkish', onclick: () => { types.clear(); draw(); } }, 'Show all types'), people.length > 1 && [h('h2', {}, 'Changed by'), select([['', 'Anyone'], ...people], who, { class: 'slim', 'aria-label': 'Changed by', onchange: e => { who = e.target.value; draw(); } })]);
    fill(bar, some.length ? [h('strong', {}, `${some.length} selected`), btn('Duplicate', () => duplicateBox(one, id, reload), 'small', { disabled: !one || !canCopy(one.kind) }), btn('Where used', () => uses(one), 'small', { disabled: !one }), btn('Security', () => securityBox(one.uuid), 'small', { disabled: !one }), id && btn('Remove from app', () => removeFrom(some), 'small'), btn('Delete', () => removeBox(some, reload), 'small danger'), btn('Clear', () => { picked.clear(); draw(); }, 'small ghost')] : h('span', { class: 'muted' }, `${r.length} of ${list.length} object${list.length === 1 ? '' : 's'}`));
    const th = (k, l) => h('th', { scope: 'col', 'aria-sort': sort[0] === k ? (sort[1] > 0 ? 'ascending' : 'descending') : null }, h('button', { type: 'button', class: 'sort', onclick: () => { sort = [k, sort[0] === k ? -sort[1] : k === 'updatedAt' ? -1 : 1]; draw(); } }, l, sort[0] === k && icon(sort[1] > 0 ? 'arrow-up' : 'arrow-down')));
    fill(box, r.length ? h('div', { class: 'scroll' }, h('table', { class: 'table objects' }, h('thead', {}, h('tr', {}, h('th', { class: 'tick' }, h('input', { type: 'checkbox', 'aria-label': 'Select all', checked: allOn, onchange: e => { r.forEach(o => e.target.checked ? picked.add(o.uuid) : picked.delete(o.uuid)); draw(); } })), th('name', 'Name'), th('kind', 'Type'), th('description', 'Description'), th('updatedAt', 'Last modified'), h('th', {}, h('span', { class: 'sr' }, 'Actions')))),
      h('tbody', {}, r.slice(0, 500).map(o => h('tr', { class: picked.has(o.uuid) ? 'on' : '', oncontextmenu: e => { e.preventDefault(); rowMenu(o, { x: e.clientX, y: e.clientY }); } }, h('td', { class: 'tick' }, h('input', { type: 'checkbox', 'aria-label': 'Select ' + o.name, checked: picked.has(o.uuid), onchange: e => { e.target.checked ? picked.add(o.uuid) : picked.delete(o.uuid); draw(); } })), h('td', {}, h('div', { class: 'nm' }, kindIcon(o.kind), link(pathOf(o, id), o.name))), h('td', { class: 'muted nowrap' }, KIND[o.kind] || o.kind), h('td', { class: 'muted' }, h('span', { class: 'clip', title: o.description }, o.description)), h('td', { class: 'muted nowrap' }, `${ago(o.updatedAt)} by ${o.updatedBy ?? ''}`), h('td', { class: 'tick' }, h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Actions for ' + o.name, onclick: e => rowMenu(o, e.currentTarget) }, icon('dots')))))))) : h('p', { class: 'empty' }, list.length ? (tab === 'Unreferenced' && !unused?.size ? 'Everything here is used somewhere.' : 'Nothing matches.') : 'This application is empty. Use New to add the first object.'), r.length > 500 && h('p', { class: 'muted' }, `Showing 500 of ${r.length}. Narrow the search to see the rest.`));
  }
  const tabs = h('div', { class: 'tabs2 wide', role: 'group', 'aria-label': 'View' }, ['All objects', 'Unreferenced'].map(x => h('button', { type: 'button', 'aria-pressed': String(x === tab), onclick: act(async e => { const b = e.currentTarget; if (x === 'Unreferenced' && !unused) unused = new Set(await api('GET', 'studio/unreferenced')); tab = x; for (const c of tabs.children) c.setAttribute('aria-pressed', String(c === b)); draw(); }) }, x)));
  const newBtn = h('button', { type: 'button', class: 'btn primary', 'aria-haspopup': 'menu', onclick: () => newBox(id) }, icon('plus'), 'New');
  const settings = e => popMenu(e.currentTarget, [['pencil', 'Properties…', () => propertiesBox({ o: app, can: app.level !== 'viewer' }, reload)], ['lock', 'Security…', () => securityBox(id)], ['clock', 'Versions…', () => versionsBox(id, reload)], null, ['trash', 'Delete application…', () => removeBox([app], () => go('/suite/studio')), { danger: true }]]);
  frame({
    crumbs: id ? [[app.name]] : [], title: app?.name || 'All objects', nav: id ? [['table', 'Build', '/suite/studio/app/' + id, true], ['download', 'Export', async () => { location.href = '/suite/api/studio/export/' + enc(id); }], ...(session.user.role === 'admin' ? [['upload', 'Import', importBox], ['clock', 'Deployments', '/suite/admin/deployments'], ['sitemap', 'Processes', '/suite/admin/processes']] : []), null, ['archive', 'All applications', '/suite/studio'], ['trash', 'Deleted objects', '/suite/studio/deleted']] : homeNav('all'),
    body: [h('div', { class: 'head' }, h('div', {}, h('h1', {}, app?.name || 'All objects'), app?.description && h('p', {}, app.description)), h('div', { class: 'row' }, id && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Application settings', title: 'Application settings', onclick: settings }, icon('cog')), id && btn('Add existing', () => addExisting(id, list)), newBtn)), h('div', { class: 'build' }, side, h('div', { class: 'grow' }, h('div', { class: 'row grid-top' }, tabs, h('span', { class: 'grow' }), q), bar, box))],
  });
  draw();
}
function newBox(app) { const d = dialog('New object', MAKE.map(([g, ks]) => { const l = ks.filter(k => k !== 'group' || session.user.role === 'admin'); return [h('h3', { class: 'menu-h' }, g), h('div', { class: 'tiles new' }, l.map(k => h('button', { type: 'button', onclick: act(() => { d.close(); return createBox(k, app); }) }, kindIcon(k), h('strong', {}, KIND[k]), h('span', {}, ABOUT[k]))))]; }), [], 'big'); }
async function addExisting(app, have) {
  const all = (await objects()).filter(o => o.kind !== 'application' && !have.some(x => x.uuid === o.uuid)), on = new Set(), q = input('', { type: 'search', placeholder: 'Find by name', 'aria-label': 'Find by name', oninput: () => draw() }), out = h('div', { class: 'checks' });
  const draw = () => { const l = all.filter(o => o.name.toLowerCase().includes(q.value.toLowerCase())).slice(0, 150); fill(out, l.map(o => h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: on.has(o.uuid), onchange: e => e.target.checked ? on.add(o.uuid) : on.delete(o.uuid) }), kindIcon(o.kind), h('span', { class: 'grow' }, o.name), h('span', { class: 'muted' }, KIND[o.kind]))), !l.length && h('p', { class: 'muted' }, 'Nothing matches.')); };
  dialog('Add existing objects', [q, out], [['Cancel', () => {}], ['Add', async () => { if (!on.size) throw new Error('Choose at least one object'); for (const u of on) await api('POST', `studio/apps/${enc(app)}/members`, { uuid: u }); toast(`${on.size} added`); buildView(app); }, 'primary']]); draw(); q.focus();
}
async function deletedView() {
  const l = await api('GET', 'studio/deleted'), apps = (await objects()).filter(o => o.kind === 'application');
  const back = o => { const a = select([['', 'No application'], ...apps.map(x => [x.uuid, x.name])], ''); dialog('Restore ' + o.name, [h('p', {}, 'It comes back as it was when it was deleted.'), o.kind !== 'application' && field('Add it to', a)], [['Cancel', () => {}], ['Restore', async () => { await api('POST', 'studio/deleted/' + enc(o.uuid), { app: a.value }); forgetNames(); toast(o.name + ' restored'); deletedView(); }, 'primary']]); };
  frame({ crumbs: [['Deleted objects']], nav: homeNav('deleted'), title: 'Deleted objects', body: [h('div', { class: 'head' }, h('div', {}, h('h1', {}, 'Deleted objects'), h('p', {}, 'Objects you manage that were deleted. Restoring one also brings back its history.'))), table(['Name', 'Type', 'Deleted', ''], l.map(o => [h('span', { class: 'nm' }, kindIcon(o.kind), o.name), KIND[o.kind] || o.kind, ago(o.at), btn('Restore', () => back(o), 'small')]), 'Nothing has been deleted.')] });
}
/** Lets the person choose an object. Resolves to it, or to null. */
export async function pick(title, test) {
  const all = (await objects()).filter(test);
  return new Promise(done => {
    const box = h('div', { class: 'pal switch' }), q = input('', { type: 'search', placeholder: 'Find by name', 'aria-label': 'Find by name', oninput: () => draw() });
    const draw = () => { const t = q.value.toLowerCase(), r = all.filter(o => o.name.toLowerCase().includes(t)).slice(0, 80); fill(box, r.map(o => h('button', { type: 'button', onclick: () => { done(o); d.close(); } }, kindIcon(o.kind), h('span', { class: 'grow' }, o.name), h('span', { class: 'muted' }, KIND[o.kind] || o.kind))), !r.length && h('p', { class: 'muted' }, all.length ? 'Nothing matches.' : 'There is nothing to choose yet.')); };
    const d = dialog(title, [q, box]); d.el.addEventListener('close', () => done(null)); draw(); q.focus();
  });
}

// ---- Creating and copying ----

const SIMPLE = ['Text', 'Integer', 'Decimal', 'Boolean', 'Date', 'DateTime', 'Time', 'User'], REFS = { Group: 'group', Document: 'document', Folder: 'folder', ProcessModel: 'processModel', RecordType: 'recordType' };
async function createBox(kind, app) {
  const [all, mine, home] = await Promise.all([objects(), app ? objects(app) : [], app ? api('GET', 'studio/objects/' + enc(app)) : null]);
  const prefix = home ? home.data.prefix || home.name.split(/\s+/).map(w => w[0]).join('').slice(0, 3).toUpperCase() : '', code = ['rule', 'interface', 'constant', 'decision', 'integration'].includes(kind);
  const n = input(prefix && kind !== 'application' ? prefix + (code ? '_' : ' ') : ''), desc = h('textarea', { rows: 2 }), parts = [field('Name', n, code ? 'Letters, numbers and _' : null), field('Description', desc)], get = {};
  const slug = () => n.value.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, ''), follow = (e, f) => { const s = () => { if (!e.dataset.own) e.value = f(); }; n.addEventListener('input', s); e.addEventListener('input', () => { e.dataset.own = 1; }); s(); };
  if (code || kind === 'processModel') { const fs = all.filter(o => o.kind === 'rulesFolder'), f = select([['', 'No folder'], ...fs.map(x => [x.uuid, x.name])], mine.find(o => o.kind === 'rulesFolder')?.uuid || ''); parts.push(field('Save in', f, 'Security can be inherited from the folder')); get.parent = () => f.value; }
  if (kind === 'application') { const p = input('', { maxlength: 8 }), g = h('input', { type: 'checkbox', checked: true }), admin = session.user.role === 'admin'; follow(p, () => n.value.split(/\s+/).filter(Boolean).map(w => w[0]).join('').slice(0, 3).toUpperCase()); parts.push(field('Prefix', p, 'Starts the name of every object, such as EQ_RequestForm'), h('label', { class: 'one' }, g, admin ? 'Create a rule folder, and groups for users and administrators' : 'Create a rule folder')); get.url = () => p.value; get.starter = () => g.checked; }
  if (kind === 'constant') {
    const t = select([...SIMPLE, ...Object.keys(REFS).map(k => [k, k.replace(/([a-z])([A-Z])/g, '$1 $2')])], 'Text'), many = h('input', { type: 'checkbox' }), v = h('textarea', { rows: 1 }), ref = h('div', {}); let chosen = null;
    const draw = () => { const k = REFS[t.value]; many.disabled = !!k; if (k) many.checked = false; v.parentNode && (v.parentNode.hidden = !!k); fill(ref, k && h('div', { class: 'row' }, h('span', {}, chosen?.name || 'Nothing chosen'), btn('Choose…', async () => { chosen = await pick('Choose', x => x.kind === k || (k === 'folder' && /older/.test(x.kind))) || chosen; draw(); }, 'small'))); };
    t.onchange = () => { chosen = null; draw(); }; parts.push(field('Type', t), h('label', { class: 'one f' }, many, 'List'), field('Value', v, 'For a list, put each item on its own line'), ref); draw();
    get.type = () => t.value + (many.checked ? '?list' : ''); get.value = () => chosen ? [chosen.uuid] : many.checked ? v.value.split('\n').map(s => s.trim()).filter(Boolean) : v.value;
  }
  if (kind === 'recordType') { const p = input(), t = input(); follow(p, () => n.value.trim() ? n.value.replace(/y$/, 'ie') + 's' : ''); follow(t, () => n.value.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_|_$/g, '')); parts.push(field('Plural name', p), field('Database table', t, 'An existing table, or a new one to create')); get.plural = () => p.value || n.value + 's'; get.table = () => t.value; }
  if (kind === 'site' || kind === 'webApi') { const u = input(); follow(u, slug); parts.push(field('Web address', u, kind === 'site' ? 'Follows /suite/sites/' : 'Follows /suite/webapi/')); get.url = () => u.value; }
  if (kind === 'webApi') { const m = select(['GET', 'POST', 'PUT', 'PATCH', 'DELETE'], 'GET'); parts.push(field('Method', m)); get.method = () => m.value; get.expression = () => 'a!httpResponse(\n  statusCode: 200,\n  headers: a!httpHeader(name: "Content-Type", value: "application/json"),\n  body: a!toJson(a!map(hello: "world"))\n)'; }
  if (kind === 'connectedSystem') { const b = input('', { type: 'url', placeholder: 'https://api.example.com/v1' }); parts.push(field('Base URL', b)); get.baseUrl = () => b.value; }
  if (kind === 'integration') { const c = select([['', 'None, enter an address'], ...all.filter(o => o.kind === 'connectedSystem').map(o => [o.uuid, o.name])], mine.find(o => o.kind === 'connectedSystem')?.uuid || ''); parts.push(field('Connected system', c)); get.connectedSystem = () => c.value; }
  dialog('New ' + (KIND[kind] || kind).replace(/^[A-Z](?=[a-z])/, c => c.toLowerCase()), h('form', { onsubmit: e => e.preventDefault() }, parts), [['Cancel', () => {}], ['Create', async () => {
    const x = Object.fromEntries(Object.entries(get).map(([k, f]) => [k, f()])), make = b => api('POST', 'studio/objects', b), r = await make({ kind, name: n.value, description: desc.value, app, ...x });
    if (kind === 'application' && x.starter) { const p = x.url || n.value; await make({ kind: 'rulesFolder', name: p + ' Rules', description: `Rules and interfaces for ${n.value}`, app: r.uuid }); if (session.user.role === 'admin') for (const g of ['Users', 'Administrators']) await make({ kind: 'group', name: `${p} ${g}`, description: `${g} of ${n.value}`, app: r.uuid }).catch(e => toast(`The ${g} group wasn’t created: ${e.message}`, true)); }
    forgetNames(); toast('Created'); go(kind === 'application' ? '/suite/studio/app/' + r.uuid : pathOf({ uuid: r.uuid }, app));
  }, 'primary']]); n.focus(); n.setSelectionRange(n.value.length, n.value.length);
}
function duplicateBox(o, app, done) {
  const web = ['site', 'webApi'].includes(o.kind), n = input(o.name + (/\W/.test(o.name) ? ' copy' : '_copy')), d = input(o.description), u = input(n.value.toLowerCase().replace(/[^a-z0-9]+/g, '-'));
  dialog('Duplicate ' + o.name, [h('p', { class: 'muted' }, 'Copies the last saved version.'), field('Name', n), field('Description', d), web && field('Web address', u)], [['Cancel', () => {}], ['Duplicate', async () => { const r = await api('POST', `studio/objects/${enc(o.uuid)}/duplicate`, { name: n.value, description: d.value, app: app || '', url: u.value }); forgetNames(); toast('Duplicated'); done ? done(r.uuid) : go(pathOf({ uuid: r.uuid }, app)); }, 'primary']]); n.select();
}
function importBox() {
  const p = h('input', { type: 'file', accept: '.zip' }), c = h('input', { type: 'file', accept: '.properties,.txt' }), out = h('div', {}), go1 = h('button', { type: 'button', class: 'btn primary', disabled: true }, 'Import');
  const run = async go => {
    if (!p.files[0]) return toast('Choose a package first', true);
    const f = new FormData(); f.append('package', p.files[0]); if (c.files[0]) f.append('customization', c.files[0]);
    fill(out, h('p', { role: 'status' }, go ? 'Importing…' : 'Inspecting…'));
    const { id } = await api('POST', 'studio/import' + (go ? '?go=1' : ''), f);
    let d; do { await new Promise(r => setTimeout(r, 400)); d = await api('GET', 'studio/deployment/' + id); } while (d.status === 'IN_PROGRESS');
    const s = d.summary, n = s.objects || s.objectsExpected, pr = s.problems;
    if (!n) return fill(out, h('p', { class: 'error' }, d.log));
    const msgs = (l, k, cls) => l.length > 0 && h('details', { open: cls === 'error' || l.length < 12 }, h('summary', {}, `${l.length} ${cls === 'error' ? 'errors' : 'warnings'}`), h('ul', {}, l.slice(0, 300).map(x => h('li', { class: cls === 'error' ? 'error' : '' }, h('strong', {}, x.objectName), ': ', x[k]))));
    fill(out, h('p', {}, h('strong', {}, go ? `${n.imported} imported, ${n.skipped} unchanged, ${n.failed} failed` : `${n.total} objects: ${n.imported} to import, ${n.skipped} unchanged, ${n.failed} with errors`)), msgs(pr.errors, 'errorMessage', 'error') || '', msgs(pr.warnings, 'warningMessage', 'warn') || '');
    go1.disabled = go; if (go) { forgetNames(); toast('Import finished'); open([]); }
  };
  go1.onclick = act(() => run(true));
  dialog('Import package', [h('p', { class: 'muted' }, 'Choose a ZIP exported from Appian or Papillon. Inspect shows what would change, and what Papillon can’t run yet.'), field('Package', p), field('Import customization file (optional)', c, 'Passwords, addresses and constants for this environment'), h('div', { class: 'row' }, btn('Inspect', () => run(false)), go1), h('div', { style: { marginTop: '14px' } }, out)], [], 'big');
}

// ---- Windows every object shares ----

async function removeBox(os, done) {
  const one = os.length === 1, sure = h('input', { type: 'checkbox' }); let used = [];
  if (one) used = (await api('GET', `studio/objects/${enc(os[0].uuid)}/uses`)).usedBy;
  dialog(one ? `Delete ${os[0].name}?` : `Delete ${os.length} objects?`, [used.length > 0 && h('div', { class: 'notice' }, h('p', {}, `It is used by ${used.length} object${used.length === 1 ? '' : 's'}, which will stop working:`), h('ul', {}, used.slice(0, 10).map(u => h('li', {}, u.name, ', ', (KIND[u.kind] || u.kind).toLowerCase())))), h('p', {}, 'You can bring it back later from Deleted objects.'), !one && h('label', { class: 'one' }, sure, 'Delete them even if other objects use them')], [['Cancel', () => {}], ['Delete', async () => {
    const kept = []; for (const o of os) try { await api('DELETE', `studio/objects/${enc(o.uuid)}${one || sure.checked ? '?force=1' : ''}`); } catch (e) { if (one) throw e; kept.push(`${o.name}: ${e.message}`); }
    forgetNames(); setGuard(null); kept.length ? toast('Not deleted. ' + kept.join('; '), true) : toast('Deleted'); done?.();
  }, 'primary danger']]);
}
export async function usesBox(id, name) {
  const r = await api('GET', `studio/objects/${enc(id)}/uses`), l = x => table(['Name', 'Type'], x.map(o => [h('span', { class: 'nm' }, kindIcon(o.kind), h('a', { href: pathOf(o, current), target: '_blank', rel: 'noopener' }, o.name)), KIND[o.kind] || o.kind]), 'None.');
  dialog(`Where ${name} is used`, [h('h3', { class: 'menu-h' }, `Used by (${r.usedBy.length})`), l(r.usedBy), h('h3', { class: 'menu-h' }, `Uses (${r.uses.length})`), l(r.uses)], [], 'big');
}
async function propertiesBox(st, done) {
  const { o } = st, ro = !st.can, n = input(o.name, { readonly: ro }), d = h('textarea', { rows: 3, value: o.description, readonly: ro }), code = ['rule', 'interface', 'constant', 'decision', 'integration'].includes(o.kind), all = code || o.kind === 'rulesFolder' ? (await objects()).filter(x => x.kind === 'rulesFolder' && x.uuid !== o.uuid) : [], had = o.parent || '', f = select([['', 'No folder'], ...all.map(x => [x.uuid, x.name]), ...(had && !all.some(x => x.uuid === had) ? [[had, 'A folder that isn’t here']] : [])], had, { disabled: ro });
  dialog(`${KIND[o.kind] || o.kind} properties`, [field('Name', n, code && !ro ? 'Objects that use it follow the new name' : null), field('Description', d), all.length > 0 && field('Save in', f), h('p', { class: 'muted small' }, 'UUID ', h('code', {}, o.uuid))], ro ? [] : [['Cancel', () => {}], ['Save', async () => {
    const r = await api('PUT', 'studio/objects/' + enc(o.uuid), { version: o.version, change: { name: n.value, description: d.value, ...(f.value && f.value !== had ? { fields: { parentUuid: f.value } } : {}) } });
    Object.assign(o, { version: r.version, name: n.value, description: d.value, parent: f.value || had }); if (o.model) Object.assign(o.model, { name: n.value, description: d.value }); if (o.kind === 'recordType') typeNames.set(o.uuid, o.name); forgetNames(); toast('Saved'); done?.();
  }, 'primary']]);
}
async function securityBox(id, st) {
  const [o, all] = await Promise.all([api('GET', 'studio/objects/' + enc(id)), objects()]), name = u => all.find(x => x.uuid === u)?.name || u, can = o.level === 'admin', roles = structuredClone(o.data.roles || {}), box = h('div', {}); let changed = false;
  if (!Object.keys(roles).length) return dialog('Security of ' + o.name, h('p', {}, o.kind === 'group' ? 'Groups are managed in the admin console.' : 'This type of object has no security of its own.'));
  const label = r => r.replace(/^(record_type|site|web_api|report)_/, '').replace(/^deny(\w+)/, 'deny $1').replace(/_/g, ' ').replace(/([a-z])([A-Z])/g, '$1 $2').toLowerCase().replace(/readers/, 'viewers').replace(/authors/, 'editors').replace(/^./, c => c.toUpperCase());
  const parent = o.parent && all.find(x => x.uuid === o.parent), has = r => Object.entries(roles).some(([k, v]) => r.test(k) && !/^deny/i.test(k) && (v.groups.length || v.users.length || v.all || v.inherit));
  const rank = ([r]) => (/deny/i.test(r) ? 10 : 0) + (/admin/i.test(r) ? 0 : /edit|author/i.test(r) ? 1 : /manage/i.test(r) ? 2 : /initiat/i.test(r) ? 3 : 4);
  const draw = () => fill(box, parent && h('p', { style: { marginBottom: '12px' } }, 'Folder: ', h('strong', {}, parent.name), '. Roles marked “Inherited” also include that folder’s people.'), !has(/admin/i) && h('p', { class: 'notice' }, 'No one is an administrator here, so only Papillon administrators can change this security.'), Object.entries(roles).some(([, v]) => v.users.length) && h('p', { class: 'notice' }, 'Individual people are listed. Groups are easier to look after, and move between environments.'),
    table(['Role', 'People and groups', 'From folder', ''], Object.entries(roles).sort((a, b) => rank(a) - rank(b)).map(([r, v]) => [label(r), h('div', { class: 'row' }, ...['groups', 'users'].flatMap(k => v[k].map(x => h('span', { class: 'chip' }, icon(k === 'groups' ? 'users' : 'user'), k === 'groups' ? name(x) : x, can && h('button', { type: 'button', 'aria-label': 'Remove ' + name(x), onclick: () => { v[k] = v[k].filter(y => y !== x); changed = true; draw(); } }, icon('times'))))), v.all && 'Everyone', !v.groups.length && !v.users.length && !v.all && h('span', { class: 'muted' }, 'No one')), v.inherit ? 'Inherited' : '–', can && btn('Add', () => add(v), 'small')])));
  const add = v => { const q = input('', { placeholder: 'Type a name', 'aria-label': 'Person or group' }), out = h('div', { class: 'pal switch' }), d = dialog('Add to role', [q, out]); const find = async () => { const r = await api('GET', 'people?q=' + enc(q.value)); fill(out, r.map(x => h('button', { type: 'button', onclick: () => { const k = x.$obj === 'group' ? 'groups' : 'users'; if (!v[k].includes(x.id)) v[k].push(x.id); changed = true; d.close(); draw(); } }, icon(x.$obj === 'group' ? 'users' : 'user'), x.label))); }; q.oninput = act(find); q.focus(); };
  draw(); dialog('Security of ' + o.name, box, can ? [['Cancel', () => {}], ['Save', async () => { if (!changed) return; const r = await api('PUT', 'studio/objects/' + enc(id), { version: st?.o.version ?? o.version, roles: Object.fromEntries(Object.entries(roles).map(([r, v]) => [r, { users: v.users, groups: v.groups }])) }); if (st) { st.o.version = r.version; st.o.data.roles = roles; } toast('Security saved'); }, 'primary']] : [], 'big');
}
/** An object as text people can compare. */
function readable(o) {
  const d = { ...o.data }, main = d.definition ?? d.expression; if (o.table) return JSON.stringify({ name: o.name, description: o.description, ...o.table }, null, 2);
  const rest = o.kind === 'processModel' ? { ...o.model } : d; for (const k of ['definition', 'expression', 'roles', 'nodes', 'published', 'uuid', 'outputs']) if (!(o.kind === 'processModel' && k === 'nodes')) delete rest[k];
  const t = [`Name: ${o.name}`, `Description: ${o.description}`]; if (d.params) { t.push('Inputs:', ...d.params.map(p => `  ${p.name}: ${typeName(p.type)}`)); delete rest.params; }
  if (Object.keys(rest).length) t.push(JSON.stringify(rest, null, 2)); if (main != null) t.push('', main); return t.join('\n');
}
function diff(a, b) {
  const x = a.split('\n'), y = b.split('\n'); let s = 0; while (s < x.length && s < y.length && x[s] === y[s]) s++; let e = 0; while (e < x.length - s && e < y.length - s && x.at(-1 - e) === y.at(-1 - e)) e++;
  const p = x.slice(s, x.length - e), q = y.slice(s, y.length - e), out = x.slice(0, s).map(t => [' ', t]);
  if (p.length * q.length > 4e6) out.push(...p.map(t => ['-', t]), ...q.map(t => ['+', t]));
  else { const m = Array.from({ length: p.length + 1 }, () => new Uint32Array(q.length + 1)); for (let i = p.length - 1; i >= 0; i--) for (let j = q.length - 1; j >= 0; j--) m[i][j] = p[i] === q[j] ? m[i + 1][j + 1] + 1 : Math.max(m[i + 1][j], m[i][j + 1]); let i = 0, j = 0; while (i < p.length || j < q.length) { if (i < p.length && j < q.length && p[i] === q[j]) { out.push([' ', p[i++]]); j++; } else if (j >= q.length || (i < p.length && m[i + 1][j] >= m[i][j + 1])) out.push(['-', p[i++]]); else out.push(['+', q[j++]]); } }
  return out.concat(x.slice(x.length - e).map(t => [' ', t]));
}
async function versionsBox(id, done, st) {
  const u = 'studio/objects/' + enc(id), [o, r] = await Promise.all([api('GET', u), api('GET', u + '/versions')]), all = [{ version: o.version, at: null, by: '' }, ...r.filter(v => v.version !== o.version)], from = select(all.map(v => [String(v.version), `Version ${v.version}${v.version === o.version ? ' (latest)' : ''}`]), String(all[1]?.version ?? o.version), { 'aria-label': 'Compare from', class: 'slim' }), to = select(all.map(v => [String(v.version), `Version ${v.version}${v.version === o.version ? ' (latest)' : ''}`]), String(o.version), { 'aria-label': 'Compare to', class: 'slim' }), out = h('div', {});
  const compare = async () => {
    const [a, b] = await Promise.all([api('GET', `${u}/versions/${from.value}`), api('GET', `${u}/versions/${to.value}`)]), l = diff(readable(a), readable(b)), near = l.map((x, i) => l.slice(Math.max(0, i - 3), i + 4).some(y => y[0] !== ' '));
    if (!near.some(Boolean)) return fill(out, h('p', { class: 'empty' }, 'No differences in what Studio reads. Security may have changed.'));
    const rows = []; let gap = 0; l.forEach((x, i) => { if (!near[i]) { gap++; return; } if (gap) rows.push(h('div', { class: 'skip' }, `${gap} unchanged line${gap === 1 ? '' : 's'}`)); gap = 0; rows.push(h('div', { class: x[0] === '+' ? 'add' : x[0] === '-' ? 'del' : '' }, x[0] + ' ' + x[1])); }); if (gap) rows.push(h('div', { class: 'skip' }, `${gap} unchanged line${gap === 1 ? '' : 's'}`)); fill(out, h('pre', { class: 'diff' }, rows));
  };
  const d = dialog('Versions of ' + o.name, [table(['Version', 'Replaced', 'Saved by', ''], all.map(v => [v.version === o.version ? h('strong', {}, `${v.version}, latest`) : String(v.version), v.at ? new Date(v.at).toLocaleString() : '–', v.by, v.version !== o.version && o.level !== 'viewer' && btn('Restore', async () => { if (!await confirmBox('Restore version ' + v.version + '?', (st?.dirty ? 'Your unsaved changes will be lost. ' : '') + 'It becomes the newest version. The current one stays in this list.', 'Restore')) return; await api('POST', u + '/restore', { version: v.version }); d.close(); setGuard(null); forgetNames(); toast('Restored'); done?.(); }, 'small')])), all.length > 1 && h('section', { class: 'block' }, h('div', { class: 'row' }, h('strong', {}, 'Compare'), from, 'with', to, btn('Compare', compare, 'small')), h('div', { style: { marginTop: '12px' } }, out))], [], 'big');
}

// ---- Object editor ----

async function editor(id, app) {
  let o;
  try { o = await api('GET', 'studio/objects/' + enc(id)); } catch (e) { if (e.code === 404) throw new Error('This object doesn’t exist, or you can’t see it.'); throw e; }
  if (o.kind === 'application') return go('/suite/studio/app/' + enc(id), true);
  const st = { o, app, dirty: false, can: o.level === 'editor' || o.level === 'admin', change: {}, extra: {}, keys: {}, center: h('div', { class: 'ed-center' }), tools: h('div', { class: 'ed-tools' }) }, again = () => editor(id, app);
  const mark = h('span', { class: 'saved', role: 'status' }, `Version ${o.version}`), save = btn('Save', () => st.save().finally(() => setTimeout(status)), 'primary small', { disabled: true, title: 'Ctrl+S' }), hist = h('div', { class: 'row tight' }), title = h('h1', {}, o.name);
  const status = () => { mark.className = st.dirty ? 'dirty' : 'saved'; mark.textContent = st.dirty ? 'Unsaved changes' : `Version ${o.version}`; save.disabled = !st.dirty || !st.can; };
  st.touch = () => { if (!st.can) return; st.dirty = true; status(); };
  st.save = async () => {
    let r; try { r = await api('PUT', 'studio/objects/' + enc(id), { version: o.version, ...st.collect() }); } catch (e) { st.failed?.(e); throw e; }
    o.version = r.version; st.dirty = false; status(); forgetNames(); toast('Saved'); if (st.reload) { setGuard(null); return again(); } st.saved?.();
  };
  // By default, everything edited in `change` and `extra` is sent
  st.collect = () => ({ ...(Object.keys(st.change).length && { change: st.change }), ...st.extra });
  let past = null;
  st.historyChanged = () => { if (!past) return; const [a, b] = hist.children; a.disabled = !past.canUndo; b.disabled = !past.canRedo; };
  st.useHistory = x => { past = x; fill(hist, h('button', { type: 'button', class: 'icon-btn', title: 'Undo (Ctrl+Z)', 'aria-label': 'Undo', disabled: true, onclick: () => past.undo() }, icon('undo')), h('button', { type: 'button', class: 'icon-btn', title: 'Redo (Ctrl+Shift+Z)', 'aria-label': 'Redo', disabled: true, onclick: () => past.redo() }, icon('redo'))); };
  const typing = e => e.target.matches?.('input:not([type=checkbox]):not([type=radio]),textarea');
  Object.assign(st.keys, { 'ctrl+s': () => { if (st.dirty && st.can) act(st.save)(); return true; }, 'ctrl+z': e => past && !typing(e) && (past.undo(), true), 'ctrl+shift+z': e => past && !typing(e) && (past.redo(), true), 'ctrl+y': e => past && !typing(e) && (past.redo(), true) });
  const renamed = () => { title.textContent = o.name; document.title = o.name + ' · Papillon'; status(); };
  const menu = e => popMenu(e.currentTarget, [['pencil', 'Properties…', () => propertiesBox(st, renamed)], ['lock', 'Security…', () => securityBox(id, st).then(status)], ['clock', 'Versions…', () => versionsBox(id, again, st)], ['link', 'Where it’s used…', () => usesBox(id, o.name)], null, canCopy(o.kind) && ['copy', 'Duplicate…', () => duplicateBox(o, app)], ['code', 'View as XML', async () => { const r = await fetch(`/suite/api/studio/objects/${enc(id)}/xml`); dialog('XML of ' + o.name, [h('p', { class: 'muted' }, 'What an export contains, as last saved.'), h('pre', { class: 'out', style: { maxHeight: '65vh', whiteSpace: 'pre' } }, await r.text())], [], 'big'); }], null, o.level === 'admin' && ['trash', 'Delete…', () => removeBox([o], () => { st.dirty = false; go(app ? '/suite/studio/app/' + app : '/suite/studio/all'); }), { danger: true }]]);
  const body = h('div', { class: 'ed-body' }), home = app && (await objects()).find(x => x.uuid === app);
  frame({ crumbs: [home ? [home.name, '/suite/studio/app/' + app] : ['All objects', '/suite/studio/all'], [o.name]], title: o.name, full: true, keys: st.keys, body: h('div', { class: 'studio' }, h('div', { class: 'ed-head' }, kindIcon(o.kind), title, h('span', { class: 'muted hide-s' }, KIND[o.kind] || o.kind), mark, !st.can && h('span', { class: 'chip' }, icon('eye'), 'Read only'), h('span', { class: 'grow' }), st.center, h('span', { class: 'grow' }), hist, st.tools, st.can && save, h('button', { type: 'button', class: 'icon-btn', title: 'Settings', 'aria-label': 'Object settings', 'aria-haspopup': 'menu', onclick: menu }, icon('cog'))), body) });
  setGuard(() => st.dirty); visited(o, app);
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
  const cases = () => fill(pickS, h('option', { value: '' }, st.tests.cases.length ? 'Load saved values…' : 'No saved values yet'), st.tests.cases.map((c, i) => h('option', { value: i }, c.name + (c.default ? ' (default)' : '')))); cases();
  pickS.onchange = () => { const c = st.tests.cases[pickS.value]; if (!c) return; for (const k of Object.keys(work)) delete work[k]; Object.assign(work, structuredClone(c.inputs)); draw(); };
  const saveAs = () => { const n = input(st.tests.cases[pickS.value]?.name || ''), d = h('input', { type: 'checkbox', checked: !st.tests.cases.length }); dialog('Save these values', [field('Name', n), h('label', { class: 'one' }, d, 'Use these when the object opens')], [['Cancel', () => {}], ['Save', async () => { if (!n.value.trim()) throw new Error('Give them a name'); const old = st.tests.cases.find(c => c.name === n.value), c = { assert: { kind: 'runs' }, ...old, name: n.value, inputs: structuredClone(work) }; if (d.checked) st.tests.cases.forEach(x => { x.default = false; }); c.default = d.checked || (old?.default ?? false); old ? Object.assign(old, c) : st.tests.cases.push(c); await keepTests(st); cases(); toast('Values saved'); }, 'primary']]); n.focus(); };
  const manage = () => { const out = h('div', {}), dr = () => fill(out, table(['Name', 'Default', ''], st.tests.cases.map((c, i) => [c.name, h('input', { type: 'radio', name: 'def', checked: c.default, 'aria-label': 'Use by default', onchange: act(async () => { st.tests.cases.forEach(x => { x.default = x === c; }); await keepTests(st); }) }), btn('Delete', async () => { st.tests.cases.splice(i, 1); await keepTests(st); dr(); cases(); }, 'small')]), 'Nothing saved yet.')); dr(); dialog('Saved test values', out); };
  draw(); dialog('Test values', [h('p', { class: 'muted' }, 'Write each value as an expression. They are used for this preview only.'), h('div', { class: 'row', style: { marginBottom: '12px' } }, pickS, btn('Save as…', saveAs, 'small', { disabled: !st.can }), st.tests.cases.length > 0 && btn('Manage', manage, 'small ghost')), rows], [['Cancel', () => {}], ['Test', () => { for (const k of Object.keys(tests)) delete tests[k]; Object.assign(tests, work); done(); }, 'primary']], 'big');
}
/** The list of rule inputs. `o.changed(from, to)` is told about additions, removals and new names. */
export function inputsPanel(st, o = {}) {
  const ps = st.o.data.params ??= [], changed = o.changed || (() => {});
  const edit = async p => {
    const t = await typeBox(p?.type || 'Text'), n = input(p?.name || '', { readonly: !st.can }), d = input(p?.description || '', { readonly: !st.can }), i = ps.indexOf(p);
    const put = again => () => { if (!/^[A-Za-z_]\w*$/.test(n.value)) throw new Error('Use letters, numbers and _'); if (ps.some(x => x !== p && x.name.toLowerCase() === n.value.toLowerCase())) throw new Error('That name is taken'); const from = p?.name; if (p) Object.assign(p, { name: n.value, type: t.type, description: d.value }); else ps.push({ name: n.value, type: t.type, description: d.value }); changed(from, n.value); if (again) setTimeout(() => edit(null)); };
    const move = by => () => { ps.splice(i, 1); ps.splice(i + by, 0, p); changed(); };
    dialog(p ? 'Rule input' : 'New rule input', [field('Name', n, p ? 'Other objects that name this input when calling aren’t renamed' : null), t.el, field('Description', d)], st.can ? [...(p ? [['Delete', () => { ps.splice(i, 1); changed(p.name, null); }, 'danger'], ...(i > 0 ? [['Move up', move(-1)]] : [])] : [['Add and add another', put(true)]]), ['Cancel', () => {}], [p ? 'Done' : 'Add', put(false), 'primary']] : []); n.focus();
  };
  return h('section', { class: 'vars' }, h('div', { class: 'row' }, h('h2', { class: 'grow' }, 'Rule inputs'), st.can && h('button', { type: 'button', class: 'icon-btn add-input', title: 'Add (Ctrl+I)', 'aria-label': 'Add rule input', onclick: act(() => edit(null)) }, icon('plus'))), ps.length ? h('table', { class: 'mini' }, h('tbody', {}, ps.map(p => h('tr', {}, h('td', {}, h('button', { type: 'button', class: 'linkish', onclick: act(() => edit(p)) }, p.name), h('small', {}, typeName(p.type))), o.show && h('td', {}, h('button', { type: 'button', class: 'val', 'aria-label': `Value of ${p.name}`, onclick: () => o.see('ri!' + p.name, o.vars[p.name.toLowerCase()]) }, o.show(o.vars[p.name.toLowerCase()]))))))) : h('p', { class: 'muted' }, 'None. Inputs are values passed in when this is used.'));
}
/** Test cases: saved inputs with what should come out. `run(inputs)` gives {value, text, type, ms}. */
export function testCases(st, run, current) {
  const out = h('div', {}), results = new Map();
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  const one = async c => { try { const inputs = Object.fromEntries((st.o.data.params || []).map(p => [p.name, { expr: c.inputs[p.name]?.expr || '', type: p.type }])), r = await run(inputs); if (c.assert.kind === 'output') { const w = await api('POST', 'studio/test', { expression: c.assert.value }); return same(w.value, r.value) ? ['pass', r] : ['fail', r, `Expected ${w.text}`]; } if (c.assert.kind === 'expression') { const e = { ...inputs, output: { expr: 'a!fromJson(' + JSON.stringify(JSON.stringify(r.value)).replace(/\\"/g, '""').replace(/\\\\/g, '\\') + ')', type: 'Any Type' } }, w = await api('POST', 'studio/test', { expression: c.assert.value.replace(/\btest!output\b/g, 'ri!output'), inputs: e }); return w.value === true ? ['pass', r] : ['fail', r, 'The check wasn’t true']; } return ['pass', r]; } catch (e) { return ['error', null, e.message]; } };
  const edit = c => { const n = input(c?.name || ''), d = h('input', { type: 'checkbox', checked: !!c?.default }), vals = structuredClone(c?.inputs || current?.() || {}), k = select([['runs', 'It runs without an error'], ['output', 'The output equals…'], ['expression', 'This is true…']], c?.assert.kind || 'runs'), e = exprEditor(c?.assert.value || '', { label: 'Check', height: '110px' }), eb = h('div', { class: 'f' }, e.el, h('small', {}, 'In a check, test!output is the result and ri! holds the inputs.')), dr = () => { eb.hidden = k.value === 'runs'; }; k.onchange = dr; dr();
    dialog(c ? 'Test case' : 'New test case', [field('Name', n), h('div', { class: 'lbl' }, 'Inputs'), valueRows(st, vals), field('Passes when', k), eb, h('label', { class: 'one' }, d, 'Use these inputs when the object opens')], [['Cancel', () => {}], ['Save', async () => { if (!n.value.trim()) throw new Error('Give it a name'); if (d.checked) st.tests.cases.forEach(x => { x.default = false; }); const v = { name: n.value, default: d.checked, inputs: vals, assert: { kind: k.value, value: e.value } }; c ? Object.assign(c, v) : st.tests.cases.push(v); await keepTests(st); draw(); }, 'primary']], 'big'); n.focus(); };
  const all = async () => { for (const c of st.tests.cases) { results.set(c, await one(c)); draw(); } const bad = st.tests.cases.filter(c => results.get(c)[0] !== 'pass').length; toast(bad ? `${bad} of ${st.tests.cases.length} didn’t pass` : 'Every test case passed', !!bad); };
  const draw = () => fill(out, h('div', { class: 'row', style: { marginBottom: '10px' } }, btn('Run all', all, 'small', { disabled: !st.tests.cases.length }), st.can && btn('New test case', () => edit(null), 'small')), table(['Name', 'Result', ''], st.tests.cases.map((c, i) => { const r = results.get(c); return [[h('button', { type: 'button', class: 'linkish', onclick: () => edit(c) }, c.name + (c.default ? ' (default)' : '')), h('small', { class: 'muted block-s' }, { runs: 'It runs', output: 'Output matches', expression: 'Check is true' }[c.assert.kind])], r ? [h('span', { class: r[0] === 'pass' ? 'up' : 'down' }, { pass: 'Passed', fail: 'Failed', error: 'Error' }[r[0]]), h('small', { class: 'muted block-s' }, r[2] || `${r[1].ms.toFixed(1)} ms`)] : '–', st.can && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Actions for ' + c.name, onclick: e => popMenu(e.currentTarget, [['pencil', 'Edit…', () => edit(c)], ['copy', 'Duplicate', async () => { st.tests.cases.splice(i + 1, 0, { ...structuredClone(c), name: c.name + ' copy', default: false }); await keepTests(st); draw(); }], ['trash', 'Delete', async () => { st.tests.cases.splice(i, 1); await keepTests(st); draw(); }, { danger: true }]]) }, icon('dots'))]; }), 'Save inputs with what should come out, then run them all after each change.'));
  draw(); return out;
}
