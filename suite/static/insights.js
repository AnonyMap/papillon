import { datePage, combinedReport } from './insight-dates.js';
import { h, fill, field, select, input, btn, table, api, dialog } from './core.js';
import { term } from './terms.js';

export const insightsTitle = () => term('processhq');
const day = ago => new Date(Date.now() - ago * 86400000).toISOString().slice(0, 10);
const seconds = n => n == null ? '—' : n < 1 ? Math.round(n * 1000) + ' ms' : n < 90 ? n.toFixed(1) + ' s' :
  n < 5400 ? (n / 60).toFixed(1) + ' min' : (n / 3600).toFixed(2) + ' h';
const hint = t => h('p', { class: 'muted' }, t);

export async function reportPage(box, app) {
  box.classList.add('insights');
  const all = await api('GET', 'studio/objects');
  const apps = select([['', 'All applications'], ...all.filter(o => o.kind === 'application').map(o => [o.uuid, o.name])], app?.uuid || '');
  const from = input(day(29), { type: 'date' }), to = input(day(0), { type: 'date' });
  const choices = h('select', { multiple: true, size: 4 }), out = h('div', { 'aria-live': 'polite' });
  const year = input(day(0).slice(0, 4), { type: 'number', min: 1, max: 9998, required: true });
  let revision = 0, pending;
  function clear() { revision++; pending?.abort(); fill(out); }
  async function load() {
    clear();
    fill(choices);
    const id = apps.value;
    const list = id ? await api('GET', 'studio/objects?app=' + encodeURIComponent(id)) : all;
    if (apps.value !== id) return;
    fill(choices, list.filter(o => o.kind === 'processModel').map(o => h('option', { value: o.uuid }, o.name)));
    if (!choices.length) fill(out, hint('No visible process models in this selection.'));
  }
  function analyzeYear() {
    if (!year.reportValidity()) return;
    const y = String(year.valueAsNumber).padStart(4, '0');
    from.value = y + '-01-01';
    to.value = y + '-12-31';
    return run(0, false, true);
  }
  async function run(index = 0, explain = false, combine = false) {
    pending?.abort();
    const which = ++revision;
    const selected = [...(choices.selectedOptions.length ? choices.selectedOptions : choices.options)];
    const models = new Map(selected.map(o => [o.value, o.textContent]));
    if (!models.size || models.size > 100) return fill(out, hint('Choose between 1 and 100 visible process models.'));
    const range = datePage(from.value, to.value, index);
    if (!range) return fill(out, hint('Choose both dates in order, from year 1 through 9998.'));
    const filters = { app: apps.value, from: range.from, to: range.to, models: [...models.keys()] };
    const result = h('div', {});
    if (combine) {
      const controller = new AbortController();
      pending = controller;
      const opener = document.activeElement;
      const progress = h('span', { role: 'status' });
      const cancel = btn('Cancel', () => {
        clear();
        fill(out, hint('Analysis canceled.'));
        (opener.isConnected ? opener : from).focus();
      });
      fill(out, h('div', { class: 'row' }, progress, cancel));
      cancel.focus();
      const full = { ...filters, from: from.value, to: to.value };
      try {
        const totals = await combinedReport(full.from, full.to, ({ from, to, pages }, i) => {
          if (!box.isConnected) controller.abort();
          controller.signal.throwIfAborted();
          progress.textContent = `Reading page ${i + 1} of ${pages} · ${from} through ${to} UTC`;
          return api('POST', 'studio/insights', { ...filters, from, to }, i > 0, controller.signal);
        }, controller.signal);
        if (which !== revision) return;
        draw(result, totals, models, full);
        const pages = btn('View by page', () => run());
        const focused = document.activeElement === cancel;
        fill(out, h('div', { class: 'row tight-wrap' }, h('strong', {}, `Combined · ${full.from} through ${full.to} UTC`), pages), result);
        if (focused) pages.focus();
      } catch (e) {
        if (which === revision && !controller.signal.aborted) {
          const error = h('p', { role: 'alert', tabindex: -1 }, progress.textContent + ' · ' + e.message);
          const focused = document.activeElement === cancel;
          fill(out, error);
          if (focused) error.focus();
        }
      } finally {
        if (pending === controller) pending = null;
      }
      return;
    }
    const navigation = range.pages > 1 && h('nav', { class: 'row tight-wrap', 'aria-label': 'Report dates' },
      btn('Previous dates', () => run(index - 1), '', { disabled: index === 0 }),
      h('strong', {}, `Page ${index + 1} of ${range.pages} · ${range.from} through ${range.to} UTC`),
      btn('Next dates', () => run(index + 1), '', { disabled: index + 1 === range.pages }),
      btn('Combine dates', () => run(0, false, true)),
      hint('Figures, CSV downloads and AI assessments cover this page only.'));
    if (!explain) fill(out, hint('Reading process history…'));
    try {
      const page = await api('POST', 'studio/insights', { ...filters, explain });
      if (which !== revision) return;
      draw(result, page, models, filters, () => run(index, true));
      fill(out, navigation, result);
    } catch (e) {
      if (which === revision) {
        if (explain) throw e;
        fill(out, navigation, h('p', { role: 'alert' }, e.message));
      }
    }
  }
  apps.onchange = () => load().catch(e => fill(out, hint(e.message)));
  year.oninput = from.oninput = to.oninput = choices.onchange = clear;
  fill(box, h('section', { class: 'block' }, h('div', { class: 'row tight-wrap' },
    field('Application', apps), field('Process models', choices, 'Leave empty for all visible models, up to 100.'),
    field('From (UTC)', from), field('Through (UTC)', to), btn('Analyze', () => run(), 'primary')),
    h('div', { class: 'row tight-wrap' }, field('Calendar year (UTC)', year), btn('Analyze year', analyzeYear)),
    hint('For longer ranges, Analyze opens pages of up to 92 days. Choose Combine dates for totals. Linked figures list only processes you started or can repair.')), out);
  await load();
  if (choices.length) await run();
}

