// Runs before Papillon's own pages in the sample: starts the back end in a worker and sends requests to it instead of the network.
const BASE = new URL('.', import.meta.url).pathname.replace(/\/$/, ''), SERVED = new RegExp('^' + BASE + '/suite/(api|portal-api|webapi|deployment-management)/'), KEY = 'papillon-sample-session';
const BC = '/suite/sites/compliance', CM = '/suite/sites/cases', PEOPLE = {
  ana: ['Ana', 'asks for equipment', '/suite/', 'Equipment Requests'], ben: ['Ben', 'approves requests', '/suite/'], dee: ['Dee', 'builds the applications', '/suite/design'], admin: ['Admin', 'runs the system', '/suite/admin'],
  carla: ['Carla', 'schedules inspections, checks fixes', BC, 'Building Compliance'], ivan: ['Ivan', 'carries out inspections', BC], sam: ['Sam', 'manages three buildings', BC], erin: ['Erin', 'reviews structural problems', BC], fred: ['Fred', 'reviews fire safety', BC],
  ira: ['Ira', 'monitors arrivals', '/suite/sites/tide', 'Tideworks'],
  ellis: ['Ellis', 'files invoices', '/suite/sites/ledger', 'Ledger Lane'], remy: ['Remy', 'checks deliveries', '/suite/sites/county', 'Dispatch'],
  val: ['Val', 'awards grants', '/suite/sites/grants', 'Common Ground'], jo: ['Jo', 'scores public benefit', '/suite/'], lou: ['Lou', 'reviews budgets', '/suite/'],
  rita: ['Rita', 'opens cases', '/suite/sites/requests', 'Case Management'], nate: ['Nate', 'works cases, North team', CM], wendy: ['Wendy', 'works cases, Maintenance', CM], maria: ['Maria', 'sets up Buildings cases', '/suite/sites/case-setup'] };
const el = (t, p, ...c) => { const e = Object.assign(document.createElement(t), p); e.append(...c); return e; };

const waiting = new Map(), status = el('p', { role: 'status', textContent: 'Starting…' }); let port, n = 0;
const heard = ({ data: m }) => {
  if (m.status) status.textContent = m.status;
  if (m.reset) { localStorage.removeItem(KEY); sessionStorage.clear(); location.href = BASE + '/'; }
  const w = waiting.get(m.id); if (!w) return;
  waiting.delete(m.id); m.failed ? w[1](new Error(m.failed)) : w[0](m);
};
const send = (m, move = []) => new Promise((ok, no) => { waiting.set(++n, [ok, no]); port.postMessage({ id: n, ...m }, move); });
function start() {
  const url = new URL('./worker.js', import.meta.url), o = { type: 'module', name: 'papillon-sample' };
  if (window.SharedWorker) { const w = new SharedWorker(url, o); port = w.port; w.onerror = e => fail(e.message); } else { port = new Worker(url, o); port.onerror = e => fail(e.message); }
  port.onmessage = heard;
}
const fail = m => { for (const [, no] of waiting.values()) no(new Error(m || 'The sample’s worker didn’t start')); waiting.clear(); };

