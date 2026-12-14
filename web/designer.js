// Interface designer: palette, live preview, structure tree and properties, all editing one expression.
import { fill, h, api, icon, btn, select, toast, dialog, go } from './core.js';
import { runScreen } from './render.js';
import { exprEditor, inputsPanel, testInputs, pick } from './studio.js';
import * as S from './source.js';

const F = (t, x = '') => `a!${t}(\n  label: "${t.replace(/Field$/, '').replace(/([a-z])([A-Z])/g, '$1 $2').replace(/^./, c => c.toUpperCase())}",\n  value: null,\n  saveInto: null${x}\n)`;
const CH = ',\n  choiceLabels: {"Option 1", "Option 2"},\n  choiceValues: {1, 2}';
const PALETTE = {
  Layouts: [['Section', 'list', 'a!sectionLayout(\n  label: "Section",\n  contents: {}\n)'], ['Columns', 'table', 'a!columnsLayout(\n  columns: {\n    a!columnLayout(contents: {}),\n    a!columnLayout(contents: {})\n  }\n)'], ['Card', 'file', 'a!cardLayout(\n  contents: {}\n)'], ['Box', 'folder', 'a!boxLayout(\n  label: "Box",\n  contents: {}\n)'], ['Side by side', 'minus', 'a!sideBySideLayout(\n  items: {\n    a!sideBySideItem(item: a!richTextDisplayField(value: "Left")),\n    a!sideBySideItem(item: a!richTextDisplayField(value: "Right"))\n  }\n)'], ['Tabs', 'folder', 'a!tabLayout(\n  tabs: {\n    a!tabItem(label: "First", contents: {}),\n    a!tabItem(label: "Second", contents: {})\n  }\n)'], ['Form', 'file', 'a!formLayout(\n  label: "Form",\n  contents: {},\n  buttons: a!buttonLayout(\n    primaryButtons: a!buttonWidget(label: "Submit", submit: true, style: "SOLID")\n  )\n)']],
  Inputs: [['Text', 'pencil', F('textField')], ['Paragraph', 'comment', F('paragraphField')], ['Whole number', 'plus', F('integerField')], ['Decimal', 'plus', F('floatingPointField')], ['Date', 'calendar', F('dateField')], ['Date and time', 'clock', F('dateTimeField')], ['Dropdown', 'chevron-down', F('dropdownField', CH + ',\n  placeholder: "Choose"')], ['Radio buttons', 'check', F('radioButtonField', CH)], ['Checkboxes', 'check', F('checkboxField', CH)], ['Switch', 'check', F('toggleField')], ['Person', 'user', F('pickerFieldUsers')], ['File upload', 'upload', F('fileUploadField')]],
  Display: [['Rich text', 'pencil', 'a!richTextDisplayField(\n  labelPosition: "COLLAPSED",\n  value: a!richTextItem(text: "Text", style: "STRONG")\n)'], ['Heading', 'flag', 'a!headingField(text: "Heading", size: "MEDIUM")'], ['Link', 'link', 'a!linkField(\n  links: a!safeLink(label: "Link", uri: "https://example.com")\n)'], ['Tag', 'flag', 'a!tagField(\n  tags: a!tagItem(text: "Tag", backgroundColor: "#3D5A99")\n)'], ['Progress bar', 'minus', 'a!progressBarField(label: "Progress", percentage: 40)'], ['Milestones', 'arrow-right', 'a!milestoneField(steps: {"First", "Second", "Third"}, active: 2)'], ['Message', 'info', 'a!messageBanner(primaryText: "Message", backgroundColor: "INFO")'], ['Line', 'minus', 'a!horizontalLine()']],
  'Data and charts': [['Grid', 'table', null, 'grid'], ['Column chart', 'bar-chart', 'a!columnChartField(\n  label: "Chart",\n  categories: {"A", "B", "C"},\n  series: a!chartSeries(label: "Series", data: {3, 5, 2})\n)'], ['Bar chart', 'bar-chart', 'a!barChartField(\n  label: "Chart",\n  categories: {"A", "B", "C"},\n  series: a!chartSeries(label: "Series", data: {3, 5, 2})\n)'], ['Line chart', 'bar-chart', 'a!lineChartField(\n  label: "Chart",\n  categories: {"A", "B", "C"},\n  series: a!chartSeries(label: "Series", data: {3, 5, 2})\n)'], ['Pie chart', 'bar-chart', 'a!pieChartField(\n  label: "Chart",\n  series: {\n    a!chartSeries(label: "A", data: 3),\n    a!chartSeries(label: "B", data: 5)\n  }\n)']],
  Buttons: [['Buttons', 'play', 'a!buttonArrayLayout(\n  buttons: {\n    a!buttonWidget(label: "Button", style: "OUTLINE")\n  }\n)'], ['Button', 'play', 'a!buttonWidget(label: "Button", style: "OUTLINE")']],
};
/** Which argument holds a container's children. */
const INSIDE = { sectionLayout: 'contents', cardLayout: 'contents', boxLayout: 'contents', columnLayout: 'contents', formLayout: 'contents', tabItem: 'contents', headerContentLayout: 'contents', pane: 'contents', wizardStep: 'contents', buttonArrayLayout: 'buttons', sideBySideItem: 'item' };
const POS = ['ABOVE', 'ADJACENT', 'COLLAPSED', 'JUSTIFIED'], T = 'text', E = 'expr', B = 'bool', N = 'num';
const IN = { label: T, labelPosition: POS, instructions: T, value: E, saveInto: E, required: B, readOnly: B, disabled: B, validations: E }, CHO = { choiceLabels: E, choiceValues: E }, DISP = { label: T, labelPosition: POS, instructions: T };
const PROPS = {
  sectionLayout: { label: T, labelColor: T, isCollapsible: B, isInitiallyCollapsed: B }, cardLayout: { style: T, link: E, showShadow: B, showBorder: B, padding: ['NONE', 'EVEN_LESS', 'LESS', 'STANDARD', 'MORE'], decorativeBarPosition: ['NONE', 'TOP', 'BOTTOM', 'START', 'END'], decorativeBarColor: T }, boxLayout: { label: T, style: T }, columnsLayout: { alignVertical: ['TOP', 'MIDDLE', 'BOTTOM'] }, columnLayout: { width: ['AUTO', 'EXTRA_NARROW', 'NARROW', 'MEDIUM', 'WIDE'] }, formLayout: { label: T, instructions: T, validations: E }, sideBySideItem: { width: ['AUTO', 'MINIMIZE'] }, tabItem: { label: T, icon: T },
  textField: { ...IN, placeholder: T, characterLimit: N }, paragraphField: { ...IN, placeholder: T, height: ['SHORT', 'MEDIUM', 'TALL'], characterLimit: N }, integerField: { ...IN, placeholder: T }, floatingPointField: { ...IN, placeholder: T }, dateField: IN, dateTimeField: IN, toggleField: { ...IN, choiceLabel: T }, dropdownField: { ...IN, ...CHO, placeholder: T }, radioButtonField: { ...IN, ...CHO, choiceLayout: ['STACKED', 'COMPACT'] }, checkboxField: { ...IN, ...CHO, choiceLayout: ['STACKED', 'COMPACT'] }, pickerFieldUsers: { ...IN, maxSelections: N }, fileUploadField: { ...IN, maxSelections: N },
  richTextDisplayField: { ...DISP, value: E, align: ['LEFT', 'CENTER', 'RIGHT'] }, headingField: { text: T, size: ['SMALL', 'MEDIUM', 'LARGE'], color: T }, linkField: { ...DISP, links: E }, tagField: { ...DISP, tags: E }, progressBarField: { ...DISP, percentage: E, color: T }, milestoneField: { ...DISP, steps: E, active: E }, messageBanner: { primaryText: T, secondaryText: T, backgroundColor: ['INFO', 'SUCCESS', 'WARN', 'ERROR'] },
  gridField: { label: T, data: E, columns: E, pageSize: N, initialSorts: E, selectable: B, selectionValue: E, selectionSaveInto: E, showSearchBox: B, emptyGridMessage: T }, buttonWidget: { label: T, style: ['SOLID', 'OUTLINE', 'GHOST', 'LINK'], color: T, icon: T, value: E, saveInto: E, submit: B, validate: B, disabled: B, confirmMessage: T }, buttonArrayLayout: { align: ['START', 'CENTER', 'END'] },
  columnChartField: { ...DISP, categories: E, series: E }, barChartField: { ...DISP, categories: E, series: E }, lineChartField: { ...DISP, categories: E, series: E }, pieChartField: { ...DISP, series: E },
};
const NAMES = { value: 'Value', saveInto: 'Save into', showWhen: 'Show when', readOnly: 'Read only', labelPosition: 'Label position' };
const human = p => NAMES[p] || p.replace(/([a-z])([A-Z])/g, '$1 $2').toLowerCase().replace(/^./, c => c.toUpperCase());
const fromRule = cid => cid.split('/').slice(1).some(s => /^\d+$/.test(s.split(':')[0]));

