import { term } from './terms.js';
// Editors for everything that isn't an interface or a process model.
import { fill, h, columnHead, api, session, icon, input, select, field, btn, toast, dialog, undoStack, popMenu, splitter, table, listTable, act, pageIcon, PAGE_ICONS, ago, brand, link, stay } from './core.js';
import { KIND, enc, objects, kindIcon, pick, typeName, defaults, valueRows, inputsPanel, testCases, pane, handle, usesBox, securityBox, propertiesBox } from './studio.js';
import { exprEditor, quoted, forgetNames } from './expr.js';
import * as S from './source.js';
import { PARAMS } from './components.js';
import { recordSearch, fieldValue, entryControl } from './render.js';
import { siteFrame } from './run.js';

const pad = (...k) => h('div', { class: 'ed-pad' }, ...k), sec = (t, hint, ...k) => h('section', { class: 'block' }, h('h2', {}, t), hint && h('p', { class: 'muted sub' }, hint), ...k);
const labelled = (l, e, hint) => h('div', { class: 'f' }, h('div', { class: 'lbl' }, l), e, hint && h('small', {}, hint));
const plainEnv = v => v == null ? 'null' : typeof v === 'object' ? JSON.stringify(v, null, 2) : String(v);
/** Tabs inside an editor. `tabs` is [[name, draw]]; draw(box) fills the page. */
function tabbed(tabs, first) { const bar = h('div', { class: 'tabs2', role: 'group' }), box = h('div', {}), show = i => { [...bar.children].forEach((b, k) => b.setAttribute('aria-pressed', String(k === i))); fill(box); tabs[i][1](box); }; fill(bar, tabs.map(([n], i) => h('button', { type: 'button', onclick: () => show(i) }, n))); show(first || 0); return { el: h('div', {}, bar, box), show }; }
/** Undo for editors that keep their work in plain data. Returns `record()`. */
function track(st, get, put) { const u = undoStack(() => JSON.stringify(get()), s => { put(JSON.parse(s)); st.touch(); }, () => st.historyChanged()); st.useHistory(u); return () => u.record(); }

export async function editObject(st, body) {
  const f = { rule: ruleEditor, report: ruleEditor, webApi: webApi, decision: decisionEditor, integration, connectedSystem, constant, recordType, site, translationSet }[st.o.kind];
  return f ? f(st, body) : other(st, body);
}

// ---- Expression rules, reports and Web APIs ----

async function ruleEditor(st, body) {
  const { o } = st, isRule = o.kind === 'rule', tests = isRule ? await defaults(st) : {}; if (!isRule) st.tests = { cases: [] };
  const ed = exprEditor(o.data.definition, { label: 'Expression', readonly: !st.can, height: '100%', vars: () => (o.data.params || []).map(p => ['ri!' + p.name, typeName(p.type)]), onchange: v => { st.change.expression = v; st.touch(); } });
  st.failed = e => ed.problem(e.message, e.at);
  const run = inputs => api('POST', `studio/objects/${enc(o.uuid)}/run`, { change: { expression: ed.value, params: o.data.params || [] }, inputs }), given = () => Object.fromEntries((o.data.params || []).map(p => [p.name, { expr: tests[p.name]?.expr || '', type: p.type }]));
  const out = h('div', { class: 'result' }, h('p', { class: 'muted' }, 'Run it to see the result here.')), rows = h('div', {}), drawRows = () => fill(rows, o.data.params?.length ? valueRows(st, tests) : null);
  const test = async () => { box.show(0); try { const r = await run(given()); ed.note(''); fill(out, h('div', { class: 'row muted' }, h('span', { class: 'up' }, 'Finished'), r.type, `${r.ms.toFixed(1)} ms`), h('pre', { class: 'out' }, typeof r.value === 'object' && r.value !== null ? plainEnv(r.value) : r.value === null ? 'null' : r.text)); } catch (e) { if (e.at) ed.problem(e.message, e.at); fill(out, h('p', { class: 'notice bad' }, e.message)); } };
  const inputs = h('div', {}), drawInputs = () => fill(inputs, inputsPanel(st, { changed: () => { st.change.params = o.data.params.map(p => ({ name: p.name, type: p.type, description: p.description || '' })); st.touch(); drawInputs(); drawRows(); } }));
  const save = () => { const n = input(''); dialog('Save as Test Case', [field('Name', n), h('p', { class: 'muted' }, 'Keeps these inputs. Add what should come out under Test Cases.')], [['Cancel', () => {}], ['Save', async () => { if (!n.value.trim()) throw new Error('Give it a name'); st.tests.cases.push({ name: n.value, default: false, inputs: structuredClone(tests), assert: { kind: 'runs' } }); await api('PUT', `studio/objects/${enc(o.uuid)}/tests`, st.tests); toast('Test case saved'); }, 'primary']]); n.focus(); };
  const box = tabbed([['Ad Hoc Test', b => { drawRows(); fill(b, rows, h('div', { class: 'row test-go' }, isRule && st.can && btn('Save as Test Case', save, 'small'), btn(isRule ? 'Test Rule' : 'Test', test, 'small primary', { title: 'Ctrl+Enter' })), h('h2', {}, 'Test Output'), out); }], ...(isRule ? [['Test Cases', b => fill(b, testCases(st, run, () => structuredClone(tests)))]] : [])]);
  Object.assign(st.keys, { 'ctrl+enter': () => (test(), true), 'alt+enter': () => (test(), true), 'ctrl+i': () => (inputs.querySelector('.add-input')?.click(), true) });
  const mid = h('div', { class: 'pane test-pane' }, box.el), right = h('div', { class: 'pane flush' }, inputs); if (isRule) drawInputs();
  fill(body, h('div', { class: 'panes three' }, h('div', { class: 'stage flat' }, ed.el), handle(mid, 'left', 'test'), splitter(mid, 'ruletest', 'left', 260, 760), mid, isRule && [handle(right, 'left', 'inputs'), splitter(right, 'ruleinputs', 'left', 190, 460), right]));
}
function webApi(st, body) {
  const { o } = st, d = o.data, ed = exprEditor(d.expression, { label: 'Expression', readonly: !st.can, height: '100%', vars: () => ['http!request.body', 'http!request.queryParameters', 'http!request.headers', 'http!request.path', 'http!request.method'].map(x => [x, 'request']), onchange: v => { st.change.expression = v; st.touch(); } }), out = h('div', {});
  st.failed = e => ed.problem(e.message, e.at); const set = (k, v) => { (st.change.fields ??= {})[k] = v; st.touch(); }, q = input('', { placeholder: 'name=value&other=1' }), b = h('textarea', { rows: 4 });
  const send = async () => { if (st.dirty) throw new Error('Save first. Requests use the saved version'); const t = performance.now(), r = await fetch(`/papillon/suite/webapi/${d.path}${q.value ? '?' + q.value : ''}`, { method: d.method, headers: { 'x-csrf': (await import('./core.js')).session.csrf, ...(d.method !== 'GET' && { 'content-type': 'application/json' }) }, body: d.method === 'GET' ? undefined : b.value }), x = await r.text(); let s = x; try { s = JSON.stringify(JSON.parse(x), null, 2); } catch { /* not JSON */ } fill(out, h('div', { class: 'row muted' }, h('span', { class: r.ok ? 'up' : 'down' }, `Status ${r.status}`), h('span', {}, r.headers.get('content-type')), h('span', {}, `${Math.round(performance.now() - t)} ms`)), h('pre', { class: 'out' }, s || 'Empty')); };
  const address = h('code', {}, `/papillon/suite/webapi/${d.path}`);
  const right = h('div', { class: 'pane' }, h('h2', {}, 'Address'), h('p', {}, address), h('p', { class: 'muted' }, 'Other systems sign in with an API key from the admin console.'), field('Method', select(['GET', 'POST', 'PUT', 'PATCH', 'DELETE'], d.method, { disabled: !st.can, onchange: e => { d.method = e.target.value; set('httpMethod', d.method); draw(); } })), field('Web address', input(d.path, { readonly: !st.can, oninput: e => { d.path = e.target.value; address.textContent = `/papillon/suite/webapi/${d.path}`; set('urlAlias', d.path); } })),
    field('Requests per minute', input(d.requestsPerMinute || '', { type: 'number', min: 1, max: 1000000, readonly: !st.can, oninput: e => set('papillonRequestsPerMinute', e.target.value) }), 'Shared across callers and nodes. Leave blank for the system default.'),
    field('Per-caller limit per minute', input(d.callerRequestsPerMinute || '', { type: 'number', min: 1, max: 1000000, readonly: !st.can, oninput: e => set('papillonCallerRequestsPerMinute', e.target.value) }), 'Per username. Leave blank for one quarter of the shared limit, rounded down to at least one.'),
    h('h2', {}, 'Test'), field('Query parameters', q), h('div', { class: 'body-in' }, field('Body', b)), h('div', { class: 'row' }, btn('Send request', send, 'small primary')), out), draw = () => { right.querySelector('.body-in').hidden = d.method === 'GET'; };
  draw(); fill(body, h('div', { class: 'panes' }, h('div', { class: 'stage flat' }, ed.el), splitter(right, 'rule', 'left', 260, 760), right));
}

// ---- Decisions ----

const OPS = [['ANY', 'Any value'], ['EQUALS', 'is'], ['NOT_EQUALS', 'is not'], ['LESS_THAN', '<'], ['LESS_THAN_OR_EQUAL', '≤'], ['GREATER_THAN', '>'], ['GREATER_THAN_OR_EQUAL', '≥'], ['FROM', 'from … to'], ['BETWEEN', 'between'], ['IN', 'is one of'], ['IS_NULL', 'is empty'], ['IS_NOT_NULL', 'isn’t empty']];
const NONE = ['ANY', 'IS_NULL', 'IS_NOT_NULL'], TWO = ['FROM', 'BETWEEN'], D_TYPES = ['Text', 'Integer', 'Decimal', 'Boolean', 'Date', 'DateTime', 'User', 'Group'];
async function decisionEditor(st, body) {
  const { o } = st, ro = !st.can; let t = o.table; const tests = await defaults(st);
  if (!t) return fill(body, pad(h('p', { class: 'notice' }, `${term('designer')} can’t read this decision as a table, so it is shown as its expression.`), exprEditor(o.data.definition, { readonly: true, height: '60vh' }).el));
  const record = track(st, () => t, x => { t = x; st.extra.table = t; draw(); }), touch = again => { st.extra.table = t; st.touch(); record(); if (again) draw(); };
  const D = { string: 'Text', int: 'Integer', double: 'Decimal', boolean: 'Boolean', date: 'Date', dateTime: 'DateTime' }, short = x => D[x] || x, nextId = { rules: Math.max(0, ...t.rules.map(x => x.id)) + 1, inputs: Math.max(-1, ...t.inputs.map(x => x.id)) + 1, outputs: Math.max(-1, ...t.outputs.map(x => x.id)) + 1 };
  /** A cell holds an expression. Simple values are shown and typed without quotes. */
  const cell = (x, k, type, label) => {
    const v = x[k] ?? '', lit = /^"((?:[^"]|"")*)"$/.exec(v), bool = short(type) === 'Boolean' && /^(true|false)?(\(\))?$/i.test(v);
    if (bool) return select([['', 'Choose'], ['true', 'True'], ['false', 'False']], v.replace('()', '').toLowerCase(), { 'aria-label': label, disabled: ro, onchange: e => { x[k] = e.target.value; touch(); } });
    const isText = short(type) === 'Text' && (lit || !v);
    return h('div', { class: 'cell-in' }, input(isText ? (lit?.[1].replace(/""/g, '"') ?? '') : v, { 'aria-label': label, class: isText ? '' : 'code', readonly: ro, placeholder: isText ? 'Text, or = and an expression' : { Integer: '0', Decimal: '0.5', Date: 'today()', User: 'loggedInUser()' }[short(type)] || 'Expression', oninput: e => { const n = e.target.value.trim(); x[k] = !n ? '' : short(type) === 'Text' && !n.startsWith('=') && isText ? `"${n.replace(/"/g, '""')}"` : n.replace(/^=/, '').trim(); touch(false); } }), !isText && !/^-?[\d.]*$/.test(v) && h('span', { class: 'fx-mark', title: 'An expression' }, 'fx'));
  };
  const inCell = (r, i, n) => { let c = r.inputs.find(x => x.input === i.id); if (!c) r.inputs.push(c = { input: i.id, operator: 'ANY', a: { expression: '' }, b: { expression: '' } }); c.a ??= { expression: '' }; c.b ??= { expression: '' }; const lab = `Row ${n + 1}, ${i.name}`; return h('div', { class: 'cond' }, select(OPS, c.operator || 'ANY', { 'aria-label': lab + ', comparison', disabled: ro, onchange: e => { c.operator = e.target.value; if (NONE.includes(c.operator)) c.a.expression = c.b.expression = ''; touch(true); } }), !NONE.includes(c.operator) && cell(c.a, 'expression', c.operator === 'IN' ? '' : i.type, lab), TWO.includes(c.operator) && [h('span', {}, 'to'), cell(c.b, 'expression', i.type, lab + ', end')]); };
  const outCell = (l, x, lab) => { let c = l.find(y => y.output === x.id); if (!c) l.push(c = { output: x.id, expression: '' }); return cell(c, 'expression', x.type, lab); };
  async function column(kind, x) {
    const n = input(x?.name || ''), ty = select(x && !D_TYPES.includes(short(x.type)) ? [...D_TYPES, [x.type, short(x.type)]] : D_TYPES, short(x?.type || 'Text'), {}), many = h('input', { type: 'checkbox', checked: !!x?.list }), l = t[kind];
    dialog(x ? n.value : kind === 'inputs' ? 'New input' : 'New output', [field('Name', n), field('Type', ty), kind === 'outputs' && h('label', { class: 'one' }, many, 'Gives a list')], [...(x && l.length > 1 ? [['Delete', () => { t[kind] = l.filter(y => y !== x); const k = kind === 'inputs' ? 'input' : 'output'; for (const r of t.rules) r[kind] = r[kind].filter(c => c[k] !== x.id); if (kind === 'outputs') t.defaults = t.defaults.filter(c => c.output !== x.id); touch(true); }, 'danger']] : []), ['Cancel', () => {}], ['Done', () => { if (!/^[A-Za-z_]\w*$/.test(n.value)) throw new Error('Use letters, numbers and _'); if (l.some(y => y !== x && y.name.toLowerCase() === n.value.toLowerCase())) throw new Error('That name is taken. Choose another one'); if (x) { if (tests[x.name]) tests[n.value] = tests[x.name]; Object.assign(x, { name: n.value, type: ty.value === short(x.type) ? x.type : ty.value }); if (kind === 'outputs') x.list = many.checked; } else l.push({ id: nextId[kind]++, name: n.value, type: ty.value, extra: '', ...(kind === 'outputs' && { list: many.checked }) }); touch(true); }, 'primary']]); n.focus();
  }
  const rowMenu = (i, at) => popMenu(at, [['plus', 'Insert above', () => { t.rules.splice(i, 0, { id: nextId.rules++, inputs: [], outputs: [] }); touch(true); }], ['copy', 'Duplicate', () => { const copy = structuredClone(t.rules[i]); copy.id = nextId.rules++; t.rules.splice(i, 0, copy); touch(true); }], ['arrow-up', 'Move up', i > 0 && (() => { t.rules.splice(i - 1, 0, ...t.rules.splice(i, 1)); touch(true); })], ['arrow-down', 'Move down', i < t.rules.length - 1 && (() => { t.rules.splice(i + 1, 0, ...t.rules.splice(i, 1)); touch(true); })], null, ['trash', 'Delete', () => { t.rules.splice(i, 1); touch(true); }, { danger: true }]]);
  const POLICY = { UNIQUE: 'At most one row may match', FIRST: 'The first matching row gives the result', RULE_ORDER: 'Every matching row gives a result, in order' }, grid = h('div', {}), out = h('div', {}, h('p', { class: 'muted' }, 'Press Test to see the result here.')), rows = h('div', {}), hint = h('span', { class: 'muted' });
  const policy = select([['UNIQUE', 'Unique'], ['FIRST', 'First'], ['RULE_ORDER', 'Rule order'], ...(POLICY[t.hitPolicy] ? [] : [t.hitPolicy])], t.hitPolicy, { disabled: ro, class: 'slim', 'aria-label': 'When several rows match', onchange: e => { t.hitPolicy = e.target.value; touch(true); } });
  function draw() {
    hint.textContent = POLICY[t.hitPolicy] || ''; policy.value = t.hitPolicy; const head = (k, x, cls) => h('th', { scope: 'col', class: cls }, h('button', { type: 'button', class: 'col-h', disabled: ro, onclick: () => column(k, x) }, h('strong', {}, x.name), h('small', {}, short(x.type) + (x.list ? ' (list)' : '')))), add = (k, l) => h('button', { type: 'button', class: 'icon-btn', title: l, 'aria-label': l, onclick: () => column(k) }, icon('plus'));
    fill(grid, h('div', { class: 'scroll' }, h('table', { class: 'table decision' }, h('thead', {}, h('tr', {}, h('th', {}, h('span', { class: 'sr' }, 'Rule')), h('th', { colspan: t.inputs.length, class: 'in' }, h('span', { class: 'row tight' }, 'Inputs', !ro && add('inputs', 'Add input'))), h('th', { colspan: t.outputs.length, class: 'outp' }, h('span', { class: 'row tight' }, 'Outputs', !ro && add('outputs', 'Add output')))), h('tr', {}, h('th', { class: 'num' }, '#'), t.inputs.map(i => head('inputs', i, 'in')), t.outputs.map(x => head('outputs', x, 'outp')))),
      h('tbody', {}, t.rules.map((r, n) => h('tr', {}, h('td', { class: 'num' }, ro ? n + 1 : h('button', { type: 'button', class: 'row-n', 'aria-label': `Actions for row ${n + 1}`, onclick: e => rowMenu(n, e.currentTarget) }, n + 1, icon('chevron-down'))), t.inputs.map(i => h('td', {}, inCell(r, i, n))), t.outputs.map(x => h('td', { class: 'outp' }, outCell(r.outputs, x, `Row ${n + 1}, ${x.name}`))))), h('tr', { class: 'else' }, h('td', {}), h('td', { colspan: t.inputs.length }, 'Otherwise, when no row matches'), t.outputs.map(x => h('td', { class: 'outp' }, outCell(t.defaults, x, `Otherwise, ${x.name}`))))))), !ro && h('div', { class: 'row', style: { marginTop: '10px' } }, btn('Add row', () => { t.rules.push({ id: nextId.rules++, inputs: [], outputs: [] }); touch(true); }, 'small')));
    o.data.params = t.inputs.map(i => ({ name: i.name, type: i.type })); fill(rows, valueRows(st, tests));
  }
  const run = inputs => api('POST', `studio/objects/${enc(o.uuid)}/run`, { table: t, inputs });
  const test = async () => { box.show(0); try { const r = await run(Object.fromEntries(t.inputs.map(i => [i.name, { expr: tests[i.name]?.expr || '', type: i.type }]))); const v = t.outputs.length === 1 ? { [t.outputs[0].name]: r.value } : r.value; /* One output comes back on its own */ fill(out, h('div', { class: 'row muted' }, h('span', { class: 'up' }, 'Finished'), `${r.ms.toFixed(1)} ms`), Array.isArray(v) || v === null || typeof v !== 'object' ? h('pre', { class: 'out' }, plainEnv(v)) : h('dl', { class: 'kv' }, Object.entries(v).flatMap(([k, x]) => [h('dt', {}, k), h('dd', {}, plainEnv(x))]))); } catch (e) { fill(out, h('p', { class: 'notice bad' }, e.message)); } };
  const box = tabbed([['Test', b => fill(b, rows, out)], ['Test Cases', b => fill(b, testCases(st, run, () => structuredClone(tests)))]]), right = h('div', { class: 'pane' }, box.el);
  st.keys['ctrl+enter'] = () => (test(), true); fill(st.tools, btn('Test', test, 'small', { title: 'Run it (Ctrl+Enter)' }));
  draw(); fill(body, h('div', { class: 'panes' }, h('div', { class: 'stage flat' }, h('div', { class: 'row', style: { marginBottom: '14px' } }, h('strong', {}, 'When several rows match'), policy, hint), grid), splitter(right, 'rule', 'left', 260, 760), right));
}

