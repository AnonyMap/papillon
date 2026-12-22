import { term } from './terms.js';
// Interface designer: palette, live preview and settings, all editing one expression.
import { fill, h, api, icon, input, select, toast, dialog, field, undoStack, popMenu, splitter, ICONS, btn, brand, act as run } from './core.js';
import { runScreen, text as plainText } from './render.js';
import { pick, inputsPanel, editRuleInput, valueButton, testBox, defaults, typeName, enc, pane, handle } from './studio.js';
import { exprEditor, quoted, allNames } from './expr.js';
import { PALETTE, PATTERNS, TEMPLATES, PARAMS, INSIDE, ACROSS, GROUP_NAMES, groupOf, human, title } from './components.js';
import * as S from './source.js';

const WIDTHS = [['Fit', null], ['Wide desktop', 1600], ['Desktop', 1280], ['Narrow desktop', 1024], ['Tablet, landscape', 960], ['Tablet, portrait', 768], ['Phone, landscape', 844], ['Phone, portrait', 390]];
const COLORS = ['ACCENT', 'STANDARD', 'SECONDARY', 'POSITIVE', 'NEGATIVE', 'WHITE', 'BLACK', 'TRANSPARENT', 'SUCCESS', 'WARN', 'INFO', 'ERROR'];
const called = cid => cid.split('/').slice(1).some(s => /^\d+$/.test(s.split(':')[0]));
const isPart = n => PARAMS[n] || /(Layout|Field|Item|Widget|Column|Step|Link|Series|Pane|Banner|Line)$/.test(n);

/** Components that can stand in for each other, keeping the settings they share. */
const SWAP = [['textField', 'paragraphField', 'integerField', 'floatingPointField', 'dateField', 'dateTimeField', 'styledTextEditorField', 'dropdownField', 'multipleDropdownField', 'radioButtonField', 'checkboxField', 'toggleField', 'pickerFieldUsers', 'pickerFieldGroups'], ['columnChartField', 'barChartField', 'lineChartField', 'areaChartField'], ['cardLayout', 'boxLayout', 'sectionLayout']];

