import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../web/render.js', import.meta.url), 'utf8');
const h = (tag, props, ...kids) => ({
  tag, ...props, kids, childElementCount: kids.length,
  addEventListener(name, f) { this[name] = f; },
  append(child) { this.kids.push(child); this.childElementCount++; },
  setAttribute(name, v) { this[name] = v; }
});
const variables = runInNewContext(source.slice(source.indexOf('function elapsed('), source.indexOf('function eventAvatar('))
  .replaceAll('export function', 'function') + '\nprocessVariables', {
  h, timeZone: () => 'America/New_York', table: (_, rows) => rows,
  btn: (label, click, cls, props) => h('button', { ...props, click, textContent: label })
});

test('a reader sees local timestamps, calendar days, names and masked raw values', () => {
  const stamp = { $dt: '2026-01-01T03:05:00Z' };
  const [rows, button, raw] = variables({ variables: { pin: '********' }, variableRows: [
    { name: 'stamp', type: 'Date and Time', value: stamp },
    { name: 'day', type: 'Date', value: { $date: '2026-01-01' } },
    { name: 'file', type: 'Document', value: { $obj: 'document', id: 'd1', label: 'Minutes' } },
    { name: 'pin', type: 'EncryptedText', value: '********' }
  ] }).kids;
  assert.match(rows[0][2], /2025/);
  assert.match(rows[1][2], /2026/);
  assert.equal(rows[2][2], 'Minutes');
  assert.equal(rows[3][2], '********');
  assert.equal(raw.hidden, true);
  button.click();
  assert.equal(button['aria-expanded'], 'true');
  assert.equal(JSON.parse(raw.textContent).pin, '********');
  button.click();
  assert.equal(raw.hidden, true);
});

test('a long list from an older server opens once and preserves all items', () => {
  const [rows] = variables({ variables: { numbers: [0, 1, 2, 3, 4, 5] } }).kids;
  const fold = rows[0][2];
  assert.equal(fold.tag, 'details');
  assert.equal(fold.childElementCount, 1);
  fold.open = true;
  fold.toggle();
  fold.toggle();
  assert.equal(fold.childElementCount, 2);
  assert.equal(fold.kids[1].kids[0].length, 6);
  assert.equal(fold.kids[1].kids[0][0].kids[0], '0');
});

const core = readFileSync(new URL('../web/core.js', import.meta.url), 'utf8');
const steps = runInNewContext(core.slice(core.indexOf('export function processSteps(')).replace('export function', 'function') + '\nprocessSteps', {
  h, timeZone: () => 'America/New_York', listTable: (heads, rows) => ({ heads, rows }),
  problemDetails: (detail, result) => ({ detail, result })
});

test('process history distinguishes a failed copy and a handoff, including zero duration', () => {
  const stamp = Date.parse('2026-01-01T03:05:00Z');
  const history = steps({ state: {}, steps: [
    { name: 'Review: pricing', started: stamp, finished: stamp, actor: 'ana', result: 'completed', round: 2,
      handoffs: [{ at: stamp, action: 'task-reassign', by: 'ben', to: 'ana' }] },
    { name: 'Save', started: stamp, finished: stamp + 1250, instance: [2, 3], batch: 6, result: 'error', detail: 'Missing key' }
  ] });
  const [review, save] = history.kids[0].rows;
  assert.equal(review[0][0], 'Review: pricing');
  assert.equal(review[0][1].kids[0], 'Round 2');
  const local = new Intl.DateTimeFormat(undefined, { timeZone: 'UTC', dateStyle: 'short', timeStyle: 'medium' });
  assert.equal(review[2], local.format(new Date('2025-12-31T22:05:00Z')));
  assert.equal(review[4], '0 ms');
  assert.equal(review[5][0], 'ana');
  assert.match(review[5][1].kids.join(''), /ben passed it to ana/);
  assert.match(save[0][1].kids[0], /Copy 2 of 3/);
  assert.equal(save[1][0].detail, 'Missing key');
  assert.equal(save[4], '1.25 s');
});

test('older nodes still show their original error and no invented timestamp', () => {
  const history = steps({ state: { log: [[1, 'error', 'Review: missing key']] } });
  assert.equal(history.heads.length, 2);
  assert.equal(history.rows[0][1].detail, 'Review: missing key');
});
