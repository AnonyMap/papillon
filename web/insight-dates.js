// HTML date inputs supply ISO calendar dates. Work in UTC even across clock changes.
export function datePage(from, to, index) {
  const first = Date.parse(from), last = Date.parse(to), day = 86400000;
  if (!Number.isFinite(first) || !Number.isFinite(last) || from.length !== 10 || to.length !== 10 ||
      from < '0001-01-01' || to > '9998-12-31' || first > last) return null;
  const pages = Math.floor((last - first) / (92 * day)) + 1;
  if (index < 0 || index >= pages) return null;
  const start = first + index * 92 * day;
  const iso = ms => new Date(ms).toISOString().slice(0, 10);
  return { from: iso(start), to: iso(Math.min(last, start + 91 * day)), pages };
}

// Requests stay sequential. Keep counters and sample-weighted means, never
// the page's process list, drill indexes or percentiles.
export async function combinedReport(from, to, read, signal) {
  const first = datePage(from, to, 0);
  if (!first) throw new Error('Choose valid report dates.');
  const totals = { combined: true, startedCount: 0, completedCount: 0, taskCount: 0, lateCount: 0, trimmedHistories: 0 };
  const months = new Map(), steps = new Map(), paths = new Map(), people = new Map();
  function group(map, key, initial) {
    const id = JSON.stringify(key);
    if (!map.has(id)) map.set(id, initial);
    return map.get(id);
  }
  function sample(target, key, stats) {
    if (!stats?.n) return;
    const old = target[key] || { n: 0, mean: 0 };
    const n = old.n + stats.n;
    target[key] = { n, mean: (old.mean * old.n + stats.mean * stats.n) / n };
  }
  for (let i = 0; i < first.pages; i++) {
    signal.throwIfAborted();
    const range = datePage(from, to, i);
    const page = await read(range, i);
    signal.throwIfAborted();
    for (const k of ['startedCount', 'completedCount', 'taskCount', 'lateCount', 'trimmedHistories']) totals[k] += page[k];
    sample(totals, 'cycle', page.cycle);
    for (const d of page.days) {
      const day = d.day.slice(0, 7);
      const month = group(months, day, { day, startedCount: 0, completedCount: 0 });
      month.startedCount += d.startedCount;
      month.completedCount += d.completedCount;
    }
    for (const s of page.steps) {
      const { model, version, node, name } = s;
      const step = group(steps, [model, version, node], { model, version, node, name, count: 0, loopCount: 0, extra: 0, open: { count: 0 } });
      for (const k of ['count', 'loopCount', 'extra']) step[k] += s[k];
      step.open.count += s.open.count;
      for (const k of ['duration', 'wait', 'age']) sample(step, k, s[k]);
    }
    for (const path of page.paths) {
      const { model, version, edge, from, to } = path;
      group(paths, [model, version, edge], { model, version, edge, from, to, taken: { count: 0 } }).taken.count += path.taken.count;
    }
    for (const owner of page.people) {
      const { kind, id, name } = owner;
      const person = group(people, [kind, id], { kind, id, name, all: { count: 0 }, open: { count: 0 }, overdue: { count: 0 } });
      for (const k of ['all', 'open', 'overdue']) person[k].count += owner[k].count;
    }
  }
  const ranked = [...steps.values()].sort((a, b) => (b.duration?.mean ?? -1) - (a.duration?.mean ?? -1));
  return { ...totals, days: [...months.values()], steps: ranked, paths: [...paths.values()], people: [...people.values()] };
}
