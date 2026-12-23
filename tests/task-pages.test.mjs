import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../web/run.js', import.meta.url), 'utf8');

test('Home restores the submitted task search and page for the same account', async () => {
  const session = { user: { username: 'lee', role: 'user' } };
  let panel, params;
  const h = (tag, props, ...kids) => ({ tag, ...props, kids });
  const home = runInNewContext(source.slice(source.indexOf('let inbox'), source.indexOf('export async function portal')) + '\nhome', {
    session, URLSearchParams, h, visit: () => () => {}, act: f => f, stay: p => p,
    shell: () => {}, listTable: () => {}, btn: (label, click, cls, props) => ({ label, click, ...props }),
    fill: (box, ...kids) => { panel = kids; },
    api: async (method, path) => {
      params = Object.fromEntries(new URLSearchParams(path.split('?')[1]));
      return { tasks: [], moreTasks: !params.offset, reports: [], sites: [], mentions: [] };
    }
  });
  await home();
  const form = panel[1], [q, priority, late, sort] = form.kids;
  q.value = 'A & B';
  priority.value = '0';
  late.kids[0].checked = true;
  sort.value = 'deadline';
  await form.onsubmit({ preventDefault() {} });
  assert.equal(panel[2].kids[0].disabled, true);
  await panel[2].kids[2].click();
  await home();
  assert.deepEqual(params, { size: '50', offset: '50', q: 'A & B', priority: '0', overdue: 'true', sort: 'deadline' });
  assert.equal(panel[1].kids[0].value, 'A & B');
  assert.equal(panel[2].kids[2].disabled, true);
  await panel[2].kids[0].click();
  assert.equal(params.offset, '0');
  session.user.username = 'sam';
  await home();
  assert.deepEqual(params, { size: '50' });
});
