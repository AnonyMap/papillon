import test from 'node:test';
import assert from 'node:assert/strict';
import { datePage, combinedReport } from '../web/insight-dates.js';

test('92 UTC days fit exactly, including February 29', () => {
  assert.deepEqual(datePage('2024-01-01', '2024-04-01', 0), { from: '2024-01-01', to: '2024-04-01', pages: 1 });
  assert.deepEqual(datePage('2024-01-01', '2024-04-02', 1), { from: '2024-04-02', to: '2024-04-02', pages: 2 });
});

test('a year of pages has no gaps or repeated days', () => {
  const seen = [];
  for (let i = 0; i < 4; i++) {
    const page = datePage('2025-01-01', '2025-12-31', i);
    assert.equal(page.pages, 4);
    const start = Date.parse(page.from), end = Date.parse(page.to);
    assert.ok(end - start <= 91 * 86400000);
    for (let t = start; t <= end; t += 86400000) seen.push(t);
  }
  assert.deepEqual(seen, Array.from({ length: 365 }, (_, i) => Date.UTC(2025, 0, i + 1)));
});

test('empty dates, reversed ranges and pages outside the selection are refused', () => {
  assert.equal(datePage('', '2024-01-01', 0), null);
  assert.equal(datePage('2024-01-02', '2024-01-01', 0), null);
  assert.equal(datePage('9998-12-31', '9998-12-31', 1), null);
});

// One start a day, with a second process on each month's last day.
// The second process completes on the first of the following month.
function samplePage({ from, to }) {
  const days = [];
  let starts = 0, completions = 0, seconds = 0, late = 0;
  for (let t = Date.parse(from); t <= Date.parse(to); t += 86400000) {
    const first = new Date(t).getUTCDate() === 1;
    const last = new Date(t + 86400000).getUTCDate() === 1;
    days.push({ day: new Date(t).toISOString().slice(0, 10), startedCount: last ? 2 : 1, completedCount: first ? 2 : 1 });
    starts += last ? 2 : 1;
    completions += first ? 2 : 1;
    seconds += first ? 90 : 10;
    if (last) late++;
  }
  const count = n => ({ count: n, runs: [0] });
  const stats = { n: completions, mean: seconds / completions, median: 10, p90: 10 };
  return { days, startedCount: starts, completedCount: completions, trimmedHistories: late,
    cycle: stats, taskCount: starts, lateCount: late, runs: [{ id: 'private' }],
    steps: [1, 2].map(version => ({ model: 'm', version, node: 1, name: 'Review',
      count: version * starts, loopCount: late, extra: late, duration: stats, wait: null, age: null, open: count(0) })),
    paths: [{ model: 'm', version: 1, edge: [1, 2], from: 'Review', to: 'End', taken: count(starts) }],
    people: ['user', 'group'].map(kind => ({ kind, id: 'a', name: 'A', all: count(starts), open: count(late), overdue: count(late) })) };
}

test('14 months match calendar month queries across leap day, partial pages and midnight', async () => {
  const calls = [];
  const report = await combinedReport('2023-12-01', '2025-01-31', range => {
    calls.push(range);
    assert.ok(Date.parse(range.to) - Date.parse(range.from) <= 91 * 86400000);
    return samplePage(range);
  }, new AbortController().signal);
  assert.equal(calls.length, 5);
  const iso = (month, day) => new Date(Date.UTC(2023, month, day)).toISOString().slice(0, 10);
  const months = Array.from({ length: 14 }, (_, i) => samplePage({ from: iso(i + 11, 1), to: iso(i + 12, 0) }));
  for (const k of ['startedCount', 'completedCount', 'taskCount', 'lateCount', 'trimmedHistories'])
    assert.equal(report[k], months.reduce((sum, m) => sum + m[k], 0));
  assert.deepEqual(report.days, months.map(m => ({ day: m.days[0].day.slice(0, 7), startedCount: m.startedCount, completedCount: m.completedCount })));
  // 31 + 366 + 31 calendar days, plus 14 cross-month completions.
  assert.equal(report.cycle.n, 442);
  assert.ok(Math.abs(report.cycle.mean - (4280 + 14 * 80) / 442) < 1e-10);
  assert.equal(report.days[2].startedCount, 30);
  assert.deepEqual(report.steps.map(s => s.count), [442, 884]);
  assert.equal(report.steps[0].extra, 14);
  assert.equal(report.paths[0].taken.count, 442);
  assert.deepEqual(report.people.map(p => p.overdue.count), [14, 14]);
  assert.ok(!JSON.stringify(report).match(/"runs"|"p90"|"median"|private/));
});

test('cancel or a failed page stops the range without returning partial totals', async () => {
  for (const cancel of [true, false]) {
    const controller = new AbortController();
    let calls = 0;
    await assert.rejects(combinedReport('2024-01-01', '2024-12-31', range => {
      if (++calls === 2) {
        if (!cancel) throw Error('Narrow the range');
        controller.abort();
      }
      return samplePage(range);
    }, controller.signal), cancel ? { name: 'AbortError' } : /Narrow the range/);
    assert.equal(calls, 2);
  }
});
