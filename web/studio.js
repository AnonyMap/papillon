// Papillon Studio: applications, object lists and editors.
import { fill, $, h, api, shell, link, icon, go, dialog, field, input, select, btn, toast, act, ago, table, confirmBox, session, setGuard, uid } from './core.js';

export const KIND = { application: 'Application', rule: 'Expression rule', interface: 'Interface', constant: 'Constant', decision: 'Decision', integration: 'Integration', connectedSystem: 'Connected system', recordType: 'Record type', processModel: 'Process model', site: 'Site', webApi: 'Web API', group: 'Group', groupType: 'Group type', rulesFolder: 'Rule folder', folder: 'Folder', processModelFolder: 'Process model folder', document: 'Document', dataStore: 'Data store', datatype: 'Data type', report: 'Report', tempoFeed: 'Feed', communityKnowledgeCenter: 'Knowledge center' };
const ICON = { application: 'table', rule: 'code', interface: 'list', constant: 'lock', decision: 'sitemap', integration: 'link', connectedSystem: 'bolt', recordType: 'table', processModel: 'sitemap', site: 'home', webApi: 'link', group: 'users', rulesFolder: 'folder', folder: 'folder', processModelFolder: 'folder', document: 'file', dataStore: 'table', datatype: 'code', report: 'bar-chart' };
const MAKE = ['interface', 'rule', 'recordType', 'processModel', 'constant', 'site', 'webApi', 'rulesFolder', 'folder', 'group'];
export const enc = encodeURIComponent;
let cat = null;
export const catalog = async () => cat ??= await api('GET', 'studio/catalog');
export const objects = app => api('GET', 'studio/objects' + (app ? '?app=' + enc(app) : ''));
const kindIcon = k => h('span', { class: 'muted', title: KIND[k] || k }, icon(ICON[k] || 'file'));

export async function open([a, id, obj]) {
  if (a === 'app' && id) return obj ? editor(obj, id) : appView(id);
  if (a === 'object' && id) return editor(id, null);
  if (a === 'all') return appView(null);
  const apps = (await objects()).filter(o => o.kind === 'application');
  shell('studio', [h('div', { class: 'head' }, h('div', {}, h('h1', {}, 'Studio'), h('p', {}, 'Build applications from interfaces, data, processes and rules.')), h('div', { class: 'row' }, btn('All objects', () => go('/suite/studio/all')), session.user.role === 'admin' && btn('Import package', importBox), btn('New application', () => createBox('application', ''), 'primary'))),
    apps.length ? h('div', { class: 'apps' }, apps.map(x => { const l = link('/suite/studio/app/' + x.uuid, h('strong', {}, x.name), h('p', {}, x.description || 'No description'), h('p', {}, `Changed ${ago(x.updatedAt)}`)); l.className = 'app-link'; return l; })) : h('p', { class: 'empty' }, 'No applications yet. Create one, or import a package.')], 'Studio');
}

async function appView(id) {
  const [all, app] = await Promise.all([objects(id), id && api('GET', 'studio/objects/' + enc(id))]);
  const list = all.filter(o => o.uuid !== id), base = id ? `/suite/studio/app/${id}/` : '/suite/studio/object/';
  const kinds = [...new Set(list.map(o => o.kind))].sort((a, b) => (KIND[a] || a).localeCompare(KIND[b] || b));
  const q = input('', { type: 'search', placeholder: 'Find by name or description', 'aria-label': 'Find objects', oninput: draw }), k = select([['', 'All types'], ...kinds.map(x => [x, KIND[x] || x])], '', { 'aria-label': 'Type', onchange: draw }), box = h('div', {});
  function draw() { const t = q.value.toLowerCase(), r = list.filter(o => (!k.value || o.kind === k.value) && (o.name + ' ' + o.description).toLowerCase().includes(t)); fill(box, table(['Name', 'Type', 'Description', 'Changed'], r.slice(0, 500).map(o => [link(base + enc(o.uuid), o.name), h('span', { class: 'row', style: { flexWrap: 'nowrap', gap: '6px' } }, kindIcon(o.kind), KIND[o.kind] || o.kind), o.description, h('span', { class: 'muted' }, `${ago(o.updatedAt)} by ${o.updatedBy ?? ''}`)]), list.length ? 'Nothing matches.' : 'This application is empty. Use New to add the first object.'), r.length > 500 && h('p', { class: 'muted' }, `Showing 500 of ${r.length}`)); }
  const menu = h('details', { class: 'menu' }, h('summary', { class: 'btn primary' }, icon('plus'), 'New'), h('div', { class: 'menu-list' }, MAKE.map(x => h('button', { type: 'button', onclick: act(() => createBox(x, id)) }, KIND[x]))));
  shell('studio', [h('p', {}, link('/suite/studio', 'Studio')), h('div', { class: 'head' }, h('div', {}, h('h1', {}, app?.name || 'All objects'), h('p', {}, app?.description)), h('div', { class: 'row' }, id && btn('Properties', () => go('/suite/studio/object/' + id)), id && btn('Add existing', () => addExisting(id, list)), id && h('a', { class: 'btn', href: '/suite/api/studio/export/' + enc(id) }, 'Export'), menu)), h('div', { class: 'row', style: { marginBottom: '12px' } }, h('div', { class: 'grow' }, q), k), box], app?.name || 'All objects');
  draw();
}
async function addExisting(app, have) {
  const p = await pick('Add to application', o => o.kind !== 'application' && !have.some(x => x.uuid === o.uuid)); if (!p) return;
  await api('POST', `studio/apps/${enc(app)}/members`, { uuid: p.uuid }); appView(app);
}
/** Lets the person choose an object. Resolves to it, or to null. */
export async function pick(title, test) {
  const all = (await objects()).filter(test);
  return new Promise(done => {
    const box = h('div', {}), q = input('', { type: 'search', placeholder: 'Find by name', 'aria-label': 'Find by name', oninput: draw });
    function draw() { const t = q.value.toLowerCase(), r = all.filter(o => o.name.toLowerCase().includes(t)).slice(0, 80); fill(box, h('div', { class: 'pal' }, r.map(o => h('button', { type: 'button', onclick: () => { done(o); d.close(); } }, icon(ICON[o.kind] || 'file'), o.name, h('span', { class: 'muted' }, KIND[o.kind] || o.kind)))), !r.length && h('p', { class: 'muted' }, 'Nothing matches.')); }
    const d = dialog(title, [field('Find', q), box]); d.el.addEventListener('close', () => done(null)); draw(); q.focus();
  });
}