// ---- Integrations and connected systems ----

/** A value that is plain text or an expression. Returns what to store. */
function textOr(value, label, ro, vars, put, o = {}) {
  let isX = value?.$expr != null; const box = h('div', { class: 'text-or' });
  const draw = () => fill(box, isX ? exprEditor(value?.$expr || '', { label, compact: !o.tall, height: o.tall ? '220px' : null, readonly: ro, vars, onchange: v => { value = { $expr: v }; put(value); } }).el : o.tall ? h('textarea', { rows: 7, 'aria-label': label, class: 'code', readonly: ro, value: value ?? '', oninput: e => { value = e.target.value; put(value); } }) : input(value ?? '', { 'aria-label': label, readonly: ro, placeholder: o.placeholder, oninput: e => { value = e.target.value; put(value); } }), !ro && h('button', { type: 'button', class: 'fx', 'aria-pressed': String(isX), title: isX ? 'Use plain text' : 'Use an expression', 'aria-label': `Use an expression for ${label}`, onclick: () => { isX = !isX; const v = value?.$expr ?? value ?? ''; value = isX ? { $expr: v ? (/^["\w]+!/.test(v) ? v : JSON.stringify(v).replace(/\\"/g, '""')) : '' } : v.replace(/^"((?:[^"]|"")*)"$/, (_, x) => x.replace(/""/g, '"')); put(value); draw(); } }, 'fx'));
  draw(); return box;
}
/** An AI skill: instructions and a prompt for the AI service an administrator set up, and what to answer with. */
async function aiSkill(st, body, tests) {
  const { o } = st, ro = !st.can, d = o.data, cf = d.config || {}, ai = await api('GET', 'studio/ai').catch(() => ({ enabled: false }));
  const c = { instructions: cf.instructions ?? '', prompt: cf.prompt ?? '', documents: cf.documents ?? { $expr: '' }, maxTokens: +cf.maxTokens || 4096, fields: structuredClone(cf.fields || []) };
  const sent = {}, set = (k, v) => { c[k] = v; sent[k] = v; st.extra.config = sent; st.touch(); }, vars = () => (d.params || []).map(p => ['ri!' + p.name, typeName(p.type)]);
  const fieldsBox = h('div', {}), drawFields = () => fill(fieldsBox, table(['Field', 'What it holds', ''], c.fields.map((p, i) => [input(p.name, { 'aria-label': 'Field name', readonly: ro, placeholder: 'category', oninput: e => { p.name = e.target.value; set('fields', c.fields); } }), textOr(p.value, 'What it holds', ro, vars, v => { p.value = v; set('fields', c.fields); }), !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove ${p.name || 'field'}`, onclick: () => { c.fields.splice(i, 1); set('fields', c.fields); drawFields(); } }, icon('times'))]), 'Without fields the answer is plain text.'), !ro && h('div', { style: { marginTop: '8px' } }, btn('Add field', () => { c.fields.push({ name: '', value: '' }); drawFields(); }, 'small')));
  const service = ai.enabled ? h('p', { class: 'muted' }, `Asks ${ai.model} through ${({ anthropic: 'the Anthropic API', bedrock: 'Amazon Bedrock', openai: 'an OpenAI-compatible service', azure: 'Azure OpenAI' })[ai.provider] || ai.provider}. Only what the prompt and instructions contain is sent.`, ai.valid && h('span', { class: 'notice bad' }, ' ', ai.valid))
    : h('p', { class: 'notice' }, ai.sample ? 'This sample runs in your browser, so it can’t call an AI service. An installed Papillon can.' : 'AI is turned off in this environment. An administrator turns it on with the ai.* settings: Anthropic, Amazon Bedrock, or a self-hosted or OpenAI-compatible service.');
  const rows = h('div', {}), out = h('div', {}), inputs = h('div', {}), drawIn = () => { fill(inputs, inputsPanel(st, { changed: () => { st.change.params = d.params.map(p => ({ name: p.name, type: p.type, description: p.description || '' })); st.touch(); drawIn(); } })); fill(rows, valueRows(st, tests)); };
  const test = async () => {
    fill(out, h('p', { class: 'muted', role: 'status' }, 'Asking…'));
    try {
      const r = await api('POST', `studio/objects/${enc(o.uuid)}/run`, { config: sent, change: { params: d.params || [] }, inputs: Object.fromEntries((d.params || []).map(p => [p.name, { expr: tests[p.name]?.expr || '', type: p.type }])) }), v = r.value || {}, res = v.result || {}, pre = x => h('pre', { class: 'out' }, plainEnv(x));
      fill(out, h('div', { class: 'row muted' }, h('span', { class: v.success ? 'up' : 'down' }, v.success ? 'Answered' : 'Failed'), res.model && h('span', {}, res.model), res.inputTokens != null && h('span', {}, `${res.inputTokens} tokens in, ${res.outputTokens} out`), h('span', {}, `${(r.ms / 1000).toFixed(1)} s`)), v.error && h('p', { class: 'notice bad' }, v.error.message || plainEnv(v.error)), v.success && tabbed([...(res.data ? [['Fields', b => fill(b, pre(res.data))]] : []), ['Text', b => fill(b, h('div', { class: 'ai-answer' }, res.text))], ['Whole result', b => fill(b, pre(v))]]).el);
    } catch (e) { fill(out, h('p', { class: 'notice bad' }, e.message)); }
  };
  const right = h('div', { class: 'pane' }, inputs, h('section', { class: 'vars' }, h('h2', {}, 'Try it'), h('p', { class: 'muted' }, 'Sends a real request to the AI service.'), rows, btn('Ask', test, 'small primary', { disabled: ro || !ai.enabled }), out));
  fill(st.tools, btn('Ask', test, 'small', { disabled: ro || !ai.enabled })); drawFields(); drawIn();
  fill(body, h('div', { class: 'panes' }, h('div', { class: 'stage flat' }, h('div', { class: 'form-col' },
    sec('AI service', null, service),
    sec('Instructions', 'What the model should do and how. The same for every request.', textOr(c.instructions, 'Instructions', ro, vars, v => set('instructions', v), { tall: true, placeholder: 'You sort building inspection notes into categories. Be brief.' })),
    sec('Prompt', 'What to ask each time, usually built from the rule inputs.', textOr(c.prompt, 'Prompt', ro, vars, v => set('prompt', v), { tall: true, placeholder: '"Inspection notes: " & ri!notes' })),
    sec('Documents', 'Optional. An expression for the documents to read with the prompt, such as ri!attachments. PDFs and pictures go as they are; Word, OpenDocument and text files as their text. Only documents the person may open are sent.', textOr(c.documents, 'Documents', ro, vars, v => set('documents', v), { placeholder: 'ri!attachments' })),
    sec('Answer', 'Leave the fields empty for a text answer. With fields, the answer is a map with one text value for each.', fieldsBox, field('Most tokens in an answer', input(String(c.maxTokens), { type: 'number', min: 1, max: 128000, readonly: ro, oninput: e => set('maxTokens', Math.round(+e.target.value) || 0) }), 'The administrator’s ai.max-tokens is the upper limit')),
    sec('Using it', null, h('p', { class: 'muted' }, 'Call it like an integration, in a saveInto with onSuccess, in a process’s Call Integration step or in a web API. It never runs just because an interface is shown. Each call is recorded in the audit log with its token counts.'), h('pre', { class: 'out' }, `rule!${o.name}(${(d.params || []).map(p => p.name + ': …').join(', ')})\n→ success, result.text, result.data, error`))
  )), splitter(right, 'rule', 'left', 280, 760), right));
}

async function integration(st, body) {
  const { o } = st, ro = !st.can, d = o.data, sh = d.shared || {}, cf = d.config || {}, all = await objects(), cs = all.filter(x => x.kind === 'connectedSystem'), tests = await defaults(st);
  if (d.type === 'papillon.ai') return aiSkill(st, body, tests);
  if (d.type && d.type !== 'system.http') return other(st, body, `This is a ${d.type.replace(/^system\./, '')} integration. Papillon runs HTTP integrations only, so this one is kept exactly as it was imported.`);
  const c = { connectedSystem: d.connectedSystem || '', url: sh.url ?? '', relativePath: sh.relativePath ?? '', method: cf.method || 'GET', timeout: +cf.timeout || 10, parameters: structuredClone(cf.parameters || []), headers: structuredClone(cf.headers || []), parts: structuredClone(cf.parts || []), contentType: cf.contentType || '', body: cf.body ?? '', automaticallyConvert: cf.automaticallyConvert ?? true, write: !!d.write };
  const sent = {}, set = (k, v) => { c[k] = v; sent[k] = v; st.extra.config = sent; st.touch(); }, vars = () => (d.params || []).map(p => ['ri!' + p.name, typeName(p.type)]);
  const conn = h('div', {}), bodyBox = h('div', {}), odd = cf.body && typeof cf.body === 'object' && cf.body.$expr == null;
  const drawConn = async () => { const x = c.connectedSystem && all.find(y => y.uuid === c.connectedSystem); let base = ''; if (x) try { const s = await api('GET', 'studio/objects/' + enc(x.uuid)); base = s.environment?.baseUrl || s.data.shared?.baseUrl || ''; } catch { /* shown without its address */ } fill(conn, c.connectedSystem ? labelled('Relative path', textOr(c.relativePath, 'Relative path', ro, vars, v => set('relativePath', v), { placeholder: '/orders' }), base && `Added to ${base}`) : labelled('URL', textOr(c.url, 'URL', ro, vars, v => set('url', v), { placeholder: 'https://api.example.com/orders' }))); };
  const types = ['', 'application/json', 'application/xml', 'application/x-www-form-urlencoded', 'text/plain', 'multipart/form-data'];
  if (!types.includes(c.contentType)) types.push(c.contentType);
  const drawBody = () => fill(bodyBox, c.method === 'GET' || c.method === 'HEAD' ? h('p', { class: 'muted' }, c.method + ' requests have no body.')
    : odd ? h('p', { class: 'muted' }, `${term('designer')} preserves this imported body structure but cannot edit it.`)
    : [field('Content type', select(types.map(t => t || ['', 'None']), c.contentType, { disabled: ro, onchange: e => { set('contentType', e.target.value); drawBody(); } })),
      c.contentType === 'multipart/form-data' ? [h('p', { class: 'muted' }, 'Add text or Document parts below. To build the whole request with a!httpFormPart(), leave the rows empty and use the Body expression.'), pairs('parts', 'Part'), textOr(c.body, 'Body', ro, vars, v => set('body', v), { tall: true })]
        : textOr(c.body, 'Body', ro, vars, v => set('body', v), { tall: true })]);
  const pairs = (k, n) => { const box = h('div', {}), draw = () => fill(box, table(['Name', 'Value', ''], c[k].map((p, i) => [input(p.name, { 'aria-label': `${n} name`, readonly: ro, oninput: e => { p.name = e.target.value; set(k, c[k]); } }), textOr(p.value, `${n} value`, ro, vars, v => { p.value = v; set(k, c[k]); }), !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove ${p.name || n}`, onclick: () => { c[k].splice(i, 1); set(k, c[k]); draw(); } }, icon('times'))]), `No ${n.toLowerCase()}s.`), !ro && h('div', { style: { marginTop: '8px' } }, btn(`Add ${n.toLowerCase()}`, () => { c[k].push({ name: '', value: '' }); draw(); }, 'small'))); draw(); return box; };
  const rows = h('div', {}), out = h('div', {}), inputs = h('div', {}), drawIn = () => { fill(inputs, inputsPanel(st, { changed: () => { st.change.params = d.params.map(p => ({ name: p.name, type: p.type, description: p.description || '' })); st.touch(); drawIn(); } })); fill(rows, valueRows(st, tests)); };
  const test = async () => {
    fill(out, h('p', { class: 'muted', role: 'status' }, 'Sending…'));
    try {
      const r = await api('POST', `studio/objects/${enc(o.uuid)}/run`, { config: sent, change: { params: d.params || [] }, inputs: Object.fromEntries((d.params || []).map(p => [p.name, { expr: tests[p.name]?.expr || '', type: p.type }])) }), v = r.value || {}, pre = x => h('pre', { class: 'out' }, plainEnv(x));
      fill(out, h('div', { class: 'row muted' }, h('span', { class: v.success ? 'up' : 'down' }, v.success ? 'Succeeded' : 'Failed'), v.result?.statusCode && h('span', {}, `Status ${v.result.statusCode}`), h('span', {}, `${r.ms.toFixed(0)} ms`)), v.error && h('p', { class: 'notice bad' }, v.error.message || plainEnv(v.error), v.error.detail && h('span', {}, ' ', v.error.detail)), tabbed([['Body', b => fill(b, pre(v.result?.body ?? null))], ['Headers', b => fill(b, pre(v.result?.headers ?? null))], ['Whole result', b => fill(b, pre(v))]]).el);
    } catch (e) { fill(out, h('p', { class: 'notice bad' }, e.message)); }
  };
  const right = h('div', { class: 'pane' }, inputs, h('section', { class: 'vars' }, h('h2', {}, 'Test request'), c.write && h('p', { class: 'muted' }, 'This integration changes data. A test sends a real request.'), rows, btn('Send test request', test, 'small primary', { disabled: ro }), out));
  fill(st.tools, btn('Test request', test, 'small', { disabled: ro })); drawConn(); drawBody(); drawIn();
  fill(body, h('div', { class: 'panes' }, h('div', { class: 'stage flat' }, h('div', { class: 'form-col' },
    sec('Connection', null, field('Connected system', select([['', 'None, use a full address'], ...cs.map(x => [x.uuid, x.name]), ...(c.connectedSystem && !cs.some(x => x.uuid === c.connectedSystem) ? [[c.connectedSystem, 'A connected system that isn’t here']] : [])], c.connectedSystem, { disabled: ro, onchange: e => { set('connectedSystem', e.target.value); drawConn(); } }), 'Holds the address and sign-in, so they aren’t repeated'), conn),
    sec('Request', null, h('div', { class: 'two' }, field('Method', select(['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS', 'TRACE'], c.method, { disabled: ro, onchange: e => { set('method', e.target.value); drawBody(); } })), field('Timeout in seconds', input(String(c.timeout), { type: 'number', min: 1, max: 60, readonly: ro, oninput: e => set('timeout', Math.round(+e.target.value) || 0) }), 'From 1 to 60'))),
    sec('Parameters', 'Added to the end of the address.', pairs('parameters', 'Parameter')), sec('Headers', null, pairs('headers', 'Header')), sec('Body', null, bodyBox),
    sec('Response', null, field('This integration', select([['', 'Reads data'], ['1', 'Changes data']], c.write ? '1' : '', { disabled: ro, onchange: e => set('write', !!e.target.value) }), 'Ones that change data run only when someone saves or submits'), h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: c.automaticallyConvert === true || c.automaticallyConvert === 'true', disabled: ro, onchange: e => set('automaticallyConvert', e.target.checked) }), 'Turn JSON responses into values')))), splitter(right, 'rule', 'left', 280, 760), right));
}
async function connectedSystem(st, body) {
  const { o } = st, ro = !st.can, sh = o.data.shared || {}, env = o.environment || {}, conf = {}, secrets = {};
  if (o.data.type && o.data.type !== 'system.http') return other(st, body, `This is a ${o.data.type} connected system. It is kept as imported, but Papillon can only use HTTP ones.`);
  const set = (k, v) => { conf[k] = v; st.extra.config = conf; st.touch(); }, secret = (k, v) => { secrets[k] = v; st.extra.secrets = secrets; st.touch(); }, box = h('div', {}); let auth = sh.authType?.startsWith('OAuth') ? sh.authType : env.apiKeyValue || sh.authType === 'API Key' ? 'key' : env.password || env.username || sh.authType === 'Basic' ? 'Basic' : 'None'; st.reload = true;
  const hidden = (k, l) => { const e = h('input', { type: 'password', autocomplete: 'new-password', readonly: ro, placeholder: env[k]?.set ? 'Set. Type to replace it' : '', oninput: x => secret(k, x.target.value || null) }); return field(l, e, env[k]?.set ? 'Stored encrypted. It can’t be read back' : 'Stored encrypted in this environment. It isn’t in exports'); };
  const setting = (k, label) => field(label, input(k in secrets ? secrets[k] : env[k] || '', { readonly: ro, oninput: e => secret(k, e.target.value || null) }));
  const draw = () => fill(box, auth.startsWith('OAuth') ? [
    setting('clientId', 'Client ID'), hidden('clientSecret', 'Client secret'),
    field('Client authentication', select([['basic', 'HTTP Basic'], ['post', 'Request body']], secrets.clientAuth || env.clientAuth || 'basic', { disabled: ro, onchange: e => secret('clientAuth', e.target.value) })),
    setting('tokenUrl', 'Token URL'), setting('scope', 'Scopes (space separated)'),
    auth === 'OAuthAuthorizationCode' && [setting('authorizationUrl', 'Authorization URL'),
      h('p', {}, 'Register this redirect URL with your provider ', h('code', {}, location.origin + '/papillon/suite/api/oauth/callback')),
      h('p', {}, 'After saving, open Connected systems in your account menu to authorize access.')],
    h('p', { class: 'muted' }, 'These settings stay in this environment. Re-enter the secret after changing the client ID or endpoint. Changes disconnect existing grants.')
  ] : auth === 'Basic' ? [field('Username', input(env.username || sh.authDetails?.username || '', { autocomplete: 'off', readonly: ro, oninput: e => secret('username', e.target.value || null) })), hidden('password', 'Password')] : auth === 'key' ? [field('Header name', input(env.apiKeyName || sh.authDetails?.apiKeyName || 'Authorization', { readonly: ro, oninput: e => secret('apiKeyName', e.target.value || null) })), hidden('apiKeyValue', 'Key')] : null);
  const users = h('div', {}, 'Loading integrations…'); api('GET', `studio/objects/${enc(o.uuid)}/uses`).then(r => fill(users, table(['Name', 'Type'], r.usedBy.map(x => [h('span', { class: 'nm' }, kindIcon(x.kind), h('a', { href: '/papillon/suite/design/object/' + enc(x.uuid), target: '_blank', rel: 'noopener' }, x.name)), KIND[x.kind]]), 'No integration uses it yet.'))).catch(e => fill(users, h('p', { role: 'status', class: 'muted' }, [403, 404].includes(e.code) ? 'You cannot view dependencies for this object.' : 'Could not load dependencies. Reopen the object to try again.')));
  draw(); fill(body, h('div', { class: 'stage flat alone' }, h('div', { class: 'form-col' }, sec('Connection', null, field('Base URL', input(sh.baseUrl || '', { type: 'url', readonly: ro, oninput: e => set('baseUrl', e.target.value) }), 'Changing to another server clears the stored password and key'), env.baseUrl && h('p', { class: 'notice' }, 'This environment uses ', h('code', {}, env.baseUrl), ' instead. An import customization file set it.')),
    sec('Signing in', null, field('Method', select([['None', 'None'], ['Basic', 'Username and password'], ['key', 'API key in a header'], ['OAuthClientCredentials', 'OAuth 2.0 client credentials'], ['OAuthAuthorizationCode', 'OAuth 2.0 authorization code']], auth, { disabled: ro, onchange: e => { const was = auth; auth = e.target.value; set('authType', auth === 'key' ? 'None' : auth); if (was.startsWith('OAuth') && !auth.startsWith('OAuth')) secret('clientSecret', null); if (was === 'Basic') { secret('username', null); secret('password', null); } if (was === 'key') { secret('apiKeyName', null); secret('apiKeyValue', null); } draw(); } })), box), sec('Integrations', null, users))));
}

