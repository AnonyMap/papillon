import test from 'node:test';
import assert from 'node:assert/strict';
import { datePage } from '../web/insight-dates.js';

test('92 UTC days fit exactly, including February 29', () => {
  assert.deepEqual(datePage('2024-01-01', '2024-04-01', 0), { from: '2024-01-01', to: '2024-04-01', pages: 1 });
  assert.deepEqual(datePage('2024-01-01', '2024-04-02', 1), { from: '2024-04-02', to: '2024-04-02', pages: 2 });
});

test('a year of pages has no gaps or repeated days', () => {
  const seen = [];
  for (let i = 0; i < 4; i++) {
    const page = datePage('2025-01-01', '2025-12-31', i);
    assert.equal(page.pages, 4);
    const start = Date.parse(page.from), end = Date.parse(page.to);
    assert.ok(end - start <= 91 * 86400000);
    for (let t = start; t <= end; t += 86400000) seen.push(t);
  }
  assert.deepEqual(seen, Array.from({ length: 365 }, (_, i) => Date.UTC(2025, 0, i + 1)));
});

test('empty dates, reversed ranges and pages outside the selection are refused', () => {
  assert.equal(datePage('', '2024-01-01', 0), null);
  assert.equal(datePage('2024-01-02', '2024-01-01', 0), null);
  assert.equal(datePage('9998-12-31', '9998-12-31', 1), null);
});
