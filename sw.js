// Lets the sample's addresses work without a server: any page under /suite/ gets the same document,
// and pictures and downloads are answered by an open page, which asks the worker.
const BASE = new URL('.', self.location).pathname;
self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', e => e.waitUntil(self.clients.claim()));
self.addEventListener('fetch', e => {
  const u = new URL(e.request.url); if (u.origin !== location.origin || e.request.method !== 'GET' || !u.pathname.startsWith(BASE + 'suite')) return;
  const p = u.pathname.slice(BASE.length);
  if (/^suite\/(api|webapi|deployment-management)\//.test(p)) e.respondWith(ask(e));
  else if (e.request.mode === 'navigate') e.respondWith(fetch(BASE + 'suite/index.html'));
});
async function ask(e) {
  const all = await self.clients.matchAll({ type: 'window' }), mine = all.find(c => c.id === e.clientId), order = [mine, ...all.filter(c => c !== mine && new URL(c.url).pathname.startsWith(BASE + 'suite'))].filter(Boolean);
  for (const c of order) {
    const r = await new Promise(ok => { const ch = new MessageChannel(); ch.port1.onmessage = m => ok(m.data); setTimeout(ok, 15000); c.postMessage({ url: e.request.url }, [ch.port2]); });
    if (r) return new Response(r.body, { status: r.code, headers: r.headers.filter(h => h[0] !== 'set-cookie') });
  }
  return new Response('Open the sample first, then try this address again.', { status: 503, headers: { 'content-type': 'text/plain; charset=utf-8' } });
}
