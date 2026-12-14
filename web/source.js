// Edits expression text in place, keeping comments and layout outside the change.

/** Finds every bracket pair and the comma-separated items inside it. */
export function parse(src) {
  const root = { ch: '', open: -1, close: src.length, items: [], from: 0 }, all = [root], stack = [root];
  let i = 0;
  const end = at => { const g = stack.at(-1); let s = g.from, e = at; for (;;) { while (s < e && /\s/.test(src[s])) s++; if (src.startsWith('/*', s)) { const c = src.indexOf('*/', s); if (c < 0 || c + 2 > e) break; s = c + 2; } else break; } while (e > s && /\s/.test(src[e - 1])) e--; if (e > s) { const m = /^(?:([A-Za-z_]\w*)|"((?:[^"]|"")*)"|'(?:[^']|'')*'|#"[^"]*")\s*:(?!:)\s*/.exec(src.slice(s, Math.min(e, s + 400))); g.items.push({ s, e, name: g.ch && m ? m[1] ?? m[2] ?? m[0].replace(/\s*:\s*$/, '') : null, vs: g.ch && m ? s + m[0].length : s }); } g.from = at + 1; };
  while (i < src.length) {
    const c = src[i];
    if (src.startsWith('/*', i)) { const e = src.indexOf('*/', i + 2); i = e < 0 ? src.length : e + 2; continue; }
    if (c === '"' || c === "'") { i++; while (i < src.length) { if (src[i] === c) { if (src[i + 1] === c) { i += 2; continue; } break; } i++; } i++; continue; }
    if ('([{'.includes(c)) { const g = { ch: c, open: i, close: src.length, items: [], from: i + 1 }; stack.push(g); all.push(g); }
    else if (')]}'.includes(c) && stack.length > 1) { end(i); stack.pop().close = i; }
    else if (c === ',') end(i);
    i++;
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
const argGroup = (src, [s, e]) => parse(src).find(g => g.ch === '(' && g.close === e - 1 && /^[\w!]+\s*$/.test(src.slice(s, g.open)));
/** Named arguments of the component at `span`: {name: source text}. */
export function args(src, span) { const g = argGroup(src, span); return Object.fromEntries((g?.items || []).filter(i => i.name).map(i => [i.name, src.slice(i.vs, i.e)])); }
/** Sets an argument, or removes it when `value` is null. */
export function setArg(src, span, name, value) {
  const g = argGroup(src, span); if (!g) return src;
  const k = g.items.findIndex(i => i.name?.toLowerCase() === name.toLowerCase()), it = g.items[k];
  if (value == null || value.trim() === '') {
    if (!it) return src;
    const next = g.items[k + 1], prev = g.items[k - 1];
    return next ? splice(src, it.s, next.s, '') : prev ? splice(src, prev.e, it.e, '') : splice(src, it.s, it.e, '');
  }
  if (it) return splice(src, it.vs, it.e, value);
  const multi = src.slice(g.open, g.close).includes('\n'), ind = indentAt(src, g.items[0]?.s ?? span[0]) + (g.items.length ? '' : '  '), last = g.items.at(-1);
  return last ? splice(src, last.e, last.e, `,${multi ? '\n' + ind : ' '}${name}: ${value}`) : splice(src, g.open + 1, g.close, `${name}: ${value}`);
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
  const n = p.g.items[p.k + 1], b = p.g.items[p.k - 1];
  return n ? splice(src, p.it.s, n.s, '') : b ? splice(src, b.e, p.it.e, '') : splice(src, p.g.open, p.g.close + 1, '{}');
}
export function move(src, span, by) { const p = place(src, span), o = p?.g.items[p.k + by]; if (!o || p.g.ch !== '{') return null; const [a, b] = by < 0 ? [o, p.it] : [p.it, o], A = src.slice(a.s, a.e), B = src.slice(b.s, b.e), mid = src.slice(a.e, b.s); return { src: src.slice(0, a.s) + B + mid + A + src.slice(b.e), at: by < 0 ? a.s : a.s + B.length + mid.length }; }
/** Reads a plain literal, or returns undefined when it is a real expression. */
export function literal(t) { if (t == null) return undefined; const m = /^"((?:[^"]|"")*)"$/.exec(t.trim()); if (m) return m[1].replace(/""/g, '"'); if (/^true(\(\))?$/i.test(t.trim())) return true; if (/^false(\(\))?$/i.test(t.trim())) return false; if (/^-?\d+(\.\d+)?$/.test(t.trim())) return +t; return undefined; }
export const quote = s => '"' + s.replace(/"/g, '""') + '"';
