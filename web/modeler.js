// Process modeler: steps on a canvas, flows between them, and their settings.
import { fill, h, api, icon, btn, input, select, field, toast, dialog, link } from './core.js';
import { catalog, exprEditor, objects, pick, enc } from './studio.js';

const GLYPH = { 'core.0': '▶', 'core.1': '■', 'core.2': '+', 'core.3': '○', 'core.4': '×', 'core.5': '✳', 'core.7': '◷' };
const ROUND = new Set(['core.0', 'core.1', 'core.7']), GATE = new Set(['core.2', 'core.3', 'core.4', 'core.5']), TASK = 'internal.17', SCRIPT = 'internal.16', SUB = 'internal.38';
/** Inputs offered for common smart services. */
const PARAMS = { 'internal3.write_records_to_source_23r3': [['Records', 'Any Type', 'Records to write, such as pv!request']], 'internal3.delete_records_from_source_23r4': [['Records', 'Any Type', 'Records to delete']], 'internal3.sendemail3': [['To', 'Any Type', 'People, groups or addresses'], ['Subject', 'Text', 'A subject, in quotes or built from variables'], ['BodyHTML', 'Text', 'The message'], ['PauseOnError', 'Boolean', 'false carries on if sending fails']], 'internal3.integration': [['Integration', 'Any Type', 'rule!YOUR_integration is not used here: pass the UUID in quotes']] };
let seq = 0;

