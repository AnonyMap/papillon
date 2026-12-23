import { processVariables } from './render.js';
import { describe } from './plan.js';
import { product, term } from './terms.js';
// Designer's own pages: applications, Explore, Build, Packages, Deploy, Monitor, and application settings.
import { processSteps, pauseButton, processStatus, quickTasks, timeZone, fill, h, api, link, icon, go, dialog, field, input, select, btn, toast, act, ago, table, listTable, loadProblem, problemDetails, visit, onPage, stay, confirmBox, upgradeButton, repairButton, session, popMenu, bytes } from './core.js';
import { KIND, MAKE, enc, objects, kindIcon, canCopy, pathOf, openObj, objLink, frame, createBox, duplicateBox, importBox, removeBox, usesBox, propertiesBox, securityBox, versionsBox, tagChooser } from './studio.js';
import { reportPage, insightsTitle } from './insights.js';
import { forgetNames } from './expr.js';

const admin = () => session.user.role === 'admin', label = k => KIND[k] || k, download = p => { location.href = '/papillon/suite/api/studio/' + p; };
const tool = (i, l, f, p = {}) => h('button', { type: 'button', class: 'btn sq', title: l, 'aria-label': l, onclick: act(f), ...p }, icon(i));
const drop = (l, f, p = {}) => h('button', { type: 'button', class: 'btn', 'aria-haspopup': 'menu', onclick: f, ...p }, l, icon('chevron-down'));
const when = t => t ? new Date(t).toLocaleString(undefined, { timeZone: timeZone(), dateStyle: 'short', timeStyle: 'short' }) : '–';
const title = t => h('h1', {}, t), many = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`;
/** A page heading inside the workspace, with buttons on its right. */
const banner = (t, hint, ...b) => h('div', { class: 'dz-banner' }, h('div', { class: 'grow' }, h('div', { class: 'row tight-wrap' }, t), hint && h('p', {}, hint)), b);
const tabBar = (tabs, on, pick) => h('div', { class: 'dz-tabs', role: 'group', 'aria-label': 'View' }, tabs.map(([k, i, l]) => h('button', { type: 'button', 'aria-pressed': String(k === on), onclick: act(() => pick(k)) }, icon(i), l)));
const shared = app => ({ app, title: title(app ? app.name : product('designer')), back: app && ['/papillon/suite/design', 'Applications'], settings: () => app ? appMenu(app) : [['plug', 'Plug-ins', () => go('/papillon/suite/design/plugins')], ['tag', 'Object Tags', () => go('/papillon/suite/design/tags')], ['trash', 'Deleted Objects', () => go('/papillon/suite/design/deleted')]] });

/** New, as columns of object types. */
export function newMenu(at, app, done) {
  const box = h('div', { class: 'mega', role: 'menu' }, MAKE.map(col => h('div', {}, col.map(([g, ks]) => [h('h3', {}, g), ks.map(k => {
    if (k === 'Plug-ins') return h('button', { type: 'button', role: 'menuitem', onclick: () => { close(); go('/papillon/suite/design/plugins'); } }, h('span', { class: 'kind' }, icon('plug')), k);
    const real = KIND[k]; if (k === 'group' && !admin()) return null; return h('button', { type: 'button', role: 'menuitem', disabled: !real, title: real ? null : 'Papillon can’t create these yet', onclick: act(() => { close(); return createBox(k, app, done); }) }, real ? kindIcon(k) : h('span', { class: 'kind' }, icon('minus')), real || k); })]))));
  const close = () => { box.remove(); removeEventListener('pointerdown', away, true); at.focus(); }, away = e => { if (!box.contains(e.target)) close(); };
  document.body.append(box); const r = at.getBoundingClientRect(); box.style.left = Math.max(8, Math.min(r.left, innerWidth - box.offsetWidth - 8)) + 'px'; box.style.top = Math.min(r.bottom + 4, Math.max(8, innerHeight - box.offsetHeight - 8)) + 'px';
  box.onkeydown = e => { const b = [...box.querySelectorAll('button:not(:disabled)')], i = b.indexOf(document.activeElement), n = { ArrowDown: 1, ArrowUp: -1 }[e.key]; if (n) { e.preventDefault(); b[(i + n + b.length) % b.length].focus(); } else if (e.key === 'Escape' || e.key === 'Tab') { e.preventDefault(); close(); } };
  setTimeout(() => addEventListener('pointerdown', away, true)); box.querySelector('button:not(:disabled)').focus();
}

// ---- Applications ----

export async function applications() {
  const apps = (await objects()).filter(o => o.kind === 'application'), saved = sessionStorage.getItem('pp-apps') || '', q = input(saved, { type: 'search', class: 'slim', placeholder: 'Name or description', 'aria-label': 'Find an application', oninput: () => draw() }), box = h('div', {}); let sort = ['updatedAt', -1], on = new Set();
  const draw = () => {
    sessionStorage.setItem('pp-apps', q.value); const t = q.value.toLowerCase(), l = apps.filter(x => (x.name + ' ' + x.description).toLowerCase().includes(t)).sort((a, b) => { const [x, y] = [a, b].map(o => String(o[sort[0]] ?? '').toLowerCase()); return (x < y ? -1 : x > y ? 1 : 0) * sort[1]; }), one = on.size === 1 && apps.find(a => on.has(a.uuid));
    fill(bar, btn('New Application', e => createBox('application', '', null, e.currentTarget), 'primary'), admin() && btn('Import Package', () => importBox(applications)), on.size > 0 && [btn('Export', () => download('export?ids=' + [...on].join(','))), btn('Security', () => securityBox(one.uuid), '', { disabled: !one }), btn('Properties', () => appProperties(one.uuid), '', { disabled: !one }), btn('Delete', () => removeBox(apps.filter(a => on.has(a.uuid)), applications))]);
    fill(box, l.length ? h('div', { class: 'scroll' }, h('table', { class: 'table objects' }, h('thead', {}, h('tr', {}, h('th', { class: 'tick' }, h('span', { class: 'sr' }, 'Select')), h('th', { class: 'tick' }, h('span', { class: 'sr' }, 'Type')), sorter(sort, 'name', 'Name', s => { sort = s; draw(); }), h('th', {}, 'Description'), sorter(sort, 'updatedAt', 'Last Modified', s => { sort = s; draw(); }))), h('tbody', {}, l.map(x => h('tr', { class: on.has(x.uuid) ? 'on' : '' }, h('td', { class: 'tick' }, h('input', { type: 'checkbox', 'aria-label': 'Select ' + x.name, checked: on.has(x.uuid), onchange: e => { e.target.checked ? on.add(x.uuid) : on.delete(x.uuid); draw(); } })), h('td', { class: 'tick' }, kindIcon('application')), h('td', {}, objLink(x)), h('td', { class: 'muted' }, h('span', { class: 'clip' }, x.description)), h('td', { class: 'nowrap' }, `${when(x.updatedAt)} by ${x.updatedBy}`)))))) : h('div', { class: 'empty' }, apps.length
      ? ['No application matches. ', btn('Clear search', () => { q.value = ''; draw(); q.focus(); }, 'small')]
      : [h('h2', {}, 'Create your first application'), h('p', {}, 'Choose New Application above. Give it a name and keep the suggested folders for your forms and processes.'), admin() && 'Already have a ZIP? Choose Import Package.']));
  }, bar = h('div', { class: 'grid-tools' });
  frame({ ...shared(null), on: '', body: [h('div', { class: 'dz-filter single' }, h('div', { class: 'find' }, q, icon('search'))), bar, box] }); draw();
}
const sorter = (sort, k, l, set) => h('th', { scope: 'col', 'aria-sort': sort[0] === k ? (sort[1] > 0 ? 'ascending' : 'descending') : null }, h('button', { type: 'button', class: 'sort', onclick: () => set([k, sort[0] === k ? -sort[1] : /At$/.test(k) ? -1 : 1]) }, l, sort[0] === k && icon(sort[1] > 0 ? 'arrow-up' : 'arrow-down')));

/** The gear's menu inside an application. */
function appMenu(app) {
  const can = app.level !== 'viewer', id = app.uuid;
  return [['pencil', 'Application Properties…', () => appProperties(id)], ['lock', 'Application Security…', () => securityBox(id)], ['book', 'Application Documentation…', () => docsBox(id, can)], null, ['tree', 'Missing Precedents…', () => missingBox(`studio/apps/${enc(id)}/missing`, app.name, can && (l => stay(Promise.all(l.map(u => api('POST', `studio/apps/${enc(id)}/members`, { uuid: u })))).then(() => go(location.pathname, true))), 'Add to application')], ['shield', 'Security Summary…', () => securitySummary(id)], ['check', 'Manage Test Cases…', () => testCasesBox(id)], null, ['clock', 'Versions…', () => versionsBox(id, () => go(location.pathname, true))], ['download', 'Export Application', () => download('export/' + enc(id))], ['trash', 'Deleted Objects', () => go('/papillon/suite/design/deleted')], app.level === 'admin' && ['trash', 'Delete Application…', () => removeBox([app], () => go('/papillon/suite/design')), { danger: true }]];
}
async function appProperties(id) {
  const here = onPage(), [o, s, all] = await stay(Promise.all([api('GET', 'studio/objects/' + enc(id)), api('GET', `studio/apps/${enc(id)}/settings`), objects()])), ro = o.level === 'viewer', groups = all.filter(x => x.kind === 'group'), pick = v => select([['', 'None'], ...groups.map(g => [g.uuid, g.name]), ...(v && !groups.some(g => g.uuid === v) ? [[v, 'A group that isn’t here']] : [])], v || '', { disabled: ro });
  const n = input(o.name, { readonly: ro }), p = input(o.data.prefix || '', { readonly: ro, maxlength: 10 }), d = h('textarea', { rows: 3, value: o.description, readonly: ro }), u = pick(s.usersGroup), a = pick(s.adminsGroup), m = all.find(x => x.uuid === id);
  dialog('Application Properties', [h('div', { class: 'two' }, field('Name', n), field('Prefix', p)), field('Description', d), h('div', { class: 'two' }, field('Users Group', u, 'Becomes viewer of new objects'), field('Administrators Group', a, 'Becomes administrator of new objects')), h('dl', { class: 'kv tight' }, h('dt', {}, 'UUID'), h('dd', {}, h('code', {}, id)), h('dt', {}, 'Last modified'), h('dd', {}, `${when(m?.updatedAt)} by ${m?.updatedBy}`))], ro ? [] : [['Cancel', () => {}], ['Save', async () => {
    const f = p.value !== (o.data.prefix || '') ? { fields: { prefix: p.value } } : {}; if (f.fields && !/^[\p{L}\p{N}]*$/u.test(p.value)) throw new Error('A prefix has letters and numbers only');
    await api('PUT', 'studio/objects/' + enc(id), { version: o.version, change: { name: n.value, description: d.value, ...f } }); await api('PUT', `studio/apps/${enc(id)}/settings`, { usersGroup: u.value, adminsGroup: a.value }); forgetNames(); toast('Saved'); here(); go(location.pathname, true);
  }, 'primary']]);
}
async function docsBox(id, can, done) {
  const here = onPage(), s = await api('GET', `studio/apps/${enc(id)}/settings`), l = structuredClone(s.docs || []), box = h('div', {}), files = (await objects(id)).filter(o => o.kind === 'document');
  here();
  const draw = () => fill(box, table(['Name', 'Link', ''], l.map((x, i) => [input(x.name, { 'aria-label': `Name ${i + 1}`, readonly: !can, oninput: e => { x.name = e.target.value; } }), input(x.url, { 'aria-label': `Link ${i + 1}`, type: 'url', readonly: !can, placeholder: 'https://', oninput: e => { x.url = e.target.value; } }), can && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Remove ' + (x.name || 'link'), onclick: () => { l.splice(i, 1); draw(); } }, icon('times'))]), 'Nothing listed yet.'), can && l.length < 10 && h('div', { class: 'row', style: { marginTop: '10px' } }, btn('Add Link', () => { l.push({ name: '', url: '' }); draw(); }, 'small'), files.length > 0 && h('button', { type: 'button', class: 'btn small', onclick: e => popMenu(e.currentTarget, files.map(f => ['file', f.name, () => { l.push({ name: f.name, url: '/papillon/suite/api/documents/' + f.uuid }); draw(); }])) }, 'Add Document')));
  draw(); dialog('Application Documentation', [h('p', { class: 'muted' }, 'Up to ten documents and links that explain this application. They appear on Explore.'), box], can ? [['Cancel', () => {}], ['Save', async () => { if (l.some(x => !x.name.trim())) throw new Error('Give every link a name'); await api('PUT', `studio/apps/${enc(id)}/settings`, { docs: l }); toast('Saved'); here(); (done || (() => go(location.pathname, true)))(); }, 'primary']] : [], 'big');
}
async function missingBox(path, name, add, addLabel) {
  const l = await stay(api('GET', path)), on = new Set(l.filter(x => !x.absent && !x.hidden).map(x => x.uuid));
  dialog('Missing Precedents', [h('p', { class: 'muted' }, `Objects that ${name} needs but doesn’t include. They must already exist wherever you import it.`), table([h('span', { class: 'sr' }, 'Select'), 'Name', 'Type', 'Needed by'], l.map(x => [add && !x.absent && !x.hidden && h('input', { type: 'checkbox', 'aria-label': 'Select ' + x.name, checked: true, onchange: e => e.target.checked ? on.add(x.uuid) : on.delete(x.uuid) }), h('span', { class: 'nm' }, x.kind ? [kindIcon(x.kind), objLink(x)] : h('span', { class: 'down' }, x.name)), x.kind ? label(x.kind) : h('code', { class: 'clip' }, x.uuid), x.neededBy.slice(0, 4).join(', ') + (x.neededBy.length > 4 ? ` and ${x.neededBy.length - 4} more` : '')]), 'Nothing is missing.')], add && on.size ? [['Close', () => {}], [addLabel, async () => { if (!on.size) throw new Error('Choose at least one object'); await add([...on]); toast(`${many(on.size, 'object')} added`); }, 'primary']] : [], 'big');
}
async function securitySummary(id) {
  const [l, all] = await stay(Promise.all([api('GET', `studio/apps/${enc(id)}/security`), objects()])), name = u => all.find(x => x.uuid === u)?.name || u, has = (o, f) => { const g = new Set(); let inh = false, every = false; for (const [k, v] of Object.entries(o.roles)) { if (/^deny|nonmember/i.test(k) || !f.test(k)) continue; inh ||= !!v.inherit; every ||= !!v.all; v.groups.forEach(x => g.add(name(x))); v.users.forEach(x => g.add(x)); } return [every && 'Everyone', ...g, inh && h('span', { class: 'muted' }, 'From its folder')].filter(Boolean).flatMap((x, i) => i ? [', ', x] : [x]); };
  dialog('Security Summary', [h('p', { class: 'muted' }, 'Who can do what with each object. Select a name to change it.'), table(['Object', 'Type', 'Administrators', 'Editors', 'Viewers'], l.sort((a, b) => a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name)).map(o => [h('span', { class: 'nm' }, kindIcon(o.kind), h('button', { type: 'button', class: 'linkish', onclick: act(() => securityBox(o.uuid)) }, o.name)), label(o.kind), has(o, /admin/i), has(o, /edit|author/i), has(o, /view|read|initiat/i)].map(c => Array.isArray(c) && !c.length ? h('span', { class: 'muted' }, '–') : c)), 'No object here has security of its own.')], [], 'big wide');
}
async function testCasesBox(id) {
  const here = onPage(), rules = (await objects(id)).filter(o => ['rule', 'decision'].includes(o.kind)), out = h('div', {}, h('p', { class: 'muted' }, 'Loading…')), tests = await Promise.all(rules.map(async o => ({ o, cases: (await api('GET', `studio/objects/${enc(o.uuid)}/tests`)).cases, res: null })));
  here();
  const draw = () => fill(out, table(['Rule', 'Type', 'Test Cases', 'Result'], tests.map(t => [h('span', { class: 'nm' }, kindIcon(t.o.kind), objLink(t.o, id)), label(t.o.kind), t.cases.length || h('span', { class: 'muted' }, 'None'), t.res === null ? '' : h('span', { class: t.res[0] === t.cases.length ? 'up' : 'down' }, `${t.res[0]} of ${t.cases.length} passed`)]), 'There are no rules or decisions here.'));
  const run = async () => { const { checkCase } = await import('./studio.js'); for (const t of tests) { if (!t.cases.length) continue; const d = await api('GET', 'studio/objects/' + enc(t.o.uuid)); let ok = 0; for (const c of t.cases) if ((await checkCase(d, c))[0] === 'pass') ok++; t.res = [ok]; draw(); } };
  draw(); dialog('Manage Test Cases', [h('div', { class: 'row', style: { marginBottom: '12px' } }, btn('Run All', run, 'primary small', { disabled: !tests.some(t => t.cases.length) }), h('span', { class: 'muted' }, `${tests.filter(t => t.cases.length).length} of ${rules.length} have test cases`)), out], [], 'big');
}

// ---- Explore ----

async function labProgress() {
  const report = await stay(api('GET', 'studio/starter/check'));
  const list = items => items.length ? h('ul', {}, items.map(item => h('li', {}, item))) : '–';
  const rows = report.labs.map(l => [
    h('strong', {}, 'Lab ' + l.number + ' · ' + l.title),
    h('span', { class: l.missing.length ? 'down' : 'up' }, l.missing.length ? 'Missing' : 'Done'),
    list(l.missing),
    list(l.done)
  ]);
  dialog(report.heading, table(['Lab', 'Status', 'Still needed', 'In place'], rows), [], 'big wide');
}

const SECTIONS = [['Sites', 'site', 'Where people use the application'], ['Record Types', 'recordType', 'The data the application works with'], ['Process Models', 'processModel', 'Work that moves between people and systems'], ['Connected Systems', 'connectedSystem', 'Other systems the application talks to'], ['Web APIs', 'webApi', 'Ways other systems can call the application']];
export async function explore(app) {
  const id = app.uuid, can = app.level !== 'viewer', d = await api('GET', `studio/apps/${enc(id)}/explore`), reload = () => go(`/papillon/suite/design/app/${id}/explore`, true), see = k => { sessionStorage.setItem('pp-view-' + id, JSON.stringify({ types: k ? [k] : [] })); go(`/papillon/suite/design/app/${id}/build`); };
  const dot = (i, t) => h('span', { class: 'fact', title: t }, icon(i, t)), facts = { site: f => [h('span', { class: 'muted' }, many(f.pages, 'page'))], recordType: f => [f.table && dot('table', `Table ${f.table}`), f.relationships > 0 && dot('link', many(f.relationships, 'relationship')), f.actions > 0 && dot('bolt', many(f.actions, 'record action'))], processModel: f => [f.paused > 0 && h('span', { class: 'pill bad' }, `${f.paused} stopped`), f.active > 0 && h('span', { class: 'pill' }, `${f.active} active`)], connectedSystem: f => [], webApi: f => [h('span', { class: 'pill k-webApi' }, f.method)] };
  const sub = { site: f => '/papillon/suite/sites/' + f.url, recordType: f => many(f.fields, 'field'), processModel: f => f.last ? `Last started ${ago(f.last)}` : 'Never started', connectedSystem: f => f.baseUrl || 'No address', webApi: f => '/papillon/suite/webapi/' + f.path };
  const cardOf = c => h('article', { class: 'xp-card b-' + c.kind }, h('div', { class: 'grow' }, h('strong', {}, objLink(c, id)), h('span', { class: 'xp-sub' }, sub[c.kind](c.facts))), facts[c.kind](c.facts), h('button', { type: 'button', class: 'xp-tree', title: 'Related objects', 'aria-label': 'Objects related to ' + c.name, onclick: act(() => navigator2(c, id)) }, icon('tree')));
  const strip = l => { const row = h('div', { class: 'xp-row', tabindex: l.length > 3 ? 0 : null }, l.map(cardOf)), by = n => () => row.scrollBy({ left: n * row.clientWidth * .8, behavior: 'smooth' }), a = h('button', { type: 'button', class: 'xp-go left', 'aria-label': 'Earlier', onclick: by(-1), hidden: true }, icon('chevron-left')), b = h('button', { type: 'button', class: 'xp-go', 'aria-label': 'More', onclick: by(1), hidden: true }, icon('chevron-right')), look = () => { a.hidden = row.scrollLeft < 4; b.hidden = row.scrollLeft + row.clientWidth > row.scrollWidth - 4; }; row.onscroll = look; new ResizeObserver(look).observe(row); return h('div', { class: 'xp-strip' }, a, row, b); };
  const section = ([t, k, about]) => { const l = d.cards.filter(c => c.kind === k); return h('section', { class: 'xp-sec' }, h('header', {}, kindIcon(k), h('h2', {}, t), h('span', { class: 'xp-help', title: about }, icon('help', about)), h('span', { class: 'grow' }), l.length > 0 && h('button', { type: 'button', class: 'xp-link', onclick: () => see(k) }, 'See All ', h('span', {}, `(${l.length})`)), can && h('button', { type: 'button', class: 'xp-link', 'aria-label': 'New ' + label(k), onclick: act(() => createBox(k, id, reload)) }, icon('plus'), 'New')), l.length ? strip(l) : h('p', { class: 'muted' }, about + '. There are none yet.')); };
  const start = [['recordType', 'New Record Type', 'Start with the data: what it is and how it connects'], ['interface', 'New Interface', 'Design a form to collect data'], ['processModel', 'New Process Model', 'Assign work and connect the steps'], ['site', 'New Site', 'Start with what people see']];
  const sideHead = (i, t, ...b) => h('header', {}, icon(i), h('h2', { class: 'grow' }, t), b), docs = d.settings.docs || [], s = d.settings;
  const side = h('aside', { class: 'dz-side', 'aria-label': 'About this application' }, h('section', {}, sideHead('shapes', 'Application', tool('download', 'Export application', () => download('export/' + enc(id)))), h('p', {}, app.description || h('span', { class: 'muted' }, 'No description.')),
    admin() && d.course && btn('Check my lab progress', labProgress, 'small')),
    h('section', {}, sideHead('package', 'Packages', admin() && tool('upload', 'Import package', () => importBox(reload)), can && tool('plus', 'Create package', () => packageBox(id, null, reload))), d.packages.slice(0, 3).map(p => h('div', { class: 'side-row' }, h('span', { class: 'round' }, icon('package')), h('div', {}, h('button', { type: 'button', class: 'linkish strong', onclick: () => { sessionStorage.setItem('pp-package-' + id, p.id); go(`/papillon/suite/design/app/${id}/build`); } }, p.name), h('small', {}, `${when(p.updatedAt)} by ${p.updatedBy} `, h('span', { class: 'pill' }, p.objects.length))))), d.packages.length ? h('div', { class: 'right' }, link(`/papillon/suite/design/app/${id}/packages`, 'See All', icon('chevron-right'))) : h('p', { class: 'muted' }, 'Gather the objects for one change, to deploy them together.')),
    h('section', {}, sideHead('users', 'Groups'), h('div', { class: 'side-row' }, h('span', { class: 'round' }, icon('users')), h('button', { type: 'button', class: 'linkish strong', onclick: () => see('group') }, 'See All Groups ', h('span', {}, `(${d.groups.length})`))), h('div', { class: 'side-row' }, h('span', { class: 'round' }, icon('shield')), h('button', { type: 'button', class: 'linkish strong', onclick: act(() => securitySummary(id)) }, 'Security Summary'))),
    h('section', {}, sideHead('book', 'Documentation', docs.length > 0 && can && tool('pencil', 'Edit documentation', () => docsBox(id, can, reload))), docs.map(x => h('div', { class: 'side-row' }, h('span', { class: 'round' }, icon(x.url.startsWith('/') ? 'file' : 'link')), h('a', { href: x.url, target: '_blank', rel: 'noopener noreferrer' }, x.name))), !docs.length && h('div', { class: 'side-empty' }, icon('book'), h('p', {}, 'Keep requirements, designs and team agreements with the application.'), can && h('button', { type: 'button', class: 'btn small', onclick: act(() => docsBox(id, can, reload)) }, icon('pencil'), 'Add Documentation'))));
  frame({ ...shared(app), on: 'explore', side, body: [banner([h('h2', {}, 'Explore Your Application'), h('button', { type: 'button', class: 'xp-link', onclick: () => see() }, 'See All Objects ', h('span', {}, `(${d.total})`))], 'What the application is made of, the packages being worked on, and its documentation.', can && btn('Add with the ' + term('appPlanner'), () => describe(app.name, '', '', id)), tool('refresh', 'Refresh', reload)), !d.cards.length && can && h('section', { class: 'xp-start' }, h('h2', {}, 'Get started'), h('p', {}, 'Try a record type first. Then use Build → New to add a form, a process and a site. Return to Build to reopen saved objects.'), h('div', { class: 'tiles' }, start.map(([k, t, p]) => h('button', { type: 'button', onclick: act(() => createBox(k, id, reload)) }, kindIcon(k), h('strong', {}, t), h('span', {}, p))))), h('div', { class: 'xp' }, SECTIONS.map(section))] });
}
/** The hierarchy navigator: an object between what uses it and what it uses. */
async function navigator2(o, app) {
  const box = h('div', { class: 'hier' }), past = []; let asked = 0; const show = async (x, back) => {
    const n = ++asked, r = await api('GET', `studio/objects/${enc(x.uuid)}/uses`); if (n !== asked) return;
    const col = (t, l) => h('div', {}, h('h3', {}, t), l.length ? l.slice(0, 60).map(y => h('button', { type: 'button', onclick: act(() => { past.push(x); return show(y); }) }, kindIcon(y.kind), h('span', {}, y.name, h('small', {}, label(y.kind))))) : h('p', { class: 'muted' }, 'None'));
    fill(box, col('Dependents', r.usedBy), h('div', { class: 'mid' }, past.length > 0 && btn('Back', () => show(past.pop(), true), 'small ghost'), h('div', { class: 'now b-' + x.kind }, kindIcon(x.kind), h('strong', {}, x.name), h('small', {}, label(x.kind)), x.description && h('p', {}, x.description), btn('Open', () => openObj(x, app), 'small'))), col('Precedents', r.uses));
  };
  dialog('Hierarchy', box, [], 'big wide'); await show(o);
}

// ---- Build, and the list of every object ----

// Use the same version snapshots and permission checks as Versions and Restore.
function changesBetween(a, b) {
  // The latest version comes from the registry, older versions from XML.
  // Property order can differ even on a save that changed only the description.
  const stable = v => Array.isArray(v) ? v.map(stable) : v && typeof v === 'object'
    ? Object.fromEntries(Object.keys(v).sort().map(k => [k, stable(v[k])])) : v;
  a = stable(a); b = stable(b);
  const parts = [], same = (x, y) => JSON.stringify(x) === JSON.stringify(y);
  const words = k => k.replace(/([a-z])([A-Z])/g, '$1 $2').toLowerCase();
  const changed = (name, x, y) => {
    if (same(x, y)) return;
    const verb = x === undefined ? 'Added' : y === undefined ? 'Removed' : 'Changed';
    parts.push({ title: verb + ' ' + name, x, y });
  };
  for (const k of ['name', 'description', 'parent']) changed(k, a[k], b[k]);
  const collections = { params: 'input', fields: 'field', relationships: 'relationship', actions: 'action', views: 'view', filters: 'filter', nodes: 'step', pvs: 'process variable' };
  const names = { pvs: 'process variables', roles: 'permissions', definition: a.kind === 'interface' ? 'interface expression' : 'expression', to: 'outgoing paths' };
  function compare(left, right) {
    for (const k of new Set([...Object.keys(left), ...Object.keys(right)])) {
      const x = left[k], y = right[k];
      if (same(x, y)) continue;
      const noun = collections[k];
      if (noun && Array.isArray(x) && Array.isArray(y)) {
        const index = rows => new Map(rows.map(r => [r?.uuid || (r?.id ?? r?.name), r]));
        const old = index(x), now = index(y);
        if (old.size === x.length && now.size === y.length && !old.has(undefined) && !now.has(undefined)) {
          for (const id of new Set([...old.keys(), ...now.keys()])) {
            const before = old.get(id), after = now.get(id);
            const keys = before && after ? [...new Set([...Object.keys(before), ...Object.keys(after)])].filter(f => !same(before[f], after[f])) : [];
            const details = keys.length ? ' (' + keys.map(f => names[f] || words(f)).join(', ') + ')' : '';
            changed(noun + ' “' + (after?.name || before?.name || after?.label || before?.label || id) + '”' + details, before, after);
          }
          const order = (one, other) => [...one.keys()].filter(id => other.has(id)).map(id => one.get(id).name || id);
          const common = [...old.keys()].filter(id => now.has(id));
          if (!same(common, [...now.keys()].filter(id => old.has(id)))) changed(noun + ' order', order(old, now), order(now, old));
          continue;
        }
      }
      changed(Object.hasOwn(names, k) ? names[k] : words(k), x, y);
    }
  }
  if (a.kind === 'processModel') {
    changed('permissions', a.data.roles, b.data.roles);
    const settings = ({ name, description, ...rest }) => rest;
    compare(settings(a.model), settings(b.model));
  } else {
    compare(a.data, b.data);
    changed('decision table', a.table, b.table);
  }
  return parts;
}

// Align common lines. Limit the look-ahead on large expressions to keep work linear.
function comparisonRows({ x, y }) {
  const lines = v => v === undefined ? [] : (typeof v === 'string' && typeof x === typeof y ? v : JSON.stringify(v, null, 2)).split('\n');
  const a = lines(x), b = lines(y), rows = [];
  let i = 0, j = 0, skip = 0;
  const flush = () => {
    if (!skip) return;
    const context = (start, end) => {
      for (let n = start; n < end; n++) rows.push(h('div', { style: { fontFamily: 'monospace' } }, '  ' + a[n]));
    };
    if (skip <= 4) context(i - skip, i);
    else {
      context(i - skip, i - skip + 2);
      rows.push(h('div', { class: 'skip' }, many(skip - 4, 'unchanged line')));
      context(i - 2, i);
    }
    skip = 0;
  };
  const cell = (line, cls, mark) => h('div', { class: line == null ? '' : cls, style: { flex: '1 1 15rem', minWidth: 0, fontFamily: 'monospace' } }, line == null ? '' : mark + ' ' + line);
  while (i < a.length || j < b.length) {
    if (a[i] === b[j]) { skip++; i++; j++; continue; }
    flush();
    const next = (list, start, value) => list.slice(start + 1, start + 33).indexOf(value);
    const del = next(a, i, b[j]), add = next(b, j, a[i]);
    const left = i < a.length && (add < 0 || del >= 0 && del <= add), right = j < b.length && (del < 0 || add >= 0 && add < del);
    rows.push(h('div', { style: { display: 'flex', flexWrap: 'wrap', padding: 0 } },
      cell(left ? a[i++] : null, 'del', '-'), cell(right ? b[j++] : null, 'add', '+')));
  }
  flush();
  return rows;
}

async function compareVersions(o) {
  const path = 'studio/objects/' + enc(o.uuid), [current, history] = await stay(Promise.all([api('GET', path), api('GET', path + '/versions')]));
  const choices = [...new Set([current.version, ...history.map(v => v.version)])].map(n => [String(n), 'Version ' + n]);
  if (choices.length < 2) return dialog('Compare versions', h('p', {}, 'Only one version is available. Save another version to compare changes.'));
  dialog('Compare versions of ' + o.name, versionComparison(path, choices), [], 'big');
}

export function versionComparison(path, choices) {
  const from = select(choices, choices[1][0]), to = select(choices, choices[0][0]);
  const out = h('section', { tabindex: 0, 'aria-label': 'Version changes', class: 'diff' });
  let request = 0;
  const compare = async () => {
    const id = ++request, versions = [from.value, to.value];
    fill(out, h('p', { role: 'status' }, 'Loading versions…'));
    try {
      const pair = await Promise.all(versions.map(n => api('GET', path + '/versions/' + n)));
      if (request !== id) return;
      const changes = changesBetween(...pair).map(c => ({ ...c, heading: h('h3', { tabindex: -1 }, c.title) }));
      fill(out, h('p', { role: 'status' }, changes.length ? `Version ${versions[0]} (−) to version ${versions[1]} (+). ${many(changes.length, 'change')}.` : 'No differences in the saved settings or expression.'),
        changes.length > 0 && h('ul', {}, changes.map(c => h('li', {}, h('button', { type: 'button', class: 'linkish', onclick: () => c.heading.focus() }, c.title)))),
        changes.map(c => h('section', {}, c.heading, comparisonRows(c))));
    } catch (e) {
      if (request === id) fill(out, h('p', { role: 'alert' }, [403, 404].includes(e.code) ? 'A version is no longer available or you cannot view it.' : 'Could not load the versions. Try again.'));
    }
  };
  from.onchange = to.onchange = compare;
  compare();
  return [h('div', { class: 'row wrap' }, field('From', from), field('To', to), btn('Compare', async () => { await compare(); out.focus(); })), out];
}

export async function build(app) {
  const id = app?.uuid || null, can = !app || app.level !== 'viewer', [all, tags, packs] = await Promise.all([objects(id), api('GET', 'studio/tags'), id ? api('GET', 'studio/packages?app=' + enc(id)) : []]);
  let list = all.filter(o => o.uuid !== id), unused = null, tab = 'all'; const picked = new Set(), types = new Set(), wants = new Set(), key = 'pp-view-' + id, saved = JSON.parse(sessionStorage.getItem(key) || '{}'), packKey = 'pp-package-' + id; let sort = saved.sort || ['updatedAt', -1], who = saved.who || '', since = saved.since || '', tree = localStorage.getItem('pp-tree') === '1', pack = packs.find(p => p.id === sessionStorage.getItem(packKey)) || null;
  (saved.types || []).forEach(t => types.add(t)); (saved.tags || []).forEach(t => wants.add(t)); const shut = new Set(), tagOf = t => tags.find(x => x.id === t);
  const reload = () => go(location.pathname, true), chosen = () => list.filter(o => picked.has(o.uuid)), box = h('div', { class: 'objects-box' }), bar = h('div', { class: 'grid-tools' }), side = h('div', { class: 'filters' }), top = h('div', { class: 'dz-actions' }), tabs = h('div', {});
  const q = input(saved.q || '', { type: 'search', class: 'slim', placeholder: 'Name or description', 'aria-label': 'Name or description', oninput: () => draw() });
  const kinds = [...new Set(list.map(o => o.kind))].sort((a, b) => label(a).localeCompare(label(b))), people = [...new Set(list.map(o => o.updatedBy).filter(Boolean))].sort();
  let asked = 0; const refresh = async () => { const n = ++asked, l = await objects(id), u = unused && await api('GET', 'studio/unreferenced'); if (n !== asked) return; list = l.filter(o => o.uuid !== id); if (u) unused = new Set(u); draw(); };
  const each = async (f, done) => { let n = 0; for (const o of chosen()) { await f(o); n++; } toast(`${many(n, 'object')} ${done}`); forgetNames(); picked.clear(); await refresh(); };
  const uuids = () => ({ uuids: [...picked] });
  const removeFrom = () => confirmBox(`Remove ${picked.size === 1 ? chosen()[0].name : picked.size + ' objects'} from this application?`, 'The objects themselves stay in Papillon.', 'Remove').then(y => y && each(o => api('POST', `studio/apps/${enc(id)}/members`, { uuid: o.uuid, remove: true }), 'removed'));
  const addTo = at => popMenu(at, ['Add to package', ...packs.map(p => ['package', p.name, async () => { await api('POST', `studio/packages/${p.id}/objects`, uuids()); toast(`${many(picked.size, 'object')} added to ${p.name}`); reload(); }]), packs.length > 0 && null, ['plus', 'New package…', () => packageBox(id, null, reload, [...picked])]]);
  const addToApp = async () => { const apps = (await stay(objects())).filter(o => o.kind === 'application'), a = select(apps.map(x => [x.uuid, x.name]), apps[0]?.uuid); if (!apps.length) return toast('There are no applications yet', true); dialog('Add to application', field('Application', a), [['Cancel', () => {}], ['Add', async () => { for (const u of picked) await api('POST', `studio/apps/${enc(a.value)}/members`, { uuid: u }); toast('Added'); picked.clear(); draw(); }, 'primary']]); };
  const applyTags = async () => { const some = chosen(), start = tags.filter(t => some.every(o => o.tags?.includes(t.id))).map(t => t.id), c = await stay(tagChooser(start)); dialog('Apply Tags', [h('p', { class: 'muted' }, some.length === 1 ? some[0].name : `${some.length} objects. A tag is on when all of them have it.`), c.el, link('/papillon/suite/design/tags', 'Manage tags')], [['Cancel', () => {}], ['Apply', async () => { const now = new Set(c.value); for (const t of tags) { if (now.has(t.id) && !start.includes(t.id)) await api('POST', `studio/tags/${enc(t.id)}/objects`, uuids()); if (!now.has(t.id) && start.includes(t.id)) await api('POST', `studio/tags/${enc(t.id)}/objects`, { ...uuids(), remove: true }); } toast('Tags changed'); await refresh(); }, 'primary']]); };
  const moveTo = async () => { const some = chosen(), code = ['rule', 'interface', 'constant', 'decision', 'integration', 'rulesFolder'], docs = ['folder', 'document'], set = some.every(o => code.includes(o.kind)) ? ['rulesFolder'] : some.every(o => docs.includes(o.kind)) ? ['folder', 'communityKnowledgeCenter'] : null; if (!set) return toast('Choose only rules, interfaces and constants, or only documents and folders', true); const fs = (await stay(objects())).filter(o => set.includes(o.kind) && !picked.has(o.uuid)), f = select(fs.map(x => [x.uuid, x.name]), fs[0]?.uuid); if (!fs.length) return toast('There is no folder to move them to', true); dialog('Move to folder', [field('Folder', f), h('p', { class: 'muted' }, 'Objects that inherit security take it from the new folder.')], [['Cancel', () => {}], ['Move', async () => { await each(async o => { const x = await api('GET', 'studio/objects/' + enc(o.uuid)); await api('PUT', 'studio/objects/' + enc(o.uuid), { version: x.version, change: { fields: { parentUuid: f.value } } }); }, 'moved'); }, 'primary']]); };
  const props = async o => propertiesBox({ o: await stay(api('GET', 'studio/objects/' + enc(o.uuid))), can: true }, refresh);
  const more = one => [['pencil', 'Properties…', one && (() => props(one))], ['clock', 'Versions…', one && (() => versionsBox(one.uuid, refresh))], ['download', 'Download', () => download('export?ids=' + [...picked].join(','))], ['tag', 'Apply Tags…', applyTags]];
  const rowMenu = (o, at) => { if (!picked.has(o.uuid)) { picked.clear(); picked.add(o.uuid); draw(); } const some = chosen(), one = some.length === 1 ? some[0] : null; popMenu(at, [one && ['external', 'Open', () => openObj(one, id)], one && null, one && canCopy(one.kind) && ['copy', 'Duplicate…', () => duplicateBox(one, id, refresh)], id && can && ['package', 'Add to package…', () => addTo(at)], one && ['lock', 'Security…', () => securityBox(one.uuid)], ['tree', 'Dependents…', () => usesBox(some)], ['tree', 'Precedents…', () => usesBox(some, 'uses')], null, ...more(one), null, id && can && ['minus', 'Remove from application', removeFrom], ['trash', 'Delete…', () => removeBox(some, refresh), { danger: true }]]); };
  const order = { name: o => o.name.toLowerCase(), updatedAt: o => o.updatedAt || '', description: o => o.description.toLowerCase(), kind: o => label(o.kind) };
  const DAYS = { 1: 'Today', 7: 'Last 7 days', 30: 'Last 30 days' };
  function shown() { const t = q.value.toLowerCase(); return list.filter(o => (!types.size || types.has(o.kind)) && (!wants.size || o.tags?.some(x => wants.has(x))) && (!who || o.updatedBy === who) && (!since || Date.now() - new Date(o.updatedAt) < since * 864e5) && (tab !== 'unused' || unused?.has(o.uuid)) && (!pack || pack.objects.includes(o.uuid)) && (o.name + ' ' + o.description).toLowerCase().includes(t)).sort((a, b) => { const [x, y] = [order[sort[0]](a), order[sort[0]](b)]; return (x < y ? -1 : x > y ? 1 : 0) * sort[1]; }); }
  /** Puts objects under their folders. A folder stays when something inside it is shown. */
  function nest(rows) { const by = new Map(list.map(o => [o.uuid, o])), keep = new Map(rows.map(o => [o.uuid, o])); for (const o of rows) for (let p = by.get(o.parent), n = 0; p && n < 30; p = by.get(p.parent), n++) keep.set(p.uuid, p); const kids = new Map(); for (const o of keep.values()) { const p = keep.has(o.parent) ? o.parent : ''; (kids.get(p) || kids.set(p, []).get(p)).push(o); } const out = [], walk = (p, d) => (kids.get(p) || []).sort((a, b) => !kids.has(a.uuid) - !kids.has(b.uuid) || a.name.localeCompare(b.name)).forEach(o => { out.push([o, d, kids.has(o.uuid)]); if (!shut.has(o.uuid)) walk(o.uuid, d + 1); }); walk('', 0); return out; }
  function draw(selectionOnly = false) {
    sessionStorage.setItem(key, JSON.stringify({ q: q.value, types: [...types], tags: [...wants], sort, who, since })); pack ? sessionStorage.setItem(packKey, pack.id) : sessionStorage.removeItem(packKey);
    const r = shown(), some = chosen(), one = some.length === 1 && some[0], allOn = r.length > 0 && r.every(o => picked.has(o.uuid)), on = some.length > 0, filtered = types.size || wants.size || who || since || q.value;
    fill(top, id && [select([['', 'All Application Objects'], ...packs.map(p => [p.id, p.name])], pack?.id || '', { 'aria-label': 'Package', class: 'pack', onchange: e => { pack = packs.find(p => p.id === e.target.value) || null; picked.clear(); draw(); } }), pack ? [can && btn('Edit Package', () => packageBox(id, pack, reload)), btn('Missing Precedents', () => missingBox(`studio/packages/${pack.id}/missing`, pack.name, can && (async l => { await api('POST', `studio/packages/${pack.id}/objects`, { uuids: l }); reload(); }), 'Add to package'))] : can && btn('Create Package', () => packageBox(id, null, reload)), h('span', { class: 'grow' }), pack ? btn('Export Package', () => download(`packages/${pack.id}/export`), '', { disabled: !canExport(pack) }) : btn('Export App', () => download('export/' + enc(id))), admin() && btn('Import Package', () => importBox(reload)), btn('Compare and Deploy', () => deployBox(app, pack, packs))]); top.hidden = !id;
    fill(tabs, tabBar([['all', 'list', 'All Objects'], ['unused', 'circle', 'Unreferenced Objects'], ...(id ? [] : [['tags', 'tag', 'Object Tags']])], tab, async k => { if (k === 'tags') return go('/papillon/suite/design/tags'); if (k === 'unused' && !unused) unused = new Set(await api('GET', 'studio/unreferenced')); tab = k; picked.clear(); draw(); }));
    const check = (set, v, ...l) => h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: set.has(v), onchange: e => { e.target.checked ? set.add(v) : set.delete(v); draw(); } }), l), had = document.activeElement?.closest?.('.filters') ? [...side.querySelectorAll('input,select')].indexOf(document.activeElement) : -1;
    fill(side, h('div', { class: 'find' }, q, icon('search')), filtered ? h('button', { type: 'button', class: 'linkish', onclick: () => { types.clear(); wants.clear(); who = since = q.value = ''; draw(); } }, 'Clear Filters') : null, h('h2', {}, 'Object Type'), kinds.filter(k => !pack || types.has(k) || list.some(o => o.kind === k && pack.objects.includes(o.uuid))).map(k => check(types, k, label(k), h('span', { class: 'grow' }), h('span', { class: 'muted' }, list.filter(o => o.kind === k && (!pack || pack.objects.includes(o.uuid))).length))), !kinds.length && h('p', { class: 'muted' }, 'None yet'), tags.some(t => list.some(o => o.tags?.includes(t.id))) && [h('h2', {}, 'Tags'), tags.filter(t => list.some(o => o.tags?.includes(t.id))).map(t => check(wants, t.id, h('span', { class: 'tag-dot', style: { '--tag': t.color } }, t.name)))], h('h2', {}, 'Last Modified'), select([['', 'Any time'], ...Object.entries(DAYS)], String(since), { class: 'slim', 'aria-label': 'Last modified', onchange: e => { since = e.target.value; draw(); } }), people.length > 1 && select([['', 'By anyone'], ...people], who, { class: 'slim', 'aria-label': 'Last modified by', onchange: e => { who = e.target.value; draw(); } }));
    if (had >= 0) [...side.querySelectorAll('input,select')][had]?.focus();
    fill(bar, id && can && h('button', { type: 'button', class: 'btn primary', 'aria-haspopup': 'menu', onclick: e => newMenu(e.currentTarget, id, async u => { if (pack) { await api('POST', `studio/packages/${pack.id}/objects`, { uuids: [u] }); pack.objects.push(u); } await refresh(); }) }, 'New', icon('chevron-down')), id && can && drop('Add Existing', e => popMenu(e.currentTarget, [['plus', 'Objects…', () => addExisting(id, list, refresh)], ['shapes', 'From another application…', () => addFromApp(id, list, refresh)]])), !id && btn('Add to App', addToApp, '', { disabled: !on }),
      on && [one && ['rule', 'interface', 'processModel', 'recordType'].includes(one.kind) && btn('Compare Versions', () => compareVersions(one)), btn('Duplicate', () => duplicateBox(one, id, refresh), '', { disabled: !one || !canCopy(one.kind) }), id && can && (pack ? btn('Remove from Package', async () => { await api('POST', `studio/packages/${pack.id}/objects`, { ...uuids(), remove: true }); pack.objects = pack.objects.filter(u => !picked.has(u)); picked.clear(); draw(); }) : drop('Add to Package', e => addTo(e.currentTarget))), btn('Security', () => securityBox(one.uuid), '', { disabled: !one }), btn('Dependents', () => usesBox(some)), btn('Precedents', () => usesBox(some, 'uses')), drop('Move', e => popMenu(e.currentTarget, [['folder', 'To a folder…', moveTo], id && can && ['minus', 'Remove from application', removeFrom]])), btn('Delete', () => removeBox(some, refresh)), drop('More', e => popMenu(e.currentTarget, more(one)))],
      h('span', { class: 'grow' }), h('div', { class: 'seg2', role: 'group', 'aria-label': 'Layout' }, [['list', 'Flat', false], ['tree', 'Hierarchical', true]].map(([i, l, v]) => h('button', { type: 'button', title: l, 'aria-label': l, 'aria-pressed': String(tree === v), onclick: () => { tree = v; localStorage.setItem('pp-tree', v ? '1' : ''); draw(); } }, icon(i)))), tool('refresh', 'Refresh', refresh));
    const foot = h('p', { class: 'grid-foot' }, on && h('strong', {}, `${some.length} selected, `), `${many(r.length, 'object')}${r.length > 500 ? '. The first 500 are shown' : ''}`);
    if (selectionOnly === true) {
      box.querySelector('.grid-foot').replaceWith(foot);
      box.querySelector('thead input').checked = allOn;
      return;
    }
    const rows = tree ? nest(r) : r.map(o => [o, 0, false]), th = (k, l) => sorter(sort, k, l, s => { sort = s; draw(); }), scroll = box.querySelector('.scroll')?.scrollTop;
    fill(box, r.length ? h('div', { class: 'scroll' }, h('table', { class: 'table objects' }, h('thead', {}, h('tr', {}, h('th', { class: 'tick' }, h('input', { type: 'checkbox', 'aria-label': 'Select all', checked: allOn, onchange: e => { r.forEach(o => e.target.checked ? picked.add(o.uuid) : picked.delete(o.uuid)); draw(); } })), h('th', { class: 'tick' }, h('span', { class: 'sr' }, 'Type')), th('name', 'Name'), th('description', 'Description'), h('th', {}, 'Tags'), th('updatedAt', 'Last Modified'))),
      h('tbody', {}, rows.slice(0, 500).map(([o, depth, parent]) => h('tr', { class: picked.has(o.uuid) ? 'on' : '', oncontextmenu: e => { e.preventDefault(); rowMenu(o, { x: e.clientX, y: e.clientY }); } }, h('td', { class: 'tick' }, h('input', { type: 'checkbox', 'aria-label': 'Select ' + o.name, checked: picked.has(o.uuid), onchange: e => { e.target.checked ? picked.add(o.uuid) : picked.delete(o.uuid); e.target.closest('tr').classList.toggle('on', e.target.checked); draw(true); } })), h('td', { class: 'tick' }, kindIcon(o.kind)), h('td', {}, h('div', { class: 'nm', style: { paddingLeft: depth * 22 + 'px' } }, tree && (parent ? h('button', { type: 'button', class: 'twist', 'aria-label': (shut.has(o.uuid) ? 'Expand ' : 'Collapse ') + o.name, onclick: () => { shut.has(o.uuid) ? shut.delete(o.uuid) : shut.add(o.uuid); draw(); } }, icon(shut.has(o.uuid) ? 'chevron-right' : 'chevron-down')) : h('span', { class: 'twist' })), objLink(o, id))), h('td', {}, h('span', { class: 'clip', title: o.description }, o.description)), h('td', {}, h('span', { class: 'row tight-wrap' }, (o.tags || []).map(tagOf).filter(Boolean).map(t => h('span', { class: 'tag-mark', style: { '--tag': t.color } }, t.name)))), h('td', { class: 'nowrap' }, `${when(o.updatedAt)} by ${o.updatedBy ?? ''}`)))))) : h('p', { class: 'empty' }, pack && !pack.objects.length ? hasSettings(pack) ? 'This package contains admin console settings only.' : can ? 'This package is empty. Select objects under All Application Objects, then Add to Package.' : 'There are no objects to view in this package.' : list.length ? (tab === 'unused' && !unused?.size ? 'Everything here is used somewhere.' : filtered ? 'No object matches. Choose Clear Filters to see the full list.' : 'No object matches.') : !id ? 'There are no objects you can view.' : !can ? 'There are no objects you can view in this application.' : 'This application is empty. Use New to add the first object.'), foot);
    if (scroll) box.querySelector('.scroll').scrollTop = scroll;
  }
  frame({ ...shared(app), on: id ? 'build' : 'objects', full: true, body: h('div', { class: 'dz-build' }, top, tabs, h('div', { class: 'build' }, side, h('div', { class: 'grid-side' }, bar, box))) });
  // Objects are edited in other tabs, so look again when coming back
  addEventListener('focus', function f() { if (!box.isConnected) return removeEventListener('focus', f); if (!document.querySelector('dialog[open],.ctx,.mega')) refresh().catch(e => { if ([403, 404].includes(e.code)) { picked.clear(); list = []; draw(); fill(box, h('p', { role: 'alert' }, 'This application is unavailable or your access has changed.')); } else toast('Could not refresh objects. Try Refresh again.', true); }); });
  draw();
}
async function addExisting(app, have, done) {
  const all = (await stay(objects())).filter(o => o.kind !== 'application' && !have.some(x => x.uuid === o.uuid)), on = new Set(), q = input('', { type: 'search', placeholder: 'Name', 'aria-label': 'Find by name', oninput: () => draw() }), out = h('div', { class: 'checks' });
  const draw = () => { const l = all.filter(o => o.name.toLowerCase().includes(q.value.toLowerCase())).slice(0, 150); fill(out, l.map(o => h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: on.has(o.uuid), onchange: e => e.target.checked ? on.add(o.uuid) : on.delete(o.uuid) }), kindIcon(o.kind), h('span', { class: 'grow' }, o.name), h('span', { class: 'muted' }, label(o.kind)))), !l.length && h('p', { class: 'muted' }, all.length ? 'No matching objects. Try another name.' : 'There are no other objects you can add.')); };
  if (!all.length) return dialog('Add Existing Objects', h('p', {}, 'There are no other objects you can add. Use New in Build to create an object.'));
  dialog('Add Existing Objects', [q, out], [['Cancel', () => {}], ['Add', async () => { if (!on.size) throw new Error('Choose at least one object'); for (const u of on) await api('POST', `studio/apps/${enc(app)}/members`, { uuid: u }); toast(`${on.size} added`); done(); }, 'primary']]); draw(); q.focus();
}
async function addFromApp(app, have, done) {
  const apps = (await stay(objects())).filter(o => o.kind === 'application' && o.uuid !== app), a = select(apps.map(x => [x.uuid, x.name]), apps[0]?.uuid); if (!apps.length) return toast('There is no other application', true);
  dialog('Add From Another Application', [field('Application', a), h('p', { class: 'muted' }, 'Adds every object you can see in it. Both applications then share the same objects.')], [['Cancel', () => {}], ['Add', async () => { const l = (await objects(a.value)).filter(o => o.uuid !== a.value && !have.some(x => x.uuid === o.uuid)); for (const o of l) await api('POST', `studio/apps/${enc(app)}/members`, { uuid: o.uuid }); toast(`${l.length} added`); done(); }, 'primary']]);
}

// ---- Packages and deployment ----

const consoleOptions = [['branding', 'Branding and logo'], ['calendars', 'Business calendars'], ['css-profiles', 'CSS profiles and default'], ['settings', 'Saved settings from the Settings page']];
const hasSettings = p => !!p?.adminConsoleSettings?.length;
const canExport = p => hasSettings(p) ? admin() : !!p?.objects.length;

function packageBox(app, p, done, uuids) {
  const here = onPage(), n = input(p?.name || ''), d = h('textarea', { rows: 2, value: p?.description || '' }), t = input(p?.ticket || '', { type: 'url', placeholder: 'https://' }), r = input(p?.release || '');
  const selected = new Set(p?.adminConsoleSettings || []);
  const options = [...consoleOptions, ...[...selected].filter(k => !consoleOptions.some(([key]) => key === k)).map(k => [k, k])];
  const settings = admin() && h('fieldset', {}, h('legend', {}, 'Admin console settings'),
    options.map(([key, label]) => h('label', { class: 'row' }, h('input', { type: 'checkbox', checked: selected.has(key), onchange: e => e.target.checked ? selected.add(key) : selected.delete(key) }), label)),
    h('p', { class: 'muted small' }, 'Uses current values at export. Server overrides stay here. Only administrators can export packages with settings.'));
  dialog(p ? 'Edit Package' : 'Create Package', [field('Name', n), field('Description', d), h('div', { class: 'two' }, field('Link to Ticket', t), field('Release', r)), settings, p && h('p', { class: 'muted small' }, 'UUID ', h('code', {}, p.id))], [...(p ? [['Delete', async () => { if (!await confirmBox(`Delete ${p.name}?`, 'Its objects stay in the application.', 'Delete')) return false; await api('DELETE', 'studio/packages/' + p.id); toast('Package deleted'); here(); done(); }, 'danger']] : []), ['Cancel', () => {}], [p ? 'Save' : 'Create', async () => { const b = { app, name: n.value, description: d.value, ticket: t.value, release: r.value, uuids, adminConsoleSettings: admin() ? [...selected] : undefined }; if (p) await api('PUT', 'studio/packages/' + p.id, b); else { const x = await api('POST', 'studio/packages', b); sessionStorage.setItem('pp-package-' + app, x.id); } toast(p ? 'Saved' : `${n.value} created`); here(); done(); }, 'primary']]); n.focus();
}
export async function packages(app) {
  const l = await api('GET', 'studio/packages' + (app ? '?app=' + enc(app.uuid) : '')), can = app && app.level !== 'viewer', reload = () => go(location.pathname, true), openP = p => { sessionStorage.setItem('pp-package-' + p.app, p.id); sessionStorage.removeItem('pp-view-' + p.app); go(`/papillon/suite/design/app/${p.app}/build`); };
  frame({ ...shared(app), on: 'packages', body: [banner([h('h2', {}, 'Packages')], 'A package gathers the objects changed for one piece of work, so they can be deployed together.', can && btn('Create Package', () => packageBox(app.uuid, null, reload), 'primary')),
    table(['Name', ...(app ? [] : ['Application']), 'Objects', 'Release', 'Last Modified', ''], l.map(p => [h('div', {}, h('button', { type: 'button', class: 'linkish strong', onclick: () => openP(p) }, p.name), p.description && h('div', { class: 'muted' }, p.description), p.ticket && h('a', { href: p.ticket, target: '_blank', rel: 'noopener noreferrer' }, 'Ticket')), ...(app ? [] : [link('/papillon/suite/design/app/' + p.app, p.appName)]), hasSettings(p) ? p.objects.length + ' + admin settings' : p.objects.length, p.release || '–', `${when(p.updatedAt)} by ${p.updatedBy}`, h('div', { class: 'row tight' }, btn('Export', () => download(`packages/${p.id}/export`), 'small', { disabled: !canExport(p) }), btn('Missing Precedents', () => missingBox(`studio/packages/${p.id}/missing`, p.name, null), 'small'))]), app && !can ? 'There are no packages you can view in this application.' : app ? 'No packages yet. Create one here, or select objects in Build and choose Add to Package.' : 'No packages yet. They are created inside an application.')] });
}
/** Compare and Deploy: what is missing, then how to take it to another environment. */
async function deployBox(app, pack, packs) {
  const what = select([['', `The whole application, ${app.name}`], ...packs.map(p => [p.id, `Package ${p.name}`])], pack?.id || ''), out = h('div', {}), path = () => what.value ? 'packages/' + what.value : 'apps/' + enc(app.uuid);
  let check = 0;
  const look = async () => {
    const current = ++check;
    const save = d.el.querySelector('footer button:last-child');
    save.disabled = true;
    const chosen = packs.find(p => p.id === what.value);
    if (what.value && !canExport(chosen)) {
      fill(out, h('p', { role: 'status' }, hasSettings(chosen) ? 'Only administrators can export packages with admin console settings.' : 'This package is empty. Add objects in Build before downloading it.'));
      return;
    }
    fill(out, h('p', { class: 'muted' }, 'Checking…'));
    let l;
    try { l = await api('GET', `studio/${path()}/missing`); }
    catch (e) { if (current === check) fill(out, h('p', { role: 'alert', class: 'error' }, [403, 404].includes(e.code) ? 'This package is unavailable or you cannot view it.' : 'Could not check dependencies. ', btn('Retry', look, 'small'))); return; }
    if (current !== check) return;
    save.disabled = false;
    fill(out, hasSettings(chosen) && h('p', {}, 'Admin console settings included: ', chosen.adminConsoleSettings.join(', ')), l.length ? h('div', { class: 'notice' }, h('strong', {}, `${many(l.length, 'object')} it needs ${l.length === 1 ? 'isn’t' : 'aren’t'} included. `), 'Make sure the other environment has them: ', l.slice(0, 8).map(x => x.name).join(', '), l.length > 8 && ` and ${l.length - 8} more`) : h('p', { class: 'up' }, 'Everything it needs is included.')); };
  what.onchange = act(look); const d = dialog('Compare and Deploy', [field('Deploy', what), out, h('ol', { class: 'steps-list' }, h('li', {}, 'Download the package here.'), h('li', {}, 'In the other environment, choose Import Package and Inspect. It compares the package with what is there, object by object.'), h('li', {}, 'Import it. The result is kept under Deploy.')), h('p', { class: 'muted' }, 'Pipelines can do the same with the deployment API and an API key.')], [['Cancel', () => {}], ['Download Package', () => download(what.value ? `packages/${what.value}/export` : 'export/' + enc(app.uuid)), 'primary']], 'mid'); await look();
}
export async function deploy(app) {
  const l = admin() ? await api('GET', 'admin/deployments') : [], status = { COMPLETED: ['up', 'Completed'], COMPLETED_WITH_IMPORT_ERRORS: ['down', 'Completed with errors'], FAILED: ['down', 'Failed'], IN_PROGRESS: ['', 'In progress'] }, reload = () => go(location.pathname, true), packs = app ? await api('GET', 'studio/packages?app=' + enc(app.uuid)) : [];
  const details = async d => { const x = await stay(api('GET', 'studio/deployment/' + d.id)), n = x.summary?.objects || x.summary?.objectsExpected; dialog(d.name, [n && h('div', { class: 'stats' }, Object.entries(n).map(([k, v]) => h('div', {}, h('strong', {}, v), k.replace(/^./, c => c.toUpperCase())))), h('pre', { class: 'log' }, x.log || 'Empty')], [], 'big'); };
  frame({ ...shared(app), on: 'deploy', body: [banner([h('h2', {}, 'Deployments')], admin() ? 'Everything imported into, inspected in and exported from this environment.' : 'Administrators import packages and see what was deployed.', admin() && btn('Import Package', () => importBox(reload), app ? '' : 'primary'), app && btn('Compare and Deploy', () => deployBox(app, null, packs), 'primary')), table(['Name', 'Type', 'Status', 'Started', ''], l.map(d => [h('strong', {}, d.name), d.kind.replace(/^./, c => c.toUpperCase()), h('span', { class: (status[d.status] || [''])[0] }, (status[d.status] || ['', d.status])[1]), `${when(d.at)} by ${d.by}`, btn('View Details', () => details(d), 'small')]), admin() ? 'No deployments yet.' : 'Use Compare and Deploy to prepare a package, then give it to an administrator of the other environment.')] });
}

// ---- Monitor ----

export function insights(app) {
  const back = '/papillon/suite/design/' + (app ? 'app/' + enc(app.uuid) + '/' : '') + 'monitor';
  const box = h('div', {});
  frame({ ...shared(app), on: 'monitor', body: [h('p', {}, link(back, '← Monitor')), title(insightsTitle()), box] });
  return reportPage(box, app);
}

export async function monitor(app, filter = {}) {
  const here = visit(), scope = app ? '?app=' + enc(app.uuid) : '';
  let m, d;
  try { [m, d] = await Promise.all([api('GET', 'studio/health' + scope), api('GET', 'studio/monitor' + scope)]); }
  catch (e) {
    here();
    if (!session.user || e.code == null) throw e;
    return frame({ ...shared(app), on: 'monitor', body: loadProblem('Monitor', () => monitor(app)) });
  }
  here();
  const id = app?.uuid, box = h('div', {}), bar = h('div', {}), stored = sessionStorage.getItem('pp-monitor') || 'health'; let level = '', group = '';
  const secs = s => s == null ? '–' : s < 1 ? `${Math.round(s * 1000)} ms` : s < 90 ? `${s.toFixed(1)} s` : s < 5400 ? `${Math.round(s / 60)} min` : s < 172800 ? `${(s / 3600).toFixed(1)} h` : `${(s / 86400).toFixed(1)} days`;
  const sum = k => d.models.reduce((n, x) => n + (x.runs[k] || 0), 0), warn = m.findings.filter(f => f.level === 'warning'), stat = (t, rows, go1) => h('section', { class: 'mon-card' }, h('h2', {}, go1 ? h('button', { type: 'button', class: 'linkish strong', onclick: go1 }, t) : t), h('dl', {}, rows.map(([k, v, c]) => [h('dt', {}, k), h('dd', { class: c || '' }, v)])));
  const PAGES = {
    timings: () => {
      const { hours, routes, rules } = d.timings, max = Math.max(1, ...hours.map(x => x.mean));
      const ms = n => n.toFixed(2) + ' ms';
      const ranked = (title, rows) => h('section', { class: 'block' }, h('h2', {}, title),
        listTable(['Name', 'Calls', 'Average', 'Slowest'], rows.map(x => [x.uuid ? objLink(x, id) : x.name, x.calls, ms(x.mean), ms(x.max)]), 'No measurements yet.'));
      fill(box, h('section', { class: 'block' }, h('h2', {}, 'Average response time'),
        h('p', { class: 'muted' }, 'All requests on this server since restart, up to six hours. The last hour is in progress.'),
        hours.map(x => h('div', { class: 'row' }, h('time', {}, new Date(x.hour * 3600000).toLocaleTimeString([], { timeZone: timeZone(), hour: '2-digit', minute: '2-digit' })),
          h('div', { class: 'grow' }, h('div', { style: { width: (100 * x.mean / max) + '%', background: 'var(--accent, #2874ba)', height: '14px' } })),
          h('span', {}, x.calls ? ms(x.mean) + ' · ' + x.calls + ' requests' : 'No requests')))),
        ranked('Slowest routes', routes), ranked('Slowest expressions and interfaces', rules));
    },
    health: (limit = 300) => {
      const groups = [...new Set(m.findings.map(f => f.group))], l = m.findings.filter(f => (!level || f.level === level) && (!group || f.group === group));
      fill(box, h('div', { class: 'mon' }, stat('Process Activity', [['Active', sum('active')], ['Paused', sum('held')], ['Stopped on an error', sum('paused'), sum('paused') ? 'down' : ''], ['Completed', sum('completed')]], () => show('activity')), stat('Process Models', [['Process models', d.models.length], ['Never started', d.models.filter(x => !x.runs.last).length]], () => show('models')), stat('Record Types', [['Record types', d.records.length], ['Without a table', d.records.filter(r => r.rows == null).length]], () => show('records')), stat('Security', [['Warnings', m.findings.filter(f => f.group === 'Security' && f.level === 'warning').length, m.findings.some(f => f.group === 'Security' && f.level === 'warning') ? 'down' : 'up'], ['Recommendations', m.findings.filter(f => f.group === 'Security' && f.level !== 'warning').length]], () => { group = 'Security'; level = ''; draw(); }), stat('Rule Tests', [['Expression rules', m.rules], ['With test cases', m.rulesWithTests]], id && (() => testCasesBox(id))), stat('Unreferenced Objects', [['Objects', m.objects], ['Unreferenced', m.unreferenced.length]], () => { group = 'Unreferenced'; level = ''; draw(); })),
        h('section', { class: 'block guidance' }, h('div', { class: 'row' }, h('h2', { class: 'grow' }, 'Design Guidance'), select([['', 'Warnings and recommendations'], ['warning', 'Warnings'], ['recommendation', 'Recommendations']], level, { class: 'slim', 'aria-label': 'Severity', onchange: e => { level = e.target.value; draw(); box.querySelector('[aria-label=Severity]').focus(); } }), select([['', 'Every subject'], ...groups], group, { class: 'slim', 'aria-label': 'Subject', onchange: e => { group = e.target.value; draw(); box.querySelector('[aria-label=Subject]').focus(); } })), h('p', { class: 'muted sub' }, `${many(warn.length, 'warning')} and ${many(m.findings.length - warn.length, 'recommendation')}. Warnings point at something that won’t work or isn’t safe.`), table(['Object', 'Type', 'Severity', 'Subject', 'Guidance'], l.slice(0, limit).map(f => [h('span', { class: 'nm' }, kindIcon(f.kind), objLink(f, id)), label(f.kind), h('span', { class: 'sev ' + f.level }, icon(f.level === 'warning' ? 'warning' : 'info'), f.level === 'warning' ? 'Warning' : 'Recommendation'), f.group, f.text]), m.findings.length ? 'No guidance matches.' : 'Nothing to report.'),
          l.length > limit && btn('Show more guidance', () => {
            PAGES.health(limit + 300);
            box.querySelectorAll('.guidance tbody tr')[limit]?.querySelector('a')?.focus();
          })));
    },
    archives: () => {
      const search = input('', { type: 'search', placeholder: 'Process, model or ID', 'aria-label': 'Search archived processes', maxLength: 400 });
      const results = h('div', {});
      let seq = 0;
      const load = async (page, term) => {
        const n = ++seq, query = new URLSearchParams({ archiveOnly: true, archivePage: page, archiveSearch: term });
        if (id) query.set('app', id);
        let data;
        try { data = await api('GET', 'studio/monitor?' + query); }
        catch {
          if (n === seq) fill(results, loadProblem('archived processes', () => load(page, term)));
          return;
        }
        if (n === seq) drawPage(data, page, term);
      };
      const drawPage = (data, page, term) => fill(results,
        h('div', { class: 'row' }, btn('Previous', () => load(page - 1, term), 'small', { disabled: !page }),
          'Page ' + (page + 1), btn('Next', () => load(page + 1, term), 'small', { disabled: !data.archiveMore })),
        table(['Process', 'Process Model', 'Version', 'Ended', ''], data.archives.map(p => [
          p.name, p.modelName, String(p.version), when(p.endedAt), h('div', { class: 'row tight' }, btn('View summary', async e => {
            const opener = e.currentTarget;
            const x = await stay(api('GET', 'studio/archive/' + p.id));
            processDetails(opener, x, [h('p', {}, `Process ${p.id}, ${x.status}. Started ${when(x.startedAt)}. Ended ${when(x.endedAt)}.`)],
              'History', ['Step', 'Result', 'Details'], x.history.map(row => row.map(String)));
          }, 'small'), admin() && btn('Delete', async () => {
            if (!await confirmBox('Delete archived process?', `Permanently delete the summary for ${p.name} (process ${p.id})? This can’t be undone.`, 'Delete')) return;
            await api('DELETE', 'studio/archive/' + p.id);
            await load(page && data.archives.length === 1 ? page - 1 : page, term);
          }, 'small'))
        ]), 'No archived processes to show.'));
      const submit = () => load(0, search.value.trim());
      search.onkeydown = e => { if (e.key === 'Enter') { e.preventDefault(); act(submit)(); } };
      fill(box, h('div', { class: 'row' }, search, btn('Search', submit, 'small')), results);
      if (d.archives) drawPage(d, 0, '');
      else load(0, '').catch(e => toast(e.message, true));
      d.archives = null;
    },
    activity: () => processActivity(box, app, d, filter),
    models: () => fill(box, listTable(['Process Model', 'Active', 'Paused', 'Stopped', 'Completed', 'Cancelled', 'Average Time', 'Last Started'], d.models.map(x => [h('span', { class: 'nm' }, kindIcon('processModel'), objLink(x, id)), x.runs.active, x.runs.held || 0, h('span', { class: x.runs.paused ? 'down' : '' }, x.runs.paused), x.runs.completed, x.runs.cancelled, secs(x.runs.seconds), x.runs.last ? when(x.runs.last) : 'Never']), 'There are no process models.')),
    records: () => fill(box, h('p', { class: 'muted sub' }, 'Row counts are PostgreSQL’s own estimates. Papillon reads tables directly, so there is nothing to sync.'), listTable(['Record Type', 'Table', 'Rows', 'Size'], d.records.map(r => [h('span', { class: 'nm' }, kindIcon('recordType'), objLink(r, id)), h('code', {}, r.table || '–'), r.rows == null ? h('span', { class: 'down' }, 'No table') : r.rows.toLocaleString(), bytes(r.bytes)]), 'There are no record types.')),
  }, show = k => { if (k === 'insights') return go('/papillon/suite/design/' + (id ? 'app/' + enc(id) + '/' : '') + 'insights'); if (!PAGES[k]) k = 'health'; const focused = bar.contains(document.activeElement) || box.contains(document.activeElement); sessionStorage.setItem('pp-monitor', k); fill(bar, tabBar([['health', 'gauge', 'Health Dashboard'], ['activity', 'list', 'Process Activity'], ['insights', 'gauge', insightsTitle()], ['archives', 'drawer', 'Archived Processes'], ['models', 'flow', 'Process Model Metrics'], ['records', 'drawer', 'Record Types'], ['timings', 'gauge', 'Response Times']], k, show)); PAGES[k]();
    if (focused) bar.querySelector('[aria-pressed=true]')?.focus(); }, draw = () => PAGES.health();
  frame({ ...shared(app), on: 'monitor', full: true, body: h('div', { class: 'dz-build' }, bar, h('div', { class: 'dz-scroll' }, box)) }); show(stored);
}
function processActivity(box, app, data, filter) {
  const url = 'studio/monitor/processes', scope = app ? { app: app.uuid } : {};
  const states = { active: 'Active', held: 'Paused', paused: 'Stopped on an error', completed: 'Completed', cancelled: 'Cancelled' };
  const search = input(filter.q, { type: 'search', placeholder: 'Process, ID, model or initiator', 'aria-label': 'Filter processes', maxlength: 400, style: { width: 'min(320px, 100%)' } });
  const status = select([['', 'All statuses'], ...Object.entries(states)], filter.status || '', { 'aria-label': 'Process status' });
  const results = h('div', {}), summary = h('span', { role: 'status' }), picked = new Set();
  // One step at a time goes through Repair, which anyone who manages the model can use
  const actions = { pause: 'Pause', resume: 'Resume', ...(admin() && { retry: 'Retry failed steps' }), cancel: 'Cancel processes' };
  const action = select(Object.entries(actions), 'pause', { 'aria-label': 'Bulk action' });
  const pending = new Map();
  const apply = btn('Apply', async () => {
    const ids = [...picked], verb = action.value;
    const warning = { cancel: 'Their tasks and synchronous subprocesses will close. This cannot be undone.',
      retry: 'Previously attempted steps can repeat external actions.', pause: 'Synchronous subprocesses will pause too.',
      resume: 'Waiting messages, timers and escalations can run immediately.' };
    const prompt = { cancel: 'Cancel', retry: 'Retry failed steps in', pause: 'Pause', resume: 'Resume' };
    if (!await confirmBox(prompt[verb] + ' ' + ids.length + (ids.length === 1 ? ' process?' : ' processes?'),
      warning[verb] + ' Each process is checked separately.', actions[verb])) return;
    // Keep the key after a lost reply, even if the rows were reselected in a different order.
    const selection = JSON.stringify([verb, [...ids].sort((a, b) => a - b)]);
    if (!pending.has(selection)) pending.set(selection, { ids, action: verb,
      key: Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2, '0')).join('') });
    const r = await stay(api('POST', url + '?' + new URLSearchParams(scope), pending.get(selection)));
    pending.delete(selection);
    dialog(actions[verb], [h('p', {}, r.done + ' done, ' + r.refused + ' refused.'),
      r.replayed && h('p', { class: 'notice' }, 'This is the answer to your earlier try, which did go through. Nothing was done a second time. To do it again, choose Apply once more.'),
      listTable(['Process ID', 'Result', 'Details'], r.results.map(x => [x.id, x.ok ? 'Done' : 'Refused', x.message]))], [['Close', () => {}]], 'big');
    if (results.isConnected) await monitor(app, filter);
  }, 'small primary');
  let rows = [], page = 0, more = false, seq = 0, timer;
  const all = btn('Select all matches', () => { for (const p of rows) picked.add(p.id); draw(); }, 'small');
  const clear = btn('Clear selection', () => { picked.clear(); draw(); }, 'small');
  const prev = btn('Previous', () => { page--; draw(); }, 'small'), next = btn('Next', () => { page++; draw(); }, 'small');
  function counts() {
    apply.disabled = clear.disabled = !picked.size;
    all.disabled = picked.size === rows.length;
    all.textContent = more ? 'Select first 1,000 matches' : 'Select all matches';
    prev.disabled = !page;
    next.disabled = (page + 1) * 50 >= rows.length;
    summary.textContent = (rows.length ? (page * 50 + 1) + '–' + Math.min(rows.length, (page + 1) * 50) + ' of ' + rows.length : '0 results')
      + (more ? '+ (narrow the filter to see more)' : '') + ' · ' + picked.size + ' selected';
  }
  const reload = () => monitor(app, filter);
  function draw() {
    counts();
    fill(results, table(['Select', 'Process', 'Process Model', 'Status', 'Tasks', 'Started', 'Ended', ''], rows.slice(page * 50, (page + 1) * 50).map(p => [
      h('input', { type: 'checkbox', checked: picked.has(p.id), 'aria-label': 'Select process ' + p.id, onchange: e => {
        if (e.target.checked) picked.add(p.id); else picked.delete(p.id);
        counts();
      } }),
      h('div', {}, p.name, h('span', { class: 'muted' }, ' #' + p.id)),
      objLink({ uuid: p.model, kind: 'processModel', name: p.modelName }, app?.uuid),
      p.held ? processStatus(p) : p.stuck ? problemDetails(p.stuck, 'Stuck') :
        h('span', { class: { paused: 'down', completed: 'up', cancelled: 'muted' }[p.status] }, states[p.status] || p.status),
      p.tasks || '–', when(p.startedAt) + ' by ' + p.by, when(p.endedAt),
      h('div', { class: 'row tight' }, p.open && btn('View Details', e => processBox(p, e.currentTarget), 'small'),
        p.repair && pauseButton(p, reload), p.repair && repairButton(p, reload), admin() && upgradeButton(p, reload),
        admin() && !p.held && p.status === 'paused' && btn('Try Again', async () => { await stay(api('POST', 'admin/processes/' + p.id + '/retry')); reload(); }, 'small'),
        admin() && ['active', 'paused'].includes(p.status) && btn('Cancel', async () => {
          if (!await confirmBox('Cancel this process?', 'Its tasks close too. This can’t be undone.', 'Cancel process')) return;
          await stay(api('POST', 'admin/processes/' + p.id + '/cancel')); reload();
        }, 'small'))
    ]), 'No processes match.'));
  }
  function load(delay = 0) {
    clearTimeout(timer);
    const key = ++seq;
    filter.q = search.value;
    filter.status = status.value;
    page = 0; picked.clear(); rows = []; more = false;
    counts();
    fill(results, 'Loading processes…');
    timer = setTimeout(async () => {
      try {
        const d = await api('GET', url + '?' + new URLSearchParams({ ...scope, ...filter }));
        if (key !== seq) return;
        rows = d.processes; more = d.more; draw();
      } catch (e) {
        if (key === seq) fill(results, e.code === 422 ? h('p', { role: 'alert' }, e.message) : loadProblem('processes', () => load()));
      }
    }, delay);
  }
  search.oninput = () => load(200);
  status.onchange = () => load();
  const gap = { marginBottom: '10px' };
  fill(box, h('div', { class: 'row wrap', style: gap }, search, status, prev, next, summary),
    h('div', { class: 'row wrap', style: gap }, all, clear, action, apply), results);
  if (data.processMore || filter.q || filter.status) load();
  else { rows = data.processes; draw(); }
}

function processDetails(opener, x, summary, label, columns, rows) {
  const history = rows ? table(columns, rows) : processSteps(x);
  const region = (el, name) => {
    el.tabIndex = 0;
    el.setAttribute('role', 'region');
    el.setAttribute('aria-label', name);
    Object.assign(el.style, { maxHeight: '32vh', overflow: 'auto', overflowWrap: 'anywhere', scrollMarginTop: '20vh' });
    return el;
  };
  if (!rows || rows.length) region(history, label);
  if (rows?.length) {
    history.querySelector('table').style.tableLayout = 'fixed';
    for (const th of history.querySelectorAll('th')) th.style.whiteSpace = 'normal';
  }
  const vars = 'Process variables';
  const { el } = dialog(x.name, [summary, h('h3', { class: 'menu-h' }, label), history,
    h('h3', { class: 'menu-h' }, vars), region(processVariables(x), vars)], [], 'big');
  el.addEventListener('close', () => opener.focus(), { once: true });
  el.style.overflowWrap = 'anywhere';
  const title = el.querySelector('header h2');
  Object.assign(title.style, { minWidth: '0', maxHeight: '15vh', overflow: 'auto' });
  if (title.scrollHeight > title.clientHeight) title.tabIndex = 0;
}

async function processBox(p, opener) {
  const x = await stay(api('GET', 'studio/process/' + p.id));
  const again = () => { document.querySelectorAll('dialog[open]').forEach(d => d.close()); go(location.pathname, true); };
  processDetails(opener, x, [h('p', { class: 'muted' }, `Process ${p.id}, ${processStatus(x)}` + (x.parent ? `. Subprocess of process ${x.parent}` : '')),
    p.repair && h('div', { class: 'row' }, pauseButton({ ...x, id: p.id }, again), repairButton({ ...x, id: p.id }, again)),
    x.status === 'active' && x.state.quick?.length && await quickTasks(p.id),
    x.status === 'active' && p.stuck && h('p', { class: 'down' }, p.stuck)],
    'Steps so far');
}

// ---- Tags and deleted objects ----

export async function tags() {
  const l = await api('GET', 'studio/tags');
  const edit = (t, copy) => { const n = input(t ? t.name + (copy ? ' copy' : '') : ''), c = h('input', { type: 'color', value: t?.color || '#3d5a99' }), d = input(t?.description || ''); dialog(t && !copy ? 'Edit Tag' : 'New Tag', [field('Name', n), field('Color', c), field('Description', d)], [['Cancel', () => {}], [t && !copy ? 'Save' : 'Create', async () => { await api(t && !copy ? 'PUT' : 'POST', 'studio/tags' + (t && !copy ? '/' + t.id : ''), { name: n.value, color: c.value, description: d.value }); tags(); }, 'primary']]); n.focus(); };
  const see = t => { sessionStorage.setItem('pp-view-null', JSON.stringify({ tags: [t.id] })); go('/papillon/suite/design/objects'); };
  frame({ ...shared(null), on: 'objects', full: true, body: h('div', { class: 'dz-build' }, tabBar([['all', 'list', 'All Objects'], ['unused', 'circle', 'Unreferenced Objects'], ['tags', 'tag', 'Object Tags']], 'tags', k => k !== 'tags' && go('/papillon/suite/design/objects')), h('div', { class: 'dz-scroll' }, h('div', { class: 'grid-tools' }, btn('New Tag', () => edit(), 'primary')), table(['Tag', 'Description', 'Tagged Objects', ''], l.map(t => [h('span', { class: 'tag-mark', style: { '--tag': t.color } }, t.name), t.description, t.count ? h('button', { type: 'button', class: 'linkish', onclick: () => see(t) }, t.count) : 0, h('div', { class: 'row tight' }, !t.system && btn('Edit', () => edit(t), 'small'), btn('Duplicate', () => edit(t, true), 'small'), !t.system && btn('Delete', async () => { if (await confirmBox(`Delete ${t.name}?`, 'It comes off every object that has it.', 'Delete')) { await api('DELETE', 'studio/tags/' + t.id); tags(); } }, 'small'))])))) });
}
export async function deleted() {
  const l = await api('GET', 'studio/deleted'), apps = (await objects()).filter(o => o.kind === 'application');
  const back = o => { const a = select([['', 'No application'], ...apps.map(x => [x.uuid, x.name])], ''); dialog('Restore ' + o.name, [h('p', {}, 'It comes back as it was when it was deleted.'), o.kind !== 'application' && field('Add it to', a)], [['Cancel', () => {}], ['Restore', async () => { await api('POST', 'studio/deleted/' + enc(o.uuid), { app: a.value }); forgetNames(); toast(o.name + ' restored'); deleted(); }, 'primary']]); };
  frame({ ...shared(null), on: 'objects', body: [banner([h('h2', {}, 'Deleted Objects')], 'Objects you administer that were deleted. Restoring one also brings back its history.'), table(['Name', 'Type', 'Deleted', ''], l.map(o => [h('span', { class: 'nm' }, kindIcon(o.kind), o.name), label(o.kind), when(o.at), btn('Restore', () => back(o), 'small')]), 'Nothing has been deleted.')] });
}

export async function plugins() {
  const d = await api('GET', 'studio/plugins');
  frame({ ...shared(null), on: 'objects', full: true, body: h('div', { class: 'dz-scroll' },
    banner(title('Plug-ins'), 'Available in this environment. Administrators manage components and stand-ins in the admin console.'),
    h('h2', {}, 'Built-in plug-ins'),
    table(['Plug-in', 'Functions'], d.builtins.map(([name, functions]) => [name, functions.join(', ')])),
    h('h3', {}, term('smartServices')), h('p', {}, d.steps.join(', ')),
    h('h2', {}, 'Components'),
    table(['Rule', 'Version', 'Parameters'], d.components.map(x => [x.name, x.version, Object.entries(x.parameters).map(([k, v]) => k + ' (' + v + ')').join(', ')]), 'No uploaded components.'),
    h('h2', {}, 'Stand-ins'),
    table(['Name', 'Kind'], d.standins.map(x => [x.name, x.kind === 'step' ? term('smartService') : 'Function']), 'No stand-ins.')) });
}
