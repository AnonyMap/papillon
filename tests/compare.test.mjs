import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

// Load the comparison without starting the Designer router.
const source = readFileSync(new URL('../web/views.js', import.meta.url), 'utf8');
const { changesBetween, comparisonRows } = runInNewContext(
  source.slice(source.indexOf('function changesBetween('), source.indexOf('async function compareVersions(')) +
  '\n({ changesBetween, comparisonRows })', {
    h: (tag, props, ...children) => ({ ...props, children }), many: n => String(n)
  });
const titles = (a, b) => Array.from(changesBetween(a, b), c => c.title);

test('a saved record retains its fields when XML properties arrive in another order', () => {
  const a = { kind: 'recordType', data: { fields: [{ name: 'Key', type: 'Integer' }] } };
  const b = { kind: 'recordType', data: { fields: [{ type: 'Integer', name: 'Key' }] } };
  assert.deepEqual(titles(a, b), []);
  b.data.fields.push({ name: 'Unit' });
  assert.deepEqual(titles(a, b), ['Added field “Unit”']);
  assert.deepEqual(titles(b, a), ['Removed field “Unit”']);
});

test('steps match by identity and distinguish a new path from a new step', () => {
  const a = { kind: 'processModel', data: {}, model: { nodes: [{ id: 0, name: 'Start', to: [] }] } };
  const b = structuredClone(a);
  b.model.nodes[0].to.push({ to: 2 });
  b.model.nodes.push({ name: 'Finish', id: 2 });
  assert.deepEqual(titles(a, b), ['Changed step “Start” (outgoing paths)', 'Added step “Finish”']);
});

test('rule and interface comparisons align an insertion without marking the following line', () => {
  for (const kind of ['rule', 'interface']) {
    const a = { kind, data: { definition: '1 +\n2' } }, b = { kind, data: { definition: '1 +\n3 +\n2' } };
    const rows = comparisonRows(changesBetween(a, b)[0]);
    assert.equal(rows.length, 3);
    assert.equal(rows[1].children[1].children[0], '+ 3 +');
    assert.equal(rows[2].children[0], '  2');
  }
});

test('Versions includes decision rows and access changes', () => {
  const a = { kind: 'decision', data: { roles: {} }, table: { rows: [[1]] } };
  const b = { ...a, data: { roles: { viewer: { all: true } } }, table: { rows: [[2]] } };
  assert.deepEqual(titles(a, b), ['Changed permissions', 'Changed decision table']);
});