async function createBox(kind, app) {
  const all = await objects(), n = input(), desc = input(), prefix = all.find(o => o.uuid === app)?.name.split(/\s+/).map(w => w[0]).join('').slice(0, 3).toUpperCase();
  const code = ['rule', 'interface', 'constant'].includes(kind), slug = () => n.value.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');
  const parts = [field('Name', n, code ? `Letters, numbers and _. For example ${prefix || 'APP'}_${kind === 'constant' ? 'MAX_ITEMS' : 'CustomerForm'}` : null), field('Description', desc)], get = {};
  const folders = all.filter(o => ['rulesFolder'].includes(o.kind));
  if (code || kind === 'processModel') { const f = select([['', 'No folder'], ...folders.map(x => [x.uuid, x.name])], (app && (await objects(app)).find(o => o.kind === 'rulesFolder')?.uuid) || ''); parts.push(field('Folder', f, 'Security can be inherited from the folder')); get.parent = () => f.value; }
  if (kind === 'constant') { const t = select(['Text', 'Integer', 'Decimal', 'Boolean', 'Date', 'Text?list', 'Integer?list'], 'Text'), v = input(); parts.push(field('Type', t), field('Value', v, 'Separate list items with commas')); get.type = () => t.value; get.value = () => t.value.endsWith('?list') ? v.value.split(',').map(s => s.trim()).filter(Boolean) : v.value; }
  if (kind === 'recordType') { const p = input(), t = input(); n.addEventListener('input', () => { if (!t.dataset.own) t.value = n.value.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_|_$/g, ''); }); t.addEventListener('input', () => { t.dataset.own = 1; }); parts.push(field('Plural name', p), field('Database table', t, 'Created in PostgreSQL if it doesn’t exist')); get.plural = () => p.value || n.value + 's'; get.table = () => t.value; }
  if (kind === 'site' || kind === 'webApi') { const u = input(); n.addEventListener('input', () => { if (!u.dataset.own) u.value = slug(); }); u.addEventListener('input', () => { u.dataset.own = 1; }); parts.push(field('Web address', u, kind === 'site' ? '/suite/sites/…' : '/suite/webapi/…')); get.url = () => u.value; }
  if (kind === 'webApi') { const m = select(['GET', 'POST', 'PUT', 'PATCH', 'DELETE'], 'GET'); parts.push(field('Method', m)); get.method = () => m.value; get.expression = () => 'a!httpResponse(\n  statusCode: 200,\n  headers: a!httpHeader(name: "Content-Type", value: "application/json"),\n  body: a!toJson(a!map(hello: "world"))\n)'; }
  if (kind === 'interface') get.expression = () => '{\n  a!sectionLayout(\n    label: "Section",\n    contents: {}\n  )\n}';
  dialog('New ' + (KIND[kind] || kind).toLowerCase(), h('form', { onsubmit: e => e.preventDefault() }, parts), [['Create', async () => {
    const r = await api('POST', 'studio/objects', { kind, name: n.value, description: desc.value, app, ...Object.fromEntries(Object.entries(get).map(([k, f]) => [k, f()])) });
    go(kind === 'application' ? '/suite/studio/app/' + r.uuid : app ? `/suite/studio/app/${app}/${r.uuid}` : '/suite/studio/object/' + r.uuid);
  }, 'primary']]);
  n.focus();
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
    go1.disabled = go; if (go) { toast('Import finished'); open([]); }
  };
  go1.onclick = act(() => run(true));
  dialog('Import package', [h('p', { class: 'muted' }, 'Choose a ZIP exported from Appian or Papillon. Inspect shows what would change, and what Papillon can’t run yet.'), field('Package', p), field('Import customization file (optional)', c, 'Passwords, addresses and constants for this environment'), h('div', { class: 'row' }, btn('Inspect', () => run(false)), go1), h('div', { style: { marginTop: '14px' } }, out)], [], 'big');
}

