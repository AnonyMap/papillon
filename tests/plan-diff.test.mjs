import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { comparePlans } from '../web/plan-diff.js';

const plan = () => JSON.parse(readFileSync(new URL('plan.json', import.meta.url)));

test('review leaves both plans alone, can keep every item or take everything', () => {
  const a = plan(), b = plan();
  b.records.reverse();
  b.records[0].fields.splice(2, 1);
  b.records[1].fields.push({ name: 'label', type: 'Text' });
  b.processes[0].steps[1].name = 'Inspect';
  b.processes[0].steps.reverse();
  b.pages.splice(1, 1);
  b.personas[0] = 'Team';
  b.questions = ['New question'];
  b.assumptions = [];
  const copy = structuredClone(b);
  const diff = comparePlans(a, b);
  assert.deepEqual(diff.result(), b);
  assert.ok(diff.changes.some(c => c.title.includes('Renamed Check ticket → Inspect')));
  assert.ok(diff.changes.some(c => c.title.includes('Removed estimate')));
  assert.ok(diff.changes.some(c => c.title.includes('Added label')));
  diff.changes.forEach(c => { c.keep = true; });
  assert.deepEqual(diff.result(), a);
  diff.result().records[0].fields.length = 0;
  assert.deepEqual(a, plan());
  assert.deepEqual(b, copy);
});

test('multiple independent changes within one record', () => {
  const a = plan(), b = plan();
  b.records[1].name = 'Repair';
  b.records[1].fields[0].name = 'subject';
  b.records[1].fields[1].type = 'Text';
  b.records[1].fields.pop();
  const diff = comparePlans(a, b);
  assert.equal(diff.changes.length, 4);
  diff.changes.find(c => c.title.endsWith('Removed due')).keep = true;
  diff.changes.find(c => c.title.endsWith('Ticket → Repair')).keep = true;
  const accepted = diff.result();
  assert.equal(accepted.records[1].name, 'Ticket');
  assert.equal(accepted.records[1].fields[0].name, 'subject');
  assert.equal(accepted.records[1].fields[1].type, 'Text');
  assert.equal(accepted.records[1].fields.at(-1).name, 'due');
});

test('property order alone is immaterial', () => {
  const b = plan();
  b.records[0].fields[0] = { type: 'Text', name: 'title' };
  assert.deepEqual(comparePlans(plan(), b).changes, []);
});

test('keeping names preserves relationships, task assignments and sample values', () => {
  const b = plan();
  b.records[0].name = b.records[1].fields[1].references = 'Room';
  b.records[0].fields[0].name = 'roomTitle';
  b.records[0].rows = [{ roomTitle: 'Updated' }];
  b.personas[0] = b.processes[0].steps[1].persona = 'Owners';
  const diff = comparePlans(plan(), b);
  for (const c of diff.changes) c.keep = c.title.includes('Renamed');
  const expected = plan();
  expected.records[0].rows[0].title = 'Updated';
  assert.deepEqual(diff.result(), expected);
});
