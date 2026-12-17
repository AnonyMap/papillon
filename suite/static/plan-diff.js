// Plans have no stable identifiers. Match names before trying a unique rename.
// Each change owns a switch. Rebuild from the two snapshots on acceptance.
const label = x => typeof x === 'string' ? x : x?.name;
const signature = x => JSON.stringify(x, (_, v) => v && typeof v === 'object' && !Array.isArray(v)
  ? Object.fromEntries(Object.keys(v).sort().map(k => [k, v[k]])) : v);
const shape = x => signature({ ...x, name: undefined });

export function comparePlans(before, after) {
  const changes = [], renames = [];
  function rename(kind, parent, old, next, get) {
    if (label(old) !== label(next)) renames.push({ kind, parent, old: label(old), next: label(next), get });
  }
  function choose(title, old, next) {
    const change = { title, old, next, keep: false };
    changes.push(change);
    return () => change.keep ? old : next;
  }
  function list(path, a, b, kind, parent) {
    const unused = new Set(a.keys()), pairs = new Map();
    function pair(i, j) { unused.delete(i); pairs.set(j, i); }
    b.forEach((v, j) => {
      const i = [...unused].find(i => label(a[i]) === label(v));
      if (i !== undefined) pair(i, j);
    });
    const unmatched = () => [...b.keys()].filter(j => !pairs.has(j));
    if (!['questions', 'assumptions'].includes(kind)) {
      for (const j of unmatched()) {
        const candidates = [...unused].filter(i => shape(a[i]) === shape(b[j]));
        if (candidates.length === 1 && unmatched().filter(k => shape(b[k]) === shape(b[j])).length === 1)
          pair(candidates[0], j);
      }
      // A renamed record or workflow may have edits inside it too.
      if (unused.size === 1 && unmatched().length === 1) {
        const i = [...unused][0], j = unmatched()[0];
        const children = { records: 'fields', processes: 'steps' }[kind];
        if (kind === 'personas' || (children && a[i][children].some(x => b[j][children].some(y => x.name === y.name || shape(x) === shape(y)))))
          pair(i, j);
      }
    }
    const order = [...b.keys()].map(j => pairs.get(j)).filter(i => i !== undefined);
    const sorted = [...order].sort((x, y) => x - y);
    const original = sorted.map(i => label(a[i]));
    const reorder = signature(order) !== signature(sorted) && choose(path + ' · Reordered', original, order.map(i => label(a[i])));
    const entries = b.map((next, j) => {
      const i = pairs.get(j), old = a[i], n = label(next);
      const title = path + ' · ' + n;
      if (i === undefined) return { get: choose(path + ' · Added ' + n, undefined, next) };
      if (signature(old) === signature(next)) return { i, get: () => old };
      if (!['records', 'processes'].includes(kind)) {
        const action = label(old) === n ? 'Changed ' + n : 'Renamed ' + label(old) + ' → ' + n;
        const get = choose(path + ' · ' + action, old, next);
        rename(kind, parent, old, next, get);
        return { i, get };
      }
      const parts = {};
      for (const k of new Set([...Object.keys(old), ...Object.keys(next)])) {
        if (signature(old[k]) === signature(next[k])) continue;
        if (k === 'fields' || k === 'steps') parts[k] = list(title + ' · ' + k, old[k], next[k], k, next.name);
        else parts[k] = choose(k === 'name' ? path + ' · Renamed ' + old.name + ' → ' + n : title + ' · Changed ' + k, old[k], next[k]);
      }
      if (parts.name) rename(kind, parent, old, next, parts.name);
      return { i, get: () => {
        const item = { ...old };
        for (const [k, get] of Object.entries(parts)) {
          const value = get();
          if (value === undefined) delete item[k]; else item[k] = value;
        }
        return item;
      } };
    });
    const removed = [...unused].map(i => ({ i, get: choose(path + ' · Removed ' + label(a[i]), a[i], undefined) }));
    return () => {
      const ordered = entries.filter(e => e.i !== undefined).sort((x, y) => x.i - y.i);
      const restore = reorder && reorder() === original;
      const values = entries.map(e => (restore && e.i !== undefined ? ordered.shift() : e).get()).filter(x => x !== undefined);
      for (const e of removed) if (e.get() !== undefined) values.splice(e.i, 0, e.get());
      return values;
    };
  }
  const parts = ['personas', 'records', 'processes', 'pages', 'questions', 'assumptions']
    .map(k => [k, list(k[0].toUpperCase() + k.slice(1), before[k], after[k], k)]);
  function result() {
    const plan = structuredClone({ ...before, ...Object.fromEntries(parts.map(([k, get]) => [k, get()])) });
    // Keep dependent selections pointing at the chosen name. Never overwrite
    // an existing sample value if a partially accepted change conflicts.
    const kept = renames.filter(r => label(r.get()) === r.old);
    const resolve = (kind, value) => kept.find(r => r.kind === kind && r.next === value)?.old ?? value;
    for (const page of plan.pages) page.target = resolve(page.type === 'form' ? 'processes' : 'records', page.target);
    for (const process of plan.processes) {
      process.record = resolve('records', process.record);
      for (const step of process.steps) if (step.persona) step.persona = resolve('personas', step.persona);
    }
    for (const record of plan.records) {
      for (const field of record.fields) if (field.references) field.references = resolve('records', field.references);
      for (const r of kept.filter(r => r.kind === 'fields' && resolve('records', r.parent) === record.name)) {
        for (const row of record.rows || []) if (Object.hasOwn(row, r.next) && !Object.hasOwn(row, r.old)) {
          Object.defineProperty(row, r.old, { value: row[r.next], enumerable: true, writable: true, configurable: true });
          delete row[r.next];
        }
      }
    }
    return plan;
  }
  return { changes, result };
}
