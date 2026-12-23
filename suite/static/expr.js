import { term } from './terms.js';
// Expression editor: colours, suggestions, help, checking and formatting over a plain text area.
import { fill, h, icon, dialog, input, api, popMenu, toast, select, field, table, stay, onPage } from './core.js';
import { DOCS } from './docs.js';
import { PARAMS } from './components.js';
import * as S from './source.js';

let nameCache = null, cat = null;
// The next person to sign in on this page can see other objects
addEventListener('papillon-cleared', () => { nameCache = null; });
/** Rules, constants and record types, with their inputs and fields. Forgotten whenever something is saved. */
export const allNames = () => nameCache ??= api('GET', 'studio/names').catch(e => { nameCache = null; throw e; });
export const forgetNames = () => { nameCache = null; };
export const catalog = () => cat ??= api('GET', 'studio/catalog').catch(e => { cat = null; throw e; });
export const refOf = o => o.kind === 'constant' ? 'cons!' + o.name : o.kind === 'recordType' ? quoted('recordType!' + o.name) : 'rule!' + o.name;
export const quoted = s => /^[\w!.]+$/.test(s) ? s : `'${s.replaceAll("'", "''")}'`;
const KINDS = { rule: 'rule', interface: 'interface', constant: 'constant', decision: 'decision', integration: 'integration', recordType: 'record type' };

