import { term } from './terms.js';
// Where people use apps: home, sites, records, tasks and start forms.
import { restate, confirmBox, uid, stoppedNote, canLeave, setGuard, quickTasks, act, visit, stay, where, listTable, timeZone, h, fill, api, shell, mount, link, icon, go, session, account, dialog, toast, ago, btn, pageIcon, popMenu, brand } from './core.js';
import { plain, runScreen, historyPages, downloads } from './render.js';

let live = null;
const enc = encodeURIComponent;
export async function open(seg) {
  live?.stop(); live = null;
  const [a, ...r] = seg;
  if (a === 'sites') return site(r);
  if (a === 'news') return news();
  if (a === 'reports' && r[0]) return lone({ kind: 'report', report: r[0] }, 'home', 'Done');
  if (a === 'tasks' && r[0]) return lone({ kind: 'task', id: +r[0] }, 'home', 'Task finished');
  if (a === 'start' && r[0]) return lone({ kind: 'start', model: r[0] }, 'home', 'Started');
  if (a === 'records' && r[1]) return record(r, null);
  if (a === 'records' && r[0]) return lone({ kind: 'recordList', type: r[0] }, 'home', 'Done');
  return home();
}
const taskSize = 50;
function taskChoices(user) {
  const params = new URLSearchParams(location.search), state = { user };
  const priority = params.get('priority'), sort = params.get('sort'), page = Number(params.get('page'));
  if (['0', '1', '2'].includes(priority)) state.priority = priority;
  if (params.get('overdue') === 'true') state.overdue = true;
  if (['deadline', 'priority'].includes(sort)) state.sort = sort;
  if (Number.isInteger(page) && page > 1 && (page - 1) * taskSize <= 0xffffffff) state.offset = (page - 1) * taskSize;
  try {
    const saved = JSON.parse(sessionStorage.getItem('pp-list-' + (history.state?.taskList || history.state?.fromTasks)));
    if (saved?.list === 'tasks' && saved.user === user && saved.q) state.q = saved.q;
  } catch { /* storage disabled */ }
  return state;
}
function rememberTasks({ user, q, priority, overdue, sort, offset }) {
  const url = new URL(location.href), params = new URLSearchParams();
  if (priority) params.set('priority', priority);
  if (overdue) params.set('overdue', 'true');
  if (sort && sort !== 'newest') params.set('sort', sort);
  if (offset) params.set('page', offset / taskSize + 1);
  for (const key of ['priority', 'overdue', 'sort', 'page', 'q']) url.searchParams.delete(key);
  for (const [key, value] of params) url.searchParams.set(key, value);
  const taskList = history.state?.taskList || uid() + Date.now();
  try { sessionStorage.setItem('pp-list-' + taskList, JSON.stringify({ list: 'tasks', user, q })); } catch { /* storage disabled */ }
  restate({ ...history.state, taskList, taskQuery: params.toString() }, url);
}
function taskPath(state) {
  const { user, ...params } = state;
  return 'home?' + new URLSearchParams({ ...params, size: taskSize });
}
function taskPanel(d, state) {
  const panel = h('section', { class: 'block list-table inbox' });
  const here = visit();
  let revision = 0;
  async function show(next) {
    const ticket = ++revision;
    let data;
    try { data = await api('GET', taskPath(next)); }
    catch (e) { if (ticket !== revision) return; here(); throw e; }
    here();
    if (ticket !== revision) return;
    rememberTasks(next);
    render(data, next);
  }
  function render(data, current) {
    const { q = '', priority = '', overdue = false, sort = 'newest', offset = 0 } = current;
    const search = h('input', { type: 'search', placeholder: 'Task, process or ID', 'aria-label': 'Task, process or ID', value: q });
    const select = (label, value, options) => h('select', { 'aria-label': label, style: { width: 'auto' } },
      options.map(([v, name]) => h('option', { value: v, selected: v === value }, name)));
    const level = select('Priority', priority, [['', 'All priorities'], ['0', 'High'], ['1', 'Normal'], ['2', 'Low']]);
    const order = select('Sort tasks', sort, [['newest', 'Newest first'], ['deadline', 'Earliest deadline'], ['priority', 'High priority first']]);
    const late = h('input', { type: 'checkbox', checked: overdue });
    const apply = () => show({ user: current.user, q: search.value, priority: level.value, overdue: late.checked, sort: order.value });
    level.onchange = order.onchange = late.onchange = act(apply);
    const page = delta => show({ ...current, offset: offset + delta });
    const filtered = offset || q || priority || overdue, whole = !filtered && !data.moreTasks;
    // A list that fits on the screen needs no search
    fill(panel, h('h2', {}, 'Your tasks' + (whole && data.tasks.length ? ` (${data.tasks.length})` : '')),
      whole && sort === 'newest' && data.tasks.length < 8 ? null : h('form', { class: 'row', onsubmit: act(ev => { ev.preventDefault(); return apply(); }) },
        search, level, h('label', { class: 'one' }, late, 'Overdue'), order,
        h('button', { class: 'btn primary', type: 'submit' }, 'Search'), btn('Reset', () => show({ user: current.user }))),
      (offset || data.moreTasks) ? h('div', { class: 'row' },
        btn('Newer', () => page(-taskSize), 'small', { disabled: !offset }),
        h('span', {}, data.tasks.length ? `${offset + 1}–${offset + data.tasks.length}` : 'No more tasks'),
        btn('Older', () => page(taskSize), 'small', { disabled: !data.moreTasks })) : null,
      taskList(data.tasks, filtered && (offset ? 'No more tasks.' : 'No tasks match.')));
  }
  render(d, state);
  return panel;
}
function taskList(tasks, none) {
  const due = tasks.some(x => x.deadline);
  const deadline = x => {
    if (!x) return '–';
    const date = new Date(x), late = date < new Date(), title = date.toLocaleString(undefined, { timeZone: timeZone() });
    return h('time', { datetime: x, class: late ? 'overdue' : '', title }, (late ? 'Overdue · ' : '') +
      date.toLocaleString(undefined, { timeZone: timeZone(), dateStyle: 'medium', timeStyle: 'short' }));
  };
  return listTable(['Task', 'From', 'Waiting since', ...(due ? ['Due'] : [])], tasks.map(x => [
    [link('/papillon/suite/tasks/' + x.id, x.name), x.priority === 1 ? null : h('span', { class: 'pill' + (x.priority === 0 ? ' bad' : ''), style: { marginLeft: '8px' } }, x.priority === 0 ? 'High priority' : 'Low priority')],
    x.processPaused ? x.process + ' · Process paused' : x.process, ago(x.at), ...(due ? [deadline(x.deadline)] : [])
  ]), none || 'Nothing is waiting for you.');
}
function processAlerts(d) {
  return (d.processAlerts || []).map(a => h('div', { class: 'row block' }, h('strong', {}, a.message),
    btn('Dismiss', async ev => { const row = ev.currentTarget.closest('.block'); await api('POST', 'process-alerts/' + a.id + '/dismiss', {}); row.remove(); }, 'small')));
}
async function home() {
  const state = taskChoices(session.user.username);
  const here = visit(), d = await api('GET', taskPath(state));
  here();
  rememberTasks(state);
  shell('home', [h('div', { class: 'head' }, h('h1', {}, 'Home')),
    processAlerts(d),
    d.quickTasks && btn('Quick tasks', async () => dialog('Quick tasks', await quickTasks() || 'No quick tasks are available to you.')),
    (d.replyAlerts || []).map(a => h('div', { class: 'row block' }, h('strong', {}, a.actor + ' replied in event history'), h('span', {}, a.comment),
      btn('Dismiss', async ev => { const row = ev.currentTarget.closest('.block'); await api('POST', 'reply-alerts/' + a.id + '/dismiss', {}); row.remove(); }, 'small'))),
    d.mentions.map(m => h('div', { class: 'row block' }, link('/papillon/suite/news?entry=' + m.entry, 'You were mentioned in ' + m.feed),
      btn('Dismiss', async ev => { await api('POST', 'mentions/' + m.id + '/dismiss', {}); ev.target.closest('.block').remove(); }, 'small'))),
    taskPanel(d, state),
    d.reports.length > 0 && h('section', { class: 'block' }, h('h2', {}, 'Reports'), h('div', { class: 'apps' }, d.reports.map(s => { const a = link('/papillon/suite/reports/' + enc(s.url), h('strong', {}, s.name), s.description && h('p', {}, s.description)); a.className = 'app-link'; return a; }))),
    h('section', { class: 'block' }, h('h2', {}, 'Apps'), d.sites.length ? h('div', { class: 'apps' }, d.sites.map(s => { const a = link('/papillon/suite/sites/' + enc(s.url), h('strong', {}, s.name), s.description && h('p', {}, s.description)); a.className = 'app-link'; return a; })) : h('p', { class: 'muted' }, session.user.role === 'user' ? 'You don’t have access to any apps yet. Ask an administrator.' : `No sites yet. Build or import an application in ${term('designer')}.`))], 'Home', '', d.branding);
}
/** A public portal page. No one signs in: it runs as the portal's service account. */
export async function portal() {
  const [, stub, page, ...rest] = where();
  const call = async (method, path, body, screen) => {
    const r = await fetch(`/papillon/suite/portal-api/${enc(stub)}${path}`, { method, headers: screen ? { 'x-portal-screen': screen } : body ? { 'content-type': 'application/json' } : {}, body: screen ? body : body && JSON.stringify(body) });
    const j = await r.json().catch(() => ({}));
    if (!r.ok) throw Object.assign(new Error(j.error || 'This page isn’t available'), { code: r.status });
    return j;
  };
  const oops = m => mount(h('main', { class: 'portal' }, h('div', { class: 'oops' }, h('h1', {}, 'This page isn’t available'), h('p', {}, m))), 'Portal');
  let info; try { info = await call('GET', ''); } catch (e) { return oops(e.message); }
  const me = page ? info.pages.find(p => p.url === page) : info.pages[0];
  if (!me || rest.some(Boolean)) return oops(info.pages.length ? 'There is no page at this address.' : 'This portal has no pages yet.');
  const base = '/papillon/suite/portal/' + enc(stub), box = h('div', { class: 'screen' });
  const query = (p, params) => {
    const q = new URLSearchParams();
    for (const k of p.parameters || []) {
      const value = params instanceof URLSearchParams ? params.get(k) : Object.hasOwn(params, k) ? plain(params[k]) : null;
      if (value != null) q.set(k, String(value));
    }
    return q.size ? '?' + q : '';
  };
  const href = (p, params = {}) => base + '/' + enc(p.url) + query(p, params);
  const portalPage = (key, params) => {
    const dest = info.pages.find(p => p.url === key) || info.pages.find(p => p.name === key);
    return dest && href(dest, params);
  };
  const pages = info.pages.filter(p => !p.hidden);
  const { vars, cls, hex, dark } = brand(info), bar = hex(info.headerBackgroundColor);
  const logo = /^https:\/\//.test(info.logoUrl) && h('img', { src: info.logoUrl, alt: '', referrerpolicy: 'no-referrer' });
  mount(h('div', { class: 'portal-root ' + cls, style: { ...vars, backgroundColor: hex(info.backgroundColor) } },
    h('header', { class: 'top portal-top' + (bar ? ' branded' : ''), style: { '--env-bar': bar, '--env-ink': bar && (dark(bar) ? '#fff' : '#1c1a27') } },
      h('a', { class: 'brand', href: base }, logo, info.name),
      pages.length > 0 && info.pages.length > 1 && h('nav', { 'aria-label': 'Pages' }, pages.map(p =>
        h('a', { href: href(p), 'aria-current': p === me ? 'page' : null }, p.name)))),
    h('main', { class: 'portal' + (me.fullWidth ? ' full' : '') }, box)), me.name);
  document.title = me.name + ' · ' + info.name;
  try {
    let captcha;
    if (info.captchaSite) {
      const widget = h('div', {});
      fill(box, widget);
      captcha = await new Promise((resolve, reject) => {
        window.portalChallenge = () => window.hcaptcha.render(widget, { sitekey: info.captchaSite, callback: resolve });
        const script = h('script', { src: 'https://js.hcaptcha.com/1/api.js?render=explicit&onload=portalChallenge',
          onerror: () => reject(new Error('Could not load hCaptcha. Reload to try again.')) });
        document.head.append(script);
      });
    }
    const o = await call('POST', '/screen' + query(me, new URLSearchParams(location.search)), { page: me.url, captcha, pageWidth: document.documentElement.clientWidth });
    const upload = info.uploads && (async (files, field) => {
      const uploaded = [];
      for (const file of files.getAll('file')) {
        const part = new FormData();
        part.append('file', file);
        uploaded.push(...await call('POST', '/upload' + (field ? '?field=' + enc(field) : ''), part, o.screen));
      }
      return uploaded;
    });
    session.portalZone = o.zone;
    live?.stop();
    live = runScreen(box, o, { event: b => call('POST', '/event', b), go: { portalPage, upload }, done: () => toast('Done') });
  } catch (e) { oops(e.message); }
}
async function news(record = null, panel = null) {
  const query = new URLSearchParams(location.search), target = !record && query.get('entry');
  const prompt = h('p', { class: 'muted', hidden: true }, 'Choose a feed to write a post.');
  const message = h('textarea', { rows: 3, maxlength: 10000, placeholder: 'Write a post. Mention someone with @username', 'aria-label': 'New post' });
  const send = h('button', { class: 'btn primary', type: 'submit' }, 'Post');
  const posts = new Map();
  const composer = h('form', { class: 'block', hidden: true, onsubmit: async ev => {
    ev.preventDefault();
    if (!feed || !message.value.trim() || send.disabled) return;
    send.disabled = message.readOnly = pickF.disabled = true;
    try {
      await api('POST', 'news', { feed, message: message.value, tags: record ? [{ recordType: record.type, identifier: record.id }] : [] });
      posts.delete(feed); message.value = '';
      await load(true);
    } catch (e) { toast(e.message, true); } finally { send.disabled = message.readOnly = pickF.disabled = false; }
  } }, message, send);
  const pickF = h('select', { 'aria-label': 'Feed' }), list = h('div', { class: 'news' }), more = h('div', {});
  let feed = record ? '' : query.get('feed') || '', last = null, revision = 0;
  const drafts = new Map();
  const entry = e => { const c = h('textarea', { rows: 1, value: drafts.get(e.id) || '', oninput: () => drafts.set(e.id, c.value), placeholder: 'Write a comment', 'aria-label': 'Comment on this entry' });
    return h('article', { class: 'block entry', tabindex: -1 }, h('div', { class: 'row muted' }, h('strong', {}, e.author), h('span', {}, '·'), h('span', {}, e.feed), h('span', { class: 'grow' }), h('time', { datetime: e.at, title: new Date(e.at).toLocaleString(undefined, { timeZone: timeZone() }) }, ago(e.at))),
      h('p', { class: 'msg' }, e.message),
      e.tags.map(t => link('/papillon/suite/records/' + enc(t.recordType) + '/' + enc(t.identifier), 'Record ' + t.identifier)),
      e.comments.length > 0 && h('ul', { class: 'comments' }, e.comments.map(x => h('li', {}, h('strong', {}, x.author), ' ', x.message, ' ', h('span', { class: 'muted' }, ago(x.at))))),
      h('form', { class: 'row', onsubmit: async ev => {
        ev.preventDefault();
        if (!c.value.trim() || c.readOnly) return;
        c.readOnly = true;
        try {
          await api('POST', `news/${e.id}/comments`, { message: c.value });
          drafts.delete(e.id); c.value = ''; toast('Comment added'); await load(true);
        } catch (x) { toast(x.message, true); } finally { c.readOnly = false; }
      } }, c, h('button', { type: 'submit', class: 'btn small' }, 'Comment')));
  };
  const load = async (fresh) => {
    if (fresh) last = null;
    const current = ++revision;
    const d = await api('GET', 'news?' + new URLSearchParams({ ...record, ...(target && { entry: target }), ...(feed && { feed }), ...(last && { before: last }) }));
    if (revision !== current) return;
    prompt.hidden = !!feed || !d.feeds.length;
    composer.hidden = !feed || !d.feeds.some(f => f.uuid === feed);
    pickF.disabled = send.disabled || !d.feeds.length;
    if (!last) fill(pickF, h('option', { value: '' }, 'All feeds'), d.feeds.map(f => h('option', { value: f.uuid, selected: f.uuid === feed }, f.name)));
    const items = d.entries.map(entry);
    if (fresh || !last) fill(list, items.length ? items : h('p', { class: 'muted' }, 'No posts here.')); else list.append(...items);
    if (!fresh && more.contains(document.activeElement)) (items[0] || list.lastElementChild)?.focus();
    last = d.next; fill(more, d.more && btn('Show older', () => load(false), 'small'));
  };
  pickF.onchange = async () => {
    posts.set(feed, message.value);
    feed = pickF.value;
    message.value = posts.get(feed) || '';
    composer.hidden = true;
    fill(more); fill(list);
    if (!record) history.replaceState({}, '', '/papillon/suite/news' + (feed ? '?feed=' + enc(feed) : ''));
    try { await load(true); } catch (e) { toast(e.message, true); }
  };
  const body = [h('div', { class: 'head row' }, h(record ? 'h2' : 'h1', { class: 'grow' }, 'News'), target ? link('/papillon/suite/news', 'All news') : pickF), !target && prompt, !target && composer, list, more];
  if (panel) fill(panel, body); else shell('news', body, 'News');
  await load(true);
}
/** Links inside a screen, relative to the site it runs in. */
const nav = (base, extra = {}) => ({ to: go, recordPath: (t, id) => `${base}/record/${enc(t ?? '')}/${enc(id ?? '')}`.replace('/papillon/suite/records/record/', '/papillon/suite/records/'), ...extra });
function listDownloads(o) {
  return o.record && downloads('/papillon/suite/api/records/' + enc(o.record.type) + '/export?screen=' + enc(o.screen));
}
/** Leaving a form with entries that weren't sent asks first, as in Appian. */
function guardForm() { const form = live; setGuard(() => form?.unsent); }
const dueNote = t => {
  const at = new Date(t), late = at < new Date();
  return h('time', { datetime: t, class: late ? 'overdue' : 'muted' }, (late ? 'Overdue · ' : 'Due ') + at.toLocaleString(undefined, { timeZone: timeZone(), dateStyle: 'medium', timeStyle: 'short' }));
};
async function lone(src, active, done) {
  const box = h('div', { class: 'screen' });
  const here = visit(), o = await api('POST', 'screen', src);
  here();
  const change = async (action, username) => {
    if (action === 'cancel') {
      if (!await confirmBox('Cancel this task?', 'Discard this copy and any unsaved changes. The process will continue.', 'Cancel task', 'Keep task')) return false;
      here();
    } else if (!canLeave()) return false;
    try { await api('POST', 'tasks/' + src.id + '/' + action, { username }); here(); }
    catch (e) {
      here();
      if (e.code !== 409 && !/isn.t assigned to you/.test(e.message)) throw e;
      dialog('Task changed', [h('p', {}, e.message), h('p', {}, 'Copy any unsaved entries, then return Home and check your tasks.')]);
      return false;
    }
    setGuard(null);
    go(action === 'accept' ? location.pathname : '/papillon/suite/', true);
  };
  const reassign = () => {
    const user = h('input', { autofocus: true });
    dialog('Reassign task', [h('label', {}, 'Username', user), o.task.pool && h('p', { class: 'muted' }, 'Choose someone this task was first given to, also through a group.')], [['Cancel', () => {}], ['Reassign', () => change('reassign', user.value), 'primary']]);
  };
  const actions = src.kind === 'recordList' ? actionBar(o.record?.actions, { recordType: src.type }, () => go(location.pathname, true)) : o.task && h('div', { class: 'head' }, h('h1', {}, o.title),
    o.task.cancel && btn('Cancel task', () => change('cancel')),
    !o.task.processPaused && o.task.shared && btn('Accept task', () => change('accept')),
    !o.task.processPaused && o.task.reassign && btn('Reassign', reassign),
    !o.task.processPaused && o.task.return && btn(o.task.returnAll ? 'Return to everyone' : 'Return to group', () => change('return')),
    o.task.deadline && dueNote(o.task.deadline));
  shell(active, [src.kind === 'recordList' ? h('div', { class: 'btn-row' }, actions, listDownloads(o)) : actions, box], o.title);
  live = runScreen(box, o, { go: nav('/papillon/suite/records'), done: (next, r) => { if (!stoppedNote(r)) toast(done); go(next ? '/papillon/suite/tasks/' + next : '/papillon/suite/'); } });
  guardForm();
}
function actionBar(list, src, after) {
  return list?.length ? h('div', { class: 'btn-row' }, list.map(a => btn(a.title, async () => {
    const box = h('div', { class: 'screen' }), o = await stay(api('POST', 'screen', { kind: 'start', model: a.target, action: a.uuid, ...src }));
    const d = dialog(a.title, box, [], 'big'), s = runScreen(box, o, { go: nav('/papillon/suite/records'), chain: t => { d.el.querySelector('h2').textContent = t; }, done: (_, result) => { d.close(); if (!stoppedNote(result)) toast(`${a.title}: done`); after(result); } });
    d.el.addEventListener('close', () => s.stop());
  }, 'primary'))) : null;
}
async function record([type, id, view], base) {
  const b = base || '/papillon/suite/records', key = type !== 'papillon-user' && /^\d+$/.test(id) ? +id : id, box = h('div', { class: 'screen' });
  const left = visit();
  let o;
  try { o = await api('POST', 'screen', { kind: 'record', type, id: key, view }); }
  catch (e) {
    left();
    if (!base || ![400, 403, 404].includes(e.code)) throw e;
    const title = 'Record unavailable';
    return { title, body: [h('h1', {}, title), h('p', {}, 'This record may have been removed or you may not have permission to see it.'), link(base, 'Back to the page')] };
  }
  left();
  const vs = o.record.views, here = `${base ? base + '/record' : b}/${enc(type)}/${enc(id)}`;
  const history = h('section', {}), update = record => {
    history.hidden = !record.history;
    fill(history, record.history && h('h2', {}, 'History'), record.history && historyPages({ events: record.history, more: record.more }, page => screen.history('', page)));
  };
  update(o.record);
  const panel = h('div', {}), discussion = h('details', { ontoggle: () => {
    if (discussion.open && !panel.children.length) news({ type, id }, panel).catch(e => fill(panel, e.message));
  } }, h('summary', {}, 'News'), panel);
  const { hex, dark } = brand(), color = hex(o.record.headerColor);
  const style = color ? { backgroundColor: color, padding: '1rem', color: dark(color) ? '#fff' : '#111' } : {};
  const body = [h('div', { class: 'head', style }, h('h1', { style: { color: 'inherit' } }, o.title), actionBar(o.record.actions, { recordType: type, id: key }, result => go(result.recordGone ? (base || b + '/' + enc(type)) : location.pathname, true))),
    vs.length > 1 && h('div', { class: 'tabs record-views' }, h('div', { role: 'tablist', 'aria-label': 'Record views', onkeydown: e => {
      const i = [...e.currentTarget.children].indexOf(e.target);
      const next = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: vs.length - 1 }[e.key];
      if (next == null) return;
      e.preventDefault();
      e.target.tabIndex = -1;
      const tab = e.currentTarget.children[(next + vs.length) % vs.length];
      tab.tabIndex = 0; tab.focus();
    } }, vs.map((v, i) => h('button', { type: 'button', role: 'tab', tabindex: (view ? v.url === view : !i) ? 0 : -1, 'aria-selected': String(view ? v.url === view : !i), onclick: () => go(`${here}/${enc(v.url)}`) }, v.name)))), box, history, type !== 'papillon-user' && discussion];
  if (!base) shell('home', body, o.title);
  const screen = runScreen(box, o, { go: nav(b), record: update, done: () => {} });
  live = screen;
  return { body, title: o.title };
}
/**
 * A site's navigation around a page: a header bar in one of three styles, or a sidebar.
 * `o.page` is the open page, `o.href(url)` its address, and `o.me` the signed-in person's menu.
 */