/** Answers a request for the server. Cookies are kept here, because a page can't set an HttpOnly one. */
async function answer(req) {
  const u = new URL(req.url), headers = [...req.headers].filter(h => h[0] !== 'cookie'), s = localStorage.getItem(KEY), parts = []; let body = new Uint8Array();
  if (s) headers.push(['cookie', 'papillon_session=' + s]);
  headers.push(['host', location.host]);
  if (/^multipart\/form-data/.test(req.headers.get('content-type') || '')) {
    const b = []; for (const [name, v] of await req.formData()) { const d = new Blob([v]); parts.push({ name, file: v.name ?? null, size: d.size }); b.push(d); }
    body = new Uint8Array(await new Blob(b).arrayBuffer());
  } else if (!['GET', 'HEAD'].includes(req.method)) body = new Uint8Array(await req.arrayBuffer());
  const r = await send({ head: { method: req.method, path: u.pathname.slice(BASE.length), query: u.search.slice(1), headers, parts }, body }, [body.buffer]);
  const c = r.headers.find(h => h[0] === 'set-cookie')?.[1].match(/papillon_session=([^;]*)/);
  if (c) c[1] ? localStorage.setItem(KEY, c[1]) : localStorage.removeItem(KEY);
  return r;
}
const network = window.fetch.bind(window);
window.fetch = async (a, b) => {
  const req = new Request(a, b); if (new URL(req.url).origin !== location.origin || !SERVED.test(new URL(req.url).pathname)) return network(a, b);
  const r = await answer(req); return new Response([204, 304].includes(r.code) ? null : r.body, { status: r.code, headers: r.headers.filter(h => h[0] !== 'set-cookie') });
};
// Pictures and downloads don't go through fetch. The service worker passes them back here
navigator.serviceWorker?.addEventListener('message', async e => { const p = e.ports[0]; try { const r = await answer(new Request(e.data.url)); p.postMessage(r, [r.body.buffer]); } catch (x) { p.postMessage({ code: 500, headers: [], body: String(x) }); } });

const signIn = async who => { const r = await fetch(BASE + '/suite/api/login', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ username: who, password: 'papillon-demo' }) }); if (!r.ok) throw new Error((await r.json()).error); };
async function bar() {
  const r = await fetch(BASE + '/suite/api/me'), me = r.ok ? (await r.json()).user.username : null, go = who => async () => { await signIn(who); location.href = BASE + PEOPLE[who][2]; };
  const reset = el('button', { type: 'button', textContent: 'Start again', title: 'Delete your changes and reload the sample', onclick: () => { if (confirm('Delete everything you changed in this sample?')) send({ reset: true }).catch(() => {}); } });
  const d = el('details', { className: 'sample-bar' }, el('summary', {}, el('b', { textContent: 'Sample' }), me ? ` as ${PEOPLE[me]?.[0] || me}` : ''),
    el('div', {}, el('p', { textContent: 'This is the real Papillon, running inside your browser. Nothing you do leaves it. Email and calls to other systems are off.' }),
      el('div', { className: 'who' }, ...Object.entries(PEOPLE).flatMap(([k, [name, does, , app]]) => { const b = el('button', { type: 'button', onclick: go(k) }, el('b', { textContent: name }), ' ' + does); if (k === me) b.setAttribute('aria-current', 'true'); return app ? [el('h3', { textContent: app }), b] : [b]; })),
      el('footer', {}, reset, el('a', { href: BASE + '/', textContent: 'About' }), el('a', { href: 'https://github.com/AnonyMap/papillon', textContent: 'Source' }))));
  document.body.append(d);
  document.addEventListener('click', e => { if (!d.contains(e.target)) d.open = false; });
}

const cover = el('main', { className: 'sample-start' }, el('img', { src: BASE + '/suite/static/logo.svg', alt: '', width: 72 }), el('h1', { textContent: 'Papillon' }), status, el('p', { className: 'muted', textContent: 'The first visit downloads about 8 MB.' }));
document.querySelector('#app').replaceChildren(cover);
try {
  if (!window.WebAssembly || !navigator.locks) throw new Error('This browser is too old for the sample');
  start();
  navigator.serviceWorker?.register(BASE + '/sw.js', { scope: BASE + '/' }).catch(e => console.warn('Pictures and downloads won’t work:', e));
  await send({});
  const q = new URLSearchParams(location.search), as = q.get('as');
  if (as && PEOPLE[as]) { await signIn(as); q.delete('as'); history.replaceState({}, '', location.pathname + (q.size ? '?' + q : '')); }
  await import(BASE + '/suite/static/core.js');
  await bar();
} catch (e) {
  console.error(e); status.textContent = 'The sample couldn’t start: ' + e.message;
  cover.append(el('p', {}, 'It needs a recent Chrome, Edge, Firefox or Safari. You can also ', el('a', { href: 'https://github.com/AnonyMap/papillon#quick-start', textContent: 'run Papillon yourself' }), '.'));
}
