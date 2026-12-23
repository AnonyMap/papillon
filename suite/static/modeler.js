import { term } from './terms.js';
// Process modeler: steps on a canvas, flows between them, and a window of settings for each step.
import { processStatus, session, zonePicker, timeZone, fill, h, columnHead, api, icon, btn, input, select, field, toast, dialog, undoStack, popMenu, splitter, act } from './core.js';
import { objects, pick, enc, typeName, typeBox, KIND, pane, handle, openObj, createBox, duplicateBox, securityBox, versionsBox, propertiesBox } from './studio.js';
import { catalog, exprEditor, allNames } from './expr.js';

const priorities = [['0', 'High'], ['1', 'Normal'], ['2', 'Low']];
const GLYPH = { 'core.0': '▶', 'core.1': '■', 'core.2': '+', 'core.3': '○', 'core.4': '×', 'core.5': '✳', 'core.7': '◷' };
const ROUND = new Set(['core.0', 'core.1', 'core.7']), GATE = new Set(['core.2', 'core.3', 'core.4', 'core.5']), TASK = 'internal.17', SCRIPT = 'internal.16', SUB = 'internal.38', CALL = 'internal3.integration';
const GROUP = k => ROUND.has(k) || k === 'papillon.receive-message' || k === 'papillon.send-message' ? 'Events' : GATE.has(k) ? 'Gateways' : k === TASK ? 'Human Tasks' : [SCRIPT, SUB].includes(k) ? 'Activities' : 'smartServices';
const ICON = k => ({ [TASK]: 'user', [SCRIPT]: 'code', [SUB]: 'sitemap' })[k] || (/mail|message/.test(k) ? 'envelope' : /integration/.test(k) ? 'bolt' : /delete/.test(k) ? 'trash' : 'database');
const ABOUT = { 'core.1': 'A path ends here', 'core.2': 'Starts every path at once, or waits for all of them', 'core.3': 'Takes every path whose condition is true', 'core.4': 'Takes the first path whose condition is true', 'core.7': 'Waits for a time or a condition', [TASK]: 'A form someone fills in', [SCRIPT]: 'Calculates and saves values', [SUB]: 'Runs another process model' };
/** Inputs offered for common smart services. */
const documentInputs = [['Name', 'Text', 'File name without the extension'], ['Folder', 'Folder', 'Optional destination'], ['Template', 'Document', 'Word template with {{field}} markers. PDF also accepts plain text.'], ['Data', 'Any Type', 'Values for the markers, such as a!map(field: pv!title)']];
const groupInput = ['Group', 'Group', 'Application group. Requires an administrator.'];
const reportInputs = [['Report', 'Any Type', 'Process report constant or report ID'], ['Context', 'Any Type', 'Process IDs, models, users or groups'], ['Filters', 'Any Type', 'Optional query filters'], ['DocumentName', 'Text', 'File name without extension'], ['SaveInFolder', 'Folder', 'Destination folder'], ['IncludeHeader', 'Boolean', 'Defaults to true']];
const entityExportInputs = [['Entity', 'Any Type', 'Data store entity constant'], ['Selection', 'Any Type', 'Optional a!querySelection() of the columns'], ['Aggregation', 'Any Type', 'Or a!queryAggregation()'], ['Filters', 'Any Type', 'Optional query filters'], ['DocumentName', 'Text', 'File name without the extension'], ['SaveInFolder', 'Folder', 'Destination folder'], ['IncludeHeader', 'Boolean', 'Column names in the first row. Yes when empty.']];
const PARAMS = {
  'a!exportDataStoreEntityToExcel': entityExportInputs,
  'a!exportDataStoreEntityToCSV': entityExportInputs,
  'a!reactivateUser': [['User', 'User', 'One or more deactivated accounts. Requires an administrator.']],
  'a!incrementConstant': [['Constant', 'Text', 'Quoted UUID of an environment-specific Integer constant. Requires administrators, as Update constant does. Gives OldValue and NewValue.']],
  'a!executeStoredProcedureOnSave': [['DataSource', 'Text', 'jdbc/Papillon'], ['ProcedureName', 'Text', 'One that an administrator listed in procedures.save'], ['Inputs', 'Any Type', 'List of a!storedProcedureInput()'], ['Timeout', 'Integer', 'Seconds, 1 to 30']],
  'appian.system.smart-services.complete-task-2': [['TaskId', 'Integer', 'Open task in another process'], ['TaskInputs', 'Any Type', 'Optional map of input names to values']],
  'a!cancelProcess': [['ProcessId', 'Integer', 'Process to cancel, including its synchronous children']],
  'appian.system.smart-services.constant-update': [['Constant', 'Text', 'Quoted UUID of an environment-specific constant. Both publisher and runner must be administrators.'], ['NewValue', 'Any Type', 'One text, integer or boolean value matching the constant type']],
  'a!moveFolder': [['Folder', 'Folder', 'Folder to move'], ['DestinationFolder', 'Folder', 'New parent folder'], ['DestinationKC', 'Folder', 'Alternatively, a knowledge center']],
  'a!editFolderProperties': [['Folder', 'Folder', 'Folder to rename'], ['Name', 'Text', 'New folder name']],
  'internal2.movedocument': [['Content', 'Document', 'Document to move'], ['Destination', 'Folder', 'Destination folder']],
  'a!exportProcessReportToExcel': reportInputs,
  'a!exportProcessReportToCSV': reportInputs,
  'a!writeToMultipleDataStoreEntities': [['ValuesToStore', 'Any Type', 'List of a!entityData() values from the same data store']],
  'a!syncRecords': [['RecordType', 'Any Type', 'Record type reference'], ['Identifiers', 'Any Type', 'One to 1,000 record keys']],
  'a!editGroup': [groupInput, ['Name', 'Text', 'New group name. Leave empty to keep the name.'], ['Description', 'Text', 'New group description']],
  'a!deleteGroup': [groupInput],
  'a!addAdminsToGroup': [groupInput, ['NewAdministrators', 'UserOrGroup?list', 'Users or groups to make administrators']],
  'a!removeGroupAdmins': [groupInput, ['AdministratorsToRemove', 'UserOrGroup?list', 'Users or groups to remove as administrators']],
  'internal.9': [['FolderName', 'Text', 'Name of the new folder'], ['ParentFolder', 'Folder', 'Optional parent folder'], ['KnowledgeCenter', 'Folder', 'Optional top-level folder']],
  'internal.19': [['UsersAndGroups', 'UserOrGroup?list', 'Direct members to add'], ['Group', 'Group', 'Requires an administrator']],
  'appian.system.smart-services.write-to-data-store': [['DataStoreEntity', 'Any Type', 'Data store entity constant'], ['ValueToStore', 'Any Type', 'One row or a list of rows'], ['PauseOnError', 'Boolean', 'false returns ac!ErrorOccurred on failure']],
  'appian.system.smart-services.start-process-2': [['ProcessModel', 'Text', 'Process model ID'], ['ProcessParameters', 'Any Type', 'Map of input values']],
  'internal2.lockdocument': [['Document', 'Document', 'Document to lock']],
  'internal2.unlockdocument': [['Document', 'Document', 'Document to unlock']],
  'internal2.setgroupattributes': [['Group', 'Group', 'Requires an administrator'], ['Attributes', 'Any Type', 'Map of attribute names to new values']],
  'papillon.edit-document-properties': [['Document', 'Document', 'Uploaded document'], ['Name', 'Text', 'New name without extension'], ['Description', 'Text', 'Optional description']],
  'papillon.create-knowledge-center': [['Name', 'Text', 'Name of the new top-level folder']],
  'papillon.generate-pdf': [...documentInputs, ['Interface', 'Any Type', 'For a text PDF without a template, enter an interface expression']],
  'papillon.generate-docx': documentInputs,
  'papillon.generate-text': documentInputs.map(x => x[0] === 'Template' ? ['Template', 'Document', 'A .txt or .html file with {{field}} markers. The new file is of the same kind.'] : x),
  'papillon.update-user-profile': [['User', 'User', 'Requires an administrator'], ...['FirstName', 'LastName', 'Email', 'Department', 'Supervisor', 'Zone'].map(k => [k, k === 'Supervisor' ? 'User' : 'Text', 'Leave empty to keep the current value'])],
  'papillon.change-user-groups': [['User', 'User', 'Requires an administrator'], ['AddGroups', 'Group?list', 'Direct memberships to add'], ['RemoveGroups', 'Group?list', 'Direct memberships to remove. Rules still apply.']],
  'papillon.receive-message': [['Correlation', 'Text', 'Wait for an exact match, for example pv!orderId']],
  'papillon.send-message': [['ProcessModel', 'Text', 'Receiving process model UUID as a string or a process model constant'], ['Correlation', 'Text', 'For example pv!orderId'], ['Body', 'Any Type', 'Data for each active listener']],
  'papillon.remove-group-members': [['UsersAndGroups', 'UserOrGroup?list', 'Direct members to remove, such as touser("ana")'], ['Group', 'Group', 'The group to change. Requires an administrator.']],
  'appian.system.smart-services.post-custom-event-to-feed-5': [['FeedId', 'Any Type', 'The feed, such as cons!EQ_NEWS_FEED'], ['Message', 'Text', 'What the entry says'], ['Viewers', 'Any Type', 'People or groups who see it. Leave empty for everyone who can see the feed'], ['RecordTags', 'Any Type', 'Use a!toRecordIdentifier(recordType, identifier) for the records this post is about']], 'appian.system.smart-services.post-comment-to-feed-2': [['EntryId', 'Text', 'The entry, from Post event to feed'], ['Message', 'Text', 'The comment']], 'internal3.write_records_to_source_23r3': [['Records', 'Any Type', 'Records to write, such as pv!request']], 'internal3.delete_records_from_source_23r4': [['Records', 'Any Type', 'Records to delete']], 'internal3.sendemail3': [['To', 'Any Type', 'People, groups or addresses'], ['Cc', 'Any Type', 'Send visible copies'], ['Bcc', 'Any Type', 'Send blind copies'], ['ReplyTo', 'Any Type', 'Where replies go'], ['Attachments', 'Any Type', 'One or more documents, up to 16 MiB in all'], ['IsHTML', 'Boolean', 'Defaults to true'], ['Subject', 'Text', 'Text in quotes, or an expression'], ['BodyHTML', 'Text', 'The message'], ['PauseOnError', 'Boolean', 'false carries on if sending fails']], [CALL]: [['Integration', 'Any Type', 'Chosen above']] };
let seq = 0, clip = null, channel, owner;
// Designer opens models in separate tabs. Keep the clipboard in memory for this login.
function shareSteps() {
  const key = JSON.stringify([session.user?.username, session.signIn?.at]);
  if (owner === key) return;
  channel?.close();
  owner = key; clip = null;
  if (!window.BroadcastChannel || !session.user) return;
  channel = new BroadcastChannel('papillon-steps-' + key);
  channel.onmessage = ({ data }) => {
    if (key !== JSON.stringify([session.user?.username, session.signIn?.at])) return;
    if (data === 'request') { if (clip) channel.postMessage(clip); }
    else if (typeof data?.steps === 'string' && (!clip || data.at >= clip.at)) clip = data;
  };
  channel.postMessage('request');
}

// Keep the shared expression catalog unchanged when opening several models.
function offeredSteps(steps) {
  const extra = [
    ['a!editGroup', 'Edit group'], ['a!deleteGroup', 'Delete group'],
    ['a!addAdminsToGroup', 'Add admins to group'], ['a!removeGroupAdmins', 'Remove group admins'],
    ['appian.system.smart-services.complete-task-2', 'Complete task'], ['a!cancelProcess', 'Cancel process'],
    ['appian.system.smart-services.constant-update', 'Update constant'],
    ['a!moveFolder', 'Move folder'], ['a!editFolderProperties', 'Edit folder properties (rename)'],
    ['internal2.movedocument', 'Move document'],
    ['a!exportProcessReportToExcel', 'Export process report to Excel'], ['a!exportProcessReportToCSV', 'Export process report to CSV'],
    ['a!writeToMultipleDataStoreEntities', 'Write to multiple data store entities'], ['a!syncRecords', 'Sync records'],
    ['a!exportDataStoreEntityToExcel', 'Export data store entity to Excel'], ['a!exportDataStoreEntityToCSV', 'Export data store entity to CSV'],
    ['a!reactivateUser', 'Reactivate user'], ['a!incrementConstant', 'Increment constant'], ['a!executeStoredProcedureOnSave', 'Execute stored procedure'],
  ];
  const out = steps.slice();
  out.splice(1 + out.findIndex(s => s.kind === 'papillon.remove-group-members'), 0,
    ...extra.filter(([kind]) => !steps.some(s => s.kind === kind)).map(([kind, label]) => ({ kind, label })));
  return out;
}

// Literal limits are known here. Expressions go through the model's parser
// check and can depend on process variables at runtime.
function timingProblems(n) {
  const errors = [], mu = n.multi;
  const check = (field, value, max) => {
    const t = (value || '').replace(/^\s*=/, '').trim();
    if (!t) errors.push([field, 'Enter a value or expression for “' + field + '”']);
    else if (/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(t) &&
      (!Number.isFinite(+t) || +t <= 0 || max && (!Number.isInteger(+t) || +t > max))) {
      errors.push([field, field + (max ? ' must be a whole number from 1 to ' + max : ' must be greater than zero')]);
    }
  };
  for (const t of n.timers) {
    if (!t.amounts.length && !t.absolute.replace(/^\s*=/, '').trim()) errors.push([n.kind === 'core.7' ? 'Date or date and time' : 'Date and time to start', 'Enter the date to wait for']);
    if (n.kind !== 'core.7') for (const [, value] of t.amounts) check('Wait: how many', value);
  }
  if (n.quickTask && (mu || n.timers.length)) errors.push(['Quick task', 'Remove scheduled starts and multiple instances before choosing Quick task']);
  if (n.repeat) {
    for (const [, v] of n.repeat.amounts) check('Repeat every', v);
    if (n.repeat.end === 'count') check('Total runs', n.repeat.value, 2147483647);
    else if (n.repeat.end && !n.repeat.value.trim()) errors.push(['Stop repeating', 'Enter a date or condition']);
  }
  if (mu) {
    if (mu.kind === 2) {
      if (!mu.expr.replace(/^\s*=/, '').trim()) errors.push(['List expression', 'Choose a list or enter a list expression']);
    } else check('How many times', mu.expr, 1000);
    if (!mu.sequential && mu.after === 'count') {
      const total = mu.kind === 4 && Number(mu.expr.replace(/^\s*=/, ''));
      check('How many have to be done', mu.count, total > 0 && Number.isInteger(total) ? Math.min(total, 1000) : 1000);
    }
  }
  return errors;
}

