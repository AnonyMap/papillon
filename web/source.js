// Edits expression text in place, keeping comments and layout outside the change.

/** Finds every bracket pair and the comma-separated items inside it. */
export function parse(src) {
  const root = { ch: '', open: -1, close: src.length, items: [], from: 0 }, all = [root], stack = [root];
  // Track the last token while scanning. Looking backwards for */ would
  // mistake punctuation inside a string or a comment for a separator.
  let i = 0, last = 0;
  const skip = (s, e) => {
    while (s < e) {
      if (/\s/.test(src[s])) { s++; continue; }
      if (!src.startsWith('/*', s)) break;
      const close = src.indexOf('*/', s + 2);
      if (close < 0 || close + 2 > e) break;
      s = close + 2;
    }
    return s;
  };
  const end = at => {
    const g = stack.at(-1), e = last, s = skip(g.from, e);
    if (s < e) {
      const m = g.ch && /^(?:([A-Za-z_]\w*)|"((?:[^"]|"")*)"|'(?:[^']|'')*'|#"[^"]*")/.exec(src.slice(s, e));
      const colon = m && skip(s + m[0].length, e);
      const named = m && src[colon] === ':' && src[colon + 1] !== ':';
      g.items.push({ s, e, comma: g.from - 1, name: named ? m[1] ?? m[2] ?? m[0] : null, vs: named ? skip(colon + 1, e) : s });
    }
    g.from = at + 1;
  };
  while (i < src.length) {
    const c = src[i];
    if (/\s/.test(c)) { i++; continue; }
    if (src.startsWith('/*', i)) { const e = src.indexOf('*/', i + 2); i = e < 0 ? src.length : e + 2; continue; }
    if (c === '"' || c === "'") { i++; while (i < src.length) { if (src[i] === c) { if (src[i + 1] === c) { i += 2; continue; } break; } i++; } last = ++i; continue; }
    if ('([{'.includes(c)) { const g = { ch: c, open: i, close: src.length, items: [], from: i + 1 }; stack.push(g); all.push(g); }
    else if (')]}'.includes(c) && stack.length > 1) { end(i); stack.pop().close = i; }
    else if (c === ',') { end(i); stack.at(-1).comma = i; }
    last = ++i;
  }
  while (stack.length) { end(src.length); stack.pop(); }
  return all;
}
/** The server counts bytes; JavaScript counts UTF-16 units. */
export function byteIndex(src) { if (/^[\x00-\x7f]*$/.test(src)) return x => x; const map = []; let b = 0; for (let i = 0; i < src.length;) { const cp = src.codePointAt(i), n = cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4; for (let k = 0; k < n; k++) map[b + k] = i; b += n; i += cp > 0xffff ? 2 : 1; } map[b] = src.length; return x => map[x] ?? src.length; }

