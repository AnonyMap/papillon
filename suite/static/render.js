// Draws an evaluated interface. Every component arrives as {"#t": type, "#id": id, ...}.
import { styledEditor, styledText, keepEditor } from './styled.js';
import { stoppedNote, btn, table, inUse, timeZone, fill, h, icon, api, act, session, uid, toast, select, dialog, confirmBox, popMenu, field } from './core.js';

export const list = v => v == null ? [] : Array.isArray(v) ? v : [v];
/** Milliseconds as days and time, the way expressions show an interval: 1 02:03:04 */
function elapsed(ms) {
  const t = Math.abs(ms), two = n => String(n).padStart(2, '0'), part = t % 1000;
  return `${ms < 0 ? '-' : ''}${Math.floor(t / 864e5)} ${[t / 36e5 % 24, t / 6e4 % 60, t / 1e3 % 60].map(n => two(Math.floor(n))).join(':')}${part ? '.' + String(part).padStart(3, '0') : ''}`;
}
/** Reads server values: dates, decimals and references arrive wrapped. */
export function plain(v) { if (v && typeof v === 'object' && !Array.isArray(v)) { for (const k of ['$dec', '$date', '$dt', '$time']) if (k in v) return v[k]; if ('$interval' in v) return elapsed(v.$interval); if ('$obj' in v) return v.label ?? v.id; } return v; }
export function text(v) {
  if (v == null) return '';
  if (Array.isArray(v)) return v.map(text).join(', ');
  if (typeof v === 'object') {
    if ('$date' in v) return new Date(v.$date + 'T00:00').toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' });
    if ('$dt' in v) return new Date(v.$dt).toLocaleString(undefined, { timeZone: timeZone(), dateStyle: 'medium', timeStyle: 'short' });
    const p = plain(v); if (p !== v) return String(p);
    if (v['#t']) return ''; return JSON.stringify(v);
  }
  return v === true ? 'Yes' : v === false ? 'No' : String(v);
}
/** Process snapshots are already masked on the server, including the raw view. */
export function processVariables(x) {
  function value(v) {
    if (v == null) return '—';
    if (v === '') return '“”';
    if (Array.isArray(v)) {
      if (!v.length) return 'Empty list';
      const items = () => h('ol', {}, v.map(item => h('li', {}, value(item))));
      if (v.length <= 5) return items();
      const fold = h('details', {}, h('summary', {}, v.length + ' items'));
      fold.addEventListener('toggle', () => { if (fold.open && fold.childElementCount === 1) fold.append(items()); });
      return fold;
    }
    if (typeof v !== 'object' || plain(v) !== v) return text(v);
    if (typeof v.$title === 'string' && v.$v) return h('details', {}, h('summary', {}, v.$title), value(v.$v));
    const fields = Object.entries(v.$type && v.$v || v);
    return fields.length ? h('dl', {}, fields.map(([k, item]) => [h('dt', {}, k), h('dd', {}, value(item))])) : 'Empty map';
  }
  const rows = x.variableRows || Object.entries(x.variables || {}).map(([name, value]) => ({ name, value }));
  const raw = h('pre', { class: 'out', hidden: true, tabindex: 0 });
  const toggle = btn('Show raw JSON', () => {
    raw.hidden = !raw.hidden;
    raw.textContent = raw.hidden ? '' : JSON.stringify(x.variables, null, 2);
    toggle.textContent = raw.hidden ? 'Show raw JSON' : 'Hide raw JSON';
    toggle.setAttribute('aria-expanded', String(!raw.hidden));
  }, 'small', { 'aria-expanded': 'false' });
  return h('div', {}, table(['Name', 'Type', 'Value'], rows.map(r => [r.name, r.type || '—', value(r.value)]), 'No process variables.'), toggle, raw);
}

