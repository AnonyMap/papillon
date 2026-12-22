// The styled text editor and the text it makes. Its value is a small part of HTML. The server cleans what it
// receives, and this page builds what it shows from the parts it knows, so a value from anywhere is safe to draw.
import { h, uid, toast } from './core.js';

const TAGS = new Set('P DIV BR B STRONG I EM U S STRIKE DEL SUB SUP SPAN A UL OL LI TABLE THEAD TBODY TR TH TD H1 H2 H3 H4 H5 H6 BLOCKQUOTE PRE CODE'.split(' '));
const DROPPED = new Set('SCRIPT STYLE TITLE TEMPLATE IFRAME NOSCRIPT TEXTAREA SELECT SVG MATH OBJECT'.split(' '));
const STYLES = ['textAlign', 'color', 'backgroundColor', 'fontWeight', 'fontStyle', 'textDecoration'];
const address = u => { try { const x = new URL(u); return ['http:', 'https:', 'mailto:', 'tel:'].includes(x.protocol) ? x.href : null; } catch { return null; } };

/** Nodes for some HTML, holding only plain formatting. DOMParser makes a separate document that runs and loads nothing. */
export function nodes(html) {
  const copy = from => [...from.childNodes].flatMap(n => {
    if (n.nodeType === 3) return [document.createTextNode(n.data)];
    if (n.nodeType !== 1 || DROPPED.has(n.nodeName.toUpperCase())) return [];
    if (!TAGS.has(n.nodeName)) return copy(n);
    const e = document.createElement(n.nodeName);
    for (const s of STYLES) if (n.style[s] && !/url|expression/i.test(n.style[s])) e.style[s] = n.style[s];
    for (const k of ['colspan', 'rowspan']) if (/^\d{1,2}$/.test(n.getAttribute(k) || '')) e.setAttribute(k, n.getAttribute(k));
    const to = n.nodeName === 'A' && address(n.getAttribute('href') || '');
    if (to) { e.href = to; e.target = '_blank'; e.rel = 'noopener noreferrer'; }
    e.append(...copy(n));
    return [e];
  });
  return copy(new DOMParser().parseFromString(html, 'text/html').body);
}
export const styledText = html => h('div', { class: 'styled' }, html ? nodes(html) : h('span', { class: 'muted' }, '–'));

const FORMATS = [
  ['BOLD', 'Bold', 'B', 'bold'], ['ITALIC', 'Italic', 'I', 'italic'], ['UNDERLINE', 'Underline', 'U', 'underline'], ['STRIKETHROUGH', 'Strikethrough', 'S', 'strikeThrough'],
  ['SUBSCRIPT', 'Subscript', 'x₂', 'subscript', 0], ['SUPERSCRIPT', 'Superscript', 'x²', 'superscript', 0],
  ['BULLETED_LIST', 'Bulleted list', '•', 'insertUnorderedList'], ['NUMBERED_LIST', 'Numbered list', '1.', 'insertOrderedList'],
  ['TEXT_ALIGNMENT', 'Align left', '⇤', 'justifyLeft', 0], ['TEXT_ALIGNMENT', 'Centre', '↔', 'justifyCenter', 0], ['TEXT_ALIGNMENT', 'Align right', '⇥', 'justifyRight', 0],
  ['LINK', 'Link', 'Link', 'link'],
];
const ROWS = { EXTRA_SHORT: 3, SHORT: 5, SHORT_PLUS: 7, MEDIUM: 9, MEDIUM_PLUS: 12, TALL: 15, TALL_PLUS: 19, EXTRA_TALL: 24 };

