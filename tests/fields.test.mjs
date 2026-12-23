import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../web/render.js', import.meta.url), 'utf8');
const read = runInNewContext(source.slice(source.indexOf('function separators('), source.indexOf('export function entryControl')).replace('export ', '') + '\nfieldValue');

test('dates and wall times must exist', () => {
  assert.equal(read('DateTime', ' 2028-02-29 23:59 ', 'en'), '2028-02-29T23:59');
  assert.equal(read('Time', ' 00:00 ', 'en'), '00:00');
  for (const date of ['2028-02-31', '2027-02-29', '31 February', '2025-13-01']) assert.throws(() => read('Date', date, 'en'), /real date/);
  for (const time of ['25:00', '24:00', '23:60', '99']) assert.throws(() => read('Time', time, 'en'), /23:59/);
  assert.throws(() => read('DateTime', '2028-02-29T25:00', 'en'), /23:59/);
});

test('locale-aware separators preserve magnitude and precision', () => {
  assert.equal(read('Decimal', ' 1.234,56 ', 'de_DE'), '1234.56');
  assert.equal(read('Decimal', '-1 234,56', 'fr-FR'), '-1234.56');
  assert.equal(read('Decimal', '1,234.56', 'en-US'), '1234.56');
  assert.equal(read('Integer', ' 9 007 199 254 740 993 ', 'en'), '9007199254740993');
  assert.equal(read('Decimal', '  ', 'de'), '');
  for (const number of ['1,2,3', '1 23', '1.234,56', '1e3', '-', '123,']) assert.throws(() => read('Decimal', number, 'en'), /number/);
  assert.throws(() => read('Integer', '1,2', 'de'), /whole number/);
});

test('the table name preview trims, lowercases ASCII and replaces each unsupported character once', () => {
  const studio = readFileSync(new URL('../web/studio.js', import.meta.url), 'utf8');
  const name = runInNewContext(studio.slice(studio.indexOf('function databaseName('), studio.indexOf('/** Creates an object,')) + '\ndatabaseName');
  assert.equal(name('  Work Orders-😀42  '), 'work_orders__42');
  assert.equal(name('café.北'), 'caf___');
  assert.equal(name('work_orders_42'), 'work_orders_42');
});

test('an unavailable site record returns to the same page, leaving other errors to the router', async () => {
  const run = readFileSync(new URL('../web/run.js', import.meta.url), 'utf8');
  let code;
  const record = runInNewContext(run.slice(run.indexOf('async function record('), run.indexOf('/**\n * A site')) + '\nrecord', {
    api: async () => { throw Object.assign(Error('Private name'), { code }); },
    visit: () => () => {}, h: (tag, props, text) => text, link: href => href
  });
  const base = '/suite/sites/test/page/my-list', args = ['type', '7'];
  for (code of [400, 403, 404]) {
    const { body } = await record(args, base);
    assert.equal(body.at(-1), base);
    assert.doesNotMatch(body.join(' '), /Private name/);
    await assert.rejects(record(args, null), { code });
  }
  code = 503;
  await assert.rejects(record(args, base), { code });
});