// ---- Constants ----

async function constant(st, body) {
  const { o } = st, v = o.data.value, l = o.data.type.endsWith('?list'), all = await objects(), show = x => x == null ? '' : typeof x === 'object' ? x.$dec ?? x.$date ?? x.$dt ?? x.$time ?? x.id ?? '' : String(x), ref = (Array.isArray(v) ? v[0] : v)?.$obj, kind = ref && ref !== 'user' ? ref : { Group: 'group', Document: 'document', Folder: 'folder', ProcessModel: 'processModel', RecordType: 'recordType', ConnectedSystem: 'connectedSystem' }[typeName(o.data.type).replace(' (list)', '')];
  let vals = l ? (Array.isArray(v) ? v : v == null ? [] : [v]).map(show) : [show(v)]; const box = h('div', {}), ro = !st.can, put = () => { const data = people ? vals.map((x, i) => x && types[i] + ':' + x) : vals; st.change.value = l ? data.filter(x => x !== '') : data; st.touch(); }, t = typeName(o.data.type).replace(' (list)', ''), name = u => { const x = all.find(y => y.uuid === u); return x ? h('a', { href: '/papillon/suite/design/object/' + enc(u), target: '_blank', rel: 'noopener' }, x.name) : u || h('span', { class: 'muted' }, 'Nothing chosen'); };
  const people = t === 'UserOrGroup', types = (l ? v || [] : [v]).map(x => x?.$obj || 'user');
  const choose = async i => { const p = await pick('Choose', x => x.kind === (people ? 'group' : kind) || (kind === 'folder' && /older/.test(x.kind)), kind === 'processReport'); if (p) { vals[i] = p.uuid; put(); draw(); } };
  const one = (x, i) => people ? h('div', { class: 'row' },
    select([['user', 'User'], ['group', 'Group']], types[i], { 'aria-label': 'Value type', disabled: ro, onchange: e => { types[i] = e.target.value; vals[i] = ''; put(); draw(); } }),
    types[i] === 'group' ? [name(x), !ro && btn('Choose…', () => choose(i), 'small')] :
      input(x, { 'aria-label': 'Username', readonly: ro, oninput: e => { vals[i] = e.target.value; put(); } })) : kind ? h('div', { class: 'row grow' }, h('span', { class: 'grow' }, name(x)), !ro && btn('Choose…', () => choose(i), 'small')) : t === 'Boolean' ? select([['true', 'True'], ['false', 'False']], String(x).toLowerCase(), { 'aria-label': 'Value', disabled: ro, onchange: e => { vals[i] = e.target.value; put(); } }) : t === 'Text' && !l ? h('textarea', { rows: 4, 'aria-label': 'Value', value: x, readonly: ro, oninput: e => { vals[i] = e.target.value; put(); } }) : input(x, { 'aria-label': l ? `Item ${i + 1}` : 'Value', readonly: ro, type: { Date: 'date', Integer: 'number' }[t] || 'text', step: t === 'Integer' ? 1 : null, oninput: e => { vals[i] = e.target.value; put(); } });
  const draw = () => fill(box, l ? [vals.map((x, i) => h('div', { class: 'row line' }, h('span', { class: 'muted num' }, i + 1), h('div', { class: 'grow' }, one(x, i)), !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove item ${i + 1}`, onclick: () => { vals.splice(i, 1); types.splice(i, 1); put(); draw(); } }, icon('times')))), !vals.length && h('p', { class: 'muted' }, 'The list is empty.'), !ro && btn('Add item', async () => { if (people) { types.push('user'); vals.push(''); } else if (kind) { vals.push(''); await choose(vals.length - 1); vals = vals.filter(Boolean); } else { vals.push(t === 'Boolean' ? 'true' : ''); put(); } draw(); box.querySelector('.line:last-of-type input')?.focus(); }, 'small')] : one(vals[0], 0));
  const reference = h('code', {}, 'cons!' + o.name);
  st.renamed = () => { reference.textContent = 'cons!' + o.name; };
  draw(); fill(body, h('div', { class: 'stage flat alone' }, h('div', { class: 'form-col' }, sec('Value', null, h('dl', { class: 'kv', style: { marginBottom: '16px' } }, h('dt', {}, 'Type'), h('dd', {}, typeName(o.data.type)), h('dt', {}, 'Use it as'), h('dd', {}, reference)), box, o.data.environmentSpecific && h('p', { class: 'notice', style: { marginTop: '16px' } }, 'This value differs between environments. An import customization file can set it.')))));
}

// ---- Record types ----

const F_TYPES = ['Text', 'Integer', 'Decimal', 'Boolean', 'Date', 'DateTime', 'Time', 'User', 'Group', 'Document'], REL = { MANY_TO_ONE: 'Many to one', ONE_TO_MANY: 'One to many', ONE_TO_ONE: 'One to one' };
/** A page with its own list on the left. */
function leftNav(st, body, pages, right) { const nav = h('nav', { class: 'rail in', 'aria-label': 'Parts of this object' }), box = h('div', { class: 'stage flat' }), key = 'pp-part-' + st.o.uuid, show = n => { sessionStorage.setItem(key, n); [...nav.querySelectorAll('button')].forEach(b => b.dataset.n === n ? b.setAttribute('aria-current', 'true') : b.removeAttribute('aria-current')); fill(box); pages.find(p => p[1] === n)[2](box); }; fill(nav, pages.map(p => typeof p === 'string' ? h('h2', {}, p) : h('button', { type: 'button', data: { n: p[1] }, onclick: () => show(p[1]) }, icon(p[0]), h('span', { class: 'grow' }, p[1]), p[3] && h('span', { class: 'count' })))); fill(body, h('div', { class: 'panes' }, nav, box, right)); const first = sessionStorage.getItem(key); show(pages.some(p => typeof p !== 'string' && p[1] === first) ? first : pages.find(p => typeof p !== 'string')[1]); return { show, count: (n, c) => { const e = nav.querySelector(`[data-n="${n}"] .count`); if (e) e.textContent = c; } }; }
async function recordType(st, body) {
  const { o } = st, ro = !st.can, all = await objects(), recs = all.filter(x => x.kind === 'recordType'), pms = all.filter(x => x.kind === 'processModel'); let d = o.data, at = null, boxNow = null;
  const ruleSource = d.sourceType === 'EXPRESSION' || d.source?.startsWith('urn:appian:record:source:expression:');
  const ruleName = ruleSource && (all.find(r => d.source?.endsWith(':' + r.uuid))?.name || d.source);
  d.eventLabels ??= {};
  d.fieldSecurity = (d.fieldSecurity && typeof d.fieldSecurity === 'object' && !Array.isArray(d.fieldSecurity)) ? d.fieldSecurity : {};
  // Existing labels are expressions. A newly entered label is plain text.
  for (const f of d.filters) if (f.label) f.labelExpr = f.label;
  const KEYS = ['headerColor', 'fieldSecurity', 'eventLabels', 'fields', 'relationships', 'views', 'actions', 'filters', 'rowSecurity', 'events'], TAGS = { listExpr: 'listViewTemplateExpr', titleExpr: 'titleExpr', filterExpr: 'defaultFiltersExpr', plural: 'pluralName', urlStub: 'urlStub' };
  const snap = () => Object.fromEntries([...KEYS, ...Object.keys(TAGS)].map(k => [k, d[k]]));
  const record = track(st, snap, x => {
    for (const [k, tag] of Object.entries(TAGS)) if (x[k] !== d[k]) (st.change.fields ??= {})[tag] = x[k] || '';
    for (const k of KEYS) if (JSON.stringify(x[k]) !== JSON.stringify(d[k])) { (st.extra.lists ??= {})[k] = x[k]; st.reload = true; }
    Object.assign(d, x); counts(); redraw();
  });
  const touch = (k, again) => { if (KEYS.includes(k)) { st.extra.lists = { ...st.extra.lists, [k]: d[k] }; st.reload = true; } else (st.change.fields ??= {})[TAGS[k]] = d[k]; st.touch(); counts(); record(); if (again) redraw(); };
  const redraw = () => boxNow && at(boxNow), page = f => b => { boxNow = b; at = f; f(b); }, vars = () => d.fields.map(f => [`rv!record[${quoted(`recordType!${o.name}.fields.${f.name}`)}]`, f.label || f.name]);
  const inp = (x, k, l, t, p = {}) => input(x[k] ?? '', { 'aria-label': t, readonly: ro, oninput: e => { x[k] = e.target.value; touch(l); }, ...p }), ex = (x, k, l, label, p = {}) => labelled(label, exprEditor(x[k], { label, readonly: ro, vars, height: p.height, onchange: v => { x[k] = v; touch(l); } }).el, p.hint);
  const menu = (l, i, n, more = []) => !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Actions for ${n}`, onclick: e => popMenu(e.currentTarget, [...more, ['arrow-up', 'Move up', i > 0 && (() => { d[l].splice(i - 1, 0, ...d[l].splice(i, 1)); touch(l, true); })], ['arrow-down', 'Move down', i < d[l].length - 1 && (() => { d[l].splice(i + 1, 0, ...d[l].splice(i, 1)); touch(l, true); })], null, ['trash', 'Remove', !d[l][i].key && (() => { d[l].splice(i, 1); touch(l, true); }), { danger: true }]]) }, icon('dots'));
  const head = (t, hint, b) => h('div', { class: 'head slim' }, h('div', {}, h('h2', {}, t), hint && h('p', {}, hint)), b);
  const overview = b => {
    const n = h('strong', {}, '…'), deps = h('div', {}, h('p', { class: 'muted' }, 'Loading…')), own = (d.source || d.entity || '?').split('@')[0], keyF = d.fields.find(f => f.key);
    const card = (i, v, l, to) => h('button', { type: 'button', class: 'stat', onclick: () => nav.show(to) }, icon(i), v, h('span', {}, l));
    fill(b, head('Overview', o.description || null), h('div', { class: 'stat-row' }, card('table', n, 'Records', 'Data Preview'), card('list', h('strong', {}, d.fields.length), 'Fields', 'Data Model'), card('link', h('strong', {}, d.relationships.length), 'Relationships', 'Data Model'), card('desktop', h('strong', {}, d.views.length), 'Views', 'Views'), card('bolt', h('strong', {}, d.actions.length), 'Record actions', 'Record Actions')),
      h('div', { class: 'over-grid' }, h('section', { class: 'mon-card' }, h('h3', {}, 'Data Source'), h('dl', {}, h('dt', {}, 'Kind'), h('dd', {}, ruleSource ? 'Expression rule' : 'Database table'), h('dt', {}, ruleSource ? 'Rule' : 'Table'), h('dd', {}, h('code', {}, ruleSource ? ruleName : own)), h('dt', {}, 'Primary key'), h('dd', {}, keyF?.name || 'None'))), h('section', { class: 'mon-card' }, h('h3', {}, 'Object Security'), h('dl', {}, Object.entries(d.roles || {}).filter(([k, v]) => !/^deny/i.test(k) && (v.groups.length || v.users.length || v.all)).map(([k, v]) => [h('dt', {}, k.replace(/^.*_/, '').replace(/^./, c => c.toUpperCase())), h('dd', {}, v.all ? 'Everyone' : [...v.groups.map(g => all.find(x => x.uuid === g)?.name || 'A missing group'), ...v.users].join(', '))])), btn('Manage Security', () => securityBox(o.uuid, st), 'small')), h('section', { class: 'mon-card wide' }, h('h3', {}, 'Dependent Objects'), deps)));
    api('POST', 'studio/test', { expression: `a!queryRecordType(recordType: ${quoted('recordType!' + o.name)}, pagingInfo: a!pagingInfo(1, 1), fetchTotalCount: true).totalCount` }).then(r => { n.textContent = Number(r.value).toLocaleString(); }).catch(() => { n.textContent = 'Unavailable'; n.title = 'Open Data Preview to check the source and your access.'; });
    api('GET', `studio/objects/${enc(o.uuid)}/uses`).then(r => fill(deps, table(['Name', 'Type'], r.usedBy.slice(0, 12).map(x => [h('span', { class: 'nm' }, kindIcon(x.kind), h('a', { href: '/papillon/suite/design/object/' + enc(x.uuid), target: '_blank', rel: 'noopener' }, x.name)), KIND[x.kind] || x.kind]), 'Nothing uses it yet.'), r.usedBy.length > 12 && btn(`See All (${r.usedBy.length})`, () => usesBox([o]), 'small'))).catch(e => fill(deps, h('p', { role: 'status', class: 'muted' }, [403, 404].includes(e.code) ? 'You cannot view dependencies for this object.' : 'Could not load dependencies. Reopen the object to try again.')));
  };
  const secure = b => {
    d.rowSecurity ??= []; const rules = d.rowSecurity, admin = st.o.level === 'admin', lock = ro || !admin, groups = all.filter(x => x.kind === 'group').sort((x, y) => x.name.localeCompare(y.name)), again = () => secure(b);
    const who = r => h('div', { class: 'row wrap' }, h('label', { class: 'one f' }, h('input', { type: 'checkbox', checked: !!r.everyone, disabled: lock, onchange: e => { r.everyone = e.target.checked; touch('rowSecurity', true); } }), 'Everyone'),
      !r.everyone && [(r.groups || []).map((g, i) => h('span', { class: 'chip' }, icon('users'), ' ', groups.find(x => x.uuid === g)?.name || g, !lock && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove ${groups.find(x => x.uuid === g)?.name || g}`, onclick: () => { r.groups.splice(i, 1); touch('rowSecurity', true); } }, icon('times')))),
        !lock && select([['', 'Add a group…'], ...groups.filter(x => !(r.groups || []).includes(x.uuid)).map(x => [x.uuid, x.name])], '', { 'aria-label': 'Add a group', onchange: e => { if (e.target.value) { (r.groups ??= []).push(e.target.value); touch('rowSecurity', true); } } })]);
    const sees = (r, i) => [h('div', { class: 'row line' }, select([['all', 'Every record'], ['some', 'Records that match a filter']], r.expr ? 'some' : 'all', { 'aria-label': `What rule ${i + 1} lets them see`, disabled: lock, onchange: e => { r.expr = e.target.value === 'some' ? `a!queryFilter(\n  field: ${quoted(`recordType!${o.name}.fields.${d.fields.find(f => !f.key && !f.custom)?.name || d.fields[0]?.name}`)},\n  operator: "=",\n  value: loggedInUser()\n)` : ''; touch('rowSecurity', true); } })),
      r.expr && labelled('Filter', exprEditor(r.expr, { label: `Filter of rule ${i + 1}`, readonly: lock, height: 120, onchange: v => { r.expr = v; touch('rowSecurity'); } }).el, 'An a!queryFilter or a!queryLogicalExpression. It’s worked out for each person, so it can use loggedInUser().')];
    fill(b, (rules.length > 0 || d.recordSecurity) && h('p', { class: 'notice' }, 'These rules limit what people see, not what they change. A form or process can write or delete a record its user can’t see, so check who may change a record there.'), ruleSource && h('p', { class: 'notice' }, 'Apply visibility filters in the source rule. Readers who need an additional row filter cannot open this list.'), head('Record-Level Security', 'Which records each person can see. With no rules, everyone who can open the record type sees every record. With rules, people see the records of every rule that applies to them, and nothing else. Administrators see everything.', !lock && btn('New rule', () => { rules.push({ everyone: false, groups: [], expr: '' }); touch('rowSecurity', true); }, 'primary small')),
      d.recordSecurity && !rules.length && h('p', { class: 'notice' }, 'This record type came with Appian rules that Papillon can’t read. To be safe, only administrators see its records until you add rules here.'),
      !admin && h('p', { class: 'muted' }, 'Only people with administrator rights on this record type can change these rules.'),
      rules.length ? rules.map((r, i) => h('section', { class: 'card esc' }, h('div', { class: 'row line' }, h('strong', { class: 'grow' }, `Rule ${i + 1}`), !lock && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove rule ${i + 1}`, onclick: () => { rules.splice(i, 1); touch('rowSecurity', true); } }, icon('trash'))), field('Applies to', who(r)), sees(r, i))) : h('p', { class: 'muted' }, 'No rules.'),
      !ruleSource && fieldSecurity(), h('div', { style: { height: '20px' } }), head('Object Security', 'Who can open, edit and administer the record type itself.', btn('Manage Security', () => securityBox(o.uuid, st), 'small')));
  };
  // Field-level security: a field with groups is seen only by their members and administrators
  let fieldList;
  const fieldSecurity = () => {
    const fs = d.fieldSecurity, lock = ro || st.o.level !== 'admin';
    const groups = all.filter(x => x.kind === 'group').sort((x, y) => x.name.localeCompare(y.name));
    const joins = new Set(d.relationships.flatMap(r => [r.from, r.to]));
    const name = id => groups.find(x => x.uuid === id)?.name || id;
    const controls = f => {
      const cell = h('div', { class: 'row wrap' }), label = f.label || f.name;
      const set = v => {
        if (v.length) fs[f.uuid] = v; else delete fs[f.uuid];
        touch('fieldSecurity');
        draw();
        cell.querySelector('select')?.focus({ preventScroll: true });
      };
      const draw = () => {
        const g = fs[f.uuid] || [];
        fill(cell, !g.length && h('span', { class: 'muted' }, 'Everyone who sees the record'),
          g.map(id => h('span', { class: 'chip' }, icon('users'), ' ', name(id), !lock && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove ${name(id)} from ${label}`, onclick: () => set(g.filter(x => x !== id)) }, icon('x')))),
          !lock && select([['', g.length ? 'Add a group…' : 'Only these groups…'], ...groups.filter(x => !g.includes(x.uuid)).map(x => [x.uuid, x.name])], '', { 'aria-label': `Who sees ${label}`, onchange: e => { if (e.target.value) set([...g, e.target.value]); } }));
      };
      draw();
      return cell;
    };
    const rows = d.fields.filter(f => !f.key && !joins.has(f.uuid)).map(f => [h('span', { class: 'nm' }, f.label || f.name), () => controls(f)]);
    fieldList = listTable(['Field', 'Who sees it'], rows, 'No fields can be hidden.', false, fieldList?.place?.());
    return [h('div', { style: { height: '20px' } }), head('Field-Level Security', 'Hide a field from everyone outside the groups you choose. Lists, record views, filters, sorts, exports and history leave it out for them, and their saves can’t change it. The identifier and fields that join relationships are always shown.'), fieldList];
  };
  const model = b => fill(b, d.recordSecurity && !d.rowSecurity?.length && h('p', { class: 'notice' }, 'This record type came with Appian record-level security rules that Papillon can’t read. To be safe, only administrators see its records until you add rules under Record-Level Security.'), head('Fields', ruleSource ? ['Read-only expression rule ', h('code', {}, ruleName)] : ['Table ', h('code', {}, (d.source || d.entity || '?').split('@')[0]), '. Saving adds missing columns, and never removes any.'], !ro && [!ruleSource && btn('New custom field', () => customField(), 'small'), ' ', btn('New field', addField, 'primary small')]),
    table(['Name', 'Display name', 'Type', 'Column', h('span', { class: 'sr' }, 'Field actions')], d.fields.map((f, i) => [h('span', { class: 'nm' }, f.key && icon('key', 'Primary key'), inp(f, 'name', 'fields', 'Name')), inp(f, 'label', 'fields', 'Display name'), typeName(f.type) + (f.custom ? ', custom' : ''), f.custom ? h('button', { type: 'button', class: 'link', title: f.expr, onclick: () => customField(f) }, 'Worked out from the record') : h('code', {}, f.column || ''), menu('fields', i, f.name, f.custom ? [['pencil', 'Edit expression', () => customField(f)]] : [])])),
    h('div', { style: { marginTop: '32px' } }), head('Relationships', 'Links to other record types, for showing and filtering by their data.', !ro && !ruleSource && btn('New relationship', () => addRel(), 'primary small')), table(['Name', 'Kind', 'Related record type', 'Matches', ''], d.relationships.map((r, i) => [inp(r, 'name', 'relationships', 'Name'), REL[r.type] || r.type, (() => { const t = recs.find(x => x.uuid === r.target); return t ? h('a', { href: '/papillon/suite/design/object/' + enc(t.uuid), target: '_blank', rel: 'noopener' }, t.name) : 'Missing record type'; })(), d.fields.find(f => f.uuid === r.from)?.name || '', menu('relationships', i, r.name)]), 'None yet.'));
  function addField() {
    const l = input(), n = input(), t = select(ruleSource ? F_TYPES : [...F_TYPES, ['lookup', 'Choice list (new record type)']], 'Text');
    const target = input(), values = h('textarea', { rows: 6, placeholder: 'New\nIn progress\nComplete' });
    const look = h('div', { hidden: true }, field('Lookup name', target, 'Name of the new record type'), field('Choices', values, 'One per line. Creates the table, rows, relationship and list filter immediately.'));
    const sync = () => {
      look.hidden = t.value !== 'lookup';
      if (!target.dataset.own) target.value = o.name + ' ' + (l.value.trim() || n.value);
      box.el.querySelector('footer button').hidden = !look.hidden;
    };
    l.oninput = () => {
      if (!n.dataset.own) n.value = l.value.trim().replace(/[^A-Za-z0-9 ]/g, '').split(/\s+/).map((w, i) => i ? w[0]?.toUpperCase() + w.slice(1) : w.toLowerCase()).join('');
      sync();
    };
    n.oninput = () => { n.dataset.own = 1; sync(); };
    target.oninput = () => { target.dataset.own = 1; };
    t.onchange = sync;
    const add = again => () => {
      if (!/^[A-Za-z_]\w*$/.test(n.value)) throw new Error('Start the name with a letter, then use only letters, numbers and _');
      if (d.fields.some(f => f.name.toLowerCase() === n.value.toLowerCase())) throw new Error('That name is taken. Choose another one');
      const spec = { name: n.value, label: l.value || n.value };
      if (t.value === 'lookup') return generate({ lookup: { ...spec, recordType: target.value, values: values.value.split('\n').map(v => v.trim()).filter(Boolean) } });
      d.fields.push({ ...spec, type: t.value, isNew: true }); touch('fields', true);
      if (again) setTimeout(addField);
    };
    const box = dialog('New field', [field('Display name', l), field('Name', n, 'For a choice list this names the relationship. The stored field ends in Id.'), field('Type', t), look],
      [['Add and add another', add(true)], ['Cancel', () => {}], ['Add', add(false), 'primary']]);
    l.focus();
  }
  // A custom record field: worked out from the rest of the record each time one is saved, so lists can show, sort and filter by it
  function customField(f) {
    const at = (k, l = k) => `rv!record[${quoted(`recordType!${o.name}.fields.${k}`)}]`, plain = d.fields.filter(x => !x.custom && x !== f);
    const ofType = re => plain.filter(x => re.test((x.type || '').replace(/^.*\}/, ''))).map(x => [x.name, x.label || x.name]);
    const TPL = {
      '': ['Write your own', 'Text', () => '""'],
      join: ['Join text from fields', 'Text', () => `concat(${ofType(/^(Text|string)$/i).slice(0, 2).map(x => at(x[0])).join(', " ", ') || '""'})`],
      cond: ['A label chosen by conditions', 'Text', () => { const n = ofType(/^(Integer|int|Decimal|double)$/i)[0]; return n ? `if(\n  ${at(n[0])} > 1000,\n  "High",\n  ${at(n[0])} > 100,\n  "Medium",\n  "Low"\n)` : 'if(true, "Yes", "No")'; }],
      days: ['Days between two dates', 'Integer', () => { const ds = ofType(/^(Date|Datetime|DateTime|dateTime)$/i); return ds.length ? `tointeger(${ds[1] ? at(ds[1][0]) : 'today()'} - ${at(ds[0][0])})` : 'tointeger(today() - today())'; }],
    };
    const l = input(f?.label || ''), n = input(f?.name || '', { readonly: !!f }), t = select(F_TYPES.filter(x => !['Document', 'User', 'Group'].includes(x)), f ? typeName(f.type) : 'Text', { disabled: !!f }), kind = select(Object.entries(TPL).map(([k, v]) => [k, v[0]]), '');
    let expr = f?.expr || '""';
    const ed = exprEditor(expr, { label: 'Expression', vars, onchange: v => { expr = v; } });
    kind.onchange = () => { const x = TPL[kind.value]; t.value = x[1]; expr = x[2](); ed.value = expr; };
    l.oninput = () => { if (!f && !n.dataset.own) n.value = l.value.trim().replace(/[^A-Za-z0-9 ]/g, '').split(/\s+/).map((w, i) => i ? w[0]?.toUpperCase() + w.slice(1) : w.toLowerCase()).join(''); }; n.oninput = () => { n.dataset.own = 1; };
    dialog(f ? `Custom field: ${f.name}` : 'New custom field', [h('p', { class: 'muted' }, 'Fields with a direct today() or now() call refresh on read. Use row values and pure functions only. Filtering and sorting require stored fields. Other expressions, including clocks hidden in a rule, update on save.'), !f && field('Start from', kind), h('div', { class: 'two' }, field('Display name', l), field('Name', n, 'Used in expressions')), field('Type', t), labelled('Expression', ed.el, 'Use rv!record[…] for the record’s other fields.')],
      [['Cancel', () => {}], [f ? 'Done' : 'Add', () => {
        if (!expr.trim()) throw new Error('Write the expression');
        if (f) { Object.assign(f, { label: l.value || f.name, expr }); touch('fields', true); return; }
        if (!/^[A-Za-z_]\w*$/.test(n.value)) throw new Error('Start the name with a letter, then use only letters, numbers and _'); if (d.fields.some(x => x.name.toLowerCase() === n.value.toLowerCase())) throw new Error('That name is taken. Choose another one');
        d.fields.push({ name: n.value, label: l.value || n.value, type: t.value, custom: true, expr, isNew: true }); touch('fields', true);
      }, 'primary']], 'big');
    l.focus();
  }
  function addRel() {
    if (d.fields.some(f => f.isNew)) return toast('Save the new fields first', true); const n = input(), k = select([['MANY_TO_ONE', 'Many of these to one of those'], ['ONE_TO_MANY', 'One of these to many of those'], ['ONE_TO_ONE', 'One to one']], 'MANY_TO_ONE'), t = select(recs.map(r => [r.uuid, r.name]), recs[0]?.uuid), from = select(d.fields.filter(f => f.uuid).map(f => [f.uuid, f.name]), ''), to = h('select', {}); let there = [];
    // Guess the matching fields: a foreign key on the "many" side, the primary key on the other
    const guess = () => { const r = recs.find(x => x.uuid === t.value), many = k.value !== 'ONE_TO_MANY', own = k.value === 'ONE_TO_MANY' ? o.name : r?.name, last = (own || '').split(/\W+/).at(-1).toLowerCase(), fk = l => l.find(f => /id$/i.test(f.name) && !f.key && f.name.toLowerCase().includes(last)) || l.find(f => !f.key); const a = many ? fk(d.fields) : d.fields.find(f => f.key), b = many ? there.find(f => f.key) : fk(there); if (a) from.value = a.uuid; fill(to, there.map(f => h('option', { value: f.uuid, selected: f === b }, f.name))); if (!n.dataset.own && r) { const w = r.name.replace(/^[A-Z]{2,4}[ _]/, '').replace(/\W+(.)?/g, (_, c) => (c || '').toUpperCase()); n.value = (w[0] || '').toLowerCase() + w.slice(1) + (many ? '' : 's'); } };
    const problem = h('div', { class: 'error', role: 'alert' });
    const enable = () => {
      to.disabled = !there.length;
      add.disabled = !from.value || !to.value;
    };
    let request = 0;
    const load = async () => {
      const mine = ++request;
      there = []; fill(to); fill(problem); enable();
      try {
        const related = await api('GET', 'studio/objects/' + enc(t.value));
        if (mine !== request) return;
        there = related.data.fields.filter(f => f.uuid);
        guess(); enable();
        if (!there.length || !from.options.length) fill(problem, 'Choose record types with saved fields to match');
      } catch (e) {
        if (mine === request) fill(problem, e.message, ' ', btn('Retry', load, 'small'));
      }
    };
    t.onchange = load; from.onchange = to.onchange = enable; n.oninput = () => { n.dataset.own = 1; };
    const filter = h('input', { type: 'checkbox' }), offer = h('label', { class: 'one f' }, filter, 'Add a user filter');
    k.onchange = () => { guess(); enable(); offer.hidden = k.value !== 'MANY_TO_ONE'; };
    const box = dialog('New relationship', [field('Related record type', t), field('Kind', k), field('Name', n, 'Used in expressions, such as customer or orders'), h('div', { class: 'two' }, field('Field here', from), field('Matches their field', to)), offer, problem], [['Cancel', () => {}], ['Add', () => {
      const name = n.value;
      if (!/^[A-Za-z_]\w*$/.test(name)) throw new Error('Start the name with a letter, then use only letters, numbers and _');
      if (d.relationships.some(r => r.name.toLowerCase() === name.toLowerCase())) throw new Error('That name is taken. Choose another one');
      const r = { name, type: k.value, target: t.value, from: from.value, to: to.value };
      if (filter.checked && r.type === 'MANY_TO_ONE') {
        if (d.filters.some(f => f.name.toLowerCase() === name.toLowerCase())) throw new Error('A filter already uses that name');
        r.uuid = crypto.randomUUID();
        const title = there.find(f => !f.key && !f.custom && typeName(f.type) === 'Text');
        d.filters.push({ name, label: name, multiple: true, field: r.uuid + '/' + (title?.uuid || r.to) });
        st.extra.lists = { ...st.extra.lists, filters: d.filters };
      }
      d.relationships.push(r); touch('relationships', true);
    }, 'primary']]);
    const add = box.el.querySelector('footer .primary');
    load();
  }
  const preview = async b => {
    const out = h('div', {}, h('p', { class: 'muted' }, 'Loading…'));
    let seq = 0;
    const send = request => {
      if (st.dirty) throw new Error('Save changes before adding data.');
      return api('POST', 'studio/objects/' + enc(o.uuid) + '/preview', { version: o.version, ...request });
    };
    const refresh = async result => {
      toast(result.inserted === 1 ? 'Added 1 row' : 'Added ' + result.inserted + ' rows');
      // A failed reload must not invite a second insert.
      try { await load(); } catch (e) { fill(out, h('p', { class: 'notice bad' }, e.message)); }
    };
    const add = async () => {
      const form = await send({ action: 'form' }), controls = new Map();
      const fields = d.fields.filter(f => form.fields.includes(f.name)).map(f => {
        const ty = typeName(f.type), required = form.required.includes(f.name), options = Object.hasOwn(form.choices, f.name) && form.choices[f.name];
        const typed = !options && ['Integer', 'Decimal', 'Date', 'DateTime', 'Time'].includes(ty);
        const paged = form.more?.includes(f.name) && recordSearch(f.label || f.name, options,
          (search, page) => send({ action: 'choices', field: f.name, search, page }));
        const x = paged ? paged.control : options ? select([['', 'Choose…'], ...options.map((v, i) => [String(i), v.label])], '') :
          ty === 'Boolean' ? select([['', 'Choose…'], ['true', 'Yes'], ['false', 'No']], '') :
          input('');
        x.required = required;
        controls.set(f.name, { x, options, paged, typed, ty });
        const group = field(f.label || f.name, x, (options ? 'Related record' : { User: 'Username', Document: 'Document ID', Group: 'Group ID' }[ty] || ty) + (required ? ' · Required' : ''));
        if (typed) {
          entryControl(x, ty);
          x.oninput = () => x.setCustomValidity('');
        }
        if (paged) x.before(paged.bar);
        return group;
      });
      dialog('Add row', fields, [['Cancel', () => {}], ['Add row', async () => {
        const row = Object.create(null);
        for (const [name, { x, options, paged, typed, ty }] of controls) {
          if (typed) {
            let value;
            try { value = fieldValue(ty, x.value); x.setCustomValidity(x.required && !value ? 'Enter a value.' : ''); }
            catch (e) { x.setCustomValidity(e.message); }
            if (!x.reportValidity()) return false;
            if (value) row[name] = value;
            continue;
          }
          if (!x.reportValidity()) return false;
          if (x.value !== '') row[name] = paged ? paged.selected().value : options ? options[+x.value].value : x.value;
        }
        await refresh(await send({ action: 'add', row }));
      }, 'primary']]);
    };
    const sample = () => {
      const count = input('10', { type: 'number', min: 1, max: 100, required: true });
      dialog('Generate sample data', field('Number of rows', count, 'Add 1 to 100 rows to the saved table.'), [['Cancel', () => {}], ['Generate', async () => {
        if (!count.reportValidity()) return false;
        const request = { action: 'sample', count: count.valueAsNumber }, result = await send(request);
        if (result.confirmationRequired) {
          dialog('Add to existing data?', 'This table already contains rows. Append ' + request.count + ' sample rows and keep the existing data?',
            [['Cancel', () => {}], ['Append rows', async () => refresh(await send({ ...request, confirmed: true })), 'primary']]);
        } else await refresh(result);
      }, 'primary']]);
    };
    fill(b, head('Data Preview', 'The first 50 records, as you are allowed to see them. Shows the saved version.',
      h('div', { class: 'row' }, btn('Refresh', () => load(), 'small'), !ro && !ruleSource && [btn('Generate sample data', sample, 'small'), btn('Add row', add, 'primary small')])), out);
    const load = async () => { const n = ++seq, fs = d.fields.filter(f => f.uuid), rt = quoted('recordType!' + o.name); const r = await api('POST', 'studio/test', { expression: `a!localVariables(local!r: a!queryRecordType(recordType: ${rt}, pagingInfo: a!pagingInfo(startIndex: 1, batchSize: 50), fetchTotalCount: true), {n: local!r.totalCount, d: a!forEach(items: local!r.data, expression: {${fs.map((f, i) => `c${i}: touniformstring(fv!item[${quoted(`recordType!${o.name}.fields.${f.name}`)}])`).join(', ')}})})` }); if (n !== seq) return; const rows = [r.value.d ?? []].flat().map(x => fs.map((_, i) => x['c' + i] ?? null)); fill(out, table(fs.map(f => f.label || f.name), rows.map(x => x.map(v => v === null || v === '' ? h('span', { class: 'muted' }, '–') : h('span', { class: 'clip' }, v))), 'There are no records yet.'), h('p', { class: 'muted' }, `${r.value.n} record${r.value.n === 1 ? '' : 's'} in all`)); };
    try { await load(); } catch (e) { fill(out, h('p', { class: 'notice bad' }, e.message)); }
  };
  // Get UUID paths for filters and readable names for expressions from the same picker.
  const targets = new Map();
  const related = async path => {
    const id = path.at(-1).target;
    if (!recs.some(x => x.uuid === id)) return { fields: [], more: [] };
    if (!targets.has(id)) targets.set(id, api('GET', 'studio/objects/' + enc(id)).then(x => x.data).catch(() => {
      targets.delete(id);
      return { fields: [] };
    }));
    return S.relatedOptions(await targets.get(id), path);
  };
  const firstLevel = () => Promise.all(S.relatedOptions(d).more.map(related));
  const relatedFields = async () => (await firstLevel()).flatMap(x => x.fields);
  let expressionMode = false, columnList;
  function listPage(b) {
    const rt = quoted('recordType!' + o.name);
    const ref = f => quoted('recordType!' + o.name + '.' + (f.path || 'fields.' + f.name));
    const own = d.fields.filter(f => f.uuid);
    const initial = own.filter(f => !f.custom).slice(0, 8);
    const template = (fs, data) => `a!gridField(\n  ${data ? 'data: ' + rt + ',\n  ' : ''}columns: {\n${fs.map((f, i) => `    a!gridColumn(\n      label: ${S.quote(f.label || f.name)},\n      sortField: ${ref(f)},\n      value: ${S.columnValue(rt, ref(f), !i)}\n    )`).join(',\n')}\n  }\n)`;
    const empty = !d.listExpr?.trim(), src = empty ? template(initial, false) : d.listExpr;
    const change = text => { d.listExpr = text; touch('listExpr', true); };
    const build = () => {
      const on = new Set(own.slice(0, 6));
      dialog('Columns', h('div', { class: 'opts cols2' }, own.map(x => h('label', {}, h('input', { type: 'checkbox', checked: on.has(x), onchange: e => e.target.checked ? on.add(x) : on.delete(x) }), x.label || x.name))),
        [['Cancel', () => {}], ['Build', () => {
          if (!on.size) throw new Error('Choose at least one column');
          change(template(own.filter(x => on.has(x)), true));
        }, 'primary']]);
    };
    const parsed = S.gridColumns(src);
    const edit = async col => {
      const first = await firstLevel(), fields = [...own, ...first.flatMap(x => x.fields)], args = col?.args || {};
      const more = first.flatMap(x => x.more);
      const binding = S.columnBinding(rt, args.value);
      const expand = async path => {
        const next = await related(path);
        if (!next.fields.length && !next.more.length) return false;
        more.splice(more.indexOf(path), 1, ...next.more);
        fields.push(...next.fields);
        return true;
      };
      // Restore just the two selected paths when reopening a column.
      for (const value of [binding?.field, args.sortField]) {
        const names = [...(value || '').matchAll(/\.relationships\.([^.]+)/g)].map(m => m[1]);
        for (let n = 2; n <= names.length; n++) {
          const path = more.find(p => p.length === n && p.every((r, i) => r.name === names[i]));
          if (path && !await expand(path)) break;
        }
      }
      const used = new Set(parsed.columns.map(c => S.columnBinding(rt, c.args.value)?.field));
      const selected = col ? fields.find(x => ref(x) === binding?.field) : fields.find(x => !used.has(ref(x))) || fields[0];
      const pick = select([]), sort = select([]), browse = select([], '', { 'aria-label': 'More related fields' });
      const options = (value, order) => {
        const choices = fields.map(x => [ref(x), x.label || x.name]);
        const set = (el, values, selected) => {
          fill(el, values.map(([v, l]) => h('option', { value: v }, l)));
          el.value = selected;
        };
        set(pick, [['', 'Custom expression'], ...choices], value);
        if (order && !choices.some(([v]) => v === order)) choices.push([order, 'Custom expression']);
        set(sort, [['', 'No sorting'], ...choices], order);
        set(browse, [['', 'More related fields…'], ...more.map((p, i) => [String(i), p.map(r => r.name).join(' › ')])], '');
        browse.hidden = !more.length;
      };
      const initialField = selected ? ref(selected) : '';
      options(initialField, col ? args.sortField || '' : initialField);
      const label = input(col ? S.literal(args.label) ?? args.label : selected?.label || selected?.name, { readonly: !!args.label && typeof S.literal(args.label) !== 'string' });
      const link = h('input', { type: 'checkbox', checked: binding?.link, disabled: !initialField });
      const editor = exprEditor(args.value || '', { label: 'Column expression', vars: () => fields.map(f => [S.columnValue(rt, ref(f), false), f.label || f.name]) });
      const formula = h('div', { hidden: !!initialField }, labelled('Column expression', editor.el, 'Use fv!row for this record and fv!identifier for its key.'));
      let previous = initialField;
      pick.onchange = () => {
        const f = fields.find(x => ref(x) === pick.value);
        formula.hidden = !!f;
        link.disabled = !f;
        if (!f && previous && !editor.value) editor.value = S.columnValue(rt, previous, link.checked);
        if (sort.value === previous) sort.value = pick.value;
        if (f && !label.readOnly && (!label.value || fields.some(x => ref(x) === previous && label.value === (x.label || x.name)))) label.value = f.label || f.name;
        previous = pick.value;
      };
      browse.onchange = async () => {
        if (!browse.value) return;
        const path = more[Number(browse.value)];
        browse.disabled = true;
        if (!await expand(path)) toast('No readable fields on this relationship', true);
        options(pick.value, sort.value);
        browse.disabled = false;
        pick.focus();
      };
      const style = (name, options) => {
        const v = S.literal(args[name]);
        if (args[name] && !options.includes(v)) return select(['Custom expression'], 'Custom expression', { disabled: true });
        return select(options, v ?? options[0]);
      };
      const align = style('align', PARAMS.gridColumn.align), width = style('width', PARAMS.gridColumn.width);
      dialog(col ? 'Edit column' : 'Add column', [
        field('Label', label), field('Field', pick), browse, formula, h('label', { class: 'one f' }, link, 'Link to record'), field('Sort by', sort),
        h('div', { class: 'two' }, field('Width', width), field('Alignment', align))],
      [['Cancel', () => {}], [col ? 'Done' : 'Add', async () => {
        if (!label.readOnly && !label.value.trim()) throw new Error('Give the column a label');
        const value = pick.value ? S.columnValue(rt, pick.value, link.checked) : editor.value.trim().replace(/^=/, '').trim();
        if (!pick.value && (!col || value !== (args.value || ''))) {
          if (!S.parse(value)[0].items.length || value.startsWith('=')) {
            editor.problem('Enter one column expression');
            return false;
          }
          const before = editor.value;
          const [error] = await api('POST', 'studio/parse', { expressions: [value] });
          if (!pick.isConnected || pick.value || before !== editor.value) return false;
          if (error) { editor.problem(error.message); return false; }
        }
        const updates = {};
        if (!label.readOnly && label.value !== S.literal(args.label)) updates.label = S.quote(label.value);
        if (pick.value ? pick.value !== binding?.field || link.checked !== binding?.link : value !== args.value) updates.value = value;
        if (sort.value !== (args.sortField || '')) updates.sortField = sort.value || null;
        if (!width.disabled && width.value !== (S.literal(args.width) || 'AUTO')) updates.width = S.quote(width.value);
        if (!align.disabled && align.value !== (S.literal(args.align) || 'START')) updates.align = S.quote(align.value);
        if (!Object.keys(updates).length) return;
        if (col) change(S.setArgs(src, col.span, updates));
        else {
          const blank = 'a!gridColumn()';
          change(S.insertInto(src, parsed.grid, 'columns', S.setArgs(blank, [0, blank.length], updates)).src);
        }
      }, 'primary']]);
    };
    const design = () => {
      if (!parsed) return h('p', { class: 'notice' }, 'Use Expression mode for this grid. Design mode needs a!gridField or a!recordGridField with individual a!gridColumn calls and named arguments.');
      const { initialSort } = parsed;
      const sorts = new Map([['', 'Default order']]);
      for (const { args } of parsed.columns) {
        if (!args.sortField || typeof S.literal(args.label) !== 'string') continue;
        for (const ascending of [true, false]) {
          const value = `a!sortInfo(field: ${args.sortField}, ascending: ${ascending})`;
          if (!sorts.has(value)) sorts.set(value, S.literal(args.label) + (ascending ? ' · Ascending' : ' · Descending'));
        }
      }
      if (initialSort && !sorts.has(initialSort)) sorts.set(initialSort, 'Custom sort from expression');
      const order = select([...sorts], initialSort || '', { disabled: ro, 'aria-label': 'Initial sort', onchange: e => change(S.setArg(src, parsed.grid, 'initialSorts', e.target.value || null)) });
      const rows = parsed.columns.map(({ args, span }, i) => {
        const label = S.literal(args.label) ?? args.label ?? 'Column ' + (i + 1), binding = S.columnBinding(rt, args.value);
        const short = f => f?.replace(/^'?recordType![^.]+\./, '').replace(/'$/, '').replaceAll('relationships.', '').replace('fields.', '').replaceAll('.', ' › ');
        const move = by => change(S.move(src, span, by).src);
        return [ro ? label : btn(label, () => edit(parsed.columns[i]), 'small'), [binding?.link && icon('link', 'Link to record'), short(binding?.field) || 'Custom expression'],
          short(args.sortField) || '–', S.literal(args.width) || args.width || 'AUTO', S.literal(args.align) || args.align || 'START',
          !ro && (() => h('div', { class: 'row tight' },
            btn(icon('arrow-up'), () => move(-1), 'small', { 'aria-label': 'Move up ' + label, disabled: !i }),
            btn(icon('arrow-down'), () => move(1), 'small', { 'aria-label': 'Move down ' + label, disabled: i === parsed.columns.length - 1 }),
            btn(icon('trash'), () => change(S.remove(src, span)), 'small', { 'aria-label': 'Remove ' + label, disabled: parsed.columns.length === 1 })))];
      });
      columnList = listTable(['Label', 'Field', 'Sort by', 'Width', 'Alignment', ''], rows, undefined, false, columnList?.place?.());
      return [h('div', { class: 'head slim' }, h('h3', {}, 'Columns'), !ro && btn('Add column', () => edit(), 'primary small')),
        columnList, field('Initial sort', order)];
    };
    const mode = h('div', { class: 'tabs2', role: 'group', 'aria-label': 'List editor' },
      ['Design mode', 'Expression mode'].map((label, i) => h('button', { type: 'button', 'aria-pressed': String(expressionMode === !!i), onclick: () => {
        if (expressionMode !== !!i) { expressionMode = !!i; listPage(b); }
      } }, label)));
    fill(b, head('List', 'What people see when they open this record type.', !expressionMode && !ro && empty && btn('Build a grid from the fields', build, 'small')),
      empty && h('p', { class: 'muted' }, 'The default grid shows the first eight fields until you change a column.'), mode,
      expressionMode ? ex(d, 'listExpr', 'listExpr', 'Grid', { height: '340px', hint: 'An a!gridField. Use fv!row for each record.' }) : design(),
      ex(d, 'filterExpr', 'filterExpr', 'Always filter by', { hint: 'One or more a!queryFilter values. Empty shows every record.' }));
  }
  const generate = async request => {
    if (st.dirty) throw new Error('Save your changes before generating objects.');
    await api('POST', 'studio/objects/' + enc(o.uuid) + '/generate', { app: st.app, version: o.version, ...request });
    forgetNames();
    toast(request.lookup ? 'Choice list created' : request.summary ? 'Summary view generated' : 'Record actions generated');
    await st.again();
  };
  function generateActions() {
    const choices = ['Create', 'Update', 'Delete'].map(name => [name, h('input', { type: 'checkbox', checked: !d.actions.some(a => a.key === name.toLowerCase()) })]);
    dialog('Generate record actions', [h('p', {}, 'Create a form and process model for each selected action. Existing objects are kept. Create and Update are available to application Users and Administrators. Delete is limited to application Administrators and system administrators.'), h('div', { class: 'opts' }, choices.map(([name, box]) => h('label', {}, box, name)))],
      [['Cancel', () => {}], ['Generate', () => {
        const actions = choices.filter(([, box]) => box.checked).map(([name]) => name);
        if (!actions.length) throw new Error('Choose at least one action.');
        return generate({ actions });
      }, 'primary']]);
  }
  const views = b => fill(b, head('Views', 'Pages about one record. Use rv!record for its data.', !ro && h('div', { class: 'row' }, btn('Generate summary view', () => generate({ summary: true }), 'small'), btn('New view', () => viewBox(null), 'primary small'))),
    field('Record header background color', inp(d, 'headerColor', 'headerColor', 'Record header background color', { placeholder: '#384659', maxlength: 7 }), 'Enter #RRGGBB or leave blank for the default.'), table(['Name', 'Web address', 'Interface', 'Who sees it', ''], d.views.map((v, i) => [h('button', { type: 'button', class: 'linkish', onclick: () => viewBox(v) }, v.name.replace(/^="?|^"|"$/g, '') || '(no name)'), h('code', {}, v.url), v.ui ? h('code', { class: 'clip' }, v.ui) : h('span', { class: 'muted' }, 'Every field'), /^(=?true(\(\))?)?$/.test(v.visible.trim()) ? 'Everyone with access' : h('code', { class: 'clip' }, v.visible), menu('views', i, v.name, [['pencil', 'Edit…', () => viewBox(v)]])]), 'None yet.'));
  function viewBox(v) {
    const x = { name: '"Details"', url: 'view' + Math.random().toString(36).slice(2, 6), ui: '', visible: 'true()', ...v }, text = /^"((?:[^"]|"")*)"$/.exec(x.name), n = input(text ? text[1].replace(/""/g, '"') : x.name, { readonly: ro }), ui = exprEditor(x.ui, { label: 'Interface', readonly: ro, vars, height: '200px' }), vis = exprEditor(x.visible, { label: 'Who sees it', readonly: ro, vars });
    const use = async () => { const p = await pick('Choose an interface', y => y.kind === 'interface'); if (!p) return; const ps = (await api('GET', 'studio/objects/' + enc(p.uuid))).data.params || [], key = d.fields.find(f => f.key); ui.value = `rule!${p.name}(${ps.map(q => `${q.name}: ${q.type.includes(o.uuid) ? 'rv!record' : /id$/i.test(q.name) && key ? 'rv!identifier' : 'null'}`).join(', ')})`; };
    dialog(v ? 'View' : 'New view', [field('Name', n, text || !v ? null : 'An expression'), labelled('Interface', ui.el, 'Empty shows every field'), !ro && btn('Use interface…', use, 'small'), h('div', { style: { height: '14px' } }), labelled('Who sees it', vis.el, 'True shows it')], ro ? [] : [['Cancel', () => {}], [v ? 'Done' : 'Add', () => { if (!n.value.trim()) throw new Error('Give it a name'); const y = { ...x, name: text || !v ? `"${n.value.replace(/"/g, '""')}"` : n.value, ui: ui.value, visible: vis.value }; v ? Object.assign(v, y) : d.views.push(y); touch('views', true); }, 'primary']], 'big'); if (!v) n.focus();
  }
  const actions = b => fill(b, head('Record Actions', 'Process models people can start from the record list, or from one record.', !ro && h('div', { class: 'row' }, btn('Generate record actions', generateActions, 'small'), btn('New action', () => actionBox(null), 'primary small'))), [[true, 'On the record list'], [false, 'On one record']].map(([l, t]) => [h('h3', { class: 'menu-h' }, t), table(['Name', 'Process model', 'Who sees it', ''], d.actions.map((a, i) => [a, i]).filter(([a]) => !!a.list === l).map(([a, i]) => [h('button', { type: 'button', class: 'linkish', onclick: () => actionBox(a) }, pageIcon(a.icon), ' ', a.title), pms.find(p => p.uuid === a.target)?.name || 'Missing process model', /^(=?true(\(\))?)?$/.test((a.visible || '').trim()) ? 'Everyone with access' : h('code', { class: 'clip' }, a.visible), menu('actions', i, a.title, [['pencil', 'Edit…', () => actionBox(a)]])]), 'None yet.')]));
  function actionBox(a) {
    if (!a && !pms.length) return toast('Create a process model first', true); const x = { title: '', key: 'action' + Math.random().toString(36).slice(2, 7), target: pms[0]?.uuid, context: '', visible: 'true()', list: false, icon: 'f0e7', description: '', dialogSize: 'MEDIUM', ...a }, n = input(x.title, { readonly: ro || (a && a.titleIsExpr && !!a.title) }), de = input(x.description, { readonly: ro }), w = select([['', 'One record'], ['1', 'The record list']], x.list ? '1' : '', { disabled: !!a || ro }), pm = select(pms.map(p => [p.uuid, p.name]).concat(pms.some(p => p.uuid === x.target) || !x.target ? [] : [[x.target, 'Missing process model']]), x.target, { disabled: ro }), size = select([['SMALL', 'Small'], ['MEDIUM', 'Medium'], ['LARGE', 'Large'], ['FULL', 'Full'], ...(['SMALL', 'MEDIUM', 'LARGE', 'FULL', ''].includes(x.dialogSize) ? [] : [x.dialogSize])], x.dialogSize || 'MEDIUM', { disabled: ro }), cx = exprEditor(x.context, { label: 'Values to pass', readonly: ro, vars, height: '130px' }), vis = exprEditor(x.visible, { label: 'Who sees it', readonly: ro, vars }), ic = iconField(x.icon, ro);
    const fillIn = async () => { const m = (await api('GET', 'studio/objects/' + enc(pm.value))).model, key = d.fields.find(f => f.key); cx.value = `{\n${m.pvs.filter(p => p.parameter).map(p => `  ${p.name}: ${!w.value && p.type.includes(o.uuid) ? 'rv!record' : !w.value && key && /id$/i.test(p.name) ? 'rv!identifier' : 'null'}`).join(',\n')}\n}`; };
    dialog(a ? 'Action' : 'New action', [h('div', { class: 'two' }, field('Name', n), field('Shown on', w)), field('Description', de), h('div', { class: 'two' }, field('Process model', pm), field('Dialog size', size)), field('Icon', ic.el), labelled('Values to pass', cx.el, 'One value for each process variable: {title: "New"}'), !ro && btn('Fill in from the process model', fillIn, 'small'), h('div', { style: { height: '14px' } }), labelled('Who sees it', vis.el, 'True shows it')], ro ? [] : [['Cancel', () => {}], [a ? 'Done' : 'Add', () => { if (!n.value.trim()) throw new Error('Give it a name'); const y = { ...x, title: n.value, description: de.value, target: pm.value, dialogSize: size.value, icon: ic.value, context: cx.value, visible: vis.value, list: !!w.value }; a ? Object.assign(a, y) : d.actions.push(y); touch('actions', true); }, 'primary']], 'big'); if (!a) n.focus();
  }
  // User filters: on a field, offering the values it has, or an expression giving a!recordFilterList
  const plain = l => { const m = /^\s*"((?:[^"]|"")*)"\s*$/.exec(l || ''); return m ? m[1].replace(/""/g, '"') : null; };
  const fieldName = p => { const [a, b] = (p || '').split('/'); if (!b) { const f = d.fields.find(f => f.uuid === a); return f ? f.label || f.name : a; } const r = d.relationships.find(x => x.uuid === a); return (r?.name || a) + ' › ' + b; };
  const filters = b => {
    const body = h('div', {});
    fill(b, body);
    const draw = related => fill(body, head('User Filters', 'Choices above the record list that people use to narrow it.', !ro && btn('New user filter', () => filterBox(null), 'primary small')), table(['Name', 'Shows', 'Choices', ''], d.filters.map((f, i) => [h('button', { type: 'button', class: 'linkish', onclick: () => filterBox(i) }, f.name), plain(f.label) ?? h('code', { class: 'clip' }, f.label || ''), f.expr ? 'From an expression' : `Values of ${related.find(x => x.uuid === f.field)?.label || fieldName(f.field)}${f.multiple ? ', several at once' : ''}`, menu('filters', i, f.name)]), 'None yet. A filter on a field such as Status lets people show only some of the records.'));
    draw([]);
    if (d.filters.some(f => f.field?.includes('/'))) relatedFields().then(draw);
  };
  async function filterBox(i) {
    const f = i == null ? { name: '', field: '', label: '', multiple: false, expr: '' } : d.filters[i], fixed = plain(f.label) == null && !!f.label;
    const n = input(f.name, { readonly: ro }), lb = input(plain(f.label) ?? '', { readonly: ro || fixed, placeholder: 'The same as the name' }), by = select([['field', 'A field: its values are the choices'], ['expr', 'An expression: you list the choices']], f.expr ? 'expr' : 'field', { disabled: ro });
    const own = [...d.fields, ...await relatedFields()].filter(x => x.uuid && !x.custom), fl = select([...own.map(x => [x.uuid, x.label || x.name]), ...(f.field && !own.some(x => x.uuid === f.field) ? [[f.field, fieldName(f.field)]] : [])], f.field || own[0]?.uuid || '', { disabled: ro });
    // The default, as text: "Open" or {"Open", "Pending"} shows as Open, Pending. Other expressions are kept as they are
    const words = x => { const t = (x || '').trim(); if (!t) return ''; const m = /^\{(.*)\}$/s.exec(t), parts = (m ? m[1] : t).split(',').map(p => plain(p)); return parts.every(p => p != null) ? parts.join(', ') : null; };
    const fixedDef = words(f.default) == null, def = input(words(f.default) ?? f.default, { readonly: ro || fixedDef, placeholder: 'Nothing: everything shows' });
    const isDate = () => /^date(time)?$/i.test(String(own.find(x => x.uuid === fl.value)?.type || '').split('}').pop()), dateNote = h('p', { class: 'muted' }, 'Dates are chosen as a range: people pick a first and last day.');
    const many = h('input', { type: 'checkbox', checked: !!f.multiple, disabled: ro }), start = `a!recordFilterList(\n  name: "${(f.name || 'Status').replace(/"/g, '""')}",\n  options: {\n    a!recordFilterListOption(\n      id: 1,\n      name: "Open",\n      filter: a!queryFilter(field: recordType!${o.name}.fields.${own.find(x => !x.key)?.name || 'status'}, operator: "=", value: "Open")\n    )\n  },\n  allowMultipleSelections: true\n)`;
    const ed = exprEditor(f.expr || start, { label: 'Choices', readonly: ro, vars, height: '220px' }), manyBox = h('label', { class: 'one f' }, many, 'People can choose several values'), defBox = field('Chosen at first', def, fixedDef ? 'Set by an expression in the imported filter' : 'A value people see the list filtered by until they choose. Separate several with commas'), onField = h('div', {}, field('Field', fl), dateNote, manyBox, defBox), onExpr = h('div', {}, labelled('Choices', ed.el, 'a!recordFilterList with an a!recordFilterListOption for each choice'));
    const sync = () => { onField.hidden = by.value !== 'field'; onExpr.hidden = by.value !== 'expr'; const dt = isDate(); dateNote.hidden = !dt; manyBox.hidden = defBox.hidden = dt; }; by.onchange = fl.onchange = sync; sync();
    dialog(i == null ? 'New user filter' : 'User filter', [h('div', { class: 'two' }, field('Name', n), field('Label', lb, fixed ? 'Set by an expression in the imported filter' : null)), field('Based on', by), onField, onExpr], ro ? [] : [['Cancel', () => {}], [i == null ? 'Add' : 'Done', () => {
      const name = n.value.trim(); if (!name) throw new Error('Give the filter a name'); if (d.filters.some((x, k) => k !== i && x.name.toLowerCase() === name.toLowerCase())) throw new Error('Another filter has this name');
      const x = { ...(f.uuid && { uuid: f.uuid }), name, ...(fixed ? { labelExpr: f.label } : { label: lb.value.trim() || name }), ...(by.value === 'field' ? { field: fl.value, multiple: many.checked, expr: '', default: isDate() ? '' : fixedDef ? f.default : (() => { const l = def.value.split(',').map(x => x.trim()).filter(Boolean).map(x => `"${x.replace(/"/g, '""')}"`); return l.length > 1 ? `{${l.join(', ')}}` : l[0] || ''; })() } : { expr: ed.value, field: '', multiple: true, default: '' }) };
      if (by.value === 'field' && !x.field) throw new Error('Choose a field'); if (by.value === 'expr' && !x.expr.trim()) throw new Error('Write the expression');
      if (i == null) d.filters.push(x); else d.filters[i] = x; touch('filters', true);
    }, 'primary']]);
  }
  const events = b => ruleSource ? fill(b, head('Record Events', 'Read-only expression rules have no record history.')) : fill(b, h('div', { class: 'form-col' },
    head('Record Events', 'Readers can see who changed the record, when, and the old and new field values. Turning this off hides history and stops logging.'),
    h('label', {}, h('input', { type: 'checkbox', checked: !!d.events, disabled: ro, onchange: e => { d.events = e.target.checked; touch('events', true); } }), 'Track record events'),
    d.events && ['Created', 'Updated'].map(op => field(op + ' label', inp(d.eventLabels, op, 'eventLabels', op + ' label', { maxlength: 120, placeholder: op })))));
  const settings = b => fill(b, h('div', { class: 'form-col' }, head('Names'), field('Plural name', inp(d, 'plural', 'plural', 'Plural name')), ex(d, 'titleExpr', 'titleExpr', 'Record title', { hint: 'Names one record, at the top of its page and in links' })));
  const counts = () => { for (const [n, k] of [['Data Model', 'fields'], ['Views', 'views'], ['Record Actions', 'actions'], ['User Filters', 'filters']]) nav?.count(n, d[k].length); };
  let nav = null; nav = leftNav(st, body, ['Data', ['gauge', 'Overview', page(overview)], ['tree', 'Data Model', page(model), true], ['table', 'Data Preview', page(preview)], 'User Experience', ['list', 'List', page(listPage)], ['search', 'User Filters', page(filters), true], ['desktop', 'Views', page(views), true], ['bolt', 'Record Actions', page(actions), true], ['list', 'Record Events', page(events)], ['tag', 'Title and Names', page(settings)], 'Security', ['shield', 'Security', page(secure)]]); counts();
}

// ---- Sites ----

/** An icon chooser for pages and actions. Read `.value`. */
function iconField(value, ro, put) { const r = { value }, show = h('span', { class: 'icon-show' }), draw = () => fill(show, pageIcon(r.value)); draw(); const b = h('button', { type: 'button', class: 'btn small', disabled: ro, onclick: () => { const out = h('div', { class: 'icons' }, Object.entries(PAGE_ICONS).map(([c, n]) => h('button', { type: 'button', title: n, 'aria-label': n, 'aria-pressed': String(c === r.value), onclick: () => { d.close(); r.value = c; draw(); put?.(c); } }, icon(n), h('span', {}, n)))), d = dialog('Icons', out, [], 'big'); } }, 'Change'); b.id = 'ic' + Math.random().toString(36).slice(2); r.el = h('div', { class: 'row', id: b.id + 'x' }, show, b); r.set = c => { r.value = c; draw(); }; return r; }
function profileField(all, name, ro, change) {
  const options = [['', 'Environment default' + (all.default ? ' (' + all.default + ')' : '')], ...all.profiles.map(p => [p.name, p.name])];
  if (name && !all.profiles.some(p => p.name === name)) options.push([name, name + ' (missing here)']);
  return field('CSS profile', select(options, name || '', { disabled: ro, onchange: e => change(e.target.value) }));
}
async function site(st, body) {
  const profiles = await api('GET', 'studio/css-profiles');
  const { o } = st, ro = !st.can, [all, mine] = await Promise.all([objects(), st.app ? objects(st.app) : []]), own = new Set(mine.map(x => x.uuid)), t = all.filter(x => ['interface', 'recordType', 'processModel', 'report'].includes(x.kind)).sort((a, b) => own.has(b.uuid) - own.has(a.uuid)), docs = all.filter(x => x.kind === 'document'); let d = o.data, dragged = null; const names = { RecordType: 'recordType', ProcessModel: 'processModel', TempoReport: 'report', Interface: 'interface' }, S = d.settings || {}, pics = { logo: d.logo, favicon: d.favicon }, TYPES = { interface: 'Interface', processModel: 'Action', recordType: 'Record List', report: 'Report' };
  const sent = () => { st.extra.lists = { ...st.extra.lists, pages: d.pages }; st.touch(); };
  const record = track(st, () => [d.pages, S, pics], x => { const was = structuredClone(S); d.pages = x[0]; for (const k of Object.keys(S)) if (!(k in x[1])) S[k] = ''; Object.assign(S, x[1]); Object.assign(pics, x[2]); sent(); (st.change.fields ??= {}); for (const k of Object.keys(S)) if (S[k] !== was[k]) st.change.fields[k] = S[k]; st.extra.lists = { ...st.extra.lists, ...pics }; draw(); });
  const touch = () => { sent(); record(); draw(); }, setting = (k, v, refresh = draw) => { if (S[k] === v) return; S[k] = v; (st.change.fields ??= {})[k] = v; st.touch(); record(); refresh?.(); }, isGroup = p => p.group || p.children?.length > 0, flat = (pages = d.pages) => pages.flatMap(p => [p, ...flat(p.children || [])]);
  const preview = pages => pages.flatMap(p => {
    if (!isGroup(p)) return p.hidden ? [] : [{ ...p, children: null }];
    const children = preview(p.children || []);
    return children.length ? [{ ...p, children }] : [];
  });
  const kindOf = p => names[p.targetType] || p.targetType;
  const cards = new WeakMap();
  const move = (p, from, into, at) => {
    if (from !== into && into.length >= 10) return toast('There is room for ten', true);
    if (isGroup(p) && flat([p]).some(g => g.children === into)) return toast('A group cannot contain itself', true);
    const i = from.indexOf(p);
    if (i < 0) return;
    const target = into[at];
    from.splice(i, 1);
    into.splice(at, 0, p);
    if (from !== into) return touch();
    // Within one group the controls, counts and parent stay the same.
    const sibling = cards.get(target), card = cards.get(p);
    if (at < i) sibling.before(card); else sibling.after(card);
    sent(); record(); drawPreview();
  };
  const pageCard = (p, list) => {
    const group = isGroup(p), edit = () => group ? groupBox(p) : pageBox(p);
    const children = p.children ??= [];
    const actions = () => {
      const i = list.indexOf(p);
      return [
        ['pencil', 'Edit…', edit],
        !group && p.target && ['external', 'Open its content', () => window.open('/papillon/suite/design/object/' + enc(p.target), '_blank', 'noopener')],
        null, ['arrow-up', 'Move up', i > 0 && (() => move(p, list, list, i - 1))],
        ['arrow-down', 'Move down', i < list.length - 1 && (() => move(p, list, list, i + 1))],
        list !== d.pages && ['minus', 'Take out of the group', d.pages.length < 10 && (() => move(p, list, d.pages, d.pages.length))],
        ...flat().filter(g => isGroup(g) && g.children !== list && !flat([p]).includes(g)).map(g =>
          ['folder', 'Move into ' + g.name, g.children.length < 10 && (() => move(p, list, g.children, g.children.length))]),
        null, ['trash', 'Remove', () => { list.splice(i, 1); touch(); }, { danger: true }]
      ];
    };
    const card = h('li', { class: group ? 'group-card' : '', draggable: !ro && 'true',
      ondragstart: e => { e.stopPropagation(); dragged = [p, list]; e.dataTransfer.setData('text/plain', p.name); },
      ondragend: () => { dragged = null; },
      ondragover: e => { if (dragged) { e.preventDefault(); e.stopPropagation(); } },
      ondrop: e => { e.preventDefault(); e.stopPropagation(); if (dragged && dragged[0] !== p) move(...dragged, list, list.indexOf(p)); dragged = null; } },
      h('div', { class: 'card-row' }, pageIcon(p.icon),
        h('button', { type: 'button', class: 'grow', onclick: act(edit) }, h('strong', {}, p.name),
          h('small', {}, group ? children.length + ' items' : (p.hidden ? 'Hidden from navigation · ' : '') + (TYPES[kindOf(p)] || 'Page') + ' · ' + (t.find(x => x.uuid === p.target)?.name || 'a missing object'))),
        !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Actions for ' + p.name, onclick: e => popMenu(e.currentTarget, actions()) }, icon('dots'))),
      group && h('ul', { class: 'cards' }, children.map(c => pageCard(c, children)),
        !ro && h('li', { class: 'add' },
          btn('Add page to ' + p.name, () => pageBox(null, children), 'small', { disabled: children.length >= 10 }),
          btn('Add group to ' + p.name, () => groupBox(null, children), 'small', { disabled: children.length >= 10 }))));
    cards.set(p, card);
    return card;
  };
  const address = n => { let u = n.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'page', i = 2; while (flat().some(p => p.url === u)) u = u.replace(/-\d+$/, '') + '-' + i++; return u; };
  const vis = x => labelled('Visibility', exprEditor(x.visible, { label: 'Visibility', readonly: ro, onchange: v => { x.visible = v; } }).el, 'Leave blank to show it to everyone with site access. False or an error hides it from the site and its links. It only tidies navigation: secure what the page shows on the object itself.');
  function pageBox(p, into = d.pages) {
    if (!p && into.length >= 10) throw new Error('There is room for ten'); if (!p && !t.length) throw new Error('Create an interface, record type or process model first');
    const x = p ? structuredClone(p) : { name: '', url: '', target: '', targetType: t.some(y => y.kind === 'interface') ? 'interface' : t[0].kind, visible: 'true()', width: 'WIDE', icon: '', isNew: true }, n = input(x.name, { readonly: ro }), u = input(x.url, { readonly: ro || !x.isNew }), box = h('div', {}); let own = !!p;
    n.oninput = () => { if (!own) u.value = address(n.value); }; u.oninput = () => { own = true; }; const ic = iconField(x.icon || 'f015', ro, c => { x.icon = c; });
    const target = () => { const k = names[x.targetType] || x.targetType, l = t.filter(y => y.kind === k); if (!l.some(y => y.uuid === x.target) && !(p && kindOf(p) === k && x.target === p.target)) x.target = ''; fill(box, l.length || x.target ? field('Content', select([...(x.target ? [] : [['', 'Choose…']]), ...l.map(y => [y.uuid, y.name]), ...(!x.target || l.some(y => y.uuid === x.target) ? [] : [[x.target, 'Missing object']])], x.target, { disabled: ro, onchange: e => { x.target = e.target.value; } })) : h('p', { class: 'notice' }, `There is no ${KIND[k].toLowerCase()} yet. Create one first.`)); }; target();
    dialog(p ? 'Edit Page' : 'Add Page', [h('div', { class: 'two' }, field('Title', n), field('Web Address Identifier', u, x.isNew ? 'Can’t change once saved' : 'Fixed, so bookmarks keep working')), h('div', { class: 'two' }, field('Type', select(Object.entries(TYPES), names[x.targetType] || x.targetType, { disabled: ro, onchange: e => { x.targetType = e.target.value; if (!x.iconOwn && !p) { x.icon = { recordType: 'f0ce', processModel: 'f0e7', report: 'f080', interface: 'f015' }[x.targetType]; ic.set(x.icon); } target(); } })), box), h('div', { class: 'two' }, field('Width', select([['NARROW', 'Narrow'], ['MEDIUM', 'Medium'], ['WIDE', 'Wide'], ['FULL', 'Full'], ...(x.width && !['NARROW', 'MEDIUM', 'WIDE', 'FULL'].includes(x.width) ? [x.width] : [])], x.width || 'WIDE', { disabled: ro, onchange: e => { x.width = e.target.value; } })), field('Icon', ic.el)),
      h('label', { class: 'one f' }, h('input', { type: 'checkbox', disabled: ro, checked: x.hidden, onchange: e => { x.hidden = e.target.checked; } }), 'Hide from navigation'),
      h('small', {}, 'The page still opens at its address when Visibility allows it.'), vis(x)], ro ? [] : [['Cancel', () => {}], [p ? 'OK' : 'Add', () => { if (!n.value.trim()) throw new Error('Give it a title'); if (!x.target) throw new Error('Choose what it shows'); if (!/^[\w-]+$/.test(u.value)) throw new Error('Use letters, numbers and - in the address'); if (flat().some(y => y !== p && y.url === u.value)) throw new Error('Another page has that address'); Object.assign(x, { name: n.value, url: u.value, icon: ic.value }); p ? Object.assign(p, x) : into.push(x); touch(); }, 'primary']], 'mid'); n.focus();
  }
  function groupBox(p, into = d.pages) {
    if (!p && into.length >= 10) throw new Error('There is room for ten'); const x = p ? { name: p.name, icon: p.icon, visible: p.visible } : { name: '', icon: 'f07b', visible: 'true()' }, n = input(x.name, { readonly: ro }), ic = iconField(x.icon, ro);
    dialog(p ? 'Edit Page Group' : 'Add Page Group', [h('p', { class: 'muted' }, 'A heading in the navigation bar that opens a list of up to ten pages or groups.'), h('div', { class: 'two' }, field('Title', n), field('Icon', ic.el)), vis(x)], ro ? [] : [['Cancel', () => {}], [p ? 'OK' : 'Add', () => { if (!n.value.trim()) throw new Error('Give it a title'); Object.assign(x, { name: n.value, icon: ic.value }); p ? Object.assign(p, x) : into.push({ ...x, url: address(n.value), group: true, children: [], isNew: true }); touch(); }, 'primary']], 'mid'); n.focus();
  }
  // ---- Settings ----
  const configure = changes => {
    Object.assign(st.change.fields ??= {}, changes);
    Object.assign(S, changes); st.touch(); record(); draw();
  };
  const expression = (key, label) => {
    const name = key === 'displayName', literal = name && S.isStaticDisplayName !== 'false';
    const initial = literal ? '"' + (S[key] || d.displayName).replaceAll('"', '""') + '"' : S[key];
    const ed = exprEditor(initial, { label, height: 160 }), out = h('p', { role: 'status' });
    dialog(label, [ed.el, out], [['Cancel', () => {}], ['Test', async () => {
      out.textContent = (await api('POST', 'studio/test', { expression: ed.value })).text;
      return false;
    }], ['Apply', () => {
      if (name && !ed.value.trim()) throw new Error('Enter an expression');
      configure({ [key]: ed.value, ...(name && { isStaticDisplayName: 'false', nameExprIsEvaluable: 'true' }) });
    }, 'primary']], 'mid');
  };
  const warnings = h('div', { role: 'status', class: 'branding-errors' });
  const report = errors => fill(warnings, errors?.length > 0 && h('div', { class: 'notice' },
    h('strong', {}, 'Saved branding expressions for your account'), errors.map(e => h('p', {}, e))));
  report(o.brandingErrors);
  const displayName = () => {
    const dynamic = S.isStaticDisplayName === 'false';
    return h('div', {}, field('Display Name', input(S.displayName ?? d.displayName, { readonly: ro || dynamic, oninput: e => setting('displayName', e.target.value, previewName) })),
      !ro && btn('Display name expression', () => expression('displayName', 'Display name expression'), 'small'),
      dynamic && !ro && btn('Use fixed name', () => configure({ displayName: o.name, isStaticDisplayName: 'true' }), 'small'));
  };
  const colourTag = k => k + 'Expr' in S || !(k in S) ? k + 'Expr' : k;
  const schemeFields = ['headerBackgroundColor', 'accentColor', 'pageBackgroundColor'];
  const schemes = [
    ['Ocean', '#153754', '#09679C', '#EFF7FC'],
    ['Grove', '#183B32', '#14664D', '#F0F7F2'],
    ['Plum', '#462749', '#873760', '#FCF3F8'],
    ['Slate', '#293441', '#425873', '#F3F5F7']
  ];
  const schemePicker = () => h('div', { class: 'f' },
    h('div', { class: 'lbl' }, 'Colour scheme'),
    h('div', { class: 'choice', role: 'group', 'aria-label': 'Colour scheme' }, schemes.map(([name, ...colours]) => {
      const values = schemeFields.map((key, i) => {
        const tag = colourTag(key);
        return [tag, tag.endsWith('Expr') ? `"${colours[i]}"` : colours[i]];
      });
      const selected = values.every(([tag, value]) => S[tag]?.toUpperCase() === value);
      return h('button', { type: 'button', disabled: ro, 'aria-pressed': String(selected),
        onclick: () => { if (!selected) configure(Object.fromEntries(values)); } },
        h('span', { style: {display: 'flex', border: '1px solid #c3c4d0', borderRadius: '3px', overflow: 'hidden'} },
          colours.map(backgroundColor => h('span', {style: {width: '14px', height: '14px', backgroundColor}}))), name);
    })), h('small', {}, 'Replaces the header, accent and page background colours, including expressions. You can adjust each colour afterwards.'));
  const colour = (k, l, hint, dflt) => { const tag = colourTag(k), raw = S[tag] || '', m = /#[0-9a-f]{6}/i.exec(raw)?.[0], put = v => setting(tag, v ? (tag.endsWith('Expr') ? `"${v}"` : v) : ''), tx = input(m || raw.replace(/"/g, ''), { 'aria-label': l, readonly: ro, placeholder: dflt, onchange: e => { const v = e.target.value.trim(); if (v && !/^#[0-9a-f]{6}$/i.test(v)) return toast('Write colors like ' + dflt, true); put(v); } }); return field(l, h('div', { class: 'color' }, h('input', { type: 'color', value: m || dflt, 'aria-label': 'Choose ' + l.toLowerCase(), disabled: ro, onchange: e => put(e.target.value) }), tx, !ro && tag.endsWith('Expr') && btn('fx', () => expression(tag, l + ' expression'), 'small', { 'aria-label': 'fx ' + l + ' expression' })), hint); };
  const hexOf = k => /#[0-9a-f]{6}/i.exec(S[k + 'Expr'] || S[k] || '')?.[0], choice = (k, l, opts, now) => h('div', { class: 'f' }, h('div', { class: 'lbl' }, l), h('div', { class: 'choice', role: 'group', 'aria-label': l }, opts.map(([v, n, pic]) => h('button', { type: 'button', disabled: ro, 'aria-pressed': String(v === now), onclick: () => setting(k, v) }, pic, n)))), bool = (k, l, hint, fallback = false) => h('label', { class: 'one f' }, h('input', { type: 'checkbox', checked: S[k] ? S[k] === 'true' : fallback, disabled: ro, onchange: e => setting(k, String(e.target.checked)) }), h('span', {}, l, hint && h('small', { class: 'block-s muted' }, hint)));
  const picture = (k, l) => field(l, select([['', 'Papillon’s own'], ...docs.map(x => [x.uuid, x.name]), ...(pics[k] && !/^SYSTEM_/.test(pics[k]) && !docs.some(x => x.uuid === pics[k]) ? [[pics[k], 'A document that isn’t here']] : [])], /^SYSTEM_/.test(pics[k] || '') ? '' : pics[k] || '', { disabled: ro, onchange: e => { pics[k] = e.target.value || `SYSTEM_CONTENT_SITES_DEFAULT_${k.toUpperCase()}`; st.extra.lists = { ...st.extra.lists, [k]: pics[k] }; st.touch(); record(); draw(); } }), docs.length ? null : 'Upload a picture as a Document to use it here');
  const shapes = (k, l) => choice(k, l, [['SQUARED', 'Squared', h('i', { class: 'shape-s' })], ['SEMI_ROUNDED', 'Semi-rounded', h('i', { class: 'shape-s semi' })], ['ROUNDED', 'Rounded', h('i', { class: 'shape-s full' })]], S[k] || 'SQUARED');
  const left = h('div', { class: 'pane flush site-pane' }), right = h('div', { class: 'stage' }), side = () => S.primaryNavLayoutType === 'SIDEBAR', nav = () => S.navigationBarStyle || 'STYLE1';
  const draw = () => {
    const at = left.scrollTop;
    fill(left, warnings, pane('Configurations', null, displayName(), field('Web Address Identifier', input(S.urlStub ?? d.urlStub, { readonly: ro, oninput: e => setting('urlStub', e.target.value, null) }), 'Follows /suite/sites/. Changing it breaks saved links'), h('label', { class: 'one f' }, h('input', { type: 'checkbox', checked: (S.tasksInSitesVisibility || 'HIDDEN') !== 'HIDDEN', disabled: ro, onchange: e => setting('tasksInSitesVisibility', e.target.checked ? 'EVERYONE' : 'HIDDEN') }), 'Show tasks in the site')),
      pane('Pages', null, h('ul', { class: 'cards' }, d.pages.map(p => pageCard(p, d.pages))), !d.pages.length && h('p', { class: 'muted' }, 'Pages show an interface, a record list, an action or a report.'), !ro && h('div', { class: 'row' }, btn('Add Page', () => pageBox(null), 'small', { disabled: d.pages.length >= 10 }), btn('Add Page Group', () => groupBox(null), 'small', { disabled: d.pages.length >= 10 }))),
      pane('Navigation Bar', null, choice('primaryNavLayoutType', 'Layout', [['TOPBAR', 'Header Bar'], ['SIDEBAR', 'Sidebar']], side() ? 'SIDEBAR' : 'TOPBAR'), !side() && choice('navigationBarStyle', 'Style', [['STYLE1', 'Helium'], ['STYLE2', 'Mercury'], ['STYLE3', 'Oxygen']], nav()), colour('headerBackgroundColor', 'Background Color', null, side() ? '#2A3445' : { STYLE2: '#0F203A', STYLE3: '#343A40' }[nav()] || '#46708C'), colour('selectedTabBackgroundColor', 'Selected Color', 'The page that is open', '#1D659C'), picture('logo', 'Logo'), picture('favicon', 'Browser Icon (favicon)'), bool('showName', 'Show the display name', null, true),
        choice('pageLabelCase', 'Page titles', [['SENTENCE_CASE', 'As written'], ['UPPERCASE', 'Uppercase']], S.pageLabelCase || 'SENTENCE_CASE'),
        bool('showProfile', 'Show profile in account menu', null, true), bool('showSettings', 'Show account settings', 'Language and password', true),
        h('label', { class: 'one f' }, h('input', { type: 'checkbox', disabled: ro, checked: S.tempoLinkVisibility === 'EVERYONE', onchange: e => setting('tempoLinkVisibility', e.target.checked ? 'EVERYONE' : 'HIDDEN') }), 'Link to Home in account menu')),
      pane('Branding', null, profileField(profiles, S.cssProfile, ro, v => setting('cssProfile', v)), schemePicker(), colour('accentColor', 'Accent Color', 'Buttons, links and selections', '#1D659C'), colour('loadingBarColor', 'Loading Bar Color', null, '#1D659C'), colour('pageBackgroundColor', 'Page Background Color', null, '#FFFFFF'), shapes('buttonShape', 'Button Shape'), shapes('inputShape', 'Input Shape'), shapes('dialogShape', 'Dialog Shape'), choice('buttonLabelCase', 'Button Labels', [['SENTENCE_CASE', 'As written'], ['UPPERCASE', 'Uppercase']], S.buttonLabelCase || 'SENTENCE_CASE')));
    left.scrollTop = at;
    drawPreview();
  };
  // A name edit leaves the navigation and its page icons alone.
  const previewName = () => {
    const logo = right.querySelector('.site-logo'), title = logo.querySelector('strong');
    if (title) title.textContent = S.displayName || d.displayName;
    else logo.querySelector('img').alt = S.displayName || d.displayName;
  };
  const drawPreview = () => {
    const style = { cssProfile: profiles.profiles.find(p => p.name === (S.cssProfile || profiles.default)), accentColor: hexOf('accentColor'), headerBackgroundColor: hexOf('headerBackgroundColor'), selectedColor: hexOf('selectedTabBackgroundColor'), layout: S.primaryNavLayoutType, nav: nav(), buttonShape: S.buttonShape, inputShape: S.inputShape, dialogShape: S.dialogShape, buttonCase: S.buttonLabelCase, pageCase: S.pageLabelCase, pageBackground: hexOf('pageBackgroundColor') }, b = brand(style);
    fill(right, h('h2', {}, 'Branding Preview'), h('div', { class: 'brand-box ' + b.cls, inert: true, style: b.vars }, siteFrame({ name: S.isStaticDisplayName === 'false' ? o.name : S.displayName || d.displayName, showName: S.showName !== 'false', logo: pics.logo, pages: preview(d.pages), style, tasks: (S.tasksInSitesVisibility || 'HIDDEN') === 'HIDDEN' ? null : 2 }, { page: flat().find(p => !isGroup(p) && !p.hidden)?.url, href: () => '#', me: h('span', { class: 'avatar' }, 'JD') }, h('div', { class: 'sample canvas' }, h('h2', {}, flat().find(p => !isGroup(p) && !p.hidden)?.name || 'Page'), field('Text', input('Value')), h('div', { class: 'two' }, field('Choice', select(['Option 1', 'Option 2'], 'Option 1')), field('Date', h('input', { type: 'date' }))), h('p', {}, 'Text with ', h('a', { href: '#' }, 'a link'), '.'), h('div', { class: 'row' }, h('span', { class: 'grow' }), btn('Cancel', () => {}), btn('Submit', () => {}, 'primary'))))));
  };
  st.saved = act(async () => {
    for (const p of flat()) delete p.isNew;
    if (S.urlStub) d.urlStub = S.urlStub;
    const saved = await api('GET', 'studio/objects/' + enc(o.uuid));
    if (saved.version === o.version) report(saved.brandingErrors);
  });
  fill(st.tools, btn('Open Site', () => window.open('/papillon/suite/sites/' + enc(d.urlStub), '_blank', 'noopener'))); fill(body, h('div', { class: 'panes' }, left, splitter(left, 'site2', 'right', 300, 620), handle(left, 'right', 'settings'), right)); draw();
}

// ---- Data types ----

const DT_SIMPLE = { string: 'Text', int: 'Integer', long: 'Integer', integer: 'Integer', double: 'Decimal', decimal: 'Decimal', boolean: 'Boolean', date: 'Date', dateTime: 'DateTime', time: 'Time', User: 'User', Group: 'Group', CollaborationDocument: 'Document' };
async function datatype(st, body) {
  const { o } = st, ro = !st.can, others = (await objects()).filter(x => x.kind === 'datatype').sort((a, b) => a.name.localeCompare(b.name));
  const simple = t => { const m = /^\{(http:\/\/www\.w3\.org\/2001\/XMLSchema|http:\/\/www\.appian\.com\/ae\/types\/2009)\}(.+)$/.exec(t || ''); return m && DT_SIMPLE[m[2]] || t; };
  st.reload = true;
  let fields = (o.data.fields || []).map(f => ({ originalName: f.name, name: f.name || '', type: simple(f.type), list: !!f.list, key: !!f.key, column: f.column || undefined }));
  const box = h('div', {}), put = () => { st.extra = { lists: { fields } }; st.touch(); record(); };
  const record = track(st, () => fields, v => { fields = v; st.extra = { lists: { fields } }; draw(); });
  const types = cur => select([...F_TYPES.map(t => [t, t]), ...others.map(x => [x.uuid, x.name + (x.uuid === o.uuid ? ' (this one)' : '')]), ...(F_TYPES.includes(cur) || others.some(x => x.uuid === cur) ? [] : [[cur, typeName(cur)]])], cur, { 'aria-label': 'Type', disabled: ro });
  const move = (i, by) => { const j = i + by; if (j < 0 || j >= fields.length) return; [fields[i], fields[j]] = [fields[j], fields[i]]; put(); draw(); };
  const draw = () => fill(box, h('table', { class: 'grid dt-fields' }, h('thead', {}, h('tr', {}, ['Name', 'Type', 'List', 'Key', ''].map(columnHead))), h('tbody', {}, fields.map((f, i) => h('tr', {},
    h('td', {}, input(f.name, { 'aria-label': `Name of field ${i + 1}`, readonly: ro, spellcheck: false, oninput: e => { f.name = e.target.value.trim(); put(); } })),
    h('td', {}, (() => { const t = types(f.type); t.onchange = () => { f.type = t.value; if (!['Integer', 'Text'].includes(f.type)) f.key = false; put(); draw(); }; return t; })()),
    h('td', {}, h('input', { type: 'checkbox', 'aria-label': `${f.name || 'Field'} is a list`, checked: f.list, disabled: ro, onchange: e => { f.list = e.target.checked; if (f.list) f.key = false; put(); draw(); } })),
    h('td', {}, h('input', { type: 'radio', name: 'dt-key', 'aria-label': `${f.name || 'Field'} is the key`, title: 'The key identifies each item when it is written to a database. An Integer key is numbered for you', checked: f.key, disabled: ro || f.list || !['Integer', 'Text'].includes(f.type), onchange: () => { fields.forEach(g => { g.key = g === f; }); put(); } })),
    h('td', { class: 'acts' }, !ro && [h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Move ${f.name || 'field'} up`, disabled: i === 0, onclick: () => move(i, -1) }, icon('arrow-up')), h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Move ${f.name || 'field'} down`, disabled: i === fields.length - 1, onclick: () => move(i, 1) }, icon('arrow-down')), h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove ${f.name || 'field'}`, disabled: fields.length === 1, onclick: () => { fields.splice(i, 1); put(); draw(); } }, icon('times'))])))),
  ), !ro && btn('Add field', () => { fields.push({ originalName: null, name: '', type: 'Text', list: false, key: false }); put(); draw(); box.querySelector('tbody tr:last-child input')?.focus(); }, 'small'));
  draw();
  fill(body, h('div', { class: 'stage flat alone' }, h('div', { class: 'form-col' }, sec('Fields', ro ? 'You can view this data type. To change it, you need to be able to edit an application it belongs to.' : 'Names start with a letter and have only letters, numbers and _. Changes apply to processes and interfaces as soon as you save.', box),
    sec('Use it', null, h('dl', { class: 'kv' }, h('dt', {}, 'Make one'), h('dd', {}, h('code', {}, `type!${o.name}(${fields.filter(f => !f.key).slice(0, 2).map(f => f.name + ': …').join(', ')})`)), h('dt', {}, 'Namespace'), h('dd', {}, h('code', {}, o.data.namespace || '')), o.data.table && [h('dt', {}, 'Table'), h('dd', {}, h('code', {}, o.data.table))])))));
}

// ---- Data stores: entities, each storing a data type in its own table ----

async function dataStore(st, body) {
  const { o } = st, ro = !st.can, types = (await objects()).filter(x => x.kind === 'datatype').sort((a, b) => a.name.localeCompare(b.name));
  let ents = (o.data.entities || []).map(e => ({ ...e })), saved = new Set(ents.map(e => e.uuid));
  const box = h('div', {}), put = () => { st.extra = { lists: { entities: ents } }; st.touch(); record(); };
  const record = track(st, () => ents, v => { ents = v; st.extra = { lists: { entities: ents } }; draw(); });
  st.reload = true;
  const typeSel = (e, i) => { const t = select([['', 'Choose a data type…'], ...types.map(x => [x.uuid, x.name]), ...(e.type && !types.some(x => x.uuid === e.type) ? [[e.type, typeName(e.type) + ' (missing)']] : [])], e.type || '', { 'aria-label': `Data type of entity ${i + 1}`, disabled: ro }); t.onchange = () => { e.type = t.value; put(); }; return t; };
  // A constant is how expressions and process steps point at an entity
  const constant = async e => {
    const home = st.app ? await stay(api('GET', 'studio/objects/' + enc(st.app))) : null, prefix = home?.data?.prefix || '', n = input(`${prefix ? prefix + '_' : ''}DSE_${e.name}`);
    dialog('Make a constant for ' + e.name, [field('Name', n, 'Letters, numbers and _'), h('p', { class: 'muted' }, 'Expressions and Write to Data Store Entity steps use it to reach this entity.')], [['Cancel', () => {}], ['Make it', async () => {
      const r = await api('POST', 'studio/objects', { kind: 'constant', name: n.value.trim(), app: st.app || '', type: 'DataStoreEntity', value: [`${e.uuid}@${o.uuid}`] });
      toast(`Made cons!${n.value.trim()}`); window.open('/papillon/suite/design/object/' + enc(r.uuid), '_blank', 'noopener');
    }, 'primary']]);
  };
  const draw = () => fill(box, ents.length ? h('table', { class: 'grid dt-fields' }, h('thead', {}, h('tr', {}, ['Entity', 'Data type', ''].map(columnHead))), h('tbody', {}, ents.map((e, i) => h('tr', {},
    h('td', {}, input(e.name || '', { 'aria-label': `Name of entity ${i + 1}`, readonly: ro || saved.has(e.uuid), title: saved.has(e.uuid) ? 'Constants point at entities by ID, but process steps show the name. Make a new entity to rename one' : '', spellcheck: false, oninput: ev => { e.name = ev.target.value.trim(); put(); } })),
    h('td', {}, typeSel(e, i)),
    h('td', { class: 'acts' }, saved.has(e.uuid) && st.can && btn('Make constant', () => constant(e), 'small', { title: 'A constant expressions use to reach this entity' }),
      !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove ${e.name || 'entity'}`, title: 'Remove. Its table and data stay in the database', onclick: () => { ents.splice(i, 1); put(); draw(); } }, icon('trash'))))))) : h('p', { class: 'muted' }, 'No entities yet.'),
    !ro && btn('Add entity', () => { ents.push({ name: '', type: '' }); put(); draw(); box.querySelector('tbody tr:last-child input')?.focus(); }, 'small'));
  draw();
  fill(body, h('div', { class: 'stage flat alone' }, h('div', { class: 'form-col' }, sec('Entities', ro ? 'You can view this data store. To change it, you need editor rights on it.' : 'Each entity keeps one data type in its own database table. Saving publishes the data store: tables are made, and columns added for new fields. Nothing is ever dropped.', box))));
}

