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

test('step timing checks literal limits without rejecting runtime expressions', () => {
  const check = runInNewContext(editor.slice(editor.indexOf('function timingProblems'), editor.indexOf('export async function modeler')) + 'timingProblems');
  const step = (expr, count, sequential = false) => check({ timers: [], multi: { kind: 4, expr, after: 'count', count, sequential } });
  for (const expr of ['', '= ', '-2', '0', '1.2', '1001']) assert.ok(step(expr, '1').length);
  for (const count of ['', '0', '3', '1.5']) assert.ok(step('2', count).length);
  assert.equal(step('2', '', true).length, 0);
  assert.equal(step('=1000', 'pv!quota').length, 0);
  assert.equal(check({ timers: [{ amounts: [['hours', '0.5']], absolute: '' }] }).length, 0);
  assert.equal(check({ timers: [{ amounts: [['hours', '-1']], absolute: '' }, { amounts: [], absolute: ' ' }], multi: { kind: 2, expr: '' } }).length, 3);
});

test('recurrence validates the interval and limit separately from multi-instance tasks', () => {
  const check = runInNewContext(editor.slice(editor.indexOf('function timingProblems'), editor.indexOf('export async function modeler')) + 'timingProblems');
  const timers = [{ amounts: [['hours', '1']], absolute: '' }];
  const schedule = (every, end, value) => check({ timers, repeat: { amounts: [['minutes', every]], end, value } });
  assert.equal(schedule('5', 'count', '3').length, 0);
  assert.equal(schedule('pv!period', 'condition', 'pv!finished').length, 0);
  assert.equal(schedule('0', 'count', '1.5').length, 2);
  assert.equal(schedule('1', 'date', ' ').length, 1);
  assert.equal(check({ timers, quickTask: true }).length, 1);
});

test('turning off a schedule clears it on Apply without removing the initial delay', () => {
  const source = editor.slice(editor.indexOf('    const delay = again'), editor.indexOf("pages.push(['Start and repeat'")).split('    if (!ROUND')[0];
  const w = { timers: [] };
  const delay = runInNewContext(source + '\ndelay', {
    w, ro: false, h() {}, E() {}, input() {}, field: (label, control) => ({ label, control }),
    select: (options, value, props) => props
  });
  const choose = value => delay(() => {}).find(x => x?.label === 'Repeat on a schedule').control.onchange({ target: { value } });
  choose('count');
  const saved = structuredClone(w);
  assert.equal(saved.repeat.value, '2');
  assert.equal(saved.timers.length, 1);
  choose('');
  assert.equal(saved.repeat.end, 'count');
  Object.assign(saved, w);
  assert.equal(saved.repeat, null);
  assert.equal(saved.timers.length, 1);
});