export function designer(st, body) {
  const { o } = st, ro = !st.can, tests = {}, past = [], future = [];
  let src = o.data.definition || '', sel = null, want = null, mode = 'design', seq = 0, live = null, timer = null, idx = x => x;
  const canvas = h('div', { class: 'canvas screen' }), props = h('div', {}), tree = h('ul', { class: 'tree' }), problem = h('div', {});
  const ed = exprEditor(src, { readonly: ro, height: 'calc(100vh - 180px)', vars: () => (o.data.params || []).map(p => 'ri!' + p.name), onchange: v => { src = v; changed(); } });
  ed.el.hidden = true;
  const changed = () => { st.change.expression = src; st.touch(); clearTimeout(timer); timer = setTimeout(preview, 350); };
  st.failed = e => { ed.problem(e.message); };
  /** Applies an edit made through the designer. `at` selects the component that starts there. */
  const edit = (next, at) => { if (next == null || next === src) return; past.push(src); if (past.length > 100) past.shift(); future.length = 0; src = next; ed.value = src; want = at ?? sel?.[0] ?? null; st.change.expression = src; st.touch(); preview(); };
  const undo = (a, b) => { if (!a.length) return; b.push(src); src = a.pop(); ed.value = src; sel = null; want = null; st.change.expression = src; st.touch(); preview(); };

  async function preview() {
    const n = ++seq, text = src;
    try {
      const r = text.trim() ? await api('POST', 'screen', { kind: 'preview', expression: text, inputs: testInputs(st, tests) }) : { ui: null };
      if (n !== seq) return;
      fill(problem); ed.note('No problems'); live?.stop(); idx = S.byteIndex(text);
      live = runScreen(canvas, r, { design: true, inspect: () => mode === 'design', go: { to: () => toast('Links don’t leave the preview'), recordPath: () => '#' }, done: () => toast('The form would be submitted'), drawn });
      if (!canvas.children.length) fill(canvas, h('p', { class: 'empty' }, 'Drag a component here, or choose one from the left.'));
    } catch (e) { if (n !== seq) return; const p = e.at ? text.slice(0, S.byteIndex(text)(e.at[0])).split('\n').length : null, m = e.message + (p ? ` (line ${p})` : ''); fill(problem, h('p', { class: 'notice' }, 'This can’t be shown: ' + m)); ed.problem(m); }
  }
  const spanOf = el => { const [a, b] = el.dataset.span.split(',').map(Number); return [idx(a), idx(b)]; };
  /** The nearest component written in this interface, not one inside a called rule. */
  const own = t => { for (let e = t.closest?.('[data-cid]'); e && canvas.contains(e); e = e.parentElement?.closest('[data-cid]')) if (e.dataset.span && !fromRule(e.dataset.cid) && S.callName(src, spanOf(e))) return e; return null; };
  function drawn() {
    if (want != null) { const e = [...canvas.querySelectorAll('[data-span]')].find(x => !fromRule(x.dataset.cid) && spanOf(x)[0] === want); if (e) sel = spanOf(e); want = null; }
    mark(); drawTree(); drawProps();
  }
  const els = () => sel ? [...canvas.querySelectorAll('[data-span]')].filter(x => !fromRule(x.dataset.cid) && spanOf(x)[0] === sel[0] && spanOf(x)[1] === sel[1]) : [];
  const mark = () => { canvas.querySelectorAll('.picked').forEach(x => x.classList.remove('picked')); els().forEach(x => x.classList.add('picked')); };
  const choose = s => { sel = s; mark(); drawTree(); drawProps(); };

  canvas.addEventListener('click', e => { if (mode !== 'design') return; e.preventDefault(); e.stopPropagation(); const t = own(e.target); choose(t ? spanOf(t) : null); }, true);
  let dragged = null, drop = null;
  const clear = () => canvas.querySelectorAll('.drop-before,.drop-after,.drop-in').forEach(x => x.classList.remove('drop-before', 'drop-after', 'drop-in'));
  canvas.addEventListener('dragover', e => { if (dragged == null) return; e.preventDefault(); clear(); const t = own(e.target); drop = null; if (!t) return; const r = t.getBoundingClientRect(), y = (e.clientY - r.top) / r.height, n = S.callName(src, spanOf(t)); drop = [t, INSIDE[n] && y > .2 && y < .8 ? 'in' : y < .5 ? 'before' : 'after']; t.classList.add('drop-' + drop[1]); });
  canvas.addEventListener('dragleave', e => { if (!canvas.contains(e.relatedTarget)) { clear(); drop = null; } });
  canvas.addEventListener('drop', e => { e.preventDefault(); clear(); if (dragged == null) return; const code = dragged; dragged = null; add(code, drop && spanOf(drop[0]), drop?.[1]); drop = null; });

  /** Puts new code into the interface, next to or inside `to`. */
  function add(code, to = sel, how) {
    if (!src.trim()) return edit('{\n  ' + code.replace(/\n/g, '\n  ') + '\n}', 4);
    if (!to) {
      // Nothing chosen: use the form's contents, or the end of the list
      const g = S.parse(src)[0].items[0], first = g && [g.s, g.e], name = first && S.callName(src, first);
      if (/^\{\s*\}$/.test(src.trim())) return edit('{\n  ' + code.replace(/\n/g, '\n  ') + '\n}', 4);
      if (INSIDE[name]) { to = first; how = 'in'; }
      else if (src.trim()[0] === '{') { const l = S.parse(src).find(x => x.ch === '{'), last = l.items.at(-1); to = [last.s, last.e]; how = 'after'; }
      else if (name && name !== 'localVariables') { to = first; how = 'after'; }
      else return toast('Select a component first, so Studio knows where to add this', true);
    }
    const n = S.callName(src, to); how ??= INSIDE[n] && n !== 'sideBySideItem' ? 'in' : 'after';
    const r = how === 'in' ? S.insertInto(src, to, INSIDE[n], code) : S.insertBeside(src, to, code, how !== 'before');
    if (!r) return toast('Studio can’t add a component there. Use the expression view', true);
    edit(r.src, r.at);
  }
  async function newGrid() {
    const r = await pick('Show records of', x => x.kind === 'recordType'); if (!r) return;
    const d = (await api('GET', 'studio/objects/' + r.uuid)).data, f = n => `'recordType!${r.name}.fields.${n}'`;
    add(`a!gridField(\n  label: "${d.plural}",\n  data: 'recordType!${r.name}',\n  columns: {\n${d.fields.filter(x => !x.custom).slice(0, 5).map(x => `    a!gridColumn(\n      label: "${x.label || x.name}",\n      sortField: ${f(x.name)},\n      value: fv!row[${f(x.name)}]\n    )`).join(',\n')}\n  },\n  pageSize: 10\n)`);
  }

  function drawTree() {
    // Built from the source, so hidden components are listed too
    const groups = S.parse(src), calls = groups.filter(g => g.ch === '(').map(g => { const m = /a!([A-Za-z_]\w*)\s*$/.exec(src.slice(Math.max(0, g.open - 80), g.open)); return m && [g.open - m[0].length, g.close + 1, m[1]]; }).filter(c => c && (PROPS[c[2]] || /Layout$|Field$|Item$|Widget$|Column$/.test(c[2]))).sort((a, b) => a[0] - b[0]);
    const build = (from, to) => { const out = []; for (let i = 0; i < calls.length; i++) { const c = calls[i]; if (c[0] < from || c[1] > to || out.some(o => c[0] < o[1])) continue; out.push(c); } return out.map(c => { const l = S.literal(S.args(src, c).label ?? S.args(src, c).text), k = build(c[0] + 1, c[1] - 1); return h('li', {}, h('button', { type: 'button', class: sel?.[0] === c[0] ? 'on' : '', 'aria-current': sel?.[0] === c[0] ? 'true' : null, onclick: () => { choose([c[0], c[1]]); els()[0]?.scrollIntoView({ block: 'nearest' }); } }, c[2].replace(/(Layout|Field|Widget)$/, ''), l != null && l !== '' && h('span', { class: 'muted' }, ' ' + l)), k.length > 0 && h('ul', { class: 'tree' }, k)); }); };
    fill(tree, ...build(0, src.length));
  }
  const raw = new Set();
  function drawProps() {
    const n = sel && S.callName(src, sel);
    if (!n) return fill(props, h('h2', {}, 'Interface'), h('p', { class: 'muted' }, 'Select a component to change its properties.'), inputsPanel(st, tests, preview));
    const a = S.args(src, sel), def = { ...(PROPS[n] || { label: T }), showWhen: E }, at = S.siblings(src, sel);
    const ind = t => /^[ \t]*/.exec(src.slice(src.lastIndexOf('\n', t - 1) + 1))[0];
    // Long values are shown without the indentation they have in the source
    const pad = '\n' + (Object.values(a).some(x => x.includes('\n')) ? ind(sel[0]) + '  ' : ''), shown = v => (v || '').replaceAll(pad, '\n');
    const set = (k, v) => { if (v != null && v === shown(a[k])) return; edit(S.setArg(src, sel, k, v?.replaceAll('\n', pad)), sel[0]); };
    for (const k of Object.keys(a)) if (!(k in def) && k !== INSIDE[n]) def[k] = E;
    fill(props, h('h2', {}, human(n.replace(/(Layout|Field|Widget)$/, ''))), !ro && h('div', { class: 'row', style: { gap: '4px' } }, [['arrow-up', 'Move up', () => { const r = S.move(src, sel, -1); r && edit(r.src, r.at); }, !at || !at[0]], ['arrow-down', 'Move down', () => { const r = S.move(src, sel, 1); r && edit(r.src, r.at); }, !at || at[0] === at[1] - 1], ['copy', 'Duplicate', () => { const r = S.insertBeside(src, sel, src.slice(...sel).replaceAll('\n' + /^[ \t]*/.exec(src.slice(src.lastIndexOf('\n', sel[0] - 1) + 1))[0], '\n')); r && edit(r.src, r.at); }], ['trash', 'Delete', () => { const s = sel; sel = null; edit(S.remove(src, s), -1); }]].map(([i, l, f, off]) => h('button', { type: 'button', class: 'icon-btn', title: l, 'aria-label': l, disabled: off, onclick: f }, icon(i)))),
      ...Object.entries(def).map(([k, kind]) => {
        const v = a[k], lit = S.literal(v), key = n + k, isRaw = kind === E || raw.has(key) || (v != null && (kind === B ? typeof lit !== 'boolean' : kind === N ? typeof lit !== 'number' : typeof lit !== 'string')), id = 'p-' + k;
        const c = isRaw ? h('textarea', { id, rows: Math.min(8, (v || '').split('\n').length), readonly: ro, value: shown(v), placeholder: 'Expression', spellcheck: 'false', onchange: e => set(k, e.target.value) })
          : kind === B ? select([['', 'Not set'], ['true', 'Yes'], ['false', 'No']], v == null ? '' : String(lit), { id, disabled: ro, onchange: e => set(k, e.target.value || null) })
          : Array.isArray(kind) ? select([['', 'Default'], ...new Set([...kind, ...(lit ? [lit] : [])])], lit ?? '', { id, disabled: ro, onchange: e => set(k, e.target.value ? S.quote(e.target.value) : null) })
          : h('input', { id, type: 'text', readonly: ro, value: lit ?? '', inputmode: kind === N ? 'numeric' : null, onchange: e => { const t = e.target.value; if (kind === N && t && !/^\d+$/.test(t)) return toast('Enter a whole number', true); set(k, t ? (kind === N ? t : S.quote(t)) : null); } });
        return h('div', { class: 'prop' }, h('div', { class: 'row' }, h('label', { for: id }, human(k)), kind !== E && !ro && h('button', { type: 'button', class: 'fx', 'aria-pressed': String(isRaw), 'aria-label': `Use an expression for ${human(k)}`, onclick: () => { if (isRaw && v != null && !(kind === B ? typeof lit === 'boolean' : lit !== undefined)) return toast('This is an expression. Clear it to use a plain value', true); raw.has(key) ? raw.delete(key) : raw.add(key); drawProps(); document.getElementById(id)?.focus(); } }, 'fx')), c);
      }));
  }

  const pal = h('div', {}, Object.entries(PALETTE).map(([g, l]) => h('div', {}, h('h2', {}, g), h('div', { class: 'pal' }, l.map(([name, i, code, special]) => h('button', { type: 'button', draggable: code ? 'true' : null, disabled: ro, onclick: () => special === 'grid' ? newGrid().catch(e => toast(e.message, true)) : add(code), ondragstart: e => { dragged = code; e.dataTransfer.setData('text/plain', name); e.dataTransfer.effectAllowed = 'copy'; }, ondragend: () => { dragged = null; clear(); } }, icon(i), name))))));
  const left = h('div', { class: 'pane' }, pal), tabBtn = (l, f, on) => h('button', { type: 'button', 'aria-pressed': String(!!on), onclick: e => { for (const x of e.currentTarget.parentNode.children) x.setAttribute('aria-pressed', String(x === e.currentTarget)); f(); } }, l);
  left.prepend(h('div', { class: 'ed-tabs', style: { marginBottom: '8px' } }, tabBtn('Components', () => { pal.hidden = false; tree.hidden = true; }, true), tabBtn('Structure', () => { pal.hidden = true; tree.hidden = false; drawTree(); }))); tree.hidden = true; left.append(tree);
  const show = m => () => { mode = m; canvas.parentNode.hidden = m === 'code'; ed.el.hidden = m !== 'code'; if (m !== 'code') { sel = m === 'try' ? null : sel; mark(); drawProps(); } };
  const right = h('div', { class: 'pane' }, props);
  fill(body, h('div', { class: 'panes' }, left, h('div', { class: 'stage' }, h('div', { class: 'row', style: { marginBottom: '12px', justifyContent: 'space-between' } }, h('div', { class: 'ed-tabs' }, tabBtn('Design', show('design'), true), tabBtn('Try it', show('try')), tabBtn('Expression', show('code'))), !ro && h('div', { class: 'row' }, btn('Undo', () => undo(past, future), 'small'), btn('Redo', () => undo(future, past), 'small'))), problem, h('div', {}, canvas), ed.el), right));
  preview();
}