// ---- Feeds: news that processes post, which people read under News ----

function feed(st, body) {
  const { o } = st, ro = !st.can, shown = h('input', { type: 'checkbox', checked: o.data.showInCatalog !== false, disabled: ro, onchange: e => { st.change.fields = { ...st.change.fields, showInCatalog: String(e.target.checked) }; st.touch(); } });
  const constant = async () => {
    const home = st.app ? await stay(api('GET', 'studio/objects/' + enc(st.app))) : null, prefix = home?.data?.prefix || '', n = input(`${prefix ? prefix + '_' : ''}${o.name.toUpperCase().replace(/[^A-Z0-9]+/g, '_').replace(/^_|_$/g, '')}_FEED`);
    dialog('Make a constant for ' + o.name, [field('Name', n, 'Letters, numbers and _'), h('p', { class: 'muted' }, 'Post event to feed steps use it as their FeedId.')], [['Cancel', () => {}], ['Make it', async () => {
      const r = await api('POST', 'studio/objects', { kind: 'constant', name: n.value.trim(), app: st.app || '', type: 'TempoFeed', value: [o.uuid] });
      toast(`Made cons!${n.value.trim()}`); window.open('/papillon/suite/design/object/' + enc(r.uuid), '_blank', 'noopener');
    }, 'primary']]);
  };
  fill(body, h('div', { class: 'stage flat alone' }, h('div', { class: 'form-col' },
    sec('Feed', null, h('label', { class: 'one f' }, shown, 'List it under News, so people can choose to see only this feed')),
    sec('Post to it', 'A process posts an entry with the Post event to feed step, and comments with Post comment to feed. Entries can name who sees them; otherwise everyone who can see the feed does.',
      h('div', { class: 'row' }, st.can && btn('Make constant', constant, 'small', { title: 'A constant the steps use to reach this feed' }), h('a', { href: '/papillon/suite/news?feed=' + enc(o.uuid), target: '_blank', rel: 'noopener' }, 'See it under News'))))));
}

