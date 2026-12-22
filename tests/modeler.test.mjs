import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = name => readFileSync(new URL('../web/' + name + '.js', import.meta.url), 'utf8');
const core = source('core'), editor = source('modeler');
const undo = core.slice(core.indexOf('export function undoStack'), core.indexOf('let n = 0;', core.indexOf('export function undoStack'))).replace('export ', '');
const history = editor.slice(editor.indexOf('  let snapshot;'), editor.indexOf('  const touch ='));

test('redo restores the inserted step and selection even after a selection-only change', () => {
  const m = { nodes: [{ id: 1 }] };
  const context = {
    m, sel: new Set(), flow: null, issues: null, node: id => m.nodes.find(n => n.id === id),
    draw() {}, panel() {}, svg: { querySelector() {}, focus() {} },
    st: { useHistory() {}, touch() {}, historyChanged() {} }
  };
  const stack = runInNewContext(undo + history + '\npast', context);
  m.nodes.push({ id: 2 });
  context.sel.add(2);
  stack.record();
  stack.undo();
  assert.equal(m.nodes.length, 1);
  context.sel.add(1);
  stack.record();
  assert.equal(stack.canRedo, true);
  stack.redo();
  assert.equal(m.nodes.length, 2);
  assert.deepEqual([...context.sel], [2]);
});
