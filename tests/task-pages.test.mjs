import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../web/run.js', import.meta.url), 'utf8');

const core = readFileSync(new URL('../web/core.js', import.meta.url), 'utf8');

test('Home restores the submitted task search and page for the same account', async () => {
  const session = { user: { username: 'lee', role: 'user' } };
  const location = new URL('https://example.test/suite/'), storage = new Map();
  const history = {
    replaceState(state, _, path) { this.state = state; location.href = new URL(path, location); },
    pushState(...args) { this.replaceState(...args); }
  };
  const go = runInNewContext(core.slice(core.indexOf('export function go('), core.indexOf('let shown')).replace('export ', '') + '\ngo',
    { history, location, canLeave: () => true, route() {} });
  let panel, params, delay, id = 0;
  const h = (tag, props, ...kids) => ({ tag, ...props, kids });
  const reload = () => runInNewContext(source.slice(source.indexOf('const taskSize'), source.indexOf('export async function portal')) + '\nhome', {
    history, restate: (state, url) => history.replaceState(state, '', url), location, URL, uid: () => ++id + '-', sessionStorage: {
      getItem: k => storage.get(k), setItem: (k, v) => storage.set(k, v)
    },
    session, URLSearchParams, h, visit: () => () => {}, act: f => f, stay: p => p,
    shell: () => {}, listTable: () => {}, btn: (label, click, cls, props) => ({ label, click, ...props }),
    fill: (box, ...kids) => { panel = kids; },
    api: async (method, path) => {
      params = Object.fromEntries(new URLSearchParams(path.split('?')[1]));
      if (params.q === 'stale') await new Promise(resolve => { delay = resolve; });
      return { tasks: [], moreTasks: !params.offset, reports: [], sites: [], mentions: [] };
    }
  });
  const home = reload();
  await home();
  const form = panel[1], [q, priority, late, sort] = form.kids;
  q.value = 'stale';
  const slow = form.onsubmit({ preventDefault() {} });
  q.value = 'A & B';
  priority.value = '0';
  late.kids[0].checked = true;
  sort.value = 'deadline';
  await form.onsubmit({ preventDefault() {} });
  assert.equal(panel[2].kids[0].disabled, true);
  await panel[2].kids[2].click();
  delay();
  await slow;
  assert.equal(panel[1].kids[0].value, 'A & B');
  assert.equal(location.search, '?priority=0&overdue=true&sort=deadline&page=2');
  assert.equal(JSON.stringify(history.state).includes('A & B'), false);
  assert.equal(JSON.parse(storage.get('pp-list-' + history.state.taskList)).q, 'A & B');
  const back = [history.state, '', location.href];
  go('/suite/tasks/3');
  go('/suite/tasks/4');
  go('/suite/');
  assert.equal(location.href, back[2]);
  await reload()();
  assert.equal(params.q, 'A & B');
  await panel[1].kids.at(-1).click();
  assert.equal(location.search, '');
  history.replaceState(...back);
  await reload()();
  assert.deepEqual(params, { size: '50', offset: '50', q: 'A & B', priority: '0', overdue: 'true', sort: 'deadline' });
  assert.equal(panel[1].kids[0].value, 'A & B');
  assert.equal(panel[2].kids[2].disabled, true);
  await panel[2].kids[0].click();
  assert.equal(params.offset, '0');
  session.user.username = 'sam';
  await home();
  assert.equal(params.q, undefined);
  history.replaceState({}, '', back[2]);
  await home();
  assert.equal(params.q, undefined);
  assert.equal(params.offset, '50');
  history.replaceState({}, '', '/suite/?page=99999999999&priority=9&sort=bad&overdue=no');
  await home();
  assert.deepEqual(params, { size: '50' });
});

test('discarding a quick task needs confirmation and preserves edits on a conflict', async () => {
  let allowed = false, answer = false, conflict = true, guard, changed, cancel;
  const calls = [];
  const lone = runInNewContext('let live;\n' + source.slice(source.indexOf('const nav ='), source.indexOf('function actionBar')) + '\nlone', {
    h: () => ({}), visit: () => () => {}, shell() {}, runScreen: () => ({ unsent: true }),
    setGuard: f => { guard = f; }, go: path => calls.push(path),
    btn: (label, click) => { if (label === 'Cancel task') cancel = click; },
    confirmBox: title => { assert.equal(title, 'Cancel this task?'); return answer; },
    dialog: title => { changed = title; },
    api: async (method, path) => {
      if (path === 'screen') return { task: { cancel: allowed } };
      calls.push([method, path]);
      if (conflict) throw Object.assign(new Error('Already finished'), { code: 409 });
    }
  });
  await lone({ kind: 'task', id: 5 });
  assert.equal(cancel, undefined);
  allowed = true;
  await lone({ kind: 'task', id: 6 });
  await cancel();
  assert.deepEqual(calls, []);
  assert.equal(guard(), true);
  answer = true;
  await cancel();
  assert.equal(changed, 'Task changed');
  assert.equal(guard(), true);
  assert.deepEqual(calls, [['POST', 'tasks/6/cancel']]);
  conflict = false;
  await cancel();
  assert.equal(guard, null);
  assert.equal(calls.at(-1), '/suite/');
});
