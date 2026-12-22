import test from 'node:test';
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import { PARAMS, PALETTE, groupOf } from '../web/components.js';
import { components, setArg, args } from '../web/source.js';

test('Designer offers the layout settings it writes into a nested column', () => {
  const src = 'a!columnsLayout(columns: a!columnLayout(contents: a!cardLayout(contents: {})))';
  const column = components(src).find(c => c.name === 'columnLayout');
  const width = PARAMS.columnLayout.width.at(-1);
  assert.equal(width, '10X');
  const result = setArg(src, [column.s, column.e], 'width', '"' + width + '"');
  const changed = components(result).find(c => c.name === 'columnLayout');
  const values = args(result, [changed.s, changed.e]);
  assert.equal(values.width, '"10X"');
  assert.equal(values.contents, 'a!cardLayout(contents: {})');
  for (const key of ['marginAbove', 'marginBelow']) {
    assert.equal(groupOf(key), 'Styling');
    for (const field of ['cardLayout', 'richTextDisplayField', 'stampField', 'imageField']) assert.ok(PARAMS[field][key].includes('NONE'));
  }
});

test('grid export is a boolean option like refresh', () => {
  assert.ok(PARAMS.gridField.showExportButton);
  assert.equal(PARAMS.gridField.showExportButton, PARAMS.gridField.showRefreshButton);
});

test('chart and browser palette entries are editable components', () => {
  for (const type of ['scatterChartField', 'orgChartField', 'hierarchyBrowserFieldTree', 'hierarchyBrowserFieldColumns']) {
    const entry = Object.values(PALETTE).flat().find(([name]) => name === type);
    assert.ok(PARAMS[type]);
    assert.equal(components(entry[2])[0].name, type);
  }
});

test('choice fields expose automatic, always and never search settings', () => {
  for (const type of ['dropdownField', 'multipleDropdownField', 'radioButtonField', 'checkboxField']) {
    assert.deepEqual(PARAMS[type].searchDisplay, ['AUTO', 'ON', 'OFF']);
    assert.equal(groupOf('searchDisplay'), 'Behavior');
  }
});

test('Designer only offers settings that the page or the server uses', () => {
  const page = ['render', 'core', 'run', 'styled'].map(f => readFileSync(new URL(`../web/${f}.js`, import.meta.url), 'utf8')).join('');
  const server = readFileSync(new URL('../crates/server/src/deploy.rs', import.meta.url), 'utf8').match(/const SERVER_SETTINGS[^;]*;/)[0];
  const used = new Set((page + server).toLowerCase().match(/\w+/g));
  const idle = Object.entries(PARAMS).flatMap(([c, p]) => Object.keys(p).filter(k => !used.has(k.toLowerCase())).map(k => c + '.' + k));
  assert.deepEqual(idle, []);
});

test('grid, field and button settings use the matching property editors', () => {
  const grid = PARAMS.gridField;
  assert.equal(grid.secondarySorts, grid.initialSorts);
  assert.equal(groupOf('secondarySorts'), 'Data');
  assert.equal(grid.disableRowSelectionWhen, 'expr');
  for (const setting of [grid.showSelectionCount, PARAMS.textField.showCharacterCount,
    PARAMS.paragraphField.showCharacterCount, PARAMS.buttonWidget.loadingIndicator]) assert.equal(setting, 'bool');
});

test('grid, chart, choice, tab and KPI properties write the expected arguments', () => {
  for (const [name, key, value] of [
    ['gridLayout', 'selectionDisabled', 'true'],
    ['gridLayout', 'allowRowReordering', 'true'],
    ['gridLayout', 'rowOrderField', 'local!order'],
    ['gridField', 'showManageFiltersMenu', 'false'],
    ['gridField', 'smartSearchType', '"LEXICAL"'],
    ['gridField', 'searchFields', 'local!fields'],
    ['gridColumn', 'exportWhen', 'false'],
    ['lineChartConfig', 'showIntervalsWithNoData', 'true'],
    ['columnChartField', 'stacking', '"PERCENT_TO_TOTAL"'],
    ['radioButtonField', 'choiceStyle', '"CARDS"'],
    ['tabLayout', 'selectedTabSaveInto', 'local!active'],
    ['recordLink', 'targetLocation', 'local!page'],
    ['kpiField', 'trendColor', 'local!color'],
  ]) {
    const editor = PARAMS[name][key];
    if (Array.isArray(editor)) assert.ok(editor.includes(JSON.parse(value)));
    else assert.equal(editor, value.startsWith('local!') ? 'expr' : 'bool');
    const src = 'a!' + name + '()';
    const result = setArg(src, [0, src.length], key, value);
    assert.equal(args(result, [0, result.length])[key], value);
  }
});

test('chart legends and downloads are boolean settings', () => {
  for (const type of ['line', 'area', 'bar', 'column', 'pie']) {
    const options = PARAMS[type + 'ChartField'];
    assert.equal(options.allowLegendFiltering, PARAMS.gridField.showRefreshButton);
    assert.equal(options.allowImageDownload, PARAMS.gridField.showRefreshButton);
  }
});
