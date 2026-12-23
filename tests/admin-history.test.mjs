import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../web/admin.js', import.meta.url), 'utf8');

for (const list of ['processes', 'audit']) test(list + ' restores only this account’s submitted search and page on Back', async () => {
  const session = { user: { username: 'lee' } };
  const location = new URL('https://example.test/suite/admin/' + list);
  const history = {}, restate = (state, url) => { history.state = state; location.href = url.href; };
  const kept = new Map(), sessionStorage = { getItem: k => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, v) };
  let request, id = 0;
  const h = (tag, props, ...kids) => ({ tag, ...props, kids, focus() {}, querySelector() {} });
  const historyList = runInNewContext(source.slice(source.indexOf('async function historyList'), source.indexOf('const V =')) + '\nhistoryList', {
    uid: () => 'i' + ++id, sessionStorage, restate,
    session, history, location, URL, URLSearchParams, clearTimeout, h, fill() {}, act: f => f, stay: p => p,
    input: value => ({ value }), select: (_, value) => ({ value }), btn: (label, click) => ({ label, click }),
    api: async (_, path) => {
      request = new URL(path, location).searchParams;
      return { rows: [{ body: 'private' }], next: request.has('before') ? null : '123' };
    }
  });
  const open = () => historyList(list, 'name', list === 'processes' ? ['active'] : null, () => []);
  const page = await open(), [form, buttons] = page.kids;
  form.kids[0].value = 'Lee & Co';
  if (form.kids[1]) form.kids[1].value = 'active';
  await form.onsubmit({ preventDefault() {} });
  await buttons.kids[2].click();
  // The history entry outlives the session, so it holds no search text. The tab's storage is cleared on signing out
  assert.ok(!JSON.stringify(history.state).includes('Lee'));
  assert.ok(![...kept.values()].join().includes('private'));
  const restored = await open();
  assert.equal(restored.kids[0].kids[0].value, 'Lee & Co');
  assert.equal(request.get('q'), 'Lee & Co');
  assert.equal(request.get('status'), list === 'processes' ? 'active' : '');
  assert.equal(request.get('before'), '123');
  await restored.kids[1].kids[1].click();
  assert.equal(request.has('before'), false);
  session.user.username = 'sam';
  await open();
  assert.equal(request.get('q'), '');
  session.user.username = 'lee';
  kept.clear();
  await open();
  assert.equal(request.get('q'), '');
});
