import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../web/render.js', import.meta.url), 'utf8');
const preset = { name: 'Morning', filters: {}, search: 'east', default: true };

async function open(saved, fail = false) {
  const key = 'pp-grid-["ben",true,["/page","g"]]';
  const storage = new Map([[key, JSON.stringify([preset])]]);
  const calls = [], applied = [], errors = [];
  let selects = 0;
  const render = runInNewContext(source.slice(source.indexOf('function mergeFilters('), source.indexOf('function grid(')) + '\nsavedFilters', {
    session: { user: { username: 'ben' } }, location: { pathname: '/page' },
    localStorage: { getItem: k => storage.get(k), removeItem: k => storage.delete(k) },
    h: () => ({ isConnected: true }), fill() {}, select() { selects++; }, toast: e => errors.push(e),
    api: async (method, path, body) => {
      calls.push(body);
      if (fail && body.presets) throw new Error('offline');
      return body.presets || saved;
    }
  });
  const cx = { defaults: new Set() };
  const redraw = () => render({ '#id': 'g', startIndex: 1 }, cx, [], () => ({}), {}, x => applied.push(x.search));
  redraw();
  redraw();
  await new Promise(resolve => setImmediate(resolve));
  const before = selects;
  redraw();
  const ready = selects > before;
  await new Promise(resolve => setImmediate(resolve));
  return { calls, applied, errors, storage, ready };
}

test('redraw builds the saved dropdown in time for keyboard focus without reapplying the default', async () => {
  const result = await open([preset]);
  assert.equal(result.ready, true);
  assert.deepEqual(result.applied, ['east']);
  assert.equal(result.calls.length, 1);
});

test('first visit imports once, keeps the default and retries safely', async () => {
  const first = await open([]);
  assert.equal(first.calls.length, 2);
  assert.equal(first.calls[1].presets[0].search, 'east');
  assert.deepEqual(first.applied, ['east']);
  assert.equal(first.storage.size, 0);
  const retry = await open([preset]);
  assert.equal(retry.calls.length, 1);
  assert.equal(retry.storage.size, 0);
});

test('failed or conflicting imports leave the local copy intact', async () => {
  for (const result of [await open([], true), await open([{ ...preset, search: 'west' }])]) {
    assert.equal(result.storage.size, 1);
    assert.equal(result.errors.length, 1);
  }
});

test('using a grid cancels a default filter that loads late', () => {
  const send = source.slice(source.indexOf('send: (id, body, picking'), source.indexOf('const frames ='));
  assert.match(send, /if \(body\.grid\) cx\.defaults\.add\(id\);/);
});
