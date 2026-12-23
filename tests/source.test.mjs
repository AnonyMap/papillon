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

test('moving a component keeps everything else', () => {
  const src = '{\n  a!sectionLayout(\n    label: "A",\n    contents: {\n      a!textField(label: "x"),\n      a!textField(label: "y")\n    }\n  ),\n  a!cardLayout(\n    contents: {}\n  )\n}';
  const at = t => { const i = src.indexOf(t); return S.components(src).find(c => c.s <= i && c.e > i && S.components(src).every(d => d === c || d.s <= c.s || d.e > c.e || d.s > i)); };
  const x = S.components(src).find(c => src.slice(c.s, c.e) === 'a!textField(label: "x")'), card = S.components(src).find(c => c.name === 'cardLayout'), y = S.components(src).find(c => src.slice(c.s, c.e) === 'a!textField(label: "y")');
  const into = S.relocate(src, [x.s, x.e], [card.s, card.e], 'in', 'contents');
  assert.equal(S.components(into.src).length, 4); assert.equal(into.src.slice(into.at, into.at + 23), 'a!textField(label: "x")'); assert.match(into.src, /a!cardLayout\(\n    contents: \{\n\s+a!textField\(label: "x"\)/);
  const after = S.relocate(src, [x.s, x.e], [y.s, y.e], 'after'); assert.ok(after.src.indexOf('"y"') < after.src.indexOf('"x"')); assert.equal(after.src.slice(after.at, after.at + 23), 'a!textField(label: "x")');
  const before = S.relocate(src, [y.s, y.e], [x.s, x.e], 'before'); assert.ok(before.src.indexOf('"y"') < before.src.indexOf('"x"')); assert.equal(before.src.slice(before.at, before.at + 23), 'a!textField(label: "y")');
  const out = S.relocate(src, [card.s, card.e], [x.s, x.e], 'before'); assert.equal(out.src.slice(out.at, out.at + 12), 'a!cardLayout'); assert.equal(S.components(out.src).length, 4);
  const sec = S.components(src)[0]; assert.equal(S.relocate(src, [sec.s, sec.e], [x.s, x.e], 'after'), null, 'not into itself');
  assert.equal(at('"x"').name, 'textField');
});
test('local variables', () => {
  let s = S.setLocal('a!textField(label: "é local!a")', null, 'a', '1'); assert.deepEqual(S.locals(s).map(v => [v.name, v.value]), [['a', '1']]);
  s = S.setLocal(s, null, 'b', 'local!a + 1'); assert.deepEqual(S.locals(s).map(v => v.name), ['a', 'b']);
  s = S.setLocal(s, 'a', 'first', '2'); assert.match(s, /local!b: local!first \+ 1/); assert.match(s, /"é local!a"/, 'text is left alone');
  s = S.setLocal(s, 'b'); assert.deepEqual(S.locals(s).map(v => v.name), ['first']);
  assert.equal(S.locals('rule!x()'), null);
});
test('formatting changes only white space', () => {
  const strip = s => s.replace(/"(?:[^"]|"")*"|\s+/g, m => m[0] === '"' ? m : '');
  for (const s of ['if(ri!a=1,-2,{1,2 ,3})', 'a!localVariables(local!a:"x, (y",/* why */ local!b , a!textField(label:local!a&"é",value:ri!rec[\'recordType!A b.fields.c\'],saveInto:{ri!x,a!save(local!b,save!value)},showWhen:and(not(isnull(ri!x)),ri!n>=10%)))', '{}', 'ri!a.b[1].c', '/* only */', '1+2*-3', 'a!map(a: 1, /* note */\n b: 2)', 'fn!sum(_, 2)', 'broken(', '"unclosed', 'a!x(1,)', 'x(a, b) /* end */', 'recordType!{12-a}Case.fields.{3-b}t']) {
    const f = S.format(s); assert.equal(strip(f), strip(s), s); assert.equal(S.format(f), f, 'settles: ' + s);
  }
  assert.equal(S.format('if(ri!a=1,-2,{1,2 ,3})'), 'if(ri!a = 1, -2, {1, 2, 3})');
  assert.equal(S.format('a!formLayout(label:"A long enough label to wrap",contents:{a!textField(label:"Name of the thing",value:ri!name)})'), 'a!formLayout(\n  label: "A long enough label to wrap",\n  contents: {a!textField(label: "Name of the thing", value: ri!name)}\n)');
});
test('finding the call around the cursor', () => {
  const s = 'a!textField(label: "x", value: upper(ri!a, '; const c = S.callAt(s, s.length); assert.equal(c.name, 'upper'); assert.equal(c.index, 1);
  const t = 'a!textField(label: "x", val)'; const d = S.callAt(t, t.length - 1); assert.deepEqual([d.name, d.used, d.inName], ['a!textField', ['label'], true]);
});

test('several arguments are set together', () => {
  const src = '{a!x(label: "a", value: null, saveInto: {}), a!y(value: 1)}';
  assert.equal(S.setArgs(src, [1, src.indexOf(', a!y')], { value: 'ri!longName', saveInto: 'ri!longName', extra: '2' }), '{a!x(label: "a", value: ri!longName, saveInto: ri!longName, extra: 2), a!y(value: 1)}');
});

test('query editor recognizes its own nested calls and leaves other code alone', () => {
  for (const measures of [[], ['COUNT','SUM','AVG'].map(fn => ({fn, field:'cost'}))]) {
    const q = {type:'EQ Request', fields:['status'], measures, filters:[{field:'cost', op:'>=', value:'if(ri!x, 0, 2)'}, {field:'title', op:'includes', value:'"a, b"'}], any:true, up:false, sort:measures.length ? 'avg3' : 'cost', batch:10};
    const text = S.queryText(q), src = 'count(' + text + ')';
    assert.deepEqual(S.queryAt(src, 6, 6 + text.length), {s:6, e:6 + text.length, query:q});
    assert.deepEqual(S.queryAt(src, 24, 24).query, q);
    assert.equal(S.queryAt(src.replace('startIndex: 1', 'startIndex: 9'), 24, 24).query, undefined);
    assert.equal(S.queryAt(src, 0, 0), null);
  }
});

test('handwritten queries keep their result shape and custom arguments stay untouched', () => {
  const query = 'a!queryEntity(query:a!query(pagingInfo:a!pagingInfo(1, 8), selection:a!querySelection(columns:a!queryColumn(field:"code"))), entity:cons!Items, fetchTotalCount:true())';
  const src = 'if(true, ' + query + '.totalCount, 0)';
  const hit = S.queryAt(src, 12, 12);
  assert.equal(src.slice(hit.s, hit.e), query);
  assert.deepEqual(hit.query.fields, ['code']);
  assert.equal(hit.query.whole, true);
  assert.deepEqual(S.queryAt(S.queryText(hit.query), 4, 4).query, hit.query);
  for (const extra of ['custom: 1, ', '/* keep */ ', 'entity: cons!More, '])
    assert.equal(S.queryAt(query.replace('query:', extra + 'query:'), 4, 4).query, undefined);
  const r = 'a!queryRecordType(pagingInfo: a!pagingInfo(1,20), filters: a!queryFilter(field: recordType!Car.fields.cost, operator: ">", value: max(1, ri!cost)), recordType: recordType!Car).data';
  const q = S.queryAt(r, 6, 6).query;
  assert.equal(q.filters[0].value, 'max(1, ri!cost)');
  assert.equal(q.ignoreEmpty, false);
  assert.deepEqual(S.queryAt(S.queryText(q), 0, 0).query, q);
});

test('entity selection, filtering and grouped aggregation round trip', () => {
  for (const measures of [[], [{fn:'MAX', field:'cost', alias:'highest'}]]) {
    const q = {entity:true, type:'Items', fields:['code'], measures, filters:[{field:'code',op:'=',value:'"AB"'}], any:false, up:true, sort:measures.length ? 'highest' : 'code', batch:10};
    const text = S.queryText(q);
    assert.ok(text.includes(measures.length ? 'a!queryAggregationColumn(' : 'a!querySelection('));
    assert.deepEqual(S.queryAt(text, 0, text.length).query, q);
  }
});

test('adding a local preserves the exact selected call before or after the insertion', () => {
  const field = 'a!textField(label: "Selected")';
  for (const src of [`/* intro */\n  ${field}`, `  {a!headingField(),\n    ${field}}`, `a!localVariables(local!first: ${field}, a!textField())`, `a!localVariables(local!first: a!map(), ${field})`]) {
    const result = S.addLocalAt(src, 'notes', 'a!map(body: a!textField())', src.indexOf(field));
    assert.equal(result.src.slice(result.at, result.at + field.length), field);
  }
});

test('record list patches one related column without regenerating custom expressions', () => {
  const rt = "'recordType!SDX Ticket'", field = "'recordType!SDX Ticket.relationships.priority.fields.title'";
  const linked = S.columnValue(rt, field, true);
  const src = `a!gridField(
    pageSize: 12, /* keep this setting */
    columns: {
      a!gridColumn(label: "Rank", value: ${linked}, helpTooltip: "One, two"),
      a!gridColumn(label: rule!heading(), value: if(true, fv!row[${field}], null))
    }
  )`;
  const [one, two] = S.gridColumns(src).columns;
  assert.deepEqual(S.columnBinding(rt, one.args.value), { field, link: true });
  assert.equal(S.columnBinding(rt, two.args.value), null);
  assert.equal(S.columnBinding(rt, linked.replace('fv!identifier', '42')), null);
  const changed = S.setArgs(src, one.span, { label: S.quote('A "rank"'), width: '"WIDE"', align: '"CENTER"' });
  assert.equal(changed, src.replace('"Rank"', '"A ""rank"""').replace('"One, two"', '"One, two", width: "WIDE", align: "CENTER"'));
  const moved = S.move(changed, S.gridColumns(changed).columns[1].span, -1).src;
  assert.deepEqual(S.gridColumns(moved).columns[0].args, two.args);
  assert.equal(S.gridColumns(S.remove(moved, S.gridColumns(moved).columns[0].span)).columns.length, 1);
});

test('record list design leaves generated and positional columns in expression mode', () => {
  for (const src of ['rule!grid()', 'a!gridField(columns: rule!columns())', 'a!gridField(columns: a!forEach(items: {}, expression: null))',
    'a!gridField(columns: {a!gridColumn("ID", null, 1)})', 'a!gridField(columns: {}, columns: {})', 'a!gridField(Columns: rule!dynamic())', 'a!gridField(columns: {a!gridColumn(Value: 1)})']) assert.equal(S.gridColumns(src), null);
  const single = 'a!gridField(columns: a!gridColumn(label: "A", value: fv!row[recordType!Job.fields.id]))';
  const { grid, columns } = S.gridColumns(single);
  assert.deepEqual(S.columnBinding('recordType!Job', columns[0].args.value), { field: 'recordType!Job.fields.id', link: false });
  const more = S.insertInto(single, grid, 'columns', 'a!gridColumn(label: "Next", value: 1)').src;
  assert.equal(S.gridColumns(more).columns.length, 2);
});

test('nested list fields keep the full reference and stop expanding cycles', () => {
  const model = { fields: [{ name: 'region', uuid: 'f' }], relationships: [{ name: 'parent', uuid: 'r' }] };
  let next = S.relatedOptions(model);
  for (let i = 1; i <= 6; i++) {
    next = S.relatedOptions(model, next.more[0]);
    const [field] = next.fields;
    assert.equal(field.uuid, 'r/'.repeat(i) + 'f');
    assert.equal(field.label, 'parent › '.repeat(i) + 'region');
    const ref = "'recordType!My Case." + field.path + "'";
    assert.equal(ref, "'recordType!My Case." + 'relationships.parent.'.repeat(i) + "fields.region'");
    const record = "'recordType!My Case'";
    assert.deepEqual(S.columnBinding(record, S.columnValue(record, ref, true)), { field: ref, link: true });
    assert.equal(S.columnBinding(record, 'upper(' + S.columnValue(record, ref, false) + ')'), null);
  }
  assert.deepEqual(next.more, []);
});

test('editing a computed value preserves the record grid and other arguments', () => {
  const src = 'a!recordGridField(columns: a!gridColumn(label: "Code", value: "x", showWhen: true))';
  const [col] = S.gridColumns(src).columns;
  const expression = "upper(fv!row[recordType!Job.relationships.team.relationships.site.fields.code])";
  assert.equal(S.setArgs(src, col.span, { value: expression }), src.replace('"x"', expression));
});

test('keep the selected call through edits before it and inside it', () => {
  const src = '{a!textField(label:"First"),a!textField(label:"Second")}';
  const span = at(src, 'a!textField(label:"Second"');
  for (const next of [src.replace('First', '🍐'), src.replace('Second', 'New name'), S.format(src, 25)]) {
    const s = S.follow(src, next, span);
    assert.equal(next.slice(...s).replace(/\s/g, ''), next.includes('Second') ? 'a!textField(label:"Second")' : 'a!textField(label:"Newname")');
  }
  assert.equal(S.follow(src, '{}', span), null);
});

test('cut prefers the next sibling and falls back to the previous one', () => {
  const src = '{a!textField(),a!paragraphField(),a!integerField()}';
  for (const [i, name] of ['paragraphField', 'integerField', 'paragraphField'].entries()) {
    const { s, e } = S.components(src)[i], next = S.remove(src, [s, e]);
    assert.equal(S.callName(next, [S.neighbor(src, [s, e])]), name);
  }
});

test('comment whole lines, leaving blank lines and the next line alone', () => {
  const src = '\n  first\n\n  second  \nthird';
  const span = S.selectedLines(src, 4, src.indexOf('third'));
  const lines = src.slice(...span), out = S.toggleComments(lines);
  assert.equal(out, '  /* first */\n\n  /* second   */');
  assert.equal(S.toggleComments(out), lines);
  assert.deepEqual(S.selectedLines(src, 0, 0), [0, 0]);
  assert.equal(S.toggleComments('  /* one,\n  two */'), '  one,\n  two');
  assert.equal(S.toggleComments('x /* nested */'), null);
  assert.equal(S.toggleComments('/* a */ + /* b */'), null);
});

test('dragging never mistakes a label for the moving component', () => {
  const src = '{a!textField(label:"a!papillonMoving()"),a!integerField(),a!paragraphField()}';
  const [, from, to] = S.components(src);
  const moved = S.relocate(src, [from.s, from.e], [to.s, to.e], 'after');
  assert.deepEqual(S.components(moved.src).map(x => x.name), ['textField', 'paragraphField', 'integerField']);
  assert.equal(moved.src.slice(moved.at, moved.at + 16), 'a!integerField()');
  assert.ok(moved.src.includes('label:"a!papillonMoving()"'));
});

test('comments around arguments and list items survive targeted edits', () => {
  const call = 'a!textField(label /* key */ : /* before */ "A" /* after */, /* next */ value: ",")';
  const span = [0, call.length];
  assert.equal(S.args(call, span).label, '"A"');
  assert.equal(S.setArg(call, span, 'label', '"B"'), call.replace('"A"', '"B"'));
  assert.ok(S.setArg(call, span, 'label', null).includes('/* next */ value'));
  const src = '{a!x() /* , */, /* note */ a!y() /* end */}';
  const x = at(src, 'a!x'), y = at(src, 'a!y');
  assert.equal(S.move(src, x, 1).src, '{a!y() /* , */, /* note */ a!x() /* end */}');
  const out = S.remove(src, x);
  assert.equal(out, '{ /* , */ /* note */ a!y() /* end */}');
  assert.equal(S.neighbor(src, x), out.indexOf('a!y'));
  assert.equal(S.remove(src, y), '{a!x() /* , */ /* note */  /* end */}');
  assert.equal(S.remove(out, at(out, 'a!y')), '{ /* , */ /* note */  /* end */}');
  assert.equal(S.remove('{a!x() /* , */,}', [1, 6]), '{ /* , */}');
  const locals = 'a!localVariables(local!n:1 /* , */, /* body */ a!x())';
  assert.equal(S.setLocal(locals, 'n'), 'a!localVariables( /* , */ /* body */ a!x())');
  const empty = 'a!x(/* empty */)';
  assert.equal(S.setArg(empty, [0, empty.length], 'label', '1'), 'a!x(/* empty */label: 1)');
});

test('a wide grid keeps the sort, comments and nested arguments through a column move', () => {
  const cols = Array.from({ length: 200 }, (_, i) =>
    `a!gridColumn(label: "Field ${i}", value: if(local!ok, rule!format(${i}, limit: 3), "–"))`);
  const sort = 'a!sortInfo(field: "f199", ascending: false)';
  const grid = () => `a!gridField(initialSorts: ${sort}, columns: {${cols.join(' /* , */ , ')}})`;
  const src = grid(), { initialSort, columns } = S.gridColumns(src);
  assert.equal(initialSort, sort);
  assert.equal(columns.length, 200);
  assert.equal(columns[199].args.value, 'if(local!ok, rule!format(199, limit: 3), "–")');
  [cols[198], cols[199]] = [cols[199], cols[198]];
  assert.equal(S.move(src, columns[199].span, -1).src, grid());
  assert.equal(S.gridColumns(grid().replace('label: "Field 199"', 'label: "A", label: "B"')), null);
});
