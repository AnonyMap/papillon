import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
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

test('the planner and assistant have stable concept keys', () => {
  assert.ok(names.appPlanner && names.assistant);
});

test('web modules use the table for Papillon labels', () => {
  const web = new URL('../web/', import.meta.url);
  for (const file of readdirSync(web)) {
    if (!file.endsWith('.js') || file === 'terms.js') continue;
    const source = readFileSync(new URL(file, web), 'utf8');
    for (const [key, { papillon }] of Object.entries(names)) {
      const label = papillon.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const pattern = new RegExp('(?<![\\p{L}\\p{N}_])' + '(?:' + label + 's?|' + label.replace(/y$/, 'ies') + ')(?![\\p{L}\\p{N}_])', 'u');
      assert.ok(!pattern.test(source), `${file}: use term('${key}') for "${papillon}"`);
    }
  }
});

test('tour and sample markup reference known terms', () => {
  for (const file of ['web/tour.html', 'site/index.html']) {
    const html = readFileSync(new URL('../' + file, import.meta.url), 'utf8');
    for (const [, key] of html.matchAll(/data-term="([^"]+)"/g)) {
      assert.ok(Object.hasOwn(names, key), file + ': ' + key);
    }
  }
});

test('rename previews the same changes it applies and keeps separate plurals intact', t => {
  const root = fileURLToPath(new URL('../', import.meta.url));
  mkdirSync(join(root, 'target'), { recursive: true });
  const dir = mkdtempSync(join(root, 'target', 'rename-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const folder of ['docs', 'tests', 'web', 'tools']) mkdirSync(join(dir, folder));
  const tool = join(dir, 'tools/rename_term.py');
  copyFileSync(join(root, 'tools/rename_term.py'), tool);
  const files = {
    'README.md': ['[Beacon](docs/AI.md#use-beacon)', '[Signal Box](docs/AI.md#use-signal-box)'],
    'docs/TERMS.md': ['| `smartService` | Beacon | Beacons |', '| `smartService` | Signal Box | Beacons |'],
    'docs/AI.md': ['## Use Beacon', '## Use Signal Box'],
    'tests/page.py': ['label = "Beacon"', 'label = "Signal Box"'],
    'web/terms.js': ['Beacon', 'Beacon'],
  };
  for (const [path, [value]] of Object.entries(files)) writeFileSync(join(dir, path), value + '\n');
  const rename = (...args) => execFileSync('python3', [tool, 'Beacon', 'Signal Box', ...args], { encoding: 'utf8' });
  const preview = rename();
  assert.match(preview, /\+## Use Signal Box/);
  const check = i => {
    for (const [path, values] of Object.entries(files)) assert.equal(readFileSync(join(dir, path), 'utf8'), values[i] + '\n');
  };
  check(0);
  assert.equal(rename('--apply'), preview);
  check(1);

  // The AI integration also appears in the plural, including names ending in y.
  writeFileSync(join(dir, 'docs/TERMS.md'), '| `aiSkill` | Signal Box | AI Skill |\n');
  writeFileSync(join(dir, 'docs/AI.md'), 'Signal Boxs and a Signal Box\n');
  execFileSync('python3', [tool, 'Signal Box', 'Relay Ability', '--apply']);
  assert.equal(readFileSync(join(dir, 'docs/AI.md'), 'utf8'), 'Relay Abilities and a Relay Ability\n');
  execFileSync('python3', [tool, 'Relay Ability', 'Beacon', '--apply']);
  assert.equal(readFileSync(join(dir, 'docs/AI.md'), 'utf8'), 'Beacons and a Beacon\n');
});
