import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const source = name => readFileSync(new URL('../web/' + name + '.js', import.meta.url), 'utf8');
const h = (tag, props, ...kids) => ({ tag, ...props, kids, focus() {} });

test('package edits keep selections private until Save and only admins can select settings', async () => {
  const views = source('views');
  let boxes, actions, saved, administrator = true;
  const packageBox = runInNewContext(views.slice(views.indexOf('const consoleOptions'), views.indexOf('export async function packages(')) + '\npackageBox', {
    admin: () => administrator, onPage: () => () => {}, toast() {}, field() {}, input: value => h('input', { value }),
    h: (tag, props, ...kids) => {
      const result = h(tag, props, ...kids);
      if (props.type === 'checkbox') boxes.push(result);
      return result;
    },
    dialog: (_, body, buttons) => { actions = Object.fromEntries(buttons); },
    api: async (_, path, body) => { saved = body; }
  });
  const pack = { id: 'p', name: 'Test', adminConsoleSettings: ['branding'] };
  const open = () => { boxes = []; packageBox('app', pack, () => {}); };
  open();
  boxes[1].onchange({ target: { checked: true } });
  actions.Cancel();
  assert.equal(saved, undefined);
  open();
  assert.deepEqual(boxes.map(x => x.checked), [true, false, false, false]);
  boxes[0].onchange({ target: { checked: false } });
  boxes[2].onchange({ target: { checked: true } });
  await actions.Save();
  assert.deepEqual([...saved.adminConsoleSettings], ['css-profiles']);
  administrator = false;
  open();
  assert.equal(boxes.length, 0);
  await actions.Save();
  assert.equal(saved.adminConsoleSettings, undefined);
});

test('import requires fresh inspection after changing either file', async () => {
  const studio = source('studio'), inputs = [];
  let inspect, submit, review;
  const open = runInNewContext(studio.slice(studio.indexOf('export function importBox'), studio.indexOf('// ---- Windows every object')).replace('export ', '') + '\nimportBox', {
    onPage: () => () => {}, dialog() {}, field() {}, fill() {}, table() {}, act: f => f,
    btn: (_, fn) => { inspect = fn; }, FormData: class { append() {} }, setTimeout: fn => fn(),
    h: (tag, props, ...kids) => {
      const result = h(tag, props, ...kids);
      if (tag === 'input') inputs.push(result);
      if (tag === 'button') submit = result;
      return result;
    },
    settingReview: rows => { review = rows; },
    api: async method => method === 'POST' ? { id: '1' } : { summary: {
      objectsExpected: { total: 0 }, settingChanges: [{ name: 'branding' }], problems: { errors: [], warnings: [] }
    } }
  });
  open();
  inputs[0].files = ['a.zip'];
  inputs[1].files = [];
  for (const input of inputs) {
    assert.equal(submit.disabled, true);
    await inspect();
    assert.equal(review[0].name, 'branding');
    assert.equal(submit.disabled, false);
    input.onchange();
  }
  const pending = inspect();
  inputs[0].onchange();
  await pending;
  assert.equal(submit.disabled, true);
});

test('the settings review shows only what differs, in words', () => {
  const core = source('core'), text = x => x == null || x === false ? '' : Array.isArray(x) ? x.map(text).join('') : x.kids ? text(x.kids) : String(x);
  const review = runInNewContext(core.slice(core.indexOf('const SETTING ='), core.indexOf('// Administrative lists are snapshots')).replace('export ', '') + '\nsettingReview', {
    h, table: (_, rows) => h('table', {}, rows.map(r => r.map(text).join(' | ') + '\n'))
  });
  const profile = font => ({ default: 'Paper', profiles: [{ name: 'Paper', font }, { name: 'Same' }] });
  const seen = text(review([
    { name: 'branding', old: { name: 'Here', accentColor: '' }, new: { name: 'There', accentColor: '' }, status: 'CHANGED' },
    { name: 'calendar.early', old: null, new: { name: 'Early', days: [2, 3], holidays: [] }, status: 'CHANGED' },
    { name: 'css-profiles', old: profile('A'), new: profile('B'), status: 'CHANGED' },
    { name: 'export.max-rows', old: '', new: '12', status: 'FAILED', error: 'Too low' },
    { name: 'calendar', old: { days: [1] }, new: { days: [1] }, status: 'UNCHANGED' }
  ]));
  assert.match(seen, /Branding \| Name: Here \| Name: There \| changes/);
  assert.match(seen, /Business calendar Early \| – \| Name: EarlyWorking days: Tue, WedHolidays: \(empty\)/);
  assert.match(seen, /Profile Paper: \{[^}]*"A"/);
  assert.doesNotMatch(seen, /Same"/);
  assert.match(seen, /export.max-rows \| \(empty\) \| 12 \| Too low/);
  assert.match(seen, /same here: Business calendar\./);
  assert.match(text(review([{ name: 'query.max-kb', old: '1024', new: '1024', status: 'SAVE DEFAULT' }])), /1024 \| 1024 \| saves the default/);
});