export async function modeler(st, body) {
  const m = st.o.model, ro = !st.can, [cat, all] = await Promise.all([catalog(), objects()]);
  const label = k => cat.steps.find(s => s.kind === k)?.label || ({ 'internal3.write_records_to_source': 'Write records', 'appian.system.smart-services.write-to-data-store': 'Write to data store entity' })[k] || k.split('.').at(-1).replace(/[-_]/g, ' ');
  let sel = null, view = null;
  const svg = h('svg', { class: 'modeler', tabindex: 0, role: 'application', 'aria-label': 'Process steps. Tab moves between steps, arrow keys move the selected one.' }), side = h('div', { class: 'pane' });
  st.collect = () => ({ model: m }); st.failed = () => {};
  const touch = () => st.touch(), node = id => m.nodes.find(n => n.id === id);
  const mid = n => ROUND.has(n.kind) || GATE.has(n.kind) ? [n.x, n.y] : [n.x, n.y];
  const half = n => ROUND.has(n.kind) ? [20, 20] : GATE.has(n.kind) ? [24, 24] : [62, 28];
  /** Where a line from outside meets a step's edge. */
  const edge = (n, [tx, ty]) => { const [x, y] = mid(n), [w, g] = half(n), dx = tx - x, dy = ty - y; if (!dx && !dy) return [x, y]; if (ROUND.has(n.kind)) { const d = Math.hypot(dx, dy); return [x + dx / d * w, y + dy / d * w]; } if (GATE.has(n.kind)) { const s = w / (Math.abs(dx) + Math.abs(dy)); return [x + dx * s, y + dy * s]; } const s = Math.min(w / Math.abs(dx || 1e-9), g / Math.abs(dy || 1e-9)); return [x + dx * s, y + dy * s]; };
  function fit() { const xs = m.nodes.map(n => n.x), ys = m.nodes.map(n => n.y), r = svg.getBoundingClientRect(), pad = 110, w = Math.max(...xs) - Math.min(...xs) + pad * 2, t = Math.max(...ys) - Math.min(...ys) + pad * 2, k = Math.max(w / (r.width || 900), t / (r.height || 600), .8); view = [Math.min(...xs) - pad - ((r.width || 900) * k - w) / 2, Math.min(...ys) - pad - ((r.height || 600) * k - t) / 2, (r.width || 900) * k, (r.height || 600) * k]; }
  const wrap = t => { const out = ['']; for (const w of t.split(/\s+/)) (out.at(-1) + ' ' + w).trim().length > 17 && out.at(-1) ? out.push(w) : (out[out.length - 1] = (out.at(-1) + ' ' + w).trim()); if (out.length > 2) { out.length = 2; out[1] = out[1].slice(0, 15) + '…'; } return out; };
  function draw() {
    if (!view) fit();
    svg.setAttribute('viewBox', view.join(' '));
    const id = 'arrow' + ++seq;
    const flows = m.nodes.flatMap(a => a.to.map((c, i) => { const b = node(c.to); if (!b) return null; const back = b.to.some(x => x.to === a.id) ? 12 : 0; let p = edge(a, mid(b)), q = edge(b, mid(a)); if (back) { const d = Math.hypot(q[0] - p[0], q[1] - p[1]) || 1, ox = -(q[1] - p[1]) / d * back, oy = (q[0] - p[0]) / d * back; p = [p[0] + ox, p[1] + oy]; q = [q[0] + ox, q[1] + oy]; } const d = `M${p}L${q}`, on = sel?.flow === a.id && sel.i === i, pickIt = e => { e.stopPropagation(); sel = { flow: a.id, i }; draw(); panel(); }; return h('g', {}, h('path', { d, class: 'flow' + (on ? ' on' : ''), 'marker-end': `url(#${id})` }), h('path', { d, class: 'flow-hit', onpointerdown: pickIt }), c.label && h('text', { class: 'flow-label', x: (p[0] + q[0]) / 2, y: (p[1] + q[1]) / 2 - 6, 'text-anchor': 'middle' }, c.label)); }));
    const nodes = m.nodes.map(n => { const [w, g] = half(n), [x, y] = [n.x, n.y], box = !ROUND.has(n.kind) && !GATE.has(n.kind), on = sel?.node === n.id; const shape = ROUND.has(n.kind) ? h('circle', { cx: x, cy: y, r: w, class: 'shape' }) : GATE.has(n.kind) ? h('path', { d: `M${x - w} ${y}L${x} ${y - w}L${x + w} ${y}L${x} ${y + w}Z`, class: 'shape' }) : h('rect', { x: x - w, y: y - g, width: w * 2, height: g * 2, rx: 6, class: 'shape' }); const ls = box ? wrap(n.name) : [n.name]; return h('g', { class: 'node' + (on ? ' on' : ''), tabindex: 0, role: 'button', 'aria-label': `${label(n.kind)}: ${n.name}`, 'aria-pressed': String(on), onpointerdown: e => grab(e, n), onkeydown: e => keys(e, n) }, shape, GLYPH[n.kind] && h('text', { class: 'glyph', x, y: y + 5 }, GLYPH[n.kind]), box ? ls.map((l, i) => h('text', { x, y: y + 4 + (i - (ls.length - 1) / 2) * 15 }, l)) : h('text', { x, y: y + w + 16 }, n.name), !ro && n.kind !== 'core.1' && h('circle', { class: 'port', cx: x + w, cy: y, r: 7, onpointerdown: e => connect(e, n) })); });
    fill(svg, h('defs', {}, h('marker', { id, viewBox: '0 0 10 10', refX: 9, refY: 5, markerWidth: 7, markerHeight: 7, orient: 'auto-start-reverse' }, h('path', { d: 'M0 0L10 5L0 10z', fill: '#6d7185' }))), ...flows.filter(Boolean), ...nodes);
  }
  const at = e => { const r = svg.getBoundingClientRect(), k = view[2] / r.width; return [view[0] + (e.clientX - r.left) * k, view[1] + (e.clientY - r.top) * k]; };
  const track = (mv, up) => { const u = e => { removeEventListener('pointermove', mv); removeEventListener('pointerup', u); up?.(e); }; addEventListener('pointermove', mv); addEventListener('pointerup', u); };
  function grab(e, n) { e.stopPropagation(); const [x, y] = at(e), [nx, ny] = [n.x, n.y]; let moved = false; sel = { node: n.id }; draw(); panel(); if (!ro) track(v => { const [a, b] = at(v); if (!moved && Math.hypot(a - x, b - y) < 4) return; moved = true; n.x = Math.max(0, Math.round((nx + a - x) / 10) * 10); n.y = Math.max(0, Math.round((ny + b - y) / 10) * 10); draw(); }, () => moved && touch()); }
  function connect(e, n) {
    e.stopPropagation(); const line = h('path', { class: 'flow on' }); svg.append(line);
    track(v => line.setAttribute('d', `M${edge(n, at(v))}L${at(v)}`), v => { line.remove(); const [x, y] = at(v), t = m.nodes.find(o => o !== n && Math.abs(o.x - x) <= half(o)[0] + 6 && Math.abs(o.y - y) <= half(o)[1] + 6); if (t && t.kind !== 'core.0' && !n.to.some(c => c.to === t.id)) { n.to.push({ to: t.id, label: '', chained: false }); touch(); } draw(); panel(); });
  }
  function keys(e, n) {
    const d = { ArrowLeft: [-10, 0], ArrowRight: [10, 0], ArrowUp: [0, -10], ArrowDown: [0, 10] }[e.key];
    if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); sel = { node: n.id }; draw(); panel(); }
    else if (d && !ro) { e.preventDefault(); n.x = Math.max(0, n.x + d[0]); n.y = Math.max(0, n.y + d[1]); touch(); draw(); svg.querySelectorAll('.node')[m.nodes.indexOf(n)]?.focus(); }
    else if (e.key === 'Delete' && !ro) remove(n);
  }
  svg.addEventListener('pointerdown', e => { const [x, y, v] = [e.clientX, e.clientY, [...view]]; sel = null; draw(); panel(); const k = view[2] / svg.getBoundingClientRect().width; track(p => { view = [v[0] - (p.clientX - x) * k, v[1] - (p.clientY - y) * k, v[2], v[3]]; svg.setAttribute('viewBox', view.join(' ')); }); });
  const zoom = (f, c = [view[0] + view[2] / 2, view[1] + view[3] / 2]) => { if (view[2] * f < 250 || view[2] * f > 12000) return; view = [c[0] - (c[0] - view[0]) * f, c[1] - (c[1] - view[1]) * f, view[2] * f, view[3] * f]; svg.setAttribute('viewBox', view.join(' ')); };
  svg.addEventListener('wheel', e => { e.preventDefault(); zoom(e.deltaY > 0 ? 1.12 : 1 / 1.12, at(e)); }, { passive: false });
  svg.addEventListener('dragover', e => e.preventDefault()); svg.addEventListener('drop', e => { e.preventDefault(); const k = e.dataTransfer.getData('text/papillon'); if (k) add(k, at(e)); });

  function remove(n) { if (n.kind === 'core.0') return toast('A process needs its start', true); m.nodes = m.nodes.filter(x => x !== n); for (const x of m.nodes) { x.to = x.to.filter(c => c.to !== n.id); x.rules = x.rules.filter(r => r.to !== n.id); if (x.defaultTo === n.id) x.defaultTo = null; } sel = null; touch(); draw(); panel(); }
  function add(kind, pos) {
    const from = sel?.node != null ? node(sel.node) : null, id = Math.max(...m.nodes.map(n => n.id)) + 1;
    const [x, y] = pos || (from ? [from.x + 180, from.y] : [view[0] + view[2] / 2, view[1] + view[3] / 2]);
    const n = { id, uuid: '', kind, name: label(kind), x: Math.max(0, Math.round(x / 10) * 10), y: Math.max(0, Math.round(y / 10) * 10), params: [], outputs: [], to: [], rules: [], defaultTo: null, assignees: [], form: null, sub: null, multi: null, timers: [], conditions: [], exceptions: [], terminate: false };
    while (m.nodes.some(o => Math.abs(o.x - n.x) < 90 && Math.abs(o.y - n.y) < 50)) n.y += 90;
    if (kind === TASK) { n.assignees = [{ kind: 'expression', value: 'pp!initiator' }]; n.form = { expression: '', interface: null, inputs: [] }; }
    if (kind === SUB) n.sub = { model: '', asynchronous: false, inputs: [], outputs: [] };
    if (kind === 'core.7') n.timers = [{ amounts: [['minutes', '5']], to: null, absolute: '' }];
    for (const [p, t] of PARAMS[kind] || []) n.params.push({ name: p, type: t, expr: '', value: null, saveTo: '', custom: false });
    // Adding after a step also joins them, and keeps what followed
    if (from && !pos && from.kind !== 'core.1') { if (!GATE.has(from.kind) && from.to.length === 1) { n.to = kind === 'core.1' ? [] : from.to; from.to = [{ to: id, label: '', chained: false }]; } else from.to.push({ to: id, label: '', chained: false }); }
    m.nodes.push(n); sel = { node: id }; touch(); draw(); panel();
  }

  // Settings
  const ex = (o, k, name, hint) => { const e = exprEditor(o[k] || '', { label: name, hint, readonly: ro, vars: () => [...m.pvs.map(p => 'pv!' + p.name), 'pp!initiator', 'pp!id'], onchange: v => { o[k] = v; touch(); } }); return h('div', { class: 'f' }, h('div', { class: 'lbl' }, name), e.el); };
  const txt = (o, k, name, hint) => field(name, input(o[k] ?? '', { readonly: ro, onchange: e => { o[k] = e.target.value; touch(); draw(); } }), hint);
  const rows = (title, list, one, blank, addLabel) => h('div', {}, h('h2', {}, title), list.map((x, i) => h('div', { class: 'prop' }, one(x, i), !ro && btn('Remove', () => { list.splice(i, 1); touch(); panel(); }, 'small ghost'))), !ro && addLabel && btn(addLabel, () => { list.push(blank()); touch(); panel(); }, 'small'));
  const pvSel = (o, k, name) => field(name, select([['', 'Don’t save'], ...m.pvs.map(p => p.name), ...(o[k] && !m.pvs.some(p => p.name === o[k]) ? [o[k]] : [])], o[k] || '', { disabled: ro, onchange: e => { o[k] = e.target.value; touch(); } }));
  const saves = n => rows('Save to variables', n.outputs, x => h('div', {}, txt(x, 'target', 'Variable', 'A process variable’s name'), ex(x, 'expr', 'Value')), () => ({ target: '', expr: '' }), 'Add value');
  function panel() {
    const kids = sel?.node != null ? nodePanel(node(sel.node)) : sel?.flow != null ? flowPanel() : modelPanel();
    fill(side, ...[kids].flat(5).filter(Boolean));
  }
  function flowPanel() { const n = node(sel.flow), c = n?.to[sel.i]; if (!c) return []; return [h('h2', {}, 'Flow'), h('p', { class: 'muted' }, `${n.name} to ${node(c.to)?.name}`), txt(c, 'label', 'Label'), !ro && btn('Delete flow', () => { n.to.splice(sel.i, 1); n.rules = n.rules.filter(r => r.to !== c.to); if (n.defaultTo === c.to) n.defaultTo = null; sel = null; touch(); draw(); panel(); }, 'small danger')]; }
  function modelPanel() {
    const sf = m.startForm || { expression: '', interface: null, inputs: [] }, ready = () => { m.startForm ??= sf; };
    return [h('h2', {}, 'Process'), h('div', { class: 'row' }, txt(m, 'processName', 'Name of each process', 'Text, or = and an expression: ="Order " & pv!id')), rows('Process variables', m.pvs, p => h('div', {}, txt(p, 'name', 'Name'), field('Type', input((p.type || '').replace('{urn:com:appian:recordtype:datatype}', 'record:').replace(/record:([\w-]{36})/, (_, u) => 'Record: ' + (all.find(x => x.uuid === u)?.name || u)).replace(/^\{.*\}/, '').replace(/^string/, 'Text').replace(/^int\b/, 'Integer').replace(/^double/, 'Decimal').replace('?list', ' (list)').replace(/^./, c => c.toUpperCase()), { readonly: true })), h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: p.parameter, disabled: ro, onchange: e => { p.parameter = e.target.checked; touch(); } }), 'Can be given when starting')), () => ({}), null), !ro && btn('Add variable', addPv, 'small'),
      h('h2', {}, 'Start form'), h('p', { class: 'muted' }, 'An interface to show before starting. Pass variables as inputs.'), (() => { const e = exprEditor(sf.expression || (sf.interface ? `/* Interface ${all.find(x => x.uuid === sf.interface)?.name || sf.interface} */` : ''), { label: 'Start form', hint: 'rule!APP_Form(title: pv!title)', readonly: ro || !!(sf.interface && !sf.expression), vars: () => m.pvs.map(p => 'pv!' + p.name), onchange: v => { ready(); m.startForm = v.trim() ? { ...m.startForm, expression: v } : null; touch(); } }); return e.el; })(), !ro && btn('Use interface…', () => useForm(m, 'startForm', 'pv'), 'small')];
  }
  async function addPv() { const n = input(), l = h('input', { type: 'checkbox' }), t = select([...cat.types, ...all.filter(o => o.kind === 'recordType').map(r => ['{urn:com:appian:recordtype:datatype}' + r.uuid, 'Record: ' + r.name])], 'Text'); dialog('New process variable', [field('Name', n), field('Type', t), h('label', { class: 'one' }, l, 'List')], [['Add', () => { if (!/^[A-Za-z_]\w*$/.test(n.value)) throw new Error('Use letters, numbers and _'); if (m.pvs.some(p => p.name.toLowerCase() === n.value.toLowerCase())) throw new Error('That name is taken'); m.pvs.push({ name: n.value, type: t.value + (l.checked ? '?list' : ''), parameter: true, required: false, hidden: false, value: null }); touch(); panel(); }, 'primary']]); n.focus(); }
  /** Fills in a form call, matching inputs to variables with the same name. */
  async function useForm(o, k, dom) {
    const p = await pick('Choose an interface', x => x.kind === 'interface'); if (!p) return;
    const d = (await api('GET', 'studio/objects/' + enc(p.uuid))).data, have = dom === 'pv' ? m.pvs.map(x => x.name) : null;
    if (dom === 'ac') for (const i of d.params) if (!m.pvs.some(v => v.name === i.name && /urn:com:appian/.test(v.type)) && !o.params.some(x => x.name === i.name)) o.params.push({ name: i.name, type: i.type.replace(/^\{http:\/\/www\.w3\.org\/2001\/XMLSchema\}string$/, 'Text'), expr: '', value: null, saveTo: m.pvs.some(v => v.name === i.name) ? i.name : '', custom: true });
    o[k] = { interface: null, inputs: [], expression: `rule!${p.name}(${d.params.map(i => `${i.name}: ${dom === 'pv' ? (have.includes(i.name) ? 'pv!' + i.name : 'null') : o.params.some(x => x.name === i.name) ? 'ac!' + i.name : 'pv!' + i.name}`).join(', ')})` };
    touch(); panel();
  }
  function nodePanel(n) {
    if (!n) return [];
    const k = n.kind, others = n.to.map(c => [c.to, node(c.to)?.name || '?']), out = [h('h2', {}, label(k)), txt(n, 'name', 'Name')];
    if (k === 'core.4' || k === 'core.3') { out.push(h('p', { class: 'muted' }, k === 'core.4' ? 'The first true condition decides the path.' : 'Every path with a true condition is taken.'), rows('Conditions', n.rules, r => h('div', {}, ex(r, 'expr', 'When'), field('Go to', select(others, r.to, { disabled: ro, onchange: e => { r.to = +e.target.value; touch(); } }))), () => { if (!others.length) throw new Error('Draw a flow from this gateway first'); return { expr: '', to: others[0][0] }; }, 'Add condition'), field('Otherwise go to', select([['', 'Nowhere (stops with an error)'], ...others], n.defaultTo ?? '', { disabled: ro, onchange: e => { n.defaultTo = e.target.value === '' ? null : +e.target.value; touch(); } }))); [...out.at(-1).querySelectorAll('option')].forEach(o => { o.selected = o.value === String(n.defaultTo ?? ''); }); }
    if (k === 'core.2') out.push(h('p', { class: 'muted' }, 'Starts every path that leaves it, and waits for every path that arrives.'));
    if (k === 'core.1') out.push(h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: n.terminate, disabled: ro, onchange: e => { n.terminate = e.target.checked; touch(); } }), 'End all other paths too'));
    if (k === 'core.7') out.push(rows('Timers', n.timers, t => h('div', {}, t.amounts.map((a, i) => { const x = { v: a[1] }; return h('div', { class: 'row', style: { flexWrap: 'nowrap' } }, input(a[1], { 'aria-label': 'Amount', readonly: ro, onchange: e => { a[1] = e.target.value; touch(); } }), select(['minutes', 'hours', 'days', 'weeks', 'months'], a[0], { 'aria-label': 'Unit', disabled: ro, onchange: e => { a[0] = e.target.value; touch(); } })); }), t.absolute && h('p', { class: 'muted' }, 'Until ' + t.absolute)), () => ({ amounts: [['minutes', '5']], to: null, absolute: '' }), 'Add timer'));
    if (k === TASK) {
      out.push(rows('Assign to', n.assignees, a => a.kind === 'expression' ? ex(a, 'value', 'People or groups', 'pp!initiator, or a constant holding a group') : h('p', {}, icon(a.kind === 'group' ? 'users' : 'user'), ' ', all.find(o => o.uuid === a.value)?.name || a.value), () => ({ kind: 'expression', value: 'pp!initiator' }), 'Add assignee'));
      n.form ??= { expression: '', interface: null, inputs: [] };
      out.push(h('h2', {}, 'Form'), n.form.interface && !n.form.expression ? h('p', {}, `Interface ${all.find(x => x.uuid === n.form.interface)?.name || n.form.interface}`) : ex(n.form, 'expression', 'Interface', 'rule!APP_Approve(approved: ac!approved)'), !ro && btn('Use interface…', () => useForm(n, 'form', 'ac'), 'small'));
    }
    if (k === SUB) { const s = n.sub; out.push(field('Process model', select([['', 'Choose…'], ...all.filter(o => o.kind === 'processModel' && o.uuid !== st.o.uuid).map(o => [o.uuid, o.name])], s.model, { disabled: ro, onchange: e => { s.model = e.target.value; touch(); } })), h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: s.asynchronous, disabled: ro, onchange: e => { s.asynchronous = e.target.checked; touch(); } }), 'Carry on without waiting'), rows('Values passed in', s.inputs, x => h('div', {}, txt(x, 'target', 'Their variable'), ex(x, 'expr', 'Value')), () => ({ target: '', expr: '' }), 'Add value'), s.outputs.length > 0 && h('p', { class: 'muted' }, `${s.outputs.length} values come back. These can’t be edited yet.`)); }
    const std = n.params.filter(p => !p.custom), cust = n.params.filter(p => p.custom), hint = p => PARAMS[k]?.find(x => x[0] === p.name)?.[2];
    if (![SCRIPT, TASK, SUB].includes(k) && !ROUND.has(k) && !GATE.has(k)) out.push(h('h2', {}, 'Inputs'), ...std.map(p => h('div', {}, ex(p, 'expr', p.name, hint(p) || (p.value != null && !p.expr ? 'Set to a fixed value: ' + JSON.stringify(p.value) : undefined)))));
    if ([TASK, SCRIPT].includes(k) || cust.length) out.push(h('h2', {}, k === TASK ? 'Form values' : 'Inputs'), h('p', { class: 'muted' }, 'Available as ac! in this step.'), ...cust.map(p => h('div', { class: 'prop' }, h('div', { class: 'row' }, h('strong', {}, 'ac!' + p.name), h('span', { class: 'muted' }, p.type.replace(/^\{.*\}/, '')), !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Remove ' + p.name, onclick: () => { n.params = n.params.filter(x => x !== p); touch(); panel(); } }, icon('times'))), ex(p, 'expr', 'Starts as'), pvSel(p, 'saveTo', 'Save into'))), !ro && btn('Add value', () => { const i = input(), t = select(cat.types, 'Text'); dialog('New value', [field('Name', i), field('Type', t)], [['Add', () => { if (!/^[A-Za-z_]\w*$/.test(i.value) || n.params.some(p => p.name === i.value)) throw new Error('Use a new name with letters, numbers and _'); n.params.push({ name: i.value, type: t.value, expr: '', value: null, saveTo: '', custom: true }); touch(); panel(); }, 'primary']]); i.focus(); }, 'small'));
    if (!ROUND.has(k) && !GATE.has(k) && k !== SUB) out.push(saves(n));
    if (n.exceptions.length) out.push(h('p', { class: 'muted' }, `${n.exceptions.length} exception timer${n.exceptions.length > 1 ? 's' : ''} on this step. They run, but can’t be edited yet.`));
    if (!ro && k !== 'core.0') out.push(h('div', { style: { marginTop: '18px' } }, btn('Delete step', () => remove(n), 'small danger')));
    return out;
  }
  const pal = h('div', { class: 'pane' }, h('h2', {}, 'Steps'), h('div', { class: 'pal' }, cat.steps.filter(s => s.kind !== 'core.0').map(s => h('button', { type: 'button', draggable: 'true', disabled: ro, onclick: () => add(s.kind), ondragstart: e => e.dataTransfer.setData('text/papillon', s.kind) }, h('span', { class: 'icon', style: { textAlign: 'center' } }, GLYPH[s.kind] || icon({ [TASK]: 'user', [SCRIPT]: 'code', [SUB]: 'sitemap' }[s.kind] || (/mail/.test(s.kind) ? 'envelope' : /integration/.test(s.kind) ? 'link' : 'table'))), s.label))), h('p', { class: 'muted', style: { marginTop: '12px', fontSize: '.88rem' } }, 'With a step selected, a new one is added after it. Drag from a step’s orange dot to draw a flow.'));
  const tools = h('div', { class: 'row', style: { position: 'absolute', right: '12px', top: '12px' } }, btn('−', () => zoom(1.25), 'small', { 'aria-label': 'Zoom out' }), btn('+', () => zoom(.8), 'small', { 'aria-label': 'Zoom in' }), btn('Fit', () => { view = null; draw(); }, 'small'));
  fill(body, h('div', { class: 'panes' }, pal, h('div', { class: 'modeler-box' }, svg, tools), side));
  draw(); panel();
}
