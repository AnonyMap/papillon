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