export async function modeler(st, body) {
  shareSteps();
  // An unpublished draft opens in place of the published model, as in Appian
  const draft = st.o.draft && await api('GET', `studio/objects/${enc(st.o.uuid)}/draft`).catch(() => null);
  if (draft) st.o.model = draft.model;
  const m = st.o.model, ro = !st.can, [cat, all] = await Promise.all([catalog(), objects()]);
  const stepsOffered = offeredSteps(cat.steps), known = new Set(stepsOffered.map(s => s.kind));
  const label = k => stepsOffered.find(s => s.kind === k)?.label || ({ 'internal3.write_records_to_source': 'Write records', 'appian.system.smart-services.write-to-data-store': 'Write to data store entity', 'core.5': 'Complex gateway' })[k] || k.split('.').at(-1).replace(/[-_]/g, ' ');
  let sel = new Set(), flow = null, view = null, live = null, issues = null;
  const svg = h('svg', { class: 'modeler', tabindex: 0, role: 'application', 'aria-label': 'Process steps. Tab moves between steps, arrow keys move the selected ones, Enter opens settings.' }), side = h('div', { class: 'pane flush' }), bottom = h('div', { class: 'issues', hidden: true });
  m.lanes ??= [];
  // Lanes are bands from the top; a step is in the lane its centre is over, as in Appian
  const laneAt = y => { if (!m.lanes.length) return null; let top = 0; for (let i = 0; i < m.lanes.length; i++) { top += Math.max(40, +m.lanes[i].size || 200); if (y < top) return i; } return m.lanes.length - 1; };
  const laneOf = n => n.lane != null && m.lanes[n.lane] ? m.lanes[n.lane] : null;
  // Which draft and which published version these edits began from
  let draftAt = draft?.at ?? null, base = draft?.base ?? st.o.version;
  // Publishing an old draft must compare against its original model.
  let oldDraft = draft && base !== st.o.version;
  st.beforeSave = async () => {
    const current = await api('GET', 'studio/objects/' + enc(st.o.uuid));
    if ((current.draft?.at ?? null) === draftAt) return true;
    dialog('Draft changed', 'Copy your edits, then reload to see the latest draft or published model.', [['Keep editing', () => {}]]);
    return false;
  };
  async function saveDraft() {
    if (!st.dirty) return toast('There are no changes to keep as a draft');
    if (st.savingDraft || st.publishing()) return toast('A save is already in progress');
    const submitted = st.editNumber();
    st.savingDraft = true;
    let r;
    try {
      if (!await st.beforeSave()) return;
      r = await api('PUT', `studio/objects/${enc(st.o.uuid)}/draft`, { ...collectModel(), base, draft: draftAt });
    } finally { st.savingDraft = false; }
    draftAt = r.at;
    st.o.draft = true; st.drafted = st.editNumber() === submitted; st.status();
    toast(st.drafted ? `Draft saved. Processes still start from version ${st.o.version}` : 'Draft saved, but newer edits are still unsaved'); draftNote({ by: 'you', at: r.at, base });
  }
  function discardDraft() {
    if (st.savingDraft || st.publishing()) return toast('Wait for the save to finish', true);
    dialog('Discard the draft?', h('p', {}, `The model goes back to version ${st.o.version}, the one processes start from.`), [['Cancel', () => {}], ['Discard', async () => { if (!await st.beforeSave()) return false; await api('DELETE', `studio/objects/${enc(st.o.uuid)}/draft` + (draftAt ? '?draft=' + enc(draftAt) : '')); toast('Draft discarded'); st.again(); }, 'danger']]);
  }
  const draftNote = d => fill(st.newer, h('div', { class: 'notice info row', role: 'status' }, h('span', { class: 'grow' }, `This is a draft saved by ${d.by} on ${new Date(d.at).toLocaleString(undefined, { timeZone: timeZone() })}. Processes start from version ${st.o.version} until it’s published.` + (d.base !== st.o.version ? ` Version ${st.o.version} was published after the draft was started from version ${d.base}; publishing will check for conflicting edits.` : '')), !ro && btn('Discard Draft', discardDraft, 'small')));
  if (draft) { draftNote(draft); st.dirty = true; st.drafted = true; st.status(); }
  // Conditions have no package identifier. Keep a local key through moves,
  // dialog copies and undo. A draft still refers to the last published XML.
  let ruleKey = 0, published = new Map(), mapped = !draft || (draft.base === st.o.version && m.nodes.every(n => !n.rules.length || n.ruleSources));
  for (const n of m.nodes) {
    n.rules.forEach((r, i) => {
      r.key = ++ruleKey;
      if (mapped) published.set(r.key, draft ? n.ruleSources[i] : i);
    });
    delete n.ruleSources;
  }
  function collectModel() {
    const model = structuredClone(m);
    for (const n of model.nodes) {
      n.lane = laneAt(n.y);
      if (mapped && n.rules.length) n.ruleSources = n.rules.map(r => published.get(r.key) ?? null);
      for (const r of n.rules) delete r.key;
    }
    return { model };
  }
  st.collect = () => {
    const submitted = new Map();
    for (const n of m.nodes) n.rules.forEach((r, i) => submitted.set(r.key, i));
    st.published = () => { published = submitted; mapped = true; oldDraft = false; draftAt = null; base = st.o.version; };
    return { ...collectModel(), draft: draftAt, ...(oldDraft && { version: base }) };
  };
  st.failed = () => validate().catch(() => {});
  // Retain selection with each edit so a restored step is ready for keyboard edits.
  // Changing selection alone must not create history or discard a redo.
  let snapshot;
  const capture = () => {
    const model = JSON.stringify(m);
    if (snapshot?.model !== model) snapshot = { model, selected: [...sel], flow };
    return snapshot;
  };
  const past = undoStack(capture, saved => {
    snapshot = saved;
    for (const k of Object.keys(m)) delete m[k];
    Object.assign(m, JSON.parse(saved.model));
    sel = new Set(saved.selected.filter(node)); flow = saved.flow;
    st.touch(); draw(); panel();
    (svg.querySelector('.node.on') || svg).focus({ preventScroll: true });
    if (issues) validate(true).catch(() => {});
  }, () => st.historyChanged());
  st.useHistory(past);
  const touch = () => { st.touch(); past.record(); if (issues) validate(true).catch(() => {}); }, node = id => m.nodes.find(n => n.id === id), only = () => sel.size === 1 ? node([...sel][0]) : null;
  const half = n => ROUND.has(n.kind) ? [20, 20] : GATE.has(n.kind) ? [24, 24] : [25, 25], mid = n => [n.x, n.y], vars = () => [...m.pvs.map(p => ['pv!' + p.name, typeName(p.type)]), ['pp!initiator', 'who started it'], ['pp!id', 'process number']];

  // ---- Canvas ----

  /** Where a line from outside meets a step's edge. */
  const edge = (n, [tx, ty]) => { const [x, y] = mid(n), [w, g] = half(n), dx = tx - x, dy = ty - y; if (!dx && !dy) return [x, y]; if (ROUND.has(n.kind)) { const d = Math.hypot(dx, dy); return [x + dx / d * w, y + dy / d * w]; } if (GATE.has(n.kind)) { const s = w / (Math.abs(dx) + Math.abs(dy)); return [x + dx * s, y + dy * s]; } const s = Math.min(w / Math.abs(dx || 1e-9), g / Math.abs(dy || 1e-9)); return [x + dx * s, y + dy * s]; };
  function fit() { const xs = m.nodes.map(n => n.x), ys = m.nodes.map(n => n.y), r = svg.getBoundingClientRect(), pad = 110, w = Math.max(...xs) - Math.min(...xs) + pad * 2, t = Math.max(...ys) - Math.min(...ys) + pad * 2, k = Math.max(w / (r.width || 900), t / (r.height || 600), .8); view = [Math.min(...xs) - pad - ((r.width || 900) * k - w) / 2, Math.min(...ys) - pad - ((r.height || 600) * k - t) / 2, (r.width || 900) * k, (r.height || 600) * k]; }
  const wrap = t => { const out = ['']; for (const w of t.split(/\s+/)) (out.at(-1) + ' ' + w).trim().length > 17 && out.at(-1) ? out.push(w) : (out[out.length - 1] = (out.at(-1) + ' ' + w).trim()); if (out.length > 2) { out.length = 2; out[1] = out[1].slice(0, 15) + '…'; } return out; };
  /** The text on a flow: its own label, or the condition that leads there. */
  const flowText = (a, c) => { if (c.label) return c.label; if (!GATE.has(a.kind) || a.kind === 'core.2') return ''; const i = a.rules.findIndex(r => r.to === c.to); return i >= 0 ? (a.rules[i].expr || 'No condition').replace(/\s+/g, ' ').slice(0, 28) + (a.rules[i].expr.length > 28 ? '…' : '') : a.defaultTo === c.to ? 'Otherwise' : 'No condition'; };
  function draw() {
    if (!view) fit();
    svg.setAttribute('viewBox', view.join(' '));
    const id = 'arrow' + ++seq, state = n => { const t = live?.state?.tokens?.filter(x => x.node === n.id) || []; return !live ? '' : t.some(x => x.state === 'error') ? ' failed' : t.length ? ' here' : live.state?.done?.[n.id] ? ' done' : ' idle'; }, bad = new Set((issues || []).map(x => x.node));
    const flows = m.nodes.flatMap(a => a.to.map((c, i) => { const b = node(c.to); if (!b) return null; const back = b.to.some(x => x.to === a.id) ? 12 : 0; let p = edge(a, mid(b)), q = edge(b, mid(a)); if (back) { const d = Math.hypot(q[0] - p[0], q[1] - p[1]) || 1, ox = -(q[1] - p[1]) / d * back, oy = (q[0] - p[0]) / d * back; p = [p[0] + ox, p[1] + oy]; q = [q[0] + ox, q[1] + oy]; } const d = `M${p}L${q}`, on = flow?.from === a.id && flow.i === i, t = flowText(a, c), choose = e => { if (e.button) return; e.stopPropagation(); sel.clear(); flow = { from: a.id, i }; draw(); panel(); };
      return h('g', { ondblclick: e => { e.stopPropagation(); flowBox(a, c); }, oncontextmenu: e => { e.preventDefault(); e.stopPropagation(); flow = { from: a.id, i }; sel.clear(); draw(); flowMenu({ x: e.clientX, y: e.clientY }); } }, h('path', { d, class: 'flow' + (on ? ' on' : ''), 'marker-end': `url(#${id})` }), h('path', { d, class: 'flow-hit', onpointerdown: choose }), t && h('text', { class: 'flow-label', x: (p[0] + q[0]) / 2, y: (p[1] + q[1]) / 2 - 6, 'text-anchor': 'middle' }, t)); }));
    const nodes = m.nodes.map(n => { const [w, g] = half(n), [x, y] = [n.x, n.y], box = !ROUND.has(n.kind) && !GATE.has(n.kind), on = sel.has(n.id), auto = box && n.kind !== TASK; const shape = ROUND.has(n.kind) ? h('circle', { cx: x, cy: y, r: w, class: 'shape' }) : GATE.has(n.kind) ? h('path', { d: `M${x - w} ${y}L${x} ${y - w}L${x + w} ${y}L${x} ${y + w}Z`, class: 'shape' }) : h('rect', { x: x - w, y: y - g, width: w * 2, height: g * 2, rx: 3, class: 'shape' }), ls = wrap(n.name), ic = box && icon(ICON(n.kind)); if (ic) for (const [k, v] of Object.entries({ x: x - 13, y: y - 13, width: 26, height: 26 })) ic.setAttribute(k, v);
      const wait = box && n.timers.length > 0, repeat = !!n.multi || !!n.repeat;
      const status = [wait && 'Delayed start', repeat && 'Repeats'].filter(Boolean).join(', ');
      return h('g', { class: 'node' + (auto ? ' auto' : '') + (on ? ' on' : '') + state(n) + (bad.has(n.id) ? ' bad' : ''), data: { id: n.id }, tabindex: 0, role: 'button', 'aria-label': `${label(n.kind)}: ${n.name}` + (status ? ', ' + status : '') + (bad.has(n.id) ? ', check messages' : ''), 'aria-pressed': String(on), onpointerdown: e => grab(e, n), ondblclick: e => { e.stopPropagation(); nodeBox(n); }, oncontextmenu: e => { e.preventDefault(); e.stopPropagation(); if (!sel.has(n.id)) { sel = new Set([n.id]); flow = null; draw(); panel(); } menu({ x: e.clientX, y: e.clientY }); }, onkeydown: e => keys(e, n) }, shape, ic,
        status && h('text', { x, y: y - g - 4, style: { fontWeight: 'bold' } }, [wait && '◷', repeat && '↻'].filter(Boolean).join(' '), h('title', {}, status)),
        bad.has(n.id) && h('text', { x: x + w + 5, y: y - g, style: { fill: 'var(--bad)', fontWeight: 'bold' } }, '!'), GLYPH[n.kind] && h('text', { class: 'glyph', x, y: y + 5 }, n.schedule ? GLYPH['core.7'] : GLYPH[n.kind]), ls.map((l, i) => h('text', { x, y: y + w + 16 + i * 14 }, l)), !ro && n.kind !== 'core.1' && h('circle', { class: 'port', cx: x + w, cy: y, r: 7, onpointerdown: e => connect(e, n) })); });
    let top = 0; const bands = m.lanes.map((l, i) => { const y = top, hgt = Math.max(40, +l.size || 200); top += hgt; return h('g', { class: 'lane' }, h('rect', { x: view[0] - 4000, y, width: view[2] + 8000, height: hgt, fill: l.color || '#E5E7EB', 'fill-opacity': 0.14, stroke: '#9ca3af', 'stroke-width': 1 }), h('text', { class: 'lane-label', x: view[0] + 28, y: y + 20 }, l.label || `Lane ${i + 1}`, l.assign && l.assignees.length ? ' · assigns its tasks' : '')); });
    fill(svg, ...bands, h('defs', {}, h('marker', { id, viewBox: '0 0 10 10', refX: 9, refY: 5, markerWidth: 7, markerHeight: 7, orient: 'auto-start-reverse' }, h('path', { d: 'M0 0L10 5L0 10z', fill: '#6d7185' }))), ...flows.filter(Boolean), ...m.nodes.flatMap(a => a.exceptions.filter(x => node(x.to)).map(x => { const b = node(x.to), p = edge(a, mid(b)), q = edge(b, mid(a)); return h('path', { class: 'flow exception', d: `M${p}L${q}`, 'marker-end': `url(#${id})` }, h('title', {}, `If ${a.name} takes too long`)); })), ...nodes);
  }
  const at = e => { const r = svg.getBoundingClientRect(), k = view[2] / r.width; return [view[0] + (e.clientX - r.left) * k, view[1] + (e.clientY - r.top) * k]; };
  const track = (mv, up, cancel = draw) => {
    const u = e => {
      removeEventListener('pointermove', mv); removeEventListener('pointerup', u); removeEventListener('pointercancel', u);
      if (e.type === 'pointercancel') cancel(); else up?.(e);
    };
    addEventListener('pointermove', mv); addEventListener('pointerup', u); addEventListener('pointercancel', u);
  };
  const snap = v => Math.max(0, Math.round(v / 10) * 10);
  let last = [null, 0];
  function grab(e, n) {
    if (e.button) return; e.stopPropagation();
    // A drag can replace the original target between clicks.
    const twice = last[0] === n.id && e.timeStamp - last[1] < 400; last = [n.id, e.timeStamp]; if (twice) { last = [null, 0]; return nodeBox(n); }
    if (e.shiftKey || e.ctrlKey) sel.has(n.id) ? sel.delete(n.id) : sel.add(n.id); else if (!sel.has(n.id)) sel = new Set([n.id]);
    flow = null; const [x, y] = at(e), from = [...sel].map(node).map(k => [k, k.x, k.y]); let moved = false;
    svg.querySelector('.flow.on')?.classList.remove('on');
    for (const item of svg.querySelectorAll('.node')) {
      const on = sel.has(+item.dataset.id);
      if (item.classList.contains('on') === on) continue;
      item.classList.toggle('on', on); item.setAttribute('aria-pressed', String(on));
    }
    panel(); svg.querySelector(`.node[data-id="${n.id}"]`)?.focus({ preventScroll: true });
    track(v => { if (ro) return; const [a, b] = at(v); if (!moved && Math.hypot(a - x, b - y) < 4) return; moved = true; for (const [k, i, j] of from) { k.x = snap(i + a - x); k.y = snap(j + b - y); } draw(); }, () => { if (moved) touch(); else if (!e.shiftKey && !e.ctrlKey && sel.size > 1) { sel = new Set([n.id]); draw(); panel(); } }, () => { for (const [k, i, j] of from) { k.x = i; k.y = j; } draw(); });
  }
  const under = ([x, y], not) => m.nodes.find(o => o !== not && Math.abs(o.x - x) <= half(o)[0] + 6 && Math.abs(o.y - y) <= half(o)[1] + 6);
  function connect(e, n) {
    e.stopPropagation(); const line = h('path', { class: 'flow on' }); svg.append(line);
    track(v => line.setAttribute('d', `M${edge(n, at(v))}L${at(v)}`), v => {
      line.remove(); const p = at(v), t = under(p, n); if (Math.hypot(p[0] - n.x, p[1] - n.y) < half(n)[0] + 12) return draw();
      if (t) { if (t.kind === 'core.0') toast('Flows can’t go back to the start', true); else if (!n.to.some(c => c.to === t.id)) { n.to.push({ to: t.id, label: '', chained: false }); touch(); } return draw(), panel(); }
      // Letting go over empty space offers a new step there
      popMenu({ x: v.clientX, y: v.clientY }, ['Add and join', ...stepsOffered.filter(s => s.kind !== 'core.0').map(s => [GLYPH[s.kind] ? null : ICON(s.kind), s.label, () => add(s.kind, p, {}, n)])]);
    });
  }
  function keys(e, n) {
    const d = { ArrowLeft: [-10, 0], ArrowRight: [10, 0], ArrowUp: [0, -10], ArrowDown: [0, 10] }[e.key];
    if (e.key === 'Enter') { e.preventDefault(); sel = new Set([n.id]); flow = null; draw(); panel(); svg.querySelector('.node.on')?.focus({ preventScroll: true }); nodeBox(n); }
    else if (e.key === ' ') { e.preventDefault(); sel = new Set([n.id]); flow = null; draw(); panel(); svg.querySelector('.node.on')?.focus({ preventScroll: true }); }
    else if (d && !ro) { e.preventDefault(); if (!sel.has(n.id)) sel = new Set([n.id]); for (const k of [...sel].map(node)) { k.x = Math.max(0, k.x + d[0]); k.y = Math.max(0, k.y + d[1]); } touch(); draw(); svg.querySelector(`.node[data-id="${n.id}"]`)?.focus(); }
  }
  svg.addEventListener('pointerdown', e => {
    if (e.button === 2) return; const [x, y, v] = [e.clientX, e.clientY, [...view]], k = view[2] / svg.getBoundingClientRect().width, keepSel = e.shiftKey || e.ctrlKey; if (!keepSel) sel.clear(); flow = null; draw(); panel(); svg.focus({ preventScroll: true });
    if (!keepSel) return track(p => { view = [v[0] - (p.clientX - x) * k, v[1] - (p.clientY - y) * k, v[2], v[3]]; svg.setAttribute('viewBox', view.join(' ')); });
    // Shift and drag selects everything inside a box
    const a = at(e), r = h('rect', { class: 'lasso' }); svg.append(r); track(p => { const b = at(p); for (const [n, i] of Object.entries({ x: Math.min(a[0], b[0]), y: Math.min(a[1], b[1]), width: Math.abs(a[0] - b[0]), height: Math.abs(a[1] - b[1]) })) r.setAttribute(n, i); }, p => { const b = at(p); for (const n of m.nodes) if (n.x > Math.min(a[0], b[0]) && n.x < Math.max(a[0], b[0]) && n.y > Math.min(a[1], b[1]) && n.y < Math.max(a[1], b[1])) sel.add(n.id); draw(); panel(); });
  });
  svg.addEventListener('contextmenu', e => { e.preventDefault(); const p = at(e); popMenu({ x: e.clientX, y: e.clientY }, [['file', 'Paste', !ro && clip && (() => paste(p)), { key: 'Ctrl+V' }], ['grip', 'Select all', all_, { key: 'Ctrl+A' }], null, ['cog', 'Process properties…', () => props()], ['check', 'Check for problems', () => validate()]]); });
  const zoom = (f, c = [view[0] + view[2] / 2, view[1] + view[3] / 2]) => { if (view[2] * f < 250 || view[2] * f > 12000) return; view = [c[0] - (c[0] - view[0]) * f, c[1] - (c[1] - view[1]) * f, view[2] * f, view[3] * f]; svg.setAttribute('viewBox', view.join(' ')); };
  svg.addEventListener('wheel', e => { e.preventDefault(); if (e.ctrlKey || !e.shiftKey) zoom(e.deltaY > 0 ? 1.12 : 1 / 1.12, at(e)); }, { passive: false });
  svg.addEventListener('dragover', e => e.preventDefault()); svg.addEventListener('drop', e => { e.preventDefault(); const k = e.dataTransfer.getData('text/papillon'); if (!k) return; const x = JSON.parse(k), p = at(e); x.object ? addObject(x.object, p).catch(q => toast(q.message, true)) : add(x.kind, p); });
  new ResizeObserver(() => { if (view && svg.clientWidth) { const r = svg.clientHeight / svg.clientWidth; view[3] = view[2] * r; svg.setAttribute('viewBox', view.join(' ')); } }).observe(svg);

  // ---- Changing the model ----

  const all_ = () => { sel = new Set(m.nodes.map(n => n.id)); draw(); panel(); };
  function remove() {
    if (flow) { const n = node(flow.from), c = n.to[flow.i]; n.to.splice(flow.i, 1); n.rules = n.rules.filter(r => r.to !== c.to); if (n.defaultTo === c.to) n.defaultTo = null; flow = null; }
    else { const gone = new Set([...sel].filter(i => node(i)?.kind !== 'core.0')); if (!gone.size) return sel.size && toast('A process needs its start', true); for (const i of gone) { const n = node(i), into = m.nodes.filter(x => !gone.has(x.id) && x.to.some(c => c.to === i)), next = n.to.filter(c => !gone.has(c.to)); if (gone.size === 1 && into.length === 1 && next.length === 1 && !into[0].to.some(c => c.to === next[0].to)) { into[0].to.find(c => c.to === i).to = next[0].to; for (const r of into[0].rules) if (r.to === i) r.to = next[0].to; if (into[0].defaultTo === i) into[0].defaultTo = next[0].to; } } m.nodes = m.nodes.filter(x => !gone.has(x.id)); for (const x of m.nodes) { x.to = x.to.filter(c => !gone.has(c.to)); x.rules = x.rules.filter(r => !gone.has(r.to)); x.exceptions = x.exceptions.filter(t => !gone.has(t.to)); if (gone.has(x.defaultTo)) x.defaultTo = null; } sel.clear(); }
    touch(); draw(); panel();
  }
  const copy = () => { const l = [...sel].map(node).filter(n => n.kind !== 'core.0'); if (!l.length) { toast('Select a step other than Start to copy', true); return false; } clip = { steps: JSON.stringify(l), at: Date.now(), model: st.o.uuid }; channel?.postMessage(clip); toast(l.length === 1 ? 'Step copied' : `${l.length} steps copied`); return true; };
  function paste(p) {
    if (!clip) return toast('Copy a step first');
    if (!p && clip.model !== st.o.uuid) p = [view[0] + view[2] / 2, view[1] + view[3] / 2];
    const l = JSON.parse(clip.steps), ids = new Map(); let id = Math.max(0, ...m.nodes.map(n => n.id)); const x0 = Math.min(...l.map(n => n.x)), y0 = Math.min(...l.map(n => n.y)), [dx, dy] = p ? [p[0] - x0, p[1] - y0] : [40, 80];
    for (const n of l) ids.set(n.id, ++id); sel = new Set(ids.values()); flow = null;
    for (const n of l) m.nodes.push({ ...n, id: ids.get(n.id), uuid: '', x: snap(n.x + dx), y: snap(n.y + dy), to: n.to.filter(c => ids.has(c.to)).map(c => ({ ...c, to: ids.get(c.to) })), rules: n.rules.filter(r => ids.has(r.to)).map(r => ({ ...r, key: ++ruleKey, to: ids.get(r.to) })), defaultTo: ids.get(n.defaultTo) ?? null, exceptions: n.exceptions.filter(t => ids.has(t.to)).map(t => ({ ...t, to: ids.get(t.to) })) });
    touch(); draw(); panel();
  }
  function align(k) { const l = [...sel].map(node), v = Math.round(l.reduce((s, n) => s + n[k], 0) / l.length / 10) * 10; l.forEach(n => { n[k] = v; }); touch(); draw(); }
  function add(kind, pos, extra = {}, join) {
    const from = only(), id = Math.max(0, ...m.nodes.map(n => n.id)) + 1, [x, y] = pos || (from ? [from.x + 180, from.y] : [view[0] + view[2] / 2, view[1] + view[3] / 2]);
    const n = { id, uuid: '', kind, name: label(kind), x: snap(x), y: snap(y), params: [], outputs: [], to: [], rules: [], defaultTo: null, assignees: [], form: null, sub: null, multi: null, timers: [], conditions: [], exceptions: [], terminate: false, notify: kind === 'internal.17', priority: null, reentry: '', deadline: null, escalations: [], lane: null, ownAssignees: false };
    if (kind === TASK) { n.assignees = [{ kind: 'expression', value: 'pp!initiator' }]; n.form = { expression: '', interface: null, inputs: [] }; }
    if (kind === SUB) n.sub = { model: '', asynchronous: false, inputs: [], outputs: [] };
    if (kind === 'core.7') n.timers = [{ amounts: [['minutes', '5']], to: null, absolute: '' }];
    for (const [p, t] of PARAMS[kind] || []) n.params.push({ name: p, type: t, expr: '', value: null, saveTo: '', custom: false });
    Object.assign(n, extra);
    // Placed on a flow, a step goes between; added after a selected step, it joins on and keeps what followed
    const split = (pos || !from) && kind !== 'core.1' && near(pos || [n.x, n.y]);
    if (join) join.to.push({ to: id, label: '', chained: false });
    else if (split) { const [a, c] = split; n.to = [{ to: c.to, label: '', chained: c.chained }]; for (const r of a.rules) if (r.to === c.to) r.to = id; if (a.defaultTo === c.to) a.defaultTo = id; c.to = id; }
    else if (from && !pos && from.kind !== 'core.1') {
      if (!GATE.has(from.kind) && from.to.length === 1) {
        // Subdivide the existing flow without moving downstream steps or
        // interrupting a chain. Keep its label on the original edge.
        const edge = from.to[0];
        if (kind !== 'core.1') n.to = [{ to: edge.to, label: '', chained: edge.chained }];
        edge.to = id;
      } else from.to.push({ to: id, label: '', chained: false });
    }
    // A step never lands on top of another. One dropped by hand may stand closer
    const [w, tall] = pos ? [50, 40] : [90, 50];
    if (!split) while (m.nodes.some(o => Math.abs(o.x - n.x) < w && Math.abs(o.y - n.y) < tall)) n.y += 90;
    m.nodes.push(n); sel = new Set([id]); flow = null; touch(); draw(); panel(); return id;
  }
  /** The flow passing close to a point. */
  const near = ([x, y]) => { for (const a of m.nodes) for (const c of a.to) { const b = node(c.to); if (!b) continue; const dx = b.x - a.x, dy = b.y - a.y, t = ((x - a.x) * dx + (y - a.y) * dy) / (dx * dx + dy * dy || 1); if (t > .1 && t < .9 && Math.hypot(a.x + dx * t - x, a.y + dy * t - y) < 22) return [a, c]; } return null; };
  async function addObject(o, pos) {
    const d = await api('GET', 'studio/objects/' + enc(o.uuid)), v = n => m.pvs.find(p => p.name.toLowerCase() === n.toLowerCase());
    if (o.kind === 'processModel') return add(SUB, pos, { name: o.name, sub: { model: o.uuid, asynchronous: false, inputs: d.model.pvs.filter(p => p.parameter).map(p => ({ target: p.name, expr: v(p.name) ? 'pv!' + v(p.name).name : '' })), outputs: [] } });
    if (o.kind === 'integration') return add(CALL, pos, { name: o.name, params: [{ name: 'Integration', type: 'Text', expr: `"${o.uuid}"`, value: null, saveTo: '', custom: false }, ...(d.data.params || []).map(p => ({ name: p.name, type: p.type, expr: v(p.name) ? 'pv!' + v(p.name).name : '', value: null, saveTo: '', custom: true }))] });
    if (o.kind === 'interface') { const n = { params: [], form: null }; wire(n, 'form', d, 'ac'); return add(TASK, pos, { name: o.name.replace(/^[A-Z]+_/, '').replace(/([a-z])([A-Z])/g, '$1 $2'), ...n }); }
    return add(SCRIPT, pos, { name: o.name, outputs: [{ target: '', expr: `rule!${o.name}(${(d.data.params || []).map(p => `${p.name}: ${v(p.name) ? 'pv!' + v(p.name).name : 'null'}`).join(', ')})` }] });
  }
  const menu = p => { const n = only(), some = sel.size > 0; popMenu(p, [n && ['pencil', 'Settings…', () => nodeBox(n), { key: 'Enter' }], n?.kind === SUB && n.sub?.model && ['external', 'Open its process model', () => window.open('/papillon/suite/design/object/' + enc(n.sub.model), '_blank', 'noopener')], null, ['copy', 'Copy', !ro && some && copy, { key: 'Ctrl+C' }], ['copy', 'Duplicate', !ro && some && (() => { if (copy()) paste(); }), { key: 'Ctrl+D' }], sel.size > 1 && ['columns', 'Line up in a row', !ro && (() => align('y'))], sel.size > 1 && ['columns', 'Line up in a column', !ro && (() => align('x'))], null, ['trash', 'Delete', !ro && remove, { danger: true, key: 'Del' }]]); };
  const flowMenu = p => { const a = node(flow.from), c = a.to[flow.i]; popMenu(p, [['pencil', 'Label…', () => flowBox(a, c)], ['trash', 'Delete', !ro && remove, { danger: true, key: 'Del' }]]); };
  const flowBox = (a, c) => { const l = input(c.label, { readonly: ro }), chain = h('input', { type: 'checkbox', checked: c.chained, disabled: ro }); dialog(`${a.name} to ${node(c.to)?.name}`, [field('Label', l, 'Shown on the canvas'), h('label', { class: 'one' }, chain, 'Enable activity chaining')], ro ? [] : [['Cancel', () => {}], ['Done', () => { c.label = l.value; c.chained = chain.checked; touch(); draw(); panel(); }, 'primary']]); l.focus(); };

  // ---- Finding mistakes ----

  let validation = 0;
  async function validate(quiet) {
    const request = ++validation;
    const out = [], put = (n, t, warn, tab, field, index = 0) => out.push({ node: n?.id, name: n?.name || 'Process', t, warn, tab, field, index }), ex = [], see = (n, w, e, tab = 'Data', field = w, index = 0) => { if (e?.trim()) ex.push([n, w, e.replace(/^\s*=/, ' '), tab, field, index]); };
    const reach = new Set(), go = i => { if (reach.has(i)) return; reach.add(i); node(i)?.to.forEach(c => go(c.to)); node(i)?.exceptions.forEach(c => go(c.to)); }; m.nodes.filter(n => n.kind === 'core.0').forEach(n => go(n.id));
    const has = t => m.pvs.some(p => p.name.toLowerCase() === t.replace(/^pv!/i, '').split(/[.[]/)[0].trim().toLowerCase());
    for (const n of m.nodes) {
      const k = n.kind; if (!n.name.trim()) put(n, 'It has no name', false, 'General', 'Name'); if (!reach.has(n.id)) put(n, 'Nothing leads to this step', true); if (k !== 'core.1' && !n.to.length) put(n, 'Nothing follows this step. Join it to an end');
      if ((k === 'core.3' || k === 'core.4')) { if (!n.rules.length && n.to.length > 1) put(n, 'It has no conditions', false, 'Decision', 'Add condition'); if (n.defaultTo == null) put(n, 'It has no path for when no condition is true', true, 'Decision', 'Otherwise go to'); n.rules.forEach((r, i) => { if (!r.expr.trim()) put(n, `Condition ${i + 1} is empty`, false, 'Decision', `Condition ${i + 1}`); if (!n.to.some(c => c.to === r.to)) put(n, `Condition ${i + 1} leads nowhere`, false, 'Decision', `Path ${i + 1}`); see(n, `Condition ${i + 1}`, r.expr, 'Decision'); }); for (const c of n.to) if (n.rules.length && !n.rules.some(r => r.to === c.to) && n.defaultTo !== c.to) put(n, `The flow to ${node(c.to)?.name} has no condition, so it is never taken`, true); }
      if (k === TASK) { const ln = m.lanes[laneAt(n.y)]; if (!n.assignees.length && (n.ownAssignees || !ln?.assign || !ln.assignees.length)) put(n, 'It isn’t assigned to anyone', false, 'Assignment', 'Add person or group…'); if (!n.form?.expression?.trim() && !n.form?.interface) put(n, 'It has no form', false, 'Form', 'Form'); n.assignees.filter(a => a.kind === 'expression').forEach((a, i) => see(n, 'Assignment', a.value, 'Assignment', 'People or groups', i)); see(n, 'Form', n.form?.expression, 'Form'); }
      if (k === SUB) { if (!n.sub?.model) put(n, 'No process model is chosen', false, 'Setup', 'Process model'); else if (!all.some(o => o.uuid === n.sub.model)) put(n, 'Its process model isn’t here', false, 'Setup', 'Process model'); n.sub?.inputs.forEach((x, i) => see(n, x.target, x.expr, 'Setup', 'Value', i)); n.sub?.outputs.forEach((x, i) => { if (!has(x.target)) put(n, `There is no variable named ${x.target || '(empty)'}`, false, 'Setup', 'Save into', i); }); }
      if (k === 'core.7' && !n.timers.length && !n.conditions.length) put(n, 'It has nothing to wait for', true, 'Setup', 'Add timer');
      see(n, 'Message filter', n.messageFilter, 'Message');
      if (k === CALL && !n.params.find(p => p.name === 'Integration')?.expr.trim()) put(n, 'No integration is chosen', false, 'Data', 'Choose…');
      if (!known.has(k) && k !== 'core.5' && !/^(internal|appian|core)/.test(k)) put(n, `Papillon doesn’t recognize this ${term('smartService')}`, true);
      n.params.forEach(p => { see(n, p.name, p.expr, 'Data', p.custom && [SCRIPT, TASK].includes(k) ? p.name + ' starts as' : p.name); if (p.saveTo && !has(p.saveTo)) put(n, `There is no variable named ${p.saveTo}`, false, 'Data', `Save ${p.name} into`); });
      const outputTab = k === 'core.0' ? 'Message' : 'Data';
      n.outputs.forEach((x, i) => { see(n, x.target || 'Output', x.expr, outputTab, 'Value', i); if (!x.target.trim()) put(n, 'A value isn’t saved to any variable', false, outputTab, 'Variable', i); else if (!has(x.target)) put(n, `There is no variable named ${x.target}`, false, outputTab, 'Variable', i); }); n.conditions.forEach((c, i) => see(n, `Condition ${i + 1}`, c, 'Setup'));
      const tab = k === 'core.7' ? 'Setup' : 'Start and repeat';
      for (const [field, message] of timingProblems(n)) put(n, message, false, tab, field);
      n.timers.forEach(t => {
        see(n, 'Timer', t.absolute, tab, k === 'core.7' ? 'Date or date and time' : 'Date and time to start');
        for (const [, value] of t.amounts) see(n, 'Wait', value, tab, k === 'core.7' ? 'Amount' : 'Wait: how many');
      });
      if (n.repeat) {
        see(n, 'Stop repeating', n.repeat.value, tab);
        for (const [, value] of n.repeat.amounts) see(n, 'Repeat every', value, tab);
      }
      for (const e of n.escalations || []) if (e.send) {
        see(n, 'Receiving process model', e.send.processModel, 'Time limits');
        see(n, 'Correlation', e.send.correlation, 'Time limits');
        see(n, 'Message body', e.send.body, 'Time limits');
      }
      if (n.multi) {
        see(n, 'Repeat', n.multi.expr, 'Start and repeat', n.multi.kind === 2 ? 'List expression' : 'How many times');
        if (!n.multi.sequential && n.multi.after === 'count') see(n, 'Move on', n.multi.count, 'Start and repeat', 'How many have to be done');
      }
    }
    (m.alerts || []).filter(a => a.kind === 'expression').forEach((a, i) => see(null, 'Alert recipients', a.value, 'Alerts', 'Recipients', i));
    see(null, 'Start form', m.startForm?.expression, 'Start form', 'Form'); if (/^\s*=/.test(m.processName)) see(null, 'Process name', m.processName, 'General', 'Name of each process');
    if (ex.length) (await api('POST', 'studio/parse', { expressions: ex.map(x => x[2]) })).forEach((r, i) => r && put(ex[i][0], `${ex[i][1]}: ${r.message}`, false, ...ex[i].slice(3)));
    if (request !== validation) return out;
    issues = out; const bad = out.filter(x => !x.warn).length;
    bottom.hidden = false; fill(bottom, h('div', { class: 'row msg-h' }, h('strong', { class: 'grow' }, 'Messages: ', out.length ? `${bad} problem${bad === 1 ? '' : 's'}, ${out.length - bad} warning${out.length - bad === 1 ? '' : 's'}` : 'No problems found'), h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Close', onclick: () => { bottom.hidden = true; validation++; issues = null; draw(); } }, icon('times'))), out.length > 0 && h('ul', {}, out.sort((a, b) => !!a.warn - !!b.warn).map(x => h('li', {}, h('button', { type: 'button', onclick: () => { if (x.node == null) return props(0, x); sel = new Set([x.node]); flow = null; const n = node(x.node); if (n) { view = [n.x - view[2] / 2, n.y - view[3] / 2, view[2], view[3]]; draw(); panel(); if (x.tab) nodeBox(n, x); else svg.querySelector(`[data-id="${n.id}"]`)?.focus(); } } }, icon(x.warn ? 'info' : 'warning'), h('strong', {}, x.name), x.t)))));
    draw(); if (!quiet && !out.length) toast('No problems found'); return out;
  }

  // ---- Running it ----

  async function start() {
    if (st.dirty) throw new Error('Save first. The process starts from the saved version');
    const vals = {}, ps = m.pvs.filter(p => p.parameter), rows = ps.map(p => h('div', { class: 'test-row' }, h('div', {}, h('strong', {}, p.name), h('small', {}, typeName(p.type))), exprEditor('', { compact: true, label: p.name, placeholder: 'null', onchange: v => { vals[p.name] = { expr: v, type: p.type }; } }).el));
    dialog('Start Process for Debugging', [h('p', { class: 'notice' }, 'This starts a real process: it saves data, sends email and assigns tasks. Its start form is skipped.'), rows.length ? rows : h('p', { class: 'muted' }, 'There are no values to give.')], [['Cancel', () => {}], ['Start', async () => { const r = await api('POST', `studio/objects/${enc(st.o.uuid)}/start`, { inputs: vals }); watch(r.id); }, 'primary']], 'big');
  }
  let watching = 0;
  async function watch(id) {
    const n = ++watching; for (let i = 0; i < 600 && n === watching && svg.isConnected; i++) { try { live = { id, ...await api('GET', 'studio/process/' + id) }; } catch (e) { toast(e.message, true); break; } if (n !== watching) return; draw(); panel(); if (!/^active$/i.test(live.status)) break; await new Promise(r => setTimeout(r, 1500)); }
  }
  const stopWatch = () => { watching++; live = null; draw(); panel(); };

  // ---- Settings windows. They edit a copy, so Cancel really cancels ----

  const E = (o, k, name, hint, p = {}) => h('div', { class: 'f' }, name && h('div', { class: 'lbl' }, name), exprEditor(o[k] || '', { label: name || p.label, readonly: ro, vars: p.vars || vars, height: p.height, compact: p.compact, placeholder: p.placeholder, onchange: v => { o[k] = v; } }).el, hint && h('small', {}, hint));
  const pvList = (o, k, l, none = 'Don’t save') => select([['', none], ...m.pvs.map(p => p.name), ...(o[k] && !m.pvs.some(p => p.name === o[k]) ? [o[k]] : [])], o[k] || '', { 'aria-label': l, disabled: ro, onchange: e => { o[k] = e.target.value; } });
  const drop = (l, i, again, n) => !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Remove ' + n, onclick: () => { l.splice(i, 1); again(); } }, icon('times'));
  const grid = (heads, rows, empty) => rows.length ? h('table', { class: 'mini wide' }, h('thead', {}, h('tr', {}, heads.map(columnHead))), h('tbody', {}, rows.map(r => h('tr', {}, r.map(c => h('td', {}, c)))))) : h('p', { class: 'muted' }, empty);
  const more = (l, f) => !ro && h('div', { style: { margin: '10px 0 18px' } }, btn(l, f, 'small'));
  /** Fills in a form call, matching inputs to variables with the same name. */
  function wire(o, k, d, dom) {
    const ps = d.data.params || [], pv = n => m.pvs.find(x => x.name.toLowerCase() === n.toLowerCase()), record = p => /^\{urn:com:appian/.test(p.type);
    if (dom === 'ac') for (const i of ps) if (!(pv(i.name) && record(pv(i.name))) && !o.params.some(x => x.name === i.name)) o.params.push({ name: i.name, type: i.type, expr: pv(i.name) ? 'pv!' + pv(i.name).name : '', value: null, saveTo: pv(i.name)?.name || '', custom: true });
    o[k] = { interface: null, inputs: [], expression: `rule!${d.name}(${ps.length > 1 ? '\n  ' : ''}${ps.map(i => `${i.name}: ${dom === 'pv' ? (pv(i.name) ? 'pv!' + pv(i.name).name : 'null') : o.params.some(x => x.name === i.name) ? 'ac!' + i.name : 'pv!' + i.name}`).join(ps.length > 1 ? ',\n  ' : '')}${ps.length > 1 ? '\n' : ''})` };
  }
  const formPick = (o, k, dom, again) => async () => { const p = await pick('Choose an interface', x => x.kind === 'interface'); if (!p) return; const d = await api('GET', 'studio/objects/' + enc(p.uuid)); if (dom === 'pv') for (const i of d.data.params || []) if (!o.pvs.some(v => v.name.toLowerCase() === i.name.toLowerCase())) o.pvs.push({ name: i.name, type: i.type, parameter: true, required: false, hidden: false, value: null }); const was = m.pvs; if (dom === 'pv') m.pvs = o.pvs; try { wire(o, k, d, dom); } finally { m.pvs = was; } again(); };
  const formTab = (o, k, dom) => function page(b) { const f = o[k] ??= { expression: '', interface: null, inputs: [] }, named = f.interface && !f.expression; fill(b, h('p', { class: 'muted sub' }, dom === 'pv' ? 'An interface to show before the process starts. Without one, it starts straight away.' : 'The interface people fill in. Its inputs are passed as ac! values, which are listed under Data.'), named ? h('p', {}, 'Interface ', h('strong', {}, all.find(x => x.uuid === f.interface)?.name || f.interface), f.inputs.length > 0 && grid(['Input', 'Value'], f.inputs.map(x => [x[0], h('code', {}, x[1])]))) : E(f, 'expression', 'Form', null, { height: '240px', placeholder: 'rule!APP_Form(title: ' + dom + '!title)', vars: () => [...(dom === 'ac' ? o.params.filter(p => p.custom).map(p => ['ac!' + p.name, typeName(p.type)]) : []), ...vars()] }), !ro && h('div', { class: 'row' }, btn('Choose an interface…', formPick(o, k, dom, () => page(b)), 'small'), (f.expression || f.interface) && btn('Remove form', () => { o[k] = dom === 'pv' ? null : { expression: '', interface: null, inputs: [] }; page(b); }, 'small ghost'))); };
  function tabs(pages, first = 0) { const bar = h('div', { class: 'cfg-tabs', role: 'group' }), box = h('div', { class: 'tab-page' }), show = i => { [...bar.children].forEach((x, k) => x.setAttribute('aria-pressed', String(k === i))); fill(box); pages[i][1](box); }; fill(bar, pages.map(([n], i) => h('button', { type: 'button', onclick: () => show(i) }, n))); show(Math.max(0, first)); return [pages.length > 1 && bar, box]; }
  function nodeBox(n, problem) {
    if (document.querySelector('dialog[open]')) return; const w = structuredClone(n), k = n.kind, pages = [], service = !ROUND.has(k) && !GATE.has(k) && ![TASK, SCRIPT, SUB].includes(k), acv = () => [...w.params.filter(p => p.custom).map(p => ['ac!' + p.name, typeName(p.type)]), ...vars()], others = w.to.map(c => [String(c.to), node(c.to)?.name || '?']);
    const joinable = k === 'core.3' || (!['core.0', 'core.2', 'core.5'].includes(k) && m.nodes.filter(a => a.to.some(c => c.to === n.id)).length > 1);
    pages.push(['General', b => fill(b, field('Name', input(w.name, { readonly: ro, oninput: e => { w.name = e.target.value; } })), h('p', { class: 'muted' }, ABOUT[k] || label(k)),
      k === TASK && h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: !!w.quickTask, disabled: ro, onchange: e => { w.quickTask = e.target.checked; } }), 'Quick task · Let assignees start this task as needed while the process continues'),
      k === TASK && h('p', { class: 'muted sub' }, 'Set priority in Assignment. Choose whether to recalculate starting values in Data. Use Start and repeat for delays, repeated tasks and returning flows.'),
      field('Run as', select([['default', 'Default (person advancing the process)'], ['designer', 'Whoever designed this process model']], w.runAsDesigner ? 'designer' : 'default',
        { disabled: ro, onchange: e => { w.runAsDesigner = e.target.value === 'designer'; } }), 'This option uses the permissions of the person who saved this version. Task assignments stay the same.'),
      joinable && field('Incoming flows', select([['each', 'Run for each arrival'], ['first', 'Run on the first arrival'], ['all', 'Wait for all paths']], w.join || 'each',
        { disabled: ro, onchange: e => { w.join = e.target.value; } }), 'First runs once per round. All waits for one arrival from every incoming step.'),
      k === 'core.1' && h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: w.terminate, disabled: ro, onchange: e => { w.terminate = e.target.checked; } }), 'Ending here also stops every other path'))]);
    if (k === 'core.4' || k === 'core.3' || k === 'core.5') pages.push(['Decision', function page(b) { const again = () => page(b); fill(b, h('p', { class: 'muted sub' }, k === 'core.4' ? 'Conditions are checked from the top. The first true one decides the path.' : 'Every path with a true condition is taken.'), others.length ? grid(['', 'If this is true', 'Go to', ''], w.rules.map((r, i) => [i + 1, E(r, 'expr', null, null, { compact: true, label: `Condition ${i + 1}`, placeholder: 'pv!approved' }), select(others, String(r.to), { 'aria-label': `Path ${i + 1}`, disabled: ro, onchange: e => { r.to = +e.target.value; } }), h('span', { class: 'row tight' }, !ro && i > 0 && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Move condition ${i + 1} up`, onclick: () => { w.rules.splice(i - 1, 0, ...w.rules.splice(i, 1)); again(); } }, icon('arrow-up')), drop(w.rules, i, again, `condition ${i + 1}`))]), 'No conditions yet.') : h('p', { class: 'notice' }, 'Draw a flow from this gateway to the steps it can lead to, then set the conditions here.'), others.length > 0 && [more('Add condition', () => { w.rules.push({ key: ++ruleKey, expr: '', to: +(others.find(x => !w.rules.some(r => String(r.to) === x[0]) && String(w.defaultTo) !== x[0]) || others[0])[0] }); again(); }), field('Otherwise go to', select([['', 'Nowhere. The process stops with an error'], ...others], String(w.defaultTo ?? ''), { disabled: ro, onchange: e => { w.defaultTo = e.target.value === '' ? null : +e.target.value; } }))]); }]);
    if (k === 'core.0') pages.push(['Timer', function page(b) {
      const s = w.schedule, again = () => page(b);
      fill(b, h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: !!s, disabled: ro || w.messageStart, onchange: e => {
        w.schedule = e.target.checked ? { at: '', zone: timeZone() || 'UTC', repeat: 'once', every: 1, days: [], day: 1, calendar: '' } : null;
        again();
      } }), 'Start on a schedule'), w.messageStart && h('p', {}, 'Turn off the message start first.'));
      if (!s) return;
      const zone = zonePicker(s.zone, false);
      zone.disabled = ro; zone.onchange = () => { s.zone = zone.value; };
      const number = (label, key, max) => field(label, input(s[key], { type: 'number', min: 1, max, readonly: ro, oninput: e => { s[key] = +e.target.value; } }));
      b.append(h('div', {}, h('p', { class: 'muted' }, `Run as: ${st.o.scheduleUsers?.[w.id] || 'No assigned account'}. Publishing sets the run account to the publisher. Starts use initial values without opening a form.`),
        field('First start', input(s.at, { type: 'datetime-local', readonly: ro, oninput: e => { s.at = e.target.value; } })),
        field('Time zone', zone),
        field('Repeat', select([['once', 'Once'], ['minutes', 'Minutes'], ['hours', 'Hours'], ['days', 'Days'], ['weekly', 'Weekly'], ['monthly', 'Monthly']], s.repeat, { disabled: ro, onchange: e => { s.repeat = e.target.value; again(); } })),
        ['minutes', 'hours', 'days'].includes(s.repeat) && number('Every how many ' + s.repeat, 'every', 10000),
        s.repeat === 'monthly' && number('Day of month', 'day', 31),
        s.repeat === 'weekly' && h('div', { class: 'row wrap' }, ['Mon','Tue','Wed','Thu','Fri','Sat','Sun'].map((day, i) => h('label', { class: 'one' }, h('input', { type: 'checkbox', disabled: ro, checked: s.days.includes(i + 1), onchange: e => { s.days = s.days.filter(d => d !== i + 1); if (e.target.checked) s.days.push(i + 1); } }), day))),
        field('Business calendar', input(s.calendar, { readonly: ro, oninput: e => { s.calendar = e.target.value; } }), 'Leave blank for all dates. Enter Default or a calendar name to skip nonworking days.')));
    }]);
    if (k === 'core.0' || k === 'papillon.receive-message') pages.push(['Message', function page(b) {
      const start = k === 'core.0', again = () => page(b);
      fill(b, start && h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: w.messageStart, disabled: ro || !!w.schedule, onchange: e => { w.messageStart = e.target.checked; again(); } }), 'Start when a message arrives'),
        (!start || w.messageStart) && [E(w, 'messageFilter', 'Message filter', 'Optional Boolean expression using ac!Body, ac!Correlation and ac!Sender' + (start ? '.' : ' after matching the correlation key.')),
          start && h('h3', {}, 'Outputs'), start && outs(again)]);
    }]);
    if (k === 'core.7') pages.push(['Setup', function page(b) { const again = () => page(b); fill(b, h('p', { class: 'muted sub' }, 'The process goes on when any timer ends, or any condition is true.'), h('h3', {}, 'Timers'),
        w.timers.map((t, i) => h('div', { class: 'row line' },
          select([['after', 'After'], ['until', 'Until']], t.absolute || !t.amounts.length ? 'until' : 'after', {
            'aria-label': 'Timer mode', disabled: ro, onchange: e => {
              t.amounts = e.target.value === 'until' ? [] : [['minutes', '5']];
              t.absolute = ''; again();
            }
          }),
          t.absolute || !t.amounts.length
            ? h('div', { class: 'grow' }, E(t, 'absolute', 'Date or date and time', 'For example, today() + 1 or a date rule', { compact: true }))
            : t.amounts.map(a => [input(a[1], { 'aria-label': 'Amount', class: 'short', readonly: ro, onchange: e => { a[1] = e.target.value; } }),
              select(['seconds', 'minutes', 'hours', 'days', 'weeks', 'months'], a[0], { 'aria-label': 'Unit', disabled: ro, onchange: e => { a[0] = e.target.value; } })]),
          drop(w.timers, i, again, 'timer'))),
        more('Add timer', () => { w.timers.push({ amounts: [['minutes', '5']], to: null, absolute: '' }); again(); }), h('h3', {}, 'Conditions'), w.conditions.map((_, i) => h('div', { class: 'row line' }, h('div', { class: 'grow' }, E(w.conditions, i, null, null, { compact: true, label: `Condition ${i + 1}` })), drop(w.conditions, i, again, 'condition'))), more('Add condition', () => { w.conditions.push(''); again(); })); }]);
    // Offer the optional inputs on older steps without rewriting them when left empty.
    const mailExtras = ['internal.sendemail', 'internal.sendemail2', 'internal3.sendemail3'].includes(k)
      ? ['ReplyTo', 'Attachments'].filter(name => !w.params.some(p => p.name.toLowerCase() === name.toLowerCase()))
        .map(name => ({ name, type: 'Any Type', expr: '', value: null, saveTo: '', custom: false })) : [];
    const integ = k === CALL && w.params.find(p => p.name === 'Integration');
    if (service) pages.push(['Data', function page(b) {
      const again = () => page(b), std = w.params.filter(p => !p.custom && p !== integ).concat(mailExtras), cust = w.params.filter(p => p.custom), hint = p => PARAMS[k]?.find(x => x[0] === p.name)?.[2] || (p.value != null && !p.expr ? 'Set to a fixed value: ' + JSON.stringify(p.value) : null), id = integ && /"([^"]+)"/.exec(integ.expr)?.[1];
      fill(b, integ && h('div', { class: 'f' }, h('div', { class: 'lbl' }, 'Integration'), h('div', { class: 'row' }, h('span', { class: 'grow' }, all.find(o => o.uuid === id)?.name || (integ.expr ? h('code', {}, integ.expr) : 'Nothing chosen')), !ro && btn('Choose…', async () => { const p = await pick('Choose an integration', x => x.kind === 'integration'); if (!p) return; const d = await api('GET', 'studio/objects/' + enc(p.uuid)); integ.expr = `"${p.uuid}"`; w.params = [integ, ...(d.data.params || []).map(q => cust.find(c => c.name === q.name) || { name: q.name, type: q.type, expr: m.pvs.some(v => v.name === q.name) ? 'pv!' + q.name : '', value: null, saveTo: '', custom: true })]; again(); }, 'small'))),
        h('h3', {}, 'Inputs'), std.map(p => E(p, 'expr', p.name, hint(p))), cust.map(p => E(p, 'expr', p.name, typeName(p.type))), !std.length && !cust.length && h('p', { class: 'muted' }, 'It takes no values.'), h('h3', {}, 'Outputs'),
        k.startsWith('a!exportProcessReport') && h('p', { class: 'muted sub' }, 'Save ac!NewDocument into a Document variable.'),
        k === 'a!syncRecords' && h('p', { class: 'muted sub' }, 'ac!RecordsUpdated returns the refreshed records.'),
        k === 'a!writeToMultipleDataStoreEntities' && h('p', { class: 'muted sub' }, 'ac!StoredValues returns the saved entity data.'),
        k === 'papillon.receive-message' && h('p', {}, 'Save ac!Body and ac!Correlation into process variables. Earlier messages are ignored.'),
        k === 'papillon.send-message' && h('p', {}, 'ac!Matched counts new processes and listeners queued for delivery.'),
        k.startsWith('papillon.generate-') && h('p', { class: 'muted sub' }, 'Save ac!NewDocument into a Document variable.'),
        k === CALL && h('p', { class: 'muted sub' }, 'Results are ac!Success, ac!Result and ac!Error.'), k === 'papillon.remove-group-members' && h('p', { class: 'muted sub' }, 'ac!Warning names people still in the group through a membership rule. ac!StillMembers returns those users.'), outs(again)); }]);
    const outs = again => [grid(['Save into', 'Value', ''], w.outputs.map((x, i) => [pvList(x, 'target', 'Variable', 'Choose a variable'), E(x, 'expr', null, null, { compact: true, label: 'Value', vars: () => [...(k.startsWith('papillon.generate-') ? [['ac!NewDocument', 'Document']] : k === CALL ? [['ac!Success', 'result'], ['ac!Result', 'result'], ['ac!Error', 'result']] : k === 'papillon.remove-group-members' ? [['ac!Warning', 'Text'], ['ac!StillMembers', 'User list']] : []), ...acv()] }), drop(w.outputs, i, again, 'value')]), 'Nothing is saved.'), more('Add value', () => { w.outputs.push({ target: '', expr: '' }); again(); })];
    const custom = again => { const l = w.params.filter(p => p.custom); return [grid(['Name', 'Type', 'Starts as', 'Save into', ''], l.map(p => [h('strong', {}, 'ac!' + p.name), typeName(p.type), E(p, 'expr', null, null, { compact: true, label: `${p.name} starts as` }), pvList(p, 'saveTo', `Save ${p.name} into`), !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Remove ' + p.name, onclick: () => { w.params = w.params.filter(x => x !== p); again(); } }, icon('times'))]), 'None.'), more('Add value', act(async () => { const i = input(), t = await typeBox(); dialog('New value', [field('Name', i), t.el], [['Cancel', () => {}], ['Add', () => { if (!/^[A-Za-z_]\w*$/.test(i.value)) throw new Error('Start the name with a letter, then use only letters, numbers and _'); if (w.params.some(p => p.name.toLowerCase() === i.value.toLowerCase())) throw new Error('A value already has that name'); w.params.push({ name: i.value, type: t.type, expr: '', value: null, saveTo: '', custom: true }); again(); }, 'primary']]); i.focus(); }))]; };
    if (k === TASK || k === SCRIPT) pages.push(['Data', function page(b) { const again = () => page(b); fill(b, h('h3', {}, k === TASK ? 'Form values' : 'Inputs'), h('p', { class: 'muted sub' }, 'Named ac! inside this step.', k === TASK && ' The form changes them, and they are saved when it is submitted.'), custom(again),
        k === TASK && h('label', { class: 'one f' }, h('input', { type: 'checkbox', checked: !!w.refresh, disabled: ro, onchange: e => { w.refresh = e.target.checked; } }), 'Work out the starting values again each time the task is opened'),
        k === TASK && h('label', { class: 'one f' }, h('input', { type: 'checkbox', checked: !!w.allowsBack, disabled: ro, onchange: e => { w.allowsBack = e.target.checked; } }), 'Let people step back to this task from the next one in the chain'), h('h3', {}, 'Outputs'), h('p', { class: 'muted sub' }, 'Values worked out and saved when the step finishes.'), outs(again)); }]);
    if (k === TASK) { pages.push(['Form', formTab(w, 'form', 'ac')], ['Assignment', function page(b) { const again = () => page(b); const ln = m.lanes[laneAt(w.y)], byLane = ln?.assign && ln.assignees.length; fill(b, h('p', { class: 'muted sub' }, 'Everyone listed sees the task. The first person to submit it finishes it.'),
        byLane && h('div', { class: 'notice' }, `This task is in the lane ${ln.label || ''}, which gives its tasks to ${ln.assignees.map(a => all.find(o => o.uuid === a.value)?.name || a.value).join(', ')}.`, h('label', { class: 'one f' }, h('input', { type: 'checkbox', checked: w.ownAssignees, disabled: ro, onchange: e => { w.ownAssignees = e.target.checked; } }), 'Use the people below instead')), w.assignees.map((a, i) => h('div', { class: 'row line' }, h('div', { class: 'grow' }, a.kind === 'expression' ? E(a, 'value', null, null, { compact: true, label: 'People or groups' }) : [icon(a.kind === 'group' ? 'users' : 'user'), ' ', all.find(o => o.uuid === a.value)?.name || a.value]), drop(w.assignees, i, again, 'assignee'))), !w.assignees.length && h('p', { class: 'notice' }, 'No one is assigned.'), h('label', { class: 'one f' }, h('input', { type: 'checkbox', checked: w.notify, disabled: ro, onchange: e => { w.notify = e.target.checked; } }), 'Email them when the task is assigned'),
        field('Who can get the task from its owner', select([['', 'Anyone'], ['pool', 'Only the people and groups above'], ['return', 'Nobody, but it can go back to all of them'], ['none', 'Nobody']], w.disableReassignment ? w.handoff || 'return' : '', { disabled: ro, onchange: e => {
          const v = e.target.value; w.disableReassignment = !!v; w.handoff = v === 'return' ? '' : v;
        } }), 'This also applies to administrators. Escalations can still move the task.'),
        field('Priority', select([['', 'Process priority (' + priorities[m.priority ?? 1][1] + ')'], ...priorities], String(w.priority ?? ''), { disabled: ro, onchange: e => { w.priority = e.target.value === '' ? null : +e.target.value; } }), 'Shown in task lists and reports. Escalations can change it.'),
        !ro && h('div', { class: 'row' }, btn('Add person or group…', () => who(w.assignees, again), 'small'), btn('Add expression', () => { w.assignees.push({ kind: 'expression', value: 'pp!initiator' }); again(); }, 'small'))); }]); }
    if (k === SUB) pages.push(['Setup', function page(b) {
      const s = w.sub, again = () => page(b), their = h('datalist', { id: 'their-pvs' }); if (s.model) api('GET', 'studio/objects/' + enc(s.model)).then(d => fill(their, d.model.pvs.map(p => h('option', { value: p.name })))).catch(() => {});
      fill(b, their, field('Process model', select([['', 'Choose…'], ...all.filter(o => o.kind === 'processModel' && o.uuid !== st.o.uuid).map(o => [o.uuid, o.name]), ...(s.model && !all.some(o => o.uuid === s.model) ? [[s.model, 'A process model that isn’t here']] : [])], s.model, { disabled: ro, onchange: act(async e => { s.model = e.target.value; if (s.model && !s.inputs.length) s.inputs = (await api('GET', 'studio/objects/' + enc(s.model))).model.pvs.filter(p => p.parameter).map(p => ({ target: p.name, expr: m.pvs.some(v => v.name === p.name) ? 'pv!' + p.name : '' })); again(); }) })), h('label', { class: 'one f' }, h('input', { type: 'checkbox', checked: s.asynchronous, disabled: ro, onchange: e => { s.asynchronous = e.target.checked; again(); } }), 'Carry on without waiting for it'),
        h('h3', {}, 'Values passed in'), grid(['Their variable', 'Value', ''], s.inputs.map((x, i) => [input(x.target, { 'aria-label': 'Their variable', list: 'their-pvs', readonly: ro, onchange: e => { x.target = e.target.value; } }), E(x, 'expr', null, null, { compact: true, label: 'Value' }), drop(s.inputs, i, again, 'value')]), 'None.'), more('Add value', () => { s.inputs.push({ target: '', expr: '' }); again(); }),
        h('h3', {}, 'Values that come back'), s.asynchronous ? h('p', { class: 'muted' }, 'Nothing comes back when this process doesn’t wait.') : [grid(['Their variable', 'Save into', ''], s.outputs.map((x, i) => [input(x.expr, { 'aria-label': 'Their variable', list: 'their-pvs', readonly: ro, onchange: e => { x.expr = e.target.value; } }), pvList(x, 'target', 'Save into', 'Choose a variable'), drop(s.outputs, i, again, 'value')]), 'None.'), more('Add value', () => { s.outputs.push({ target: '', expr: '' }); again(); })]); }]);
    const delay = again => { const t = w.timers[0], r = w.repeat, how = !t ? '' : !t.absolute && t.amounts.length ? 'after' : 'at', units = ['minutes', 'hours', 'days', 'weeks'], a = t?.amounts[0]; return [h('h3', {}, 'Start'),
      field('Start this step', select([['', 'At once'], ['after', 'After a delay'], ['at', 'At a date and time']], how, { disabled: ro, onchange: e => { if (!e.target.value) w.repeat = null; w.timers = e.target.value === 'after' ? [{ amounts: [['hours', '1']], to: null, absolute: '' }] : e.target.value === 'at' ? [{ amounts: [], to: null, absolute: 'today() + 1' }] : []; again(); } })),
      how === 'after' && a && h('div', { class: 'row line' }, 'Wait for', input(a[1], { 'aria-label': 'Wait: how many', class: 'short', readonly: ro, oninput: e => { a[1] = e.target.value; } }), select(units.includes(a[0]) ? units : [...units, a[0]], a[0], { 'aria-label': 'Wait: unit', disabled: ro, onchange: e => { a[0] = e.target.value; } })),
      how === 'at' && E(t, 'absolute', 'Date and time to start', 'Enter an expression such as today() + 1.', { compact: true }),
      field('Repeat on a schedule', select([['', 'No'], ['count', 'For a number of runs'], ['date', 'Until a date and time'], ['condition', 'Until a condition is true'], ['always', 'Until the process ends']], r ? r.end || 'always' : '', { disabled: ro, onchange: e => {
        const end = e.target.value;
        if (end && !t) w.timers = [{ amounts: [['hours', '1']], to: null, absolute: '' }];
        if (!end) w.repeat = null;
        else w.repeat = { amounts: r?.amounts || [['hours', '1']], end: end === 'always' ? '' : end, value: end === 'count' ? '2' : '' };
        again();
      } })),
      r && r.amounts.map(a => field('Repeat every', [input(a[1], { class: 'short', readonly: ro, oninput: e => { a[1] = e.target.value; } }), select(units.includes(a[0]) ? units : [...units, a[0]], a[0], { disabled: ro, onchange: e => { a[0] = e.target.value; } })])),
      r?.end && E(r, 'value', { count: 'Total runs', date: 'Last date and time', condition: 'Stop when true' }[r.end], r.end === 'date' ? 'Evaluated when the process reaches this step.' : 'Checked before each run, including the first.', { compact: true })]; };
    if (!ROUND.has(k) && !GATE.has(k)) pages.push(['Start and repeat', function page(b) { const mu = w.multi, again = () => page(b), kind = !mu ? '' : mu.kind === 2 ? '2' : '4'; fill(b, k !== 'papillon.receive-message' && delay(again), h('h3', {}, 'Repeat'), field('Run this step', select([['', 'Once'], ['2', 'Once for each item in a list'], ['4', 'A number of times']], kind, { disabled: ro, onchange: e => { w.multi = e.target.value ? { kind: +e.target.value, expr: '' } : null; again(); } })), kind === '2' ? [field('List', select([['', 'Choose a variable'], ...m.pvs.filter(p => /\?list$/.test(p.type)).map(p => ['pv!' + p.name, p.name]), ...(mu.expr && !m.pvs.some(p => 'pv!' + p.name === mu.expr && /\?list$/.test(p.type)) ? [mu.expr] : [])], mu.expr, { disabled: ro, onchange: e => { mu.expr = e.target.value; again(); } }), 'Inside this step, the same variable holds one item'),
        E(mu, 'expr', 'List expression', 'For example, a!groupMembers(cons!Reviewers). Assign the task to tp!instanceItem for one task per member.', { compact: true })] : kind === '4' && E(mu, 'expr', 'How many times', 'Up to 1,000'),
        mu && h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: !!mu.sequential, disabled: ro, onchange: e => { mu.sequential = e.target.checked; again(); } }), 'Run one instance at a time'),
        mu && !mu.sequential && field('Move on', select([['', 'When every instance is done'], ['first', 'When the first instance is done'], ['count', 'When a number of instances are done'], ['each', 'Each time an instance is done']], mu.after || '', { disabled: ro, onchange: e => { mu.after = e.target.value; again(); } }), mu.after === 'each' ? 'Each completion starts a separate path.' : mu.after && 'The remaining instances stay open after the process moves on.'),
        mu && !mu.sequential && mu.after === 'count' && E(mu, 'count', 'How many have to be done', null, { compact: true }),
        k !== SCRIPT && field('If the flow comes back while this step is open', select([['', 'Start it another time'], ['keep', 'Leave the open one'], ['replace', 'End the open one and start again']], w.reentry || '', { disabled: ro, onchange: e => { w.reentry = e.target.value; } }))); }]);
    if ([TASK, 'core.7', 'papillon.receive-message'].includes(k) || (k === SUB && !w.sub?.asynchronous)) pages.push([k === TASK ? 'Time limits' : 'Exceptions', function page(b) {
      const again = () => page(b), units = ['minutes', 'hours', 'days'];
      const after = (amounts, what) => { if (!amounts.length) amounts.push(['hours', '1']); const a = amounts[0]; return [input(a[1], { 'aria-label': `${what}: how many`, class: 'short', readonly: ro, onchange: e => { a[1] = e.target.value; } }), select(units.includes(a[0]) ? units : [...units, a[0]], a[0], { 'aria-label': `${what}: unit`, disabled: ro, onchange: e => { a[0] = e.target.value; } })]; };
      const people = (l, what) => h('div', { class: 'row wrap' }, l.map((a, i) => h('span', { class: 'chip' }, a.kind === 'expression' ? h('code', {}, a.value) : [icon(a.kind === 'group' ? 'users' : 'user'), ' ', all.find(o => o.uuid === a.value)?.name || a.value], !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove ${a.value} from ${what}`, onclick: () => { l.splice(i, 1); again(); } }, icon('times')))), !ro && btn('Add…', () => who(l, again), 'small'));
      const d = w.deadline, dl = !d ? '' : d.absolute ? 'by' : 'after';
      fill(b,
        k === TASK && [h('h3', {}, 'Deadline'), h('p', { class: 'muted sub' }, 'Shown in task lists, and the task is marked overdue after it.'),
        h('div', { class: 'row line' }, select([['', 'None'], ['after', 'After the task starts'], ['by', 'By a date and time']], dl, { 'aria-label': 'Deadline', disabled: ro, onchange: e => { w.deadline = e.target.value === 'after' ? { amount: '1', unit: 'days', absolute: '' } : e.target.value === 'by' ? { amount: '', unit: '', absolute: 'today() + 1' } : null; again(); } }),
          dl === 'after' && [input(d.amount, { 'aria-label': 'Deadline: how many', class: 'short', readonly: ro, onchange: e => { d.amount = e.target.value; } }), select(units, d.unit || 'days', { 'aria-label': 'Deadline: unit', disabled: ro, onchange: e => { d.unit = e.target.value; } })],
          dl === 'by' && h('div', { class: 'grow' }, E(d, 'absolute', null, null, { compact: true, label: 'Deadline date and time' }))),
        h('h3', {}, 'Escalations'), h('p', { class: 'muted sub' }, 'If the task is still open after a while, give it to someone else, email people, send a process message or change its priority. The task stays open.'),
        w.escalations.map((e, i) => h('div', { class: 'card esc' }, h('div', { class: 'row line' }, 'After', after(e.amounts, `Escalation ${i + 1}`), h('span', { class: 'grow' }), drop(w.escalations, i, again, 'escalation')),
          field('Give the task to', people(e.reassign, 'whom it goes to')), field('Email', people(e.email, 'whom to email')),
          h('label', { class: 'one' }, h('input', { type: 'checkbox', checked: !!e.send, disabled: ro, onchange: x => {
            e.send = x.target.checked ? { processModel: '', correlation: '', body: '' } : null; again();
          } }), 'Send a process message'),
          e.send && [E(e.send, 'processModel', 'Receiving process model', 'Enter a quoted UUID or process model constant.', { compact: true }),
            E(e.send, 'correlation', 'Correlation', 'For example pv!orderId', { compact: true }),
            E(e.send, 'body', 'Message body', 'Optional expression', { compact: true })],
          field('Email message', input(e.message, { readonly: ro, placeholder: 'This task is waiting for someone to finish it.', onchange: x => { e.message = x.target.value; } })),
          field('Priority', select([['', 'Leave it'], ['raise', 'Raise it one level'], ['lower', 'Lower it one level'], ['high', 'High'], ['normal', 'Normal'], ['low', 'Low']], e.priority || '', { disabled: ro, onchange: x => { e.priority = x.target.value; } })))),
        more('Add escalation', () => { w.escalations.push({ amounts: [['days', '1']], reassign: [], email: [], message: '', priority: '' }); again(); })],
        h('h3', {}, 'Stop waiting'), h('p', { class: 'muted sub' }, 'The first time limit reached interrupts this step and follows its exception flow.'),
        w.exceptions.map((t, i) => h('div', { class: 'row line' }, t.absolute ? E(t, 'absolute', 'Until') : ['After', after(t.amounts, 'Stop waiting')], 'go to', select([['', 'Choose a step'], ...m.nodes.filter(x => x.id !== w.id).map(x => [String(x.id), x.name])], t.to == null ? '' : String(t.to), { 'aria-label': 'Step to go to', disabled: ro, onchange: e => { t.to = e.target.value === '' ? null : +e.target.value; } }), drop(w.exceptions, i, again, 'exception'))),
        more('Add a time limit', () => { w.exceptions.push({ amounts: [['days', '7']], to: null, absolute: '' }); again(); }));
    }]);
    else if (w.exceptions.length) pages.push(['Exceptions', b => fill(b, h('p', { class: 'muted sub' }, `Timers that interrupt this step. They run, but ${term('designer')} can’t edit them here.`), grid(['After', 'Go to'], w.exceptions.map(t => [t.amounts.map(a => a[1] + ' ' + a[0]).join(', ') || t.absolute, node(t.to)?.name || ''])))]);
    const first = { 'core.4': 1, 'core.3': 1, 'core.7': 1, [SUB]: 1, [SCRIPT]: 1, [TASK]: n.form?.expression || n.form?.interface ? 0 : 2 }[k] ?? (service ? 1 : 0);
    const d = dialog(`${label(k)}: ${n.name}`, tabs(pages, problem ? pages.findIndex(([name]) => name === problem.tab) : first), ro ? [] : [['Cancel', () => {}], ['Done', () => { if (w.schedule) {
      const s = w.schedule;
      const valid = (n, max) => Number.isInteger(n) && n >= 1 && n <= max;
      if (!s.at || s.repeat === 'weekly' && !s.days.length || ['minutes', 'hours', 'days'].includes(s.repeat) && !valid(s.every, 10000) || s.repeat === 'monthly' && !valid(s.day, 31)) throw new Error('Check the start date and repeat settings on the Timer tab');
    } if (!w.name.trim()) throw new Error('Give it a name'); const issue = timingProblems(w)[0]; if (issue) throw new Error(issue[1]); if (w.exceptions.some(x => x.to == null)) throw new Error('Choose a destination for each exception flow'); if (w.escalations?.some(e => !e.reassign.length && !e.email.length && !e.priority && !e.send)) throw new Error('Choose an action for each escalation'); if (w.escalations?.some(e => e.send && (!e.send.processModel.trim() || !e.send.correlation.trim()))) throw new Error('Enter a receiving process model and correlation'); w.outputs = w.outputs.filter(x => x.target || x.expr.trim()); w.params.push(...mailExtras.filter(p => p.expr.trim())); Object.assign(n, w); touch(); draw(); panel(); }, 'primary']], 'big'); d.el.classList.add('node-box');
    // Done redraws the graph, replacing the opener before the dialog closes.
    d.el.addEventListener('close', () => {
      if (document.activeElement === document.body) svg.querySelector(`.node[data-id="${n.id}"]`)?.focus({ preventScroll: true });
    });
    focusProblem(d, problem);
  }
  function focusProblem(d, problem) {
    if (problem) {
      const page = d.el.querySelector('.tab-page');
      const controls = [...page.querySelectorAll('input, select, textarea, button')];
      const matches = controls.filter(e => e.getAttribute('aria-label') === problem.field || e.labels?.[0]?.textContent === problem.field || e.textContent === problem.field);
      (matches[problem.index] || controls.find(e => !e.disabled))?.focus();
    }
  }
  function lanesBox() {
    const ls = structuredClone(m.lanes), box = h('div', {}), again = () => fill(box, ls.length ? ls.map((l, i) => h('section', { class: 'card esc' },
      h('div', { class: 'row line' }, input(l.label, { 'aria-label': `Name of lane ${i + 1}`, placeholder: `Lane ${i + 1}`, readonly: ro, oninput: e => { l.label = e.target.value; } }), input(String(l.size || 200), { type: 'number', class: 'short', 'aria-label': `Height of lane ${i + 1}`, readonly: ro, onchange: e => { l.size = Math.max(40, +e.target.value || 200); } }), input(l.color || '#E5E7EB', { type: 'color', 'aria-label': `Colour of lane ${i + 1}`, disabled: ro, onchange: e => { l.color = e.target.value; } }), !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove lane ${i + 1}`, onclick: () => { ls.splice(i, 1); again(); } }, icon('trash'))),
      h('label', { class: 'one f' }, h('input', { type: 'checkbox', checked: l.assign, disabled: ro, onchange: e => { l.assign = e.target.checked; again(); } }), 'Tasks in this lane go to the lane’s people'),
      l.assign && h('div', { class: 'row wrap' }, l.assignees.map((a, j) => h('span', { class: 'chip' }, icon(a.kind === 'group' ? 'users' : 'user'), ' ', all.find(o => o.uuid === a.value)?.name || a.value, !ro && h('button', { type: 'button', class: 'icon-btn', 'aria-label': `Remove ${a.value}`, onclick: () => { l.assignees.splice(j, 1); again(); } }, icon('times')))), !ro && btn('Add person or group…', () => who(l.assignees, again), 'small')))) : h('p', { class: 'muted' }, 'No lanes. Lanes are bands across the model, from the top; a step is in the lane it sits in.'),
      !ro && btn('Add lane', () => { ls.push({ label: '', size: 320, color: ['#3B82F6', '#10B981', '#F59E0B', '#8B5CF6'][ls.length % 4], assign: false, assignees: [] }); again(); }, 'small'));
    again();
    dialog('Swim lanes', box, ro ? [] : [['Cancel', () => {}], ['Done', () => { if (ls.some(l => l.assign && !l.assignees.length)) throw new Error('Choose who gets the tasks of each lane that assigns them'); m.lanes = ls; touch(); draw(); panel(); }, 'primary']]);
  }
  function who(l, again) { const q = input('', { placeholder: 'Type a name', 'aria-label': 'Person or group' }), out = h('div', { class: 'pal switch' }), d = dialog('Assign to', [q, out]), find = async () => { const term = q.value, r = await api('GET', 'people?q=' + enc(term)); if (q.value !== term) return; fill(out, r.map(x => h('button', { type: 'button', onclick: () => { l.push({ kind: x.$obj === 'group' ? 'group' : 'user', value: x.id }); d.close(); again(); } }, icon(x.$obj === 'group' ? 'users' : 'user'), x.label))); }; q.oninput = act(find); find().catch(() => {}); q.focus(); }
  function props(first = 0, problem) {
    const w = structuredClone({ cleanup: m.cleanup || null, alerts: m.alerts || [], pvs: m.pvs, startForm: m.startForm, priority: m.priority, processName: m.processName }), uses = n => JSON.stringify({ ...m, pvs: [] }).toLowerCase().split(new RegExp(`pv!${n.toLowerCase()}\\b`)).length - 1 + m.nodes.filter(x => [...x.outputs, ...(x.sub?.outputs || [])].some(y => y.target === n) || x.params.some(p => p.saveTo === n)).length;
    const pv = async (p, again) => { const n = input(p?.name || '', { readonly: !!p }), t = await typeBox(p?.type || 'Text'), g = h('input', { type: 'checkbox', checked: p ? p.parameter : true }), r = h('input', { type: 'checkbox', checked: p?.required }); dialog(p ? p.name : 'New process variable', [field('Name', n, p ? 'Names stay fixed, because steps use them' : null), t.el, h('label', { class: 'one f' }, g, 'Can be given when the process starts'), h('label', { class: 'one' }, r, 'Must be given')], [['Cancel', () => {}], [p ? 'Done' : 'Add', () => { if (!/^[A-Za-z_]\w*$/.test(n.value)) throw new Error('Start the name with a letter, then use only letters, numbers and _'); if (w.pvs.some(x => x !== p && x.name.toLowerCase() === n.value.toLowerCase())) throw new Error('That name is taken'); const v = { name: n.value, type: t.type, parameter: g.checked, required: r.checked }; p ? Object.assign(p, v, p.type !== t.type && { value: null }) : w.pvs.push({ ...v, hidden: false, value: null }); again(); }, 'primary']]); n.focus(); };
    const pages = [['General', b => fill(b, field('Name of each process', input(w.processName, { readonly: ro, oninput: e => { w.processName = e.target.value; } }), 'Text, or = and an expression: ="Order " & pv!id'), field('Process priority', select(priorities, String(w.priority ?? 1), { disabled: ro, onchange: e => { w.priority = e.target.value === '1' ? null : +e.target.value; } }), 'Sets pp!priority and the default for tasks. Override it under Assignment.'), h('p', { class: 'muted' }, 'The model’s own name and description are under its settings, at the top right.'))],
      ['Variables', function page(b) { const again = () => page(b); fill(b, grid(['Name', 'Type', 'Given at start', 'Used', ''], w.pvs.map((p, i) => [ro ? p.name : h('button', { type: 'button', class: 'linkish', onclick: act(() => pv(p, again)) }, p.name), typeName(p.type), p.parameter ? (p.required ? 'Required' : 'Yes') : '–', uses(p.name) ? `${uses(p.name)} times` : 'No', drop(w.pvs, i, again, p.name)]), 'None yet. Variables hold the data a process works with.'), more('Add variable', act(() => pv(null, again)))); }], ['Start form', formTab(w, 'startForm', 'pv')],
      ['Clean-up', function page(b) {
        const disabled = ro || st.o.level !== 'admin';
        const choice = select([['', 'Use system default'], ['archive', 'Archive'], ['delete', 'Delete']], w.cleanup?.action || '', {
          disabled, onchange: () => { w.cleanup = choice.value ? { action: choice.value, days: w.cleanup?.days ?? 30 } : null; page(b); }
        });
        fill(b, field('Completed and cancelled processes', choice),
          w.cleanup && field('After how many days?', input(w.cleanup.days, { type: 'number', min: 1, max: 365000, disabled, oninput: e => { w.cleanup.days = Number(e.target.value); } })),
          h('p', {}, 'Publishing applies to all versions, including past runs. Both options remove tasks and live process data. Archive keeps variables and step history in Monitor.'),
          disabled && h('p', {}, 'Only model administrators can change this setting.'));
      }],
      ['Alerts', function page(b) {
        const again = () => page(b);
        fill(b, h('p', {}, 'When a step stops on an error, notify these people on Home and by email. Leave empty to use the system default.'),
          w.alerts.map((a, i) => h('div', { class: 'row line' }, h('div', { class: 'grow' }, a.kind === 'expression' ? E(a, 'value', 'Recipients', 'Return users or groups', { compact: true }) : all.find(o => o.uuid === a.value)?.name || a.value), drop(w.alerts, i, again, 'recipient'))),
          !ro && h('div', { class: 'row' }, btn('Add person or group…', () => who(w.alerts, again), 'small'), btn('Add expression', () => { w.alerts.push({ kind: 'expression', value: 'pp!initiator' }); again(); }, 'small')));
      }]];
    const d = dialog('Process properties', tabs(pages, problem ? pages.findIndex(([name]) => name === problem.tab) : first), ro ? [] : [['Cancel', () => {}], ['Done', () => { if (w.cleanup && (!Number.isInteger(w.cleanup.days) || w.cleanup.days < 1 || w.cleanup.days > 365000)) throw new Error('Enter 1 to 365000 whole days'); if (w.startForm && !w.startForm.expression?.trim() && !w.startForm.interface) w.startForm = null; Object.assign(m, w); touch(); draw(); panel(); }, 'primary']], 'big'); d.el.classList.add('node-box');
    focusProblem(d, problem);
  }

  // ---- Panes ----

  function panel() {
    const n = only(), kids = [];
    if (live) kids.push(h('section', { class: 'vars' }, h('div', { class: 'row' }, h('h2', { class: 'grow' }, `Debugging process ${live.id}`), h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Stop watching', onclick: stopWatch }, icon('times'))), h('p', {}, h('span', { class: live.status === 'completed' ? 'up' : /error|paused|fail/i.test(live.status) ? 'down' : '' }, processStatus(live).replace(/^./, c => c.toUpperCase()))), (live.state?.tokens || []).map(t => h('p', { class: t.state === 'error' ? 'error' : 'muted' }, `${node(t.node)?.name || t.node}: `, { task: 'waiting for someone', timer: 'waiting for a timer', rule: 'waiting for a condition', sub: 'waiting for a subprocess', error: t.message, ready: 'about to run' }[t.state] || t.state)), h('table', { class: 'mini' }, h('tbody', {}, Object.entries(live.variables || {}).map(([k, v]) => h('tr', {}, h('td', {}, k), h('td', {}, h('button', { type: 'button', class: 'val', onclick: () => dialog('pv!' + k, h('pre', { class: 'out' }, JSON.stringify(v, null, 2))) }, v == null ? h('i', {}, 'null') : typeof v === 'object' ? v.label ?? v.$date ?? v.$dt ?? v.$dec ?? 'Show' : String(v).slice(0, 60)))))))));
    if (n) { const row = (a, b) => b && [h('dt', {}, a), h('dd', {}, b)]; kids.push(h('section', { class: 'vars' }, h('h2', {}, n.name), h('p', { class: 'muted' }, label(n.kind)), h('dl', { class: 'kv tight' }, row('Timer', n.schedule && `${n.schedule.at.replace('T', ' ')} · ${n.schedule.zone} · ${n.schedule.repeat}`), row('Assigned to', n.kind === TASK && (n.assignees.map(a => a.kind === 'expression' ? a.value : all.find(o => o.uuid === a.value)?.name || a.value).join(', ') || 'No one')), row('Form', n.kind === TASK && (/rule!\w+/.exec(n.form?.expression || '')?.[0] || all.find(o => o.uuid === n.form?.interface)?.name || 'None')), row('Runs', n.kind === SUB && (all.find(o => o.uuid === n.sub?.model)?.name || 'Nothing chosen')), row('Saves', [...n.outputs.map(x => x.target), ...n.params.map(p => p.saveTo)].filter(Boolean).join(', ')), row('Start', n.timers.map(t => t.absolute || t.amounts.map(([unit, value]) => value + ' ' + unit).join(', ')).join(' or ')), row('Repeats', n.multi?.expr), row('Priority', n.kind === TASK && priorities[n.priority ?? m.priority ?? 1][1] + (n.priority == null ? ' (process)' : '')), row('While open', n.reentry === 'keep' ? 'Keep open' : n.reentry === 'replace' && 'Restart'), row('Starting values', n.refresh && 'Recalculate on open'), row('Leads to', n.to.map(c => node(c.to)?.name).join(', '))), btn(ro ? 'Show settings' : 'Settings', () => nodeBox(n), 'small primary'), ' ', n.kind === SUB && n.sub?.model && btn('Open model', () => window.open('/papillon/suite/design/object/' + enc(n.sub.model), '_blank', 'noopener'), 'small'))); }
    else if (sel.size > 1) kids.push(h('section', { class: 'vars' }, h('h2', {}, `${sel.size} steps selected`), h('p', { class: 'muted' }, 'Drag to move them together. Right-click for more.')));
    else if (flow) { const a = node(flow.from), c = a?.to[flow.i]; if (c) kids.push(h('section', { class: 'vars' }, h('h2', {}, 'Flow'), h('p', { class: 'muted' }, `${a.name} to ${node(c.to)?.name}`), btn('Label', () => flowBox(a, c), 'small'), ' ', !ro && btn('Delete', remove, 'small'))); }
    const edit = (l, i) => h('button', { type: 'button', class: 'icon-btn', 'aria-label': l, title: l, onclick: () => props(i) }, icon(ro ? 'eye' : 'pencil'));
    fill(side, kids.length > 0 && pane(live ? 'Process Details' : 'Selected Node', null, kids), pane('Process Variables', edit('Edit variables', 1), m.pvs.length ? h('table', { class: 'mini' }, h('thead', {}, h('tr', {}, h('th', {}, 'Name'), h('th', {}, 'Type'))), h('tbody', {}, m.pvs.map(p => h('tr', {}, h('td', {}, p.name, p.parameter && h('small', {}, p.required ? 'Parameter, required' : 'Parameter')), h('td', {}, typeName(p.type)))))) : h('p', { class: 'muted' }, 'None yet.')),
      pane('Swim Lanes', h('button', { type: 'button', class: 'icon-btn', 'aria-label': 'Edit swim lanes', title: 'Edit swim lanes', onclick: lanesBox }, icon(ro ? 'eye' : 'pencil')), m.lanes.length ? h('ul', { class: 'plain' }, m.lanes.map((l, i) => h('li', {}, h('span', { class: 'dot', style: { background: l.color } }), ' ', l.label || `Lane ${i + 1}`))) : h('p', { class: 'muted' }, 'None.')),
      pane('Process Start Form', edit('Edit start form', 2), h('p', { class: 'muted' }, m.startForm ? /rule!\w+/.exec(m.startForm.expression || '')?.[0] || all.find(x => x.uuid === m.startForm.interface)?.name || 'An expression' : 'None. It starts straight away.')));
  }
  let tab = 'Nodes'; const q = input('', { type: 'search', class: 'slim', placeholder: 'Search', 'aria-label': 'Find a node or object', oninput: () => palette() }), pal = h('div', {});
  const tile = (i, n, d, payload, f) => h('button', { type: 'button', draggable: !ro && 'true', disabled: ro, title: d || null, onclick: act(f), ondragstart: e => { e.dataTransfer.setData('text/papillon', JSON.stringify(payload)); } }, i, h('span', {}, n));
  function palette() {
    const t = q.value.toLowerCase(), hit = n => n.toLowerCase().includes(t), steps = stepsOffered.filter(s => s.kind !== 'core.0' && hit(s.label)), objs = { processModel: 'Process models', interface: 'Interfaces', rule: 'Rules', integration: 'Integrations' };
    fill(pal, (tab === 'Nodes' || t) && ['Human Tasks', 'Activities', 'Events', 'Gateways', 'smartServices'].map(g => { const l = steps.filter(s => GROUP(s.kind) === g); return l.length > 0 && h('details', { class: 'group', open: true }, h('summary', {}, g === 'smartServices' ? term(g) : g), h('div', { class: 'pal' }, l.map(s => tile(GLYPH[s.kind] ? h('span', { class: 'icon glyph' }, GLYPH[s.kind]) : icon(ICON(s.kind)), s.label, ABOUT[s.kind], { kind: s.kind }, () => add(s.kind))))); }),
      (tab === 'Objects' || t) && Object.entries(objs).map(([k, g]) => { const l = all.filter(o => o.kind === k && o.uuid !== st.o.uuid && hit(o.name)).slice(0, 60); return l.length > 0 && h('details', { class: 'group', open: !!t || k === 'processModel' }, h('summary', {}, g), h('div', { class: 'pal' }, l.map(o => tile(icon({ processModel: 'sitemap', interface: 'desktop', rule: 'code', integration: 'bolt' }[k]), o.name, o.description || KIND[k], { object: o }, () => addObject(o))))); }), tab === 'Nodes' && !t && h('p', { class: 'muted hint' }, 'With a step selected, a new one goes after it. Drag from the round handle on a step to draw a flow.'), tab === 'Objects' && !t && h('p', { class: 'muted hint' }, 'Drag a process model to run it, an interface to make a task, a rule to save its result, or an integration to call it.'));
    if (!pal.querySelector('button')) pal.append(h('p', { class: 'muted' }, t ? 'No matches. Try another name.' : 'There are no other objects you can add.'));
  }
  const pt = h('div', { class: 'cfg-tabs', role: 'group', 'aria-label': 'Palette' }, ['Nodes', 'Objects'].map(x => h('button', { type: 'button', 'aria-pressed': String(x === tab), onclick: e => { tab = x; for (const b of pt.children) b.setAttribute('aria-pressed', String(b === e.currentTarget)); palette(); } }, x)));
  const free = f => e => { if (e.target.closest?.('input,textarea,select,dialog,.ctx') || getSelection()?.toString()) return false; f(); return true; };
  Object.assign(st.keys, { 'ctrl+a': free(all_), escape: free(() => { sel.clear(); flow = null; draw(); panel(); }) }, !ro && { delete: free(remove), backspace: free(remove), 'ctrl+c': free(copy), 'ctrl+x': free(() => { if (copy()) remove(); }), 'ctrl+v': free(() => paste()), 'ctrl+d': free(() => { if (copy()) paste(); }) });
  // ---- Menus and toolbar ----
  const reset = () => { view = null; draw(); }, cut = () => { if (copy()) remove(); }, n1 = () => only(), leave = () => document.querySelector('.dz-top a')?.click(), box_ = k => () => settingsBox(k);
  const settingsBox = k => k === 'sec' ? securityBox(st.o.uuid, st) : k === 'ver' ? versionsBox(st.o.uuid, () => location.reload(), st) : propertiesBox(st, () => { document.querySelector('.dz-title h1').textContent = st.o.name; tabName(); });
  const MENUS = {
    File: () => [['plus', 'New…', () => createBox('processModel', st.app || '')], ['folder', 'Open…', act(async () => { const p = await pick('Open a process model', x => x.kind === 'processModel'); if (p) openObj(p, st.app); })], ['times', 'Close', leave], null, ['file', 'Save Draft', !ro && act(saveDraft)], ['save', 'Save & Publish', !ro && act(() => st.dirty && st.save()), { key: 'Ctrl+S' }], st.o.draft && ['trash', 'Discard Draft…', !ro && discardDraft], ['copy', 'Save As…', () => duplicateBox(st.o, st.app)], null, ['clock', 'Versions…', box_('ver')], ['lock', 'Security…', box_('sec')], ['pencil', 'Name and Description…', box_('prop')], null, ['play', 'Start Process for Debugging…', !ro && act(start), { key: 'Ctrl+Alt+D' }], null, ['file', 'Print…', () => print()], ['cog', 'Properties…', () => props()]],
    Edit: () => [['undo', 'Undo', past.canUndo && (() => past.undo()), { key: 'Ctrl+Z' }], ['redo', 'Redo', past.canRedo && (() => past.redo()), { key: 'Ctrl+Y' }], null, ['minus', 'Cut', !ro && sel.size > 0 && cut, { key: 'Ctrl+X' }], ['copy', 'Copy', sel.size > 0 && copy, { key: 'Ctrl+C' }], ['file', 'Paste', !ro && clip && (() => paste()), { key: 'Ctrl+V' }], ['copy', 'Duplicate', !ro && sel.size > 0 && (() => { if (copy()) paste(); }), { key: 'Ctrl+D' }], ['trash', 'Delete', !ro && (sel.size > 0 || flow) && remove, { key: 'Del' }], null, ['grip', 'Select All', all_, { key: 'Ctrl+A' }]],
    View: () => [['plus', 'Zoom In', () => zoom(.8)], ['minus', 'Zoom Out', () => zoom(1.25)], ['desktop', 'Fit in Window', reset], null, [left.classList.contains('gone') ? null : 'check', 'Palette', () => a1.click()], [side.classList.contains('gone') ? null : 'check', 'Details', () => a2.click()], [bottom.hidden ? null : 'check', 'Messages', () => bottom.hidden ? validate(true) : (bottom.hidden = true)]],
    Tools: () => [['check', 'Validate', () => validate()], ['columns', 'Line Up in a Row', !ro && sel.size > 1 && (() => align('y'))], ['columns', 'Line Up in a Column', !ro && sel.size > 1 && (() => align('x'))], null, ['pencil', 'Configure Node…', n1() && (() => nodeBox(n1())), { key: 'Enter' }], ['cog', 'Process Variables…', () => props(1)], ['form', 'Process Start Form…', () => props(2)]],
  };
  const ib = (i, l, f, k) => h('button', { type: 'button', class: 'icon-btn', title: k ? `${l} (${k})` : l, 'aria-label': l, onclick: act(f) }, icon(i)), line = () => h('span', { class: 'bar-line' }), docTab = h('span', { class: 'doc-tab' }), tabName = () => { docTab.textContent = `${st.dirty ? '* ' : ''}${st.o.name} v${st.o.version}.0`; }, touched = st.touch; st.touch = () => { touched(); tabName(); }; const kept = st.saved; st.saved = () => { kept?.(); tabName(); };
  const left = h('div', { class: 'pane flush' }, h('div', { class: 'pane-h' }, h('h2', {}, 'Palette')), pt, h('div', { class: 'pal-in' }, h('div', { class: 'find' }, q, icon('search')), pal)), s1 = splitter(left, 'steps', 'right', 170, 420), s2 = splitter(side, 'process', 'left', 220, 560), a1 = handle(left, 'right', 'palette'), a2 = handle(side, 'left', 'details');
  st.bar.hidden = false; fill(st.bar, h('div', { class: 'menubar', role: 'group', 'aria-label': 'Menus' }, Object.entries(MENUS).map(([n, f]) => h('button', { type: 'button', 'aria-haspopup': 'menu', onclick: e => popMenu(e.currentTarget, f()) }, n))), h('div', { class: 'toolbar', role: 'group', 'aria-label': 'Toolbar' }, !ro && [ib('save', 'Save & Publish', () => st.dirty && st.save(), 'Ctrl+S'), ib('play', 'Start Process for Debugging', start), line()], ib('check', 'Validate', () => validate().then(() => {})), ib('cog', 'Process Properties', () => props()), line(), !ro && [ib('copy', 'Copy', copy, 'Ctrl+C'), ib('file', 'Paste', () => paste(), 'Ctrl+V'), ib('trash', 'Delete', remove, 'Del'), line()], ib('minus', 'Zoom out', () => zoom(1.25)), ib('plus', 'Zoom in', () => zoom(.8)), ib('desktop', 'Fit in window', reset)), h('div', { class: 'doc-tabs' }, docTab)); tabName();
  st.keys['ctrl+alt+s'] = () => { if (st.dirty && !ro) act(st.save)(); return true; }; st.keys['ctrl+alt+d'] = () => { if (!ro) act(start)(); return true; };
  fill(body, h('div', { class: 'panes' }, left, s1, a1, h('div', { class: 'modeler-box' }, svg, bottom), a2, s2, side));
  palette(); draw(); panel(); allNames().catch(() => {});
}
