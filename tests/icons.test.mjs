import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

// Exercise the two lookup tables together without starting the browser router.
const source = name => readFileSync(new URL('../web/' + name + '.js', import.meta.url), 'utf8');
const core = source('core').split('// Line icons drawn')[1].split('export const PAGE_ICONS')[0];
const rich = source('render').split('// Additional rich text symbols')[1].split('function rich(v, cx)')[0];
const draw = runInNewContext('//' + core.replace('export function icon', 'function icon') + '\n//' + rich + '\nrichIcon', {
  h: (tag, attrs, child) => ({ ...attrs, querySelector: () => child, getAttribute(k) { return this[k]; }, setAttribute(k, v) { this[k] = v; } }),
});
const path = key => draw(key).querySelector('path').d;
const fallback = path('missing-symbol');

// Optional inventory, without storing vendor documentation or images in the repo.
// curl -fsSL https://docs.appian.com/suite/help/26.12/Appian_Icons.html | node tests/icons.test.mjs --list
if (process.argv.includes('--list')) {
  const html = readFileSync(0, 'utf8').split('id="standard-icons"')[1].split('<h2')[0];
  const keys = new Set(Array.from(html.matchAll(/<li>([a-z0-9-]+)<\/li>/g), m => m[1]));
  assert(keys.has('user') && keys.has('clipboard'), 'Expected the standard icons list');
  const missing = [...keys].filter(k => path(k) === fallback);
  console.error(missing.length + ' of ' + keys.size + ' standard icons use the fallback');
  console.log(missing.join('\n'));
} else {
  test('rich text business symbols have distinct paths and preserve accessible labels', () => {
    const keys = ['clipboard-check', 'file-contract', 'file-import', 'file-export', 'user-shield', 'balance-scale', 'warehouse', 'calculator', 'inbox', 'barcode'];
    assert.equal(new Set([fallback, ...keys.map(path)]).size, keys.length + 1);
    assert.equal(draw('inbox', 'Incoming')['aria-label'], 'Incoming');
    assert.equal(draw('inbox')['aria-hidden'], 'true');
  });

  test('levels, directions and audio controls remain distinguishable', () => {
    const levels = ['empty', 'quarter', 'half', 'three-quarters', 'full'];
    const names = [...levels.flatMap(l => ['thermometer-' + l, 'battery-' + l]),
      ...['left', 'up', 'right', 'down'].map(d => 'caret-square-' + d),
      'volume-mute', 'volume-up', 'volume-down', 'volume-off', 'microphone', 'microphone-slash',
      'align-left', 'align-right', 'align-center', 'align-justify', 'dice-one', 'dice-six'];
    assert.equal(new Set([fallback, ...names.map(path)]).size, names.length + 1);
    for (const [name, base] of [['FA-CARET-SQUARE-O-UP', 'caret-square-up'], ['grin-wink-o', 'smile'],
      ['closed-captioning-solid', 'cc'], ['store-alt-slash', 'store-slash'], ['thermometer-alt', 'thermometer-half']]) {
      assert.notEqual(path(name), fallback);
      assert.equal(path(name), path(base));
    }
  });

  test('rich text variants reuse existing symbols and preserve the meaning of a slash', () => {
    for (const [name, base] of [['ethernet', 'network-wired'], ['icons', 'shapes'], ['language', 'globe'],
      ['ruler-combined', 'ruler'], ['glass-whiskey', 'glass'], ['hand-holding-water', 'tint'],
      ['hand-peace', 'peace'], ['hand-peace-o', 'peace'], ['hand-scissors', 'scissors'], ['hand-scissors-o', 'scissors']]) {
      assert.notEqual(path(name), fallback, name);
      assert.equal(path(name), path(base), name);
    }
    for (const [name, base] of [['comment-slash', 'comment'], ['phone-alt-slash', 'phone']]) {
      assert.notEqual(path(base), fallback);
      assert.equal(path(name), path(base) + path('slash'));
      assert.equal(draw(name, 'Off')['aria-label'], 'Off');
    }
    for (const name of ['virus-slash', 'toilet-paper-slash', 'unknown-slash']) assert.equal(path(name), fallback);
  });

  test('rich text recognizes variants and keeps shared icons and unknown names safe', () => {
    for (const [name, base] of [['FA-CLIPBOARD-O', 'clipboard'], ['list-ul', 'list'], ['mobile-alt-solid', 'mobile'], ['eye-o', 'eye']]) {
      assert.notEqual(path(base), fallback);
      assert.equal(path(name), path(base));
    }
    assert.equal(path('constructor'), fallback);
    assert.equal(path('__proto__'), fallback);
  });
}