// ---- Portals: public pages, run as a service account ----

async function portalEditor(st, body) {
  const { o } = st, ro = !st.can, admin = session.user?.role === 'admin', faces = (await objects()).filter(x => x.kind === 'interface').sort((a, b) => a.name.localeCompare(b.name));
  const profiles = await api('GET', 'studio/css-profiles');
  let p = { cssProfile: o.data.cssProfile || '', uploads: !!o.data.uploads, captchaSite: o.data.captchaSite || "", accentColor: o.data.accentColor, headerBackgroundColor: o.data.headerBackgroundColor, backgroundColor: o.data.backgroundColor, logoUrl: o.data.logoUrl,
    urlStub: o.data.urlStub || '', serviceAccount: o.data.serviceAccount || '', published: !!o.data.published, pages: structuredClone(o.data.pages || []).map(pg => ({ ...pg, originalUrl: pg.url })) };
  const box = h('div', {}), put = () => { st.extra.portal = p; st.touch(); record(); };
  const record = track(st, () => p, v => { p = v; st.extra.portal = p; draw(); });
  st.reload = true;
  const slug = s => s.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');
  const face = (pg, i) => { const t = select([['', 'Choose an interface…'], ...faces.map(x => [x.uuid, x.name])], pg.target || '', { 'aria-label': `Interface of page ${i + 1}`, disabled: ro }); t.onchange = () => { pg.target = t.value; pg.parameters = []; put(); draw(); }; return t; };
  const settings = async pg => {
    const face = await stay(api('GET', 'studio/objects/' + enc(pg.target)));
    const visible = h('input', { type: 'checkbox', checked: !pg.hidden, disabled: ro });
    const full = h('input', { type: 'checkbox', checked: pg.fullWidth, disabled: ro });
    const choices = (face.data.params || []).map(({ name, type }) => {
      const kind = typeName(type), enabled = ['Text', 'Integer', 'Decimal', 'Boolean', 'Date'].includes(kind);
      const check = h('input', { type: 'checkbox', checked: enabled && pg.parameters?.includes(name), disabled: ro || !enabled });
      return { name, check, row: h('label', { class: 'one f' }, check, name + ' (' + kind + ')') };
    });
    dialog(pg.name || 'Page settings', [
      h('label', { class: 'one f' }, visible, 'Show in navigation'),
      h('p', { class: 'muted' }, 'Anyone with the address can still open a page hidden from navigation.'),
      h('label', { class: 'one f' }, full, 'Use full page width'),
      h('h3', {}, 'URL parameters'),
      h('p', {}, 'Visitors can set the selected inputs in the address. Use only values that may be public.'),
      choices.length ? choices.map(c => c.row) : h('p', { class: 'muted' }, 'Add inputs to the interface to use URL parameters.'),
      h('code', {}, '/papillon/suite/portal/' + enc(p.urlStub) + '/' + enc(pg.url) + (choices.length ? '?' + enc(choices[0].name) + '=example' : ''))
    ], ro ? [] : [['Cancel', () => {}], ['Apply', () => {
      pg.parameters = choices.filter(c => c.check.checked).map(c => c.name);
      pg.hidden = !visible.checked; pg.fullWidth = full.checked;
      put(); draw();
    }, 'primary']]);
  };
  const move = (i, by) => { p.pages.splice(i + by, 0, ...p.pages.splice(i, 1)); put(); draw(); };
  const actions = (pg, i) => h('div', { class: 'row' },
    btn('Settings', () => settings(pg), 'small', { disabled: !pg.target, 'aria-label': 'Settings for page ' + (i + 1) }),
    !ro && [-1, 1].map(by => btn(icon(by < 0 ? 'arrow-up' : 'arrow-down'), () => move(i, by), 'icon-btn',
      { disabled: !p.pages[i + by], 'aria-label': 'Move page ' + (i + 1) + (by < 0 ? ' up' : ' down') })),
    !ro && btn(icon('trash'), () => { p.pages.splice(i, 1); put(); draw(); }, 'icon-btn', { 'aria-label': 'Remove ' + (pg.name || 'page') }));
  const appearance = (k, label) => field(label, input(p[k], { readonly: ro, placeholder: k === 'logoUrl' ? 'https://…' : '#46708C',
    oninput: e => { p[k] = e.target.value.trim(); put(); } }));
  const draw = () => fill(box,
    sec('Pages', 'The first page opens at the portal address. Use Settings to choose URL parameters. Use public web images. User pickers and links requiring sign-in are unavailable.',
      p.pages.length ? h('table', { class: 'grid dt-fields portal-pages' }, h('thead', {}, h('tr', {}, ['Name', 'Address', 'Interface', ''].map(columnHead))), h('tbody', {}, p.pages.map((pg, i) => h('tr', {},
        h('td', {}, input(pg.name, { 'aria-label': `Name of page ${i + 1}`, readonly: ro, oninput: e => { const was = slug(pg.name); pg.name = e.target.value; if (!pg.url || pg.url === was) { pg.url = slug(pg.name); e.target.closest('tr').querySelector('.pg-url').value = pg.url; } put(); } })),
        h('td', {}, input(pg.url, { class: 'pg-url', 'aria-label': `Address of page ${i + 1}`, readonly: ro, spellcheck: false, oninput: e => { pg.url = e.target.value.trim(); put(); } })),
        h('td', {}, face(pg, i)),
        h('td', { class: 'acts' }, actions(pg, i)))))) : h('p', { class: 'muted' }, 'No pages yet.'),
      !ro && btn('Add page', () => { p.pages.push({ originalUrl: null, name: '', url: '', target: '' }); put(); draw(); box.querySelector('tbody tr:last-child input')?.focus(); }, 'small')),
    sec('Branding', 'Leave blank to use the defaults. Use a public HTTPS image for the logo.',
      profileField(profiles, p.cssProfile, ro, v => { p.cssProfile = v; put(); }),
      h('div', { class: 'two' }, appearance('logoUrl', 'Logo address'), appearance('accentColor', 'Accent colour'),
        appearance('headerBackgroundColor', 'Header colour'), appearance('backgroundColor', 'Background colour'))),
    sec('Visitor forms', 'Administrators can allow PDF, JPEG and PNG uploads (10 MB each, five per form). Only processes started from the form can read them, unless the file upload field has a target folder: then the service account files them there when the form is submitted.',
      h('label', { class: 'one f' }, h('input', { type: 'checkbox', checked: p.uploads, disabled: ro || !admin, onchange: e => { p.uploads = e.target.checked; put(); } }), 'Allow visitor uploads'),
      field('hCaptcha site key', input(p.captchaSite, { readonly: ro || !admin, oninput: e => { p.captchaSite = e.target.value.trim(); put(); } }), 'Leave blank to turn off the challenge before opening each page.'),
      admin && field('hCaptcha secret', h('input', { type: 'password', autocomplete: 'new-password', readonly: ro, value: st.extra.captchaSecret,
        placeholder: o.environment?.captchaSecret?.set ? 'Set. Type to replace it' : '', oninput: e => { st.extra.captchaSecret = e.target.value; put(); } }), 'Encrypted in this environment. Excluded from packages.')),
    sec('Who visitors act as', admin ? 'Visitors do exactly what this account can: see what it sees, save what it saves. Use a basic user made for this portal, with only the rights it needs.' : 'Only an administrator chooses the service account, because visitors act as it.',
      field('Service account', input(p.serviceAccount, { readonly: ro || !admin, placeholder: 'A username', spellcheck: false, oninput: e => { p.serviceAccount = e.target.value.trim(); put(); } }))),
    sec('Publishing', null,
      h('label', { class: 'one f' }, h('input', { type: 'checkbox', checked: p.published, disabled: ro || (!admin && !p.published), onchange: e => { p.published = e.target.checked; put(); } }), 'Published: anyone with the address can open it'),
      !admin && !p.published && h('p', { class: 'muted' }, 'Ask an administrator to publish it.'),
      o.data.published && h('p', {}, h('a', { href: `/papillon/suite/portal/${enc(o.data.urlStub)}`, target: '_blank', rel: 'noopener' }, `Open /suite/portal/${o.data.urlStub}`))));
  draw();
  fill(body, h('div', { class: 'stage flat alone' }, h('div', { class: 'form-col' }, box)));
}