export async function designer(st, body) {
  const { o } = st, ro = !st.can, tests = await defaults(st);
  o.data.params ??= [];
  let src = o.data.definition || '', sel = null, want = null, mode = 'design', trying = false, seq = 0, live = null, timer = null, idx = x => x, vars = {}, dead = false;
  const canvas = h('div', { class: 'canvas screen' }), over = h('div', { class: 'over' }), frame = h('div', { class: 'frame' }, canvas, over), problem = h('div', {});
  const tree = h('div', { class: 'tree-box' }), props = h('div', { class: 'props' }), data = h('div', { class: 'data-box' });
  let profiling = false;
  const performancePane = h('div', { class: 'props' }), config = pane('Component Configuration', null, props);
  const metrics = h('div', { class: 'cfg-tabs', role: 'group', 'aria-label': 'Inspector' });
  function inspector(on) {
    profiling = on;
    fill(metrics, ['Configuration', 'Performance'].map((title, i) => h('button', {
      type: 'button', 'aria-pressed': String(on === !!i),
      onclick: () => { if (profiling !== !!i) { inspector(!!i); if (profiling) { showPerformance(null); live?.refresh(); } } }
    }, title)));
    data.hidden = config.hidden = on;
    performancePane.hidden = !on;
  }
  function showPerformance(profile) {
    if (!profiling) return;
    fill(performancePane, h('p', { class: 'muted' }, 'Last server render. Times include nested calls.'),
      profile?.truncated && h('p', { class: 'notice' }, 'Showing the first 2,000 calls.'),
      profile?.calls.length ? h('table', { class: 'mini' },
        h('thead', {}, h('tr', {}, h('th', {}, 'Evaluation'), h('th', {}, 'ms'))),
        h('tbody', {}, profile.calls.map(c => h('tr', {},
          h('td', { style: { paddingLeft: Math.min(c.depth, 8) * 12 + 4 + 'px', overflowWrap: 'anywhere' } },
            h('small', { class: 'muted' }, c.kind), h('br'), c.name),
          h('td', { class: 'num' }, c.ms < 0.001 ? '<0.001' : c.ms.toFixed(3))))))
        : h('p', { class: 'muted' }, 'No calls to display.'));
  }
  inspector(false);
  const ed = exprEditor(src, { label: 'Interface expression', kind: 'interface', readonly: ro, height: '100%', check: false, vars: () => names(), onchange: v => { src = v; keep(); changed(); } });
  const keep = () => { st.change.expression = src; st.change.params = o.data.params.map(p => ({ name: p.name, type: p.type, description: p.description || '' })); st.touch(); clearTimeout(keep.t); keep.t = setTimeout(() => past.record(), mode === 'code' ? 900 : 0); };
  const changed = () => { clearTimeout(timer); timer = setTimeout(preview, 350); };
  const names = () => [...o.data.params.map(p => ['ri!' + p.name, typeName(p.type)]), ...(S.locals(src) || []).map(v => ['local!' + v.name, 'local variable'])];
  /** What was selected in each state, so undo and redo bring it back. */
  const selAt = new Map(), state = () => JSON.stringify([src, o.data.params]);
  const past = undoStack(() => JSON.stringify([src, o.data.params]), s => { [src, o.data.params] = JSON.parse(s); ed.value = src; want = selAt.get(s) ?? null; sel = null; st.change.expression = src; st.change.params = o.data.params; st.touch(); preview(); }, () => st.historyChanged());
  st.useHistory({ get canUndo() { return past.canUndo; }, get canRedo() { return past.canRedo; }, undo: () => past.undo(), redo: () => past.redo() });
  st.failed = e => { if (mode !== 'code') toast('The expression has a mistake. Open the expression view to see it', true); ed.problem(e.message); };

  /** Applies an edit made through the designer. `at` selects the component that starts there. */
  const edit = (next, at) => { if (next == null || next === src) return; src = next; ed.value = src; want = at ?? sel?.[0] ?? null; keep(); selAt.set(state(), want); preview(); };

  async function preview() {
    if (dead) return; if (!body.isConnected && live) { dead = true; live.stop(); return; }
    const n = ++seq, text = src, measure = profiling; showPerformance(null);
    if (!text.trim()) { live?.stop(); live = null; sel = null; vars = {}; fill(problem); fill(over); fill(canvas, ro ? h('p', { class: 'empty' }, 'This interface is empty.') : templates()); drawTree(); drawProps(); drawData(); return; }
    try {
      const r = await api('POST', 'screen', { kind: 'preview', interface: o.uuid, performance: measure, expression: text, inputs: Object.fromEntries(o.data.params.map(p => [p.name, { expr: tests[p.name]?.expr || '', type: p.type }])) });
      if (n !== seq) return;
      fill(problem); ed.note(''); live?.stop(); idx = S.byteIndex(text); vars = r.vars || {}; showPerformance(r.performance);
      live = runScreen(canvas, r, { design: true, performance: () => profiling, inspect: () => designing(), go: { to: () => toast('Links don’t leave the preview'), recordPath: () => '#' }, done: () => toast('The form would be submitted'), drawn, vars: (v, profile) => { if (n !== seq) return; showPerformance(profile); vars = v || vars; drawData(); } });
      if (profiling && !measure) live.refresh();
      if (!canvas.children.length) fill(canvas, h('p', { class: 'empty' }, 'Nothing is shown yet. Drag a component here.'));
      drawData();
    } catch (e) {
      if (n !== seq) return; const line = e.at ? text.slice(0, S.byteIndex(text)(e.at[0])).split('\n').length : null;
      fill(problem, h('div', { class: 'notice row' }, h('span', { class: 'grow' }, 'The interface can’t be shown: ', e.message, line && ` (line ${line})`), mode !== 'code' && btn('Go to it', () => { setMode('code'); if (line) ed.goto(line); }, 'small'), past.canUndo && btn('Undo', () => past.undo(), 'small')));
      ed.problem(e.message, line); drawTree(); drawProps();
    }
  }
  const designing = () => mode === 'design' && !trying;
  const spanOf = e => { const [a, b] = e.dataset.span.split(',').map(Number); return [idx(a), idx(b)]; };
  /** The nearest component written in this interface, not one inside a rule it calls. */
  const own = t => { for (let e = t.closest?.('[data-cid]'); e && canvas.contains(e); e = e.parentElement?.closest('[data-cid]')) if (e.dataset.span && !called(e.dataset.cid) && S.callName(src, spanOf(e))) return e; return null; };
  const elsOf = s => s ? [...canvas.querySelectorAll('[data-span]')].filter(x => !called(x.dataset.cid) && spanOf(x)[0] === s[0] && spanOf(x)[1] === s[1]) : [];
  const chain = () => sel ? S.components(src).filter(c => c.s <= sel[0] && c.e >= sel[1] && isPart(c.name)) : [];
  function drawn() {
    canvas.classList.toggle('designing', designing());
    if (want != null) { const c = S.components(src).find(x => x.s === want); sel = c ? [c.s, c.e] : null; want = null; }
    else if (sel && !S.components(src).some(c => c.s === sel[0] && c.e === sel[1])) sel = null;
    if (designing() && !ro) for (const e of canvas.querySelectorAll('[data-span]')) if (!called(e.dataset.cid)) e.draggable = true;
    mark(); drawTree(); drawProps();
  }
  const choose = s => { sel = s; selAt.set(state(), s?.[0]); mark(); drawTree(); drawProps(); if (mode === 'code' && s) { ed.goto(src.slice(0, s[0]).split('\n').length); } };

  // Outlines and the name tag sit in a layer above the preview, so they never move its contents
  const box = (e, cls, ...k) => { const r = e.getBoundingClientRect(), f = frame.getBoundingClientRect(); return h('div', { class: cls, style: { left: r.left - f.left - 4 + 'px', top: r.top - f.top - 4 + 'px', width: r.width + 8 + 'px', height: r.height + 8 + 'px' } }, k); };
  let hover = null;
  function mark() {
    if (trying) return fill(over); let els = elsOf(sel);
    // Parts without a shape of their own, such as grid columns, show the component they belong to
    if (sel && !els.length) for (const c of chain().reverse()) { els = elsOf([c.s, c.e]); if (els.length) break; }
    const n = sel && S.callName(src, sel), h1 = hover && !els.includes(hover) && hover.isConnected ? hover : null;
    fill(over, h1 && box(h1, 'ol hov', h('span', { class: 'ol-tag' }, title(S.callName(src, spanOf(h1)) || ''))), els.map((e, i) => box(e, 'ol sel', i === 0 && designing() && h('span', { class: 'ol-tag' }, title(n), !ro && h('button', { type: 'button', 'aria-label': `Actions for ${title(n)}`, onclick: x => { x.stopPropagation(); actions(x.currentTarget); } }, icon('chevron-down'))))));
    for (const t of over.querySelectorAll('.ol-tag')) if (t.getBoundingClientRect().top < frame.parentNode.getBoundingClientRect().top + 2) t.classList.add('in');
  }
  addEventListener('resize', function r() { if (!body.isConnected) return removeEventListener('resize', r); mark(); });
  canvas.addEventListener('pointermove', e => { if (!designing()) return; const t = own(e.target); if (t !== hover) { hover = t; mark(); } });
  canvas.addEventListener('pointerleave', () => { hover = null; mark(); });
  canvas.addEventListener('click', e => { if (!designing() || e.target.closest('.templates')) return; e.preventDefault(); e.stopPropagation(); const t = own(e.target); choose(t ? spanOf(t) : null); }, true);
  canvas.addEventListener('contextmenu', e => { if (!designing() || ro) return; const t = own(e.target); if (!t) return; e.preventDefault(); choose(spanOf(t)); actions({ x: e.clientX, y: e.clientY }); });

  // What can be done with the selected component
  let clip = sessionStorage.getItem('pp-clip');
  const act = {
    up: () => { const r = S.move(src, sel, -1); r && edit(r.src, r.at); }, down: () => { const r = S.move(src, sel, 1); r && edit(r.src, r.at); },
    copy: () => { clip = S.copy(src, sel); sessionStorage.setItem('pp-clip', clip); toast('Copied'); }, cut: () => { act.copy(); act.remove(); },
    paste: () => { if (clip) add(clip, sel); }, duplicate: () => { const r = S.insertBeside(src, sel, S.copy(src, sel)); r && edit(r.src, r.at); },
    remove: () => { const s = sel, p = chain().at(-2); sel = null; edit(S.remove(src, s), p ? p.s : -1); },
    parent: () => { const p = chain().at(-2); if (p) choose([p.s, p.e]); },
    wrap: (code, into) => { const c = S.copy(src, sel), w = S.insertInto(code, [0, code.length], into, c).src, at = sel[0], ind = /^[ \t]*/.exec(src.slice(src.lastIndexOf('\n', at - 1) + 1))[0]; edit(src.slice(0, at) + w.replace(/\n/g, '\n' + ind) + src.slice(sel[1]), at); },
    unwrap: () => { const n = S.callName(src, sel), kids = S.listItems(src, sel, INSIDE[n]); if (!kids?.length) return toast('There is nothing inside to keep', true); const at = sel[0], code = kids.map(k => S.copy(src, k)); let s = src, p = sel; for (const c of [...code].reverse()) { const r = S.insertBeside(s, p, c); if (!r) return; s = r.src; } const out = S.remove(s, p); edit(out, at); },
    code: () => { const s = sel; setMode('code'); sel = s; ed.goto(src.slice(0, s[0]).split('\n').length); ed.ta.setSelectionRange(...s); },
    save: async () => {
      const code = S.copy(src, sel), n = input(''), used = [...new Set([...code.matchAll(/\bri!(\w+)/gi)].map(m => m[1].toLowerCase()))], ps = o.data.params.filter(p => used.includes(p.name.toLowerCase())), lost = [...new Set([...code.matchAll(/\b(local|fv)!\w+/g)].map(m => m[0]))];
      dialog('Save as a new interface', [lost.length > 0 && h('p', { class: 'notice' }, `This uses ${lost.join(', ')}, which won’t exist in the new interface. Pass them in as rule inputs afterwards.`), field('Name', n), h('p', { class: 'muted' }, 'The component is replaced with a call to the new interface.')], [['Cancel', () => {}], ['Create', async () => { const list = await api('GET', 'studio/objects/' + enc(o.uuid)); await api('POST', 'studio/objects', { kind: 'interface', name: n.value, description: '', app: st.app, parent: list.parent || '', expression: code, params: ps.map(p => ({ name: p.name, type: p.type, description: '' })) }); edit(src.slice(0, sel[0]) + `rule!${n.value}(${ps.map(p => `${p.name}: ri!${p.name}`).join(', ')})` + src.slice(sel[1]), -1); toast('Created ' + n.value); }, 'primary']]); n.focus();
    },
  };
  function actions(at) {
    if (!sel) return; const pos = S.siblings(src, sel), n = S.callName(src, sel), inside = INSIDE[n] && n !== 'sideBySideItem';
    popMenu(at, [title(n), ['copy', 'Duplicate', act.duplicate, { key: 'Ctrl+D' }], ['copy', 'Copy', act.copy, { key: 'Ctrl+C' }], ['file', inside ? 'Paste inside' : 'Paste after', clip && act.paste, { key: 'Ctrl+V' }], null,
      ['arrow-up', 'Move earlier', pos?.[0] > 0 && act.up, { key: 'Alt+↑' }], ['arrow-down', 'Move later', pos && pos[0] < pos[1] - 1 && act.down, { key: 'Alt+↓' }], ['chevron-right', 'Select parent', chain().length > 1 && act.parent, { key: 'Esc' }], null,
      ['section', 'Wrap in a section', () => act.wrap('a!sectionLayout(\n  label: "Section",\n  contents: {}\n)', 'contents')], ['card', 'Wrap in a card', () => act.wrap('a!cardLayout(\n  contents: {}\n)', 'contents')], ['times', 'Remove, but keep what’s inside', inside && n !== 'formLayout' && act.unwrap], null,
      ['code', 'Show in expression', act.code], ['external', 'Save as a new interface…', act.save], ['trash', 'Delete', act.remove, { danger: true, key: 'Del' }]]);
  }
  // Property inputs commit on change. Match clicking Save, which blurs them first.
  const saveKey = st.keys['ctrl+s'];
  st.keys['ctrl+s'] = e => { if (props.contains(e.target) && e.target.matches('input')) e.target.blur(); return saveKey(e); };
  const key = f => e => { if (!designing() || !sel || e.target.closest?.('input,textarea,select,dialog,.ctx') || getSelection()?.toString()) return false; f(); return true; };
  if (!ro) Object.assign(st.keys, { 'ctrl+d': key(act.duplicate), delete: key(act.remove), backspace: key(act.remove), 'ctrl+c': key(act.copy), 'ctrl+x': key(act.cut), 'ctrl+v': key(act.paste), 'alt+arrowup': key(act.up), 'alt+arrowdown': key(act.down), 'ctrl+i': () => (data.querySelector('.add-input')?.click(), true) });
  Object.assign(st.keys, { escape: key(() => chain().length > 1 ? act.parent() : choose(null)), 'ctrl+m': () => (setMode(mode === 'code' ? 'design' : 'code'), true), 'ctrl+enter': () => (openTest(), true) });

  // Dragging from the palette, and moving what is already there
  let drag = null, drop = null;
  const line = h('div', { class: 'drop-line', hidden: true }), clear = () => { line.hidden = true; frame.classList.remove('dragging'); canvas.querySelectorAll('.drop-in').forEach(x => x.classList.remove('drop-in')); };
  frame.append(line);
  canvas.addEventListener('dragstart', e => { const t = own(e.target); if (!t || ro || !designing()) return; e.stopPropagation(); sel = spanOf(t); drag = { move: [...sel] }; e.dataTransfer.setData('text/plain', title(S.callName(src, sel))); e.dataTransfer.effectAllowed = 'move'; setTimeout(() => { mark(); frame.classList.add('dragging'); }); });
  canvas.addEventListener('dragend', () => { drag = null; clear(); });
  frame.addEventListener('dragover', e => {
    if (!drag) return; e.preventDefault(); clear(); frame.classList.add('dragging'); let t = own(e.target); drop = null; if (!t) { if (S.components(src).length && !drag.move) line.hidden = true; return; }
    // The last field can cover the bottom edge of the entire row. Give a grid
    // a full-width drop line there, while keeping the interior for nested grids.
    const row = drag.grid && t.closest('[data-t=columnsLayout][data-span]');
    if (row && own(row) === row && row.getBoundingClientRect().bottom - e.clientY <= 8) t = row;
    const s = spanOf(t), n = S.callName(src, s); if (drag.move && s[0] >= drag.move[0] && s[1] <= drag.move[1]) return;
    const r = t.getBoundingClientRect(), up = t.parentElement.closest('[data-span]'), across = up && ACROSS.has(S.callName(src, spanOf(up)) || ''), p = across ? (e.clientX - r.left) / r.width : (e.clientY - r.top) / r.height, can = INSIDE[n], kids = can && S.listItems(src, s, can)?.length, edge = can ? (kids ? .12 : .25) : .5;
    // Empty containers accept drops almost anywhere; full ones only near the edges or between children
    const how = p < edge ? 'before' : p > 1 - edge || !can ? 'after' : 'in'; if (n === 'columnLayout' && how !== 'in' && !/^a!columnLayout/.test(drag.code || (drag.move && src.slice(...drag.move)) || '')) { drop = [s, 'in']; t.classList.add('drop-in'); return; }
    drop = [s, how]; if (how === 'in') return t.classList.add('drop-in');
    const f = frame.getBoundingClientRect(), x = across ? (how === 'before' ? r.left - 8 : r.right + 4) : r.left, y = across ? r.top : how === 'before' ? r.top - 8 : r.bottom + 4;
    Object.assign(line.style, { left: x - f.left + 'px', top: y - f.top + 'px', width: across ? '4px' : r.width + 'px', height: across ? r.height + 'px' : '4px' }); line.hidden = false;
  });
  frame.addEventListener('dragleave', e => { if (!frame.contains(e.relatedTarget)) { clear(); drop = null; } });
  frame.addEventListener('drop', e => {
    e.preventDefault(); const d = drag, p = drop; clear(); drag = drop = null; if (!d) return;
    if (d.grid) return newGrid(p).catch(x => toast(x.message, true)); if (d.rule) return addRule(d.rule, p).catch(x => toast(x.message, true));
    if (d.code) return add(d.code, p?.[0], p?.[1]);
    if (!p) return; const n = S.callName(src, p[0]), r = S.relocate(src, d.move, p[0], p[1], INSIDE[n]); r ? edit(r.src, r.at) : toast('It can’t be moved there', true);
  });

  /** Puts new code into the interface, next to or inside `to`. */
  function add(code, to = sel, how) {
    const alone = '{\n  ' + code.replace(/\n/g, '\n  ') + '\n}';
    if (!src.trim() || /^\{\s*\}$/.test(src.trim())) return edit(/^a!(form|wizard)Layout/.test(code) ? code : alone, /^a!(form|wizard)Layout/.test(code) ? 0 : 4);
    if (!to) {
      // Nothing chosen: use the form's contents, or the end of the page
      const c = S.components(src).find(x => x.name !== 'localVariables' && x.name !== 'save'), l = S.parse(src).find(x => x.ch === '{' && (!c || x.open < c.s) && x.items.length);
      if (c && INSIDE[c.name]) { const top = S.components(src).filter(x => x.s >= c.e && !S.components(src).some(y => y !== x && y.name !== 'localVariables' && y.s < x.s && y.e > x.e)); if (!top.length) { to = [c.s, c.e]; how = 'in'; } }
      if (!to && l) { const last = l.items.at(-1); to = [last.s, last.e]; how = 'after'; }
      if (!to && c) { to = [c.s, c.e]; how = 'after'; }
      if (!to) return toast(`Select a component first, so ${term('designer')} knows where to add this`, true);
    }
    const n = S.callName(src, to); how ??= INSIDE[n] && n !== 'sideBySideItem' ? 'in' : 'after';
    const r = how === 'in' ? S.insertInto(src, to, INSIDE[n], code) : S.insertBeside(src, to, code, how !== 'before');
    r ? edit(r.src, r.at) : toast(`${term('designer')} can’t add a component there. Use the expression view`, true);
  }
  async function newGrid(at) {
    const r = await pick('Show records of', x => x.kind === 'recordType'); if (!r) return;
    const d = (await api('GET', 'studio/objects/' + enc(r.uuid))).data, fs = d.fields.filter(x => !x.custom), on = new Set(fs.slice(0, 5).map(x => x.name)), f = n => quoted(`recordType!${r.name}.fields.${n}`);
    const code = () => `a!gridField(\n  label: ${S.quote(d.plural || r.name)},\n  data: ${quoted('recordType!' + r.name)},\n  columns: {\n${fs.filter(x => on.has(x.name)).map(x => `    a!gridColumn(\n      label: ${S.quote(x.label || x.name)},\n      sortField: ${f(x.name)},\n      value: fv!row[${f(x.name)}]\n    )`).join(',\n')}\n  },\n  pageSize: 10\n)`;
    const count = h('span', { role: 'status', class: 'muted' }), options = h('div', { class: 'opts' });
    const filter = input('', { type: 'search', 'aria-label': 'Find a column', placeholder: 'Find a column', oninput: draw });
    function sync() {
      count.textContent = `${on.size} of ${fs.length} selected`;
      picker.el.querySelector('footer .primary').disabled = !on.size;
    }
    function draw() {
      const q = filter.value.trim().toLowerCase();
      const matches = fs.filter(x => [x.label, x.name].some(v => v?.toLowerCase().includes(q)));
      fill(options, matches.map(x => h('label', {}, h('input', { type: 'checkbox', checked: on.has(x.name),
        onchange: e => { e.target.checked ? on.add(x.name) : on.delete(x.name); sync(); } }), x.label || x.name)),
        !matches.length && h('p', { class: 'muted' }, 'No matching columns'));
      sync();
    }
    const picker = dialog('Columns', [filter, h('div', { class: 'row' }, count,
      btn('Select all', () => { fs.forEach(x => on.add(x.name)); draw(); }, 'small'),
      btn('Clear all', () => { on.clear(); draw(); }, 'small')), options],
      [['Cancel', () => {}], ['Add grid', () => add(code(), at?.[0], at?.[1]), 'primary']]);
    draw(); filter.focus();
  }
  async function addRule(r, at) { const ps = (await api('GET', 'studio/objects/' + enc(r.uuid))).data.params || [], mine = n => o.data.params.find(p => p.name.toLowerCase() === n.toLowerCase()); add(`rule!${r.name}(${ps.map(p => `${p.name}: ${mine(p.name) ? 'ri!' + mine(p.name).name : 'null'}`).join(', ')})`, at?.[0], at?.[1]); }
  function templates() {
    const use = ([, , , code, cancel]) => { if (cancel && !o.data.params.some(p => p.name.toLowerCase() === 'cancel')) o.data.params.push({ name: 'cancel', type: 'Boolean', description: 'True when the person cancels' }); sel = null; edit(code, 0); drawData(); };
    const tile = (i, n, d, f) => h('button', { type: 'button', onclick: f }, icon(i), h('strong', {}, n), h('span', {}, d));
    const CATS = { Forms: [0, 1, 2], Pages: [3, 4], Examples: [5] }, box = h('div', { class: 'tiles' }), show = c => { [...bar.children].forEach(b => b.setAttribute('aria-pressed', String(b.textContent === c))); fill(box, c === 'Builders' ? tile('drawer', 'From a record type', 'A form or a read-only view of its fields', () => fromRecord().catch(e => toast(e.message, true))) : CATS[c].map(i => TEMPLATES[i]).map(x => tile(x[1], x[0], x[2], () => use(x)))); };
    const bar = h('div', { class: 'cfg-tabs', role: 'group', 'aria-label': 'Template categories' }, ['Forms', 'Pages', 'Examples', 'Builders'].map(c => h('button', { type: 'button', onclick: () => show(c) }, c))); show('Forms');
    return h('div', { class: 'templates' }, h('h2', {}, 'Select a template'), h('p', { class: 'muted' }, 'Or drag a component here from the palette.'), bar, box);
  }
  /** Builds a form or a read-only page from a record type's fields. */
  async function fromRecord() {
    const r = await pick('Build from a record type', x => x.kind === 'recordType'); if (!r) return;
    const d = (await api('GET', 'studio/objects/' + enc(r.uuid))).data, fs = d.fields.filter(x => !x.custom), on = new Set(fs.filter(x => !x.key).map(x => x.name)), how = select([['form', 'A form for entering values'], ['view', 'A read-only view']], 'form'), cols = select([['1', 'One column'], ['2', 'Two columns']], '2');
    dialog('Build from ' + r.name, [h('div', { class: 'two' }, field('Make', how), field('Layout', cols)), h('div', { class: 'lbl' }, 'Fields'), h('div', { class: 'opts cols2' }, fs.map(x => h('label', {}, h('input', { type: 'checkbox', checked: on.has(x.name), onchange: e => e.target.checked ? on.add(x.name) : on.delete(x.name) }), x.label || x.name)))], [['Cancel', () => {}], ['Build', () => {
      const name = r.name.replace(/\W+/g, '').replace(/^[A-Z]{2,4}(?=[A-Z][a-z])/, '').replace(/^./, c => c.toLowerCase()) || 'record', list = fs.filter(x => on.has(x.name)), edits = how.value === 'form'; if (!list.length) throw new Error('Choose at least one field');
      const one = x => { const t = typeName(x.type), v = `ri!${name}[${quoted(`recordType!${r.name}.fields.${x.name}`)}]`, l = S.quote(x.label || x.name); if (!edits) return `a!textField(label: ${l}, labelPosition: "ADJACENT", value: ${v}, readOnly: true)`; const c = { Integer: 'integerField', Decimal: 'floatingPointField', Date: 'dateField', DateTime: 'dateTimeField', Boolean: 'toggleField', User: 'pickerFieldUsers', Group: 'pickerFieldGroups' }[t] || 'textField'; return `a!${c}(label: ${l}, value: ${v}, saveInto: ${v}${/^picker/.test(c) ? ', maxSelections: 1' : ''})`; };
      const n = +cols.value, per = Math.ceil(list.length / n), col = l => `a!columnLayout(contents: {${l.map(one).join(', ')}})`, inner = n === 1 ? list.map(one).join(', ') : `a!columnsLayout(columns: {${Array.from({ length: n }, (_, i) => col(list.slice(i * per, i * per + per))).join(', ')}})`, sec = `a!sectionLayout(label: ${S.quote(r.name)}, contents: {${inner}})`;
      const code = S.format(edits ? `a!formLayout(label: ${S.quote('New ' + r.name)}, contents: {${sec}}, buttons: a!buttonLayout(primaryButtons: {a!buttonWidget(label: "Submit", submit: true, style: "SOLID")}, secondaryButtons: {a!buttonWidget(label: "Cancel", value: true, saveInto: ri!cancel, submit: true, validate: false, style: "OUTLINE")}))` : `{${sec}}`);
      const need = [{ name, type: '{urn:com:appian:recordtype:datatype}' + r.uuid, description: '' }, ...(edits ? [{ name: 'cancel', type: 'Boolean', description: 'True when the person cancels' }] : [])]; for (const p of need) if (!o.data.params.some(x => x.name.toLowerCase() === p.name.toLowerCase())) o.data.params.push(p);
      edit(code, 0); drawData();
    }, 'primary']]);
  }

  // Structure
  const shut = new Set();
  function drawTree() {
    if (tree.hidden) return; const all = S.components(src).filter(c => isPart(c.name) && c.name !== 'localVariables');
    const build = (from, to) => { const out = []; for (const c of all) if (c.s >= from && c.e <= to && !out.some(x => c.s < x.e && c.e <= x.e)) out.push(c); return out.map(c => { const a = S.args(src, [c.s, c.e]), l = S.literal(a.label ?? a.text ?? a.primaryText), k = build(c.s + 1, c.e - 1), key = c.s + c.name, on = sel?.[0] === c.s; return h('li', {}, h('div', { class: 'tree-row' + (on ? ' on' : '') }, k.length ? h('button', { type: 'button', class: 'twist', 'aria-label': shut.has(key) ? 'Expand' : 'Collapse', 'aria-expanded': String(!shut.has(key)), onclick: () => { shut.has(key) ? shut.delete(key) : shut.add(key); drawTree(); } }, icon(shut.has(key) ? 'chevron-right' : 'chevron-down')) : h('span', { class: 'twist' }), h('button', { type: 'button', class: 'tree-name', 'aria-current': on ? 'true' : null, draggable: !ro && 'true', ondragstart: e => { drag = { move: [c.s, c.e] }; e.dataTransfer.setData('text/plain', c.name); }, ondragend: () => { drag = null; clear(); }, onclick: () => { choose([c.s, c.e]); elsOf(sel)[0]?.scrollIntoView({ block: 'nearest' }); }, oncontextmenu: e => { if (ro) return; e.preventDefault(); choose([c.s, c.e]); actions({ x: e.clientX, y: e.clientY }); } }, title(c.name), l != null && l !== '' && h('span', { class: 'muted' }, ' ' + l))), k.length > 0 && !shut.has(key) && h('ul', {}, k)); }); };
    fill(tree, h('ul', { class: 'tree' }, build(0, src.length)), !all.length && h('p', { class: 'muted' }, 'Components appear here as you add them.')); tree.querySelector('.on')?.scrollIntoView({ block: 'nearest' });
  }

  // Settings of the selected component
  const raw = new Set(); let search = '', cfgTab = 'Content';
  function bindMenu(at, k, set) {
    const ps = o.data.params, locs = S.locals(src) || [], both = k === 'value' && 'saveInto' in (PARAMS[S.callName(src, sel)] || {}) && sel;
    const bound = x => S.setArgs(src, sel, both ? { value: x, saveInto: x } : { [k]: x });
    const use = x => () => both ? edit(bound(x), sel[0]) : set(x);
    const newInput = () => editRuleInput(st, null, (_, name) => use('ri!' + name)(), true)?.catch?.(e => toast(e.message, true));
    const newLocal = () => localBox(null, (name, value) => {
      const next = bound('local!' + name);
      const result = S.addLocalAt(next, name, value, sel[0]);
      edit(result.src, result.at);
    });
    const recs = ps.filter(p => /recordtype:datatype\}/.test(p.type) && !/\?list$/.test(p.type));
    popMenu(at, [both ? 'Show and save the same variable' : 'Use a variable', ...ps.filter(p => !recs.includes(p)).map(p => [null, 'ri!' + p.name, use('ri!' + p.name)]), ...locs.map(v => [null, 'local!' + v.name, use('local!' + v.name)]), ...recs.map(p => ['database', `A field of ri!${p.name}…`, async () => { const r = await api('GET', 'studio/objects/' + enc(p.type.split('}')[1])); const d = dialog('Field of ri!' + p.name, h('div', { class: 'pal' }, r.data.fields.map(f => h('button', { type: 'button', onclick: () => { d.close(); use(`ri!${p.name}[${quoted(`recordType!${r.name}.fields.${f.name}`)}]`)(); } }, f.label || f.name, h('span', { class: 'muted' }, typeName(f.type)))))); }]), !ps.length && !locs.length && [null, 'There are no inputs or variables yet', null], null, ['plus', 'New rule input…', newInput], ['plus', 'New local variable…', newLocal]]);
  }
  function drawProps() {
    const n = sel && S.callName(src, sel);
    if (!n) return fill(props, h('p', { class: 'muted' }, trying ? 'Preview is on. Turn it off to select components.' : 'Select a component to change its settings.'));
    const a = S.args(src, sel), def = { ...(PARAMS[n] || { label: 'text' }) }; def.showWhen = 'expr'; if (a.labelPosition == null && def.helpTooltip && a.helpTooltip == null && n === 'gridField') delete def.helpTooltip;
    const ind = t => /^[ \t]*/.exec(src.slice(src.lastIndexOf('\n', t - 1) + 1))[0], pad = '\n' + (Object.values(a).some(x => x.includes('\n')) ? ind(sel[0]) + '  ' : ''), shown = v => (v || '').replaceAll(pad, '\n');
    const set = (k, v) => { if (v != null && v === shown(a[k])) return; edit(S.setArg(src, sel, k, v?.replaceAll('\n', pad)), sel[0]); };
    for (const k of Object.keys(a)) if (!(k in def) && k !== INSIDE[n]) def[k] = 'expr';
    const crumbs = chain().length ? chain() : [{ s: sel[0], e: sel[1], name: n }], filter = input(search, { type: 'search', class: 'slim', placeholder: 'Search parameters', 'aria-label': 'Search parameters', oninput: e => { search = e.target.value; list(); } }), groups = h('div', {});
    const one = ([k, kind]) => {
      const v = a[k], lit = S.literal(v), fx = n + k, plain = v == null || (kind === 'bool' ? typeof lit === 'boolean' : kind === 'num' ? typeof lit === 'number' : typeof lit === 'string'), id = 'p-' + k, name = human(k);
      if (kind?.item) { const l = items(k, kind); if (l) return l; kind = 'expr'; }
      if ((k === 'stackWhen' || (n === 'gridField' && k === 'userFilters')) && !raw.has(fx)) { const p = k === 'stackWhen' ? stacking(v) : userFilters(v); if (p) return row(id, name, p, !ro && h('button', { type: 'button', class: 'fx', title: 'Use an expression', 'aria-pressed': 'false', onclick: () => { raw.add(fx); drawProps(); } }, 'fx'), null, k); }
      if (k === 'data' && def.choiceValue && !raw.has(fx) && !ro) {
        const choose = async () => {
          const r = await pick('Choose a record type', x => x.kind === 'recordType'); if (!r) return;
          const fs = (await api('GET', 'studio/objects/' + enc(r.uuid))).data.fields;
          const options = fs.map(f => [f.name, f.label || f.name]);
          const label = select(options, fs.find(f => typeName(f.type) === 'Text')?.name), value = select(options, fs.find(f => f.key)?.name);
          const ref = f => quoted('recordType!' + r.name + '.fields.' + f.value);
          dialog('Choices from ' + r.name, [field('Choice label', label), field('Choice value', value)], [['Cancel', () => {}], ['Apply', () => {
            edit(S.setArgs(src, sel, { data: quoted('recordType!' + r.name), choiceLabel: ref(label), choiceValue: ref(value), choiceLabels: null, choiceValues: null }), sel[0]);
          }, 'primary']]);
        };
        const manual = v && btn('Enter choices manually', () => edit(S.setArgs(src, sel, { data: null, choiceLabel: null, choiceValue: null, choiceLabels: '{}', choiceValues: '{}' }), sel[0]), 'small');
        return row(id, 'Data', btn(v || 'Choose a record type', choose, 'small', { id, 'aria-label': v || 'Choose a record type' }), btn('fx', () => { raw.add(fx); drawProps(); }, 'fx'), manual, k);
      }
      if (a.data && def.choiceValue && ['choiceLabels', 'choiceValues'].includes(k)) return null;
      if (k === 'choiceLabels') { const c = choices(a); if (c) return c; } if (k === 'choiceValues' && choices(a)) return null;
      if (k === 'showWhen') { const always = v == null && !raw.has(fx); return row(id, name, select([['1', 'Always show'], ['', 'Only show when…']], always ? '1' : '', { id, disabled: ro, onchange: e => { if (e.target.value) { raw.delete(fx); v == null ? drawProps() : set(k, null); } else { raw.add(fx); drawProps(); props.querySelector('[data-k=showWhen] textarea')?.focus(); } } }), null, !always && expr(k, v, name, 'ri!total > 100')); }
      const isRaw = kind === 'expr' || raw.has(fx) || !plain;
      const c = isRaw ? expr(k, v, name)
        : kind === 'bool' ? h('div', { class: 'seg', role: 'group', 'aria-labelledby': 'l-' + id }, [['Default', null], ['Yes', 'true'], ['No', 'false']].map(([l, x]) => h('button', { type: 'button', disabled: ro, 'aria-pressed': String((v == null ? null : String(lit)) === x), onclick: () => set(k, x) }, l)))
        : Array.isArray(kind) ? select([['', 'Default'], ...new Set([...kind, ...(lit ? [lit] : [])])].map(x => Array.isArray(x) ? x : [x, human(x.toLowerCase().replace(/_/g, ' '))]), lit ?? '', { id, disabled: ro, onchange: e => set(k, e.target.value ? S.quote(e.target.value) : null) })
        : kind === 'color' ? color(id, lit, x => set(k, x ? S.quote(x) : null)) : kind === 'icon' ? iconBox(id, lit, x => set(k, x ? S.quote(x) : null))
        : input(lit ?? '', { id, readonly: ro, inputmode: kind === 'num' ? 'numeric' : null, onchange: e => { const t = e.target.value; if (kind === 'num' && t && !/^\d+$/.test(t)) return toast('Enter a whole number', true); set(k, t ? (kind === 'num' ? t : S.quote(t)) : null); } });
      const isData = ['value', 'saveInto', 'selectionValue', 'selectionSaveInto'].includes(k);
      return row(id, name, c, [isData && !ro && h('button', { type: 'button', class: 'fx plain', title: 'Use a variable', 'aria-label': `Use a variable for ${name}`, onclick: e => bindMenu(e.currentTarget, k, x => set(k, x)) }, icon('link')), kind !== 'expr' && !ro && h('button', { type: 'button', class: 'fx', title: isRaw ? 'Use a plain value' : 'Use an expression', 'aria-pressed': String(isRaw), 'aria-label': `Use an expression for ${name}`, onclick: () => { if (isRaw && !plain) return toast('This is an expression. Clear it to use a plain value', true); raw.has(fx) ? raw.delete(fx) : raw.add(fx); drawProps(); props.querySelector(`[data-k="${k}"] :is(textarea,input,select)`)?.focus(); } }, 'fx')], null, k);
    };
    const expr = (k, v, name, hint) => exprEditor(shown(v), { id: 'p-' + k, label: name, compact: true, readonly: ro, placeholder: hint, vars: names, oncommit: x => set(k, x.trim() ? x : null) }).el;
    const row = (id, name, c, side, more, k) => h('div', { class: 'prop', data: { k: k || id.slice(2), n: name.toLowerCase() } }, h('div', { class: 'row' }, h('label', { for: id, id: 'l-' + id }, name), h('span', { class: 'row tight' }, side)), c, more);
    /** Columns, buttons, tabs and other parts, each opening its own settings. */
    const items = (k, kind) => {
      const l = S.listItems(src, sel, k); if (!l) return null;
      return h('div', { class: 'prop', data: { k, n: human(k).toLowerCase() } }, h('div', { class: 'row' }, h('span', { class: 'lab' }, human(k)), !ro && h('button', { type: 'button', class: 'fx plain', 'aria-label': `Add to ${human(k)}`, title: 'Add', onclick: () => { const s = sel[0], r = S.insertInto(src, sel, k, kind.code); r && edit(r.src, s); } }, icon('plus'))),
        h('ul', { class: 'items' }, l.map((s, i) => { const x = S.args(src, s), m = S.callName(src, s), t = S.literal(x.label ?? x.text), go2 = () => choose(s), mv = by => () => { const keepSel = sel[0], r = S.move(src, s, by); r && edit(r.src, keepSel); }; return h('li', {}, h('button', { type: 'button', class: 'item', onclick: go2 }, title(m), ' ', h('span', { class: 'muted' }, t || (x.label ? x.label : i + 1))), !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Actions for ${title(m)} ${t || i + 1}`, onclick: e => popMenu(e.currentTarget, [['pencil', 'Edit', go2], ['copy', 'Duplicate', () => { const k2 = sel[0], r = S.insertBeside(src, s, S.copy(src, s)); r && edit(r.src, k2); }], ['arrow-up', 'Move up', i > 0 && mv(-1)], ['arrow-down', 'Move down', i < l.length - 1 && mv(1)], ['trash', 'Delete', () => edit(S.remove(src, s), sel[0]), { danger: true }]]) }, icon('dots'))); })), !l.length && h('p', { class: 'muted' }, 'None yet.'));
    };
    const stacking = v => {
      const widths = ['PHONE', 'TABLET_PORTRAIT', 'TABLET_LANDSCAPE', 'DESKTOP_NARROW', 'DESKTOP', 'DESKTOP_WIDE'];
      const src = v?.trim() ?? (n === 'columnsLayout' ? '"PHONE"' : '"NEVER"');
      const values = src.startsWith('{') && src.endsWith('}') ? src.slice(1, -1).split(',') : [src];
      const on = new Set(values.map(S.literal));
      if ([...on].some(w => w !== 'NEVER' && !widths.includes(w))) return null;
      const write = () => {
        const checked = [...box.querySelectorAll('input:checked')].map(x => S.quote(x.value));
        set('stackWhen', checked.length ? '{' + checked.join(', ') + '}' : '"NEVER"');
      };
      const box = h('div', { class: 'uf-pick' }, widths.map(w => h('label', { class: 'one' },
        h('input', { type: 'checkbox', value: w, checked: on.has(w), disabled: ro, onchange: write }), human(w.toLowerCase().replaceAll('_', ' ')))),
        h('small', { class: 'muted' }, 'Clear all to keep one row at every width.'));
      return box;
    };
    /** A grid of records: tick which of the record type's user filters it shows. Anything else stays an expression. */
    const userFilters = v => {
      const rt = /recordType!([^'".,(){}]+)/.exec(a.data || '')?.[1]?.trim(); if (!rt) return null;
      const t = (v || '').trim(), on = new Set([...t.matchAll(/\.filters\.([^'",}]+?)['"]?\s*(?=[,}]|$)/g)].map(m => m[1].trim().toLowerCase()));
      if (t && !/^(null|\{\s*\})$/.test(t) && !on.size) return null;
      const box = h('div', { class: 'uf-pick' }, h('span', { class: 'muted' }, 'Loading…'));
      allNames().then(all => {
        const fs = all.find(x => x.kind === 'recordType' && x.name.toLowerCase() === rt.toLowerCase())?.filters || [];
        if (!fs.length) return fill(box, h('p', { class: 'muted' }, `${rt} has no user filters. Add them on the record type's User Filters page.`));
        const write = () => { const pick = [...box.querySelectorAll('input:checked')].map(x => quoted(`recordType!${rt}.filters.${x.value}`)); set('userFilters', pick.length ? `{${pick.join(', ')}}` : null); };
        fill(box, fs.map(f => h('label', { class: 'one' }, h('input', { type: 'checkbox', value: f.name, checked: on.has(String(f.name).toLowerCase()), disabled: ro, onchange: write }), f.name)));
      });
      return box;
    };
    /** Fixed choices as a small table; computed ones stay expressions. */
    const choices = x => {
      const lits = t => { const g = t && S.parse(t).find(q => q.ch === '{' && q.open === 0 && q.close === t.length - 1); if (!g) return t == null || /^(null|\{\s*\})$/.test(t) ? [] : null; const v = g.items.map(i => i.name ? undefined : t.slice(i.s, i.e)); return v.every(q => q !== undefined && S.literal(q) !== undefined) ? v : null; };
      const L = lits(x.choiceLabels), V = lits(x.choiceValues); if (!L || !V || L.length !== V.length || raw.has(n + 'choiceLabels')) return null;
      const write = (l, v) => edit(S.setArgs(src, sel, { choiceLabels: `{${l.join(', ')}}`, choiceValues: `{${v.join(', ')}}` }), sel[0]), num = V.every(q => typeof S.literal(q) === 'number');
      const put = (i, j, t) => { const l = [...L], v = [...V]; if (j) v[i] = num && /^-?\d+(\.\d+)?$/.test(t) ? t : S.quote(t); else { if (v[i] === l[i]) v[i] = S.quote(t); l[i] = S.quote(t); } write(l, v); };
      return h('div', { class: 'prop', data: { k: 'choiceLabels', n: 'choices labels values' } }, h('div', { class: 'row' }, h('span', { class: 'lab' }, 'Choices'), !ro && h('span', { class: 'row tight' }, h('button', { type: 'button', class: 'fx plain', title: 'Add a choice', 'aria-label': 'Add a choice', onclick: () => write([...L, S.quote('Option ' + (L.length + 1))], [...V, num ? String(Math.max(0, ...V.map(Number)) + 1) : S.quote('Option ' + (L.length + 1))]) }, icon('plus')), h('button', { type: 'button', class: 'fx', title: 'Use expressions', 'aria-label': 'Use expressions for the choices', onclick: () => { raw.add(n + 'choiceLabels'); drawProps(); } }, 'fx'))),
        h('table', { class: 'mini' }, h('thead', {}, h('tr', {}, h('th', {}, 'Label'), h('th', {}, 'Value'), h('th', {}))), h('tbody', {}, L.map((l, i) => h('tr', {}, h('td', {}, input(S.literal(l), { 'aria-label': `Label ${i + 1}`, readonly: ro, onchange: e => put(i, 0, e.target.value) })), h('td', {}, input(String(S.literal(V[i])), { 'aria-label': `Value ${i + 1}`, readonly: ro, onchange: e => put(i, 1, e.target.value) })), h('td', {}, !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove choice ${i + 1}`, onclick: () => write(L.filter((_, q) => q !== i), V.filter((_, q) => q !== i)) }, icon('times'))))))));
    };
    const list = () => {
      const t = search.toLowerCase(), es = Object.entries(def), of = g => es.filter(([p]) => groupOf(p) === g && (!t || human(p).toLowerCase().includes(t) || p.toLowerCase().includes(t))), have = GROUP_NAMES.filter(g => of(g).length);
      if (t) return fill(groups, have.length ? have.map(g => [h('h3', { class: 'cfg-h' }, g), of(g).map(one)]) : h('p', { class: 'muted' }, 'No parameter matches.'));
      const on = have.includes(cfgTab) ? cfgTab : have[0]; fill(groups, h('div', { class: 'cfg-tabs', role: 'group', 'aria-label': 'Parameters' }, have.map(g => h('button', { type: 'button', 'aria-pressed': String(g === on), onclick: () => { cfgTab = g; list(); } }, g))), h('div', { class: 'cfg' }, of(on).map(one)));
    };
    const alike = !ro && SWAP.find(l => l.includes(n)), swap = e => popMenu(e.currentTarget, ['Change to', ...alike.filter(x => x !== n).map(x => [null, title(x), () => { let s = src, at = sel; for (const k of Object.keys(S.args(s, at))) if (!(k in PARAMS[x]) && k !== 'showWhen') { s = S.setArg(s, at, k, null); at = [at[0], S.components(s).find(c => c.s === at[0]).e]; } edit(s.slice(0, at[0]) + s.slice(at[0]).replace('a!' + n, 'a!' + x), at[0]); }])]);
    const active = document.activeElement, back = props.contains(active) && active.closest?.('[data-k]')?.dataset.k, sc = props.parentNode?.scrollTop;
    fill(props, h('div', { class: 'cfg-bar' }, h('nav', { 'aria-label': 'Selected component' }, crumbs.slice(-3, -1).map(c => [h('button', { type: 'button', onclick: () => choose([c.s, c.e]) }, title(c.name)), ' / ']), h('strong', {}, title(n))), alike && h('button', { type: 'button', class: 'icon-btn', title: 'Change to a similar component', 'aria-label': 'Change component type', onclick: swap }, icon('swap')), h('button', { type: 'button', class: 'icon-btn', title: 'Edit as expression', 'aria-label': 'Edit as expression', onclick: act.code }, icon('code')), !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Component actions', title: 'Actions', onclick: e => actions(e.currentTarget) }, icon('dots'))), h('div', { class: 'cfg-find' }, h('div', { class: 'find' }, filter, icon('search'))), groups);
    list(); if (sc != null && props.parentNode) props.parentNode.scrollTop = sc; if (back) groups.querySelector(`[data-k="${back}"] :is(input,textarea,select,button)`)?.focus({ preventScroll: true });
  }
  const color = (id, v, set) => { const hex = /^#[0-9a-f]{6}$/i.test(v || ''), pickC = h('input', { type: 'color', value: hex ? v : '#3d5a99', 'aria-label': 'Choose a colour', disabled: ro, onchange: e => set(e.target.value.toUpperCase()) }); return h('div', { class: 'color' }, pickC, input(v ?? '', { id, readonly: ro, placeholder: 'Default', list: 'pp-colors', onchange: e => set(e.target.value.trim()) }), h('datalist', { id: 'pp-colors' }, COLORS.map(c => h('option', { value: c })))); };
  const iconBox = (id, v, set) => h('div', { class: 'color' }, h('span', { class: 'icon-show' }, v && icon(v)), input(v ?? '', { id, readonly: ro, placeholder: 'None', onchange: e => set(e.target.value.trim()) }), !ro && h('button', { type: 'button', class: 'btn small', onclick: () => iconPick(set) }, 'Browse'));

  // Rule inputs and local variables, with their current values
  const val = v => v == null ? h('i', {}, 'null') : v?.$long != null ? `${v.$long} items` : typeof v === 'object' && !('$obj' in v) && !('$date' in v) && !('$dt' in v) && !('$dec' in v) && !('$interval' in v) ? (Array.isArray(v) ? `List, ${v.length} item${v.length === 1 ? '' : 's'}` : 'Map') : plainText(v).slice(0, 80);
  const seeValue = (n, v, more) => dialog(n, [more, h('pre', { class: 'out' }, JSON.stringify(v, (_, x) => x && typeof x === 'object' && '$obj' in x ? `${x.$obj}: ${x.label}` : x?.$date ?? x?.$dt ?? x?.$dec ?? x, 2) ?? 'null')], []);
  function drawData() {
    const ls = S.locals(src) || [], has = (d, n) => vars[d]?.[n.toLowerCase()];
    fill(data, inputsPanel(st, { vars: vars.ri || {}, show: val, see: seeValue, changed: (from, to) => { if (from && to && from !== to) { src = S.rename(src, 'ri', from, to); ed.value = src; tests[to] = tests[from]; } keep(); preview(); drawData(); } }),
      pane('Local Variables', !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Add local variable', title: 'New local variable', onclick: () => localBox(null) }, icon('plus-circle')), ls.length ? h('table', { class: 'mini' }, h('thead', {}, h('tr', {}, h('th', {}, 'Name'), h('th', {}, 'Value'))), h('tbody', {}, ls.map(v => h('tr', {}, h('td', {}, h('button', { type: 'button', class: 'linkish', onclick: () => localBox(v) }, v.name)), h('td', {}, valueButton(v.name, val(has('local', v.name)), () => seeValue('local!' + v.name, has('local', v.name), h('p', {}, h('code', {}, v.value || 'null'))))))))) : h('p', { class: 'muted' }, 'None. Use them for values that change while the page is open.')));
  }
  function localBox(v, bind) {
    const n = input(v?.name || '', { readonly: ro }), e = exprEditor(v?.value || '', { label: 'Value', height: '180px', readonly: ro, vars: names });
    const d = dialog(v ? 'local!' + v.name : 'New local variable', [field('Name', n), h('div', { class: 'f' }, h('div', { class: 'lbl' }, 'Value'), e.el)], ro ? [] : [...(v ? [['Delete', () => { if (S.tokensUse(src, 'local', v.name) > 1) throw new Error('This variable is still used. Remove it from the interface first'); edit(S.setLocal(src, v.name), -1); }, 'danger']] : []), ['Cancel', () => {}], [v ? 'Done' : 'Add', () => { if (!/^[A-Za-z_]\w*$/.test(n.value)) throw new Error('Use letters, numbers and _'); if ((S.locals(src) || []).some(x => x.name.toLowerCase() === n.value.toLowerCase() && x.name !== v?.name)) throw new Error('That name is taken'); if (bind) return bind(n.value, e.value); if (!src.trim()) src = '{}'; const keepSel = sel && S.copy(src, sel); edit(S.setLocal(src, v?.name ?? null, n.value, e.value), -1); if (keepSel) sel = null; drawData(); }, 'primary']]); if (!v) n.focus(); return d;
  }
  const openTest = () => testBox(st, tests, () => { preview(); });

  // Frame
  const search2 = input('', { type: 'search', class: 'slim', placeholder: 'Search components', 'aria-label': 'Search components', oninput: () => drawPal() }), pal = h('div', {}); let tab = 'Components', rules = null;
  const tile = (name, i, d, payload, f) => h('button', { type: 'button', draggable: !ro && 'true', disabled: ro, title: d || null, onclick: f, ondragstart: e => { drag = payload; e.dataTransfer.setData('text/plain', name); e.dataTransfer.effectAllowed = 'copy'; }, ondragend: () => { drag = null; clear(); } }, icon(i), h('span', {}, name));
  async function drawPal() {
    const t = search2.value.toLowerCase(), hit = n => n.toLowerCase().includes(t); search2.hidden = tab === 'Structure'; tree.hidden = tab !== 'Structure'; pal.hidden = tab === 'Structure'; if (tab === 'Structure') return drawTree();
    if (tab === 'Components') return fill(pal, Object.entries(PALETTE).map(([g, l]) => { const m = l.filter(x => hit(title(x[0])) || hit(g)); return m.length > 0 && h('details', { class: 'group', open: true }, h('summary', {}, g), h('div', { class: 'tiles2' }, m.map(([n, i, code]) => tile(title(n), i, null, code === 'grid' ? { grid: true } : { code }, () => code === 'grid' ? newGrid().catch(e => toast(e.message, true)) : add(code))))); }), t && !Object.entries(PALETTE).some(([g, l]) => hit(g) || l.some(x => hit(title(x[0])))) && h('p', { class: 'muted' }, 'Nothing matches.'));
    if (tab === 'Patterns') { const l = PATTERNS.filter(x => hit(x[0])); return fill(pal, h('div', { class: 'tiles2 tall' }, l.map(([n, i, d, code]) => tile(n, i, d, { code }, () => add(code)))), !l.length && h('p', { class: 'muted' }, 'Nothing matches.')); }
    rules ??= (await api('GET', 'studio/names')).filter(x => x.kind === 'interface' && x.uuid !== o.uuid); if (tab !== 'Design Library') return; const l = rules.filter(x => hit(x.name)).slice(0, 100);
    fill(pal, h('p', { class: 'muted' }, 'Interfaces you can reuse in this one.'), h('div', { class: 'tiles2 names' }, l.map(x => tile(x.name, 'form', x.description, { rule: x }, () => addRule(x).catch(e => toast(e.message, true))))), !l.length && h('p', { class: 'muted' }, rules.length ? 'Nothing matches.' : 'Other interfaces appear here.'));
  }
  const tabs = h('div', { class: 'cfg-tabs', role: 'group', 'aria-label': 'Palette' }), setTab = x => { tab = x; fill(tabs, ['Components', 'Patterns', 'Design Library'].map(y => h('button', { type: 'button', 'aria-pressed': String(y === tab), onclick: () => setTab(y) }, y))); treeBtn.setAttribute('aria-pressed', String(tab === 'Structure')); drawPal().catch(() => {}); };
  const treeBtn = h('button', { type: 'button', class: 'icon-btn', title: 'Structure of this interface', 'aria-label': 'Structure', onclick: () => setTab(tab === 'Structure' ? 'Components' : 'Structure') }, icon('tree'));
  const left = h('div', { class: 'pane flush' }, h('div', { class: 'pane-h' }, h('h2', { class: 'grow' }, 'Palette'), treeBtn), tabs, h('div', { class: 'pal-in' }, h('div', { class: 'find' }, search2, icon('search')), pal, tree)), right = h('div', { class: 'pane flush' }, metrics, data, config, performancePane), stage = h('div', { class: 'stage' }, problem, frame), code = h('div', { class: 'code-pane', hidden: true }, ed.el), s1 = splitter(left, 'palette', 'right', 170, 420), s2 = splitter(right, 'config', 'left', 260, 620), s3 = splitter(code, 'code', 'right', 320, 1200), a1 = handle(left, 'right', 'palette'), a2 = handle(right, 'left', 'configuration');
  const seg = h('div', { class: 'modes', role: 'group', 'aria-label': 'Mode' }, [['design', 'Design mode', 'cursor'], ['code', 'Expression mode', 'code']].map(([m, l, i]) => h('button', { type: 'button', data: { m }, 'aria-label': l, 'aria-pressed': String(m === mode), title: l + ' (Ctrl+M switches)', onclick: () => setMode(m) }, icon(i))));
  const left2 = () => { const off = trying || mode === 'code'; left.hidden = s1.hidden = a1.hidden = off; };
  const tryIn = h('input', { type: 'checkbox', class: 'switch', onchange: () => { trying = tryIn.checked; if (trying) sel = null; left2(); live ? live.redraw() : null; mark(); drawProps(); } }), tryBtn = h('label', { class: 'one try', title: 'Use the interface as a person would' }, tryIn, 'Preview');
  function setMode(m) { mode = m; for (const b of seg.children) b.setAttribute('aria-pressed', String(b.dataset.m === m)); code.hidden = s3.hidden = m !== 'code'; left2(); live?.redraw(); mark(); drawProps(); if (m === 'code') ed.ta.focus({ preventScroll: true }); }
  // How it would look: in a site's colours, and on other screens
  let wide = '', site = ''; const look = s => { const b = brand(s); canvas.className = canvas.className.replace(/ ?br-\S+/g, '') + ' ' + b.cls; for (const k of ['--accent', '--accent-ink']) b.vars[k] ? canvas.style.setProperty(k, b.vars[k]) : canvas.style.removeProperty(k); };
  const brandMenu = async e => { const at = e.currentTarget, { sites } = await api('GET', 'home'); popMenu(at, ['Preview branding', [site ? null : 'check', 'Papillon’s own', () => { site = ''; look({}); }], ...sites.map(s => [site === s.url ? 'check' : null, s.name, async () => { look((await api('GET', 'site/' + enc(s.url))).style); site = s.url; }])]); };
  const widthMenu = e => popMenu(e.currentTarget, ['Preview width', ...WIDTHS.map(([l, w]) => [wide === l || (!wide && !w) ? 'check' : null, l + (w ? ` (${w})` : ''), () => { wide = w ? l : ''; frame.style.width = w ? w + 'px' : ''; frame.classList.toggle('sized', !!w); frame.classList.toggle('phone', w === 390 || w === 844); mark(); }])]);
  const loadCase = c => () => { for (const k of Object.keys(tests)) delete tests[k]; Object.assign(tests, structuredClone(c.inputs)); preview(); }, caseMenu = e => popMenu(e.currentTarget, [['pencil', 'Configure Test Values…', openTest, { key: 'Ctrl+Enter' }], st.tests.cases.length > 0 && null, st.tests.cases.length > 0 && 'Test scenarios', ...st.tests.cases.map(c => ['play', c.name + (c.default ? ' (default)' : ''), loadCase(c)])]);
  fill(st.center, seg, tryBtn, h('button', { type: 'button', class: 'icon-btn', title: 'Preview branding', 'aria-label': 'Preview branding', 'aria-haspopup': 'menu', onclick: run(brandMenu) }, icon('palette')), h('button', { type: 'button', class: 'icon-btn', title: 'Preview width', 'aria-label': 'Preview width', 'aria-haspopup': 'menu', onclick: widthMenu }, icon('phone')));
  fill(st.tools, h('span', { class: 'split-btn' }, btn('Test', openTest, '', { title: 'Set rule inputs (Ctrl+Enter)' }), h('button', { type: 'button', class: 'btn', 'aria-label': 'Test scenarios', 'aria-haspopup': 'menu', onclick: caseMenu }, icon('chevron-down'))), h('button', { type: 'button', class: 'btn sq', title: 'Reset to the starting values', 'aria-label': 'Reset the preview', onclick: () => preview() }, icon('reset')));
  s3.hidden = true; fill(body, h('div', { class: 'panes' }, left, s1, a1, code, s3, stage, a2, s2, right)); setTab('Components');
  stage.addEventListener('scroll', () => mark()); new ResizeObserver(() => mark()).observe(canvas);
  drawData(); preview();
}
/** A window with every icon. */
export function iconPick(set) { const q = input('', { type: 'search', placeholder: 'Find an icon', 'aria-label': 'Find an icon' }), out = h('div', { class: 'icons' }), draw = () => fill(out, ICONS().filter(n => n.includes(q.value.toLowerCase())).map(n => h('button', { type: 'button', title: n, 'aria-label': n, onclick: () => { d.close(); set(n); } }, icon(n), h('span', {}, n)))), d = dialog('Icons', [q, out], [], 'big'); q.oninput = draw; draw(); q.focus(); }
