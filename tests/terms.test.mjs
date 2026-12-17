import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { names, term, product, setTerminology } from '../web/terms.js';

test('every product follows the boot setting and defaults safely', () => {
  for (const mode of ['papillon', 'industry', 'unknown']) {
    setTerminology(mode);
    for (const [key, pair] of Object.entries(names)) {
      const expected = pair[mode === 'industry' ? mode : 'papillon'];
      assert.ok(expected.trim(), key);
      assert.notEqual(pair.papillon, pair.industry, key);
      assert.equal(term(key), expected, key);
      assert.equal(product(key), 'Papillon ' + expected, key);
    }
  }
});

test('the review table covers every key with current labels', () => {
  const guide = readFileSync(new URL('../docs/TERMS.md', import.meta.url), 'utf8');
  const rows = guide.split('\n').filter(line => line.startsWith('| `')).map(line => line.split('|').slice(1, -1).map(cell => cell.trim()));
  assert.equal(rows.length, Object.keys(names).length);
  for (const [key, pair] of Object.entries(names)) {
    const row = rows.find(([id]) => id === '`' + key + '`');
    assert.deepEqual(row?.slice(1, 3), [pair.papillon, pair.industry], key);
    assert.ok(row.length === 6 && row.every(Boolean), key);
  }
});