// Expression editor: a textarea with coloured text behind it
const TOK = /(\/\*[\s\S]*?(?:\*\/|$))|("(?:[^"]|"")*(?:"|$))|('(?:[^']|'')*(?:'|$)|#"[^"]*")|\b((?:a|fn)![A-Za-z_]\w*)|\b((?:rule|cons|ri|local|fv|pv|ac|pp|tp|rv|rf|http|save|recordType|type)![\w.]*)|\b(\d+(?:\.\d+)?)\b|([(){}[\],:])/g;
const CLS = [, 'c', 's', 'd', 'f', 'd', 'n', 'k'];
export function exprEditor(value, o = {}) {
  const pre = h('pre', { 'aria-hidden': 'true' }), ta = h('textarea', { spellcheck: 'false', autocapitalize: 'off', 'aria-label': o.label || 'Expression', value: value || '', readonly: o.readonly, wrap: 'off' }), foot = h('div', { class: 'editor-foot', role: 'status' }, o.hint || 'Ctrl+Space shows suggestions'), pop = h('ul', { class: 'pop', hidden: true, role: 'listbox' });
  const inner = h('div', { class: 'editor-in' }, pre, ta), el = h('div', { class: 'editor', style: { height: o.height } }, inner, foot);
  if (!o.height) inner.style.maxHeight = '260px';
  let mark = null, names = [];
  const paint = () => { const t = ta.value, out = []; let at = 0; for (const m of t.matchAll(TOK)) { if (m.index > at) out.push(t.slice(at, m.index)); const i = m.slice(1).findIndex(x => x !== undefined) + 1; out.push(h('span', { class: 'hl-' + CLS[i] }, m[0])); at = m.index + m[0].length; } out.push(t.slice(at), '\n '); fill(pre, ...out); };
  const changed = () => { foot.className = 'editor-foot'; foot.textContent = o.hint || 'Ctrl+Space shows suggestions'; mark = null; paint(); o.onchange?.(ta.value); };
  const put = (s, e, t, c = s + t.length) => { ta.setRangeText(t, s, e); ta.setSelectionRange(c, c); changed(); };
  const hide = () => { pop.hidden = true; };
  async function suggest(force) {
    const at = ta.selectionStart, m = /[A-Za-z_][\w!.]*$/.exec(ta.value.slice(0, at)); if (!m && !force) return hide();
    const w = (m?.[0] || '').toLowerCase(); if (!force && !/!/.test(w) && w.length < 3) return hide();
    if (!names.length) { const [c, obs] = await Promise.all([catalog(), objects()]); names = [...c.components.map(x => 'a!' + x), ...c.builders.map(x => 'a!' + x.name), ...c.functions, 'a!localVariables', 'a!forEach', 'a!match', 'a!queryRecordType', 'a!save', 'a!writeRecords', 'if', 'and', 'or', ...obs.filter(x => ['rule', 'interface', 'decision', 'integration'].includes(x.kind)).map(x => 'rule!' + x.name), ...obs.filter(x => x.kind === 'constant').map(x => 'cons!' + x.name), ...obs.filter(x => x.kind === 'recordType').map(x => /\W/.test(x.name) ? `'recordType!${x.name}'` : 'recordType!' + x.name)]; names = [...new Set(names)]; }
    const l = [...(o.vars?.() || []), ...names].filter(x => x.toLowerCase().replace(/^'/, '').startsWith(w) || (w.length > 2 && x.toLowerCase().includes(w))).slice(0, 12);
    if (!l.length || (l.length === 1 && l[0].toLowerCase() === w)) return hide();
    const use = x => { put(at - (m?.[0].length || 0), at, x); hide(); ta.focus(); };
    fill(pop, ...l.map((x, i) => h('li', {}, h('button', { type: 'button', tabindex: -1, role: 'option', 'aria-selected': String(!i), onmousedown: e => { e.preventDefault(); use(x); } }, x)))); pop._use = use; pop._l = l; pop._i = 0;
    const before = ta.value.slice(0, at).split('\n'), r = inner.getBoundingClientRect(); document.body.contains(pop) || el.after(pop);
    Object.assign(pop.style, { position: 'fixed', left: Math.min(innerWidth - 300, r.left + 14 + (before.at(-1).length - w.length) * 7.8 - inner.scrollLeft) + 'px', top: r.top + 14 + before.length * 20.8 - inner.scrollTop + 'px' }); pop.hidden = false;
  }
  ta.addEventListener('input', () => { changed(); suggest(false).catch(() => {}); }); ta.addEventListener('blur', hide); inner.addEventListener('scroll', hide);
  ta.addEventListener('keydown', e => {
    if (!pop.hidden) { if (e.key === 'Escape') { e.stopPropagation(); e.preventDefault(); return hide(); } if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); pop._i = (pop._i + (e.key === 'ArrowDown' ? 1 : -1) + pop._l.length) % pop._l.length; [...pop.querySelectorAll('button')].forEach((b, i) => b.setAttribute('aria-selected', String(i === pop._i))); return; } if (e.key === 'Enter' || e.key === 'Tab') { e.preventDefault(); return pop._use(pop._l[pop._i]); } }
    if (e.key === ' ' && e.ctrlKey) { e.preventDefault(); suggest(true).catch(() => {}); }
    else if (e.key === 'Enter' && !o.readonly) { e.preventDefault(); const s = ta.selectionStart, line = ta.value.slice(0, s).split('\n').at(-1), ind = /^\s*/.exec(line)[0] + (/[({]\s*$/.test(line) ? '  ' : ''), close = /[({]\s*$/.test(line) && /^\s*[)}]/.test(ta.value.slice(ta.selectionEnd)); put(s, ta.selectionEnd, '\n' + ind + (close ? '\n' + ind.slice(2) : ''), s + 1 + ind.length); }
    else if (e.key === ']' && e.ctrlKey) { e.preventDefault(); put(ta.selectionStart, ta.selectionEnd, '  '); }
  });
  paint();
  return { el, ta, get value() { return ta.value; }, set value(v) { if (ta.value === v) return; ta.value = v; paint(); }, problem(m) { foot.className = 'editor-foot bad'; foot.textContent = m; }, note(m) { foot.className = 'editor-foot'; foot.textContent = m; }, insert(t) { put(ta.selectionStart, ta.selectionEnd, t); ta.focus(); } };
}

// Object editor
async function editor(id, app) {
  let o;
  try { o = await api('GET', 'studio/objects/' + enc(id)); } catch (e) { if (e.code === 404) throw new Error('This object doesn’t exist, or you can’t see it.'); throw e; }
  const st = { o, app, dirty: false, can: o.level === 'editor' || o.level === 'admin', change: {}, extra: {} };
  const back = app ? '/suite/studio/app/' + app : '/suite/studio/all', mark = h('span', { class: 'dirty', role: 'status' }), save = btn('Save', () => st.save(), 'primary', { disabled: true });
  st.touch = () => { st.dirty = true; mark.textContent = 'Not saved'; save.disabled = !st.can; };
  st.save = async () => {
    const body = { version: o.version, ...st.collect() };
    try { const r = await api('PUT', 'studio/objects/' + enc(id), body); o.version = r.version; } catch (e) { st.failed?.(e); throw e; }
    st.dirty = false; mark.textContent = ''; save.disabled = true; toast('Saved');
    if (st.reload) { st.dirty = false; return editor(id, app); }
    title.textContent = o.name;
  };
  // By default, everything edited in `change` and `extra` is sent
  st.collect = () => ({ ...(Object.keys(st.change).length && { change: st.change }), ...st.extra });
  const body = h('div', { class: 'ed-body' }), title = h('h1', {}, o.name);
  const views = { Design: () => design(st, body), Uses: () => uses(st, body), Versions: () => versions(st, body), ...(Object.keys(o.data.roles || {}).length && { Security: () => security(st, body) }), XML: async () => { const r = await fetch(`/suite/api/studio/objects/${enc(id)}/xml`); fill(body, h('div', { class: 'ed-pad' }, h('p', { class: 'muted' }, 'This is exactly what an export contains.'), h('pre', { class: 'out', style: { maxHeight: 'none', whiteSpace: 'pre' } }, await r.text()))); } };
  const tabs = h('div', { class: 'ed-tabs' }, Object.keys(views).map((v, i) => h('button', { type: 'button', 'aria-pressed': String(!i), onclick: act(async e => { const b = e.currentTarget; if (st.dirty && v !== 'Design') { toast('Save your changes first', true); return; } for (const x of tabs.children) x.setAttribute('aria-pressed', String(x === b)); await views[v](); }) }, v)));
  shell('studio', h('div', { class: 'studio' }, h('div', { class: 'ed-head' }, h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Back', onclick: () => go(back) }, icon('arrow-left')), kindIcon(o.kind), title, h('span', { class: 'muted' }, KIND[o.kind] || o.kind), h('span', { class: 'grow' }), mark, tabs, st.can && btn('Rename', () => rename(st, title)), o.level === 'admin' && btn('Delete', () => remove(st, back), 'danger'), st.can && save)), o.name, 'full');
  $('.studio').append(body); setGuard(() => st.dirty);
  document.onkeydown = e => { if ((e.ctrlKey || e.metaKey) && e.key === 's' && document.contains(body)) { e.preventDefault(); if (st.dirty && st.can) act(st.save)(); } };
  await views.Design();
}
function rename(st, title) { const n = input(st.o.name), d = input(st.o.description); dialog('Name and description', [field('Name', n, st.o.kind === 'processModel' ? null : 'References follow the new name'), field('Description', d)], [['Done', () => { st.o.name = n.value; st.o.description = d.value; title.textContent = n.value; if (st.o.model) { st.o.model.name = n.value; st.o.model.description = d.value; } else Object.assign(st.change, { name: n.value, description: d.value }); st.touch(); }, 'primary']]); }
async function remove(st, back) {
  const u = 'studio/objects/' + enc(st.o.uuid);
  if (!await confirmBox('Delete ' + st.o.name + '?', 'Older versions are kept in the database, but Studio can’t bring a deleted object back yet.', 'Delete')) return;
  try { await api('DELETE', u); } catch (e) { if (e.code !== 409 || !await confirmBox('Still in use', e.message, 'Delete anyway')) { if (e.code !== 409) throw e; return; } await api('DELETE', u + '?force=1'); }
  st.dirty = false; go(back);
}
async function uses(st, body) {
  const r = await api('GET', `studio/objects/${enc(st.o.uuid)}/uses`), l = x => table(['Name', 'Type'], x.map(o => [link('/suite/studio/object/' + enc(o.uuid), o.name), KIND[o.kind] || o.kind]), 'None.');
  fill(body, h('div', { class: 'ed-pad' }, h('section', { class: 'block', style: { marginTop: 0 } }, h('h2', {}, 'Used by'), l(r.usedBy)), h('section', { class: 'block' }, h('h2', {}, 'Uses'), l(r.uses))));
}
async function versions(st, body) {
  const r = await api('GET', `studio/objects/${enc(st.o.uuid)}/versions`);
  fill(body, h('div', { class: 'ed-pad' }, h('p', {}, `Version ${st.o.version} is current.`), table(['Version', 'Saved', 'By', ''], r.map(v => [String(v.version), new Date(v.at).toLocaleString(), v.by, st.can && btn('Restore', async () => { if (!await confirmBox('Restore version ' + v.version + '?', 'It becomes the newest version. The current one stays in this list.', 'Restore')) return; await api('POST', `studio/objects/${enc(st.o.uuid)}/restore`, { version: v.version }); toast('Restored'); editor(st.o.uuid, st.app); }, 'small')]), 'There are no earlier versions.')));
}
async function security(st, body) {
  const all = await objects(), name = id => all.find(o => o.uuid === id)?.name || id, can = st.o.level === 'admin', roles = structuredClone(st.o.data.roles);
  const label = r => r.replace(/^(record_type|site|web_api|report)_/, '').replace(/^deny(\w+)/, 'deny $1').replace(/_/g, ' ').replace(/([a-z])([A-Z])/g, '$1 $2').toLowerCase().replace(/^./, c => c.toUpperCase());
  const draw = () => fill(body, h('div', { class: 'ed-pad' }, h('p', { class: 'muted', style: { marginBottom: '14px' } }, 'Administrators of Papillon can always do everything. Being denied wins over any other role.'), table(['Role', 'People and groups', 'From folder', ''], Object.entries(roles).map(([r, v]) => [label(r), h('div', { class: 'row' }, ...['groups', 'users'].flatMap(k => v[k].map(x => h('span', { class: 'chip' }, icon(k === 'groups' ? 'users' : 'user'), k === 'groups' ? name(x) : x, can && h('button', { type: 'button', 'aria-label': 'Remove ' + name(x), onclick: () => { v[k] = v[k].filter(y => y !== x); edit(); } }, icon('times'))))), v.all && 'Everyone'), v.inherit ? 'Also inherits' : '–', can && btn('Add', () => addPerson(v), 'small')]))));
  const edit = () => { const clean = Object.fromEntries(Object.entries(roles).map(([r, v]) => [r, { users: v.users, groups: v.groups }])); st.extra.roles = clean; st.o.data.roles = roles; st.touch(); draw(); };
  const addPerson = v => { const q = input('', { placeholder: 'Type a name' }), out = h('div', { class: 'pal' }), d = dialog('Add to role', [field('Person or group', q), out]); q.oninput = act(async () => { const r = q.value ? await api('GET', 'people?q=' + enc(q.value)) : []; fill(out, ...r.map(x => h('button', { type: 'button', onclick: () => { const k = x.$obj === 'group' ? 'groups' : 'users'; if (!v[k].includes(x.id)) v[k].push(x.id); d.close(); edit(); } }, icon(x.$obj === 'group' ? 'users' : 'user'), x.label))); }); q.focus(); };
  draw();
}

const pad = (...k) => h('div', { class: 'ed-pad' }, ...k);
async function design(st, body) {
  const { o } = st, ro = !st.can;
  if (o.kind === 'interface') return (await import('./designer.js')).designer(st, body);
  if (o.kind === 'processModel') return (await import('./modeler.js')).modeler(st, body);
  if (['rule', 'webApi', 'report', 'decision'].includes(o.kind)) return ruleEditor(st, body);
  if (o.kind === 'recordType') return recordEditor(st, body);
  if (o.kind === 'site') return siteEditor(st, body);
  if (o.kind === 'constant') {
    const v = o.data.value, l = o.data.type.endsWith('?list'), show = x => x == null ? '' : typeof x === 'object' ? x.$dec ?? x.$date ?? x.$dt ?? x.id ?? '' : String(x);
    const e = l ? h('textarea', { rows: 8, value: (Array.isArray(v) ? v : []).map(show).join('\n'), readonly: ro }) : input(show(v), { readonly: ro });
    e.oninput = () => { st.change.value = l ? e.value.split('\n').map(s => s.trim()).filter(Boolean) : [e.value]; st.touch(); };
    const ref = v && typeof v === 'object' && v.$obj;
    return fill(body, pad(h('p', { class: 'muted' }, o.description), field('Type', input(o.data.type.replace(/^\{.*\}/, ''), { readonly: true })), field('Value', e, l ? 'One item per line' : ref ? 'UUID of the ' + v.$obj : null), ref && btn('Choose…', async () => { const p = await pick('Choose', x => x.kind === v.$obj || (v.$obj === 'folder' && /older/.test(x.kind))); if (p) { e.value = p.uuid; e.oninput(); } }), o.data.environmentSpecific && h('p', { class: 'notice' }, 'This value differs between environments. An import customization file can set it.')));
  }
  if (o.kind === 'datatype') return fill(body, pad(h('p', { class: 'muted' }, 'Data types can be viewed here, but not edited yet.'), table(['Field', 'Type', 'Column'], o.data.fields.map(f => [f.name + (f.key ? ' (key)' : ''), f.type.replace(/^\{.*\}/, '') + (f.list ? ' list' : ''), f.column]))));
  const facts = { integration: () => [['Method', o.data.config?.method], ['Address', [o.data.shared?.url?.$expr, o.data.shared?.relativePath?.$expr].filter(Boolean).join(' ')], ['Changes data', o.data.write ? 'Yes' : 'No'], ['Inputs', (o.data.params || []).map(p => p.name).join(', ')]], connectedSystem: () => [['Address', o.data.shared?.baseUrl]], dataStore: () => o.data.entities.map(e => [e.name, e.type.replace(/^\{.*\}/, '')]), group: () => [['Members', 'Managed in the admin console, under Groups']] }[o.kind]?.() || [];
  fill(body, pad(h('dl', { class: 'kv' }, [['Name', o.name], ['Description', o.description || '–'], ['UUID', o.uuid], ...facts].flatMap(([a, b]) => [h('dt', {}, a), h('dd', {}, b || '–')])), !['rulesFolder', 'folder', 'application', 'group'].includes(o.kind) && h('p', { class: 'notice', style: { marginTop: '20px' } }, 'Studio can’t edit this type of object in detail yet. It is kept exactly as imported, and you can change its name, description and security.')));
}

/** Rule inputs, with a test value for each. */
export function inputsPanel(st, tests, onchange) {
  const ps = st.o.data.params ??= [], box = h('div', {}), short = t => t.replace(/^\{http:\/\/www\.w3\.org\/2001\/XMLSchema\}string$/, 'Text').replace(/^\{.*\}/, '').replace(/^(int)$/, 'Integer').replace(/^double$/, 'Decimal').replace(/^boolean$/, 'Boolean').replace(/^dateTime$/, 'DateTime').replace(/^date$/, 'Date').replace(/^string$/, 'Text').replace(/^Variant$/, 'Any Type');
  const save = () => { st.change.params = ps.map(p => ({ name: p.name, type: p.type, description: p.description || '' })); st.touch(); };
  const draw = () => fill(box, h('h2', {}, 'Rule inputs'), ...ps.map((p, i) => h('div', { class: 'prop' }, h('div', { class: 'row' }, h('strong', {}, 'ri!' + p.name), h('span', { class: 'muted' }, short(p.type)), st.can && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Remove input ' + p.name, onclick: () => { ps.splice(i, 1); save(); draw(); onchange(); } }, icon('times'))), h('textarea', { rows: 1, 'aria-label': 'Test value for ' + p.name, placeholder: 'Test value, as an expression', value: tests[p.name]?.expr || '', onchange: e => { tests[p.name] = { expr: e.target.value, type: p.type }; onchange(); } }))), !ps.length && h('p', { class: 'muted' }, 'None.'), st.can && btn('Add input', async () => { const c = await catalog(), recs = (await objects()).filter(o => o.kind === 'recordType'), n = input(), t = select([...c.types, ...recs.map(r => ['{urn:com:appian:recordtype:datatype}' + r.uuid, 'Record: ' + r.name])], 'Text'), l = h('input', { type: 'checkbox' }); dialog('New rule input', [field('Name', n), field('Type', t), h('label', { class: 'one' }, l, 'List')], [['Add', () => { if (!/^[A-Za-z_]\w*$/.test(n.value)) throw new Error('Use letters, numbers and _'); if (ps.some(p => p.name.toLowerCase() === n.value.toLowerCase())) throw new Error('That name is taken'); ps.push({ name: n.value, type: t.value + (l.checked ? '?list' : '') }); save(); draw(); onchange(); }, 'primary']]); n.focus(); }, 'small'));
  draw(); for (const p of ps) if (tests[p.name]) tests[p.name].type = p.type;
  return box;
}
export const testInputs = (st, tests) => Object.fromEntries((st.o.data.params || []).map(p => [p.name, { expr: tests[p.name]?.expr || '', type: p.type }]));

function ruleEditor(st, body) {
  const { o } = st, key = o.kind === 'webApi' ? 'expression' : 'definition', tests = {}, out = h('pre', { class: 'out', role: 'status' }, 'Run a test to see the result.');
  const ed = exprEditor(o.data[key], { readonly: !st.can, height: 'calc(100vh - 190px)', vars: () => (o.data.params || []).map(p => 'ri!' + p.name), onchange: v => { st.change.expression = v; st.touch(); } });
  st.failed = e => ed.problem(e.message);
  const run = async () => { try { const r = await api('POST', 'studio/test', { expression: ed.value, inputs: testInputs(st, tests) }); out.className = 'out'; out.textContent = (typeof r.value === 'object' && r.value !== null ? JSON.stringify(r.value, null, 2) : r.value === null ? 'null' : r.text) + `\n\n${r.type}, ${r.ms.toFixed(1)} ms`; } catch (e) { out.className = 'out error'; out.textContent = e.message; } };
  fill(body, h('div', { class: 'panes two' }, h('div', { class: 'stage' }, ed.el), h('div', { class: 'pane' }, o.kind === 'webApi' && h('div', {}, h('h2', {}, 'Address'), h('p', {}, h('code', {}, `${o.data.method} /suite/webapi/${o.data.path}`)), h('p', { class: 'muted' }, 'Call it with an API key from the admin console.')), o.kind === 'rule' && inputsPanel(st, tests, () => {}), o.kind === 'decision' && h('p', { class: 'notice' }, 'Decision tables are shown as their expression for now.'), ['rule', 'report'].includes(o.kind) && h('div', {}, h('h2', {}, 'Test'), btn('Run test', run, 'small'), h('div', { style: { marginTop: '8px' } }, out)))));
}

const lines = (rows, add) => h('div', {}, rows, add);
async function recordEditor(st, body) {
  const { o } = st, d = o.data, all = await objects(), recs = all.filter(x => x.kind === 'recordType'), pms = all.filter(x => x.kind === 'processModel'), ro = !st.can;
  const touch = k => { st.extra.lists = { ...st.extra.lists, [k]: d[k] }; st.reload = true; st.touch(); };
  const inp = (x, k, l, t, p = {}) => input(x[k] ?? '', { 'aria-label': t, readonly: ro, onchange: e => { x[k] = e.target.value; touch(l); }, ...p });
  const del = (l, i, n, after) => !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Remove ' + n, onclick: () => { d[l].splice(i, 1); touch(l); after(); } }, icon('trash'));
  const fname = async (u, f) => (await api('GET', 'studio/objects/' + enc(u))).data.fields.find(x => x.uuid === f)?.name || f;
  const sec = (t, hint, ...k) => h('section', { class: 'block' }, h('h2', {}, t), hint && h('p', { class: 'muted', style: { marginBottom: '8px' } }, hint), ...k);
  const draw = () => fill(body, pad(d.recordSecurity && h('p', { class: 'notice' }, 'This record type has record-level security rules that Papillon can’t apply yet. To be safe, only administrators can see its records.'),
    sec('Fields', `Stored in table ${d.source || d.entity || '?'}. Saving adds missing columns and never removes any.`, table(['Name', 'Label', 'Type', 'Column', ''], d.fields.map((f, i) => [inp(f, 'name', 'fields', 'Name'), inp(f, 'label', 'fields', 'Label'), f.isNew ? select(['Text', 'Integer', 'Decimal', 'Boolean', 'Date', 'DateTime', 'Time', 'User', 'Group', 'Document'], f.type, { 'aria-label': 'Type', onchange: e => { f.type = e.target.value; touch('fields'); } }) : (f.type || '').replace(/^\{.*\}/, '') + (f.key ? ', primary key' : '') + (f.custom ? ', calculated (not supported yet)' : ''), h('code', {}, f.column || ''), !f.key && del('fields', i, f.name, draw)])), !ro && btn('Add field', () => { d.fields.push({ name: 'newField' + d.fields.length, label: 'New field', type: 'Text', isNew: true }); touch('fields'); draw(); }, 'small')),
    sec('Relationships', null, table(['Name', 'Kind', 'Related record type', ''], d.relationships.map((r, i) => [inp(r, 'name', 'relationships', 'Name'), r.type.replace(/_/g, ' ').toLowerCase(), recs.find(x => x.uuid === r.target)?.name || 'Missing record type', del('relationships', i, r.name, draw)]), 'None.'), !ro && btn('Add relationship', () => addRel(), 'small')),
    sec('Views', 'What people see when they open a record. Use rv!record for its data.', d.views.map((v, i) => h('div', { class: 'card-l', style: { marginBottom: '10px' } }, h('div', { class: 'row' }, h('div', { class: 'grow' }, field('Name (expression)', inp(v, 'name', 'views', 'Name'))), h('div', { class: 'grow' }, field('Web address', input(v.url, { readonly: true }))), del('views', i, v.url, draw)), ex(v, 'ui', 'views', 'Interface', 'Empty shows every field'), ex(v, 'visible', 'views', 'Who sees it', 'True shows it'))), !ro && btn('Add view', () => { d.views.push({ name: '"Details"', url: 'view' + Math.random().toString(36).slice(2, 6), ui: '', visible: '' }); touch('views'); draw(); }, 'small')),
    sec('Actions', 'Process models people can start from a record, or from the record list.', d.actions.map((a, i) => h('div', { class: 'card-l', style: { marginBottom: '10px' } }, h('div', { class: 'row' }, h('div', { class: 'grow' }, field('Label', inp(a, 'title', 'actions', 'Label', a.titleIsExpr && a.title ? { readonly: true } : {}))), h('div', { class: 'grow' }, field('Process model', select(pms.map(p => [p.uuid, p.name]).concat(pms.some(p => p.uuid === a.target) ? [] : [[a.target, 'Missing process model']]), a.target, { disabled: ro, onchange: e => { a.target = e.target.value; touch('actions'); } }))), h('span', { class: 'muted' }, a.list ? 'On the list' : 'On a record'), del('actions', i, a.title, draw)), ex(a, 'context', 'actions', 'Values to pass', '{title: rv!record[…]}'), ex(a, 'visible', 'actions', 'Who sees it', 'True shows it'))), !ro && h('div', { class: 'row' }, ['On a record', 'On the list'].map((t, l) => btn('Add action: ' + t.toLowerCase(), () => { if (!pms.length) throw new Error('Create a process model first'); d.actions.push({ title: 'New action', key: 'action' + Math.random().toString(36).slice(2, 7), target: pms[0].uuid, context: '', visible: 'true()', list: !!l }); touch('actions'); draw(); }, 'small')))),
    sec('List and title', 'Leave the list empty to show the first eight fields.', ex2('listExpr', 'listViewTemplateExpr', 'List'), ex2('titleExpr', 'titleExpr', 'Record title'))));
  const ex = (x, k, l, label, hint) => { const e = exprEditor(x[k], { label, hint, readonly: ro, onchange: v => { x[k] = v; touch(l); } }); return h('div', { class: 'f' }, h('div', { class: 'lbl' }, label), e.el); };
  const ex2 = (k, tag, label) => { const e = exprEditor(d[k], { label, readonly: ro, onchange: v => { d[k] = v; (st.change.fields ??= {})[tag] = v; st.touch(); } }); return h('div', { class: 'f' }, h('div', { class: 'lbl' }, label), e.el); };
  const addRel = () => {
    const n = input(), k = select([['MANY_TO_ONE', 'Many of these to one of those'], ['ONE_TO_MANY', 'One of these to many of those'], ['ONE_TO_ONE', 'One to one']], 'MANY_TO_ONE'), t = select(recs.map(r => [r.uuid, r.name]), recs[0]?.uuid), from = select(d.fields.filter(f => f.uuid).map(f => [f.uuid, f.name]), ''), to = h('select', {});
    const load = act(async () => { const x = await api('GET', 'studio/objects/' + enc(t.value)); fill(to, ...x.data.fields.map(f => h('option', { value: f.uuid, selected: f.key }, f.name))); }); t.onchange = load; load();
    dialog('New relationship', [field('Name', n, 'For example customer, or orders'), field('Kind', k), field('Related record type', t), field('Field here', from), field('Matches their field', to)], [['Add', () => { if (!/^[A-Za-z_]\w*$/.test(n.value)) throw new Error('Name it with letters, numbers and _'); d.relationships.push({ name: n.value, type: k.value, target: t.value, from: from.value, to: to.value }); touch('relationships'); draw(); }, 'primary']]); n.focus();
  };
  draw();
}

async function siteEditor(st, body) {
  const { o } = st, d = o.data, all = await objects(), t = all.filter(x => ['interface', 'recordType', 'processModel', 'report'].includes(x.kind)), ro = !st.can;
  const touch = () => { st.extra.lists = { pages: d.pages }; st.touch(); }, move = (i, by) => { const [p] = d.pages.splice(i, 1); d.pages.splice(i + by, 0, p); touch(); draw(); };
  const draw = () => fill(body, pad(h('p', { class: 'row' }, h('span', {}, 'Address: ', link('/suite/sites/' + enc(d.urlStub), '/suite/sites/' + d.urlStub))), h('section', { class: 'block' }, h('h2', {}, 'Pages'), d.pages.map((p, i) => h('div', { class: 'card-l', style: { marginBottom: '10px' } }, p.children?.length ? h('p', {}, `Page group with ${p.children.length} pages. Groups can be shown but not edited yet.`) : [h('div', { class: 'row' }, h('div', { class: 'grow' }, field('Name', input(p.name, { readonly: ro, onchange: e => { p.name = e.target.value; touch(); } }))), h('div', { class: 'grow' }, field('Web address', input(p.url, { readonly: ro || !p.isNew, onchange: e => { p.url = e.target.value; touch(); } }))), h('div', { class: 'grow' }, field('Shows', select(t.map(x => [x.uuid, `${x.name} (${KIND[x.kind].toLowerCase()})`]).concat(t.some(x => x.uuid === p.target) ? [] : [[p.target, 'Missing object']]), p.target, { disabled: ro || !p.isNew, onchange: e => { p.target = e.target.value; p.targetType = t.find(x => x.uuid === p.target).kind; touch(); } })))), h('div', { class: 'f' }, h('div', { class: 'lbl' }, 'Who sees it'), exprEditor(p.visible, { label: 'Visibility', hint: 'True shows it. The page’s object has its own security too', readonly: ro, onchange: v => { p.visible = v; touch(); } }).el)], !ro && h('div', { class: 'row' }, btn('Move up', () => move(i, -1), 'small', { disabled: !i }), btn('Move down', () => move(i, 1), 'small', { disabled: i === d.pages.length - 1 }), btn('Remove', () => { d.pages.splice(i, 1); touch(); draw(); }, 'small danger')))), !ro && btn('Add page', () => { if (!t.length) throw new Error('Create an interface, record type or process model first'); d.pages.push({ name: 'New page', url: 'page-' + (d.pages.length + 1), target: t[0].uuid, targetType: t[0].kind, visible: 'true()', isNew: true }); touch(); draw(); }))));
  draw();
}
export { uid };