const TOK = /(\/\*[\s\S]*?(?:\*\/|$))|("(?:[^"]|"")*(?:"|$))|('(?:[^']|'')*(?:'|$)|#"[^"]*")|\b((?:a|fn)![A-Za-z_]\w*)|\b((?:rule|cons|ri|local|fv|pv|ac|pp|tp|rv|rf|http|save|recordType|type)![\w.]*)|\b(\d+(?:\.\d+)?)\b|([(){}[\],:])/g;
const CLS = [, 'c', 's', 'd', 'f', 'd', 'n', 'k'];

/** The inputs of a function, component or rule: {name, inputs, text}. */
async function signature(name) {
  const lc = name.toLowerCase(), [c, names] = await Promise.all([catalog(), allNames()]);
  if (/^rule!/i.test(name)) { const o = names.find(x => x.params && 'rule!' + x.name.toLowerCase() === lc); return o && { name: 'rule!' + o.name, inputs: o.params.map(p => p.name), types: o.params.map(p => p.type), text: o.description }; }
  const d = DOCS.get(lc.replace(/^fn!/, '')); if (d) return d;
  const bare = lc.replace(/^a!/, ''), k = Object.keys(PARAMS).find(x => x.toLowerCase() === bare);
  if (k) return { name: 'a!' + k, inputs: Object.keys(PARAMS[k]).concat('showWhen'), text: '' };
  const b = c.builders.find(x => x.name.toLowerCase() === bare);
  return b ? { name: 'a!' + b.name, inputs: b.params, text: '' } : null;
}
let charWidth = 0;
const chars = () => { if (!charWidth) { const s = document.body.appendChild(h('pre', { class: 'code', style: { position: 'absolute', visibility: 'hidden', font: '13px/1.6 ui-monospace, "Cascadia Code", Menlo, monospace' } }, 'x'.repeat(100))); charWidth = s.getBoundingClientRect().width / 100 || 7.8; s.remove(); } return charWidth; };

/**
 * Makes an editor. Options: readonly, height (tall editor with line numbers and tools), compact (a property),
 * hint, label, vars() (names to suggest), onchange(text), oncommit(text) (leaving a compact editor), check (default true).
 */
// Asks the AI service for an expression from a description. The designer reads it and decides
async function aiDraft(current, kind, use) {
  const here = onPage(); let status;
  try { status = await api('GET', 'studio/ai'); }
  catch (e) { toast(e.message, true); return; }
  here();
  if (!status.enabled) {
    dialog(`${term('assistant')} is turned off`, 'Ask an administrator to configure an AI provider before drafting. Nothing was sent.', [['OK', () => {}]]);
    return;
  }
  const ask = h('textarea', { rows: 4, 'aria-label': 'What should it do?', placeholder: current.trim() ? 'Describe the change, e.g. also show the request date' : 'Describe it, e.g. a grid of open requests with a status filter' });
  const out = h('pre', { class: 'ai-draft', hidden: true, tabindex: 0, 'aria-label': 'Draft' }), note = h('p', { class: 'muted', role: 'status' });
  // Optional: a picture or PDF of a paper form to build from
  const file = h('input', { type: 'file', accept: status.pictureDisabled ? '.pdf,.docx' : '.pdf,.png,.jpg,.jpeg,.gif,.webp,.docx', 'aria-label': 'Form attachment (optional)' });
  const attachment = h('div', { class: 'draft-file' });
  let draft = null, request = 0;
  file.onchange = () => {
    request++;
    const f = file.files[0];
    draft = null; out.hidden = true; note.textContent = ''; fill(attachment);
    if (!f) return;
    if (/\.(png|jpe?g|gif|webp)$/i.test(f.name) && (status.pictureDisabled || f.size > status.pictureMiB * 1048576)) {
      file.value = ''; note.textContent = status.pictureDisabled || 'Choose a picture up to ' + status.pictureMiB + ' MiB'; return;
    }
    if (f.size > 8 << 20) { file.value = ''; note.textContent = 'Choose a file up to 8 MiB'; return; }
    const remove = h('button', { type: 'button', class: 'btn small', onclick: () => {
      file.value = ''; file.onchange(); file.focus();
    } }, 'Remove');
    fill(attachment, h('span', { role: 'status' }, f.name), remove);
    if (/^image\/(png|jpeg|gif|webp)$/.test(f.type)) {
      const reader = new FileReader();
      reader.onload = () => {
        if (file.files[0] === f) attachment.prepend(h('img', { src: reader.result, alt: 'Form preview' }));
      };
      reader.readAsDataURL(f);
    }
  };
  const document64 = async () => {
    const f = file.files?.[0]; if (!f) return null;
    return encodeDocument(f);
  };
  dialog(current.trim() ? `Draft or explain with ${term('assistant')}` : `Draft with ${term('assistant')}`, [h('label', {}, 'What should it do?'), ask, h('label', { class: 'muted' }, 'Build from a form (optional). ', status.pictureDisabled || 'Pictures up to ' + status.pictureMiB + ' MiB', file), attachment, note, out, h('p', { class: 'muted' }, 'The description, the current expression, any file you attach and the names of objects you can see go to the AI service. Nothing is saved until you use the draft and save.')], [
    ['Cancel', () => {}],
    current.trim() && ['Explain', async () => {
      const mine = ++request;
      note.textContent = 'Reading…'; out.hidden = true; draft = null;
      try {
        const r = await api('POST', 'studio/ai/draft', { mode: 'explain', current, kind });
        if (mine !== request) return false;
        out.textContent = r.explanation; out.hidden = false;
        note.textContent = `${r.model}, ${r.inputTokens} tokens in, ${r.outputTokens} out. The explanation can be wrong: check it against the expression.`;
      } catch (e) { if (mine === request) note.textContent = e.message; }
      return false;
    }],
    ['Draft', async () => {
      const mine = ++request;
      draft = null; note.textContent = 'Drafting…'; out.hidden = true;
      try {
        const r = await api('POST', 'studio/ai/draft', { prompt: ask.value, current, kind, document: await document64() });
        if (mine !== request) return false;
        draft = r.expression; out.textContent = r.expression; out.hidden = false;
        note.textContent = (r.error ? `It doesn't parse: ${r.error.message}. ` : '') + `${r.model}, ${r.inputTokens} tokens in, ${r.outputTokens} out.`;
      } catch (e) { if (mine === request) note.textContent = e.message; }
      return false;
    }],
    ['Use this draft', () => { if (draft == null) { note.textContent = 'Draft something first'; return false; } use(draft); }, 'primary'],
  ].filter(Boolean));
  ask.focus();
}
export function exprEditor(value, o = {}) {
  const tall = !!o.height, pre = h('pre', { 'aria-hidden': 'true' }), nums = tall && h('pre', { class: 'gutter', 'aria-hidden': 'true' });
  const ta = h('textarea', { spellcheck: 'false', autocapitalize: 'off', 'aria-label': o.label || 'Expression', id: o.id, value: value || '', readonly: o.readonly, wrap: 'off', placeholder: o.placeholder });
  const leave = 'Press Escape then Tab to leave the editor.';
  if (tall && !o.readonly) ta.setAttribute('aria-description', leave);
  const idle = o.hint || (tall ? 'Ctrl+Space shows suggestions. ' + (o.readonly ? '' : leave) : ''), foot = h('div', { class: 'editor-foot', role: 'status' }, idle), pop = h('ul', { class: 'pop suggest', hidden: true, role: 'listbox' });
  const pane = h('div', { class: 'editor-text' }, pre, ta), inner = h('div', { class: 'editor-in' }, nums, pane), bar = h('div', { class: 'editor-bar' }), findBar = h('div', { class: 'editor-find', role: 'group', hidden: true });
  const el = h('div', { class: 'editor' + (tall ? ' tall' : '') + (o.compact ? ' compact' : ''), style: { height: o.height } }, tall && !o.readonly && bar, findBar, inner, foot);
  let bad = null, timer = null, problem = null, quiet = false, committed = ta.value;
  // A quote or comment can change the colour of later lines. Scan the whole
  // expression but replace only the tokens that actually changed.
  let painted = [], brackets = new Map(), marked = [];
  const highlight = () => {
    for (const node of marked) node.classList.remove('matched', 'unmatched');
    marked = [];
    if (ta.selectionStart !== ta.selectionEnd || document.activeElement !== ta) return;
    const hit = brackets.get(ta.selectionStart) || brackets.get(ta.selectionStart - 1);
    if (!hit) return;
    for (const i of [hit.index, hit.partner]) if (i != null) {
      const node = pre.childNodes[i];
      node.classList.add(hit.partner == null ? 'unmatched' : 'matched');
      marked.push(node);
    }
  };
  ta.addEventListener('selectionchange', highlight);
  ta.addEventListener('focus', highlight);
  ta.addEventListener('blur', highlight);
  const paint = () => {
    const t = ta.value, out = [], stack = []; let at = 0;
    brackets = new Map();
    for (const m of t.matchAll(TOK)) {
      if (m.index > at) out.push(['', t.slice(at, m.index)]);
      if (m[7] && !',:'.includes(m[7])) {
        const ch = m[7], item = { index: out.length, ch };
        brackets.set(m.index, item);
        if ('([{'.includes(ch)) stack.push(item);
        else {
          const open = stack.pop();
          if (open && '([{'.indexOf(open.ch) === ')]}'.indexOf(ch)) {
            open.partner = item.index; item.partner = open.index;
          }
        }
      }
      out.push([CLS[m.findIndex((x, i) => i && x !== undefined)], m[0]]);
      at = m.index + m[0].length;
    }
    out.push(['', t.slice(at) + '\n']);
    const same = (a, b) => a[0] === b[0] && a[1] === b[1];
    let start = 0, old = painted.length, end = out.length;
    while (start < old && start < end && same(painted[start], out[start])) start++;
    while (old > start && end > start && same(painted[old - 1], out[end - 1])) { old--; end--; }
    const before = pre.childNodes[old] || null, fragment = document.createDocumentFragment();
    for (let i = start; i < end; i++) {
      const [cls, value] = out[i];
      fragment.append(cls ? h('span', { class: 'hl-' + cls }, value) : value);
    }
    for (let i = start; i < old; i++) (before ? before.previousSibling : pre.lastChild).remove();
    pre.insertBefore(fragment, before);
    painted = out; highlight();
    if (nums) {
      const n = t.split('\n').length;
      while (nums.childElementCount > n) nums.lastChild.remove();
      for (let i = nums.childElementCount; i < n; i++) nums.append(h('span', {}, i + 1 + '\n'));
      nums.querySelector('.bad')?.classList.remove('bad');
      if (bad) nums.children[bad - 1]?.classList.add('bad');
    }
  };
  const say = (m, cls = '') => { foot.className = 'editor-foot ' + cls; fill(foot, m); el.classList.toggle('wrong', cls === 'bad'); };
  const goto = line => { const s = ta.value.split('\n').slice(0, line - 1).join('\n').length + (line > 1 ? 1 : 0); ta.focus(); ta.setSelectionRange(s, s); inner.scrollTop = (line - 4) * 20.8; inner.scrollLeft = 0; };
  const fail = (m, line) => {
    if (Array.isArray(line)) line = ta.value.slice(0, S.byteIndex(ta.value)(line[0])).split('\n').length;
    problem = m; bad = line || null; paint();
    say(line ? [h('button', { type: 'button', class: 'linkish', onclick: () => goto(line) }, `Line ${line}`), ': ', m] : m, 'bad');
  };
  const clear = () => { problem = null; bad = null; say(idle); };
  async function check() {
    if (o.check === false) return; const t = ta.value; if (!t.trim()) return clear();
    const [r] = await api('POST', 'studio/parse', { expressions: [t.replace(/^(\s*)=/, '$1 ')] }); if (t !== ta.value) return;
    if (r) fail(r.message, r.at); else if (problem) { clear(); paint(); }
  }
  const changed = () => { if (problem) clear(); if (!findBar.hidden) findBar.refresh(); paint(); clearTimeout(timer); timer = setTimeout(() => check().catch(() => {}), 600); o.onchange?.(ta.value); };
  /** Typing through the browser keeps its own undo working. */
  const put = (s, e, t, a = s + t.length, b = a) => {
    ta.focus(); ta.setSelectionRange(s, e); quiet = true;
    if (!(t === '' && s === e) && !document.execCommand(t === '' ? 'delete' : 'insertText', false, t)) { ta.setRangeText(t, s, e); changed(); }
    quiet = false; ta.setSelectionRange(a, b);
  };
  let request = 0, suggestTimer;
  const hide = () => { request++; clearTimeout(suggestTimer); pop.hidden = true; };
  const place = () => { const at = ta.selectionStart, before = ta.value.slice(0, at).split('\n'), r = pane.getBoundingClientRect(); return [r.left + parseFloat(getComputedStyle(ta).paddingLeft) + before.at(-1).length * chars(), r.top + parseFloat(getComputedStyle(ta).paddingTop) + before.length * 20.8]; };

  async function suggest(force) {
    hide();
    const mine = request;
    if (document.activeElement !== ta || ta.selectionStart !== ta.selectionEnd || o.readonly) return;
    const at = ta.selectionStart, text = ta.value, before = text.slice(0, at), rec = /'?recordType!([^'"(),[\]{}:\n]*)$/i.exec(before), m = rec || /[A-Za-z_][\w!.]*$/.exec(before);
    if (!force && (!m || /[\w!]/.test(text[at] || ''))) return;
    if (!force) for (const token of text.matchAll(TOK)) {
      if (token.index >= at) break;
      if ((token[1] || token[2]) && token.index + token[0].length >= at) return;
    }
    const w = (m?.[0] || '').toLowerCase().replace(/^'/, ''); if (!force && !/!/.test(w) && w.length < 2) return hide();
    const [c, names] = await Promise.all([catalog(), allNames()]); if (mine !== request) return;
    let list = [];
    if (rec && /\./.test(rec[1])) {
      // Walk along relationships to the record type whose fields to offer
      const parts = rec[1].split('.'); let r = names.find(x => x.kind === 'recordType' && x.name.toLowerCase() === parts[0].toLowerCase()), i = 1;
      for (; r && parts[i]?.toLowerCase() === 'relationships' && i + 2 < parts.length; i += 2) { const q = r.relationships.find(x => x.name.toLowerCase() === parts[i + 1].toLowerCase()); r = q && names.find(x => x.uuid === q.target); }
      const base = 'recordType!' + parts.slice(0, i).join('.');
      if (r) list = [...r.fields.map(f => [quoted(`${base}.fields.${f.name}`), f.type]), ...r.relationships.map(q => [quoted(`${base}.relationships.${q.name}`), 'relationship'])];
    } else {
      const call = S.callAt(text, at), sig = call && call.inName && await signature(call.name);
      if (sig) list.push(...sig.inputs.filter(i => /^\w+$/.test(i) && !call.used.some(u => u.toLowerCase() === i.toLowerCase())).map(i => [i + ': ', 'input']));
      const own = [...new Set([...text.matchAll(/\blocal!\w+/g)].map(x => x[0]))].filter(x => x.toLowerCase() !== w);
      list.push(...(o.vars?.() || []).map(v => Array.isArray(v) ? v : [v, 'variable']), ...own.map(x => [x, 'variable']), ...['fv!item', 'fv!index', 'fv!row', 'fv!identifier', 'save!value'].map(x => [x, 'variable']),
        ...names.map(x => [refOf(x), KINDS[x.kind]]), ...c.components.map(x => ['a!' + x, 'component']), ...[...DOCS.values()].map(d => [d.name, d.group.toLowerCase()]), ...c.builders.map(x => ['a!' + x.name, 'data']), ...c.functions.map(x => [x, 'function']));
    }
    const current = () => mine === request && document.activeElement === ta && at === ta.selectionStart && at === ta.selectionEnd && text === ta.value;
    if (!current()) return;
    const seen = new Set(), fits = (x, f) => f(x[0].toLowerCase().replace(/^'/, ''));
    const uniq = list.filter(x => { const k = x[0].toLowerCase(); return !seen.has(k) && seen.add(k); });
    const l = [...uniq.filter(x => fits(x, n => n.startsWith(w))), ...(w.length > 1 ? uniq.filter(x => fits(x, n => !n.startsWith(w) && n.includes(w))) : [])].slice(0, 50);
    if (!l.length || (l.length === 1 && l[0][0].toLowerCase() === w)) return hide();
    const s = at - (m?.[0].length || 0), end = at + (rec && text[at] === "'" ? 1 : 0);
    const use = x => { if (!current()) return hide(); hide(); const fn = /^(component|rule|interface|integration|decision|lists|looping|logic|text|dates|conversion|numbers|data|saving|people|web apis|function)$/.test(x[1]) && text[at] !== '('; put(s, end, x[0] + (fn ? '()' : ''), s + x[0].length + (fn ? 1 : 0)); };
    fill(pop, l.map((x, i) => h('li', {}, h('button', { type: 'button', tabindex: -1, role: 'option', 'aria-selected': String(force && !i), onmousedown: e => { e.preventDefault(); use(x); } }, h('span', {}, x[0]), h('small', {}, x[1])))));
    Object.assign(pop, { _use: use, _l: l, _i: force ? 0 : -1 }); (el.closest('dialog') || document.body).append(pop);
    const [x, y] = place(), low = y + 270 > innerHeight; Object.assign(pop.style, { position: 'fixed', left: Math.max(8, Math.min(innerWidth - 380, x - w.length * chars())) + 'px', top: low ? 'auto' : y + 'px', bottom: low ? innerHeight - y + 22 + 'px' : 'auto' }); pop.hidden = false; pop.scrollTop = 0;
  }
  async function help() {
    if (problem || document.activeElement !== ta) return; const c = S.callAt(ta.value, ta.selectionStart), s = c && await signature(c.name); if (problem || document.activeElement !== ta) return;
    if (!s) return say(idle);
    const on = c.arg ? s.inputs.findIndex(i => i.toLowerCase() === c.arg.toLowerCase()) : Math.min(c.index, s.inputs.length - 1);
    say([h('code', {}, s.name, '(', s.inputs.slice(0, 24).map((i, k) => [k ? ', ' : '', k === on ? h('b', {}, i + (s.types ? ': ' + s.types[k] : '')) : i]), s.inputs.length > 24 && ', …', ')'), s.text && h('span', {}, '  ', s.text)]);
  }
  const lines = f => {
    const [a, b] = S.selectedLines(ta.value, ta.selectionStart, ta.selectionEnd), out = f(ta.value.slice(a, b));
    if (out == null) return toast('This already has a comment inside', true);
    put(a, b, out, a, a + out.length);
  };
  const tidy = () => { const f = S.format(ta.value); if (f === ta.value) return toast('Nothing to tidy'); put(0, ta.value.length, f, 0); };
  const comment = () => lines(S.toggleComments);
  function finder(withReplace) {
    findBar.setAttribute('aria-label', withReplace && !o.readonly ? 'Find and replace' : 'Find');
    const selected = ta.value.slice(ta.selectionStart, ta.selectionEnd).split('\n')[0];
    const q = input(selected || findBar._q || '', { 'aria-label': 'Find', placeholder: 'Find' });
    const r = input('', { 'aria-label': 'Replace with', placeholder: 'Replace with' });
    const n = h('span', { class: 'muted', role: 'status' });
    const hits = () => {
      // Case folding the entire expression can shift offsets (for example İ).
      const literal = q.value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const out = literal ? Array.from(ta.value.matchAll(new RegExp(literal, 'giu')), m => m.index) : [];
      n.textContent = literal ? `${out.length} found` : '';
      findBar._q = q.value;
      return out;
    };
    const next = back => {
      const l = hits(); if (!l.length) return;
      const at = ta.selectionStart, i = back ? l.findLast(x => x < at) ?? l.at(-1) : l.find(x => x >= ta.selectionEnd) ?? l[0];
      ta.setSelectionRange(i, i + q.value.length);
      n.textContent = `${l.length} found, ${l.indexOf(i) + 1} of ${l.length}`;
      const before = ta.value.slice(0, i).split('\n');
      inner.scrollTop = (before.length - 5) * 20.8;
      inner.scrollLeft = Math.max(0, before.at(-1).length * chars() - inner.clientWidth / 3);
    };
    const shut = () => { findBar.hidden = true; ta.focus(); };
    const one = () => {
      if (hits().includes(ta.selectionStart) && ta.selectionEnd - ta.selectionStart === q.value.length)
        put(ta.selectionStart, ta.selectionEnd, r.value);
      next();
    };
    const all = () => {
      const l = hits(); if (!l.length) return;
      let t = '', p = 0;
      for (const i of l) { t += ta.value.slice(p, i) + r.value; p = i + q.value.length; }
      put(0, ta.value.length, t + ta.value.slice(p), 0);
      hits(); toast(`${l.length} replaced`);
    };
    const b = (i, l, f) => h('button', { type: 'button', class: 'icon-btn', title: l, 'aria-label': l, onclick: f }, icon(i));
    // put() uses native editing for undo and temporarily focuses the expression.
    const stay = fn => e => { fn(); e.currentTarget.focus(); };
    fill(findBar, q, n, b('arrow-up', 'Previous', () => next(true)), b('arrow-down', 'Next', () => next()),
      withReplace && !o.readonly && [r, h('button', { type: 'button', class: 'btn small', onclick: stay(one) }, 'Replace'),
        h('button', { type: 'button', class: 'btn small', onclick: stay(all) }, 'Replace all')], b('times', 'Close find', shut));
    findBar.onkeydown = e => {
      if (e.key === 'Escape') { e.stopPropagation(); e.preventDefault(); shut(); }
      else if (e.key === 'Enter' && e.target === q) { e.preventDefault(); next(e.shiftKey); q.focus(); }
      else if (e.key === 'Enter' && e.target === r) { e.preventDefault(); one(); r.focus(); }
    };
    findBar.hidden = false; q.oninput = hits; hits(); q.focus(); q.select();
    findBar.close = shut; findBar.next = next; findBar.refresh = hits;
  }
  const commit = () => { if (o.oncommit && ta.value !== committed) { committed = ta.value; o.oncommit(ta.value); } };
  const grow = () => {
    if (o.compact) commit();
    const big = exprEditor(ta.value, { ...o, compact: false, id: null, height: '56vh', onchange: null, oncommit: null });
    dialog(o.label || 'Expression', big.el, [['Cancel', () => {}], ...(o.readonly ? [] : [['Done', () => { put(0, ta.value.length, big.value, 0); commit(); }, 'primary']])], 'big'); big.ta.focus();
  };
  ta.addEventListener('input', e => {
    hide(); changed();
    if (!quiet && !e.isComposing && e.inputType === 'insertText') suggestTimer = setTimeout(() => suggest(false).catch(() => {}), 120);
  });
  ta.addEventListener('pointerdown', hide);
  ta.addEventListener('blur', () => { free = false; hide(); if (!problem) say(idle); commit(); if (!tall && ta.value.trim()) check().catch(() => {}); });
  inner.addEventListener('scroll', hide);
  ta.addEventListener('click', async e => {
    if (!(e.ctrlKey || e.metaKey)) return;
    // Ctrl+click opens the object under the pointer
    const at = ta.selectionStart, t = ta.value, m = [...t.matchAll(/'(?:rule|cons|recordType)![^']+'|\b(?:rule|cons|recordType)![\w]+/gi)].find(x => x.index <= at && x.index + x[0].length >= at); if (!m) return;
    const n = m[0].replace(/'/g, '').toLowerCase(), x = (await allNames()).find(y => { const r = refOf(y).replace(/'/g, '').toLowerCase(); return n === r || n.startsWith(r + '.'); }); if (x) open('/papillon/suite/design/object/' + encodeURIComponent(x.uuid), '_blank', 'noopener');
  });
  for (const k of ['keyup', 'click', 'focus']) ta.addEventListener(k, () => help().catch(() => {}));
  let free = false;
  ta.addEventListener('keydown', e => {
    if (e.isComposing) return hide();
    const ctrl = e.ctrlKey || e.metaKey;
    if (!pop.hidden) {
      if (e.key === 'Escape') { e.stopPropagation(); e.preventDefault(); return hide(); }
      if (!ctrl && !e.shiftKey && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
        e.preventDefault();
        const step = e.key === 'ArrowDown' ? 1 : -1;
        pop._i = ((pop._i < 0 && step < 0 ? 0 : pop._i) + step + pop._l.length) % pop._l.length;
        for (const [i, b] of [...pop.querySelectorAll('button')].entries()) {
          b.setAttribute('aria-selected', String(i === pop._i));
          if (i === pop._i) b.scrollIntoView({ block: 'nearest' });
        }
        return;
      }
      // Automatic suggestions do not claim Enter or Tab until explicitly selected.
      if (pop._i >= 0 && !ctrl && !e.shiftKey && (e.key === 'Enter' || e.key === 'Tab')) {
        e.preventDefault(); return pop._use(pop._l[pop._i]);
      }
    }
    hide();
    if (!findBar.hidden && e.key === 'Escape') { e.stopPropagation(); e.preventDefault(); return findBar.close(); }
    if (!findBar.hidden && e.key === 'F3') { e.preventDefault(); return findBar.next(e.shiftKey); }
    if (o.readonly) { if (ctrl && ['f', 'h'].includes(e.key) && tall) { e.preventDefault(); finder(false); } return; }
    if (e.key === ' ' && ctrl) { e.preventDefault(); suggest(true).catch(() => {}); }
    else if (ctrl && e.shiftKey && e.key.toLowerCase() === 'f') { e.preventDefault(); tidy(); }
    else if (ctrl && e.key === '/') { e.preventDefault(); comment(); }
    else if (ctrl && tall && (e.key === 'f' || e.key === 'h')) { e.preventDefault(); finder(true); }
    else if (e.key === 'Escape' && tall && !free) {
      // Keep a containing dialog open for the following Tab. A second Escape closes it.
      e.preventDefault(); e.stopPropagation(); free = true; if (!problem) say(leave);
    }
    // Escape then Tab leaves the editor, so the keyboard is never trapped
    else if (e.key === 'Tab' && tall && !free && !ctrl) { e.preventDefault(); const multi = ta.value.slice(ta.selectionStart, ta.selectionEnd).includes('\n'); if (e.shiftKey) lines(t => t.replace(/^ {1,2}/gm, '')); else if (multi) lines(t => t.replace(/^/gm, '  ')); else put(ta.selectionStart, ta.selectionEnd, '  '); }
    else if (e.key === 'Enter' && o.compact && !e.shiftKey && !ta.value.includes('\n')) { e.preventDefault(); commit(); }
    else if (e.key === 'Enter') { e.preventDefault(); const s = ta.selectionStart, line = ta.value.slice(0, s).split('\n').at(-1), opens = /[({[]\s*$/.test(line), ind = /^\s*/.exec(line)[0] + (opens ? '  ' : ''), close = opens && /^\s*[)}\]]/.test(ta.value.slice(ta.selectionEnd)); put(s, ta.selectionEnd, '\n' + ind + (close ? '\n' + ind.slice(2) : ''), s + 1 + ind.length); }
    else { const pair = { '(': ')', '{': '}', '[': ']', '"': '"' }[e.key], [a, b] = [ta.selectionStart, ta.selectionEnd]; if (pair && !ctrl && a !== b) { e.preventDefault(); put(a, b, e.key + ta.value.slice(a, b) + pair, a + 1, b + 1); } }
    if (e.key !== 'Escape') free = false;
  });
  if (tall && !o.readonly) {
    const t = (i, l, f, key) => h('button', { type: 'button', class: 'tool', title: l + (key ? ` (${key})` : ''), onclick: f }, icon(i), l);
    fill(bar, t('list', 'Format', tidy, 'Ctrl+Shift+F'), t('comment', 'Comment', comment, 'Ctrl+/'), t('search', 'Find', () => finder(true), 'Ctrl+F'), t('code', 'Functions', () => functions(x => put(ta.selectionStart, ta.selectionEnd, x))), t('database', 'Query', () => queryBuilder(ta, put)), t('file', 'Objects', e => objectsMenu(e.currentTarget, x => put(ta.selectionStart, ta.selectionEnd, x))), o.ai !== false && t('sparkle', term('assistant'), () => aiDraft(ta.value, o.kind, x => put(0, ta.value.length, x)), 'Draft or explain'), o.vars && t('bolt', 'Variables', e => { const v = o.vars(); popMenu(e.currentTarget, v.length ? v.map(x => Array.isArray(x) ? x[0] : x).map(x => [null, x, () => put(ta.selectionStart, ta.selectionEnd, x)]) : [[null, 'There are no variables yet', null]]); }));
  } else if (!tall) el.append(h('button', { type: 'button', class: 'grow-btn', title: 'Open in a larger editor', 'aria-label': `Open ${o.label || 'expression'} in a larger editor`, onclick: grow }, icon('external')));
  paint();
  return { el, ta, get value() { return ta.value; }, set value(v) { if (ta.value === v) return; hide(); ta.value = v; committed = v; clear(); if (!findBar.hidden) findBar.refresh(); paint(); }, problem: fail, note: m => { if (problem) { problem = null; bad = null; paint(); } say(m); }, insert: t => put(ta.selectionStart, ta.selectionEnd, t), check, goto };
}
/** Lists every function with its help. `use` receives the text to insert. */
export async function functions(use) {
  const c = await stay(catalog()), known = [...DOCS.values()], more = c.functions.filter(f => !DOCS.has(f.toLowerCase())).map(f => ({ name: f, group: 'More functions', inputs: [], text: '' }));
  const comps = Object.entries(PARAMS).map(([n, p]) => ({ name: 'a!' + n, group: 'Components', inputs: Object.keys(p), text: '' })), all = [...known, ...comps, ...more];
  const q = input('', { type: 'search', placeholder: 'Find a function, such as date or list', 'aria-label': 'Find a function' }), out = h('div', { class: 'fn-list' });
  const draw = () => { const t = q.value.toLowerCase(), l = all.filter(f => (f.name + ' ' + f.text + ' ' + f.group).toLowerCase().includes(t)); fill(out, [...new Set(l.map(f => f.group))].map(g => [h('h3', {}, g), l.filter(f => f.group === g).map(f => h('button', { type: 'button', onclick: () => { d.close(); use(f.name + '(' + (f.group === 'Components' ? '' : f.inputs.join(', ')) + ')'); } }, h('code', {}, h('b', {}, f.name), f.inputs.length > 0 && `(${f.inputs.slice(0, 8).join(', ')}${f.inputs.length > 8 ? ', …' : ''})`), f.text && h('span', {}, f.text)))]), !l.length && h('p', { class: 'empty' }, 'Nothing matches.')); };
  const d = dialog('Functions', [q, out], [], 'big'); q.oninput = draw; draw(); q.focus();
}
async function objectsMenu(_, use) {
  const names = await stay(allNames()), q = input('', { type: 'search', placeholder: 'Find a rule, constant or record type', 'aria-label': 'Find an object' }), out = h('div', { class: 'fn-list' });
  const draw = () => { const t = q.value.toLowerCase(), l = names.filter(n => n.name.toLowerCase().includes(t)).slice(0, 200); fill(out, l.map(n => h('button', { type: 'button', onclick: () => { d.close(); use(refOf(n) + (n.params ? `(${n.params.map(p => p.name + ': ').join(', ')})` : '')); } }, h('code', {}, h('b', {}, refOf(n))), h('span', {}, [KINDS[n.kind], n.description].filter(Boolean).join('. ')))), !l.length && h('p', { class: 'empty' }, 'Nothing matches.')); };
  const d = dialog('Use an object', [q, out], [], 'big'); q.oninput = draw; draw(); q.focus();
}

const OPS = { text: ['=', '<>', 'in', 'not in', 'starts with', 'includes', 'is null', 'not null'], other: ['=', '<>', '>', '>=', '<', '<=', 'between', 'in', 'not in', 'is null', 'not null'], bool: ['=', '<>', 'is null', 'not null'] };
const opsFor = t => /text|string/i.test(t || '') ? OPS.text : /bool/i.test(t || '') ? OPS.bool : OPS.other;

/** Edit a record or data store entity query, with a live expression and optional preview. */
export async function queryBuilder(ta, put) {
  const src = ta.value, start = ta.selectionStart, end = ta.selectionEnd;
  const hit = S.queryAt(src, start, end);
  if (hit && !hit.query) return toast('This query has custom code. Edit it in the expression editor.', 'bad');
  const objects = (await stay(allNames())).slice().sort((a, b) => a.name.localeCompare(b.name));
  const records = objects.filter(n => n.kind === 'recordType');
  const entities = objects.filter(n => n.entityFields).map(n => ({...n, fields:n.entityFields}));
  if (!records.length && !entities.length) return toast('No record types or data store entity constants are available.', 'bad');
  const q = hit?.query || { entity: !records.length, type: (records[0] || entities[0]).name, measures: [], fields: [], filters: [], any: false, sort: '', up: true, batch: 25 };
  const types = () => q.entity ? entities : records;
  const rt = () => types().find(t => t.name === q.type);
  if (!rt()) return toast('This query source is unavailable.', 'bad');
  const sorts = names => q.measures.length ? [...q.fields, ...q.measures.map(S.measureName)] : names;
  const available = (rt().fields || []).map(f => f.name);
  if ([...q.fields, ...q.measures.map(m => m.field), ...q.filters.map(f => f.field)].some(f => !available.includes(f))
    || (q.sort && !sorts(available).includes(q.sort)) || q.filters.some(f => !opsFor(rt().fields.find(x => x.name === f.field).type).includes(f.op)))
    return toast('Edit these fields or filters in the expression editor.', 'bad');
  function changeType(type) {
    Object.assign(q, {type, fields: [], measures: [], filters: [], sort: ''});
    draw();
  }
  const box = h('div', { class: 'qb' }), out = h('div', { class: 'qb-out' }), code = h('pre', { class: 'qb-code' });
  const text = () => S.queryText(q);
  const draw = () => {
    const fs = rt().fields || [], names = fs.map(f => f.name), opts = ['', ...names];
    const aggregate = q.measures.length > 0;
    const sortNames = sorts(names);
    if (!sortNames.includes(q.sort)) q.sort = '';
    const pick = h('div', { class: 'qb-fields' }, fs.map(f => h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: q.fields.includes(f.name), onchange: e => { q.fields = e.target.checked ? [...q.fields, f.name] : q.fields.filter(x => x !== f.name); aggregate ? draw() : show(); } }), f.name, h('span', { class: 'muted' }, ' ' + (f.type || '')))));
    const rows = q.filters.map((f, i) => {
      const ty = fs.find(x => x.name === f.field)?.type, op = select(opsFor(ty), f.op, { 'aria-label': `Operator of filter ${i + 1}`, onchange: e => { f.op = e.target.value; draw(); } });
      return h('div', { class: 'row' },
        select(opts, f.field, { 'aria-label': `Field of filter ${i + 1}`, onchange: e => { f.field = e.target.value; if (!opsFor(fs.find(x => x.name === f.field)?.type).includes(f.op)) f.op = '='; draw(); } }), op,
        !/null/.test(f.op) && input(f.value, { class: 'grow', 'aria-label': `Value of filter ${i + 1}`, placeholder: f.op === 'between' ? '{1, 10}' : /text|string/i.test(ty || '') ? '"Open" or ri!status' : 'A value or expression', oninput: e => { f.value = e.target.value; show(); } }),
        h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove filter ${i + 1}`, onclick: () => { q.filters.splice(i, 1); draw(); } }, icon('trash')));
    });
    fill(box,
      records.length && entities.length ? field('Query source', select([['record','Record type'], ['entity','Data store entity']], q.entity ? 'entity' : 'record',
        { onchange: e => { q.entity = e.target.value === 'entity'; changeType(types()[0].name); } })) : null,
      field(q.entity ? 'Entity constant' : 'Record type', select(types().map(t => t.name), q.type, { onchange: e => changeType(e.target.value) })),
      h('h3', {}, aggregate ? 'Group by' : 'Fields'), h('p', { class: 'muted' }, aggregate ? 'Leave all unchecked for a single total.' : 'None ticked returns every field.'), pick,
      h('h3', {}, 'Measures'), q.measures.map((m, i) => h('div', { class: 'row' },
        select([['COUNT','Count'], ['SUM','Sum'], ['AVG','Average'], ['MIN','Minimum'], ['MAX','Maximum'], ['DISTINCT_COUNT','Distinct count']], m.fn, { 'aria-label': `Function of measure ${i + 1}`, onchange: e => { m.fn = e.target.value; draw(); } }),
        m.alias && h('span', {}, m.alias),
        select(names, m.field, { 'aria-label': `Field of measure ${i + 1}`, onchange: e => { m.field = e.target.value; show(); } }),
        h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove measure ${i + 1}`, onclick: () => { q.measures.splice(i, 1); draw(); } }, icon('trash')))),
      h('button', { type: 'button', class: 'btn small', disabled: !names.length, onclick: () => { q.measures.push({ fn: 'COUNT', field: names[0] }); draw(); } }, 'Add measure'),
      h('h3', {}, 'Filters'), rows, h('div', { class: 'row' }, h('button', { type: 'button', class: 'btn small', onclick: () => { q.filters.push({ field: names[0] || '', op: '=', value: '' }); draw(); } }, 'Add filter'),
        q.filters.length > 1 && h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: q.any, onchange: e => { q.any = e.target.checked; show(); } }), 'Match any filter, not all')),
      h('h3', {}, 'Sort and page'), h('div', { class: 'row' }, select([['', 'No sorting'], ...sortNames.map(n => [n, 'Sort by ' + n])], q.sort, { 'aria-label': 'Sort by', onchange: e => { q.sort = e.target.value; show(); } }),
        select([['true', 'Ascending'], ['false', 'Descending']], String(q.up), { 'aria-label': 'Sort order', onchange: e => { q.up = e.target.value === 'true'; show(); } }),
        input(String(q.batch), { type: 'number', min: 1, max: 5000, class: 'short', 'aria-label': 'Rows to return', oninput: e => { q.batch = e.target.value; show(); } }), h('span', { class: 'muted' }, 'rows')),
      h('h3', {}, 'Expression'), code, h('div', { class: 'row' }, h('button', { type: 'button', class: 'btn small', onclick: preview }, 'Preview')), out);
    show();
  };
  let revision = 0;
  const show = () => { revision++; fill(code, text()); fill(out); };
  async function preview() {
    const started = ++revision;
    fill(out, h('p', { class: 'muted' }, 'Running…'));
    try {
      const r = await api('POST', 'studio/test', { expression: S.queryText({...q, whole:false}) }), rows = Array.isArray(r.value) ? r.value : r.value == null ? [] : [r.value];
      if (started !== revision) return;
      const cols = !q.measures.length && q.fields.length ? q.fields : [...new Set(rows.flatMap(x => x && typeof x === 'object' ? Object.keys(x) : []))].slice(0, 12);
      const cell = v => v == null ? '' : typeof v === 'object' ? JSON.stringify(v) : String(v);
      fill(out, h('p', { class: 'muted' }, `${rows.length} row${rows.length === 1 ? '' : 's'}`), rows.length ? table(cols, rows.map(x => cols.map(c => cell(x?.[c] ?? x?.[Object.keys(x || {}).find(k => k.endsWith('.' + c) || k === c)])))) : null);
    } catch (e) { if (started === revision) fill(out, h('p', { class: 'notice bad' }, e.message)); }
  }
  // Close first so the textarea can take focus and record one native undo.
  const d = dialog('Query records', [box], [['Cancel', () => {}], [hit ? 'Update' : 'Insert', () => {
    if (ta.value !== src) { toast('The expression changed. Reopen Query.', 'bad'); return false; }
    d.close(); put(hit?.s ?? start, hit?.e ?? end, text()); return false; }, 'primary']], 'big');
  draw();
}

export async function encodeDocument(f) {
  if (f.size > 8 << 20) throw new Error('Choose a file up to 8 MiB');
  const b = new Uint8Array(await f.arrayBuffer()); let s = ''; for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000));
  return { name: f.name, data: btoa(s) };
}