// ---- Process reports: tasks, with a column per expression, read with a!queryProcessAnalytics ----

function processReport(st, body) {
  const { o } = st, ro = !st.can; let rep = { dates: { ...o.data.dates }, processes: !!o.data.processes, filters: structuredClone(o.data.filters || []), columns: structuredClone(o.data.columns || []), openOnly: o.data.openOnly !== false };
  const put = () => { st.extra = { report: rep }; st.touch(); record(); }, record = track(st, () => rep, v => { rep = v; st.extra = { report: rep }; draw(); });
  st.reload = true;
  const VARS = [['tp!name', 'Task name'], ['tp!id', 'Task ID'], ['tp!status', 'Status: 0 assigned, 1 accepted, 2 completed'], ['tp!assignees', 'Assigned to'], ['tp!owner', 'Accepted by'], ['tp!starttime', 'Received'], ['tp!deadline', 'Due'], ['tp!completedtime', 'Completed'], ['pp!status', 'Process status'], ['pp!endtime', 'Process ended'], ['pp!name', 'Process name'], ['pp!id', 'Process ID'], ['pp!initiator', 'Started by'], ['pp!starttime', 'Process started'], ['pv!…', 'A process variable']];
  const box = h('div', {}), out = h('div', {});
  const preview = act(async () => { fill(out, h('p', { class: 'muted' }, 'Loading…')); if (st.dirty) { fill(out, h('p', { class: 'muted' }, 'Save to preview the report.')); return; } const r = await api('POST', 'studio/test', { expression: `a!queryProcessAnalytics(report: "${o.uuid}", query: a!query(pagingInfo: a!pagingInfo(1, 10)))` }); const v = r.value || {}, cols = rep.columns; fill(out, (v.data || []).length ? table(cols.map(c => c.name), v.data.map(row => cols.map(c => { const x = row['c' + c.id]; return x == null ? '' : typeof x === 'object' ? JSON.stringify(x) : String(x); }))) : h('p', { class: 'muted' }, 'No matching rows.')); });
  const constant = async () => {
    const home = st.app ? await stay(api('GET', 'studio/objects/' + enc(st.app))) : null, prefix = home?.data?.prefix || '', n = input(`${prefix ? prefix + '_' : ''}${o.name.toUpperCase().replace(/[^A-Z0-9]+/g, '_').replace(/^_|_$/g, '')}_REPORT`);
    dialog('Make a constant for ' + o.name, [field('Name', n, 'Letters, numbers and _'), h('p', { class: 'muted' }, 'Interfaces pass it to a!queryProcessAnalytics as the report.')], [['Cancel', () => {}], ['Make it', async () => {
      const r = await api('POST', 'studio/objects', { kind: 'constant', name: n.value.trim(), app: st.app || '', type: 'ProcessReport', value: [o.uuid] });
      toast(`Made cons!${n.value.trim()}`); window.open('/papillon/suite/design/object/' + enc(r.uuid), '_blank', 'noopener');
    }, 'primary']]);
  };
  const draw = () => fill(box,
    sec('Report on', null, select([['tasks', 'Tasks'], ['processes', 'Processes']], rep.processes ? 'processes' : 'tasks', {
      'aria-label': 'Report on', disabled: ro, onchange: e => {
        rep.processes = e.target.value === 'processes';
        if (rep.processes && rep.columns.map(c => c.expr).join() === 'tp!name,pp!name,tp!starttime,tp!deadline,tp!id' && !rep.filters.length) {
          rep.columns = [['Process', 'pp!name'], ['Started by', 'pp!initiator'], ['Started', 'pp!starttime'], ['Status', 'pp!status'], ['Process ID', 'pp!id']].map(([name, expr], id) => ({id, name, expr}));
        }
        put(); draw();
      }
    }), h('label', { class: 'one f' }, h('input', { type: 'checkbox', checked: rep.openOnly, disabled: ro, onchange: e => { rep.openOnly = e.target.checked; put(); draw(); } }), rep.processes ? 'Only active and paused processes' : 'Only tasks still open'),
    h('p', { class: 'muted' }, rep.processes ? 'People see processes they started. Administrators see all. Replace any task columns (tp!) with process columns.' : 'By default each person sees their own tasks and shared group tasks. In a!queryProcessAnalytics supervisors can use contextUsers for direct reports and contextGroups for their groups. Administrators can select any team.')),
    sec('Columns', ['Read as c0, c1 and so on by their number. Use ', VARS.filter(([k]) => !rep.processes || !k.startsWith('tp!')).map(([k, l], i) => [i ? ', ' : '', h('code', { title: l }, k)]), '.'],
      table(['Number', 'Name', 'Expression', ''], rep.columns.map((c, i) => [h('code', {}, 'c' + c.id), input(c.name, { 'aria-label': `Name of column ${i + 1}`, readonly: ro, oninput: e => { c.name = e.target.value; put(); } }), h('div', { class: 'grow' }, exprEditor(c.expr, { label: `Expression of column ${i + 1}`, readonly: ro, compact: true, onchange: v => { c.expr = v; put(); } }).el), !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove ${c.name || 'column'}`, onclick: () => { rep.columns.splice(i, 1); put(); draw(); } }, icon('trash'))])),
      !ro && btn('Add column', () => { rep.columns.push({ id: Math.max(-1, ...rep.columns.map(c => c.id)) + 1, name: '', expr: rep.processes ? 'pp!name' : 'tp!name' }); put(); draw(); }, 'small')),
    sec('Date ranges', 'Both dates are inclusive (UTC). Clear either end for an open range. Include closed rows to filter by completion.',
      ['started', 'completed'].map(key => h('div', { class: 'two' }, ['From', 'To'].map(end => {
        const name = key + end, label = (key === 'started' ? 'Started' : 'Completed') + (end === 'From' ? ' from' : ' through');
        return field(label, input(rep.dates[name] || '', { type: 'date', disabled: ro || (key === 'completed' && rep.openOnly && !rep.dates[name]), onchange: e => { rep.dates[name] = e.target.value; put(); } }));
      })))),
    sec('Saved filters', 'Rows must match all filters. Enter literal values without quotes.',
      rep.filters.map((f, i) => h('div', { class: 'row' },
        select([['','Choose column'], ...rep.columns.map(c => ['c' + c.id, 'c' + c.id + ' ' + c.name])], f.field, { 'aria-label': `Column of filter ${i+1}`, disabled: ro, onchange: e => { f.field = e.target.value; put(); } }),
        select(['=', '<>', '>', '>=', '<', '<=', 'includes', 'starts with', 'is null', 'not null'], f.operator, { 'aria-label': `Operator of filter ${i+1}`, disabled: ro, onchange: e => { f.operator = e.target.value; put(); draw(); } }),
        !f.operator.includes('null') && input(f.value, { 'aria-label': `Value of filter ${i+1}`, readonly: ro, oninput: e => { f.value = e.target.value; put(); } }),
        !ro && btn('Remove filter', () => { rep.filters.splice(i, 1); put(); draw(); }, 'small'))),
      !ro && btn('Add filter', () => { rep.filters.push({field: rep.columns.length ? 'c'+rep.columns[0].id : '', operator: '=', value: ''}); put(); draw(); }, 'small')),
    sec('Use it', 'In an interface: a!queryProcessAnalytics(report: cons!YOUR_REPORT, query: a!query(…)) returns a page of rows, with filters and sorting on the column numbers.', h('div', { class: 'row' }, st.can && btn('Make constant', constant, 'small'), btn(rep.processes ? 'Preview processes' : 'Preview my tasks', preview, 'small')), out));
  draw();
  fill(body, h('div', { class: 'stage flat alone' }, h('div', { class: 'form-col' }, box)));
}

// ---- Everything else ----

async function other(st, body, note) {
  const { o } = st, d = o.data;
  if (['rulesFolder', 'folder', 'processModelFolder', 'communityKnowledgeCenter'].includes(o.kind)) { const l = (await objects()).filter(x => x.parent === o.uuid); return fill(body, pad(table(['Name', 'Type', 'Description', 'Last modified'], l.map(x => [h('span', { class: 'nm' }, kindIcon(x.kind), h('a', { href: '/papillon/suite/design/object/' + enc(x.uuid), target: '_blank', rel: 'noopener' }, x.name)), KIND[x.kind] || x.kind, x.description, ago(x.updatedAt)]), 'This folder is empty. Choose it under “Save in” when you create an object.'))); }
  if (o.kind === 'aiSkill') return fill(body, pad(h('p', { class: 'notice' }, 'This remote AI skill is preserved for export. Its model cannot run here. Configure a local replacement before using it.')));
  if (o.kind === 'datatype') return datatype(st, body);
  if (o.kind === 'dataStore') return dataStore(st, body);
  if (o.kind === 'tempoFeed') return feed(st, body);
  if (o.kind === 'portal') return portalEditor(st, body);
  if (o.kind === 'processReport') return processReport(st, body);
  if (o.kind === 'groupType') return groupType(st, body);
  if (o.kind === 'group') return groupPage(st, body);
  fill(body, pad(h('p', { class: 'notice' }, note || `${term('designer')} can’t edit this type of object in detail yet. It is kept exactly as imported, and you can change its name, description and security.`)));
}

const ATTR_TYPES = ['Text', 'Number (Integer)', 'Number (Decimal)', 'Date', 'Boolean', 'User', 'Group'];
// A group type lists the attributes its groups have, such as a region's manager
function groupType(st, body) {
  const { o } = st, ro = !st.can || session.user?.role !== 'admin', attrs = (o.data.attributes || []).map(a => ({ ...a })), list = h('div', {});
  const changed = () => { st.extra.config = { attributes: attrs }; st.touch(); draw(); };
  const draw = () => fill(list, table(['Attribute', 'Type', ''], attrs.map((a, i) => [
    input(a.name, { disabled: ro, 'aria-label': 'Attribute name', onchange: e => { a.name = e.target.value.trim(); changed(); } }),
    select(ATTR_TYPES.map(t => [t, t]), a.type || 'Text', { disabled: ro, 'aria-label': 'Attribute type', onchange: e => { a.type = e.target.value; changed(); } }),
    !ro && btn('Remove', () => { attrs.splice(i, 1); changed(); }, 'small')]), 'No attributes yet.'));
  draw();
  fill(body, pad(h('p', { class: 'muted' }, 'Every group of this type has these attributes. Set their values on each group, and read them in expressions with getgroupattribute(group, "Attribute").'), list,
    !ro && btn('Add attribute', () => { attrs.push({ name: 'Attribute ' + (attrs.length + 1), type: 'Text' }); changed(); }),
    ro && session.user?.role !== 'admin' && h('p', { class: 'muted' }, 'Only administrators can change group types.')));
}
// A group's type and its attribute values. Members are in the admin console.
async function groupPage(st, body) {
  const { o } = st, ro = !st.can || session.user?.role !== 'admin', all = await objects(), types = all.filter(x => x.kind === 'groupType').sort((a, b) => a.name.localeCompare(b.name));
  const conf = { groupType: o.data.groupType || '', attributes: { ...(o.data.attributes || {}) } }, box = h('div', {});
  const set = () => { st.extra.config = { ...st.extra.config, ...conf }; st.touch(); };
  const draw = async () => {
    if (!conf.groupType) return fill(box, h('p', { class: 'muted' }, 'Choose a group type to give this group attributes.'));
    const t = await api('GET', 'studio/objects/' + enc(conf.groupType)).catch(() => null), defs = t?.data?.attributes || [];
    fill(box, defs.length ? defs.map(a => {
      const v = conf.attributes[a.name] ?? '', on = e => { conf.attributes[a.name] = e.target.type === 'checkbox' ? String(e.target.checked) : e.target.value; set(); };
      const el = a.type === 'Boolean' ? h('input', { type: 'checkbox', checked: v === 'true', disabled: ro, onchange: on })
        : input(v, { type: a.type === 'Date' ? 'date' : a.type.startsWith('Number') ? 'number' : 'text', disabled: ro, onchange: on });
      return field(a.name, el, a.type);
    }) : h('p', { class: 'muted' }, 'This group type has no attributes yet.'));
  };
  const pick = select([['', 'None'], ...types.map(t => [t.uuid, t.name])], conf.groupType, { disabled: ro, onchange: e => { conf.groupType = e.target.value; conf.attributes = {}; set(); draw(); } });
  const groups = all.filter(g => g.kind === 'group' && !g.uuid.startsWith('SYSTEM_') && g.uuid !== o.uuid);
  const packaged = [...new Set(o.data.groups)].map(id => [id, groups.find(g => g.uuid === id)?.name || id]);
  const available = groups.filter(g => !o.data.groups?.includes(g.uuid)).map(g => [g.uuid, g.name]);
  const subgroup = (key, empty, choices) => select([['', empty], ...choices], '', { onchange: e => {
    const config = st.extra.config ??= {};
    if (e.target.value) config[key] = e.target.value;
    else delete config[key];
    st.reload = true; st.touch();
  } });
  fill(body, pad(h('p', {}, 'Manage local membership in the ', h('a', { href: '/papillon/suite/admin/groups' }, 'admin console'), '.'),
    !ro && packaged.length > 0 && sec('Packaged subgroups', null, h('ul', {}, packaged.map(([, name]) => h('li', {}, name)))),
    !ro && field('Add subgroup to package', subgroup('addSubgroup', 'No addition', available), 'Saving grants membership here and on import. Include both groups in the destination.'),
    !ro && packaged.length > 0 && field('Remove subgroup from package', subgroup('removeSubgroup', 'No removal', packaged), 'Saving removes the direct membership here and leaves it out of future packages. Other access paths and grants in other environments remain.'),
    field('Group type', pick), box));
  draw();
}

function translationSet(st, body) {
  const ro = !st.can, { locales, defaultLocale, strings } = st.o.data;
  let d = { locales, defaultLocale, strings };
  const record = track(st, () => d, x => { d = st.extra.translations = x; draw(); });
  const changed = (redraw = true) => { st.extra.translations = d; st.touch(); record(); if (redraw) draw(); };
  const addLocale = () => {
    const box = input('', { placeholder: 'fr_CA' });
    dialog('Add locale', field('Locale', box), [['Cancel', () => {}], ['Add', () => {
      const locale = box.value.trim().replaceAll('-', '_');
      if (!/^[a-z]{2,3}(_[a-z0-9]{2,8})*$/i.test(locale) || locale.length > 35) throw Error('Enter a locale such as fr or fr_CA');
      if (d.locales.some(l => l.replaceAll('-', '_').toLowerCase() === locale.toLowerCase())) throw Error('This locale is already in the set');
      d.locales.push(locale); changed();
    }, 'primary']]);
  };
  const remove = l => { d.locales.splice(d.locales.indexOf(l), 1); for (const r of d.strings) delete r.values[l]; changed(); };
  const cell = (obj, key, label) => input(obj[key] || '', { 'aria-label': label, readonly: ro, oninput: e => { obj[key] = e.target.value; changed(false); } });
  function draw() {
    const controls = h('div', { class: 'row' },
      field('Default locale', select(d.locales, d.defaultLocale, { disabled: ro, onchange: e => { d.defaultLocale = e.target.value; changed(); } })),
      !ro && btn('Add locale', addLocale), !ro && btn('Add string', () => {
        d.strings.push({ uuid: crypto.randomUUID(), key: '', values: {} }); changed();
        body.querySelector('tbody tr:last-child input')?.focus();
      }, 'primary'));
    const headers = d.locales.map(l => h('div', { class: 'row' }, l, !ro && l !== d.defaultLocale && btn('Remove', () => remove(l), 'small', { 'aria-label': 'Remove ' + l })));
    const rows = d.strings.map((r, i) => [cell(r, 'key', 'Key ' + (i + 1)), ...d.locales.map(l => cell(r.values, l, l + ' ' + (i + 1))),
      !ro && btn('Remove string', () => { d.strings.splice(i, 1); changed(); }, 'small')]);
    fill(body, pad(sec('Translation strings', 'Enter text for every key in the default locale. Blank translations use that text.', controls,
      table(['Key', ...headers, ''], rows, h('div', { class: 'row' }, ...headers)))));
  }
  draw();
}