export function siteFrame(s, o, body) {
  const { hex, dark } = brand(), st = s.style, side = st.layout === 'SIDEBAR', look = side ? 'side' : { STYLE2: 'mercury', STYLE3: 'oxygen' }[st.nav] || 'helium', bg = hex(st.headerBackgroundColor) || { side: '#2a3445', mercury: '#0f203a', oxygen: '#343a40', helium: '#46708c' }[look], on = hex(st.selectedColor) || (look === 'helium' ? '#ffffff' : '#1d659c'), own = s.logo && !/^SYSTEM_/.test(s.logo);
  const title = p => st.pageCase === 'UPPERCASE' ? p.name.toUpperCase() : p.name;
  const item = p => { const here = p.url === o.page, a = o.href ? h('a', { href: o.href(p.url), title: p.name }) : link(`${o.base}/page/${enc(p.url)}`); fill2(a, p.icon && pageIcon(p.icon), h('span', {}, title(p))); if (here) a.setAttribute('aria-current', 'page'); return a; };
  const contains = p => p.children ? p.children.some(contains) : p.url === o.page;
  const group = p => {
    const here = contains(p);
    // Keep the menu at the header button so deep groups fit on narrow screens.
    const menu = (current, parents) => popMenu(b, [
      ...(parents.length ? [['arrow-left', 'Back to ' + title(parents.at(-1)), () => menu(parents.at(-1), parents.slice(0, -1))], null] : []),
      ...current.children.map(c => c.children ? ['folder', title(c), () => menu(c, [...parents, current])]
        : [contains(c) ? 'check' : null, title(c), () => go(o.base + '/page/' + enc(c.url))])
    ]);
    const b = h('button', { type: 'button', 'aria-haspopup': side ? null : 'menu', 'aria-expanded': side ? String(here) : null,
      class: here ? 'here' : '', onclick: () => {
        if (!side) return menu(p, []);
        sub.hidden = !sub.hidden;
        b.setAttribute('aria-expanded', String(!sub.hidden));
      } }, p.icon && pageIcon(p.icon), h('span', {}, title(p)), icon('chevron-down'));
    const sub = side && h('div', { class: 'sub-pages', hidden: !here }, p.children.map(child => child.children ? group(child) : item(child)));
    return [b, sub];
  };
  const logo = h('img', { src: own ? '/papillon/suite/api/documents/' + enc(s.logo) : '/papillon/suite/static/logo.svg', alt: s.showName ? '' : s.name }), home = o.href ? h('a', { href: '#', class: 'site-logo' }) : link(o.base, ''); home.className = 'site-logo'; fill2(home, logo, s.showName && h('strong', {}, s.name));
  return h('div', { class: `site s-${look}${dark(bg) ? '' : ' light'}`, style: { backgroundColor: hex(st.pageBackground), '--loading': hex(st.loadingColor), '--bar': bg, '--bar-ink': dark(bg) ? '#fff' : '#1c1a27', '--sel': on, '--sel-ink': dark(on) ? '#fff' : '#1c1a27' } }, h('header', { class: 'site-bar' }, home, h('nav', { 'aria-label': 'Pages' }, s.pages.map(p => p.children ? group(p) : item(p))), h('div', { class: 'site-end' }, s.tasks != null && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Tasks: ${s.tasks}`, title: 'Tasks', onclick: o.tasks }, icon('check'), s.tasks > 0 && h('span', { class: 'badge' }, s.tasks)), o.me)), h('div', { class: 'site-body' }, body));
}
const fill2 = (e, ...k) => e.replaceChildren(...k.flat().filter(Boolean));
async function site([stub, ...r]) {
  const here = visit(), s = await api('GET', 'site/' + enc(stub)), base = '/papillon/suite/sites/' + enc(stub), leaves = pages => pages.flatMap(p => p.children ? leaves(p.children) : [p]);
  const flat = leaves(s.pages), all = flat.concat(s.unlisted || []), me = all.find(p => p.url === r[1]);
  here();
  if (r[0] !== 'page' && flat[0]) return go(`${base}/page/${enc(flat[0].url)}`, true);
  const page = r[0] === 'page' ? r[1] : null; let body, title = s.name;
  const at = `${base}/page/${enc(page ?? '')}`;
  if (!page) body = h('p', { class: 'empty' }, 'This site has no pages you can see.');
  else if (!me) body = h('p', { class: 'empty' }, 'This page isn’t available.');
  else if (r[2] === 'record') ({ body, title } = await record(r.slice(3), at));
  else {
    const box = h('div', { class: 'screen' }), o = await api('POST', 'screen', { kind: 'page', site: stub, page, params: Object.fromEntries(new URLSearchParams(location.search)) });
    here();
    title = o.title;
    const bar = o.record && actionBar(o.record.actions, { recordType: o.record.type }, () => go(at, true));
    // Keep the fallback outside the screen so it cannot affect component spacing.
    const heading = !o.record && h('h1', { class: 'sr' }, o.title || me.name);
    body = [heading || h('div', { class: 'head' }, h('h1', {}, o.title), bar, listDownloads(o)), box];
    live = runScreen(box, o, {
      drawn: () => { if (heading) heading.hidden = !!box.querySelector('h1, [role="heading"][aria-level="1"]'); },
      go: nav(at, { page: n => { const p = all.find(x => x.name === n || x.url === n); if (p) go(`${base}/page/${enc(p.url)}`); } }), chain: t => { document.title = `${t} · ${s.name}`; }, done: () => { toast('Sent'); go(`${base}/page/${enc(flat.find(p => p.url !== page)?.url ?? page)}`); } });
  }
  const b = brand(s.style), tasks = async () => { const d = await stay(api('GET', 'home')); dialog('Tasks', [processAlerts(d), taskList(d.tasks)], [], 'mid'); };
  mount(h('div', { class: 'site-root ' + b.cls, style: b.vars }, siteFrame(s, { page, base, me: account(s.style), tasks: act(tasks) }, h('main', {}, h('div', { class: 'page-' + (me?.width || 'wide').toLowerCase() }, body)))), title === s.name ? title : title + ' · ' + s.name);
  guardForm();
  const fav = document.querySelector('link[rel=icon]'); if (fav) fav.href = s.favicon && !/^SYSTEM_/.test(s.favicon) ? '/papillon/suite/api/documents/' + enc(s.favicon) : '/papillon/suite/static/logo.svg';
}
