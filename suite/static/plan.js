// Application drafts live in this tab. Only Build it sends a plan to Designer for creation.
import { h, fill, dialog, field, input, select, btn, session, api, go, confirmBox, onPage } from './core.js';
import { encodeDocument, forgetNames } from './expr.js';
import { comparePlans } from './plan-diff.js';
import { term } from './terms.js';

const builder = () => term('appPlanner');
const row = (...children) => h('div', { class: 'plan-row' }, children);
const note = text => h('p', { class: 'muted' }, text);
const blankRecord = () => ({ name: '', fields: [{ name: 'title', type: 'Text' }] });
const blankProcess = record => ({ name: '', record, steps: [{ type: 'start', name: 'Start' }, { type: 'write', name: 'Save' }] });

export async function describe(name, prefix, description, app) {
  const here = onPage(), path = 'studio/plans' + (app ? '/' + encodeURIComponent(app) : '');
  const existing = app && await api('GET', path);
  if (existing) ({ name, prefix } = existing);
  const references = type => (existing?.records || []).filter(r => r.fields.some(f =>
    type === 'Integer' ? f.type === 'Integer key' : type === 'Text' && /^(Text|UUID) key$/i.test(f.type))).map(r => r.name);
  const trimmedNote = () => note('Existing application summary trimmed. Some objects, fields or relationships were omitted. Check the design before building.');
  function inventory() {
    return existing && h('details', { open: true }, h('summary', {}, name + ' · ' + prefix + ' · Existing objects (read only)'),
      existing.trimmed && trimmedNote(),
      existing.records.map(r => h('div', { class: 'plan-card' }, h('strong', {}, r.name),
        note(r.fields.map(f => f.name + ' (' + f.type + ')').join(', ')),
        r.relationships.map(x => note(x.name + ' · ' + x.type + ' → ' + x.target)))),
      note('Groups · ' + (existing.groups.join(', ') || 'None')),
      note('Processes · ' + (existing.processes.join(', ') || 'None')));
  }
  const key = 'pp-plan-' + session.user.username + (app ? '/' + app : '');
  const ai = await api('GET', 'studio/ai').catch(() => ({}));
  here();
  const enabled = ai.enabled && !ai.valid;
  let draft;
  try { draft = JSON.parse(sessionStorage.getItem(key)); } catch { /* storage disabled */ }
  const panel = h('div', { class: 'plan-panel' }), status = h('p', { role: 'status' });
  const box = dialog(app ? 'Add with the ' + builder() : 'Describe it · ' + builder(), [panel, status], [], 'big');
  const footer = h('footer', { class: 'plan-footer' });
  let tab = 'Overview', busy = false;
  const fail = message => { status.textContent = message; status.scrollIntoView({ block: 'nearest' }); };
  function persist() {
    try { sessionStorage.setItem(key, JSON.stringify(draft)); }
    catch { fail('Browser storage unavailable. Keep this window open to keep your draft.'); }
  }
  function remember(label) {
    const history = draft.history;
    if (JSON.stringify(history.at(-1)?.plan) !== JSON.stringify(draft.plan))
      history.push({ label, plan: structuredClone(draft.plan) });
    if (history.length > 20) history.shift();
    persist();
  }
  async function run(message, fn) {
    if (busy) return;
    busy = panel.inert = footer.inert = true;
    status.textContent = message;
    box.el.querySelector('header button').disabled = true;
    try { await fn(); status.textContent = ''; }
    catch (e) { fail(e.message); }
    finally { busy = panel.inert = footer.inert = false; box.el.querySelector('header button').disabled = false; }
  }
  box.el.oncancel = e => { if (busy) e.preventDefault(); };
  const replace = () => !draft || confirmBox('Replace draft?', 'This clears the saved plan and its revisions in this tab.', 'Replace');
  const adminNote = () => session.user.role !== 'admin' && note(existing?.groups.length ? 'Use existing groups for tasks. Only administrators can add personas.' : 'Plans with personas or tasks need an administrator to build. Ask for a plan without them to build it yourself.');
  function begin(plan, label, problems = [], summaryTrimmed = false) {
    draft = { plan, history: [], problems, summaryTrimmed };
    remember(label); draw();
  }
  function review(r, prompt) {
    const diff = comparePlans(draft.plan, r.plan);
    function show(v) {
      if (v === undefined) return '—';
      if (!v || typeof v !== 'object') return String(v);
      if (Array.isArray(v)) return v.map(show).join('\n');
      return Object.entries(v).map(([key, value]) => key + ' · ' + show(value)).join('\n');
    }
    dialog('Review revision', [
      r.summaryTrimmed && trimmedNote(),
      note(diff.changes.length ? 'Choose which changes to accept. Check references and sample rows after keeping part of a rename.' : 'No changes proposed.'),
      r.problems.map(note),
      diff.changes.map(c => h('section', { class: 'plan-card plan-change' }, h('strong', {}, c.title),
        h('div', { class: 'two' }, [['Mine', c.old], ['Proposed', c.next]].map(([title, value]) =>
          h('div', {}, h('small', {}, title), h('div', { class: 'plan-value' }, show(value))))),
        h('label', { class: 'one' }, h('input', { type: 'checkbox', onchange: e => { c.keep = e.target.checked; } }), 'Keep my version')))
    ], [['Cancel', () => {}], diff.changes.length && ['Accept revision', () => {
      remember('Before revision');
      draft.plan = diff.result();
      draft.summaryTrimmed = r.summaryTrimmed;
      draft.problems = diff.changes.some(c => c.keep) ? [] : r.problems;
      remember(prompt.slice(0, 60)); tab = 'Overview'; draw();
    }, 'primary']].filter(Boolean), 'big');
  }
  function promptBox(revise) {
    if (!enabled) return note((ai.valid || 'AI isn’t set up here.') + ' Pictures are disabled. You can still edit and build a plan by hand.');
    const ask = h('textarea', { rows: 4, maxlength: 4000, value: revise ? '' : description, placeholder: revise ? 'Add a review before saving each request.' : 'What do people need to do? What should the app track?' });
    const formats = ['.docx'];
    if (!['openai', 'azure'].includes(ai.provider)) formats.push('.pdf');
    if (!ai.pictureDisabled) formats.push('.png', '.jpg', '.jpeg');
    const file = h('input', { type: 'file', accept: formats.join(',') });
    const limits = ai.pictureDisabled || 'Whiteboard or flowchart photo (PNG or JPEG) up to ' + ai.pictureMiB + ' MiB';
    const attachment = async () => {
      const f = file.files[0];
      if (!f) return null;
      const ext = f.name.slice(f.name.lastIndexOf('.')).toLowerCase();
      if (!formats.includes(ext)) throw Error('Choose one of ' + formats.join(', '));
      if (!['.docx', '.pdf'].includes(ext) && f.size > ai.pictureMiB * 1048576) throw Error(limits);
      return encodeDocument(f);
    };
    return [field(revise ? 'Revision instructions' : 'Describe your application', ask),
      field('Attachment (optional)', file, limits + '. Documents up to 8 MiB (' + formats.filter(x => ['.docx', '.pdf'].includes(x)).join(', ') + '). Your instructions, attachment' + (app ? ', existing design names and types' : '') + (revise ? ' and current plan' : '') + ' go to ' + ai.provider + '.'),
      btn(revise ? 'Ask the ' + builder() + ' to revise' : 'Draft plan', () => run('Drafting…', async () => {
        const prompt = ask.value.trim();
        if (!prompt) throw Error('Enter instructions first.');
        const document = await attachment();
        if (!revise && !await replace()) return;
        const r = await api('POST', 'studio/ai/draft', { mode: 'plan', name, prefix, current: revise ? JSON.stringify(draft.plan) : '', prompt, document, app });
        if (!revise) return begin(r.plan, 'First draft', r.problems, r.summaryTrimmed);
        review(r, prompt);
      }), 'primary')];
  }
  fill(panel, inventory(), adminNote(), draft && btn('Resume draft · ' + (draft.plan.name || 'Untitled'), draw, 'primary'), promptBox(false),
    btn('Start from a blank plan', async () => await replace() && begin({ name, prefix, personas: [], records: app ? [] : [blankRecord()], processes: [], pages: app ? [] : [{ name: 'Records', type: 'list', target: '' }], questions: [], assumptions: [] }, 'Blank plan')));

  function draw() {
    const p = draft.plan;
    if (app) Object.assign(p, { name, prefix });
    const personas = [...p.personas, ...(existing?.groups || [])];
    const records = p.records.map(r => r.name), processes = p.processes.map(m => m.name);
    const oldTargets = page => page.type === 'form' ? existing?.processes || [] : (existing?.records || []).map(r => r.name);
    const pageTargets = page => [...(page.type === 'form' ? processes : records), ...oldTargets(page)];
    const choices = (r, f) => [...(f.type === 'Integer' ? records.filter(n => n && n !== r.name) : []), ...references(f.type)];
    const tabs = ['Overview', 'Records', 'Processes', 'Pages', 'Revisions'];
    const change = fn => { fn(); persist(); draw(); };
    function text(label, obj, k, rename) {
      let old = obj[k];
      const el = input(old, { oninput: () => { obj[k] = el.value; persist(); } });
      if (rename) el.onchange = () => { rename(old, el.value); old = el.value; persist(); };
      return field(label, el);
    }
    function choose(label, obj, k, options, then) {
      const sel = select([...new Set(options)], obj[k], { onchange: () => change(() => {
        remember('Before changing ' + label.toLowerCase()); obj[k] = sel.value; then?.(sel.value);
      }) });
      const value = obj[k] ?? '';
      if (!options.some(o => (Array.isArray(o) ? o[0] : o) === value)) {
        sel.prepend(h('option', { disabled: true, selected: true }, value ? 'Missing · ' + value : 'Choose…'));
      } else sel.value = value;
      return field(label, sel);
    }
    const add = (label, arr, make) => btn(label, () => change(() => arr.push(make())), 'small');
    const remove = (arr, i, after) => btn('Remove', () => change(() => {
      remember('Before removal'); arr.splice(i, 1); after?.();
    }), 'small');
    const card = (...body) => h('section', { class: 'plan-card' }, body);
    function reviewBuild() {
      const full = n => p.prefix + ' ' + (n || 'Untitled');
      const lines = (title, values) => values.length > 0 && [
        h('h3', {}, title), h('ul', {}, values.map(v => h('li', {}, v)))
      ];
      const groups = p.personas.map(full);
      if (!app && session.user.role === 'admin') groups.unshift(full('Users'), full('Administrators'));
      const tasks = p.processes.flatMap(m => m.steps.filter(x => x.type === 'task').map(x => {
        const group = p.personas.includes(x.persona) ? 'new group ' + full(x.persona)
          : existing?.groups.includes(x.persona) ? 'existing group ' + x.persona
          : 'check group ' + (x.persona || '(unassigned)');
        return full(m.name) + ' / ' + x.name + ' → ' + group;
      }));
      const links = p.records.flatMap(r => r.fields.filter(f => f.references).map(f => {
        const target = records.includes(f.references) ? 'new record ' + full(f.references)
          : references(f.type).includes(f.references) ? 'existing record ' + f.references
          : 'check record ' + f.references;
        return full(r.name) + '.' + f.name + ' → ' + target;
      }));
      const site = app ? full(p.pages[0]?.name) + ' Site' : full('Site');
      dialog('Review before building', [
        h('strong', {}, (app ? 'Add to ' : 'Create application and folders for ') + p.name),
        (existing?.trimmed || draft.summaryTrimmed) && trimmedNote(),
        lines('Task assignments', tasks), lines('Record references', links),
        lines('New groups', groups),
        lines('New records', p.records.map(r => full(r.name) + ' · ' + (r.fields.length + 1) + ' fields including id · ' + (r.rows?.length || 0) + (r.rows?.length === 1 ? ' sample row' : ' sample rows'))),
        p.records.length > 0 && note('Each record gets a table, forms, a summary and actions. Planned processes replace the default create action.'),
        lines('New processes', p.processes.map(m => full(m.name) + ' → ' + full(m.record))),
        lines('New site · ' + site, p.pages.map(x => x.name + ' (' + x.type + ') → ' + (oldTargets(x).includes(x.target) ? x.target : full(x.target)))),
        missing.map(msg => h('p', { class: 'error' }, msg))
      ], [['Back to plan', () => {}], ['Build it', () => {
        run('Building…', async () => {
          const result = await api('POST', path + '/build', p);
          box.close();
          try { sessionStorage.removeItem(key); sessionStorage.removeItem('pp-apps'); } catch { /* storage disabled */ }
          forgetNames(); here(); go('/papillon/suite/design/app/' + result.uuid);
        });
      }, 'primary']]);
    }
    function overview() {
      return [app ? inventory() : row(text('Application name', p, 'name'), text('Prefix', p, 'prefix')),
        app ? note('Only additions are editable. Leave Pages empty to skip creating a separate site.') : note('Names start with a letter and can contain letters, numbers and spaces. Use up to ten letters or numbers for the prefix.'),
        h('div', { class: 'plan-summary' }, [['Records', p.records], ['Processes', p.processes], ['Pages', p.pages]].map(([label, entries]) =>
          h('div', {}, h('strong', {}, label), h('div', {}, entries.map(x => x.name || 'Untitled').join(', ') || 'None')))),
        h('h3', {}, 'Personas'), note('Each persona becomes a group. Only administrators can create groups. Assign members after building.'),
        p.personas.map((_, i) => row(text('Persona', p.personas, i, (old, n) => {
          for (const m of p.processes) for (const x of m.steps) if (x.persona === old) x.persona = n;
        }), remove(p.personas, i))), add('Add persona', p.personas, () => ''),
        ['questions', 'assumptions'].map(k => [h('h3', {}, k === 'questions' ? 'Questions' : 'Assumptions'),
          p[k].length ? p[k].map((_, i) => row(text('Review note', p[k], i), remove(p[k], i))) : note('None')]),
      ];
    }
    function record(r, i) {
      const samples = h('div', { class: 'plan-samples' });
      function sample(v, j) {
        return row(r.fields.filter(f => f.name).map(f => {
          const k = f.name;
          const el = f.type === 'Boolean' ? select(['', 'true', 'false'], String(Object.hasOwn(v, k) ? v[k] : ''))
            : input(String(Object.hasOwn(v, k) ? v[k] : ''), { type: f.type === 'Date' ? 'date' : ['Decimal', 'Integer'].includes(f.type) ? 'number' : 'text', step: f.type === 'Decimal' ? 'any' : '1' });
          el.oninput = () => {
            if (el.value === '') delete v[k];
            else v[k] = f.type === 'Boolean' ? el.value === 'true' : el.type === 'number' ? el.valueAsNumber : el.value;
            persist();
          };
          return field(k, el);
        }), remove(r.rows, j));
      }
      const refreshSamples = () => fill(samples, (r.rows || []).map(sample));
      refreshSamples();
      return card(row(text('Record name', r, 'name', (old, n) => {
        for (const m of p.processes) if (m.record === old) m.record = n;
        for (const page of p.pages) if (page.type !== 'form' && page.target === old) page.target = n;
        for (const other of p.records) for (const f of other.fields) if (old && f.references === old) f.references = n;
      }), remove(p.records, i)), r.fields.map((f, j) => row(text('Field', f, 'name', (old, n) => {
        for (const sample of r.rows || []) if (old !== n && Object.hasOwn(sample, old)) {
          if (!Object.hasOwn(sample, n)) sample[n] = sample[old];
          delete sample[old];
        }
        refreshSamples();
      }), choose('Type', f, 'type', ['Text', 'Integer', 'Decimal', 'Boolean', 'Date'], t => {
        delete f.references;
        for (const v of r.rows || []) if (Object.hasOwn(v, f.name)) {
          const value = String(v[f.name]);
          if (t === 'Text') v[f.name] = value;
          else if (['Integer', 'Decimal'].includes(t) && Number.isFinite(Number(value))) v[f.name] = Number(value);
          else if (t === 'Boolean' && ['true', 'false'].includes(value)) v[f.name] = value === 'true';
          else delete v[f.name];
        }
      }),
      (f.type === 'Integer' || choices(r, f).length > 0 || f.references) && choose('References', f, 'references', [['', 'None'], ...choices(r, f)], n => { if (!n) delete f.references; }),
      remove(r.fields, j, () => { for (const v of r.rows || []) delete v[f.name]; }))), add('Add field', r.fields, () => ({ name: '', type: 'Text' })),
      r.rows?.length > 0 && [h('h4', {}, 'Sample rows to insert'), samples],
      btn('Add sample row', () => change(() => (r.rows ??= []).push({})), 'small'));
    }
    function process(m, i) {
      return card(row(text('Process name', m, 'name', (old, n) => {
        for (const page of p.pages) if (page.type === 'form' && page.target === old) page.target = n;
      }), choose('Record', m, 'record', records), remove(p.processes, i)),
      m.steps.map((x, j) => row(text('Step ' + (j + 1), x, 'name'),
        choose('Kind', x, 'type', ['start', 'task', 'gateway', 'write'], t => {
          if (t === 'task') x.persona = personas[0] || ''; else delete x.persona;
        }), x.type === 'task' && choose('Persona', x, 'persona', personas),
        j > 0 && btn('Move up', () => change(() => m.steps.splice(j - 1, 0, ...m.steps.splice(j, 1))), 'small'),
        remove(m.steps, j))), add('Add step', m.steps, () => ({ type: 'task', name: '', persona: personas[0] || '' })));
    }
    function revisions() {
      return [promptBox(true), h('h3', {}, 'Saved revisions'), note('Up to 20 revisions in this tab. Restoring keeps your current edits in the history.'),
        btn('Save revision', () => { remember('Manual edits'); draw(); }),
        [...draft.history].reverse().map(({ label, plan }, i) => row(h('span', { class: 'grow' }, (draft.history.length - i) + ' · ' + label),
          btn('Restore', () => { remember('Before restore'); draft.plan = structuredClone(plan); draft.problems = []; persist(); tab = 'Overview'; draw(); }, 'small')))];
    }
    const sections = {
      Overview: overview,
      Records: () => [note('Each record gets an automatic integer id, a table and create, update, delete and summary interfaces. Use letters and numbers for field names.'), p.records.map(record), add('Add record', p.records, blankRecord)],
      Processes: () => [note('Start with a form and include one write. A gateway after a task continues on approval and ends on decline. Without a process, records get a simple create form.'), p.processes.map(process), add('Add process', p.processes, () => blankProcess(records[0] || ''))],
      Pages: () => [note(app ? 'Optional. These pages open on a new site named after the first page. Existing sites stay unchanged.' : 'Lists and dashboards show records. Forms start processes.'), p.pages.map((x, i) => row(text('Page name', x, 'name'),
        choose('Page type', x, 'type', ['list', 'dashboard', 'form'], () => { x.target = pageTargets(x)[0] || ''; }),
        choose('Target', x, 'target', pageTargets(x)), remove(p.pages, i))), add('Add page', p.pages, () => ({ name: '', type: 'list', target: pageTargets({ type: 'list' })[0] || '' }))],
      Revisions: revisions
    };
    const tabsBar = row(tabs.map(t => btn(t, () => { tab = t; draw(); box.el.scrollTop = 0; }, t === tab ? 'primary' : '', { 'aria-pressed': String(t === tab) })));
    const missing = [];
    for (const r of p.records) for (const f of r.fields)
      if (f.references && !choices(r, f).includes(f.references)) missing.push(r.name + ' / ' + f.name + ' references missing record ' + f.references);
    for (const m of p.processes) {
      if (m.record && !records.includes(m.record)) missing.push(m.name + ' needs a replacement for record ' + m.record);
      for (const x of m.steps) if (x.type === 'task' && !personas.includes(x.persona)) missing.push('Choose a persona for ' + x.name);
    }
    for (const page of p.pages) if (page.target && !pageTargets(page).includes(page.target)) missing.push(page.name + ' needs a replacement for ' + page.target);
    fill(panel, tabsBar, adminNote(), draft.summaryTrimmed && !existing?.trimmed && trimmedNote(), missing.map(msg => h('p', { class: 'error' }, msg)),
      tab === 'Overview' && draft.problems?.length > 0 && [h('h3', {}, 'Problems in the AI draft'), draft.problems.map(note)],
      sections[tab]());
    if (document.activeElement === document.body) tabsBar.querySelector('[aria-pressed=true]')?.focus();
    if (!footer.isConnected) box.el.append(footer);
    fill(footer, status, btn('Save and close', () => { persist(); box.close(); }),
      btn('Review build', reviewBuild, 'primary'));
    status.textContent = '';
  }
}