const indentAt = (src, i) => /^[ \t]*/.exec(src.slice(src.lastIndexOf('\n', i - 1) + 1))[0];
const reindent = (code, ind) => code.replace(/\n/g, '\n' + ind);
const splice = (src, s, e, t) => src.slice(0, s) + t + src.slice(e);
export function callName(src, [s]) { return /^a!([A-Za-z_]\w*)/.exec(src.slice(s, s + 80))?.[1] ?? null; }
function argGroup(src, [s, e], calls) {
  const group = calls ? calls.get(e) : parse(src).find(g => g.ch === '(' && g.close === e - 1);
  return group && /^[\w!]+\s*$/.test(src.slice(s, group.open)) ? group : null;
}
const namedArgs = (src, g) => Object.fromEntries((g?.items || []).filter(i => i.name).map(i => [i.name, src.slice(i.vs, i.e)]));
/** Named arguments of the component at `span`: {name: source text}. */
export function args(src, span) { return namedArgs(src, argGroup(src, span)); }
// Remove one separator too, without taking comments on either side of it.
function cutItem(src, g, k) {
  const it = g.items[k], next = g.items[k + 1], prev = g.items[k - 1];
  if (!next && !prev) {
    // A trailing comma would otherwise be left alone in the empty group.
    const tail = g.comma;
    return tail >= it.e ? splice(src, it.s, tail + 1, src.slice(it.e, tail)) : splice(src, it.s, it.e, '');
  }
  const a = next ? it : prev, b = next || it;
  const gap = src.slice(a.e, b.comma) + src.slice(b.comma + 1, b.s);
  return splice(src, next ? it.s : a.e, next ? b.s : it.e, gap.trim() ? gap : '');
}
/** Sets an argument, or removes it when `value` is null. */
export function setArg(src, span, name, value) {
  const g = argGroup(src, span); if (!g) return src;
  const k = g.items.findIndex(i => i.name?.toLowerCase() === name.toLowerCase()), it = g.items[k];
  if (value == null || value.trim() === '') {
    if (!it) return src;
    return cutItem(src, g, k);
  }
  if (it) return splice(src, it.vs, it.e, value);
  const multi = src.slice(g.open, g.close).includes('\n'), ind = indentAt(src, g.items[0]?.s ?? span[0]) + (g.items.length ? '' : '  '), last = g.items.at(-1);
  return last ? splice(src, last.e, last.e, `,${multi ? '\n' + ind : ' '}${name}: ${value}`) : splice(src, g.close, g.close, `${name}: ${value}`);
}
/** The list item that is exactly this component, with the group that holds it. */
function place(src, [s, e]) { for (const g of parse(src)) { const k = g.items.findIndex(i => i.e === e && (i.s === s || i.vs === s)); if (k >= 0) return { g, k, it: g.items[k] }; } return null; }
export const siblings = (src, span) => { const p = place(src, span); return p?.g.ch === '{' && !p.it.name ? [p.k, p.g.items.length] : null; };
/** Adds code next to a component. Returns the new text and where the added code starts. */
export function insertBeside(src, span, code, after = true) {
  const p = place(src, span), ind = indentAt(src, span[0]); if (!p) return null;
  if (p.g.ch === '{' && !p.it.name) { const c = reindent(code, ind); return after ? { src: splice(src, p.it.e, p.it.e, ',\n' + ind + c), at: p.it.e + 2 + ind.length } : { src: splice(src, p.it.s, p.it.s, c + ',\n' + ind), at: p.it.s }; }
  // A single value becomes a list of two
  const old = reindent(src.slice(...span), '  '), c = reindent(code, ind + '  '), a = after ? old : c, b = after ? c : old;
  return { src: splice(src, span[0], span[1], `{\n${ind}  ${a},\n${ind}  ${b}\n${ind}}`), at: span[0] + 2 + ind.length + 2 + (after ? a.length + 2 + ind.length + 2 : 0) };
}
/** Adds code at the end of a component's list argument. */
export function insertInto(src, span, name, code) {
  const g = argGroup(src, span); if (!g) return null;
  const it = g.items.find(i => i.name === name), ind = indentAt(src, span[0]) + '  ';
  if (!it || /^(null|\{\s*\})$/.test(src.slice(it.vs, it.e))) { const text = `{\n${ind}  ${reindent(code, ind + '  ')}\n${ind}}`; const out = setArg(src, span, name, text); const at = out.indexOf(text, span[0]); return { src: out, at: at + 2 + ind.length + 2 }; }
  const l = parse(src).find(x => x.ch === '{' && x.open === it.vs && x.close === it.e - 1);
  if (l?.items.length) return insertBeside(src, [l.items.at(-1).s, l.items.at(-1).e], code, true);
  return insertBeside(src, [it.vs, it.e], code, true);
}
export function remove(src, span) {
  const p = place(src, span); if (!p) return src;
  if (p.g.ch !== '{') return splice(src, span[0], span[1], '{}');
  return cutItem(src, p.g, p.k);
}
export function move(src, span, by) { const p = place(src, span), o = p?.g.items[p.k + by]; if (!o || p.g.ch !== '{') return null; const [a, b] = by < 0 ? [o, p.it] : [p.it, o], A = src.slice(a.s, a.e), B = src.slice(b.s, b.e), mid = src.slice(a.e, b.s); return { src: src.slice(0, a.s) + B + mid + A + src.slice(b.e), at: by < 0 ? a.s : a.s + B.length + mid.length }; }
/** Reads a plain literal, or returns undefined when it is a real expression. */
export function literal(t) { if (t == null) return undefined; const m = /^"((?:[^"]|"")*)"$/.exec(t.trim()); if (m) return m[1].replace(/""/g, '"'); if (/^true(\(\))?$/i.test(t.trim())) return true; if (/^false(\(\))?$/i.test(t.trim())) return false; if (/^-?\d+(\.\d+)?$/.test(t.trim())) return +t; return undefined; }
export const quote = s => '"' + s.replace(/"/g, '""') + '"';

/** Every component call in the text, outermost first: {s, e, name}. */
export function components(src, groups = parse(src)) {
  return groups.filter(g => g.ch === '(').map(g => { const m = /a!([A-Za-z_]\w*)\s*$/.exec(src.slice(Math.max(0, g.open - 80), g.open)); return m && { s: g.open - m[0].length, e: g.close + 1, name: m[1] }; }).filter(Boolean).sort((a, b) => a.s - b.s);
}
/** The spans inside a list argument. A single value counts as a list of one; anything computed gives null. */
export function listItems(src, span, name) {
  return itemSpans(src, argGroup(src, span), name);
}
function itemSpans(src, g, name, groups) {
  const it = g?.items.find(i => i.name === name); if (!it) return [];
  if (/^(null|\{\s*\})$/.test(src.slice(it.vs, it.e))) return [];
  const l = (groups || parse(src)).find(x => x.ch === '{' && x.open === it.vs && x.close === it.e - 1);
  const spans = l ? l.items.map(i => i.name ? null : [i.s, i.e]) : [[it.vs, it.e]];
  return spans.every(x => x && callName(src, x)) ? spans : null;
}
const dedent = (src, span) => src.slice(...span).replaceAll('\n' + indentAt(src, span[0]), '\n');
/** The component's code, without the indentation it has in the file. */
export const copy = dedent;
/** Moves a component next to or into another one. */
export function relocate(src, from, to, how, into) {
  if (to[0] >= from[0] && to[1] <= from[1]) return null;
  // A marker holds the old place while the code goes to the new one
  let mark = 'a!papillonMoving()';
  while (src.includes(mark)) mark = mark.replace('()', '_()');
  const code = dedent(src, from), cut = splice(src, from[0], from[1], mark), by = mark.length - (from[1] - from[0]);
  const t = [to[0] > from[0] ? to[0] + by : to[0], to[1] > from[0] ? to[1] + by : to[1]];
  const r = how === 'in' ? insertInto(cut, t, into, code) : insertBeside(cut, t, code, how !== 'before'); if (!r) return null;
  const m = r.src.indexOf(mark), out = remove(r.src, [m, m + mark.length]);
  return { src: out, at: m < r.at ? r.at - (r.src.length - out.length) : r.at };
}

/** Variables declared by the outermost a!localVariables: [{name, value, s, e}], or null when there is none. */
export function locals(src) {
  const c = components(src)[0]; if (!c || c.name !== 'localVariables' || src.slice(0, c.s).replace(/\/\*[\s\S]*?\*\//g, '').trim()) return null;
  return argGroup(src, [c.s, c.e]).items.slice(0, -1).map(i => { const m = /^local!(\w+)\s*(?::\s*)?/.exec(src.slice(i.s, i.e)); return m && { name: m[1], value: src.slice(i.s + m[0].length, i.e), s: i.s, e: i.e }; }).filter(Boolean);
}
const indentLocal = t => t.replace(/\n/g, '\n  ');
const localLine = (name, value) => `local!${name}: ${indentLocal(value.trim() || 'null')}`;
/** Map the selected call through the same insertion that adds the declaration. */
export function addLocalAt(src, name, value, at = 0) {
  const line = localLine(name, value);
  if (!locals(src)) {
    const prefix = `a!localVariables(\n  ${line},\n  `;
    return { src: prefix + indentLocal(src.trim() || '{}') + '\n)', at: prefix.length + indentLocal(src.slice(0, at).trimStart()).length };
  }
  // Calls inside earlier initializers precede the insertion and stay in place.
  const root = components(src)[0], body = argGroup(src, [root.s, root.e]).items.at(-1);
  const insertion = line + ',\n' + indentAt(src, body.s);
  return { src: splice(src, body.s, body.s, insertion), at: at < body.s ? at : at + insertion.length };
}
/** Adds a local variable, or changes or removes (value undefined) the one called `old`. */
export function setLocal(src, old, name, value) {
  const cur = old && locals(src)?.find(v => v.name === old);
  if (!cur) return value === undefined ? src : addLocalAt(src, name, value).src;
  if (value === undefined) { const g = parse(src)[1]; return cutItem(src, g, g.items.findIndex(i => i.s === cur.s)); }
  const out = splice(src, cur.s, cur.e, cur.value.trim() === value.trim() ? src.slice(cur.s, cur.e).replace(/^local!\w+/, 'local!' + name) : localLine(name, value));
  return name === old ? out : rename(out, 'local', old, name);
}
/** Renames a variable everywhere outside text and comments. */
export const rename = (src, domain, from, to) => tokens(src).map(t => t.k === 'n' && t.t.toLowerCase().split('.')[0] === `${domain}!${from}`.toLowerCase() ? `${domain}!${to}` + t.t.slice(domain.length + 1 + from.length) : t.t).join('');

const TOKEN = /(\/\*[\s\S]*?(?:\*\/|$))|("(?:[^"]|"")*(?:"|$)|'(?:[^']|'')*(?:'|$)|#"[^"]*(?:"|$))|([A-Za-z_]\w*!(?:\{[^}]*\}|[\w.])+|[A-Za-z_][\w.]*|\d+(?:\.\d+)?)|(\s+)|(<>|<=|>=|\+\+|[\s\S])/g;
const tokens = src => [...src.matchAll(TOKEN)].map(m => ({ t: m[0], k: m[1] ? 'c' : m[2] ? 's' : m[3] ? 'n' : m[4] ? 'w' : m[0] }));
/** Lays an expression out with one argument per line where it doesn't fit on one. */
export function format(src, width = 78) {
  const raw = tokens(src), toks = raw.filter(t => t.k !== 'w'); let i = 0;
  // Comments that end a line belong to what they follow
  raw.forEach((t, k) => { if (t.k === 'c') t.trail = k > 0 && !(raw[k - 1].k === 'w' && raw[k - 1].t.includes('\n')) && !!raw.slice(0, k).some(x => x.k !== 'w'); });
  const CLOSE = { '(': ')', '[': ']', '{': '}' };
  // Reads up to a closing bracket: items, each a list of tokens and groups
  function read(close) {
    const items = [[]];
    while (i < toks.length) {
      const t = toks[i];
      if (t.k === close) { i++; break; }
      i++;
      if (CLOSE[t.k]) items.at(-1).push({ open: t.k, items: read(CLOSE[t.k]) });
      else if (t.k === ',' && close) { if (toks[i]?.k === 'c' && toks[i].trail) items.at(-1).push({ ...toks[i++], after: true }); items.push([]); }
      else items.at(-1).push(t);
    }
    return items.length === 1 && !items[0].length ? [] : items;
  }
  const tree = read(null), BIN = new Set(['+', '-', '*', '/', '^', '=', '<', '>', '<>', '<=', '>=', '&']);
  const words = new Set(['and', 'or', 'not']);
  const hasComment = it => it.some(x => x.k === 'c' || x.items?.some(hasComment));
  function item(it, ind) {
    let out = '', prev = null;
    it.forEach((x, n) => {
      const unary = (x.k === '-' || x.k === '+') && (!prev || BIN.has(prev.k) || prev.k === ':' || prev.k === 'c');
      let s = x.items ? group(x, ind) : x.t;
      if (x.k === 'c') { out += prev && x.trail ? ' ' + s : s; if (n < it.length - 1) out += '\n' + ' '.repeat(ind); }
      else {
        const tight = !prev || prev.k === 'c' || prev.unary || x.k === ':' || x.k === '%' || x.k === '.' || prev.k === '.' || prev.k === '!' || x.k === '!' || (x.open && x.open !== '{' && !BIN.has(prev.k) && prev.k !== ':' && !words.has(prev.t));
        if (!tight) out += ' ';
        out += s;
      }
      prev = { ...x, unary };
    });
    return out;
  }
  function group(g, ind) {
    const close = CLOSE[g.open]; if (!g.items.length) return g.open + close;
    if (!g.items.some(hasComment)) { const one = g.open + g.items.map(x => item(x, 0)).join(', ') + close; if (!one.includes('\n') && one.length + ind <= width && one.length < 64) return one; }
    const pad = ' '.repeat(ind + 2);
    return g.open + '\n' + g.items.map((x, n) => { const tail = x.at(-1)?.after ? x.at(-1) : null, body = tail ? x.slice(0, -1) : x; return pad + item(body, ind + 2) + (n < g.items.length - 1 ? ',' : '') + (tail ? ' ' + tail.t : ''); }).join('\n') + '\n' + ' '.repeat(ind) + close;
  }
  const out = tree.map(x => item(x, 0)).join('');
  // Never return anything that reads differently from what was given
  const key = s => tokens(s).filter(t => t.k !== 'w').map(t => t.t).filter(t => t !== ',').join('\u0001');
  return key(out) === key(src) && (out.match(/,/g) || []).length === (src.match(/,/g) || []).length ? out.replace(/[ \t]+\n/g, '\n') : src;
}
/** The call around a position: its name, which argument the position is in, and the names already used. */
export function callAt(src, at) {
  const g = parse(src).filter(x => x.ch === '(' && x.open < at && x.close >= at).sort((a, b) => b.open - a.open)[0]; if (!g) return null;
  const name = /([A-Za-z_][\w!]*)\s*$/.exec(src.slice(Math.max(0, g.open - 120), g.open))?.[1]; if (!name) return null;
  const n = g.items.findIndex(i => at <= i.e + 1 && at >= i.s), it = g.items[n];
  return { name, index: n < 0 ? g.items.filter(i => i.e < at).length : n, arg: it?.name ?? null, used: g.items.filter((x, k) => k !== n && x.name).map(i => i.name), inName: !it?.name || at <= it.s + it.name.length };
}
/** How many times a variable is named, outside text and comments. */
export const tokensUse = (src, domain, name) => tokens(src).filter(t => t.k === 'n' && t.t.toLowerCase().split('.')[0] === `${domain}!${name}`.toLowerCase()).length;
/** Sets several arguments of one call. Each change moves the call's end, so positions are kept up to date. */
export function setArgs(src, call, values) { let [s, e] = call; for (const [k, v] of Object.entries(values)) { const n = setArg(src, [s, e], k, v); if (n == null) continue; e += n.length - src.length; src = n; } return src; }

// Keep the reader and writer together. Leave unsupported calls untouched.
export const measureName = (m, i) => m.alias || m.fn.toLowerCase() + (i + 1);
export function queryText(q) {
  const ref = s => /^[\w!.]+$/.test(s) ? s : "'" + s.replaceAll("'", "''") + "'";
  const field = f => q.entity ? quote(f) : ref(`recordType!${q.type}.fields.${f}`);
  const agg = q.measures.length > 0;
  const body = [];
  if (agg) {
    const groups = q.fields.map(f => q.entity
      ? `a!queryAggregationColumn(field: ${field(f)}, isGrouping: true)`
      : `a!grouping(field: ${field(f)}, alias: ${quote(f)})`);
    const measures = q.measures.map((m, i) => {
      const args = `field: ${field(m.field)}, alias: ${quote(measureName(m, i))}`;
      return q.entity ? `a!queryAggregationColumn(${args}, aggregationFunction: ${quote(m.fn)})` : `a!measure(function: ${quote(m.fn)}, ${args})`;
    });
    body.push(q.entity ? `aggregation: a!queryAggregation(aggregationColumns: {${[...groups, ...measures].join(', ')}})`
      : `fields: a!aggregationFields(\n  groupings: {${groups.join(', ')}},\n  measures: {${measures.join(', ')}}\n)`);
  } else if (q.fields.length) {
    body.push(q.entity ? `selection: a!querySelection(columns: {${q.fields.map(f => `a!queryColumn(field: ${field(f)})`).join(', ')}})`
      : `fields: {${q.fields.map(field).join(', ')}}`);
  }
  const filters = q.filters.filter(f => f.field).map(f => `a!queryFilter(field: ${field(f.field)}, operator: ${quote(f.op)}${/null/.test(f.op) ? '' : `, value: ${f.value.trim() || 'null'}`})`);
  if (filters.length) {
    const logic = `a!queryLogicalExpression(\n  operator: "${q.any ? 'OR' : 'AND'}",\n  filters: {\n    ${filters.join(',\n    ')}\n  },\n  ignoreFiltersWithEmptyValues: ${q.ignoreEmpty !== false}\n)`;
    body.push(`${q.entity ? 'logicalExpression' : 'filters'}: ${logic}`);
  }
  const sort = q.sort ? `,\n  sort: a!sortInfo(field: ${agg ? quote(q.sort) : field(q.sort)}, ascending: ${q.up})` : '';
  body.push(`pagingInfo: a!pagingInfo(\n  startIndex: 1,\n  batchSize: ${Number(q.batch) || 25}${sort}\n)`);
  const indent = a => a.join(',\n').replaceAll('\n', '\n  ');
  const source = q.entity ? `queryEntity(\n  entity: ${ref('cons!' + q.type)},\n  query: a!query(\n    ${indent(body).replaceAll('\n', '\n  ')}\n  )`
    : `queryRecordType(\n  recordType: ${ref('recordType!' + q.type)},\n  ${indent(body)}`;
  return `a!${source}${q.total == null ? '' : ',\n  fetchTotalCount: ' + q.total}\n)${q.whole ? '' : '.data'}`;
}

// Recognize the supported grammar independent of whitespace and named argument order.
// Never drop a custom argument, comment, alias or dynamic paging expression on update.
export function queryAt(src, start, end) {
  const suffix = e => /^\.data\b/i.test(src.slice(e)) ? 5 : 0;
  const call = components(src).reverse().find(c => /^query(RecordType|Entity)$/i.test(c.name) && c.s <= start && end <= c.e + suffix(c.e));
  if (!call) return null;
  const {s, e} = call, hit = {s, e: e + suffix(e)};
  const check = ok => { if (!ok) throw Error('Custom query'); };
  const read = (t, name, keys) => {
    const g = parse(t)[1], a = Object.create(null);
    check(g?.ch === '(' && g.close === t.length - 1 && t.slice(0, g.open).trim().toLowerCase() === 'a!' + name.toLowerCase());
    const allowed = keys.split(' ');
    g.items.forEach((x, i) => {
      const k = x.name ?? allowed[i];
      check(k && allowed.includes(k) && !(k in a) && x.vs < x.e);
      a[k] = t.slice(x.vs, x.e);
    });
    return a;
  };
  const list = t => {
    if (!t) return [];
    if (!t.startsWith('{')) return [t];
    const g = parse(t)[1];
    check(g.close === t.length - 1);
    return g.items.map(x => t.slice(x.s, x.e));
  };
  const unquote = t => t.startsWith("'") && t.endsWith("'") ? t.slice(1, -1).replaceAll("''", "'") : t;
  const str = t => { const v = literal(t); check(typeof v === 'string' && v.length); return v; };
  const bool = t => { const v = literal(t); check(typeof v === 'boolean'); return v; };
  try {
    const source = src.slice(s, e), entity = /^queryEntity$/i.test(call.name);
    check(e <= src.length && !source.includes('/*') && source.endsWith(')'));
    const a = read(source, call.name, entity ? 'entity query fetchTotalCount' : 'recordType fields filters pagingInfo fetchTotalCount');
    const root = unquote(entity ? a.entity : a.recordType), prefix = entity ? 'cons!' : 'recordType!';
    check(root.startsWith(prefix) && root.length > prefix.length);
    const body = entity ? read(a.query, 'query', 'selection aggregation logicalExpression filter pagingInfo') : a;
    check(!(body.selection && body.aggregation) && !(body.logicalExpression && body.filter));
    const field = t => {
      if (entity) return str(t);
      const ref = unquote(t), base = root + '.fields.';
      check(ref.startsWith(base) && ref.length > base.length);
      return ref.slice(base.length);
    };
    const fields = [], measures = [];
    function measure(m) {
      const fn = str(m.aggregationFunction ?? m.function).toUpperCase(), f = field(m.field);
      check(['COUNT','SUM','AVG','MIN','MAX','DISTINCT_COUNT'].includes(fn));
      const item = {fn, field:f}, alias = m.alias ? str(m.alias) : f;
      if (alias !== measureName(item, measures.length)) item.alias = alias;
      measures.push(item);
    }
    function group(m) {
      const f = field(m.field);
      check(!measures.length && (!m.alias || str(m.alias) === f));
      fields.push(f);
    }
    if (body.aggregation) {
      for (const col of list(read(body.aggregation, 'queryAggregation', 'aggregationColumns').aggregationColumns)) {
        const m = read(col, 'queryAggregationColumn', 'field alias visible isGrouping aggregationFunction');
        check(!m.visible || bool(m.visible));
        if (m.isGrouping && bool(m.isGrouping)) { check(!m.aggregationFunction); group(m); }
        else measure(m);
      }
      check(measures.length);
    } else if (body.selection) {
      for (const col of list(read(body.selection, 'querySelection', 'columns').columns)) group(read(col, 'queryColumn', 'field alias'));
      check(fields.length);
    } else if (/^a!aggregationFields\b/i.test(body.fields)) {
      const agg = read(body.fields, 'aggregationFields', 'groupings measures');
      for (const g of list(agg.groupings)) group(read(g, 'grouping', 'field alias'));
      for (const m of list(agg.measures)) {
        const item = read(m, 'measure', 'function field filters alias');
        check(!item.filters);
        measure(item);
      }
      check(measures.length);
    } else fields.push(...list(body.fields).map(field));
    const filter = body.logicalExpression || body.filter || body.filters;
    const logic = /^a!queryLogicalExpression\b/i.test(filter) ? read(filter, 'queryLogicalExpression', 'operator logicalExpressions filters ignoreFiltersWithEmptyValues') : null;
    if (logic) check(!logic.logicalExpressions && ['AND','OR'].includes(str(logic.operator)));
    const filters = list(logic ? logic.filters : filter).map(t => {
      const f = read(t, 'queryFilter', 'field operator value'), op = str(f.operator);
      check(['=', '<>', '>', '>=', '<', '<=', 'between', 'in', 'not in', 'is null', 'not null', 'starts with', 'includes'].includes(op));
      check(/null/.test(op) ? !f.value : !!f.value);
      return {field:field(f.field), op, value:f.value || ''};
    });
    if (filter) check(filters.length);
    const pg = read(body.pagingInfo, 'pagingInfo', 'startIndex batchSize sort'), batch = literal(pg.batchSize);
    check(literal(pg.startIndex) === 1 && Number.isInteger(batch) && batch !== 0 && batch >= -1);
    const sort = pg.sort && read(pg.sort, 'sortInfo', 'field ascending');
    const q = {type:root.slice(prefix.length), fields, measures, filters, any:literal(logic?.operator) === 'OR',
      sort:sort ? (measures.length ? str(sort.field) : field(sort.field)) : '', up:sort ? bool(sort.ascending) : true, batch};
    if (entity) q.entity = true;
    if (hit.e === e) q.whole = true;
    if (a.fetchTotalCount) q.total = bool(a.fetchTotalCount);
    if (filter && (!logic?.ignoreFiltersWithEmptyValues || !bool(logic.ignoreFiltersWithEmptyValues))) q.ignoreEmpty = false;
    hit.query = q;
  } catch { /* A custom argument or incomplete call stays untouched. */ }
  return hit;
}

/** Record list design mode. Keep the original source and patch only edited arguments. */
export function gridColumns(src) {
  const groups = parse(src), root = components(src, groups)[0];
  if (!['gridField', 'recordGridField'].includes(root?.name) || src.slice(0, root.s).trim() || src.slice(root.e).trim()) return null;
  const grid = [root.s, root.e];
  // Index by the closing parenthesis once instead of parsing the whole
  // grid again for each column and again for each set of arguments.
  const calls = new Map(groups.filter(g => g.ch === '(').map(g => [g.close + 1, g]));
  const named = (span, keys) => {
    const group = argGroup(src, span, calls);
    if (!group || !group.items.every(i => i.name)) return null;
    const names = group.items.map(i => i.name.toLowerCase());
    // A differently cased property could otherwise look absent and be overwritten.
    if (new Set(names).size !== names.length || keys.some(k => names.includes(k.toLowerCase()) && !group.items.some(i => i.name === k))) return null;
    return namedArgs(src, group);
  };
  const props = named(grid, ['columns', 'initialSorts']);
  if (!props) return null;
  const columns = itemSpans(src, calls.get(root.e), 'columns', groups);
  if (!columns) return null;
  const out = [];
  for (const span of columns) {
    const args = named(span, ['value', 'label', 'align', 'width', 'sortField']);
    if (callName(src, span) !== 'gridColumn' || !args) return null;
    out.push({ span, args });
  }
  return { grid, columns: out, initialSort: props.initialSorts };
}

export function columnValue(record, field, link) {
  const text = `fv!row[${field}]`;
  return link ? `a!richTextDisplayField(value: a!richTextItem(text: ${text}, link: a!recordLink(recordType: ${record}, identifier: fv!identifier)))` : text;
}

// Only a direct field or our exact link template is safe to replace from a picker.
export function columnBinding(record, value) {
  if (!value) return null;
  const compact = s => tokens(s).filter(t => t.k !== 'w').map(t => t.t).join('');
  const code = compact(value), field = /fv!row\[('(?:[^']|'')+'|recordType![\w.]+)\]/.exec(code)?.[1];
  if (!field) return null;
  for (const link of [false, true]) if (code === compact(columnValue(record, field, link))) return { field, link };
  return null;
}

// Expand only paths the designer opens. A relationship can lead back to the
// same record type, so bound the path as in records::related.
export function relatedOptions(data, path = []) {
  const names = path.map(r => r.name), ids = path.map(r => r.uuid);
  const fields = data.fields.filter(f => f.uuid).map(f => ({
    ...f, uuid: [...ids, f.uuid].join('/'), label: [...names, f.label || f.name].join(' › '),
    path: names.map(n => 'relationships.' + n + '.').join('') + 'fields.' + f.name,
  }));
  const more = path.length < 6 ? (data.relationships || []).filter(r => r.uuid).map(r => [...path, r]) : [];
  return { fields, more };
}

/** Follow a selection across an expression edit or a variable rename. */
export function follow(src, next, span) {
  if (!span || !next) return null;
  const [s, e] = span, name = callName(src, span), all = components(next);
  const shifted = s + next.length - src.length;
  const at = shifted >= 0 && src.slice(s) === next.slice(shifted) ? shifted : s;
  let c = all.find(x => x.s === at && x.name === name);
  if (!c) {
    const same = all.filter(x => x.name === name), old = components(src).filter(x => x.name === name);
    if (old.length === same.length) c = same[old.findIndex(x => x.s === s)];
    else c = all.find(x => next.slice(x.s, x.e) === src.slice(s, e));
  }
  return c ? [c.s, c.e] : null;
}

/** After removal the next item slides into this position. Otherwise select the previous one. */
export function neighbor(src, span) {
  const p = place(src, span);
  if (p?.g.ch !== '{') return;
  const next = p.g.items[p.k + 1];
  return next ? next.s + cutItem(src, p.g, p.k).length - src.length : p.g.items[p.k - 1]?.s;
}

/** Whole lines touched by a selection. Ending at column one excludes that line. */
export function selectedLines(src, start, end) {
  const a = src.slice(0, start).lastIndexOf('\n') + 1;
  const last = end > start && src[end - 1] === '\n' ? end - 1 : end;
  const newline = src.indexOf('\n', last);
  return [a, newline < 0 ? src.length : newline];
}

/** Block comments cannot nest. Keep indentation and blank lines on a round trip. */
export function toggleComments(lines) {
  const rows = lines.split('\n'), comment = /^([ \t]*)\/\* ?(.*?) ?\*\/(\s*)$/;
  const whole = row => comment.test(row) && row.indexOf('*/') === row.lastIndexOf('*/');
  if (rows.every(row => !row.trim() || whole(row))) return rows.map(row => row.replace(comment, '$1$2$3')).join('\n');
  const block = /^([ \t]*)\/\* ?([\s\S]*?) ?\*\/([ \t]*)$/;
  if (block.test(lines) && lines.indexOf('*/') === lines.lastIndexOf('*/')) return lines.replace(block, '$1$2$3');
  if (lines.includes('*/')) return null;
  return rows.map(row => row.trim() ? row.replace(/^([ \t]*)(.*)$/, '$1/* $2 */') : row).join('\n');
}