function eventAvatar(v, actor) {
  if (!actor || v.displayUser === 'NONE' || !v.displayUser && !v.eventStyle) return null;
  const custom = list(v.displayUserColorScheme?.colors).map(color).filter(Boolean);
  const palette = custom.length ? custom : ({
    VIBRANT: ['#a32667', '#006d85', '#743cc4'], CLASSIC: ['#35588b', '#5b626c', '#2d7064'],
  })[v.displayUserColorScheme] || ['#5e478b', '#296ea4', '#a2432a', '#23745d'];
  const bg = palette[Array.from(actor).reduce((sum, x) => sum + x.codePointAt(0), 0) % palette.length];
  return h('span', { class: 'avatar', 'aria-hidden': 'true', style: { backgroundColor: bg, color: on(bg) } },
    actor.trim().split(/\s+/).slice(0, 2).map(s => s.slice(0, 1)).join('').toUpperCase());
}
export function eventHistory(events, v = {}) {
  const value = v => v == null ? '—' : v === '' ? '“”' : text(v);
  if (!events?.length) return h('p', { class: 'muted' }, text(v.emptyListMessage) || 'No events yet.');
  const options = { timeZone: timeZone(), timeZoneName: v.formatTimestamp === 'DATE_TIME_TIMEZONE' ? 'short' : undefined };
  return h('ol', { class: 'event-history', 'data-style': v.eventStyle }, events.map(e => {
    const at = new Date(e.at.replace(' ', 'T') + 'Z');
    const stamp = v.formatTimestamp === 'DATE' ? at.toLocaleDateString(undefined, options) : at.toLocaleString(undefined, options);
    const changes = e.changes?.length && h('ul', {}, e.changes.map(c => h('li', {}, h('strong', {}, c.label), ' ', value(c.old), ' → ', value(c.new))));
    const replies = e.thread && h('ol', { 'aria-label': 'Replies' });
    const draw = () => fill(replies, e.replies.map(r => h('li', {}, h('strong', {}, r.actor),
      h('span', { class: 'muted' }, ' · ' + new Date(r.at.replace(' ', 'T') + 'Z').toLocaleString(undefined, options)),
      h('p', {}, r.comment))));
    if (replies) draw();
    const reply = e.canReply && v.reply && h('button', { type: 'button', class: 'linkish', onclick: () => {
      const comment = h('p', { id: uid() }, e.comment), error = h('p', { id: uid(), class: 'error', role: 'alert' });
      const input = h('textarea', { rows: 4, maxlength: 2000, required: true, 'aria-label': 'Reply',
        'aria-describedby': comment.id + ' ' + error.id, oninput: () => { error.textContent = ''; } });
      // The same key on a second press keeps one reply when the first answer was lost.
      const key = Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2, '0')).join('');
      dialog('Reply to comment', [comment, input, error], [['Cancel', () => {}], ['Post reply', async () => {
        if (!input.value.trim()) { error.textContent = 'Enter a reply.'; input.focus(); return false; }
        const result = await v.reply(e.page, { thread: e.thread, message: input.value, key });
        if (!result) return false;
        e.replies.push(result);
        draw();
      }, 'primary']]);
      input.focus();
    } }, 'Reply');
    return h('li', {}, eventAvatar(v, e.actor), h('strong', {}, e.label || e.operation), e.actor && [' by ', e.actor],
      h('span', { class: 'muted' }, ' · ' + stamp), e.comment && h('p', {}, e.comment), replies, reply,
      changes ? v.collapseDetailsByDefault ? h('details', {}, h('summary', {}, 'Changes'), changes) : changes : null);
  }));
}
export function historyPages(v, next) {
  if (v.unavailable) return h('p', { class: 'muted' }, 'History unavailable.');
  if (!v.more && !v.showSearchBox && !v.showReverseSortButton) return eventHistory(v.events, v);
  const events = [...v.events], body = h('div', {}, eventHistory(events, v));
  let oldest = false, page = 0;
  const update = () => {
    const term = search?.value?.trim().toLowerCase() || '';
    const rows = events.filter(e => [e.actor, e.label, e.operation, e.comment, ...list(e.replies).flatMap(r => [r.actor, r.comment])].join(' ').toLowerCase().includes(term));
    fill(body, eventHistory(oldest ? rows.reverse() : rows, v));
  };
  const search = v.showSearchBox && h('input', { type: 'search', 'aria-label': 'Search events', placeholder: 'Search events', oninput: update });
  const reverse = v.showReverseSortButton && h('button', { type: 'button', class: 'btn small', onclick: () => {
    oldest = !oldest; reverse.textContent = oldest ? 'Show newest first' : 'Show oldest first'; update();
  } }, 'Show oldest first');
  const more = v.more && h('button', { type: 'button', class: 'btn small', onclick: async () => {
    more.disabled = true;
    try {
      const result = await next(page + 1);
      if (!result) return;
      if (result.unavailable) return toast('History unavailable.', true);
      page++;
      for (const event of result.events) events.push(event);
      // Sources can cover different time ranges. Preserve configured SQL sorts for tracked changes.
      if (events[0] && !('operation' in events[0])) events.sort((a, b) => b.at.localeCompare(a.at));
      more.hidden = !result.more;
      update();
    } finally { more.disabled = false; }
  } }, 'Load more events');
  return h('div', {}, h('div', { class: 'row' }, search, reverse), body, more);
}
function historyList(v, cx) {
  v = { ...v, reply: (page, reply) => cx.history(v['#id'], page, reply) };
  const full = () => historyPages(v, page => cx.history(v['#id'], page));
  const preview = v.eventStyle === 'PREVIEW_LIST' || !v.eventStyle && v.previewListPageSize != null;
  const limit = Math.max(1, Math.min(10, Number(v.previewListPageSize) || 5));
  if (preview && !v.unavailable && (v.more || v.events.length > limit)) {
    return wrap(v, cx, h('div', {}, eventHistory(v.events.slice(0, limit), v), h('button', { type: 'button', class: 'linkish',
      onclick: () => dialog(text(v.label) || 'History', full(), [], 'big') }, 'View all events')));
  }
  return wrap(v, cx, full());
}
const same = (a, b) => JSON.stringify(plain(a)) === JSON.stringify(plain(b));
const NAMED = { WHITE: '#ffffff', BLACK: '#000000', TRANSPARENT: 'transparent', ACCENT: 'var(--accent)', POSITIVE: 'var(--good)', NEGATIVE: 'var(--bad)', SECONDARY: 'var(--muted)', STANDARD: 'var(--ink)', WARN: 'var(--warn)', INFO: 'var(--info)', SUCCESS: 'var(--good)', ERROR: 'var(--bad)' };
const color = c => typeof c === 'string' ? NAMED[c.toUpperCase()] || (/^#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(c) ? c : null) : null;
/** Black or white, whichever reads better on a background. */
const on = c => {
  if (!c?.startsWith('#')) return '#fff';
  const hex = c.length <= 5 ? [...c.slice(1)].map(d => d + d).join('') : c.slice(1);
  const alpha = hex.length === 8 ? parseInt(hex.slice(6), 16) / 255 : 1;
  const [r, g, b] = [0, 2, 4].map(i => {
    const x = 1 - alpha + alpha * parseInt(hex.slice(i, i + 2), 16) / 255;
    return x <= .04 ? x / 12.92 : ((x + .055) / 1.055) ** 2.4;
  });
  return .2126 * r + .7152 * g + .0722 * b > .21 ? '#1c1a27' : '#fff';
};
const SAFE = u => { try { const x = new URL(u, location.href); return ['http:', 'https:', 'mailto:', 'tel:'].includes(x.protocol) ? x.href : null; } catch { return null; } };
const RAINFOREST = ['#073d65', '#14618a', '#138297', '#149e94', '#61bc88'];
const SERIES = ['#c2540a', '#3d5a99', '#1b7f5c', '#8a4f9e', '#9a6a00', '#5d6475'];

/**
 * cx: { send(id, body), errors: {id: message}, go: {record, task, start, page}, design }
 */
export function render(v, cx) {
  if (v == null || v === '' || v.showWhen === false) return null;
  if (Array.isArray(v)) return v.map(x => render(x, cx));
  if (typeof v !== 'object') return document.createTextNode(text(v));
  const t = v['#t'];
  if (!t) return document.createTextNode(text(v));
  const f = C[t] || C[t.replace(/ByIndex$/, '')] || (/^pickerField/.test(t) && C.pickerField) || (/Link$/.test(t) && (x => anchor(x, cx, text(x.label) || 'Link'))) || unknown;
  const e = f(v, cx);
  if (e instanceof Element) {
    if (['formLayout', 'wizardLayout', 'paneLayout', 'pane', 'headerContentLayout'].includes(t)) {
      const focus = v.focusOnFirstInput ?? ['formLayout', 'wizardLayout'].includes(t);
      if (focus && !v.skipAutoFocus) e.dataset.focusFirst = v['#id'] || '';
      else if (v.focusOnFirstInput === false || v.skipAutoFocus) e.dataset.skipFocus = '';
    }
    if (v.accessibilityText && t !== 'kpiField') {
      const help = h('span', { class: 'sr', id: uid() }, text(v.accessibilityText));
      const target = e.classList.contains('field') ? e.querySelector('[data-f],[role=img],[role=progressbar],iframe') || e : e;
      target.setAttribute('aria-describedby', [target.getAttribute('aria-describedby'), help.id].filter(Boolean).join(' '));
      e.append(help);
    }
    // Keep a stable owner for interactive children that aren't text fields.
    if (v['#id']) e.dataset.owner = v['#id'];
    if (SPACE[v.marginAbove]) e.style.marginTop = SPACE[v.marginAbove];
    if (SPACE[v.marginBelow]) { e.style.marginBottom = SPACE[v.marginBelow]; e.dataset.marginBelow = v.marginBelow; }
  }
  if (cx.design && e instanceof Element && v['#id']) { e.dataset.cid = v['#id']; e.dataset.t = t; if (v['#span']) e.dataset.span = v['#span']; }
  return e;
}
const unknown = v => h('div', { class: 'unknown' }, `Papillon doesn’t draw ${v['#t']} yet`);
const kids = (v, cx) => list(v).map(x => render(x, cx));

/** Label, help, control and messages in one block. */
/** What a validation says, and whether it waits for the form to be submitted. */
const says = x => text(x?.message ?? x), waits = x => text(x?.validateAfter).toUpperCase() === 'SUBMIT';
/** Messages for a layout: they have no field to touch first, so they show at once unless they wait for submit. */
function notices(v, cx) {
  const all = [...list(v.validations).filter(x => !waits(x)).map(says).filter(Boolean), ...(cx.errors?.[v['#id']] ? [cx.errors[v['#id']]] : [])];
  return [...new Set(all)].map(m => h('p', { class: 'error', role: 'alert', tabindex: -1 }, m));
}
/** The help icon beside a label. Pointing at it or focusing it shows the text; Escape hides it. */
function helpTip(v) {
  const t = text(v.helpTooltip).trim(), id = uid();
  return t && h('button', { type: 'button', class: 'tip', 'aria-label': 'Help', 'aria-describedby': id, onclick: e => { e.preventDefault(); e.currentTarget.focus(); e.currentTarget.classList.remove('dismissed'); },
    onblur: e => e.currentTarget.classList.remove('dismissed'),
    onkeydown: e => {
      if (e.key === 'Escape' && !e.currentTarget.classList.contains('dismissed')) {
        e.preventDefault(); e.stopPropagation(); e.currentTarget.classList.add('dismissed');
      }
    } },
    icon('question-circle'), h('span', { class: 'tip-text', role: 'tooltip', id }, t));
}
function wrap(v, cx, control, o = {}) {
  const id = v['#id'], pos = v.labelPosition || 'ABOVE';
  const msgs = [...list(v.validations).filter(x => !waits(x)).map(says).filter(m => m && cx.tried?.has(id)), ...(cx.errors?.[id] ? [cx.errors[id]] : [])];
  const c = control.matches?.('input,select,textarea') ? control : control.querySelector?.('input,select,textarea');
  const cid = c && (c.id || (c.id = uid())), lid = uid(), mid = uid();
  if (c && !o.group) {
    c.dataset.f = id;
    if (v.required) c.setAttribute('aria-required', 'true');
    if (pos === 'COLLAPSED' || !v.label) {
      const name = text(v.label || v.accessibilityText || v.placeholder || v.instructions);
      if (name && !c.hasAttribute('aria-label')) c.setAttribute('aria-label', name);
    }
  }
  if (o.group) control.querySelectorAll('input,select,textarea').forEach(x => { x.dataset.f ??= id; });
  if (msgs.length && c) {
    c.setAttribute('aria-invalid', 'true');
    c.setAttribute('aria-describedby', [c.getAttribute('aria-describedby'), mid].filter(Boolean).join(' '));
  }
  const lab = v.label && pos !== 'COLLAPSED' && (c && !o.group ? h('label', { class: 'lbl', for: cid }, text(v.label), v.required && !v.readOnly && h('span', { class: 'req', 'aria-hidden': 'true' }, ' *')) : h('div', { class: 'lbl', id: lid }, text(v.label), v.required && !v.readOnly && h('span', { class: 'req', 'aria-hidden': 'true' }, ' *')));
  if (o.group) { control.setAttribute('role', o.group); if (lab) control.setAttribute('aria-labelledby', lid); else if (v.label) control.setAttribute('aria-label', text(v.label)); }
  const tip = lab && helpTip(v);
  return h('div', { class: 'field' + (pos === 'ADJACENT' ? ' side' : '') + (msgs.length ? ' bad' : '') }, tip ? h('div', { class: 'lbl-row' }, lab, tip) : lab, h('div', { class: 'ctl' }, v.instructions && pos !== 'COLLAPSED' && h('p', { class: 'help' }, text(v.instructions)), o.search, control,
    h('div', { id: mid, class: 'msgs', role: msgs.length ? 'alert' : null, tabindex: msgs.length ? -1 : null }, [...new Set(msgs)].map(m => h('p', { class: 'error' }, m)))));
}
const readonly = (v, cx, shown) => wrap(v, cx, h('div', { class: 'ro' }, shown || h('span', { class: 'muted' }, '–')));
// refreshAfter: "KEYPRESS" saves once typing pauses, as well as on leaving the field
const typing = (v, save) => { let t, last = v.refreshAfter === 'KEYPRESS' ? text(v.value) : undefined; const now = x => { clearTimeout(t); if (x !== last) { last = x; save(x); } }; return { 'data-live': v.refreshAfter === 'KEYPRESS' ? '1' : null, onchange: e => now(e.target.value), oninput: v.refreshAfter === 'KEYPRESS' && (e => { clearTimeout(t); const x = e.target.value; t = setTimeout(() => e.target.isConnected && now(x), 400); }) }; };
const change = (v, cx, value) => { cx.tried?.add(v['#id']); cx.send(v['#id'], { value }); };
function counted(v, cx, e) {
  if (!v.showCharacterCount || e.maxLength < 0 || v.readOnly) return wrap(v, cx, e);
  const count = h('span', { class: 'char-count muted', id: uid() });
  const update = () => { count.textContent = e.value.length + ' / ' + e.maxLength; };
  update();
  e.addEventListener('input', update);
  const field = wrap(v, cx, e);
  e.after(count);
  e.setAttribute('aria-describedby', [e.getAttribute('aria-describedby'), count.id].filter(Boolean).join(' '));
  return field;
}
// Legacy forms often have just a label. Never infer a numeric keyboard
// from identifiers (invoice numbers and postal codes can include letters).
function textHints(v) {
  const label = text(v.label).trim();
  const purpose = v.inputPurpose || (/^e-?mail( address)?$/i.test(label) ? 'EMAIL'
    : /^(mobile |home |work |contact )?(phone|telephone)( number)?$/i.test(label) ? 'PHONE_NUMBER' : '');
  const autocomplete = { EMAIL: 'email', PHONE_NUMBER: 'tel', NAME: 'name', STREET_ADDRESS: 'street-address', POSTAL_CODE: 'postal-code', OFF: 'off' }[purpose];
  const inputmode = { EMAIL: 'email', PHONE_NUMBER: 'tel' }[purpose] ||
    (!purpose && /^(amount|total due|price|cost)( \([A-Z]{3}\))?$/i.test(label) ? 'decimal' : null);
  return { autocomplete, inputmode };
}
// Keep the editable string separate from the canonical value sent to the server.
function separators(locale) {
  let parts;
  try { parts = new Intl.NumberFormat(locale?.replaceAll('_', '-') || undefined).formatToParts(12345.6); }
  catch { parts = new Intl.NumberFormat().formatToParts(12345.6); }
  const part = type => parts.find(p => p.type === type)?.value;
  return { decimal: part('decimal'), group: part('group') };
}
export function fieldValue(type, raw, locale = session.user?.locale) {
  const s = raw.trim();
  if (!s) return '';
  if (type === 'Integer' || type === 'Decimal') {
    const { decimal, group } = separators(locale), [whole, fraction, ...rest] = s.replace(/^[+-]/, '').split(decimal);
    const bad = () => { throw new Error(type === 'Integer' ? 'Enter a whole number, for example 1234.' : 'Enter a number, for example 1234' + decimal + '56.'); };
    if (rest.length || fraction != null && (type === 'Integer' || !/^\d+$/.test(fraction))) bad();
    const groups = group && whole.includes(group) ? whole.split(group) : whole.split(/\s/);
    if (groups.length > 1 ? !/^\d{1,3}$/.test(groups[0]) || groups.slice(1).some(x => !/^\d{3}$/.test(x)) :
        !/^\d+$/.test(whole) && (whole || !fraction)) bad();
    const value = (s.startsWith('-') ? '-' : '') + (groups.join('') || '0') + (fraction ? '.' + fraction : '');
    if (!Number.isFinite(+value)) bad();
    return value;
  }
  const [date, time, ...extra] = type === 'Time' ? ['', s] : s.split(/[T ]/);
  if (type !== 'Time' && (!/^\d{4}-\d\d-\d\d$/.test(date) || date.startsWith('0000') ||
      !Number.isFinite(Date.parse(date)) || new Date(date).toISOString().slice(0, 10) !== date || type === 'Date' && time != null))
    throw new Error('Enter a real date as YYYY-MM-DD, for example 2028-02-29.');
  if (type === 'Date') return date;
  if (extra.length || !/^([01]\d|2[0-3]):[0-5]\d$/.test(time))
    throw new Error('Enter a time from 00:00 to 23:59' + (type === 'Time' ? '.' : ' after the date, for example 2028-02-29 14:30.'));
  return type === 'Time' ? time : date + 'T' + time;
}

// The browser's own date and time inputs follow its language and work with a phone's picker.
export function entryControl(e, type) {
  e.type = { Date: 'date', DateTime: 'datetime-local', Time: 'time' }[type] || 'text';
  return e;
}

function formatted(type, show = plain) {
  return (v, cx) => {
    if (v.readOnly) return typed(type === 'Date' ? 'date' : 'text')(v, cx);
    const id = v['#id'], draft = cx.invalid?.get(id);
    const value = String(show(v.value) ?? '');
    const e = h('input', { type: 'text', disabled: v.disabled, value: draft?.raw ?? (type === 'Decimal' ? value.replace('.', separators(session.user?.locale).decimal) : value),
      style: type === 'Date' ? { textAlign: v.align?.toLowerCase() } : null,
      placeholder: v.placeholder,
      inputmode: { Integer: 'numeric', Decimal: 'decimal' }[type],
      ...typing(v, raw => {
        let x;
        try { x = e.validity.badInput ? impossible() : fieldValue(type, raw); }
        catch (err) {
          cx.invalid?.set(id, { raw, message: err.message });
          error(err.message);
          return;
        }
        cx.invalid?.delete(id);
        error('');
        change(v, cx, !x ? null : type === 'Date' ? { $date: x } : type === 'DateTime' ? { $wall: x, $zone: timeZone() } :
          type === 'Integer' && Number.isSafeInteger(+x) ? +x : x);
      }) });
    // The browser keeps an impossible date to itself: its value is empty and no change is announced
    const impossible = () => { throw new Error(type === 'Date' ? 'This date doesn’t exist or isn’t complete.' : 'This date and time doesn’t exist or isn’t complete.'); };
    e.addEventListener('blur', () => {
      if (!e.validity.badInput) return;
      try { impossible(); } catch (err) { cx.invalid?.set(id, { raw: '', message: err.message }); error(err.message); }
    });
    const field = wrap(v, cx, entryControl(e, type)), msgs = field.querySelector('.msgs');
    function error(message) {
      if (message) {
        e.dataset.invalid = text(v.validationGroup).trim().toLowerCase();
        e.setAttribute('aria-invalid', 'true');
        e.setAttribute('aria-describedby', msgs.id);
        msgs.setAttribute('role', 'alert');
        fill(msgs, h('p', { class: 'error' }, message));
      } else if (e.hasAttribute('data-invalid')) {
        delete e.dataset.invalid;
        e.removeAttribute('aria-invalid');
        e.removeAttribute('aria-describedby');
        msgs.removeAttribute('role');
        fill(msgs);
      }
    }
    if (draft) error(draft.message);
    return field;
  };
}
function typed(type, read = x => x, show = plain, extra = {}) {
  return (v, cx) => {
    const textAlign = type === 'date' && { LEFT: 'left', CENTER: 'center', RIGHT: 'right' }[v.align];
    if (v.readOnly && type !== 'password') {
      const field = readonly(v, cx, text(v.value));
      if (textAlign) field.querySelector('.ro').style.textAlign = textAlign;
      return field;
    }
    const e = h('input', { type, style: textAlign ? { textAlign } : null, autocomplete: type === 'password' ? (v.readOnly ? 'off' : 'new-password') : null, readonly: !!v.readOnly, value: show(v.value) ?? '', disabled: v.disabled, placeholder: v.placeholder, maxlength: v.characterLimit, ...(type === 'text' && v['#t'] === 'textField' && textHints(v)), ...extra, ...typing(v, x => change(v, cx, x === '' ? null : read(x))) });
    return v['#t'] === 'textField' ? counted(v, cx, e) : wrap(v, cx, e);
  };
}
/** Choices by position, so the server can refuse anything it didn't offer. */
function choices(v) {
  const L = list(v.choiceLabels), V = v['#t'].endsWith('ByIndex') ? L.map((_, i) => i + 1) : list(v.choiceValues), cur = list(v.value);
  return L.map((l, i) => ({ l: text(l), i: i + 1, on: cur.some(c => same(c, V[i])) }));
}
// A concurrent insert or delete can move a record to another index.
function choice(v, index) {
  return v.choiceValue && index ? { recordChoice: list(v.choiceValues)[index - 1] } : index;
}
// Data Preview related keys only. Replace only the options. Keep the selected key and ignore superseded requests.
export function recordSearch(name, first, load, disabled = false) {
  let seq = 0, timer, page = 0, options = first, hasNext = true, term = '';
  const control = h('select', { disabled, 'aria-label': name });
  const previous = h('button', { type: 'button', class: 'btn small', onclick: () => fetchPage(page - 1) }, 'Previous choices');
  const next = h('button', { type: 'button', class: 'btn small', onclick: () => fetchPage(page + 1) }, 'Next choices');
  const search = h('input', { type: 'search', disabled, 'data-live': '1', placeholder: 'Search records', 'aria-label': 'Search ' + name, oninput: () => {
    clearTimeout(timer);
    seq++;
    control.disabled = previous.disabled = next.disabled = true;
    timer = setTimeout(() => fetchPage(0), 200);
  } });
  function show(rows, more) {
    hasNext = more;
    term = search.value;
    const selected = control.value && options[+control.value];
    options = rows.slice();
    if (selected && !options.some(x => same(x.value, selected.value))) options.unshift(selected);
    fill(control, h('option', { value: '' }, rows.length ? 'Choose…' : 'No matches'),
      options.map((x, i) => h('option', { value: i, selected: !!selected && same(x.value, selected.value) }, x.label)));
    control.disabled = disabled;
    previous.disabled = disabled || !page;
    next.disabled = disabled || !more;
  }
  async function fetchPage(index) {
    const n = ++seq;
    control.disabled = previous.disabled = next.disabled = true;
    try {
      const result = await load(search.value, index);
      if (seq !== n || !result) return;
      page = index;
      show(result.choices, result.more);
    } catch (e) { toast(e.message, true); }
    finally {
      if (seq === n) {
        search.value = term;
        control.disabled = disabled;
        previous.disabled = disabled || !page;
        next.disabled = disabled || !hasNext;
      }
    }
  }
  show(first, true);
  return { control, bar: h('div', { class: 'row' }, search, previous, next), selected: () => options[+control.value] };
}
// Keep the original positions and checked inputs when filtering the loaded labels.
function choiceField(v, cx, control, rows, group) {
  // As in Appian, only dropdowns and multiple dropdowns offer a search box
  const mode = v.searchDisplay || 'AUTO', searchable = /^(dropdownField|multipleDropdownField)/.test(v['#t']);
  let search;
  if (searchable && (mode === 'ON' || mode === 'AUTO' && rows.length > 11)) {
    const items = [...control.children].slice(group ? 0 : 1); // Skip the dropdown placeholder.
    search = h('input', { type: 'search', disabled: v.disabled, placeholder: 'Search choices',
      'aria-label': 'Search choices', oninput: () => {
        const term = search.value.trim().toLowerCase();
        rows.forEach((x, i) => { items[i].hidden = !x.l.toLowerCase().includes(term); });
      } });
  }
  return wrap(v, cx, control, { group, search });
}
function dropdown(v, cx) {
  const c = choices(v);
  if (v.readOnly) return readonly(v, cx, c.filter(x => x.on).map(x => x.l).join(', '));
  if (v['#t'].startsWith('multiple')) return boxes(v, cx);
  const e = h('select', { disabled: v.disabled, onchange: () => change(v, cx, choice(v, e.value ? +e.value : null)) }, h('option', { value: '' }, text(v.placeholder || v.placeholderLabel) || 'Choose…'), c.map(x => h('option', { value: x.i, selected: x.on }, x.l)));
  return choiceField(v, cx, e, c);
}
function choiceClasses(v) {
  const cards = v.choiceStyle === 'CARDS', end = v.choicePosition ? v.choicePosition === 'END' : cards;
  return (cards ? ' choice-cards' : '') + (end ? ' choice-end' : '');
}
function boxes(v, cx) {
  const c = choices(v);
  if (v.readOnly) return readonly(v, cx, c.filter(x => x.on).map(x => x.l).join(', '));
  const box = h('div', { class: 'opts' + choiceClasses(v) + (v.choiceLayout === 'COMPACT' ? ' row' : '') }, c.map(x => h('label', {}, h('input', { type: 'checkbox', checked: x.on, disabled: v.disabled, value: x.i, onchange: () => change(v, cx, [...box.querySelectorAll('input:checked')].map(i => choice(v, +i.value))) }), x.l)));
  const field = choiceField(v, cx, box, c, 'group');
  if (v['#t'].startsWith('multipleDropdown') && v.placeholder && !c.some(x => x.on)) box.before(h('span', { class: 'muted' }, text(v.placeholder)));
  return field;
}
function radio(v, cx) {
  const c = choices(v), name = uid();
  if (v.readOnly) return readonly(v, cx, c.filter(x => x.on).map(x => x.l).join(', '));
  return wrap(v, cx, h('div', { class: 'opts' + choiceClasses(v) + (v.choiceLayout === 'COMPACT' ? ' row' : '') }, c.map(x => h('label', {}, h('input', { type: 'radio', name, checked: x.on, disabled: v.disabled, onchange: () => change(v, cx, choice(v, x.i)) }), x.l))), { group: 'radiogroup' });
}
function toggle(v, cx) {
  if (v.readOnly) return readonly(v, cx, text(!!v.value));
  const e = h('input', { type: 'checkbox', class: v['#t'] === 'toggleField' ? 'switch' : '', checked: v.value === true, disabled: v.disabled, onchange: () => change(v, cx, e.checked) });
  return wrap({ ...v, label: v.label }, cx, h('label', { class: 'one' + choiceClasses(v) }, e, text(v.choiceLabel)));
}
function fileButton(v, label, onclick, input) {
  const c = color(v.buttonColor) || 'var(--muted)', display = input && v.buttonDisplay;
  const el = h(input ? 'span' : 'button', { class: 'btn file-button', type: input ? null : 'button', onclick,
    'data-style': v.buttonStyle || 'OUTLINE', 'data-size': v.buttonSize || 'SMALL' },
    ['ICON', 'LABEL_AND_ICON'].includes(display) && icon('upload'), display !== 'ICON' && label, input);
  el.style.setProperty('--file-color', c);
  el.style.setProperty('--file-ink', on(c));
  return el;
}
function upload(v, cx) {
  const id = v['#id'], pending = cx.uploads?.get(id);
  const cur = list(v.value), actions = list(v.documentActions);
  const named = d => (d.label || 'Document') + (d.ext ? '.' + d.ext : '');
  const edit = (d, action) => {
    const name = action === 'EDIT_NAME', title = name ? 'Edit name' : 'Edit description';
    const control = h(name ? 'input' : 'textarea', { value: (name ? d.upload.name : d.upload.description) ?? '', maxlength: name ? 200 : 4000, rows: name ? null : 4 });
    const screen = names.closest('.screen');
    const box = dialog(title, field(name ? 'File name without extension' : 'Description', control), [
      ['Cancel', () => {}], ['Save', async () => {
        if (name && (!control.value.trim() || /^\.{1,2}$/.test(control.value.trim()) || /[\\/"'<>:;|?*\x00-\x1f]/.test(control.value))) {
          control.focus(); throw new Error('Enter a valid file name');
        }
        return await cx.send(id, { editUpload: { document: d.id, action, text: control.value } }) === true;
      }, 'primary']
    ]);
    // A successful save replaces the original menu button.
    box.el.addEventListener('close', () => screen?.querySelector('[data-upload="' + CSS.escape(d.id) + '"]')?.focus());
    control.focus();
    if (name) control.select();
  };
  const file = d => {
    const portal = cx.go?.portalPage, label = portal ? d.upload?.name || 'Uploaded file' : named(d);
    const download = !portal && (v.documentActions == null || actions.includes('DOWNLOAD'));
    const preview = !portal && actions.includes('PREVIEW') && (() => dialog(label, viewer({ document: d, height: 'EXTRA_TALL', hideDownload: !download }, cx), [], 'big'));
    const edits = d.upload && !v.readOnly && !v.disabled && !cx.design && (!portal || cx.go.upload)
      ? ['EDIT_NAME', 'EDIT_DESCRIPTION'].filter(a => actions.includes(a)) : [];
    if (!edits.length) return [download ? h('a', { href: imageSource(d) }, label) : label,
      preview && h('button', { type: 'button', class: 'linkish', disabled: v.disabled, onclick: preview }, 'Preview')];
    return [h('span', { style: { overflowWrap: 'anywhere' } }, label),
      h('button', { type: 'button', class: 'btn', data: { upload: d.id }, 'aria-label': 'Actions for ' + label, 'aria-haspopup': 'menu',
        onclick: e => popMenu(e.currentTarget, [
          download && ['download', 'Download', () => h('a', { href: imageSource(d), download: '' }).click()],
          preview && ['eye', 'Preview', preview],
          ...edits.map(action => ['pencil', action === 'EDIT_NAME' ? 'Edit name' : 'Edit description', () => edit(d, action)])
        ]) }, 'Actions')];
  };
  const names = h('ul', { class: 'files', style: cur.length && v.showBorder !== false ? { border: '1px solid var(--line)', padding: '8px' } : null }, cur.map((d, i) => h('li', { title: d.upload?.description ?? v.fileDescriptions?.[i], style: { display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: '6px' } }, icon('file'), file(d),
    !v.readOnly && !v.disabled && (!cx.go?.portalPage || cx.go.upload) && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Remove ' + named(d), title: 'Remove', onclick: () => cx.uploads?.has(id) ? toast('Wait for the upload to finish', true) : change(v, cx, cur.filter(x => x !== d).map(x => x.id)) }, icon('times')))));
  if (v.readOnly || cx.go?.portalPage && !cx.go.upload) return wrap(v, cx, names);
  const expanded = v.dropZoneStyle === 'EXPANDED';
  const e = h('input', { type: 'file', 'aria-label': text(v.label) || 'Upload', accept: cx.go?.portalPage ? '.pdf,.png,.jpg,.jpeg' : null, multiple: v.maxSelections !== 1, disabled: v.disabled, onchange: () => send([...e.files]) });
  // The input itself may be replaced by an unrelated field save.
  if (pending) { pending.enable = () => { e.disabled = !!v.disabled; }; e.disabled = true; }
  async function send(files) {
    if (!files.length || e.disabled || cx.design) return;
    if (v.maxSelections > 0 && files.length + (v.maxSelections === 1 ? 0 : cur.length) > v.maxSelections) {
      toast('Choose at most ' + v.maxSelections + ' files in total', true);
      e.value = '';
      return;
    }
    const f = new FormData();
    for (const x of files) f.append('file', x);
    const lock = { enable: () => { e.disabled = !!v.disabled; } };
    cx.uploads?.set(id, lock);
    e.disabled = true;
    try {
      const scope = cx.screen && actions.some(a => ['EDIT_NAME', 'EDIT_DESCRIPTION'].includes(a));
      const r = cx.go?.portalPage ? await cx.go.upload(f, scope && id) : await api('POST', scope ? 'documents?' + new URLSearchParams({ screen: cx.screen, field: id }) : 'documents', f);
      cx.tried?.add(id);
      await cx.send(id, { value: [...(v.maxSelections === 1 ? [] : cur.map(d => d.id)), ...r.map(x => x.id)] });
    } catch (x) {
      const why = x.code === 0 ? 'The connection was lost. Could not confirm the upload.' : x.message;
      toast(x.code === 0 || x.code >= 500 ? why + ' Choose the file again to retry.' : why, true);
    } finally { cx.uploads?.delete(id); lock.enable(); e.value = ''; }
  }
  const zone = h('div', { class: 'btn-row', style: expanded ? { padding: '32px 12px', border: '1px dashed var(--muted)', justifyContent: 'center' } : null,
    ondragover: event => event.preventDefault(), ondrop: event => { event.preventDefault(); send([...event.dataTransfer.files]); } },
    fileButton(v, 'Upload', null, e), !v.disabled && expanded && h('span', { class: 'muted' }, 'or drop files here'),
    !cur.length && v.placeholder && h('span', { class: 'muted' }, text(v.placeholder)));
  return wrap(v, cx, h('div', {}, names, zone));
}
// A ring filled to the percentage. The middle shows the percentage, a fraction, an icon or text.
function gauge(v, cx) {
  const p = Math.max(0, Math.min(100, +plain(v.percentage) || 0)), r = 42, len = 2 * Math.PI * r, pt = v.primaryText, kind = pt?.['#t'];
  const mid = kind === 'gaugeFraction' ? `${Math.round(p / 100 * (+plain(pt.denominator) || 0))}/${+plain(pt.denominator) || 0}` : kind === 'gaugeIcon' ? null : kind === 'gaugePercentage' || pt == null || pt === '' ? `${Math.round(p)}%` : text(pt);
  const size = { SMALL: 96, MEDIUM: 140, LARGE: 190 }[v.size] || 140, c = color(v.color) || 'var(--accent)';
  const svg = h('svg', { viewBox: '0 0 100 100', width: size, height: size, role: 'img', 'aria-label': `${text(v.label) || 'Gauge'}: ${Math.round(p)}%` },
    h('circle', { cx: 50, cy: 50, r, class: 'gauge-track' }), h('circle', { cx: 50, cy: 50, r, class: 'gauge-fill', style: { stroke: c }, 'stroke-dasharray': `${len * p / 100} ${len}`, transform: 'rotate(-90 50 50)' }),
    mid != null && h('text', { x: 50, y: v.secondaryText ? 50 : 55, 'text-anchor': 'middle', class: 'gauge-main' }, mid),
    v.secondaryText && h('text', { x: 50, y: 66, 'text-anchor': 'middle', class: 'gauge-sub' }, text(v.secondaryText)));
  const ic = kind === 'gaugeIcon' && h('span', { class: 'gauge-icon', style: { color: color(pt.color) || c } }, icon(text(pt.icon) || 'check', text(pt.altText)));
  return wrap(v, cx, h('div', { class: 'gauge', style: { marginInlineStart: v.align === 'START' ? '0' : 'auto', marginInlineEnd: v.align === 'END' ? '0' : 'auto' }, title: text(v.tooltip) || null }, svg, ic));
}
// Draw with a mouse, finger or pen. Saving uploads the drawing as a PNG, like a file upload with one file.
function signature(v, cx) {
  const cur = list(v.value)[0], shown = cur && (cx.go?.portalPage ? 'Signature' : h('a', { href: imageSource(cur) }, h('img', { class: 'saved-signature', src: imageSource(cur), alt: text(v.fileDescription?.[0]) || 'Saved signature' }), cur.label || 'Signature'));
  if (v.readOnly || v.disabled || cx.go?.portalPage && !cx.go.upload) return wrap(v, cx, shown || h('span', { class: 'muted' }, 'Not signed'));
  const pad = h('canvas', { class: 'sign-pad', width: 480, height: 160, 'aria-label': (text(v.label) || 'Signature') + '. Draw your signature here' });
  const g = pad.getContext('2d'); let drawn = false, last = null;
  const at = e => { const b = pad.getBoundingClientRect(); return [(e.clientX - b.left) * pad.width / b.width, (e.clientY - b.top) * pad.height / b.height]; };
  pad.onpointerdown = e => { pad.setPointerCapture(e.pointerId); last = at(e); };
  pad.onpointermove = e => { if (!last) return; const p = at(e); g.lineWidth = 2.5; g.lineCap = 'round'; g.strokeStyle = '#1b1b2f'; g.beginPath(); g.moveTo(...last); g.lineTo(...p); g.stroke(); last = p; drawn = true; };
  pad.onpointerup = pad.onpointercancel = () => { last = null; };
  const clear = () => { g.clearRect(0, 0, pad.width, pad.height); drawn = false; };
  const save = () => { if (!drawn) { toast('Draw your signature first', true); return; } pad.toBlob(async b => { const f = new FormData(); f.append('file', new File([b], 'signature.png', { type: 'image/png' })); try { const r = cx.go?.portalPage ? await cx.go.upload(f) : await api('POST', 'documents', f); change(v, cx, [r[0].id]); } catch (x) { toast(x.message, true); } }, 'image/png'); };
  return wrap(v, cx, h('div', { class: 'sign' }, shown && h('p', {}, 'Signed: ', shown), pad, h('div', { class: 'btn-row' }, h('button', { type: 'button', class: 'btn', onclick: clear }, 'Clear'), fileButton(v, cur ? 'Sign again' : 'Use this signature', save))));
}
function picker(v, cx) {
  // Custom and record pickers hold plain identifiers with labels alongside. The rest hold people, groups and files
  const named = /Custom$|Records$/.test(v['#t']), cur = list(v.value).filter(x => x != null), labels = list(v.selectedLabels);
  const label = (c, i) => named ? text(labels[i] ?? c) : text(c);
  const link = (c, i) => {
    const target = v['#t'] === 'pickerFieldRecords' && v.showRecordLinks !== false && cx.go?.recordPath && label(c, i) !== '[Not Available]'
      ? { '#t': 'recordLink', recordType: v.recordType, identifier: c } : list(v.selectedLinks)[i];
    return h('span', { title: text(list(v.selectedTooltips)[i]) || null }, target ? anchor(target, cx, label(c, i)) : label(c, i));
  };
  if (v.readOnly) return readonly(v, cx, cur.length ? cur.flatMap((c, i) => [i ? ', ' : '', link(c, i)]) : null);
  const without = i => named ? { keep: cur.map((_, n) => n).filter(n => n !== i) } : cur.filter((_, n) => n !== i).map(({ $obj, id }) => ({ $obj, id }));
  const max = Number(v.maxSelections) || Infinity, full = max > 1 && cur.length >= max;
  const pop = h('ul', { class: 'pop', hidden: true, id: uid() });
  let seq = 0;
  const add = (x, at, q, page) => change(v, cx, named ? { keep: max === 1 ? [] : cur.map((_, n) => n), add: { q, at, page, label: x.label } } : [...(max === 1 ? [] : cur), x].map(({ $obj, id }) => ({ $obj, id })));
  const e = h('input', { type: 'text', 'data-live': '1', autocomplete: 'off', placeholder: text(v.placeholder) || (named ? 'Type to search' : 'Type a name'), disabled: v.disabled || full, 'aria-controls': pop.id, 'aria-expanded': 'false', oninput: () => search(0) });
  const hide = () => { seq++; pop.hidden = true; e.setAttribute('aria-expanded', 'false'); };
  async function search(page) {
    const n = ++seq, q = e.value.trim();
    pop.hidden = true; e.setAttribute('aria-expanded', 'false');
    if (!q || !cx.ask) return;
    const result = await cx.ask(v['#id'], q, page);
    if (n !== seq || !result) return;
    const r = result.suggestions.map((x, at) => [x, at]).filter(([x]) => named || !cur.some(c => c.id === x.id));
    const step = (label, to) => h('li', {}, h('button', { type: 'button', onclick: () => search(to) }, label));
    fill(pop, page > 0 && step('Previous suggestions', page - 1),
      r.length ? r.map(([x, at]) => h('li', {}, h('button', { type: 'button', onclick: () => add(x, at, q, page) }, x.$obj && icon({ group: 'users', user: 'user', folder: 'folder' }[x.$obj] || 'file'), x.label))) : h('li', { class: 'muted' }, 'No matches'),
      result.more && step('Next suggestions', page + 1));
    pop.scrollTop = 0;
    pop.hidden = false; e.setAttribute('aria-expanded', 'true');
  }
  const box = h('div', { class: 'picker', onfocusout: event => { if (event.relatedTarget && !box.contains(event.relatedTarget)) hide(); }, onkeydown: event => {
    if (event.key === 'Escape' && (!pop.hidden || e.value)) { event.preventDefault(); event.stopPropagation(); hide(); e.value = ''; e.focus(); return; }
    if (pop.hidden || !['ArrowDown', 'ArrowUp'].includes(event.key)) return;
    const choices = [e, ...pop.querySelectorAll('button')], i = choices.indexOf(event.target);
    if (i < 0) return;
    event.preventDefault();
    choices[(i + choices.length + (event.key === 'ArrowDown' ? 1 : -1)) % choices.length].focus();
  } }, cur.map((c, i) => h('span', { class: 'chip' }, link(c, i), !v.disabled && h('button', { type: 'button', 'aria-label': 'Remove ' + label(c, i), onclick: () => change(v, cx, without(i)) }, icon('times')))), e, pop);
  return wrap(v, cx, box);
}
function cards(v, cx) {
  const rows = list(v.data).map(x => x.cardTemplate ? { ...x.cardTemplate, id: x.id ?? x.cardTemplate.id } : x), cur = list(v.value), single = Number(v.maxSelections) === 1;
  const selected = x => cur.some(c => same(c, x.id));
  const chosen = rows.filter(selected);
  const pick = x => {
    const next = selected(x) ? chosen.filter(c => c !== x) : single ? [x] : [...chosen, x];
    if (v.maxSelections > 0 && next.length > v.maxSelections) return toast('Choose at most ' + v.maxSelections + ' cards', true);
    change(v, cx, next.map(c => ({ cardChoice: c.id })));
  };
  return wrap(v, cx, h('div', { class: 'choice-cards tiles', style: { justifyContent: align(v.align), gap: SPACE[v.spacing] } },
    rows.map(x => h('button', { type: 'button', disabled: v.disabled || v.readOnly, title: text(x.tooltip) || null,
      class: v.showShadow ? 'shadow' : '', 'data-template': x['#t'], 'aria-pressed': String(selected(x)), onclick: () => pick(x) },
      x.icon && h('span', { style: { color: color(x.iconColor) } }, icon(text(x.icon), text(x.iconAltText))),
      h('strong', {}, text(x.primaryText ?? x.label ?? x.id)), x.secondaryText && h('span', { class: 'muted' }, text(x.secondaryText))))), { group: 'group' });
}

/** Asks before a button or link that has a confirmation. The usual answers are Yes and No, as in Appian. */
function confirmed(v, cx) {
  const title = text(v.confirmHeader), body = text(v.confirmMessage);
  if (!title && !body || cx.design) return true;
  return new Promise(done => {
    const d = dialog(title || 'Confirm', body && h('p', { class: 'pre' }, body), [
      [text(v.cancelButtonLabel) || 'No', () => done(false)],
      [text(v.confirmButtonLabel) || 'Yes', () => done(true), text(v.confirmButtonStyle).toUpperCase() === 'DESTRUCTIVE' ? 'danger' : 'primary']]);
    d.el.addEventListener('close', () => done(false));
  });
}
function button(v, cx) {
  const st = (v.style || 'OUTLINE').toUpperCase(), c = v.color && color(v.color);
  const id = v['#id'];
  const el = h('button', { type: 'button', class: `btn ${({ SOLID: 'primary', PRIMARY: 'primary', LINK: 'ghost', GHOST: '', DESTRUCTIVE: 'danger' })[st] ?? ''} ${v.color === 'NEGATIVE' ? 'danger' : ''} ${v.width === 'FILL' ? 'wide' : ''}`, style: {
      ...({ SMALL: { minHeight: '30px', fontSize: '.9rem', padding: '3px 10px' }, LARGE: { minHeight: '48px', fontSize: '1.1rem', padding: '10px 20px' } })[v.size],
      ...c && v.color !== 'NEGATIVE' && (st === 'SOLID' ? { background: c, borderColor: c, color: on(c) } : { color: st === 'OUTLINE' && on(c) !== '#fff' ? 'var(--ink)' : c, borderColor: st === 'OUTLINE' ? c : null })
    }, disabled: v.disabled, title: v.tooltip, 'aria-label': !text(v.label) && text(v.accessibilityText || v.tooltip || v.icon || 'Button'),
    onclick: async () => {
      if (cx.blocked?.(v) || !await confirmed(v, cx)) return;
      const body = { value: null, submit: !!v.submit, validate: v.validate };
      if (!v.loadingIndicator) return cx.send(id, body);
      busy(true);
      try { await cx.send(id, body); }
      finally {
        (cx.loading?.get(id) ?? busy)(false);
        cx.loading?.delete(id);
      }
    } }, ...(v.iconPosition === 'END' ? [text(v.label), v.icon && icon(text(v.icon))] : [v.icon && icon(text(v.icon)), text(v.label)]));
  // A field save queued before the click can redraw this button while it waits.
  function busy(on) {
    el.disabled = on || !!v.disabled;
    if (on) { el.setAttribute('aria-busy', 'true'); cx.loading?.set(id, busy); }
    else el.removeAttribute('aria-busy');
  }
  if (cx.loading?.has(id)) busy(true);
  return el;
}
/** Wraps content in whatever the link component does. */
function anchor(v, cx, ...content) {
  const nav = (href, f) => h('a', { href, onclick: e => { if (e.ctrlKey || e.metaKey || e.button) return; e.preventDefault(); if (!cx.design) f(); } }, content);
  if (!v) return h('span', {}, content);
  if (cx.go?.portalPage && ['newsEntryLink', 'recordLink', 'userRecordLink', 'processTaskLink', 'startProcessLink', 'documentDownloadLink'].includes(v['#t'])) return h('span', {}, content);
  switch (v['#t']) {
    case 'newsEntryLink': {
      const id = String(v.entry?.id ?? plain(v.entry)), path = '/papillon/suite/news?entry=' + id;
      return /^[1-9]\d*$/.test(id) ? nav(path, () => cx.go.to(path)) : h('span', {}, content);
    }
    case 'recordLink': {
      const p = 'targetPath' in v ? v.targetPath : cx.go?.recordPath?.(v.recordType?.id, plain(v.identifier), v.dashboard);
      return p && (!('targetPath' in v) || typeof p === 'string' && p.startsWith('/papillon/suite/')) ? nav(p, () => cx.go.to(p)) : h('span', {}, content);
    }
    case 'userRecordLink': {
      const user = v.user?.id ?? plain(v.user);
      if (!user || !cx.go?.recordPath) return h('span', {}, content);
      const p = cx.go.recordPath('papillon-user', user);
      return v.openLinkIn === 'NEW_TAB' ? h('a', { href: p, target: '_blank', rel: 'noopener' }, content) : nav(p, () => cx.go.to(p));
    }
    case 'processTaskLink': { const p = `/papillon/suite/tasks/${encodeURIComponent(plain(v.task))}`; return nav(p, () => cx.go.to(p)); }
    case 'startProcessLink': return h('button', { type: 'button', class: 'linkish', disabled: v.disabled, onclick: () => cx.send(v['#id'], {}) }, content);
    case 'portalPageLink': case 'sitePageLink': case 'pageLink': {
      if ('href' in v) {
        const u = v.href && SAFE(text(v.href)), to = u && new URL(u);
        if (!u) return h('span', {}, content);
        if (v.openLinkIn === 'NEW_TAB') return h('a', { href: u, target: '_blank', rel: 'noopener noreferrer' }, content);
        // Another page of this server opens in place, except in a portal, whose pages load by themselves
        return to.origin === location.origin && to.pathname.startsWith('/papillon/suite/sites/') && cx.go?.to ? nav(to.pathname + to.search, () => cx.go.to(to.pathname + to.search)) : h('a', { href: u }, content);
      }
      if (cx.go?.portalPage) {
        const href = cx.go.portalPage(text(v.page || v.label), v.parameters || {});
        return href ? h('a', { href }, content) : h('span', {}, content);
      }
      return nav('#', () => cx.go.page?.(text(v.label)));
    }
    case 'documentDownloadLink': return h('a', { href: '/papillon/suite/api/documents/' + encodeURIComponent(v.document?.id ?? v.document ?? '') }, content);
    case 'safeLink': { const u = SAFE(text(v.uri)); return u ? h('a', { href: u, target: v.openLinkIn === 'SAME_TAB' ? null : '_blank', rel: 'noopener noreferrer' }, content) : h('span', {}, content); }
    case 'dynamicLink': case 'submitLink': return h('button', { type: 'button', class: 'linkish', disabled: v.disabled, onclick: async e => { e.stopPropagation(); if (!cx.blocked?.(v) && await confirmed(v, cx)) cx.send(v['#id'], { value: null, submit: v['#t'] === 'submitLink' }); } }, content);
    default: return h('span', {}, content);
  }
}
// A single report cell may link to thousands of rows. Keep the original
// component IDs so filtering and paging never change what a link saves.
function linkField(v, cx) {
  const links = visibleItems(v.links), label = x => text(x.label) || 'Link';
  const show = items => {
    const nodes = items.map(x => anchor(x, cx, label(x)));
    return v.label ? nodes : nodes.flatMap((x, i) => i ? [', ', x] : [x]);
  };
  const box = h(v.label ? 'div' : 'span', {});
  if (links.length <= 200) fill(box, show(links));
  else {
    let start = 0, matches = links;
    const size = 100, items = h('span', {}), status = h('span', { 'aria-live': 'polite' });
    const move = (name, delta) => h('button', { type: 'button', class: 'btn small', onclick: e => {
      e.stopPropagation(); start += delta; draw();
    } }, name);
    const prev = move('Previous links', -size), next = move('Next links', size);
    const draw = () => {
      const end = Math.min(start + size, matches.length);
      prev.disabled = !start; next.disabled = end >= matches.length;
      status.textContent = end ? `${start + 1}–${end} of ${matches.length}` : 'No matches';
      fill(items, show(matches.slice(start, end)));
    };
    const search = h('input', { type: 'search', placeholder: 'Find a link', 'aria-label': 'Find a link', oninput: e => {
      const term = e.target.value.trim().toLowerCase();
      matches = term ? links.filter(x => label(x).toLowerCase().includes(term)) : links;
      start = 0; draw();
    } });
    box.append(h('span', { class: 'row tight' }, search, prev, status, next), items);
    draw();
  }
  return v.label ? wrap(v, cx, box) : box;
}
// Additional rich text symbols, on the same 24-unit grid as icon().
const clipboard = 'M8 5H4v17h16V5h-4M8 3h8v4H8z';
const sheet = 'M4 2h10l5 5v3M4 2v20h15v-3M14 2v5h5';
const portrait = 'M12 7a4 4 0 1 1-8 0 4 4 0 1 1 8 0M2 21v-2q0-7 10-5';
const magnifier = 'M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15 15l6 6M7 10h6';
const richPaths = {
  clipboard: clipboard + 'M8 12h8M8 16h5',
  'clipboard-check': clipboard + 'M8 14l3 3 5-6',
  'clipboard-list': clipboard + 'M8 11h.2M8 15h.2M8 19h.2M12 11h4M12 15h4M12 19h3',
  'file-contract': sheet + 'M19 10v9M7 10h8M7 13h5M7 19q5-8 4-3t5 1',
  'file-export': sheet + 'M11 14h11l-4-4M22 14l-4 4',
  'file-import': sheet + 'M22 14H11l4-4M11 14l4 4',
  signature: 'M2 17Q13-6 10 8T7 15q6-9 6-3t4 1l2 2h3M3 21h18',
  'sticky-note': 'M3 3h18v12l-6 6H3zM15 21v-6h6M7 8h10M7 12h5',
  bookmark: 'M5 3h14v19l-7-5-7 5z',
  'book-open': 'M12 6Q7 3 2 4v15q5-1 10 2 5-3 10-2V4q-5-1-10 2v15',
  'folder-minus': 'M2 5h7l3 3h10v12H2zM9 14h6',
  'envelope-open': 'M2 9l10-7 10 7v12H2zM2 9l10 7 10-7M2 21l7-7M22 21l-7-7',
  inbox: 'M2 14l4-10h12l4 10v6H2zM2 14h6l2 3h4l2-3h6',
  'user-clock': portrait + 'M22 16a5 5 0 1 1-10 0 5 5 0 1 1 10 0M17 13v3l2 1',
  'user-shield': portrait + 'M17 11l5 2q0 7-5 9-5-2-5-9z',
  'user-tag': portrait + 'M13 12h5l4 5-5 5-5-5zM16 15h.1',
  'user-slash': portrait + 'M2 2l20 20',
  'eye-slash': 'M3 3l18 18M9 6q7-2 13 6l-3 4M15 18q-7 2-13-6l3-4M9 10a3 3 0 0 0 5 5',
  headset: 'M3 14v-3a9 9 0 0 1 18 0v7q0 3-5 3h-4M3 11h4v7H3zM21 11h-4v7h4',
  handshake: 'M2 7l5-2 5 2 5-2 5 2M2 16l6 4 3-1 3 2 6-6-6-5-4 3q-4 0-2-3l4-3M5 6l-3 9M19 6l3 9',
  'balance-scale': 'M12 2v19M7 21h10M3 6h18M5 6l-4 9h8zM19 6l-4 9h8z',
  gavel: 'M8 7l5-5 9 9-5 5zM12 12L3 21M13 21h9',
  award: 'M19 9a7 7 0 1 1-14 0 7 7 0 1 1 14 0M8 15l-2 7 6-3 6 3-2-7M10 9l2 2 3-4',
  'business-time': 'M10 19H2V7h20v4M8 7V3h8v4M2 11l9 2M22 17a5 5 0 1 1-10 0 5 5 0 1 1 10 0M17 14v3l2 1',
  calculator: 'M5 2h14v20H5zM8 5h8v4H8zM9 12h.1M12 12h.1M15 12h.1M9 15h.1M12 15h.1M15 15v3M9 18h3',
  barcode: 'M2 5v14M5 5v11M7 5v11M10 5v14M14 5v11M16 5v11M19 5v14M22 5v14',
  qrcode: 'M3 3h6v6H3zM15 3h6v6h-6zM3 15h6v6H3zM14 14h3v3h4M14 21h3M21 21h.1M21 13h.1',
  box: 'M3 7l9-5 9 5v10l-9 5-9-5zM3 7l9 5 9-5M12 12v10M8 5l9 5v4',
  boxes: 'M8 3h8v8H8zM3 13h8v8H3zM13 13h8v8h-8zM12 3v3M7 13v3M17 13v3',
  warehouse: 'M2 21V8l10-5 10 5v13M6 21V10h12v11M6 14h12M6 18h12',
  industry: 'M2 21V4h4l1 8 7-5v5l8-5v14zM6 17h2M12 17h2M18 17h1',
  store: 'M3 12v9h18v-9M2 10l3-7h14l3 7q-2 4-5 0-2 4-5 0-2 4-5 0-2 4-5 0M7 21v-6h5v6',
  'shopping-bag': 'M4 8h16l1 13H3zM8 11V6a4 4 0 0 1 8 0v5',
  'cart-plus': 'M2 4h3l3 13h12l2-8M9 21h.2M18 21h.2M14 3v10M9 8h10',
  tags: 'M2 4h9l10 10-8 8L2 11zM6 8h.2M15 3l7 7',
  'layer-group': 'M2 7l10-5 10 5-10 5zM2 12l10 5 10-5M2 17l10 5 10-5',
  'project-diagram': 'M2 3h7v6H2zM15 3h7v6h-7zM10 15h7v6h-7zM9 6h6M6 9l6 6',
  'list-ol': 'M3 4h1v5M3 15q3-3 3 0l-3 5h4M10 6h11M10 12h11M10 18h11',
  'sort-amount-asc': 'M5 21V3L2 6M5 3l3 3M11 5h3M11 12h6M11 19h10',
  'sort-amount-desc': 'M5 3v18l-3-3M5 21l3-3M11 5h10M11 12h6M11 19h3',
  sliders: 'M2 6h4m4 0h12M6 4h4v4H6zM2 12h12m4 0h4M14 10h4v4h-4zM2 18h6m4 0h10M8 16h4v4H8z',
  'search-minus': magnifier, 'search-plus': magnifier + 'M10 7v6',
  'toggle-off': 'M8 6h8a6 6 0 1 1 0 12H8A6 6 0 1 1 8 6M11 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
  'toggle-on': 'M8 6h8a6 6 0 1 1 0 12H8A6 6 0 1 1 8 6M19 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
  laptop: 'M5 17V4h14v13M2 17h20l-2 3H4z',
  mobile: 'M6 2h12v20H6zM6 17h12M11 20h2',
  tablet: 'M4 2h16v20H4zM11 19h2',
  wifi: 'M2 8q10-9 20 0M5 12q7-6 14 0M9 16q3-3 6 0M12 20h.1',
  'cloud-upload': 'M7 18a5 5 0 1 1-1-10 7 7 0 0 1 13 2 4 4 0 0 1-2 8M12 21V10l-4 4M12 10l4 4',
  'cloud-download': 'M6 18a5 5 0 1 1 0-10 7 7 0 0 1 13 2 4 4 0 0 1-1 8M12 10v11l-4-4M12 21l4-4',
  stopwatch: 'M20 14a8 8 0 1 1-16 0 8 8 0 1 1 16 0M10 2h4M12 2v4M18 8l3-3M12 14l3-4',
  lightbulb: 'M9 17q0-2-2-4a7 7 0 1 1 10 0q-2 2-2 4zM10 21h4',
  bullhorn: 'M3 8h6l11-5v16L9 14H3zM9 8v6M5 14l2 7h4l-2-7',
  bullseye: 'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M18 12a6 6 0 1 1-12 0 6 6 0 1 1 12 0M12 12h.1',
  'video-camera': 'M2 6h13v12H2zM15 10l7-4v12l-7-4',
  picture: 'M2 4h20v16H2zM2 18l6-7 5 5 3-3 6 6M16 8h.2',
  'power-off': 'M12 2v10M7 5a9 9 0 1 0 10 0',
  'map-pin': 'M17 7a5 5 0 1 1-10 0 5 5 0 1 1 10 0M12 12v10',
  'thumb-tack': 'M7 3h10M9 3l-1 8-4 4h16l-4-4-1-8M12 15v7',
  'trash-restore': 'M4 6h16M9 6V3h6v3M6 6l1 15h10l1-15M12 18v-8l-3 3M12 10l3 3',
  'window-close': 'M3 3h18v18H3zM8 8l8 8M16 8l-8 8',
  reply: 'M10 5l-8 7 8 7v-4q8 0 12 5-1-11-12-11z',
  'reply-all': 'M8 5l-6 7 6 7M14 5l-6 7 6 7v-4q5 0 8 5-1-11-8-11z',
  'share-square': 'M8 6H3v15h17v-6M8 15q0-8 9-8V3l5 5-5 5V9q-6 0-9 6',
  'chain-broken': 'M8 12l-4 4a3 3 0 0 0 4 4l4-4M12 8l4-4a3 3 0 0 1 4 4l-4 4M4 4l4 4M16 16l4 4',
  'star-half': 'M12 3l3 6 7 1-5 5 1 6-6-3-6 3 1-6-5-5 7-1zM12 3v15M9 10v7M6 11v2',
  'at': 'M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0M16 8v7q6 2 6-4a10 10 0 1 0-5 10',
  hashtag: 'M10 3L6 21M18 3l-4 18M4 9h17M3 15h17',
};
// Related symbols share an outline. Keep the distinguishing mark, especially
// on controls where the fill level or direction carries information.
const disk = 'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0';
const speaker = 'M3 9h4l6-5v16l-6-5H3z';
const mic = 'M9 5a3 3 0 0 1 6 0v7a3 3 0 0 1-6 0zM5 11a7 7 0 0 0 14 0M12 18v4M8 22h8';
const diagonal = 'M2 2l20 20';
const levels = ['empty', 'quarter', 'half', 'three-quarters', 'full'];
levels.forEach((suffix, i) => {
  richPaths['battery-' + suffix] = 'M2 6h18v12H2zM22 10v4' + ['M5 9v6', 'M9 9v6', 'M13 9v6', 'M17 9v6'].slice(0, i).join('');
  richPaths['thermometer-' + suffix] = 'M9 14V5a3 3 0 0 1 6 0v9a5 5 0 1 1-6 0M12 18v-' + (1 + 3 * i);
});
for (const [direction, line] of Object.entries({ up: 'M7 15l5-6 5 6z', down: 'M7 9l5 6 5-6z', left: 'M15 7l-6 5 6 5z', right: 'M9 7l6 5-6 5z' })) {
  richPaths['caret-square-' + direction] = richPaths['caret-square-o-' + direction] = 'M3 3h18v18H3z' + line;
}
const die = 'M3 3h18v18H3z';
['one', 'two', 'three', 'four', 'five', 'six'].forEach((suffix, i) => {
  richPaths['dice-' + suffix] = die + (i % 2 ? '' : 'M12 12h.1') + (i ? 'M7 7h.1M17 17h.1' : '') +
    (i >= 3 ? 'M7 17h.1M17 7h.1' : '') + (i === 5 ? 'M7 12h.1M17 12h.1' : '');
});
Object.assign(richPaths, {
  'closed-captioning': 'M2 5h20v14H2zM10 9a3 3 0 1 0 0 6M18 9a3 3 0 1 0 0 6',
  ad: 'M2 4h20v16H2zM5 16l3-8 3 8M6 13h4M18 8v8h-2a3 3 0 0 1 0-6h2',
  'h-square': die + 'M8 7v10M16 7v10M8 12h8',
  'wave-square': 'M2 17h5V7h10v10h5',
  'vector-square': 'M2 2h5v5H2zM17 2h5v5h-5zM2 17h5v5H2zM17 17h5v5h-5zM7 4h10M7 20h10M4 7v10M20 7v10',
  'object-ungroup': 'M2 3h10v8H2zM12 13h10v8H12z',
  'remove-format': 'M5 4h14M12 4L8 20M15 14l7 7M15 21l7-7',
  'text-height': 'M2 5h11M7 5v14M4 19h6M18 3v18M15 6l3-3 3 3M15 18l3 3 3-3',
  'text-width': 'M6 3h12M12 3v10M9 13h6M3 19h18M6 16l-3 3 3 3M18 16l3 3-3 3',
  superscript: 'M3 9l10 12M3 21L13 9M16 5q2-5 5-1t-5 6h6',
  subscript: 'M3 4l10 12M3 16L13 4M16 16q2-5 5-1t-5 6h6',
  eraser: 'M3 15L15 3l7 7-11 11H9zM8 10l7 7M11 21h11',
  ruler: 'M3 15L15 3l6 6L9 21zM6 12l3 3M9 9l2 2M12 6l3 3',
  'ruler-horizontal': 'M2 8h20v8H2zM6 8v4M10 8v2M14 8v4M18 8v2',
  'ruler-vertical': 'M8 2h8v20H8zM8 6h4M8 10h2M8 14h4M8 18h2',
  'paint-roller': 'M3 3h15v6H3zM18 6h3v6h-9v3M10 15h4v7h-4z',
  'paint-brush': 'M8 14L19 3q4-2 2 2L11 17M11 17q-1 6-9 4c4-2 0-9 6-7z',
  scissors: 'M8 6a3 3 0 1 1-6 0 3 3 0 1 1 6 0M8 18a3 3 0 1 1-6 0 3 3 0 1 1 6 0M7 8l14 12M7 16L21 4',
  stamp: 'M3 21h18M4 18v-4h5V9a4 4 0 1 1 6 0v5h5v4z',
  eyedropper: 'M4 17L15 6l3 3L7 20l-4 1zM13 4l7 7M16 6l4-4 2 2-4 4',
  voicemail: 'M12 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0 5 5 0 1 1 10 0 5 5 0 1 1-10 0M7 17h10',
  bug: 'M7 9h10v7a5 5 0 1 1-10 0zM9 8a3 3 0 1 1 6 0M12 13v8M3 6l4 4M2 14h5M3 21l4-4M21 6l-4 4M17 14h5M21 21l-4-4',
  microchip: 'M5 5h14v14H5zM9 9h6v6H9zM9 2v3M15 2v3M9 19v3M15 19v3M2 9h3M2 15h3M19 9h3M19 15h3',
  mouse: 'M5 9a7 7 0 1 1 14 0v6a7 7 0 1 1-14 0zM5 10h14M12 2v8',
  robot: 'M3 7h18v14H3zM12 7V3h2M8 11v2M16 11v2M9 17h6',
  'sim-card': 'M5 2h10l4 5v15H5zM8 11h8v7H8zM12 11v7M8 14h8',
  magnet: 'M4 3h5v10a3 3 0 0 0 6 0V3h5v10a8 8 0 0 1-16 0zM4 8h5M15 8h5',
  glasses: 'M11 14a4 4 0 1 1-8 0v-4h8zM21 14a4 4 0 1 1-8 0v-4h8zM3 10l2-5M21 10l-2-5M11 12h2',
  'traffic-light': 'M7 2h10v20H7zM12 6h.1M12 12h.1M12 18h.1',
  'map-signs': 'M12 2v20M3 4h15l3 3-3 3H3zM21 13H6l-3 3 3 3h15z',
  ship: 'M2 13l10-4 10 4-4 7H6zM6 11V6h12v5M10 6V3h4v3M12 9v11',
  campground: 'M2 20L15 2M22 20L9 2M2 20h20M8 20l4-7 4 7',
  bed: 'M3 4v17M3 16h18v5M3 9h7v7M10 8h8q3 0 3 4v4',
  wheelchair: 'M13 4a2 2 0 1 1-4 0 2 2 0 1 1 4 0M10 7l1 7h6l3 6h2M11 10h5M7 11a6 6 0 1 0 8 6',
  'universal-access': disk + 'M12 7h.2M6 10h12M12 10v3l-3 5M12 13l3 5',
  walking: 'M15 4a2 2 0 1 1-4 0 2 2 0 1 1 4 0M5 13l2-4 5-1-2 7 5 3v4M10 15l-5 7M12 8l4 5h4',
  bicycle: 'M10 16a4 4 0 1 1-8 0 4 4 0 1 1 8 0M22 16a4 4 0 1 1-8 0 4 4 0 1 1 8 0M6 16l5-8 7 8-4-12h3M7 6h4',
  'wine-bottle': 'M10 2h4v6q4 2 4 6v8H6v-8q0-4 4-6zM6 14h12M6 19h12',
  beer: 'M3 5h13v16H3zM16 9h5v8h-5M7 9v8M12 9v8',
  cutlery: 'M3 3v6q3 5 6 0V3M6 3v18M19 21V3q-6 3-5 11h5',
  'birthday-cake': 'M3 10h18v11H3zM3 15q3-3 6 0t6 0 6 0M7 10V5M12 10V3M17 10V5',
  apple: 'M12 7C1 0 0 17 8 21l4-1 4 1C24 17 23 0 12 7zM12 7q0-5 5-5',
  paw: 'M5 18q7-14 14 0c0 5-5 2-7 2s-7 3-7-2M4 9v2M9 4v3M15 4v3M20 9v2',
  fire: 'M12 22Q0 19 7 8l2 4Q14 6 12 2q15 16 0 20zM12 22q-5-2 0-8 5 6 0 8',
  snowflake: 'M12 2v20M3 7l18 10M3 17L21 7M9 4l3 3 3-3M9 20l3-3 3 3M4 10l3-1-1-3M18 18l-1-3 3-1M4 14l3 1-1 3M18 6l-1 3 3 1',
  rainbow: 'M2 18a10 10 0 0 1 20 0M6 18a6 6 0 0 1 12 0M10 18a2 2 0 0 1 4 0',
  'prescription-bottle': 'M5 3h14v4H5zM6 7v14h12V7M9 14h6M12 11v6',
  'band-aid': 'M3 15L15 3q6-3 6 6L9 21q-6 3-6-6zM7 11l6 6M11 7l6 6',
  ribbon: 'M6 22L17 7Q17 0 12 2 7 0 7 7l11 15M7 7q5-3 10 0',
  jpy: 'M5 3l7 9 7-9M12 12v9M6 12h12M6 16h12',
  inr: 'M5 4h14M5 8h14M8 4a5 5 0 0 1 0 10H6l8 8',
  rub: 'M8 21V3h6a5 5 0 0 1 0 10H5M5 17h11',
  krw: 'M2 4l5 16 5-13 5 13 5-16M2 10h20M2 14h20',
  tenge: 'M4 3h16M4 7h16M12 7v14',
  trademark: 'M2 6h8M6 6v12M13 18V6l4 6 4-6v12',
  'align-left': 'M3 5h18M3 10h11M3 15h18M3 20h11',
  'align-right': 'M3 5h18M10 10h11M3 15h18M10 20h11',
  'align-center': 'M3 5h18M7 10h10M3 15h18M7 20h10',
  'align-justify': 'M3 5h18M3 10h18M3 15h18M3 20h18',
  indent: 'M3 4h18M11 9h10M11 15h10M3 20h18M3 9l4 3-4 3',
  outdent: 'M3 4h18M11 9h10M11 15h10M3 20h18M7 9l-4 3 4 3',
  paragraph: 'M21 4H9a5 5 0 0 0 0 10h2M11 4v17M16 4v17',
  bold: 'M7 3h6a4 4 0 0 1 0 8H7h7a5 5 0 0 1 0 10H7zM9 3v18',
  italic: 'M10 3h10M4 21h10M15 3L9 21',
  underline: 'M5 3v8a7 7 0 0 0 14 0V3M4 22h16',
  strikethrough: 'M18 6C15 0 2 4 7 10M17 14C22 20 9 24 5 17M2 12h20',
  font: 'M3 21l9-18 9 18M7 14h10',
  header: 'M5 3v18M19 3v18M5 12h14',
  'i-cursor': 'M7 3q5 0 5 3v12q0 3-5 3M17 3q-5 0-5 3M12 18q0 3 5 3M9 12h6',
  backspace: 'M2 12l6-8h14v16H8zM11 9l6 6M11 15l6-6',
  terminal: 'M3 5l7 7-7 7M12 19h9',
  keyboard: 'M2 5h20v14H2zM5 9h1m3 0h1m3 0h1m3 0h1M6 12h1m3 0h1m3 0h1M8 15h8',
  'quote-left': 'M10 5q-7 1-7 9v4h7v-7H5M21 5q-7 1-7 9v4h7v-7h-5',
  'quote-right': 'M3 19q7-1 7-9V6H3v7h5M14 19q7-1 7-9V6h-7v7h5',
  'less-than': 'M18 4L6 12l12 8', 'greater-than': 'M6 4l12 8-12 8',
  'less-than-equal': 'M18 3L6 10l12 7M6 21h12', 'greater-than-equal': 'M6 3l12 7-12 7M6 21h12',
  equals: 'M4 9h16M4 15h16', 'not-equal': 'M4 9h16M4 15h16M17 4L7 20',
  divide: 'M3 12h18M12 6h.2M12 18h.2', 'square-root': 'M2 13h4l3 7 5-16h8',
  infinity: 'M12 12C0-6 0 30 12 12S24 30 12 12', slash: diagonal,
  asterisk: 'M12 3v18M4 7l16 10M4 17L20 7',
  'level-down': 'M4 4h10v16l-5-5M14 20l5-5', 'level-up': 'M4 20h10V4l-5 5M14 4l5 5',
  arrows: 'M2 12h20M12 2v20M9 5l3-3 3 3M9 19l3 3 3-3M5 9l-3 3 3 3M19 9l3 3-3 3',
  expand: 'M3 9V3h6M15 3h6v6M3 15v6h6M15 21h6v-6',
  compress: 'M3 9h6V3M15 3v6h6M3 15h6v6M15 21v-6h6',
  crop: 'M6 2v16h16M2 6h16v16M8 16L21 3',
  'window-maximize': 'M3 4h18v16H3zM3 8h18', 'window-minimize': 'M3 20h18',
  'window-restore': 'M3 8h13v13H3zM8 6V3h13v13h-3',
  'step-forward': 'M5 4l11 8-11 8zM19 4v16', 'step-backward': 'M19 4L8 12l11 8zM5 4v16',
  forward: 'M3 5l9 7-9 7zM12 5l9 7-9 7z', backward: 'M21 5l-9 7 9 7zM12 5l-9 7 9 7z',
  eject: 'M3 15l9-11 9 11zM3 20h18',
  'volume-off': speaker, 'volume-down': speaker + 'M16 9q4 3 0 6',
  'volume-up': speaker + 'M16 9q4 3 0 6M19 5q7 7 0 14',
  'volume-mute': speaker + 'M17 10l5 5M17 15l5-5',
  microphone: mic, 'microphone-slash': mic + diagonal,
  music: 'M9 17V6l12-3v12M9 17a3 3 0 1 1-6 0 3 3 0 0 1 6 0M21 15a3 3 0 1 1-6 0 3 3 0 0 1 6 0',
  rss: 'M4 20h.1M4 12a8 8 0 0 1 8 8M4 4a16 16 0 0 1 16 16',
  signal: 'M4 20v-3M9 20v-7M14 20V9M19 20V4',
  'compact-disc': disk + 'M15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0M16 7l2-2',
  'life-ring': disk + 'M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0M5 5l3 3M16 16l3 3M5 19l3-3M16 8l3-3',
  copyright: disk + 'M15 8a5 5 0 1 0 0 8',
  registered: disk + 'M9 17V7h4a3 3 0 0 1 0 6H9M12 13l4 4',
  peace: disk + 'M12 2v20M5 19l7-7 7 7',
  adjust: disk + 'M12 2v20M15 6v12M18 8v8',
  'heart-broken': 'M12 21L3 12C-1 5 7 1 12 7c5-6 13-2 9 5zM12 7l-2 5 4 1-2 5',
  heartbeat: 'M5 14l7 7 7-7M3 10C1 4 8 2 12 7c4-5 11-3 9 3M2 12h6l2-3 3 7 2-4h7',
  'file-medical': sheet + 'M15 10v8M11 14h8',
  medkit: 'M3 7h18v14H3zM8 7V3h8v4M8 14h8M12 10v8',
  hospital: 'M5 22V3h14v19M2 22h20M9 22v-6h6v6M9 9h6M12 6v6',
  pills: 'M4 6a3 3 0 0 1 6 0v10a3 3 0 0 1-6 0zM4 11h6M22 16a5 5 0 1 1-10 0 5 5 0 0 1 10 0M14 13l6 6',
  flask: 'M9 3h6M10 3v7L3 21h18l-7-11V3M8 15h8',
  'graduation-cap': 'M2 9l10-5 10 5-10 5zM6 11v6q6 4 12 0v-6M22 9v8',
  trophy: 'M6 3h12v6a6 6 0 0 1-12 0zM6 5H2q0 7 5 7M18 5h4q0 7-5 7M12 15v6M7 21h10',
  gift: 'M2 8h20v4H2zM4 12v9h16v-9M12 8v13M12 8C0 8 9-4 12 8c12 0 3-12 0 0',
  ticket: 'M2 5h20v5a2 2 0 0 0 0 4v5H2v-5a2 2 0 0 0 0-4zM15 6v2m0 3v2m0 3v2',
  coffee: 'M3 8h14v6q0 6-7 6t-7-6zM17 9h2a3 3 0 0 1 0 6h-2M7 2v3M12 2v3',
  'wine-glass': 'M6 3h12v5a6 6 0 0 1-12 0zM6 8h12M12 14v7M7 21h10',
  sun: 'M17 12a5 5 0 1 1-10 0 5 5 0 0 1 10 0M12 2v2M12 20v2M2 12h2M20 12h2M5 5l1 1M18 18l1 1M5 19l1-1M18 6l1-1',
  moon: 'M15 3a9 9 0 1 0 6 14A10 10 0 0 1 15 3z',
  'cloud-rain': 'M6 15a5 5 0 1 1 0-10 7 7 0 0 1 13 3 4 4 0 0 1 0 8M9 15l-2 6M14 15l-2 6M19 15l-2 6',
  umbrella: 'M2 12a10 9 0 0 1 20 0H2M12 2v17a2 2 0 0 0 4 0',
  wind: 'M2 9h11a3 3 0 1 0-3-3M2 13h17a3 3 0 1 0-3-3M4 17h8a2 2 0 1 1-2 2',
  water: 'M2 6q3-3 6 0t6 0 7 0M2 12q3-3 6 0t6 0 7 0M2 18q3-3 6 0t6 0 7 0',
  tint: 'M12 2Q5 11 5 15a7 7 0 0 0 14 0Q19 11 12 2z',
  leaf: 'M4 18Q0 5 21 3q0 21-17 15zM2 22L15 10',
  seedling: 'M12 22V11Q3 11 3 3q9 0 9 8M12 16q10 0 10-10-10 0-10 10',
  mountain: 'M2 20L12 3l10 17zM7 12l3-2 3 3 3-3',
  plane: 'M10 9V4q2-5 4 0v5l8 5v2l-8-2v4l3 3H7l3-3v-4l-8 2v-2z',
  anchor: 'M15 5a3 3 0 1 1-6 0 3 3 0 0 1 6 0M12 8v13M6 10h12M2 14q10 14 20 0M2 18v-4h4M18 14h4v4',
  road: 'M3 22L8 2M21 22L16 2M12 3v3m0 4v4m0 4v4',
  bus: 'M4 19V5q0-3 8-3t8 3v14zM4 13h16M4 6h16M7 16h1M16 16h1M6 19v3M18 19v3',
  train: 'M5 17V4q7-4 14 0v13zM5 6h14M5 12h14M9 17l-5 5M15 17l5 5M8 15h1M15 15h1',
  parking: die + 'M9 18V6h4a4 4 0 0 1 0 8H9',
  'door-open': 'M2 21h20M5 21V4h13v17M5 4l9-2v20l-9-1M11 12h.1',
  'door-closed': 'M2 21h20M5 21V3h14v18M14 12h.1',
  wrench: 'M21 4l-5 5-2-2 5-5a6 6 0 0 0-8 7L3 17a3 3 0 0 0 4 4l8-8a6 6 0 0 0 6-9z',
  'hard-hat': 'M2 16h20v4H2zM4 16a8 9 0 0 1 16 0M10 11V4h4v7',
  'code-fork': 'M6 8v8M6 14q12 0 12-6M9 5a3 3 0 1 1-6 0 3 3 0 0 1 6 0M21 5a3 3 0 1 1-6 0 3 3 0 0 1 6 0M9 19a3 3 0 1 1-6 0 3 3 0 0 1 6 0',
  diamond: 'M2 9l5-6h10l5 6-10 12zM2 9h20M7 9l5-6 5 6-5 12z',
  crown: 'M3 6l5 5 4-8 4 8 5-5-3 14H6zM6 16h12',
});
for (const name of ['plane', 'tint', 'video-camera', 'handshake', 'store']) richPaths[name + '-slash'] = richPaths[name] + diagonal;
const richAliases = {
  'list-ul': 'list', 'list-alt-solid': 'list', 'table-bold': 'table', 'border-all': 'table', 'th-list': 'list',
  'paperclip-bold': 'paperclip', 'unlock-keyhole': 'unlock', 'credit-card-solid': 'credit-card',
  'network-wired': 'sitemap', ethernet: 'sitemap', 'files-solid': 'copy', clone: 'copy', 'clone-solid': 'copy',
  'trash-solid': 'trash', 'shipping-fast': 'truck', 'truck-moving': 'truck', suitcase: 'briefcase',
  'mobile-alt-solid': 'mobile', 'tablet-alt-solid': 'tablet', 'envelope-open-text': 'envelope-open',
  'id-badge-solid': 'id-badge', 'id-tag': 'tag', 'user-alt-slash': 'user-slash',
  'pencil-square': 'pencil', pen: 'pencil', marker: 'pencil', question: 'help',
  'map-marker-solid': 'map-marker', 'compass-solid': 'compass', 'external-link-square': 'external',
  'share-alt-square': 'share', 'envelope-square': 'envelope', 'phone-square': 'phone',
  'thumbs-o-down': 'thumbs-down', 'thumbs-o-up': 'thumbs-up', 'sort-asc': 'chevron-up', 'sort-desc': 'chevron-down',
  'money-wave': 'money', 'money-solid': 'money', 'circle-thin': 'circle', 'circle-o-notch': 'spinner',
  'square-full': 'square', landmark: 'university', poll: 'bar-chart', repeat: 'refresh', sms: 'comment',
  commenting: 'comment', pictures: 'picture', cube: 'box', cubes: 'boxes', certificate: 'award', medal: 'award',
};
// Use the closest existing symbol for variants of the same concept.
for (const [base, names] of Object.entries({
  'closed-captioning': 'cc', 'handshake-slash': 'handshake-alt-slash', 'store-slash': 'store-alt-slash',
  ruler: 'ruler-combined', shapes: 'icons', peace: 'hand-peace', scissors: 'hand-scissors', tint: 'hand-holding-water',
  walking: 'running hiking', bicycle: 'biking', wheelchair: 'wheelchair-alt', 'map-signs': 'sign',
  'paint-brush': 'brush', fire: 'flame burn', microchip: 'memory', 'vector-square': 'draw-polygon',
  'user-slash': 'users-slash', bed: 'procedures', medkit: 'first-aid briefcase-medical hand-holding-medical',
  smile: 'smile-beam smile-o-beam smile-o-wink smile-wink laugh laugh-beam laugh-squint laugh-wink grin grin-alt grin-beam grin-beam-sweat grin-hearts grin-squint grin-squint-tears grin-stars grin-tears grin-tongue grin-tongue-squint grin-tongue-wink grin-wink',
  frown: 'angry dizzy grimace sad-cry sad-tear tired', meh: 'flushed meh-blank meh-o-blank meh-o-rolling-eyes meh-rolling-eyes surprise',
  'sort-amount-asc': 'sort-alpha-asc sort-alpha-asc-alt sort-numeric-asc sort-numeric-asc-alt',
  'sort-amount-desc': 'sort-alpha-desc sort-alpha-desc-alt sort-numeric-desc sort-numeric-desc-alt',
  'arrow-down': 'hand-down hand-o-down', 'arrow-left': 'hand-left hand-o-left',
  'arrow-right': 'hand-right hand-o-right', 'arrow-up': 'hand-up hand-o-up',
  'balance-scale': 'balance-scale-left balance-scale-right', 'dice-five': 'dice dice-d6',
  'volume-up': 'volume-control-phone', 'volume-mute': 'deaf', headset: 'headphones assistive-listening-systems',
  backward: 'fast-backward', forward: 'fast-forward', 'compact-disc': 'record-vinyl',
  camera: 'camera-retro', 'video-camera': 'film picture-video', desktop: 'television',
  'microphone-slash': 'microphone-alt-slash', microphone: 'podcast', rss: 'rss-square broadcast-tower',
  globe: 'globe-africa globe-asia globe-europe atlas language', 'map-marker': 'street-view', map: 'map-marked route',
  'paper-plane': 'location-arrow', train: 'subway tram', plane: 'plane-arrival plane-departure fighter-jet',
  car: 'car-side taxi', bus: 'shuttle-van', truck: 'truck-loading truck-monster truck-pickup',
  cloud: 'cloud-moon cloud-sun smog', 'cloud-rain': 'cloud-moon-rain cloud-showers-heavy cloud-sun-rain',
  'thermometer-full': 'temperature-high', 'thermometer-quarter': 'temperature-low', 'thermometer-half': 'thermometer',
  'battery-full': 'car-battery', bolt: 'charging-station', umbrella: 'umbrella-beach',
  'wine-glass': 'glass glass-cheers glass-martini cocktail glass-whiskey', coffee: 'mug-hot', gift: 'gifts',
  'user-md': 'user-nurse', user: 'child portrait', users: 'people-arrows', 'id-card': 'passport',
  'graduation-cap': 'user-graduate', university: 'school', building: 'city hotel-alt', home: 'home-user',
  hospital: 'hospital-user clinic-medical hospital-symbol',
  pills: 'capsules tablets', 'file-medical': 'file-prescription notes-medical prescription', flask: 'vial vials',
  'book-open': 'book-reader', 'file-text': 'blog newspaper scroll', 'comment': 'comment-dollar comments-dollar comment-medical',
  'envelope': 'mail-bulk', 'handshake': 'hands-helping', heart: 'hand-holding-heart', money: 'donate hand-holding-usd',
  wallet: 'cash-register', coins: 'piggy-bank', filter: 'funnel-dollar', 'shopping-cart': 'cart-arrow-down shopping-basket',
  briefcase: 'suitcase-rolling toolbox', box: 'box-open', boxes: 'pallet', trash: 'dumpster', print: 'fax',
  save: 'sd-card', server: 'hdd', laptop: 'laptop-code laptop-house laptop-medical',
  cursor: 'mouse-pointer hand-pointer', bullseye: 'crosshairs', search: 'search-dollar search-location',
  'eye-slash': 'low-vision', grip: 'grip-horizontal grip-lines grip-lines-vertical grip-vertical',
  'layer-group': 'object-group', grid: 'th th-large chess-board', list: 'stream', compress: 'compress-arrows compress-corners',
  'bar-chart': 'poll-h', 'clipboard-check': 'vote-yea', check: 'spell-check', swap: 'retweet random',
  cog: 'cogs', wrench: 'tools', gavel: 'hammer', stopwatch: 'stopwatch-20', bell: 'concierge-bell',
  sparkle: 'magic', rocket: 'space-shuttle', crown: 'chess-king chess-queen', diamond: 'gem',
  palette: 'swatchbook', pencil: 'highlighter pen-fancy pen-nib pencil-ruler', shield: 'shield-virus',
  flag: 'flag-checkered', circle: 'ring genderless', 'square': 'border-style',
  'book': 'book-medical book-dead', 'arrow-circle-right': 'directions',
})) for (const name of names.split(' ')) if (name) richAliases[name] = base;
function richIcon(name, label) {
  const key = name.toLowerCase().replace(/^fa-/, '');
  const base = key.replace(/-(o|alt|large|bold|solid)$/, '');
  // The phone and comment paths live in core. Use the same slash as the other muted symbols.
  if (base === 'phone-alt-slash' || base === 'comment-slash') {
    const svg = icon(base === 'comment-slash' ? 'comment' : 'phone', label);
    const line = svg.querySelector('path');
    line.setAttribute('d', line.getAttribute('d') + diagonal);
    return svg;
  }
  const alias = Object.hasOwn(richAliases, key) ? richAliases[key] : Object.hasOwn(richAliases, base) ? richAliases[base] : null;
  const path = [alias, key, base].find(k => k && Object.hasOwn(richPaths, k));
  const svg = icon(alias || (/-(bold|solid)$/.test(key) ? base : key), label);
  if (path) svg.querySelector('path').setAttribute('d', richPaths[path]);
  return svg;
}

function rich(v, cx) {
  return list(v).flatMap(x => {
    if (x == null || x.showWhen === false) return [];
    if (typeof x !== 'object' || !x['#t']) return String(text(x)).split('\n').flatMap((s, i) => i ? [h('br'), s] : [s]);
    const styles = list(x.style).map(s => String(s).toUpperCase());
    const decoration = [styles.includes('UNDERLINE') && 'underline', (styles.includes('STRIKETHROUGH') || styles.includes('STRIKE')) && 'line-through'].filter(Boolean).join(' ');
    const sty = { color: color(x.color) || color(styles.find(c => NAMED[c])), textDecorationLine: decoration || null, backgroundColor: color(x.highlightColor) };
    const size = x.size || styles.find(s => ['SMALL', 'MEDIUM', 'LARGE'].includes(s)) || 'STANDARD';
    switch (x['#t']) {
      case 'richTextItem': { let e = h('span', { class: ['t-' + size.toLowerCase(), ...styles.map(s => 's-' + String(s).toLowerCase())].join(' '), style: sty }, rich(x.text, cx)); return [x.link ? anchor(x.link, cx, e) : e]; }
      case 'richTextIcon': { const e = h('span', { class: 't-' + (x.size || 'STANDARD').toLowerCase(), style: { ...sty, display: 'inline-flex', verticalAlign: 'middle', marginInline: x.linkStyle === 'STANDALONE' ? '.3em' : null }, title: x.caption }, richIcon(text(x.icon), text(x.altText) || null)); return [x.link ? anchor(x.link, cx, e) : e]; }
      case 'richTextHeader': return [h('strong', { class: 't-' + (x.size || 'MEDIUM').toLowerCase(), style: { ...sty, display: 'block' } }, rich(x.text, cx))];
      case 'richTextBulletedList': return [h('ul', {}, visibleItems(x.items).map(i => h('li', {}, rich(i, cx))))];
      case 'richTextNumberedList': return [h('ol', {}, visibleItems(x.items).map(i => h('li', {}, rich(i, cx))))];
      case 'richTextListItem': return [...rich(x.text, cx), ...rich(x.nestedList, cx)];
      case 'richTextImage': return [picture(x.image ?? x, cx, { ...x, inline: true })];
      default: return [render(x, cx)];
    }
  });
}
function tag(x, cx) {
  const c = color(x.backgroundColor) || '#e7e8ee', mark = x.icon && icon(text(x.icon));
  const style = { background: c, color: color(x.textColor) || on(c), border: x.showBorder ? '1px solid ' + (color(x.borderColor) || 'var(--muted)') : null };
  const item = h('span', { class: 'tag', title: text(x.tooltip) || null, style }, x.iconPosition !== 'END' && mark, text(x.text), x.iconPosition === 'END' && mark);
  return x.link ? anchor(x.link, cx, item) : item;
}

function actions(v, cx) {
  const items = visibleItems(v.actions), menu = v.style === 'MENU' || v.style === 'MENU_ICON';
  const sidebar = ['SIDEBAR', 'SIDEBAR_PRIMARY'].includes(v.style);
  const primary = ['CALL_TO_ACTION', 'TOOLBAR_PRIMARY', 'SIDEBAR_PRIMARY'].includes(v.style);
  const buttons = items.map((a, i) => {
    const label = text(a.label || a.action?.label) || 'Run action';
    const style = menu || v.style === 'LINKS' ? 'linkish' : 'btn' + (v.style === 'CARDS' || sidebar ? ' wide' : '') +
      (primary && (i === 0 || v.style === 'CALL_TO_ACTION') ? ' primary' : '');
    return h('button', { type: 'button', disabled: a.disabled || !a.action, class: style,
      'aria-label': label, title: label, onclick: () => cx.send(a['#id'], {}, false, v.openActionsIn) },
    v.display !== 'LABEL' && icon(text(a.icon) || 'bolt'), v.display !== 'ICON' && label);
  });
  const row = h('div', { class: 'btn-row', style: { justifyContent: align(v.align), flexDirection: sidebar ? 'column' : null } }, buttons);
  return menu ? h('details', {}, h('summary', { 'aria-label': 'Actions' }, v.style === 'MENU_ICON' ? icon('ellipsis-h') : 'Actions'), row) : row;
}
// A native download hides the server's explanation when a grid cannot page.
const downloadGrid = act(async e => {
  e.preventDefault();
  const link = e.currentTarget;
  const response = await fetch(link.href);
  if (!response.ok) {
    const problem = await response.json().catch(() => null);
    throw new Error(problem?.error || `Grid export failed (${response.status})`);
  }
  const named = /filename\*?=(?:UTF-8'')?"?([^";]+)"?/i.exec(response.headers.get('content-disposition') || '');
  let name = link.download;
  try { if (named) name = decodeURIComponent(named[1]); } catch { /* keep the default name */ }
  const url = URL.createObjectURL(await response.blob());
  h('a', { href: url, download: name }).click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
});
export function downloads(url, onclick) {
  return [['csv', 'CSV'], ['xlsx', 'Excel']].map(([format, label]) =>
    h('a', { class: 'btn', download: onclick ? 'Grid.' + format : '', onclick, href: url + '&format=' + format }, icon('download'), 'Export ' + label));
}
function gridHeading(label, i) {
  return text(label).trim() ? text(label) : h('span', { class: 'sr' }, 'Column ' + (i + 1));
}
function gridCell(v, i, content, style) {
  return i + 1 === v.rowHeader ? h('th', { scope: 'row', style }, content) : h('td', { style }, content);
}
// Retrying an import after a lost response must not duplicate a preset.
function mergeFilters(saved, local) {
  const next = [...saved];
  for (const x of local) {
    const sameName = next.find(y => x.name === y.name);
    if (sameName) {
      if (x.search !== sameName.search || Object.keys({ ...x.filters, ...sameName.filters })
        .some(k => JSON.stringify(x.filters[k]) !== JSON.stringify(sameName.filters[k]))) {
        throw new Error('Rename the account filter “' + x.name + '” and reload to import both.');
      }
      continue;
    }
    next.push({ ...x, default: !!x.default && !next.some(y => y.default) });
  }
  return next;
}
// Keep saved searches separate by person, page, component and filter definition.
// Only save on request. Never write portal searches or a designer's preview.
function savedFilters(v, cx, filters, current, search, apply) {
  if (!session.user || cx.design || location.pathname.startsWith('/papillon/suite/portal/') || !(search || filters.length)) return;
  const definition = filters.map(f => [f.id, f.kind, f.multiple]).sort(([a], [b]) => a.localeCompare(b));
  const username = session.user.username;
  const scope = [!!search, filters.length ? definition : [location.pathname, v['#id']]];
  const key = 'pp-grid-' + JSON.stringify([username, ...scope]);
  const request = changes => api('POST', 'grids/filters', { username, grid: JSON.stringify(scope), ...changes });
  // One read per screen, even when typing elsewhere redraws the grid during import.
  const cache = cx.presets ??= new Map();
  const box = h('span', { class: 'row wrap' });
  let saved, writing = false;
  function use(x) {
    // A missing option must not silently widen the set of records.
    const selected = {};
    for (const f of filters) {
      const ids = list(x.filters[f.id]);
      if (f.kind !== 'dateRange' && ids.some(id => !list(f.options).some(o => o.id === id))) {
        return toast('A saved choice is no longer available. Check ' + text(f.label) + '.', true);
      }
      selected[f.id] = ids;
    }
    apply({ filters: selected, search: x.search });
  }
  async function load() {
    let rows = await request();
    let raw;
    try { raw = localStorage.getItem(key); } catch { /* Storage may be disabled. */ }
    if (raw) {
      try {
        const next = mergeFilters(rows, JSON.parse(raw));
        if (next.length !== rows.length) rows = await request({ previous: rows, presets: next });
        if (localStorage.getItem(key) === raw) localStorage.removeItem(key);
      } catch (e) {
        if (box.isConnected) toast('Filters remain in this browser. ' + e.message, true);
      }
    }
    return rows;
  }
  function show(rows) {
    if (!box.isConnected || session.user?.username !== username) return;
    if (!saved) {
      cache.set(key, rows);
      saved = rows;
      draw();
    }
    if (cx.defaults && !cx.defaults.has(v['#id'])) {
      cx.defaults.add(v['#id']);
      const first = saved.find(x => x.default);
      if (first && !v.search && v.startIndex === 1 && !search?.value && !cx.filters?.has(v['#id'])) use(first);
    }
  }
  const manage = () => {
    const error = h('p', { id: uid(), role: 'alert', class: 'error' });
    const name = h('input', { maxlength: 80, required: true, placeholder: 'Filter name', 'aria-label': 'Filter name',
      'aria-describedby': error.id, oninput: () => { error.textContent = ''; } });
    const write = async next => {
      if (writing) return false;
      writing = true;
      error.textContent = '';
      try { saved = await request({ previous: saved, presets: next }); cache.set(key, saved); }
      catch (e) { error.textContent = e.message; return false; }
      finally { writing = false; }
      draw();
      return true;
    };
    const entries = h('div', {}), automatic = h('input', { type: 'checkbox' });
    const criteria = x => [x.search && 'Search: ' + x.search, ...filters.map(f => {
      const ids = list(x.filters[f.id]);
      if (!ids.some(Boolean)) return;
      const values = f.kind === 'dateRange' ? ids.map(d => d || '…').join(' – ')
        : ids.map(id => list(f.options).find(o => o.id === id)?.label || 'Unavailable choice').join(', ');
      return text(f.label) + ': ' + values;
    })].filter(Boolean).join(' · ') || 'All records';
    const listSaved = () => fill(entries, saved.map((x, i) => {
      const rename = h('input', { value: x.name, maxlength: 80, 'aria-label': 'Rename ' + x.name,
        'aria-describedby': error.id, oninput: () => { error.textContent = ''; } });
      const update = async next => {
        if (!await write(next)) return;
        listSaved();
        (entries.children[Math.min(i, saved.length - 1)]?.querySelector('summary') || name).focus();
      };
      return h('details', {}, h('summary', {}, x.name, x.default && ' (default)'), h('p', { class: 'help' }, criteria(x)),
        h('div', { class: 'row wrap' }, rename,
          h('button', { type: 'button', class: 'btn small', onclick: () => {
            const label = rename.value.trim();
            if (!label || saved.some(y => y !== x && y.name === label)) {
              error.textContent = 'Enter a unique name.'; rename.focus(); return;
            }
            update(saved.map(y => y === x ? { ...y, name: label } : y));
          } }, 'Rename'),
          h('button', { type: 'button', class: 'btn small', onclick: () => update(saved.map(y => ({ ...y, default: y === x && !x.default }))) }, x.default ? 'Remove default' : 'Set as default'),
          h('button', { type: 'button', class: 'btn small danger', onclick: () => update(saved.filter(y => y !== x)) }, 'Delete')));
    }));
    listSaved();
    const panel = dialog('Manage filters', [entries, h('p', {}, 'Save the current search and filters for this account on all devices.'), name, h('label', { class: 'one filter-default' }, automatic, 'Set as default'), error],
      [['Close', () => {}], ['Save filters', () => {
        const label = name.value.trim();
        if (!label || saved.some(x => x.name === label)) {
          error.textContent = label ? 'Choose another name.' : 'Enter a name.';
          name.focus();
          return false;
        }
        if (saved.length >= 10) { error.textContent = 'You can save up to 10 filters. Delete one to make room.'; return false; }
        const prior = automatic.checked ? saved.map(x => ({ ...x, default: false })) : saved;
        return write([...prior, { name: label, default: automatic.checked, filters: current(), search: search?.value || '' }]);
      }, 'primary']]);
    panel.el.addEventListener('close', () => box.querySelector('button')?.focus());
    name.focus();
  };
  const draw = () => fill(box, saved.length > 0 && select([['', 'Saved filters'], ...saved.map((x, i) => [String(i), x.name])], '', {
    'aria-label': 'Saved filters', onchange: e => {
      if (e.target.value === '') return;
      use(saved[+e.target.value]);
    }
  }), v.showManageFiltersMenu !== false && h('button', { type: 'button', class: 'btn small', onclick: manage }, 'Manage filters'));
  if (!cache.has(key)) cache.set(key, load());
  // On redraw the saved controls must exist before focus is restored.
  // Applying a default still waits for the screen to be mounted.
  const rows = cache.get(key);
  if (Array.isArray(rows)) { saved = rows; draw(); }
  Promise.resolve(rows).then(show).catch(e => {
    cache.delete(key);
    if (box.isConnected) toast('Could not load saved filters. ' + e.message, true);
  });
  return box;
}
function grid(v, cx) {
  const cols = list(v.columns), cells = v.rows?.cells || [], id = v['#id'], size = v.batch > 0 ? v.batch : cells.length, from = v.startIndex || 1, total = v.totalCount ?? cells.length;
  const sort = list(v.sort)[0], op = g => cx.send(id, { grid: g });
  const widths = { ICON: '3rem', ICON_PLUS: '5rem', NARROW: '7rem', NARROW_PLUS: '10rem', MEDIUM: '14rem', MEDIUM_PLUS: '18rem', WIDE: '22rem' };
  const units = c => /^(10|[1-9])X$/.test(c.width) ? parseInt(c.width, 10) : 0;
  const sum = cols.reduce((n, c) => n + (units(c) || 1), 0);
  const al = c => ({ padding: v.spacing === 'DENSE' ? '4px 8px' : null, border: v.borderStyle === 'STANDARD' ? '1px solid var(--line)' : null, width: units(c) ? 100 * units(c) / sum + '%' : widths[c.width], textAlign: { END: 'right', CENTER: 'center', RIGHT: 'right' }[c.align] });
  // Several clicks can precede the first reply. Include pending choices, even
  // across an intermediate redraw, without dropping picks on other pages.
  const selection = () => cx.picks?.get(id) ?? list(v.selectionValue);
  const picked = selection(), can = v.selectable && !v.disabled;
  const pick = (k, yes) => {
    const next = v.selectionStyle === 'ROW_HIGHLIGHT' || v.maxSelections === 1 ? (yes ? [k] : []) : yes ? [...selection(), k] : selection().filter(p => !same(p, k));
    cx.send(id, { value: next }, true);
  };
  const height = { SHORT_PLUS: '16rem', MEDIUM_PLUS: '25rem', TALL_PLUS: '35rem', SHORT: '12rem', MEDIUM: '20rem', TALL: '30rem', EXTRA_SHORT: '8rem', EXTRA_TALL: '40rem' }[v.height];
  const count = v.selectable && v.showSelectionCount && h('span', { class: 'muted', role: 'status' }, picked.length + ' selected');
  const body = cells.map((r, n) => { const k = r.k ?? v.ids?.[n] ?? n + from; return h('tr', {}, can && h('td', {}, h('input', { type: 'checkbox', 'aria-label': 'Select row ' + (n + from), checked: picked.some(p => same(p, k)), disabled: !!v.disabledRows?.[n], onchange: e => pick(k, e.target.checked) })), cols.map((c, i) => { const x = r.v?.[i], cell = x?.['#t'] === 'cell', bg = cell && color(x.backgroundColor); return gridCell(v, i, render(cell ? x.value : x, cx), { ...al(c), background: bg || null, color: bg ? on(bg) : null }); })); });
  // Enter can fire both change and submit before the grid redraws.
  let lastSearch = v.search || '';
  const threshold = plain(v.similarityScoreThreshold);
  const smart = v.smartSearchType === 'LEXICAL' ? 'Lexical' :
    (threshold != null && threshold < 1 || threshold === null && v.smartSearchType === 'SEMANTIC') ? 'Semantic' : null;
  const searchFor = term => { if (term !== lastSearch) { lastSearch = term; op({ search: term }); } };
  const search = v.showSearchBox && h('form', { class: 'search', role: 'search', onsubmit: e => { e.preventDefault(); searchFor(e.target.elements[0].value); } }, h('input', { type: 'search', 'aria-label': 'Search', placeholder: 'Search', value: v.search || '', data: { f: id + '/search' }, onchange: e => searchFor(e.target.value) }));
  const download = v.showExportButton && cx.gridScreen && downloads('/papillon/suite/api/grids/export?' + new URLSearchParams({ screen: cx.gridScreen, id }), downloadGrid);
  const refresh = v.showRefreshButton && h('button', { type: 'button', class: 'icon-btn', title: 'Refresh', 'aria-label': 'Refresh', onclick: () => cx.send('', { refresh: true }) }, icon('refresh'));
  const controls = search && refresh ? h('div', { class: 'grid-controls' }, search, refresh) : [search, refresh];
  // User filters: a dropdown each, or a checklist where several choices are allowed
  // Keep both ends of a range when the second change precedes the first reply.
  const fl = list(v.filterChoices), saved = Object.fromEntries(fl.map(f => [f.id, list(f.selected)]));
  const current = () => cx.filters?.get(id) ?? saved;
  const choose = (fid, ids) => op({ filters: { ...current(), [fid]: ids } }), set = f => current()[f.id]?.some(Boolean);
  const presets = savedFilters(v, cx, fl, current, search && search.querySelector('input'), op);
  const active = fl.some(set) || !!v.search;
  const filters = (fl.length > 0 || active || presets) && h('div', { class: 'user-filters', role: 'group', 'aria-label': 'Filters' }, fl.map(f => {
    const opts = list(f.options), sel = current()[f.id] ?? [], name = text(f.label) || 'Filter';
    // A date range: from and to, either left open
    if (f.kind === 'dateRange') { const [a = '', b = ''] = sel, d = (val, label, i) => h('input', { type: 'date', value: val, 'aria-label': `${name} ${label}`, onchange: e => { const [from = '', to = ''] = current()[f.id] ?? [], x = [from, to]; x[i] = e.target.value; choose(f.id, x); } }); return h('span', { class: 'uf-range' + (set(f) ? ' on' : ''), role: 'group', 'aria-label': name }, h('span', {}, name), d(a, 'from', 0), '–', d(b, 'to', 1)); }
    if (!f.multiple) return select([['', `${name}: All`], ...opts.map(o => [o.id, text(o.label)])], sel[0] || '', { 'aria-label': name, class: sel.length ? 'on' : '', onchange: e => choose(f.id, e.target.value ? [e.target.value] : []) });
    return h('details', { onkeydown: e => {
      if (e.key === 'Escape' && e.currentTarget.open) {
        e.stopPropagation(); e.preventDefault(); e.currentTarget.open = false; e.currentTarget.querySelector('summary').focus();
      }
    }, class: 'uf' + (sel.length ? ' on' : '') }, h('summary', {}, sel.length ? `${name} (${sel.length})` : name), h('div', { class: 'uf-pop' }, opts.length ? opts.map(o => h('label', { class: 'one' }, h('input', { type: 'checkbox', data: { f: JSON.stringify([id, f.id, o.id]) }, checked: sel.includes(o.id), onchange: e => choose(f.id, e.target.checked ? [...(current()[f.id] ?? []), o.id] : (current()[f.id] ?? []).filter(x => x !== o.id)) }), text(o.label))) : h('p', { class: 'muted' }, 'No choices'), sel.length > 0 && h('button', { type: 'button', class: 'linkish', onclick: () => choose(f.id, []) }, 'Clear')));
  }), presets, active && h('button', { type: 'button', class: 'linkish', onclick: () => op({ search: '', filters: Object.fromEntries(fl.map(f => [f.id, []])) }) }, 'Clear filters'));
  return h('div', { class: 'field' }, h('div', { class: 'grid-head' }, v.label && v.labelPosition !== 'COLLAPSED' && h('h3', {}, text(v.label), helpTip(v)), v.recordActions && actions({ actions: v.recordActions, display: v.actionsDisplay, style: v.actionsStyle, openActionsIn: v.openActionsIn }, cx), controls, download, count),
    search && smart && h('p', { class: 'help' }, smart + ' search is unavailable. Searching by keyword.'), filters, v.instructions && h('p', { class: 'help' }, text(v.instructions)),
    h('div', { style: { height, border: v.borderStyle === 'LIGHT_WITH_OUTER_BORDERS' ? '1px solid var(--line)' : null }, role: 'region', tabindex: 0, 'aria-label': text(v.label) || 'Grid', class: 'scroll' + (height ? ' grid-fixed' : '') + (v.borderStyle === 'LIGHT' ? ' light' : '') }, h('table', { class: v.shadeAlternateRows ? 'table shaded' : 'table' }, h('thead', {}, h('tr', {}, can && h('th', {}, h('span', { class: 'sr' }, 'Select')), cols.map((c, i) => { const mine = sort && c.sortKey && sort.key === c.sortKey; return h('th', { scope: 'col', style: al(c), 'data-heading': c.sortKey ? text(c.label) : null, 'aria-sort': mine ? (sort.ascending ? 'ascending' : 'descending') : null }, c.sortKey ? h('button', { type: 'button', class: 'sort', onclick: () => op({ sort: i, asc: !(mine && sort.ascending) }) }, gridHeading(c.label, i), mine && icon(sort.ascending ? 'arrow-up' : 'arrow-down')) : gridHeading(c.label, i), helpTip(c), c.accessibilityText && h('span', { class: 'sr' }, text(c.accessibilityText))); }))),
      h('tbody', {}, body.length ? body : h('tr', {}, h('td', { colspan: cols.length + (can ? 1 : 0), class: 'empty' }, text(v.emptyGridMessage) || 'No items'))))),
    notices(v, cx), total > size && h('div', { class: 'pager', 'aria-live': 'polite' }, `${from}–${Math.min(from + size - 1, total)}` + (v.pagingControls === 'STANDARD' ? '' : ' of ' + total),
      v.pagingControls === 'ROW_COUNT' && h('button', { type: 'button', class: 'btn small', disabled: from <= 1, onclick: () => op({ start: 1 }) }, 'First'), h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Previous page', disabled: from <= 1, onclick: () => op({ start: Math.max(1, from - size) }) }, icon('arrow-left')), h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Next page', disabled: from + size > total, onclick: () => op({ start: from + size }) }, icon('arrow-right')),
      v.pagingControls === 'ROW_COUNT' && h('button', { type: 'button', class: 'btn small', disabled: from + size > total, onclick: () => op({ start: Math.floor((total - 1) / size) * size + 1 }) }, 'Last')));
}
// A move shows at once and is saved into rowOrderData, so a form submits the order people see.
function rowControls(v, cx, rows) {
  const id = v['#id'];
  const status = h('span', { class: 'sr', role: 'status' });
  const help = 'Drag a row or use the up and down arrows to move it.';
  const handles = new Map();
  let dragging;
  const update = () => rows.forEach((row, i) => {
    const [up, down] = handles.get(row);
    up.disabled = !i; down.disabled = i === rows.length - 1;
    // Focus goes back to the button with this name once the saved order is drawn
    [up, down].forEach((b, n) => { b.dataset.f = id + '/move/' + i + '/' + n; });
    up.setAttribute('aria-label', 'Move row ' + (i + 1) + ' up');
    down.setAttribute('aria-label', 'Move row ' + (i + 1) + ' down');
    row.querySelector(':scope > td > input[type=checkbox]')?.setAttribute('aria-label', 'Select row ' + (i + 1));
  });
  function move(row, to) {
    const from = rows.indexOf(row);
    if (to < 0 || to >= rows.length || from === to) return;
    const target = rows[to];
    if (to < from) target.before(row); else target.after(row);
    rows.splice(to, 0, ...rows.splice(from, 1));
    update();
    const buttons = handles.get(row), next = buttons[Number(to > from)];
    (next.disabled ? buttons.find(b => !b.disabled) : next).focus();
    const order = rows.map((_, i) => i);
    // Where each row was: the one now at `to` came from `from`
    order.splice(from, 1); order.splice(to, 0, from);
    // Until the answer is drawn, a row's fields and links would still name the place it had
    for (const r of rows) for (const cell of r.children) if (!cell.classList.contains('row-handle')) cell.inert = true;
    cx.send(id, { value: { order } });
    status.textContent = 'Moved row ' + (from + 1) + ' to ' + (to + 1) + ' of ' + rows.length;
  }
  rows.forEach((row, i) => {
    const buttons = [-1, 1].map(d => h('button', { type: 'button', class: 'icon-btn',
      onclick: () => move(row, rows.indexOf(row) + d),
      onkeydown: e => {
        if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
        e.preventDefault();
        move(row, rows.indexOf(row) + (e.key === 'ArrowDown' ? 1 : -1));
      } }, icon(d < 0 ? 'arrow-up' : 'arrow-down')));
    handles.set(row, buttons);
    row.prepend(h('td', { draggable: 'true', class: 'row-handle',
      ondragstart: e => { dragging = row; e.dataTransfer.setData('text/plain', String(rows.indexOf(row) + 1)); },
      ondragend: () => { dragging = null; } }, buttons));
    row.ondragover = e => { if (dragging) e.preventDefault(); };
    row.ondrop = e => {
      if (!dragging) return;
      e.preventDefault(); move(dragging, rows.indexOf(row)); dragging = null;
    };
  });
  update();
  return { head: h('th', { scope: 'col' }, 'Order', v.rowOrderTooltip !== false && helpTip({ helpTooltip: help })),
    note: status };
}

function gridLayout(v, cx) {
  const heads = list(v.headerCells);
  const cell = (c, i) => c && typeof c === 'object' && c['#t'] ? { label: text(heads[i]?.label), ...c, labelPosition: 'COLLAPSED' } : c;
  const id = v['#id'], selection = () => cx.picks?.get(id) ?? list(v.selectionValue);
  const rows = visibleItems(v.rows).map((r, n) => {
    const key = r.id ?? n + 1;
    const pick = v.selectable && h('td', {}, h('input', { type: 'checkbox', 'aria-label': 'Select row ' + (n + 1),
      checked: selection().some(k => same(k, key)), disabled: v.disabled || v.selectionDisabled || r.selectionDisabled,
      onchange: e => cx.send(id, { value: e.target.checked ? [...selection(), key] : selection().filter(k => !same(k, key)) }, true) }));
    return h('tr', {}, pick, list(r.contents).map((c, i) => gridCell(v, i, render(cell(c, i), cx))));
  });
  const order = v.allowRowReordering && !v.disabled && !v.readOnly && rows.length > 1 && rowControls(v, cx, rows);
  const t = h('table', { class: 'table edit' + (v.shadeAlternateRows !== false ? ' shaded' : '') }, h('thead', {}, h('tr', {},
    order?.head, v.selectable && h('th', { scope: 'col' }, h('span', { class: 'sr' }, 'Select')), heads.map((x, i) => h('th', { scope: 'col' }, gridHeading(x.label, i))))), h('tbody', {}, rows));
  return wrap(v, cx, h('div', {}, order?.note, h('div', { class: 'scroll', role: 'region', tabindex: 0, 'aria-label': text(v.label) || 'Editable grid' }, t), v.addRowLink && h('p', {}, anchor(v.addRowLink, cx, icon('plus'), ' ', text(v.addRowLink.label)))), { group: 'group' });
}
function scatter(v, cx) {
  const groups = new Map(), points = [];
  function add(x, y, label, group, c) {
    if ([x, y].some(a => a == null || a === '' || !Number.isFinite(+plain(a)))) return;
    const name = text(group);
    if (!groups.has(name)) groups.set(name, color(c) || SERIES[groups.size % SERIES.length]);
    points.push({ x: +plain(x), y: +plain(y), label: text(label), name, fill: groups.get(name) });
  }
  list(v.data?.data ?? v.data).forEach(p => add(p?.x, p?.y, p?.label, p?.series, p?.color));
  for (const s of list(v.series).filter(Boolean)) list(s.data).forEach((p, i) => add(p?.x ?? list(s.xValues ?? v.categories)[i], p?.y ?? p, p?.label, s.label, s.color));
  if (!points.length) return wrap(v, cx, h('p', { class: 'muted' }, 'No data'));
  const lines = visibleItems(v.referenceLines).filter(r => r.value != null && r.value !== '' && Number.isFinite(+plain(r.value)));
  const marks = [], fmt = new Intl.NumberFormat(undefined, { notation: 'compact', maximumFractionDigits: 2 });
  function axis(k, start, end) {
    const xs = points.map(p => p[k]);
    if (k === 'y') xs.push(...lines.map(r => +plain(r.value)));
    const lo = +(plain(v[k + 'AxisMin']) ?? Math.min(0, ...xs)), hi = +(plain(v[k + 'AxisMax']) ?? Math.max(0, ...xs));
    const span = hi > lo ? hi - lo : 1, at = n => start + (n - lo) / span * (end - start);
    for (let i = 0; i <= 4; i++) {
      const n = lo + i * span / 4, p = at(n), x = k === 'x';
      marks.push(h('line', { class: 'axis', x1: x ? p : 60, x2: x ? p : 530, y1: x ? 15 : p, y2: x ? 200 : p }),
        h('text', { x: x ? p : 54, y: x ? 216 : p + 4, 'text-anchor': x ? 'middle' : 'end' }, fmt.format(n)));
    }
    return at;
  }
  const X = axis('x', 60, 530), Y = axis('y', 200, 15);
  marks.push(h('text', { x: 295, y: 236, 'text-anchor': 'middle' }, text(v.xAxisTitle)),
    h('text', { transform: 'translate(11 108) rotate(-90)', 'text-anchor': 'middle' }, text(v.yAxisTitle)));
  const labels = [];
  const hues = { BLUEGRAY: '#607d8b', GREEN: '#178451', GOLD: '#b18414', ORANGE: '#cb6000', PURPLE: '#8251aa',
    RED: '#bf2941', SKYBLUE: '#038fc9', LIMEGREEN: '#63a72d', YELLOW: '#ecc900', AMBER: '#ffa000', PINK: '#d45295', VIOLETRED: '#a42d70' };
  const dashes = { SOLID: 'none', DOT: '2 3', DASHDOT: '8 3 2 3', SHORTDASH: '4 3' };
  for (const r of lines) {
    const value = +plain(r.value), y = Y(value), label = text(r.label);
    if (y < 15 || y > 200) continue;
    const stroke = color(r.color) || hues[r.color] || 'var(--accent)';
    labels.push((label || 'Reference') + ': ' + value);
    marks.push(h('line', { class: 'reference', x1: 60, x2: 530, y1: y, y2: y, stroke, 'stroke-width': 1.5, 'stroke-dasharray': dashes[r.style] || '8 4' }));
    if (label) marks.push(h('text', { x: 526, y: y - 4, 'text-anchor': 'end', style: { fill: stroke } }, label));
  }
  for (const p of points) {
    const x = X(p.x), y = Y(p.y);
    if (x < 60 || x > 530 || y < 15 || y > 200) continue;
    const label = [p.name, p.label, `(${p.x}, ${p.y})`].filter(Boolean).join(' ');
    labels.push(label);
    const dot = h('circle', { cx: x, cy: y, r: 4.5, fill: p.fill, 'aria-label': label });
    if (v.showTooltips !== false) dot.appendChild(document.createElementNS(dot.namespaceURI, 'title')).textContent = label;
    marks.push(dot);
    if (v.showDataLabels) marks.push(h('text', { x, y: y - 7, 'text-anchor': 'middle' }, p.label || p.y));
  }
  return wrap(v, cx, h('figure', { class: 'chart' }, h('svg', { class: 'scatter', role: 'img', viewBox: '0 0 560 240', 'aria-label': labels.join('; ') }, marks),
    v.showLegend !== false && h('figcaption', {}, [...groups].filter(([name]) => name).map(([name, background]) => h('span', {}, h('i', { style: { background } }), name)))));
}

function hierarchy(v, cx) {
  const org = v['#t'] === 'orgChartField', columns = v['#t'] === 'hierarchyBrowserFieldColumns';
  const person = (user, current, i) => {
    const n = v.reportCounts?.[i];
    return { label: user, image: { user }, current, details: n != null && n + (v.showTotalCounts ? ' total' : ' direct') + (n === 1 ? ' report' : ' reports') };
  };
  const levels = org ? [...v.ancestors.map((u, i, all) => [person(u, i === all.length - 1, i)]), v.reports.map((u, i) => person(u, false, v.ancestors.length + i))] : v.levels;
  return wrap(v, cx, h('div', { class: 'hierarchy' + (columns ? ' across' : '') }, levels.map((nodes, level) =>
    nodes.length > 0 && h('div', { class: 'branch' }, nodes.map((n, index) => {
      const drill = org ? v.saveInto : v.pathSaveInto && (!columns || n.isDrillable !== false);
      const select = columns && v.selectionSaveInto && n.isSelectable !== false;
      const label = text(n.label), count = n.nextLevelCount ?? n.nextColumnCount;
      return h('div', { class: 'branch-node', 'aria-current': n.current && 'true' },
        select && h('button', { type: 'button', 'aria-label': 'Select ' + label, 'aria-pressed': String(same(v.selectionValue, n.id)), onclick: () => change(v, cx, { level, index, select: true }) }, icon('check')),
        h(drill ? 'button' : 'div', drill ? { type: 'button', onclick: () => change(v, cx, org ? n.label.id : { level, index }) } : {},
          n.image && image(n.image), h('span', {}, h('strong', {}, label), [n.description, n.details].map(t => t && h('small', {}, text(t))), count != null && h('small', {}, text(count)))),
        n.link && anchor(n.link, cx, text(n.link.label) || 'Open'));
    })))));
}

/** The document, folder, user and group browsers: a column for each open folder or group. */
const BROWSE = { folder: 'folder', document: 'file', group: 'users', user: 'user' };
function browser(v, cx) {
  const height = { SHORT: '12rem', TALL: '30rem' }[v.height] || '20rem';
  return wrap(v, cx, list(v.levels).length > 0 && h('div', { class: 'browse', style: { height }, role: 'group', 'aria-label': text(v.label) || null }, v.levels.map((nodes, level) =>
    h('ul', {}, nodes.length ? nodes.map((n, index) => {
      const on = n.selected || n.current, inside = [n.kind && icon(BROWSE[n.kind]), h('span', {}, text(n.label)), n.selected && icon('check'), n.kind !== 'user' && n.kind !== 'document' && n.kind && icon('chevron-right')];
      return h('li', {}, n.opens || n.picks ? h('button', { type: 'button', class: on ? 'on' : null, 'aria-pressed': n.picks ? String(!!n.selected) : null, 'aria-expanded': n.opens && n.kind !== 'user' ? String(!!n.current) : null, onclick: () => change(v, cx, { level, index }) }, inside)
        : h('span', { class: 'entry' + (on ? ' on' : '') }, inside));
    }) : h('li', { class: 'muted' }, 'Empty')))));
}

function kpiNumber(raw, format, percent = false) {
  const amount = plain(raw);
  if (typeof amount !== 'number') return text(raw);
  const currency = { DOLLAR: 'USD', EURO: 'EUR', POUND: 'GBP', YEN: 'JPY', SWISS_FRANC: 'CHF' }[format];
  if (currency) return amount.toLocaleString(undefined, { style: 'currency', currency });
  if (format && !['AUTO', 'DECIMAL', 'INTEGER'].includes(format)) return format;
  return amount.toLocaleString(undefined, { minimumFractionDigits: format === 'DECIMAL' ? 2 : 0, maximumFractionDigits: format === 'INTEGER' ? 0 : 2 }) + (percent ? '%' : '');
}
function kpi(v, cx) {
  const amount = plain(v.trendValue), style = v.primaryTextStyle;
  const label = v.primaryText && h('span', { style: { color: color(v.primaryTextColor), fontStyle: style === 'EMPHASIS' ? 'italic' : null, fontWeight: style === 'STRONG' ? 700 : 400 } }, text(v.primaryText));
  const badge = v.icon && h('span', { class: v.iconStyle === 'STAMP' ? 'kpi-stamp' : '', style: { color: color(v.iconColor) } }, icon(text(v.icon)));
  const value = h('span', { class: 'kpi', style: { color: color(v.primaryMeasureColor) } }, !label && badge, kpiNumber(v.primaryMeasure ?? v.value, text(v.primaryDisplay)));
  let change;
  if (amount != null) {
    const shown = kpiNumber(amount, text(v.trendFormat), v.trendPercent);
    const direction = v.trendColor === 'REVERSE' ? -amount : amount;
    const tint = color(v.trendColor) || color(direction > 0 ? 'POSITIVE' : direction < 0 ? 'NEGATIVE' : 'SECONDARY');
    const glyph = !v.trendIcon || v.trendIcon === 'AUTO' ? amount > 0 ? 'arrow-up' : amount < 0 ? 'arrow-down' : 'minus' : v.trendIcon;
    change = h('strong', { class: 'kpi-change', style: { color: tint } }, glyph !== 'NONE' && icon(glyph), shown);
  }
  const caption = v.secondaryText && h('span', { style: { color: color(v.secondaryTextColor) } }, text(v.secondaryText));
  const line = (...items) => items.some(Boolean) && h('div', { class: 'kpi-line' }, items);
  const body = v.template === 'STACKED' ? [line(label && badge, label), value, line(change, caption)]
    : v.template === 'ADJACENT' ? line(label && badge, value, h('div', {}, label, line(change, caption)))
    : [line(label && badge, label), line(value, change, caption)];
  return wrap(v, cx, h('div', { class: 'kpi-block', title: text(v.tooltip), style: { alignItems: align(v.align), fontSize: { SMALL: '.8rem', LARGE: '1.25rem' }[v.size] } }, body, v.accessibilityText && h('span', { class: 'sr' }, text(v.accessibilityText))));
}
// Inline the chart styles before rasterizing. An SVG loaded as an image
// doesn't inherit the page's stylesheet or its custom properties.
async function saveChart(svg, title, legend) {
  const copy = svg.cloneNode(true);
  const style = getComputedStyle(svg);
  const resolve = color => color.replace(/var\((--[a-z-]+)\)/g, (_, k) => style.getPropertyValue(k).trim() || '#394256');
  for (const el of copy.querySelectorAll('[fill], [stroke]')) {
    for (const attr of ['fill', 'stroke']) {
      if (el.hasAttribute(attr)) el.setAttribute(attr, resolve(el.getAttribute(attr)));
    }
  }
  for (const el of copy.querySelectorAll('text')) {
    el.style.font = '11px sans-serif';
    if (!el.style.fill) el.style.fill = '#394256';
  }
  for (const el of copy.querySelectorAll('.axis')) el.setAttribute('stroke', '#dce1e9');
  const image = new Image();
  copy.setAttribute('width', 1120);
  copy.setAttribute('height', 480);
  image.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(new XMLSerializer().serializeToString(copy));
  await image.decode();
  const canvas = h('canvas', { width: 1120, height: 560 + 34 * legend.length });
  const pen = canvas.getContext('2d');
  pen.fillStyle = 'white'; pen.fillRect(0, 0, canvas.width, canvas.height);
  pen.fillStyle = '#172234'; pen.font = 'bold 28px sans-serif'; pen.fillText(title, 20, 35, 1080);
  pen.drawImage(image, 0, 50);
  pen.font = '22px sans-serif';
  legend.forEach(([label, color], i) => {
    const y = 542 + 34 * i;
    pen.fillStyle = resolve(color); pen.fillRect(20, y, 20, 20);
    pen.fillStyle = '#172234'; pen.fillText(label, 52, y + 18, 1048);
  });
  const blob = await new Promise(resolve => canvas.toBlob(resolve));
  if (!blob) throw new Error('Could not save this chart as an image.');
  const href = URL.createObjectURL(blob);
  h('a', { href, download: (title || 'Chart') + '.png' }).click();
  setTimeout(() => URL.revokeObjectURL(href), 30000);
}

function chart(v, cx) {
  const series = visibleItems(v.series);
  if (!series.some(s => list(s.data).length)) return wrap(v, cx, h('p', { class: 'muted' }, 'No data to display'));
  const figure = h('figure', { class: 'chart' }), id = v['#id'];
  const signature = JSON.stringify(series.map(s => text(s.label))), last = cx.legends?.get(id);
  const hidden = last?.signature === signature ? last.hidden : new Set();
  const toggle = i => {
    if (!hidden.delete(i)) hidden.add(i);
    cx.legends?.set(id, { signature, hidden });
    draw();
    figure.querySelectorAll('figcaption button')[i].focus({ preventScroll: true });
  };
  const draw = () => fill(figure, chartContents(v, cx, series, hidden, toggle));
  draw();
  return wrap(v, cx, figure);
}

function chartContents(v, cx, source, hidden, toggle) {
  const kind = v['#t'].replace('ChartField', ''), num = x => +plain(x) || 0;
  const custom = list(v.colorScheme?.colors).map(color).filter(Boolean);
  const rainforest = kind === 'pie' && (!v.colorScheme || text(v.colorScheme).toUpperCase() === 'RAINFOREST');
  const palette = custom.length ? custom : rainforest ? RAINFOREST : SERIES;
  const cats = list(v.categories).map(text), hue = (c, i) => c || palette[i % palette.length];
  const W = 560, H = 240, L = 46, B = 34;
  const key = source.map((s, i) => [text(s.label) || 'Series ' + (i + 1), hue(color(s.color), i)]);
  const series = source.map((s, i) => ({ label: key[i][0], display: s.display, data: list(s.data).map(x => x == null || x === '' ? null : num(x)), color: key[i][1], links: list(s.links), index: i })).filter(s => !hidden.has(s.index));
  // A point with a link works like any other link, with the mouse or the keyboard
  const linked = series.some(s => list(s.links).some(Boolean));
  const point = (l, name, mark) => { if (!l) return mark; const go = () => anchor(l, cx, name).click(); return h('g', { class: 'point', role: 'link', tabindex: 0, 'aria-label': name, onclick: go, onkeydown: e => { if (e.key === 'Enter') { e.preventDefault(); go(); } } }, mark); };
  const percent = kind !== 'line' && v.stacking === 'PERCENT_TO_TOTAL';
  let g = [], pieRows;
  const labels = v.seriesLabelStyle || 'LEGEND';
  if (kind === 'pie') {
    const vals = series.map(s => Math.max(0, num(list(s.data)[0]))), sum = vals.reduce((a, b) => a + b, 0);
    const donut = text(v.style).toUpperCase() === 'DONUT';
    const display = (x, i) => v.showAsPercentage ? (sum ? 100 * x / sum : 0).toLocaleString(undefined, { maximumFractionDigits: 2 }) + '%' : series[i].display?.[0] != null ? kpiNumber(x, text(series[i].display[0])) : x.toLocaleString();
    pieRows = series.map((s, i) => [text(s.label), display(vals[i], i)]);
    pieRows.forEach((row, i) => { key[series[i].index][0] = row.join(': '); });
    let a = -Math.PI / 2;
    g = vals.map((x, i) => {
      if (!x) return null;
      const b = a + x / sum * 2 * Math.PI, mid = (a + b) / 2, large = x > sum / 2 ? 1 : 0;
      const p = (t, r) => `${120 + r * Math.cos(t)} ${120 + r * Math.sin(t)}`;
      const [name, fill] = key[series[i].index];
      // The inner arc runs backwards so the hole is transparent and has no click target.
      const inner = donut ? `L${p(b, 52)}A52 52 0 ${large} 0 ${p(a, 52)}` : 'L120 120';
      const mark = x === sum
        ? h('circle', { cx: 120, cy: 120, ...(donut ? { r: 76, fill: 'none', stroke: fill, 'stroke-width': 48 } : { r: 100, fill }) })
        : h('path', { d: `M${p(a, 100)}A100 100 0 ${large} 1 ${p(b, 100)}${inner}Z`, fill, stroke: 'var(--card)', 'stroke-width': 2 });
      if (v.showTooltips !== false) {
        const title = document.createElementNS(mark.namespaceURI, 'title');
        title.textContent = `${text(series[i].label)}\n${display(x, i)}`; mark.append(title);
      }
      a = b;
      const radius = donut ? 76 : 62;
      const caption = [labels === 'ON_CHART' && text(series[i].label), v.showDataLabels && display(x, i)].filter(Boolean).join(' ');
      const label = caption && h('text', { x: 120 + radius * Math.cos(mid), y: 120 + radius * Math.sin(mid), 'text-anchor': 'middle', 'dominant-baseline': 'middle', style: { fill: on(fill), pointerEvents: 'none' } }, caption);
      return point(list(series[i].links)[0], name, [mark, label]);
    });
  } else {
    const stacked = percent || kind !== 'line' && (v.stacking ?? (kind === 'area' ? 'NORMAL' : 'NONE')) === 'NORMAL', bar = kind === 'bar';
    const n = Math.max(1, cats.length, ...series.map(s => s.data.length)), slots = stacked ? 1 : series.length;
    const totals = Array(n).fill(0), positive = Array(n).fill(0), negative = Array(n).fill(0);
    if (percent) for (const s of series) s.data.forEach((d, i) => { totals[i] += Math.abs(d); });
    let min = 0, max = 0;
    for (const s of series) {
      s.points = s.data.map((d, i) => {
        if (d == null) return null;
        const value = percent ? 100 * (d / (totals[i] || 1)) : d;
        const stack = d < 0 ? negative : positive, base = stacked ? stack[i] : 0, end = base + value;
        stack[i] = end;
        min = Math.min(min, end); max = Math.max(max, end);
        return { i, base, end, value };
      });
    }
    const target = max / 5 - min / 5 || .2, unit = 10 ** Math.floor(Math.log10(target));
    const step = num(v.tickStep) || Math.max(v.allowDecimalAxisLabels ? 0 : 1, [1, 2, 5, 10].map(m => m * unit).find(m => m >= target) || 1);
    const lo = Math.floor(min / step + 1e-10), hi = Math.ceil(max / step - 1e-10) || (lo ? 0 : 1);
    const at = d => (bar ? left : H - B) + (bar ? 1 : -1) * span * (d / step - lo) / (hi - lo);
    const center = i => (bar ? 8 : left) + (i + .5) * band;
    const numbers = new Intl.NumberFormat(undefined, { maximumSignificantDigits: 5 });
    const fmt = x => numbers.format(x) + (percent ? '%' : '');
    const tick = x => Math.abs(x) >= 10000 ? x.toLocaleString(undefined, { notation: 'compact' }) : fmt(x);
    const axis = t => !percent && v.tickDisplay?.[t - lo] != null ? kpiNumber(t * step, text(v.tickDisplay[t - lo])) : tick(t * step);
    const left = bar ? 130 : v.tickDisplay ? 100 : Math.max(L, ...[lo, hi].map(t => 12 + 9 * axis(t).length)), span = bar ? W - left - 16 : H - B - 8, band = (bar ? H - B - 8 : W - left - 8) / n;
    if (v.yAxisStyle !== 'NONE') for (let t = lo; t <= hi; t++) {
      const a = at(t * step);
      if (v.yAxisStyle !== 'MINIMAL' || !t) g.push(h('line', { class: 'axis', ...(bar ? { x1: a, x2: a, y1: 8, y2: H - B } : { x1: left, x2: W - 8, y1: a, y2: a }) }));
      g.push(h('text', bar ? { x: a, y: H - 8, 'text-anchor': 'middle' } : { x: left - 6, y: a + 4, 'text-anchor': 'end' }, axis(t)));
    }
    // Every category remains in the data table and tooltips even when the
    // axis is too crowded to label each one.
    const stride = band < 16 ? Math.ceil((bar ? 16 : 42) / band) : 1;
    if (v.xAxisStyle !== 'NONE') cats.forEach((c, i) => {
      if (i % stride) return;
      const len = bar ? 18 : Math.max(2, Math.floor(stride * band / 7));
      g.push(h('text', bar ? { x: left - 8, y: center(i) + 4, 'text-anchor': 'end' } : { x: center(i), y: H - 8, 'text-anchor': 'middle' }, c.length > len ? c.slice(0, len - 1) + '…' : c));
    });
    series.forEach((s, j) => {
      const fill = hue(s.color, j), width = Math.min(46, band * .72 / slots);
      if (kind === 'line' || kind === 'area') {
        const runs = [[]];
        for (const p of s.points) {
          if (p) runs.at(-1).push(p);
          else if (!v.connectNulls && runs.at(-1).length) runs.push([]);
        }
        for (const run of runs.filter(r => r.length > 1)) {
          const edge = run.map(p => `${center(p.i)},${at(p.end)}`);
          if (kind === 'area') g.push(h('path', { d: 'M' + edge.concat([...run].reverse().map(p => `${center(p.i)},${at(p.base)}`)).join('L') + 'Z', fill, opacity: .28 }));
          g.push(h('polyline', { points: edge.join(' '), fill: 'none', stroke: fill, 'stroke-width': 2.5 }));
        }
      }
      for (const p of s.points.filter(Boolean)) {
        const { i, base, end, value } = p, offset = center(i) + ((stacked ? 0 : j) - slots / 2) * width;
        const start = Math.min(at(base), at(end)), size = Math.abs(at(base) - at(end));
        const mark = bar ? h('rect', { x: start, y: offset, width: size, height: width, fill })
          : kind === 'column' ? h('rect', { x: offset, y: start, width, height: size, fill })
          : h('circle', { cx: center(i), cy: at(end), r: 3.5, fill });
        p.display = !percent && s.display?.[i] != null ? kpiNumber(value, text(s.display[i])) : fmt(value);
        const name = `${s.label}, ${cats[i] ?? i + 1}: ${p.display}`;
        let caption;
        if (v.showDataLabels) {
          const x = bar ? (at(base) + at(end)) / 2 : kind === 'column' ? offset + width / 2 : center(i);
          const y = bar ? offset + width / 2 + 4 : Math.max(13, at(end) - 6);
          caption = h('text', { x, y, 'text-anchor': 'middle', style: { pointerEvents: 'none', fill: bar ? on(fill) : null } }, p.display);
        }
        if (v.showTooltips !== false) {
          const title = document.createElementNS(mark.namespaceURI, 'title');
          title.textContent = name; mark.append(title);
        }
        g.push(point(s.links[i], name, mark));
        if (caption) g.push(caption);
      }
    });
  }
  const rows = kind === 'pie' ? pieRows : series.flatMap(s => s.points.map((p, i) => [s.label, cats[i] ?? i + 1, p?.display ?? 'no data']));
  const shown = key.filter((_, i) => !hidden.has(i));
  const says = kind === 'pie' ? shown.map(k => k[0]).join('; ') : series.map(s => `${s.label}: ${s.points.map((p, i) => `${cats[i] ?? i + 1} ${p?.display ?? 'no data'}`).join(', ')}`).join('; ');
  const table = h('table', { class: 'sr', 'aria-label': text(v.label) || 'Chart values' },
    h('thead', {}, h('tr', {}, (kind === 'pie' ? ['Slice', 'Value'] : ['Series', 'Category', 'Value']).map(t => h('th', { scope: 'col' }, t)))),
    h('tbody', {}, rows.map(row => h('tr', {}, row.map(t => h('td', {}, t))))));
  const svg = h('svg', { viewBox: kind === 'pie' ? '0 0 240 240' : `0 0 ${W} ${H}`, class: kind, role: linked ? 'group' : 'img', 'aria-label': says || 'All series hidden' }, g.flat(9).filter(Boolean));
  const legend = kind === 'pie' ? labels === 'LEGEND' : v.showLegend !== false && (key.length > 1 || v.showLegend);
  const caption = legend && h('figcaption', {}, key.map(([label, background], i) => {
    const mark = h('i', { style: { background } });
    return v.allowLegendFiltering === false ? h('span', {}, mark, label)
      : h('button', { type: 'button', class: 'linkish', 'aria-pressed': String(!hidden.has(i)), onclick: () => toggle(i) }, mark, label);
  }));
  const save = v.allowImageDownload && h('button', { type: 'button', class: 'btn small', disabled: !shown.length, onclick: act(() => saveChart(svg, text(v.label), legend ? shown : [])) }, 'Download PNG');
  return [svg, caption, table, !shown.length && h('p', { role: 'status' }, 'All series hidden. Select a legend item to show it.'), save];
}
function tabs(v, cx) {
  const t = visibleItems(v.tabs), key = v['#id'], name = uid();
  const ids = t.every(x => x.id != null && x.id !== ''), value = i => ids ? t[i].id : i + 1;
  // An unbound selection survives redraws until the expression supplies a different value.
  const local = cx.tabs.get(key);
  const selected = local && same(local.initial, v.selectedTab) ? local.value : v.selectedTab;
  if (local && !same(local.initial, v.selectedTab)) cx.tabs.delete(key);
  const cur = Math.max(0, t.findIndex((_, i) => same(value(i), selected)));
  const select = (i, focus) => {
    if (i === cur) return;
    const next = value(i);
    if (v.selectedTab == null || !v.selectedTabSaveInto) cx.tabs.set(key, { initial: v.selectedTab, value: next });
    const saved = v.selectedTabSaveInto ? cx.send(key, { value: next }) : cx.redraw();
    if (focus) Promise.resolve(saved).then(() => focus.querySelectorAll('[role=tab][aria-selected=true]').forEach(b => { if (b.dataset.tab === key) b.focus(); }));
  };
  return h('div', { class: 'tabs' }, h('div', { role: 'tablist' }, t.map((x, i) => h('button', {
    type: 'button', role: 'tab', id: name + i, data: { tab: key }, 'aria-selected': String(i === cur), tabindex: i === cur ? 0 : -1,
    onclick: () => select(i), onkeydown: e => {
      const d = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
      if (d) { e.preventDefault(); select((i + d + t.length) % t.length, e.currentTarget.ownerDocument); }
    }
  }, x.icon && icon(text(x.icon)), text(x.label)))), h('div', { role: 'tabpanel', 'aria-labelledby': name + cur }, kids(t[cur]?.contents, cx)));
}
// The components of one wizard step, for checking it before moving on
const walk = (x, f) => { if (Array.isArray(x)) x.forEach(y => walk(y, f)); else if (x && typeof x === 'object') { if (x['#id']) f(x); for (const [k, y] of Object.entries(x)) if (k !== 'validations' && typeof y === 'object') walk(y, f); } };
const blank = x => x == null || x === '' || (Array.isArray(x) && !x.length);
const LABEL = { EXTRA_SMALL: '.85rem', SMALL: '.95rem', STANDARD: '1rem', MEDIUM: '1.15rem', MEDIUM_PLUS: '1.3rem', LARGE: '1.5rem', LARGE_PLUS: '1.8rem', EXTRA_LARGE: '2.2rem' };
const WEIGHT = { LIGHT: 300, REGULAR: 400, SEMI_BOLD: 600, BOLD: 700 }, THICK = { THIN: '1px', MEDIUM: '2px', THICK: '4px' };
function section(v, cx) {
  const fold = v.isCollapsible, rule = text(v.divider).toUpperCase(), tag = /^H[1-6]$/.test(v.labelHeadingTag) ? v.labelHeadingTag.toLowerCase() : 'h2';
  const label = [v.labelIcon && icon(text(v.labelIcon), text(v.iconAltText)), text(v.label)], style = { color: color(v.labelColor), fontSize: LABEL[v.labelSize], borderBottom: rule ? 'none' : null, fontWeight: WEIGHT[v.labelFontWeight] };
  const line = `${THICK[v.dividerWeight] || '1px'} solid ${v.dividerColor && !['SECONDARY', 'STANDARD'].includes(v.dividerColor) && color(v.dividerColor) || 'var(--line)'}`, issues = notices(v, cx);
  // A folded section would hide the reason a form can't be submitted
  return h(fold ? 'details' : 'section', { class: 'section', open: fold && (!v.isInitiallyCollapsed || issues.length > 0), style: { borderTop: rule === 'ABOVE' ? line : null, paddingTop: rule === 'ABOVE' ? '12px' : null, borderBottom: rule === 'BELOW' ? line : null, paddingBottom: rule === 'BELOW' ? '12px' : null } },
    v.label && h(fold ? 'summary' : tag, { class: 'section-title', style }, fold && v.labelHeadingTag ? h('span', { role: 'heading', 'aria-level': tag.slice(1) }, label) : label), kids(v.contents, cx), issues);
}
function wizard(v, cx) {
  const st = visibleItems(v.steps), key = v['#id'];
  // After a submit, problems on another step bring the person back to it
  const errs = Object.keys(cx.errors || {}), on = s => { let hit = false; walk(s?.contents, x => { if (errs.includes(x['#id'])) hit = true; }); return hit; };
  if (errs.length && !on(st[cx.tabs.get(key) ?? 0])) { const i = st.findIndex(on); if (i >= 0) cx.tabs.set(key, i); }
  const cur = Math.min(cx.tabs.get(key) ?? 0, st.length - 1), to = i => () => { cx.tabs.set(key, i); cx.redraw(key); };
  const next = () => {
    if (cx.blocked?.({ validate: true })) return;
    // Validation messages show once a field is tried; required ones are added here
    const need = {}; let stop = false;
    walk(st[cur]?.contents, x => { if (text(x.validationGroup).trim()) return; const id = x['#id']; cx.tried?.add(id); const late = list(x.validations).filter(waits).map(says).find(Boolean); if (late) need[id] = late; if (list(x.validations).some(says)) stop = true; else if (x.required && !x.readOnly && !x.disabled && blank(x.value)) { need[id] = text(x.requiredMessage) || `${text(x.label) || 'This field'} is required`; stop = true; } });
    if (stop) { cx.errors = Object.assign(cx.errors || {}, need); cx.redraw(); requestAnimationFrame(() => document.querySelector('[aria-invalid]')?.focus?.()); return; }
    to(cur + 1)();
  };
  const steps = v.style !== 'MINIMAL' && h('ol', { class: 'steps' }, st.map((s, i) => h('li', { class: i < cur ? 'done' : '', 'aria-current': i === cur ? 'step' : null }, text(s.label))));
  const heading = v.showStepHeadings !== false && text(st[cur]?.label) && h('h2', { class: 'step-title' }, text(st[cur].label));
  return form(v, cx, steps, heading, kids(st[cur]?.contents, cx), h('div', { class: 'buttons' }, h('div', {}, cur > 0 && h('button', { type: 'button', class: 'btn', onclick: to(cur - 1) }, 'Back'), kids(v.secondaryButtons, cx)), h('div', {}, cur < st.length - 1 ? h('button', { type: 'button', class: 'btn primary', disabled: st[cur]?.disableNextButton, onclick: next }, 'Next') : kids(v.primaryButtons, cx))));
}
const WIDTH = { AUTO: null, EXTRA_NARROW: 1, NARROW: 2, NARROW_PLUS: 2.5, MEDIUM: 3, MEDIUM_PLUS: 4, WIDE: 5, WIDE_PLUS: 6, MINIMIZE: 0 };
function milestones(v, cx) {
  const a = Number(plain(v.active)), links = list(v.links);
  return wrap(v, cx, h('ol', { class: 'steps milestones', 'data-orientation': v.orientation, 'data-style': v.stepStyle,
    style: { '--step-color': color(v.color) } }, list(v.steps).map((s, i) => {
    const link = links[i];
    return h('li', { class: i + 1 < a || a === -1 ? 'done' : '', 'aria-current': i + 1 === a ? 'step' : null },
      link && link.showWhen !== false ? anchor(link, cx, text(s)) : text(s));
  })));
}
const progress = (v, cx) => { const p = Math.max(0, Math.min(100, +plain(v.percentage) || 0)); return wrap(v, cx, h('div', { class: v.style === 'THICK' ? 'bar thick' : 'bar' }, h('div', { role: 'progressbar', 'aria-valuenow': p, 'aria-valuemin': 0, 'aria-valuemax': 100, 'aria-label': text(v.label) || 'Progress' }, h('i', { style: { width: p + '%', background: color(v.color) } })), v.showPercentage !== false && h('span', {}, Math.round(p) + '%'))); };
// Layout measurements are CSS pixels. Relative columns share what's left after fixed ones.
const SPACE = { NONE: '0px', EVEN_LESS: '4px', LESS: '8px', STANDARD: '16px', MORE: '24px', EVEN_MORE: '32px' };
const GAP = { NONE: '0px', DENSE: '8px', STANDARD: '16px', SPARSE: '24px' };
const RADIUS = { SQUARED: '0', SEMI_ROUNDED: '6px', ROUNDED: '16px' };
const HEIGHT = { SHORT_PLUS: '200px', MEDIUM_PLUS: '280px', TALL_PLUS: '400px', EXTRA_SHORT: '80px', SHORT: '160px', MEDIUM: '240px', TALL: '320px', EXTRA_TALL: '480px' };
const FIXED = { EXTRA_NARROW: 100, NARROW: 160, NARROW_PLUS: 200, MEDIUM: 240, MEDIUM_PLUS: 300, WIDE: 360, WIDE_PLUS: 420, EXTRA_WIDE: 480 };
const align = a => ({ END: 'flex-end', RIGHT: 'flex-end', CENTER: 'center', START: 'flex-start', LEFT: 'flex-start' })[a];
const visibleItems = v => list(v).filter(x => x != null && x.showWhen !== false);
function width(w) {
  if (w === 'MINIMIZE') return { flex: '0 0 auto' };
  if (FIXED[w]) return { flex: '0 1 ' + FIXED[w] + 'px' };
  return { flex: (/^(10|[1-9])X$/.test(w) ? parseInt(w, 10) : 1) + ' 1 0px' };
}
function columns(v, cx) {
  const side = v['#t'] === 'sideBySideLayout';
  const stack = list(v.stackWhen ?? (side ? 'NEVER' : 'PHONE')).filter(x => /^[A-Z_]+$/.test(x)).map(x => ' stack-' + x).join('');
  return h('div', { class: (side ? 'sbs' : 'cols responsive') + stack + (v.showDividers ? ' divided' : ''),
    style: { gap: GAP[v.spacing ?? (side ? 'STANDARD' : '')], alignItems: { TOP: 'flex-start', MIDDLE: 'center', BOTTOM: 'flex-end' }[v.alignVertical] } }, kids(side ? v.items : v.columns, cx));
}
const SURFACES = {
  NONE: 'var(--card)', STANDARD: 'var(--soft)', TRANSPARENT: 'transparent', WHITE: '#ffffff',
  CHARCOAL_SCHEME: '#30333a', NAVY_SCHEME: '#102e53', PLUM_SCHEME: '#482948',
};
function surface(name) {
  const k = String(name || '').toUpperCase(), bg = SURFACES[k] || color(k);
  if (!bg || bg === 'transparent') return { backgroundColor: bg };
  const ink = bg.startsWith('#') ? on(bg) : k === 'ACCENT' ? 'var(--accent-ink)' : ['NONE', 'STANDARD'].includes(k) ? 'var(--ink)' : '#fff';
  return { backgroundColor: bg, color: ink };
}
function card(v, cx) {
  const edge = { TOP: 'borderTop', BOTTOM: 'borderBottom', START: 'borderInlineStart', END: 'borderInlineEnd' }[v.decorativeBarPosition];
  const style = { ...surface(v.style || 'NONE'), padding: SPACE[v.padding ?? 'LESS'], borderRadius: RADIUS[v.shape || 'SQUARED'],
    border: v.showBorder === false ? 'none' : null, borderColor: v.borderColor === 'STANDARD' ? null : color(v.borderColor), borderWidth: v.showBorder === false ? null : THICK[v.borderWeight], height: HEIGHT[v.height], overflow: HEIGHT[v.height] && 'auto' };
  if (edge) style[edge] = '5px solid ' + (color(v.decorativeBarColor) || 'var(--accent)');
  const e = h('div', { title: text(v.tooltip) || null, class: 'card-l' + (v.link ? ' click' : '') + (v.showShadow ? ' shadow' : ''), style }, kids(v.contents, cx));
  if (v.link) { const a = anchor(v.link, cx, text(v.link.label || v.accessibilityText || v.tooltip) || 'Open'); a.classList.add('cover'); e.append(a); }
  return e;
}
function stamp(v, cx) {
  const size = { EXTRA_TINY: 18, TINY: 24, EXTRA_SMALL: 32, SMALL: 40, MEDIUM: 56, LARGE: 80, EXTRA_LARGE: 112 }[v.size] || 56;
  const style = { ...surface(v.backgroundColor || 'ACCENT'), width: size + 'px', height: size + 'px', fontSize: size * (v.icon ? .46 : .35) + 'px',
    borderRadius: RADIUS[v.shape], border: v.borderColor && '1px solid ' + color(v.borderColor) };
  if (color(v.contentColor)) style.color = color(v.contentColor);
  const e = h('span', { class: 'stamp', style, title: text(v.tooltip || v.caption) || null }, v.icon ? icon(text(v.icon), text(v.altText || v.text || v.icon)) : text(v.text));
  return wrap(v, cx, h('div', { style: { display: 'flex', justifyContent: align(v.align || 'CENTER') } }, v.link ? anchor(v.link, cx, e) : e));
}

const IMAGE_SIZE = { ICON_SMALL: 16, ICON: 24, ICON_PLUS: 32, TINY: 40, EXTRA_SMALL: 64, SMALL: 100, SMALL_PLUS: 150, MEDIUM: 200, MEDIUM_PLUS: 250, LARGE: 300, LARGE_PLUS: 400, EXTRA_LARGE: 500 };
// System icon references in document images have no file to fetch.
function systemIcon(x) {
  const ref = x?.document ?? x;
  return ['iconIndicator', 'iconNewsEvent'].includes(ref?.['#t']) ? ref : null;
}
const SYSTEM_ICONS = {
  ADD: 'plus-circle', REMOVE: 'minus-circle', PREVIEW: 'eye', DOC_GENERIC: 'file', FACE_HAPPY: 'smile', FACE_INDIFFERENT: 'meh', FACE_SAD: 'frown',
  STATUS_OK: 'check-circle', STATUS_WARN: 'warning', STATUS_ERROR: 'times-circle', STATUS_NOTDONE: 'circle',
  PRIORITY_HIGH: 'arrow-up', PRIORITY_LOW: 'arrow-down', WAIT_CLOCK: 'clock', PROGRESS_RUNNING: 'play', PROGRESS_PAUSED: 'pause', PROGRESS_STOPPED: 'stop',
  TREND_UP_GOOD: 'arrow-up', TREND_UP_BAD: 'arrow-up', TREND_DOWN_GOOD: 'arrow-down', TREND_DOWN_BAD: 'arrow-down', TREND_FLAT: 'arrow-right',
  MOVE_LEFT: 'arrow-left', MOVE_RIGHT: 'arrow-right', MOVE_UP: 'arrow-up', MOVE_DOWN: 'arrow-down',
  ADD_PERSON: 'user-plus', PERSON: 'user', PEOPLE_2: 'users', PEOPLE_3: 'users', PEOPLE_4: 'users', ATTACHMENT: 'paperclip', CURRENCY_DOLLAR: 'dollar',
  CLIPBOARD: 'plan', COMPOSE: 'pencil', CONVERSATION: 'comment', DELETE: 'trash', DOCUMENT: 'file', EXIT: 'sign-out', PROCESS: 'flow',
  FILE_DOC: 'file-word', FILE_DOCX: 'file-word', FILE_XLS: 'file-excel', FILE_XLSX: 'file-excel', FILE_PPT: 'file-powerpoint', FILE_PPTX: 'file-powerpoint',
};
function systemImage(ref, alt, height) {
  const key = text(ref.icon).toUpperCase(), name = key.replace(/_DISABLED$/, '');
  const palette = { BLUE: 'var(--info)', ORANGE: '#b75008', GREEN: 'var(--good)', PURPLE: '#76448a', GREY: 'var(--muted)', RED: 'var(--bad)' };
  const tone = ref['#t'] === 'iconNewsEvent' ? palette[ref.color] || palette.BLUE
    : key.endsWith('_DISABLED') ? palette.GREY : ['STATUS_OK', 'TREND_UP_GOOD', 'TREND_DOWN_GOOD'].includes(key) ? palette.GREEN
    : ['STATUS_ERROR', 'PRIORITY_HIGH', 'TREND_UP_BAD', 'TREND_DOWN_BAD'].includes(key) ? palette.RED : key === 'STATUS_WARN' ? palette.ORANGE : null;
  const label = alt || key.replaceAll('_', ' ').toLowerCase();
  const ball = /^HARVEY_(0|25|50|75|100)$/.exec(key);
  const size = height || '24px', style = { width: size, height: size, maxWidth: '100%', color: tone };
  if (ball) return h('span', { role: 'img', 'aria-label': label, style: { ...style, display: 'inline-block', borderRadius: '50%', border: '2px solid', background: 'conic-gradient(currentColor ' + ball[1] + '%, transparent 0)' } });
  const svg = icon(SYSTEM_ICONS[name] || name.replaceAll('_', '-'), label);
  Object.assign(svg.style, style);
  return svg;
}
function imageSource(x) {
  if (!x) return null;
  if (systemIcon(x)) return null;
  if (x['#t'] === 'documentImage' || x.$obj === 'document' || x.document) {
    const id = x.document?.id ?? x.document ?? x.id;
    if (Number.isSafeInteger(id)) return '/papillon/suite/api/record-images/' + id;
    return id == null ? null : '/papillon/suite/api/documents/' + encodeURIComponent(id);
  }
  // Self-contained raster art also works on anonymous portals and offline.
  const source = text(x.source);
  if (/^data:image\/(?:png|jpeg|webp|gif);base64,[A-Za-z0-9+/]+=*$/.test(source)) return source;
  const url = x.source && SAFE(source);
  return url && /^https?:/i.test(url) ? url : null;
}
function image(x, options = {}) {
  const src = imageSource(x), size = options.size ?? x.size, avatar = options.style === 'AVATAR';
  const height = options.inline ? ({ SMALL: '.9em', STANDARD: '1.15em', MEDIUM: '1.5em', MEDIUM_PLUS: '2em', LARGE: '2.5em', LARGE_PLUS: '3em', EXTRA_LARGE: '4em' }[size] || '1.15em')
    : IMAGE_SIZE[size] ? IMAGE_SIZE[size] + 'px' : null;
  const ref = systemIcon(x);
  if (ref) return systemImage(ref, text(options.altText || x.altText || x.caption), height);
  const style = { height, width: avatar || x.user ? height : size === 'FIT' ? '100%' : null, maxWidth: '100%',
    borderRadius: avatar ? '50%' : null, objectFit: avatar ? 'cover' : 'contain', verticalAlign: 'middle' };
  if (x.user) return h('span', { class: 'avatar', style: { ...style, ...surface(x.backgroundColor || 'SECONDARY') },
    role: 'img', 'aria-label': text(x.altText || x.user), title: text(x.caption || x.user) }, text(x.user).slice(0, 1).toUpperCase());
  const title = text(options.caption || x.caption);
  return src && h('img', { src, style, alt: text(options.altText || x.altText) || title, title: title || null });
}
function picture(x, cx, options = {}) {
  if (!x) return null;
  const img = image(x, options), link = options.link || x.link;
  return img && link ? anchor(link, cx, img) : img;
}
function images(v, cx) {
  const items = visibleItems(v.images), gallery = v.isThumbnail || v.isGallery || v.style === 'GALLERY';
  const open = i => {
    const body = h('div', { style: { textAlign: 'center' } });
    const move = delta => {
      i = (i + delta + items.length) % items.length;
      const item = items[i], img = image(item, { size: 'FIT' });
      if (img) img.style.maxHeight = '60vh';
      fill(body, img, h('p', { 'aria-live': 'polite' }, (i + 1) + ' / ' + items.length + '  ' + text(item.caption || item.altText)));
    };
    move(0);
    const d = dialog(text(v.label) || 'Gallery', body, items.length > 1 ? [['Previous', () => { move(-1); return false; }], ['Next', () => { move(1); return false; }]] : [], 'big');
    d.el.onkeydown = e => { if (e.key === 'ArrowLeft') move(-1); if (e.key === 'ArrowRight') move(1); };
  };
  return wrap(v, cx, h('div', { class: v.size === 'GALLERY' ? 'imgs image-gallery' : 'imgs', style: { justifyContent: align(v.align) } }, items.map((x, i) => {
    const img = picture(x, cx, { size: v.size === 'GALLERY' ? 'FIT' : v.size || x.size || 'MEDIUM', style: v.style });
    const tile = gallery && !x.link ? h('button', { type: 'button', class: 'linkish', 'aria-label': text(x.altText || x.caption) || 'Image ' + (i + 1), onclick: () => open(i) }, img) : img;
    return v.showCaption && x.caption ? h('div', {}, tile, h('div', { class: 'muted' }, text(x.caption))) : tile;
  })));
}
function video(x, size) {
  const src = (x.source || x.url) && SAFE(text(x.source || x.url));
  if (!src || !/^https:/i.test(src)) return h('span', { class: 'muted' }, 'Choose an HTTPS video');
  const style = { width: '100%', maxWidth: ({ SMALL: '320px', MEDIUM: '480px', LARGE: '720px' })[size], aspectRatio: '16/9', border: '0' };
  const title = text(x.altText || x.caption) || 'Video';
  const u = new URL(src), yt = /^(www\.)?(youtube\.com|youtu\.be|youtube-nocookie\.com)$/.test(u.hostname);
  const id = yt && (u.searchParams.get('v') || u.pathname.split('/').pop());
  const embed = id && /^[\w-]{11}$/.test(id) ? 'https://www.youtube-nocookie.com/embed/' + id
    : /^(www\.|player\.)?vimeo\.com$/.test(u.hostname) && /^\/(video\/)?\d+$/.test(u.pathname) ? 'https://player.vimeo.com/video/' + u.pathname.split('/').pop() : null;
  return h('div', { style: { width: style.maxWidth || '100%', maxWidth: '100%' } },
    embed ? h('iframe', { src: embed, title, style, loading: 'lazy', allowfullscreen: true, referrerpolicy: 'strict-origin' })
      : h('video', { src, controls: true, playsinline: true, preload: 'none', style, 'aria-label': title }),
    x.caption && h('div', { class: 'muted' }, text(x.caption)));
}
/** The first rows of a spreadsheet, with a button for each of its sheets. */
function sheetPreview(id, file, height, disabled) {
  const box = h('div', { class: 'sheet-preview', inert: disabled }, 'Loading preview…');
  let last = 0;
  const show = (tab, focus) => {
    const mine = ++last;
    return api('GET', 'documents/' + encodeURIComponent(id) + '?preview=sheet&tab=' + tab).then(p => {
      if (mine !== last) return;
      if (p.note) return fill(box, h('span', { class: 'muted' }, p.note));
      const cut = [p.more && `the first ${p.rows.length} rows` + (p.total ? ` of ${p.total.toLocaleString()}` : ''), p.wide && `the first ${p.rows[0].length} columns`].filter(Boolean).join(' and ');
      fill(box, p.warning && h('div', { class: 'muted' }, p.warning), p.sheets.length > 1 && h('div', { class: 'sheet-tabs', role: 'group', 'aria-label': 'Sheets' }, p.sheets.map((name, i) =>
        h('button', { type: 'button', class: 'btn small', 'aria-pressed': String(i === p.tab), onclick: () => show(i, true) }, name))),
      p.rows.length ? h('div', { class: 'scroll', role: 'region', tabindex: 0, 'aria-label': (p.sheets[p.tab] || file) + ' preview', style: { maxHeight: height, overflow: 'auto' } },
        h('table', { class: 'table' }, h('tbody', {}, p.rows.map(r => h('tr', {}, r.map(c => h('td', {}, c)))))))
        : h('span', { class: 'muted' }, 'This sheet is empty'),
      cut && h('div', { class: 'muted' }, `Shows ${cut}. Download the file to see everything.`));
      if (focus) box.querySelector('[aria-pressed=true]')?.focus();
    }).catch(e => { if (mine === last) fill(box, h('span', { class: 'muted' }, e.message)); });
  };
  show(0);
  return box;
}
/** Document text is always a child of a locally chosen element. */
function wordBlocks(blocks) {
  const out = [];
  let list, kind;
  for (const block of blocks) {
    if (!block.list) list = null;
    if (block.page) out.push(h('hr', { 'aria-label': 'Page break' }));
    else if (block.rows) out.push(h('div', { class: 'scroll', tabindex: 0 },
      h('table', { class: 'table' }, h('tbody', {}, block.rows.map(row =>
        h('tr', {}, row.map(cell => h('td', {}, wordBlocks(cell)))))))));
    else {
      const runs = block.runs.map(run => {
        const text = run.italic ? h('em', {}, run.text) : run.text;
        return run.bold ? h('strong', {}, text) : text;
      });
      if (block.list) {
        if (!list || kind !== block.list) {
          kind = block.list;
          list = h(kind === 'bullet' ? 'ul' : 'ol', {});
          out.push(list);
        }
        list.append(h('li', {}, runs));
      } else out.push(h(['p', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6'][block.heading] || 'p', {}, runs));
    }
  }
  return out;
}
function slideCard(slide) {
  const body = [];
  let bullets;
  for (const p of slide.paragraphs) {
    if (p.bullet) {
      if (!bullets) { bullets = h('ul', {}); body.push(bullets); }
      bullets.append(h('li', { 'aria-level': p.level + 1, style: { marginInlineStart: p.level + 'em' } }, p.text));
    } else { bullets = null; body.push(h('p', {}, p.text)); }
  }
  return h('article', { class: 'slide-card' },
    h('h3', {}, h('span', { class: 'muted' }, 'Slide ' + slide.number), slide.title),
    body, !body.length && !slide.title && h('p', { class: 'muted' }, 'No slide text.'));
}
function officePreview(id, file, height, disabled, preview) {
  const box = h('div', { class: preview === 'word' ? 'word-preview' : 'slide-preview', inert: disabled, role: 'region', tabindex: 0,
    'aria-label': file + ' preview', style: { maxHeight: height } }, 'Loading preview…');
  api('GET', 'documents/' + encodeURIComponent(id) + '?preview=' + preview).then(p => {
    if (p.note) return fill(box, h('span', { class: 'muted' }, p.note));
    if (preview === 'slides') {
      fill(box, h('div', { class: 'muted' }, (p.more ? 'Preview shortened. ' : '') +
        'Text only. Hidden slides and speaker notes are omitted. Download the file to see everything.'),
        p.slides.length ? p.slides.map(slideCard) : 'No visible slides in this preview.');
    } else {
      fill(box, p.header && h('div', { class: 'word-header' }, p.header),
        wordBlocks(p.blocks), h('div', { class: 'muted' },
          (p.more ? 'Preview shortened. ' : '') + 'Pictures and page layout are omitted. Download the file to see everything.'));
    }
  }).catch(e => fill(box, h('span', { class: 'muted' }, e.message)));
  return box;
}
function viewer(v, cx) {
  const id = v.document?.id ?? v.document;
  if (!id) return wrap(v, cx, h('span', { class: 'muted' }, 'Choose a document'));
  const url = '/papillon/suite/api/documents/' + encodeURIComponent(id);
  const card = h('div', { class: 'document-card', 'aria-live': 'polite' }, 'Loading document…');
  api('GET', 'documents/' + encodeURIComponent(id) + '?preview=card').then(({ name, ext, size }) => {
    const kind = ext.toLowerCase(), file = ext ? name + '.' + ext : name;
    const office = ['odt', 'odp'].includes(kind);
    const sheet = ['xlsx', 'xls', 'csv', 'tsv'].includes(kind);
    const inline = office || ['pdf', 'png', 'jpg', 'jpeg', 'gif', 'webp', 'ico', 'txt', 'md', 'json', 'log'].includes(kind);
    const page = Number(plain(v.initialPageDisplay)), phrase = text(v.highlightedText).trim();
    const options = [];
    if (Number.isSafeInteger(page) && page > 0) options.push('page=' + page);
    if (phrase) options.push('search=' + encodeURIComponent(phrase));
    const fragment = kind === 'pdf' && options.length ? '#' + options.join('&') : '';
    const symbol = { doc: 'file-word', docx: 'file-word', xls: 'file-excel', xlsx: 'file-excel', csv: 'file-excel', ppt: 'file-powerpoint', pptx: 'file-powerpoint', pdf: 'file-pdf' }[kind] || 'file';
    fill(card, h('div', {}, icon(symbol), ' ', h('strong', {}, file), h('span', { class: 'muted' }, ' · ' + size.toLocaleString() + ' bytes')),
      office && h('div', { class: 'muted' }, 'Text preview'),
      inline && h('iframe', { src: url + '?preview=1' + fragment, inert: v.disabled, title: text(v.altText || v.label) || file,
        style: { width: '100%', border: '0', height: HEIGHT[v.height] || '420px' } }),
      ['docx', 'pptx'].includes(kind) && officePreview(id, file, HEIGHT[v.height] || '420px', v.disabled, kind === 'docx' ? 'word' : 'slides'),
      sheet && sheetPreview(id, file, HEIGHT[v.height] || '420px', v.disabled),
      !v.disabled && !v.hideDownload && h('a', { href: url, download: true }, icon('download'), ' Download document'));
  }).catch(e => fill(card, h('span', { class: 'muted' }, e.message)));
  return wrap(v, cx, card);
}
function overlay(v, cx) {
  const bar = v['#t'] === 'barOverlay', column = v['#t'] === 'columnOverlay';
  const vertical = { TOP: 'start', MIDDLE: 'center', BOTTOM: 'end' };
  const tone = v.style || 'DARK';
  const style = {
    backgroundColor: { DARK: '#000b', SEMI_DARK: '#0006', LIGHT: '#fffd', SEMI_LIGHT: '#fff8' }[tone],
    color: tone.endsWith('LIGHT') ? '#171821' : tone.endsWith('DARK') ? '#fff' : null,
    padding: SPACE[v.padding] || SPACE.STANDARD,
    alignSelf: bar ? vertical[v.position] || 'end' : 'stretch',
    justifyContent: vertical[v.alignVertical],
    justifySelf: column ? align(v.position) || 'start' : 'stretch',
    width: column ? ({ NARROW: '30%', WIDE: '65%' }[v.width] || '45%') : 'auto',
  };
  return h('div', { class: 'billboard-overlay pad', style }, kids(v.contents, cx));
}
function billboard(v, cx) {
  const film = v.backgroundMedia?.['#t'] === 'webVideo';
  const src = !film && imageSource(v.backgroundMedia);
  const x = { LEFT: 'left', RIGHT: 'right' }[v.backgroundMediaPositionHorizontal] || 'center';
  const y = { TOP: 'top', BOTTOM: 'bottom' }[v.backgroundMediaPositionVertical] || 'center';
  const style = { ...surface(v.backgroundColor || '#f0f0f0'), minHeight: v.height === 'AUTO' ? null : HEIGHT[v.height] || HEIGHT.MEDIUM, backgroundSize: 'cover', backgroundPosition: x + ' ' + y };
  if (src) style.backgroundImage = 'url("' + src.replaceAll('"', '%22') + '")';
  return h('div', { class: 'hero billboard', style }, film && video(v.backgroundMedia, 'FIT'), render(v.overlay, cx));
}
function headerPage(v, cx) {
  const panes = list(v.contents).some(x => x?.['#t'] === 'paneLayout');
  const maxWidth = panes ? null : { EXTRA_NARROW: '480px', NARROW: '640px', MEDIUM: '860px', WIDE: '1120px', EXTRA_WIDE: '1440px' }[v.contentsWidth];
  return h('div', { class: 'header-page', style: surface(v.backgroundColor || 'WHITE') },
    h('div', { class: v.isHeaderFixed && !panes ? 'fixed-header' : '' }, kids(v.header, cx)),
    h('div', { class: 'pad', style: { maxWidth, margin: 'auto', padding: SPACE[v.contentsPadding] || SPACE.STANDARD } }, kids(v.contents, cx)),
    kids(v.footer, cx));
}
// A sandbox has an opaque origin. Match its actual window once, then
// communicate only over the private port created by our bootstrap.
const pluginFrames = new WeakMap();
if (typeof window !== 'undefined') window.addEventListener('message', e => {
  if (e.origin !== 'null' || e.data !== 'papillon-component' || e.ports.length !== 1) return;
  for (const frame of document.querySelectorAll('iframe[data-component]')) {
    if (e.source !== frame.contentWindow || !pluginFrames.has(frame)) continue;
    const connect = pluginFrames.get(frame);
    pluginFrames.delete(frame);
    connect(e.ports[0]);
    return;
  }
});
function pluginField(v, cx) {
  const frame = h('iframe', {
    title: text(v.label) || v.rule, sandbox: 'allow-scripts', referrerpolicy: 'no-referrer',
    inert: v.disabled || v.readOnly, data: { component: v.rule, field: v["#id"] },
    src: '/papillon/suite/api/components/' + encodeURIComponent(v.revision),
    style: { width: '100%', height: '150px', border: 'none' }
  });
  const errors = h('div', { class: 'error', role: 'alert' });
  pluginFrames.set(frame, port => {
    port.onmessage = ({ data: m }) => {
      if (!frame.isConnected) { port.close(); return; }
      if (m?.kind === 'height' && Number.isFinite(m.height)) frame.style.height = Math.max(24, Math.min(1200, m.height)) + 'px';
      if (m?.kind === 'validate' && Array.isArray(m.messages)) {
        errors.textContent = m.messages.slice(0, 10).filter(x => typeof x === 'string').join(' ').slice(0, 2000);
      }
      if (m?.kind === 'save' && !v.disabled && !v.readOnly && typeof m.name === 'string' && v['#save:' + m.name] === true) {
        let encoded;
        try { encoded = JSON.stringify(m.value); } catch { return; }
        if (encoded && encoded.length <= 65536) cx.send(v['#id'], { parameter: m.name, value: JSON.parse(encoded) });
      }
    };
    port.postMessage(JSON.parse(v.parameters));
  });
  return wrap(v, cx, h('div', {}, frame, errors));
}

function webContent(v, cx) {
  const source = text(v.source).trim(), title = text(v.altText || v.accessibilityText || v.label) || 'Web content';
  let url;
  try { url = new URL(source); } catch {}
  if (url?.protocol !== 'https:' || url.username || url.password || url.origin === location.origin)
    return wrap(v, cx, h('span', { class: 'muted' }, 'Choose an external HTTPS address'));
  return wrap(v, cx, h('iframe', {
    title, sandbox: 'allow-scripts', referrerpolicy: 'no-referrer', loading: 'lazy', inert: v.disabled,
    style: { width: '100%', height: ({ SHORT: 200, TALL: 600 }[v.height] || 400) + 'px', border: v.showBorder ? '1px solid' : 'none' },
    src: url.href,
  }));
}
function fullHeader(v, cx) {
  return h('div', { class: 'full-header', style: surface(v.backgroundColor || 'ACCENT') },
    v.image && picture(v.image, cx, { size: v.imageSize || 'SMALL' }),
    v.stampIcon && stamp({ icon: v.stampIcon, backgroundColor: v.stampColor }, cx),
    h('div', {}, h('h1', { style: { color: color(v.titleColor) } }, text(v.title)),
      v.secondaryText && h('p', { style: { color: color(v.secondaryTextColor) } }, text(v.secondaryText))));
}
function sidebar(v, cx) {
  return h('div', { class: 'sidebar-header pad', style: surface(v.backgroundColor || 'STANDARD') },
    v.image && h('div', { class: 'sidebar-image' }, picture(v.image, cx, { size: v.imageSize || 'SMALL' })),
    h('h1', { style: { color: color(v.titleColor) } }, text(v.title)),
    v.secondaryText && h('p', { style: { color: color(v.secondaryTextColor) } }, text(v.secondaryText)),
    v.additionalContents && h('div', { class: 'sidebar-extra pad' }, kids(v.additionalContents, cx)));
}
function form(v, cx, steps, ...body) {
  const bar = v.titleBar ? render(v.titleBar, cx) : v.label && h('h1', {}, text(v.label));
  const set = [bar && v.isTitleBarFixed && 'fix-title', bar && v.showTitleBarDivider && 'title-line', v.isButtonFooterFixed && 'fix-buttons', v.showButtonDivider === false && 'no-button-line'].filter(Boolean).join(' ');
  if (!bar?.classList?.contains('sidebar-header')) return h('div', { class: 'form ' + set }, bar, steps, body);
  const vertical = steps && ['DOT_VERTICAL', 'CHEVRON_VERTICAL', 'LINE_VERTICAL'].includes(v.style || 'DOT_VERTICAL');
  if (vertical) bar.insertBefore(steps, bar.querySelector(':scope > .sidebar-extra'));
  const width = { NARROW_PLUS: '200px', MEDIUM_PLUS: '300px' }[v.titleBar.width] || '240px';
  return h('div', { class: 'sidebar-form', style: { '--sidebar-width': width } }, bar,
    h('div', { class: 'form ' + set }, !vertical && steps, body));
}

const C = {
  scatterChartField: scatter, orgChartField: hierarchy, hierarchyBrowserFieldTree: hierarchy, hierarchyBrowserFieldColumns: hierarchy,
  documentBrowserFieldColumns: browser, folderBrowserFieldColumns: browser, documentAndFolderBrowserFieldColumns: browser,
  userBrowserFieldColumns: browser, groupBrowserFieldColumns: browser, userAndGroupBrowserFieldColumns: browser,
  sidebarTemplate: sidebar, headerTemplateSidebar: sidebar,
  formLayout: (v, cx) => form(v, cx, null, v.instructions && h('p', { class: 'help' }, text(v.instructions)), kids(v.contents, cx), notices(v, cx), render(v.buttons, cx)),
  pluginField, headerContentLayout: headerPage, headerTemplateFull: fullHeader, headerTemplateImage: fullHeader, webContentField: webContent,
  headerTemplateSimple: v => h('div', { class: 'hero' }, h('h1', {}, text(v.title)), v.secondaryText && h('p', {}, text(v.secondaryText))),
  billboardLayout: billboard, fullOverlay: overlay, barOverlay: overlay, columnOverlay: overlay,
  paneLayout: (v, cx) => h('div', { class: v.showPaneDividers === false ? 'cols' : 'cols divided' }, kids(v.panes, cx)),
  pane: (v, cx) => h('div', { class: 'col', style: { ...surface(v.backgroundColor), padding: SPACE[v.padding] || SPACE.STANDARD, flexGrow: WIDTH[v.width] ?? 3 } }, kids(v.contents, cx)),
  columnsLayout: columns,
  columnLayout: (v, cx) => h('div', { class: 'col', style: width(v.width) }, kids(v.contents, cx)),
  sectionLayout: section,
  boxLayout: (v, cx) => h(v.isCollapsible ? 'details' : 'section', { class: 'box', open: v.isCollapsible && !v.isInitiallyCollapsed, style: { borderRadius: RADIUS[v.shape], borderWidth: THICK[v.borderWeight] } },
    v.label && h(v.isCollapsible ? 'summary' : 'h2', { style: { ...surface(v.style || 'STANDARD'), fontWeight: WEIGHT[v.labelFontWeight] } }, text(v.label)),
    h('div', { style: { padding: SPACE[v.padding] } }, kids(v.contents, cx))),
  cardLayout: card,
  cardGroupLayout: (v, cx) => h('div', { class: 'cards card-group', style: { gap: GAP[v.spacing], '--card-width': { NARROW: '160px', MEDIUM: '230px', WIDE: '320px' }[v.cardWidth] } }, kids(v.cards, cx)),
  sideBySideLayout: columns, sideBySideItem: (v, cx) => h('div', { style: width(v.width) }, kids(v.item, cx)),
  tabLayout: tabs, wizardLayout: wizard, dashboardLayout: (v, cx) => h('div', { class: 'cols' }, h('div', { class: 'col' }, kids(v.firstColumnContents, cx)), h('div', { class: 'col' }, kids(v.secondColumnContents, cx))),
  textField: typed('text'), encryptedTextField: typed('password'), barcodeField: typed('text'), signatureField: signature, styledTextEditorField: (v, cx) => v.readOnly ? wrap(v, cx, styledText(text(v.value))) : wrap(v, cx, styledEditor(v, cx, x => change(v, cx, x)), { group: 'group' }),
  integerField: formatted('Integer'), floatingPointField: formatted('Decimal'),
  dateField: formatted('Date'), dateTimeField: formatted('DateTime', v => {
    if (!v) return '';
    const parts = new Intl.DateTimeFormat('en-CA', { timeZone: timeZone(), hourCycle: 'h23',
      year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' });
    const p = Object.fromEntries(parts.formatToParts(new Date(plain(v))).map(x => [x.type, x.value]));
    return p.year + '-' + p.month + '-' + p.day + 'T' + p.hour + ':' + p.minute;
  }),
  paragraphField: (v, cx) => { if (v.readOnly) return readonly(v, cx, h('span', { class: 'pre' }, text(v.value))); const e = h('textarea', { rows: { SHORT: 3, MEDIUM: 5, TALL: 9 }[v.height] || 4, disabled: v.disabled, placeholder: v.placeholder, maxlength: v.characterLimit, value: text(v.value), ...typing(v, x => change(v, cx, x || null)) }); return counted(v, cx, e); },
  dropdownField: dropdown, multipleDropdownField: dropdown, checkboxField: boxes, radioButtonField: radio, toggleField: toggle, booleanCheckboxField: toggle, cardChoiceField: cards, fileUploadField: upload, pickerField: picker,
  buttonLayout: (v, cx) => h('div', { class: 'buttons' }, h('div', {}, kids(v.secondaryButtons, cx)), h('div', {}, kids(v.primaryButtons, cx))), buttonArrayLayout: (v, cx) => h('div', { class: 'btn-row', style: { justifyContent: { END: 'flex-end', CENTER: 'center' }[v.align] } }, kids(v.buttons, cx)), buttonWidget: button, buttonWidgetSubmit: (v, cx) => button({ ...v, submit: true }, cx),
  linkField,
  richTextDisplayField: (v, cx) => wrap(v, cx, h('div', { class: 'rich', title: text(v.tooltip) || null, style: { textAlign: { CENTER: 'center', RIGHT: 'right', END: 'right' }[v.align], whiteSpace: v.preventWrapping ? 'nowrap' : null } }, rich(v.value, cx))), richTextItem: (v, cx) => h('span', {}, rich(v, cx)), richTextIcon: (v, cx) => h('span', {}, rich(v, cx)), richTextHeader: (v, cx) => h('span', {}, rich(v, cx)), richTextBulletedList: (v, cx) => h('div', {}, rich(v, cx)),
  headingField: v => h({ EXTRA_LARGE: 'h1', LARGE_PLUS: 'h1', LARGE: 'h1', MEDIUM_PLUS: 'h2', MEDIUM: 'h2' }[v.size || 'MEDIUM'] || 'h3', { style: { color: color(v.color), textAlign: { START: 'start', CENTER: 'center', END: 'end' }[v.align] }, class: v.size && 't-' + v.size.toLowerCase() }, text(v.text)), horizontalLine: v => h('hr', { style: { borderColor: color(v.color), borderTopWidth: { THIN: '1px', MEDIUM: '2px', THICK: '4px' }[v.weight], borderTopStyle: { SOLID: 'solid', DOT: 'dotted', DASH: 'dashed' }[v.style] } }),
  tagField: (v, cx) => wrap(v, cx, h('div', { class: 'tags', 'data-size': v.size, style: { justifyContent: align(v.align) } }, visibleItems(v.tags).map(x => tag(x, cx)))), tagItem: tag, stampField: stamp,
  progressBarField: progress, gaugeField: gauge, kpiField: kpi, milestoneField: milestones,
  messageBanner: (v, cx) => h('div', { class: 'banner ' + String(v.backgroundColor || 'INFO').toLowerCase(), role: 'note' }, h('strong', {}, text(v.primaryText)), v.secondaryText && h('div', {}, rich(v.secondaryText, cx))),
  imageField: images, documentViewerField: viewer, webVideo: v => video(v),
  videoField: (v, cx) => wrap(v, cx, h('div', { class: 'imgs', style: { justifyContent: align(v.align) } }, visibleItems(v.videos || v.video).map(x => video(x, v.size)))),
  richTextIcon: (v, cx) => rich(v, cx)[0],
  richTextNumberedList: (v, cx) => rich(v, cx)[0],
  iconIndicator: picture, iconNewsEvent: picture,
  richTextImage: (v, cx) => rich(v, cx)[0], documentImage: picture, webImage: picture, userImage: picture,
  eventHistoryList: historyList, eventHistoryListField: historyList,
  timeDisplayField: (v, cx) => {
    const raw = plain(v.value), clock = typeof raw === 'string' && /^\d{2}:\d{2}/.test(raw);
    const d = clock ? new Date('2000-01-01T' + raw + 'Z') : v.value?.$dt && new Date(raw);
    return readonly(v, cx, d && !isNaN(d) ? d.toLocaleTimeString(undefined, { timeZone: clock ? 'UTC' : timeZone(), timeStyle: 'short' }) : text(v.value));
  },
  gridField: grid, gridLayout, recordActionField: actions, recordActionItem: (a, cx) => actions({ actions: [a] }, cx),
  validationMessage: v => h('p', { class: 'error' }, text(v.message)),
};
for (const k of ['bar', 'column', 'line', 'area', 'pie']) C[k + 'ChartField'] = chart;
export const drawable = new Set(Object.keys(C));

/**
 * Shows a server-side screen in `el` and keeps it in step with events.
 * Events go one at a time, so fast typing followed by a click stays in order.
 */
export function runScreen(el, opened, o) {
  el.classList.add('screen');
  let ui = opened.ui, revision = opened.revision, finished = false, stopped = false, errors = {}, queue = Promise.resolve(), held = false, later = null, busy = 0;
  let opening = true, displayed;
  let observer, sizeTimer, lastWidth, refreshTimer, submitting = false;
  const host = el.ownerDocument.defaultView, actionPages = new Set();
  // Single-line controls clip long values on paper. Mirror the current draft
  // for printing only, leaving the live inputs, focus and change handlers intact.
  const afterPrint = () => el.querySelectorAll('.print-value').forEach(x => x.remove());
  const beforePrint = () => {
    afterPrint();
    for (const x of el.querySelectorAll('input[type=text][data-f], textarea[data-f], select[data-f], .chart figcaption button, .table button.linkish')) {
      const value = x.tagName === 'SELECT' ? [...x.selectedOptions].map(o => o.textContent).join(', ')
        : x.tagName === 'BUTTON' ? x.textContent : x.value;
      x.after(h('span', { class: 'print-value' }, value));
    }
  };
  host.addEventListener('beforeprint', beforePrint);
  host.addEventListener('afterprint', afterPrint);
  // Tells the page there is work here to lose if the session ends
  let typed = false, entered = false;
  const touched = e => { el.dataset.touched = ''; typed = true; if (e.target.closest('[data-f]')) entered ||= isEntry(e.target.closest('[data-f]').dataset.f); };
  // Searching a grid or changing tabs loses nothing. What goes into a field does
  const isEntry = id => {
    let found;
    JSON.stringify(ui, (k, v) => found ? undefined : (v?.['#id'] === id && (found = v['#t']), v));
    return /Field$|ByIndex$|^card/.test(found || '') && !/^(grid|hierarchy|chart)/.test(found);
  };
  el.addEventListener('input', touched);
  let conflict;
  function pauseNotice() {
    return h('p', { class: 'notice paused-task', role: 'status' }, 'This process is paused. You can submit this form when it resumes.');
  }
  function failed(e) {
    if (opened.task && e.code === 423) {
      opened.task.processPaused = true;
      if (!el.querySelector('.paused-task')) el.prepend(pauseNotice());
      return toast(e.message, true);
    }
    if (e.code === 409 || opened.task && /isn.t assigned to you|no longer open/.test(e.message)) {
      if (!conflict) {
        conflict = h('p', { class: 'notice bad', role: 'alert', tabindex: -1 }, e.message.replace(/([^.!?])$/, '$1.'), opened.task
          ? ' Copy any unsaved entries, then return Home and check your tasks.'
          : ' Copy any unsaved entries before reopening the form.');
        el.prepend(conflict);
      }
      conflict.focus();
    } else if (o.error) o.error(e); else toast(e.message, true);
  }
  const post = o.event || (b => api('POST', 'event', b));
  // What people did that the server hasn't answered yet, oldest first. A change stays here until it is saved, so a
  // dropped connection can't lose it. Each has a key: the server runs it once and answers a repeat with the screen as it is.
  const outbox = [];
  // A row without a key goes by its position. Once another press has changed the page, that can be a different row
  const byPlace = id => /\/r?\d+\.\d+(?=[/:])/.test(id || '');
  // What people type stays theirs unless the rows themselves came, went or moved
  const rowsOf = v => JSON.stringify(v, (k, x) => k === '#id' && !byPlace(x) ? undefined : x).match(/"#id":"[^"]*"/g)?.join() || '';
  let presses = 0, shifts = 0, drawnShifts = 0;
  const isChange = b => 'value' in b && !('submit' in b);
  // If the only change is an echoed text value, the browser already drew it.
  // Compare the entire reply before keeping the DOM (including dependent fields,
  // row identities and validation messages). Never infer success from the request.
  function echoed(before, after, id, value) {
    let found = false;
    function matches(a, b) {
      if (a === b) return true;
      if (!a || !b || typeof a !== 'object' || typeof b !== 'object') return false;
      if (Array.isArray(a)) return Array.isArray(b) && a.length === b.length && a.every((v, i) => matches(v, b[i]));
      if (Array.isArray(b)) return false;
      if (a['#id'] === id && ['textField', 'paragraphField'].includes(a['#t'])) {
        if (found || a.validations || b.value !== value) return false;
        found = true;
        a = { ...a, value };
      }
      const keys = Object.keys(a);
      return keys.length === Object.keys(b).length && keys.every(k => Object.hasOwn(b, k) && matches(a[k], b[k]));
    }
    if (!matches(before, after) || !found) return false;
    const inputs = el.querySelectorAll(`input[data-f="${CSS.escape(id)}"],textarea[data-f="${CSS.escape(id)}"]`);
    if (inputs.length !== 1 || inputs[0].value !== (value ?? '')) return false;
    inputs[0]._v = inputs[0].value;
    return true;
  }
  async function deliver(body) {
    body.revision ??= revision;
    for (let wait = 500; ; wait *= 2) {
      try { const r = await post(body); outbox.splice(outbox.indexOf(body), 1); return r; }
      catch (e) {
        const unanswered = e.code === 0 || e.name === 'TypeError' || [502, 503, 504].includes(e.code);
        if (!unanswered) outbox.splice(outbox.indexOf(body), 1);
        if (!unanswered || wait > 4000 || stopped) throw e;
        await new Promise(ok => setTimeout(ok, wait));
      }
    }
  }
  async function settle(body) {
    body.key = Math.random().toString(36).slice(2) + Date.now().toString(36);
    outbox.push(body);
    while (outbox[0] !== body) {
      const old = outbox[0], again = !isChange(old) && !isChange(body) && !body.refresh && old.id === body.id && !body.grid && outbox.length === 2;
      // A press that never went out, or a refresh, has nothing to finish
      if (!isChange(old) && old.revision === undefined) { outbox.shift(); continue; }
      // Pressing the same button again finishes the first press instead of doing it twice
      if (again) { outbox.splice(outbox.indexOf(body), 1); return deliver(old); }
      // Other presses are only asked about: the person has moved on, so one that didn't arrive isn't sent now
      if (!isChange(old)) old.replay = true;
      const r = await deliver(old);
      revision = r.revision ?? revision;
      if (r.ui !== undefined) ui = r.ui;
      if (r.done) { outbox.length = 0; return r; }
    }
    return deliver(body);
  }
  function schedule(ms) {
    clearTimeout(refreshTimer);
    if (ms > 0 && !finished) refreshTimer = setTimeout(() => {
      if (!finished && el.isConnected) cx.send('', { refresh: true });
    }, ms);
  }
  function watchWidth() {
    if (observer || !window.ResizeObserver) return;
    observer = new ResizeObserver(() => {
      const pageWidth = el.clientWidth;
      if (!pageWidth || pageWidth === lastWidth) return;
      lastWidth = pageWidth;
      clearTimeout(sizeTimer);
      sizeTimer = setTimeout(() => cx.send('', { refresh: true, pageWidth }), 100);
    });
    observer.observe(el);
  }
  let lastPage;
  const cx = { invalid: new Map(), uploads: new Map(), get screen() { return opened.screen; }, get gridScreen() { return opened.gridDownloads && opened.screen; }, design: o.design, tabs: o.tabs || new Map(), tried: new Set(), errors, go: o.go, redraw: step => draw(step), picks: new Map(), defaults: new Set(), legends: new Map(), filters: new Map(), loading: new Map(), send: (id, body, picking = false, openIn) => {
    if (conflict) { conflict.focus(); return; }
    if (o.design && o.inspect?.() && !(body.refresh && o.performance?.())) return;
    // A queued second click would otherwise inherit the first submit's new revision.
    if (body.submit && submitting) return;
    if (body.submit && cx.uploads.size) return toast('Wait for the upload to finish before submitting', true);
    // Two quick presses on the same pager both saw the same starting row.
    if (body.grid?.start && lastPage?.id === id && lastPage.start === body.grid.start) return queue;
    const page = lastPage = body.grid?.start ? { id, start: body.grid.start } : null;
    const tab = openIn === 'NEW_TAB' && host.open('about:blank', '_blank');
    if (openIn === 'NEW_TAB' && !tab) return toast('Allow pop-ups to open this action', true);
    if (tab) tab.opener = null;
    let started = false;
    if (body.submit) submitting = true;
    if (picking) cx.picks.set(id, body.value);
    // Once someone uses the grid, a default filter that loads late must not replace their choice.
    if (body.grid) cx.defaults.add(id);
    if (body.grid?.filters) cx.filters.set(id, body.grid.filters);
    const frames = [...el.querySelectorAll('iframe[data-component]:not([inert])')];
    if (frames.length) body.componentValidations = Object.fromEntries(frames.map(f => [f.dataset.field, f.nextElementSibling.textContent]));
    el.classList.toggle('busy', ++busy > 0);
    const seen = presses, shifted = shifts, press = !isChange(body), order = !!body.value?.order;
    queue = queue.then(async () => {
      try {
        if (finished || stopped || conflict) return;
        if (!body.refresh && !order && !picking && byPlace(id) && (press ? seen !== presses : shifted !== shifts)) {
          soon();
          return toast('The rows changed before that was sent. Check them and try again', true);
        }
        if (o.performance) body.performance = o.performance();
        if ('value' in body && isChange(body) && isEntry(id)) entered = true;
        let r;
        try { r = await settle({ screen: opened.screen, id, ...body }); }
        finally {
          if (picking && cx.picks.get(id) === body.value) cx.picks.delete(id);
          if (body.grid?.filters && cx.filters.get(id) === body.grid.filters) cx.filters.delete(id);
        }
        // The person has gone to another page: the answer must not take them away from it
        if (stopped) { if (r.done) toast('Sent'); return; }
        revision = r.revision ?? revision;
        if (press || order) presses++;
        if (order || press && r.ui !== undefined && rowsOf(r.ui) !== rowsOf(ui)) shifts++;
        if (r.responsive) watchWidth();
        if (r.refreshMs !== undefined) schedule(r.refreshMs);
        if (r.start) {
          // Keep the original start screen even when the dialog chains into a task.
          const refresh = () => cx.send(id, { refresh: true, recordAction: r.recordAction && r.start.screen });
          const box = h('div', { class: 'screen' });
          if (tab || openIn === 'SAME_TAB') {
            if (tab?.closed) return;
            const title = h('h1', {}, r.start.title);
            const close = () => {
              if (!actionPages.delete(close)) return;
              removeEventListener('pagehide', close);
              child.stop(); page.remove();
              if (tab) tab.close(); else el.hidden = false;
            };
            const page = h('div', { class: 'grid-action' }, h('div', { class: 'head' }, title,
              h('button', { type: 'button', class: 'btn', onclick: close }, 'Close')), box);
            if (tab) {
              tab.document.title = r.start.title;
              for (const sheet of el.ownerDocument.querySelectorAll('link[rel=stylesheet]')) tab.document.head.append(h('link', { rel: 'stylesheet', href: sheet.href }));
              tab.document.body.append(page);
            } else { el.hidden = true; el.after(page); }
            const child = runScreen(box, r.start, { go: o.go, chain: t => { title.textContent = t; }, done: () => {
              close();
              refresh();
            } });
            actionPages.add(close);
            // This page runs the tab, which would stay open with its data when this page is gone
            if (tab) {
              tab.addEventListener('pagehide', close, { once: true }); addEventListener('pagehide', close);
              for (const k of ['pointerdown', 'keydown']) tab.addEventListener(k, inUse, true);
            }
            started = true;
            return;
          }
          const d = dialog(r.start.title, box, [], 'big');
          const child = runScreen(box, r.start, { go: o.go, chain: t => { d.el.querySelector('h2').textContent = t; }, done: (_, sent) => { d.close(); if (stoppedNote(sent)); else if (r.recordAction) toast('Started'); else if (r.bannerMessage) toast(r.bannerMessage); refresh(); } });
          d.el.addEventListener('close', () => child.stop());
          return;
        }
        if (r.done && r.nextTask && o.chain) {
          // The process goes straight on to this person's next form, in the same place
          return await enter(r.nextTask);
        }
        if (r.done) { finished = true; clearTimeout(refreshTimer); o.done?.(r.nextTask, r); return; }
        const pauseChanged = opened.task && r.processPaused !== undefined && opened.task.processPaused !== r.processPaused;
        if (pauseChanged) opened.task.processPaused = r.processPaused;
        const kept = !pauseChanged && displayed === ui && !press && !picking && !held && !later && busy === 1 && !r.problems &&
          !Object.keys(cx.errors).length && echoed(ui, r.ui, id, body.value);
        cx.errors = {};
        if (r.problems) { for (const p of r.problems) cx.errors[p.id] ??= p.message; }
        if (r.record) o.record?.(r.record);
        if (r.ui !== undefined) ui = r.ui; if (r.vars || r.performance) o.vars?.(r.vars, r.performance);
        if (kept) { displayed = ui; o.drawn?.(ui); } else soon();
        if (body.editUpload) return true;
        if (r.problems) requestAnimationFrame(() => (el.querySelector('[aria-invalid]') || el.querySelector('.msgs[role=alert]') || el.querySelector('.error'))?.focus?.());
      } catch (e) {
        failed(e);
        // Rows moved on the page go back to the order that was kept
        if (body.value?.order) soon();
      }
    }).finally(() => {
      if (tab && !started) tab.close();
      if (lastPage === page) lastPage = null;
      if (body.submit) submitting = false;
      el.classList.toggle('busy', --busy > 0);
    });
    return queue;
  } };
  // Match the server's validation groups. Cancel and skipValidation still work.
  cx.blocked = v => {
    const group = text(v.validationGroup).trim().toLowerCase();
    if (v.skipValidation || !(v.validate ?? (v.submit || v['#t'] === 'submitLink' || group))) return false;
    const bad = [...el.querySelectorAll('input[data-invalid]:enabled')].find(x => x.dataset.invalid === group);
    bad?.focus();
    return !!bad;
  };
  // Read-only requests wait for prior edits and never advance the screen.
  const query = (id, args) => {
    const found = queue.then(() => finished ? null : post({ screen: opened.screen, revision, id, ...args })).catch(e => { if (o.error) o.error(e); else toast(e.message, true); });
    queue = found;
    return found;
  };
  cx.ask = (id, suggest, page) => query(id, { suggest, page });
  cx.history = (id, historyPage, reply) => query(id, { historyPage, reply });
  // Redrawing between mouse down and mouse up would swallow the click
  const down = () => { held = true; }, up = () => setTimeout(() => { held = false; if (later) { later = null; draw(); } }, 0);
  el.addEventListener('pointerdown', down); host.addEventListener('pointerup', up); host.addEventListener('pointercancel', up);
  // The task before this one in a chain opens again, in the same place
  async function enter(task) {
    const next = await api('POST', 'screen', { kind: 'task', id: task });
    // Someone who has gone to another page keeps that page and its title
    if (stopped) return;
    opened = next;
    conflict = null; cx.invalid.clear(); outbox.length = 0;
    opening = true; typed = entered = false; ui = opened.ui; revision = opened.revision; cx.errors = {}; cx.tried.clear(); cx.defaults.clear(); cx.presets?.clear(); cx.legends.clear(); o.chain(opened.title);
    schedule(opened.refreshMs); if (opened.responsive) watchWidth();
    soon();
  }
  async function goBack() {
    // A second click was meant for the form it was made on
    const { id } = opened.task;
    const leave = () => { queue = queue.then(async () => {
      if (finished || stopped || opened.task?.id !== id) return;
      if (cx.uploads.size) return toast('Wait for the upload to finish before going back', true);
      try {
        const { task } = await api('POST', 'tasks/' + id + '/back');
        if (stopped) return;
        if (!o.chain) { delete el.dataset.touched; entered = false; o.go.to('/papillon/suite/tasks/' + task); return; }
        await enter(task);
      } catch (e) { if (o.error) o.error(e); else toast(e.message, true); }
    }); };
    if (!typed || await confirmBox('Go back?', 'What you entered on this form is not kept.', 'Go back')) leave();
  }
  const soon = () => { if (held) later = true; else draw(); };
  function draw(step) {
    const a = el.ownerDocument.activeElement, keep = !step && !opening && el.contains(a) && a.dataset.f ? { f: a.dataset.f, v: a.value, i: [...el.querySelectorAll('[data-f]')].filter(x => x.dataset.f === a.dataset.f).indexOf(a), s: (() => { try { return [a.selectionStart, a.selectionEnd]; } catch { return null; } })(), text: a.matches('input:not([type=checkbox]):not([type=radio]):not([type=file]),textarea') } : null;
    const owner = !keep && !opening && !step && el.contains(a) && a.closest('[data-owner]');
    const peers = root => [...root.querySelectorAll('button,a,input,select,textarea,summary,[tabindex="0"]')].filter(x => x.closest('[data-owner]') === root);
    const index = owner && peers(owner).indexOf(a);
    const back = keepEditor(el);
    if (drawnShifts !== shifts) for (const id of cx.invalid.keys()) if (byPlace(id)) cx.invalid.delete(id);
    const children = [opened.task?.processPaused && pauseNotice(), render(ui, cx), opened.task?.back && !opened.task.processPaused && !o.design && h('p', {}, h('button', { type: 'button', class: 'btn', data: { f: '#back' }, onclick: goBack }, 'Go back'))].flat(9).filter(Boolean);
    // Chromium fires change and blur while replacing the focused input.
    // The replacement below carries its draft and saves on a real blur.
    const replacement = keep && children.flatMap(child => child.nodeType === 1 ?
      [child, ...child.querySelectorAll('[data-f]')] : []).filter(x => x.dataset.f === keep.f)[keep.i];
    const ignore = e => e.stopImmediatePropagation();
    if (replacement && keep.text) a.addEventListener('change', ignore, true);
    try { fill(el, conflict, ...children); }
    finally { if (replacement && keep.text) a.removeEventListener('change', ignore, true); }
    back();
    if (owner) {
      const root = [...el.querySelectorAll('[data-owner]')].find(x => x.dataset.owner === owner.dataset.owner);
      const next = root && (owner === a ? root : peers(root)[index]);
      if (next && next.tagName === a.tagName) {
        const details = next.closest('details');
        if (details && a.closest('details')?.open) details.open = true;
        const target = next.disabled && next.closest('.pager') ?
          next.closest('.pager').querySelector('button:enabled') : next;
        target?.focus({ preventScroll: true });
      }
    }
    if (replacement) {
      const n = replacement;
      if (keep.text && keep.v !== a._v && byPlace(keep.f) && drawnShifts !== shifts) toast('The rows changed while you were typing. Enter it again', true);
      else if (keep.text && keep.v !== a._v) {
        n._v = n.value; n.value = keep.v;
        // Text typed while a save was on its way. The browser doesn't count text set here as a change, so leaving the field sends it
        if (n.value !== n._v) {
          n.addEventListener('change', () => { n._v = n.value; });
          n.addEventListener('blur', () => { if (n.isConnected && n.value !== n._v) n.dispatchEvent(new Event('change', { bubbles: true })); });
          if (n.dataset.live || n.nextElementSibling?.classList.contains('char-count')) n.dispatchEvent(new Event('input', { bubbles: true }));
        }
      }
      if (a.closest('details')?.open && n.closest('details')) n.closest('details').open = true;
      n.focus({ preventScroll: true }); try { if (keep.s?.[0] != null) n.setSelectionRange(...keep.s); } catch { /* not a text input */ }
    }
    // A board action can remove its own button. Keep the keyboard on this
    // screen without putting a different action under the next Enter press.
    if ((owner || keep) && el.ownerDocument.activeElement === el.ownerDocument.body) {
      if (!el.hasAttribute('tabindex')) el.tabIndex = -1;
      el.focus({ preventScroll: true });
    }
    for (const x of el.querySelectorAll('input[data-f],textarea[data-f]')) x._v = x._v ?? x.value;
    // Only entering a screen or explicitly navigating a wizard can request focus.
    if ((opening || step) && !o.design) {
      const scopes = [...el.querySelectorAll('[data-focus-first]')].filter(x => !step || x.dataset.focusFirst === step);
      const focus = () => {
        if (finished) return;
        for (const scope of scopes) {
          const inputs = scope.querySelectorAll('input:not([type=hidden]),select,textarea,[contenteditable=true],button[aria-pressed]:not(figcaption button)');
          const first = [...inputs].find(x => !x.matches(':disabled,[readonly]') &&
            !x.closest('[hidden],[inert],[data-skip-focus]') && x.getClientRects().length && host.getComputedStyle(x).visibility === 'visible');
          if (first) { first.focus({ preventScroll: true }); return; }
        }
      };
      if (el.isConnected) focus();
      // Sites build the screen before mounting it. Leave any intervening user focus alone.
      else if (scopes.length) host.requestAnimationFrame(() => { if (el.ownerDocument.activeElement === el.ownerDocument.body) focus(); });
    }
    opening = false; drawnShifts = shifts; displayed = ui;
    o.drawn?.(ui);
  }
  draw();
  schedule(opened.refreshMs);
  if (opened.responsive) watchWidth();
  addEventListener('papillon-cleared', stop);
  function stop() {
    finished = stopped = true; clearTimeout(refreshTimer); observer?.disconnect(); clearTimeout(sizeTimer);
    host.removeEventListener('beforeprint', beforePrint); host.removeEventListener('afterprint', afterPrint);
    host.removeEventListener('pointerup', up); host.removeEventListener('pointercancel', up);
    el.removeEventListener('pointerdown', down); el.removeEventListener('input', touched);
    removeEventListener('papillon-cleared', stop);
    for (const close of actionPages) close();
  }
  return { history: cx.history, refresh: () => cx.send('', { refresh: true }), redraw: draw, stop, get unsent() { return !!opened.form && entered && !finished && !stopped && !conflict; }, get ui() { return ui; } };
}
