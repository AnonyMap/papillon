// Checks how the interface designer edits expression text. Run: node --test tests/
import test from 'node:test';
import assert from 'node:assert/strict';
import * as S from '../web/source.js';
const at = (src, text) => { const i = src.indexOf(text); assert.ok(i >= 0); let d = 0, j = i; for (; j < src.length; j++) { if (src[j] === '(') d++; if (src[j] === ')' && !--d) break; } return [i, j + 1]; };
const form = `{
  /* keep ( this */
  a!textField(label: "A, (x)", value: ri!a), /* and this */
  a!sectionLayout(
    label: "S",
    contents: {}
  )
}`;
test('changes one argument and leaves the rest alone', () => {
  const s = S.setArg(form, at(form, 'a!textField('), 'label', S.quote('Say "hi"'));
  assert.equal(s, form.replace('"A, (x)"', '"Say ""hi"""'));
  assert.equal(S.literal(S.args(s, at(s, 'a!textField(')).label), 'Say "hi"');
});
test('adds and removes arguments', () => {
  const s = S.setArg(form, at(form, 'a!textField('), 'required', 'true'); assert.ok(s.includes('value: ri!a, required: true)'));
  const r = S.setArg(s, at(s, 'a!textField('), 'required', null); assert.equal(r, form);
  const f = S.setArg(form, at(form, 'a!textField('), 'label', null); assert.ok(f.includes('a!textField(value: ri!a)'));
  assert.equal(S.setArg('a!x()', [0, 5], 'label', '"L"'), 'a!x(label: "L")');
});
test('adds into an empty container, and beside', () => {
  const r = S.insertInto(form, at(form, 'a!sectionLayout('), 'contents', 'a!horizontalLine()');
  assert.equal(r.src.slice(r.at, r.at + 18), 'a!horizontalLine()');
  const b = S.insertBeside(form, at(form, 'a!textField('), 'a!horizontalLine()', false);
  assert.equal(b.src.slice(b.at, b.at + 18), 'a!horizontalLine()'); assert.ok(b.src.includes('/* keep ( this */'));
});
test('a single value becomes a list when something is added beside it', () => {
  const s = 'a!cardLayout(contents: a!textField(label: "A"))', r = S.insertBeside(s, at(s, 'a!textField('), 'a!horizontalLine()');
  assert.match(r.src, /contents: \{\s*a!textField\(label: "A"\),\s*a!horizontalLine\(\)\s*\}\)/); assert.equal(r.src.slice(r.at, r.at + 18), 'a!horizontalLine()');
});
test('moves and removes', () => {
  const m = S.move(form, at(form, 'a!sectionLayout('), -1); assert.ok(m.src.indexOf('a!sectionLayout') < m.src.indexOf('a!textField')); assert.ok(m.src.startsWith('a!sectionLayout', m.at));
  assert.equal(S.move(form, at(form, 'a!textField('), -1), null);
  const r = S.remove(form, at(form, 'a!sectionLayout(')); assert.ok(!r.includes('sectionLayout')); S.parse(r).forEach(g => assert.ok(g.close >= g.open));
});
test('server positions are bytes', () => { const s = 'é😀"x"', i = S.byteIndex(s); assert.equal(s.slice(i(6)), '"x"'); });