function draw(out, p, names, filters, explain) {
  const name = m => names.get(m);
  const inspect = (title, refs) => {
    const body = h('div', {});
    function show(at) {
      const rows = refs.slice(at, at + 50).map(i => {
        const r = p.runs[i];
        return ['#' + r.id, name(r.model), r.version, (r.status || 'Unknown') + (r.archive ? ' · archived' : ''), r.start || '—', r.end || '—', seconds(r.cycle)];
      });
      fill(body, h('div', { class: 'row' }, btn('Previous', () => show(at - 50), '', { disabled: !at }),
        (at + 1) + '–' + (at + rows.length) + ' of ' + refs.length, btn('Next', () => show(at + 50), '', { disabled: at + 50 >= refs.length })),
        table(['Process', 'Model', 'Version', 'Status', 'Started (UTC)', 'Ended (UTC)', 'Cycle'], rows));
    }
    show(0);
    dialog(title, body, [], 'wide');
  };
  const metric = (label, refs, value = refs?.length) => refs?.length ?
    h('button', { type: 'button', class: 'linkish', title: label + ' · show processes', onclick: () => inspect(label, refs) }, value) : value;
  const card = (label, refs, value) => h('section', { class: 'mon-card' }, h('h2', {}, label), h('strong', {}, metric(label, refs, value)));
  const csv = [['Section', 'Model', 'Item', 'Measure', 'Value', 'From UTC', 'Through UTC']];
  function group(title, heads, entries, labels, values, refs, description) {
    const columns = heads.map((_, k) => k).filter(k => !p.combined || !heads[k].startsWith('P90'));
    const rows = entries.map((e, i) => {
      const [model, item] = labels(e, i);
      const measures = values(e);
      return [model, item, ...columns.map(k => {
        const v = measures[k];
        csv.push([title, model, item, heads[k], v, filters.from, filters.to]);
        return metric(item + ' · ' + heads[k], refs(e, k), heads[k].endsWith('(s)') ? seconds(v) : v);
      })];
    });
    return h('section', { class: 'block' }, h('h2', {}, title), hint(description),
      table(['Model / type', 'Item', ...columns.map(k => heads[k].replace(' (s)', ''))], rows, 'No matching observations.'));
  }
  const cycles = p.combined ? ['mean', 'n'] : ['median', 'p90'];
  for (const k of cycles) csv.push(['Cycle', '', '', (k === 'n' ? 'Samples' : k + ' (s)'), p.cycle?.[k], filters.from, filters.to]);
  for (const k of ['started', 'completed']) csv.push(['Total', '', '', k, p[k + 'Count'], filters.from, filters.to]);
  const peak = Math.max(0, ...p.days.flatMap(d => [d.startedCount, d.completedCount]));
  const bar = (d, k) => {
    const refs = d[k], n = d[k + 'Count'], label = d.day + ' · ' + n + ' ' + k;
    return h(refs?.length ? 'button' : 'span', { class: k, title: label,
      ...(refs?.length ? { type: 'button', 'aria-label': label, onclick: () => inspect(label, refs) } : {}),
      style: { height: 100 * n / (peak || 1) + '%', minHeight: n ? '3px' : '0' } });
  };
  const highs = p.days.flatMap(d => ['started', 'completed'].filter(k => d[k + 'Count'] === peak).flatMap(k => d[k] || []));
  const chart = h('section', { class: 'block' }, h('h2', {}, p.combined ? 'Monthly volume · UTC' : 'Daily volume · UTC'),
    h('div', { class: 'volume-key' }, h('span', { class: 'started' }, 'Started'), h('span', { class: 'completed' }, 'Completed'), h('span', {}, 'Peak ', metric('Peak days', [...new Set(highs)], peak))),
    h('div', { class: 'volume-chart' }, p.days.map(d => h('div', { title: d.day }, bar(d, 'started'), bar(d, 'completed')))),
    h('div', { class: 'volume-dates' }, h('time', {}, filters.from), filters.to !== filters.from && h('time', {}, filters.to)));
  const volume = p.days.map(d => {
    for (const k of ['started', 'completed']) csv.push(['Volume', '', d.day, k, d[k + 'Count'], filters.from, filters.to]);
    return [d.day,
      metric(d.day + ' starts', d.started, d.startedCount), metric(d.day + ' completions', d.completed, d.completedCount)];
  });
  const version = e => name(e.model) + ' v' + e.version;
  const step = e => [version(e), e.name + ' (#' + e.node + ')'];
  const total = (refs, value, label) => {
    csv.push(['Tasks', '', '', label, value, filters.from, filters.to]);
    return metric(label, refs, value);
  };
  const limit = 'Only the latest 500 timed visits per process are kept. Older visits still count toward totals, but their recorded times are excluded from averages and percentiles.';
  if (p.trimmedHistories) csv.push(['Bottlenecks', '', limit, 'Processes with older timings discarded', p.trimmedHistories, filters.from, filters.to]);
  const blocks = [
    p.trimmedHistories > 0 && h('p', { class: 'notice' },
      'Timing history rolled over for ' + p.trimmedHistories + (p.trimmedHistories === 1 ? ' process. ' : ' processes. '), limit),
    group('Bottlenecks', ['Visits', 'Timed', 'Mean (s)', 'P90 (s)', 'Mean wait (s)', 'P90 wait (s)'], p.steps,
      (e, i) => [version(e), (i + 1) + '. ' + step(e)[1]],
      e => [e.count, e.duration?.n || 0, e.duration?.mean, e.duration?.p90, e.wait?.mean, e.wait?.p90],
      (e, k) => k ? e.timed : e.runs, 'Visits include open steps. Rank and timing use completed samples, including waits. Older histories may lack timings or routes. Rows use the recorded model version. Missing names appear as step numbers.'),
    group('Waiting now', ['Open', 'Mean age (s)', 'P90 age (s)'], p.steps.filter(e => e.open.count), step,
      e => [e.open.count, e.age?.mean, e.age?.p90], (e, k) => k ? e.aged : e.open.runs,
      'Current token waits, including errors. Age uses the longest timed wait per process at this step.'),
    group('Rework', ['Processes', 'Extra visits'], p.steps.filter(e => e.loopCount), step,
      e => [e.loopCount, e.extra], e => e.loops, 'Steps visited more than once in the same process, including open visits.'),
    group('Gateway paths', ['Traversals'], p.paths, e => [version(e), e.from + ' → ' + e.to + ' (' + e.edge.join(' → ') + ')'],
      e => [e.taken.count], e => e.taken.runs, 'Each selected branch counts once per traversal.'),
    group('Task assignments', ['Total', 'Open', 'Overdue'], p.people, e => [e.kind, e.name || 'Unassigned'],
      e => [e.all.count, e.open.count, e.overdue.count], (e, k) => [e.all, e.open, e.overdue][k].runs,
      [total(p.taskRuns, p.taskCount, 'Distinct tasks'), ' distinct tasks · ', total(p.lateRuns, p.lateCount, 'Overdue tasks'),
        ' overdue. Shared tasks count for each assignee. Individual rows cover only models you can repair. Older archives may lack assignments.'])
  ];
  fill(out, h('div', { class: 'row tight-wrap report-actions' }, btn('Download CSV', () => download(csv)),
    p.ai && (p.startedCount || p.completedCount) > 0 && [btn('What’s slowing this down?', explain), hint('Refresh and send aggregate numbers only to the AI service.')]),
    p.detailsLimited && h('p', { class: 'notice' }, 'Totals include all matching processes. Details cover the 5,000 most recently started processes you can open across this report. Narrow the date range for more detail.'),
    p.summary && h('section', { class: 'block' }, h('h2', {}, 'AI assessment'), h('p', { style: { whiteSpace: 'pre-wrap' } }, p.summary)),
    h('div', { class: 'mon' }, card('Started', p.started, p.startedCount), card('Completed', p.completed, p.completedCount),
      p.combined ? [card('Mean cycle', [], seconds(p.cycle?.mean)), card('Timed completions', [], p.cycle?.n || 0)] :
        [card('Median cycle', p.measured, seconds(p.cycle?.median)), card('P90 cycle', p.measured, seconds(p.cycle?.p90))]),
    p.combined && hint('Means use all timed samples. Open a page for percentiles, process details and AI assessment. Each page reflects data when read.'),
    hint('Cycle times cover completions in the range. Steps, paths and assignments cover processes started in the range.'),
    chart, h('details', {}, h('summary', {}, p.combined ? 'Monthly counts' : 'Daily counts'),
      h('div', { style: { maxHeight: '250px', overflow: 'auto' } }, table([p.combined ? 'Month' : 'Day', 'Started', 'Completed'], volume.reverse()))),
    (p.startedCount || p.completedCount) ? blocks : hint('No processes started or completed in this period.'));
}

function download(rows) {
  const cell = value => {
    const text = String(value ?? '');
    return '"' + (/^\s*[=+@-]/.test(text) ? "'" : '') + text.replaceAll('"', '""') + '"';
  };
  const url = URL.createObjectURL(new Blob([rows.map(r => r.map(cell).join(',')).join('\r\n') + '\r\n'], { type: 'text/csv;charset=utf-8' }));
  h('a', { href: url, download: insightsTitle() + '.csv' }).click();
  setTimeout(() => URL.revokeObjectURL(url), 30000);
}
