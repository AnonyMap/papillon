// The sample's back end: PostgreSQL (PGlite) and the Papillon server, both WebAssembly, in one worker.
// One SharedWorker serves every tab. Browsers without it get a worker for a single tab.
import { PGlite } from './pglite/index.js';

const STORE = 'papillon-sample', te = new TextEncoder(), td = new TextDecoder();
let db, module, server, answer, starting, line = Promise.resolve(), saved, ticks = 0;

// PGlite looks for a file that isn't there when its storage is new, and leaves that unhandled
self.addEventListener('unhandledrejection', e => { if (e.reason?.name === 'ErrnoError' && e.reason.errno === 44) e.preventDefault(); });
// The few operating system calls that Rust's standard library makes. There are no files
const ENV = { PAPILLON_NODE_NAME: 'this-browser', PAPILLON_SECRET_KEY: 'browser-sample-only-nothing-secret', PAPILLON_DB_HOST: 'this page', PAPILLON_SERVER_URL: self.location.origin + new URL('.', self.location).pathname.replace(/\/$/, '') };
function system(get) {
  const view = () => new DataView(get().memory.buffer), bytes = (p, n) => new Uint8Array(get().memory.buffer, p, n), env = Object.entries(ENV).map(([k, v]) => te.encode(`${k}=${v}\0`));
  const known = {
    random_get: (p, n) => { for (let i = 0; i < n; i += 65536) crypto.getRandomValues(bytes(p + i, Math.min(65536, n - i))); return 0; },
    clock_time_get: (id, _, p) => { view().setBigUint64(p, BigInt(Math.round((id ? performance.now() : Date.now()) * 1e6)), true); return 0; },
    environ_sizes_get: (n, size) => { view().setUint32(n, env.length, true); view().setUint32(size, env.reduce((a, e) => a + e.length, 0), true); return 0; },
    environ_get: (list, p) => { for (const e of env) { view().setUint32(list, p, true); bytes(p, e.length).set(e); list += 4; p += e.length; } return 0; },
    fd_write: (fd, p, n, out) => {
      let t = '', size = 0;
      for (let i = 0; i < n; i++) { const a = view().getUint32(p + i * 8, true), l = view().getUint32(p + i * 8 + 4, true); t += td.decode(bytes(a, l).slice()); size += l; }
      if (t.trim()) (fd === 2 ? console.error : console.debug)(t.trimEnd());
      view().setUint32(out, size, true); return 0;
    },
    proc_exit: c => { throw new Error('the server stopped with code ' + c); },
  };
  return new Proxy(known, { get: (_, k) => known[k] || (() => 8 /* no such file */) });
}
async function boot() {
  let out = new Uint8Array();
  const sys = system(() => it.exports), it = new WebAssembly.Instance(module, {
    wasi_snapshot_preview1: Object.fromEntries(WebAssembly.Module.imports(module).filter(i => i.module !== 'papillon').map(i => [i.name, sys[i.name]])),
    papillon: {
      pg_send: (p, n) => { out = db.execProtocolRawSync(new Uint8Array(it.exports.memory.buffer, p, n).slice()); return out.length; },
      pg_take: p => new Uint8Array(it.exports.memory.buffer, p, out.length).set(out),
    },
  });
  it.exports._initialize();
  server = it.exports;
}
/** Hands one request to the server. Everything in here is synchronous, so requests can't overlap. */
function call(head, body = new Uint8Array()) {
  const h = te.encode(JSON.stringify(head)), n = 4 + h.length + body.length, p = server.alloc(n);
  new DataView(server.memory.buffer).setUint32(p, h.length, true);
  new Uint8Array(server.memory.buffer, p + 4).set(h); new Uint8Array(server.memory.buffer, p + 4 + h.length).set(body);
  const r = server.request(p, n) >>> 0, v = new DataView(server.memory.buffer), size = v.getUint32(r, true), hl = v.getUint32(r + 4, true);
  const all = new Uint8Array(server.memory.buffer, r, size).slice();
  return { ...JSON.parse(td.decode(all.subarray(8, 8 + hl))), body: all.subarray(8 + hl) };
}
async function safe(head, body) {
  try { return call(head, body); } catch (e) {
    // A crash leaves the server's memory in an unknown state, so start a new one. The data is in PostgreSQL
    console.error(e); try { await db.exec('rollback'); } catch { /* no transaction was open */ } await boot();
    return { code: 500, headers: [['content-type', 'application/json']], body: te.encode(JSON.stringify({ error: 'Something went wrong in the sample. The browser console has the details' })) };
  }
}
const must = r => { if (r.code !== 200) throw new Error(JSON.parse(td.decode(r.body)).error); };
/** Copies the data to the browser's own storage, if anything was written. A reload can end this worker at any moment, so this happens before answering. */
const save = async () => {
  try { const at = (await db.query('select pg_current_wal_insert_lsn()::text as at')).rows[0].at; if (at !== saved) { await db.syncToFs(); saved = at; } } catch (e) { console.error('Couldn’t save', e); }
};

async function open(say) {
  say('Downloading Papillon and PostgreSQL…');
  module = await WebAssembly.compileStreaming(fetch(new URL('./papillon.wasm', import.meta.url))).catch(async () => WebAssembly.compile(await (await fetch(new URL('./papillon.wasm', import.meta.url))).arrayBuffer()));
  const run = async where => { db = await PGlite.create(where); await boot(); say('Adding the sample application…'); must(call({ do: 'sample' })); await save(); };
  say('Starting PostgreSQL…');
  try { await run('idb://' + STORE); } catch (e) {
    // Old or damaged data, or a private window without storage
    console.warn('Starting afresh:', e); try { await db?.close(); } catch { /* it never opened */ } await wipe();
    try { await run('idb://' + STORE); } catch (e2) { console.warn('Without storage:', e2); await run('memory://'); }
  }
  say('Ready');
  setInterval(() => { line = line.then(async () => { must(await safe({ do: 'work', beat: ++ticks % 6 === 0 })); await save(); }).catch(e => console.error(e)); }, 3000);
}
const wipe = () => new Promise(ok => { const r = indexedDB.deleteDatabase('/pglite/' + STORE); r.onsuccess = r.onerror = r.onblocked = () => ok(); });

const ports = new Set(); let last = '';
const tell = t => { last = t; for (const p of ports) p.postMessage({ status: t }); };
function connect(port) {
  ports.add(port);
  if (last) port.postMessage({ status: last });
  port.onmessage = async ({ data: m }) => {
    try {
      // Only one worker may have the data open. This waits for the one before a reload to go away
      starting ||= new Promise((ok, no) => { const t = setTimeout(() => tell('The sample is open in another tab. Close that one to use it here.'), 4000); navigator.locks.request(STORE, () => { clearTimeout(t); return new Promise(() => open(tell).then(ok, no)); }); });
      await starting;
      if (m.reset) { await line; await db.close(); await wipe(); ports.forEach(p => p.postMessage({ reset: true })); starting = null; return self.close(); }
      if (m.head) { const run = async () => { const r = await safe(m.head, m.body); await save(); return r; }, r = await (line = line.then(run, run)); port.postMessage({ id: m.id, ...r }, [r.body.buffer]); } else port.postMessage({ id: m.id });
    } catch (e) { console.error(e); port.postMessage({ id: m.id, failed: String(e?.message || e) }); }
  };
}
if ('onconnect' in self) self.onconnect = e => connect(e.ports[0]); else connect(self);