/** An editor that saves when someone leaves it, or while they type with refreshAfter: "KEYPRESS". */
export function styledEditor(v, cx, save) {
  const id = v['#id'], value = String(v.value ?? ''), editors = cx.editors ??= new Map(), was = editors.get(id);
  // Text typed while a reply was on its way stays: the same editor is put back
  if (was && !v.disabled) {
    // After saving while someone types, the reply holds the same text as the server cleaned it
    if (was.value === null && was.el.contains(document.activeElement)) was.value = value;
    if (was.dirty() || was.value === value) { was.save = save; return was.el; }
  }
  const allowed = Array.isArray(v.allowedFormats) ? v.allowedFormats.map(f => String(f).toUpperCase()) : null;
  const me = { value, save }, name = String(v.label ?? '') || 'Text';
  const box = h('div', { class: 'styled styled-box', contenteditable: v.disabled ? 'false' : 'true', role: 'textbox', 'aria-multiline': 'true', 'aria-label': name, 'aria-required': v.required ? 'true' : null, 'aria-disabled': v.disabled ? 'true' : null, 'data-placeholder': v.placeholder ?? null, style: { minHeight: (ROWS[v.height] || 9) * 1.5 + 'em' } }, nodes(value));
  let shown = box.innerHTML, timer;
  me.dirty = () => box.innerHTML !== shown;
  const send = () => { clearTimeout(timer); if (!me.dirty()) return; shown = box.innerHTML; me.value = null; me.save(box.textContent.trim() ? shown : null); };
  const mark = () => box.toggleAttribute('data-empty', !box.textContent && !box.querySelector('li,table'));
  const tools = FORMATS.filter(f => allowed ? allowed.includes(f[0]) : f[4] !== 0);
  const run = async command => {
    box.focus();
    let arg = null;
    if (command === 'link') {
      const typed = prompt('Address of the link', 'https://');
      if (!typed) return;
      arg = address(typed); command = 'createLink';
      if (!arg) return toast('Use a full address, such as https://example.org', true);
      box.focus();
      if (getSelection().isCollapsed) { const a = h('a', { href: arg }, arg); getSelection().getRangeAt(0).insertNode(a); mark(); return; }
    }
    document.execCommand(command, false, arg);
    mark(); states();
  };
  const bar = h('div', { class: 'styled-tools', role: 'toolbar', 'aria-label': name + ' formatting' }, tools.map(([f, label, sign, command]) => h('button', { type: 'button', class: 'icon-btn styled-' + f.toLowerCase(), title: label, 'aria-label': label, disabled: v.disabled, 'data-command': command, onmousedown: e => e.preventDefault(), onclick: () => run(command) }, sign)));
  const states = () => { for (const b of bar.children) if (b.dataset.command !== 'link') b.setAttribute('aria-pressed', String(document.queryCommandState(b.dataset.command))); };
  box.addEventListener('keyup', states); box.addEventListener('mouseup', states);
  box.addEventListener('input', () => { mark(); if (v.refreshAfter === 'KEYPRESS') { clearTimeout(timer); timer = setTimeout(send, 600); } });
  // Pasted text keeps the formatting the field allows and loses everything else
  box.addEventListener('paste', e => {
    e.preventDefault();
    const html = e.clipboardData.getData('text/html');
    const from = h('div', {}, html ? nodes(html) : e.clipboardData.getData('text/plain').split('\n').flatMap((x, i) => i ? [h('br'), x] : [x]));
    document.execCommand('insertHTML', false, from.innerHTML); mark();
  });
  box.addEventListener('drop', e => e.preventDefault());
  me.el = h('div', { class: 'styled-edit', id: uid() }, bar, box);
  // Moving to the toolbar isn't leaving the field
  me.el.addEventListener('focusout', e => { if (!me.moving && !me.el.contains(e.relatedTarget)) send(); });
  me.box = box; me.el.editor = me;
  mark(); editors.set(id, me);
  return me.el;
}
/** Before a redraw: remembers where someone is typing in an editor. The result puts them back afterwards. */
export function keepEditor(el) {
  const box = document.activeElement?.closest?.('.styled-box'), me = box && el.contains(box) && box.parentElement.editor, s = getSelection();
  if (!me || !s.rangeCount) return () => {};
  const r = s.getRangeAt(0), at = [r.startContainer, r.startOffset, r.endContainer, r.endOffset];
  me.moving = true;
  return () => {
    me.moving = false;
    if (!box.isConnected) return;
    box.focus({ preventScroll: true });
    if (!box.contains(at[0]) || !box.contains(at[2])) return;
    const n = document.createRange(); n.setStart(at[0], at[1]); n.setEnd(at[2], at[3]);
    s.removeAllRanges(); s.addRange(n);
  };
}
