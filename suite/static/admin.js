import { processVariables, entryControl, fieldValue } from './render.js';
import { term, setTerminology } from './terms.js';
// Admin console, for whoever runs the servers.
import { restate, uid, setGuard, passwordBox, processSteps, pauseButton, processStatus, quickTasks, visit, stay, Left, go, timeZone, zonePicker, session, environmentLogo, fill, h, api, shell, where, link, btn, listTable as table, settingReview, loadProblem, problemDetails, field, input, select, dialog, ago, bytes, toast, confirmBox, upgradeButton, repairButton, icon, act } from './core.js';
const enc = encodeURIComponent, PAGES = { overview: 'Overview', get health() { return term('healthcheck'); }, branding: 'Branding', profiles: 'CSS profiles', users: 'Users', groups: 'Groups', signin: 'Sign-in', keys: 'API keys', plugins: 'Plug-ins', calendar: 'Business calendar', processes: 'Processes', jobs: 'Background jobs', deployments: 'Deployments', outbox: 'Email', mailboxes: 'Incoming mail', files: 'Unused files', audit: 'Design changes', logs: 'Logs', settings: 'Settings' };
let drawing = 0;
export async function open([p = 'overview', x]) {
  if (session.user.role !== 'admin' && ['users', 'groups'].includes(p)) throw new Error('Only administrators can manage users and groups. Ask an administrator for help.');
  const f = V[p]; if (!f) throw new Error('There is no such page.');
  const here = visit(), mine = ++drawing;
  const reload = () => again(here);
  let body, dirty;
  const watch = read => {
    const initial = JSON.stringify(read());
    dirty = () => JSON.stringify(read()) !== initial;
  };
  try { body = await f(x, reload, watch); }
  catch (e) {
    if (!session.user || e.code == null) throw e;
    body = p === 'processes' && x && e.code === 404
      ? [head('Process not found'), h('p', { role: 'alert' }, e.message), link('/papillon/suite/admin/processes', 'View processes')]
      : [head(PAGES[p]), loadProblem(PAGES[p], reload)];
  }
  here();
  // Two changes in a row read the lists twice. The first answer can come last
  if (mine !== drawing) return;
  shell('admin', h('div', { class: 'side-layout admin-console' }, h('nav', { class: 'side-nav', 'aria-label': 'Admin console' }, Object.entries(PAGES).map(([k, l]) => { const a = link('/papillon/suite/admin/' + k, l); if (k === p) a.setAttribute('aria-current', 'page'); return a; })), h('div', {}, body)), PAGES[p]);
  if (dirty) setGuard(dirty);
  if (p === 'logs') { const e = document.querySelector('.log'); if (e) e.scrollTop = e.scrollHeight; }
}
const head = (t, d, ...b) => h('div', { class: 'head' }, h('div', {}, h('h1', {}, t), d && h('p', {}, d)), h('div', { class: 'row' }, b));
// After a change the lists stay filtered and on the same page. Someone who has already gone to another page stays there
const again = async here => {
  try { here(); } catch { return; }
  const path = location.pathname, lists = () => [...document.querySelectorAll('.list-table')];
  const places = lists().map(l => l.place?.());
  try { await open(where().slice(1)); } catch (e) { if (e instanceof Left) return; throw e; }
  if (location.pathname === path) lists().forEach((l, i) => places[i] && l.restore?.(places[i]));
};
const kv = o => h('dl', { class: 'kv' }, o.flatMap(([a, b]) => [h('dt', {}, a), h('dd', {}, b)]));
const secret = (t, note, s) => dialog(t, [h('p', {}, note), h('p', { class: 'out code' }, s)], [['Copy', async () => {
  // Browsers only offer the clipboard over HTTPS
  try { await navigator.clipboard.writeText(s); toast('Copied'); }
  catch { getSelection().selectAllChildren(document.querySelector('dialog[open]:last-of-type .code')); toast('The text is selected. Press Ctrl+C to copy it'); }
  return false;
}], ['Done', () => {}, 'primary']]);
// Keep only one page of rows (including email bodies) in the browser.
// Cursors belong to the submitted filters, even while the next search is being typed.
async function historyList(list, hint, statuses, render) {
  // Back restores this entry's filters and cursor stack, never the rows themselves.
  const remember = list === 'processes' || list === 'audit', user = session.user.username;
  // The search text stays in this tab's storage, which signing out clears. The history entry only has its key
  const kept = history.state?.adminList || uid() + Date.now(), saved = (() => { try { return JSON.parse(sessionStorage.getItem('pp-list-' + kept)); } catch { return null; } })();
  const previous = remember && saved?.list === list && saved.user === user ? saved : null;
  const search = input(previous?.q || '', { type: 'search', placeholder: hint.replace(/^./, c => c.toUpperCase()), 'aria-label': 'Filter rows by ' + hint });
  const initial = list === 'processes' ? new URLSearchParams(location.search).get('status') : '';
  const status = statuses && select([['', 'All statuses'], ...statuses], initial, { 'aria-label': 'Status', onchange: act(reset) });
  const results = h('div', {}), count = h('span', { role: 'status', tabindex: -1 });
  const newer = btn('Show newer', () => load(filters, cursors.slice(0, -1)));
  const older = btn('Show older', () => load(filters, [...cursors, next]));
  let filters, cursors, next, timer, request = 0;
  search.oninput = () => {
    clearTimeout(timer);
    ++request;
    timer = setTimeout(act(() => search.isConnected && reset()), 300);
  };
  function reset() {
    clearTimeout(timer);
    return load({ q: search.value.trim(), status: status?.value || '' }, [], false);
  }
  async function load(query, pages, focus = true) {
    const mine = ++request, params = new URLSearchParams({ page: 1, ...query });
    if (pages.length) params.set('before', pages.at(-1));
    let data;
    try { data = await stay(api('GET', 'admin/' + list + '?' + params)); }
    catch (e) {
      if (mine !== request) return;
      if (list === 'processes' && e.code === 422) {
        newer.hidden = older.hidden = true;
        fill(results);
        count.textContent = e.message;
        return;
      }
      if (filters) count.textContent = 'Could not update results. The previous page is still shown.';
      throw e;
    }
    if (mine !== request) return;
    filters = query; cursors = pages; next = data.next;
    if (remember) {
      const url = new URL(location.href);
      if (list === 'processes') {
        if (query.status) url.searchParams.set('status', query.status);
        else url.searchParams.delete('status');
      }
      try { sessionStorage.setItem('pp-list-' + kept, JSON.stringify({ list, user, q: query.q, pages })); } catch { /* storage disabled */ }
      restate({ ...history.state, adminList: kept }, url);
    }
    newer.hidden = !pages.length; older.hidden = !next;
    count.textContent = `Page ${pages.length + 1} · ${data.rows.length} shown. ${next ? 'Older results available.' : 'No older results.'}`;
    fill(results, render(data.rows, act(() => load(filters, cursors)), data));
    const scroll = results.querySelector('.scroll');
    if (scroll) { scroll.tabIndex = 0; scroll.setAttribute('role', 'region'); scroll.setAttribute('aria-label', PAGES[list] || 'Sign-ins'); }
    if (focus) count.focus();
  }
  await load({ q: search.value, status: status?.value || '' }, previous?.pages || [], false);
  return h('div', { class: 'list-table' },
    h('form', { class: 'row', role: 'search', onsubmit: act(e => { e.preventDefault(); return reset(); }) },
      search, status, h('button', { type: 'submit', class: 'btn' }, 'Search')),
    h('div', { class: 'row' }, count, newer, older), results);
}

const V = {
  async health(_, reload) {
    const d = await api('GET', 'admin/health'), name = term('healthcheck');
    const download = () => {
      const url = URL.createObjectURL(new Blob([JSON.stringify(d, null, 2)], { type: 'application/json' }));
      h('a', { href: url, download: 'health.json' }).click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    };
    const rows = severity => d.findings.filter(f => f.severity === severity);
    return [head(name, `${d.nodes.filter(n => n.up).length} of ${d.nodes.length} nodes up · ${ago(d.generated)} · Response Times cover this node only`,
      btn('Refresh', act(reload)), btn('Download JSON', download)),
      ...['critical', 'warning', 'info'].map(s => [h('h2', {}, ({ critical: 'Critical', warning: 'Warnings', info: 'Recommendations' })[s] + ' (' + rows(s).length + ')'),
        table(['Finding', 'Count', 'Object or page', 'Advice'], rows(s).map(f => [f.check, String(f.count), link(f.href, f.object), f.advice]), 'No findings.')])];
  },
  async overview() {
    const d = await api('GET', 'admin/overview'), warn = [d.paused && [`${d.paused} processes stopped on an error`, 'processes?status=paused'], d.failedJobs && [`${d.failedJobs} background jobs gave up`, 'jobs'], d.late && [`${d.late} background jobs are late. Is an engine node running?`, 'jobs'], d.urlWarning && [d.urlWarning, 'health'], d.mailFailures && [`Email delivery problems: ${d.mailFailures}`, 'outbox'], !d.smtp && d.held && [`${d.held} emails are held because no mail server is set`, 'outbox'], d.nodes.some(n => !n.up && !(n.seenAt < '1971')) && ['A node is down', 'overview']].filter(Boolean);
    return [head('Overview'), warn.length ? h('ul', { class: 'notice', style: { paddingLeft: '30px' } }, warn.map(([t, l]) => h('li', {}, link('/papillon/suite/admin/' + l.split('?')[0], t)))) : h('p', { class: 'up' }, 'No problems found.'),
      h('section', { class: 'block' }, h('h2', {}, 'Nodes'), table(['Name', 'Address', 'Roles', 'Version', 'Started', 'State'], d.nodes.map(n => [n.name, n.address, n.roles, n.version || '–', ago(n.startedAt), h('span', { class: n.up ? 'up' : 'down' }, n.up ? 'Up' : n.seenAt ? (n.seenAt < '1971' ? 'Stopped' : `Down since ${ago(n.seenAt)}`) : 'Never started')]))),
      h('section', { class: 'block' }, h('h2', {}, 'System'), kv([['Papillon', d.version], ['PostgreSQL', d.postgres], ['Database size', `${(d.dbBytes / 1048576).toFixed(1)} MB`], ['Active users', d.users], ['Design objects', d.objects], ['Running processes', d.active]]))];
  },
  async profiles(_, reload) {
    const data = await api('GET', 'admin/css-profiles'), list = data.profiles;
    const save = async (profiles, selected) => {
      await api('PUT', 'admin/css-profiles', { revision: data.revision, profiles, default: selected });
      toast('CSS profiles saved');
      await reload();
    };
    const edit = old => {
      const name = input(old?.name || '', { maxlength: 64, readonly: !!old });
      const makeDefault = h('input', { type: 'checkbox', checked: !!old && old.name === data.default });
      const values = {};
      const choice = (k, label, options) => field(label, values[k] = select([['', 'Inherit'], ...options], old?.[k] || ''));
      const colour = (k, label) => field(label, values[k] = input(old?.[k] || '', { maxlength: 7, placeholder: '#174F80' }));
      const weights = ['400', '500', '600', '700', '800'];
      dialog(old ? 'Edit CSS profile' : 'New CSS profile', [
        field('Profile name', name, 'Use the same name in each environment.'),
        h('div', { class: 'two' },
          choice('font', 'Typeface', ['system-ui', 'serif', 'sans-serif', 'monospace', 'Georgia', 'Verdana', 'Arial']),
          choice('size', 'Base text size', ['14px', '15px', '16px', '18px', '20px']),
          choice('headingWeight', 'Heading weight', weights), choice('labelWeight', 'Label weight', weights)),
        h('p', { class: 'muted' }, 'Leave colours blank to inherit, or enter a six-digit hex colour.'),
        h('div', { class: 'two' }, colour('headingColor', 'Heading colour'), colour('labelColor', 'Label colour'),
          colour('helpColor', 'Help text colour'), colour('linkColor', 'Link colour')),
        h('label', { class: 'one' }, makeDefault, 'Use as the environment default')
      ], [['Cancel', () => {}], ['Save profile', async () => {
        const entry = { name: name.value.trim() };
        for (const [k, v] of Object.entries(values)) if (v.value) entry[k] = v.value;
        await save(old ? list.map(p => p === old ? entry : p) : [...list, entry],
          makeDefault.checked ? entry.name : old?.name === data.default ? '' : data.default);
      }, 'primary']], 'mid');
    };
    const remove = async p => {
      if (await confirmBox('Delete CSS profile', 'Sites and portals using ' + p.name + ' will revert to Papillon styling. Their saved selection will remain.', 'Delete profile')) {
        await save(list.filter(x => x !== p), data.default === p.name ? '' : data.default);
      }
    };
    return [head('CSS profiles', 'The default applies to sites and portals without a selection. Visitors see changes on reload.',
      btn('New CSS profile', () => edit(), 'primary')),
      table(['Profile', 'Typeface', 'Base size', 'Actions'], list.map(p => [
        p.name + (p.name === data.default ? ' (default)' : ''), p.font || 'Inherit', p.size || 'Inherit',
        h('div', { class: 'row' }, btn('Edit', () => edit(p), 'small'), btn('Delete', () => remove(p), 'small'))]))];
  },
  async branding(_, reload, watch) {
    const saved = await api('GET', 'branding'), name = input(saved.name, { maxlength: 100, placeholder: 'Papillon' });
    const file = h('input', { type: 'file', accept: 'image/png,image/jpeg' }), preview = h('img', { alt: 'Logo preview', height: 56 });
    const colours = { accentColor: 'Accent colour', headerBackgroundColor: 'Header colour', backgroundColor: 'Background colour' };
    const inputs = Object.fromEntries(Object.keys(colours).map(k => [k, input(saved[k], { placeholder: '#46708C', maxlength: 7 })]));
    let logo;
    watch(() => [name.value, ...Object.values(inputs).map(x => x.value), logo ?? saved.logoHash ?? '', file.value]);
    const show = () => { preview.src = logo === undefined ? environmentLogo(saved) : logo || '/papillon/suite/static/logo.svg'; };
    show();
    const save = btn('Save branding', async () => {
      const data = { name: name.value, logo, logoHash: logo === undefined ? saved.logoHash : undefined };
      for (const [k, el] of Object.entries(inputs)) data[k] = el.value;
      await api('PUT', 'admin/branding', data);
      toast('Branding saved'); await reload();
    }, 'primary');
    file.onchange = act(async () => {
      const f = file.files[0]; if (!f) return;
      if (f.size > 256 * 1024 || !['image/png', 'image/jpeg'].includes(f.type)) { file.value = ''; throw new Error('Choose a PNG or JPEG up to 256 KiB'); }
      save.disabled = true;
      try {
        const src = await new Promise((resolve, reject) => {
          const r = new FileReader(); r.onload = () => resolve(r.result); r.onerror = () => reject(r.error); r.readAsDataURL(f);
        });
        const img = new Image(); img.src = src; await img.decode();
        if (file.files[0] === f) { logo = src; show(); }
      } finally { save.disabled = false; }
    });
    const clear = () => { logo = ''; file.value = ''; show(); };
    return [head('Branding', 'Home and sign-in. The name, colours and logo are public.'),
      h('section', { class: 'block', style: { maxWidth: '540px' } }, field('Environment name', name),
        field('Logo', file, 'PNG or JPEG up to 256 KiB'), h('div', { class: 'row' }, preview, btn('Remove logo', clear, 'small')),
        Object.entries(colours).map(([k, label]) => field(label, inputs[k], 'Six-digit hex or blank for the default')),
        h('div', { class: 'row' }, save, btn('Cancel', reload), btn('Restore defaults', () => {
          name.value = ''; for (const e of Object.values(inputs)) e.value = ''; clear();
        })))];
  },
  async users(_, reload) {
    const l = await api('GET', 'admin/users');
    const edit = u => { const zone = zonePicker(u?.zone), supervisor = select([['', 'None'], ...l.filter(x => x.username !== u?.username && (x.active || x.username === u?.supervisor)).map(x => x.username)], u?.supervisor || ''), department = input(u?.department), f = input(u?.firstName), s = input(u?.lastName), e = input(u?.email, { type: 'email' }), n = input(u?.username, { readonly: !!u }), r = select([['user', 'User: uses apps'], ['designer', `Designer: builds apps in ${term('designer')}`], ['admin', 'Administrator: everything']], u?.role || 'user'), ends = input(u?.expires, { type: 'date', disabled: u?.username === session.user.username }); dialog(u ? 'Change ' + u.username : 'New user', [field('Username', n), field('First name', f), field('Last name', s), field('Email', e), field('Department', department), field('Time zone', zone), field('Role', r), u && field('Supervisor', supervisor), field('Expires', ends, 'The account stops working at the start of this day, UTC. Leave empty for no end')], [['Save', async () => { const b = { username: n.value, firstName: f.value, lastName: s.value, email: e.value, department: department.value, zone: zone.value, role: r.value, supervisor: supervisor.value, ...(ends.disabled ? {} : { expires: ends.value }) }; 
      // Only what was changed here, with what it was before, so another administrator's edit isn't undone
      if (u) {
        const was = { firstName: u.firstName || '', lastName: u.lastName || '', email: u.email || '', department: u.department || '', zone: u.zone || '', role: u.role, supervisor: u.supervisor || '', expires: u.expires || '' };
        const changed = Object.keys(was).filter(k => k in b && b[k].trim() !== was[k]);
        if (changed.length) await api('PUT', 'admin/users/' + enc(u.username), { ...Object.fromEntries(changed.map(k => [k, b[k]])), was: Object.fromEntries(changed.map(k => [k, was[k]])) });
      } else { const x = await api('POST', 'admin/users', b); secret('User created', `Give ${n.value} this one-time password. It isn’t shown again.`, x.password); } reload(); }, 'primary']]); };
    return [head('Users', null, btn('Default time zone', async () => {
      const zone = zonePicker(await stay(api('GET', 'admin/zone')), false);
      dialog('Default time zone', field('Time zone', zone), [['Cancel', () => {}], ['Save', async () => {
        await stay(api('PUT', 'admin/zone', { zone: zone.value })); location.reload();
      }, 'primary']]);
    }), btn('New user', () => edit(), 'primary')), table(['Username', 'Name', 'Email', 'Role', 'Last sign-in', ''], l.map(u => [u.username, `${u.firstName} ${u.lastName}`, u.email, u.active ? [u.role, u.expires && h('div', { class: 'muted small' }, 'Until ' + u.expires)] : h('span', { class: 'down' }, u.expires && u.expires <= new Date().toISOString().slice(0, 10) ? 'Expired' : 'Turned off'), ago(u.lastLogin), h('div', { class: 'row' }, u.locked && btn('Unlock', async () => {
      if (!await confirmBox(`Unlock ${u.username}?`, 'This clears the account lock and any shared address locks from recent sign-ins. The password stays the same.', 'Unlock')) return;
      await api('POST', `admin/users/${enc(u.username)}/unlock`); toast('Account unlocked'); reload();
    }, 'small'), btn('Change', () => edit(u), 'small'), session.twoStep && btn('Reset two-step', async () => {
      if (!await confirmBox('Reset two-step sign-in for ' + u.username + '?', 'This signs them out and removes their authenticator and recovery codes.', 'Reset')) return;
      await api('POST', 'admin/users/' + enc(u.username) + '/reset-two-step'); toast('Two-step sign-in reset');
    }, 'small'), u.username === session.user.username ? btn('Change password', passwordBox, 'small') : btn('Reset password', async () => { if (!await confirmBox(`Reset ${u.username}’s password?`, 'They are signed out everywhere and get a new one-time password.', 'Reset')) return; const r = await api('POST', `admin/users/${enc(u.username)}/reset`); secret('Password reset', `Give ${u.username} this one-time password. It isn’t shown again.`, r.password); }, 'small'), btn(u.active ? 'Turn off' : 'Turn on', async () => { await api('PUT', 'admin/users/' + enc(u.username), { active: !u.active }); reload(); }, 'small'))]))];
  },
  async groups(_, reload) {
    const l = await api('GET', 'admin/groups');
    const set = async (g, id, group, remove) => { await api('POST', `admin/groups/${enc(g)}/members`, { id, group, remove }); reload(); };
    const add = g => { const q = input('', { placeholder: 'Type a name' }), out = h('div', { class: 'pal' }), d = dialog('Add to ' + g.name, [field('Person or group', q), out]); q.oninput = act(async () => {
      const term = q.value.trim();
      fill(out);
      if (!term) return;
      const r = await api('GET', 'people?q=' + enc(term));
      if (term !== q.value.trim()) return;
      fill(out, !r.length && h('p', { role: 'status' }, 'No matching people or groups.'), ...r.map(x => h('button', { type: 'button', onclick: act(async () => { await set(g.uuid, x.id, x.$obj === 'group'); d.close(); }) }, icon(x.$obj === 'group' ? 'users' : 'user'), x.label))); }); q.focus(); };
    const rules = g => {
      const fields = [['department', 'Department'], ['username', 'Username'], ['supervisor', 'Supervisor']];
      const rows = h('div', {}), addRule = (r = {}) => {
        const f = select(fields, r.field || 'department', { 'aria-label': 'Profile field' }), v = input(r.value || '', { 'aria-label': 'Equals' });
        const row = h('div', { class: 'row' }, f, 'equals', v, btn('Remove', () => row.remove(), 'small'));
        rows.append(row);
      };
      g.rules.forEach(addRule);
      dialog('Membership rules for ' + g.name, [h('p', {}, 'Active people matching any rule join automatically. Case is ignored. Removing a rule keeps direct assignments.'), rows, btn('Add rule', () => addRule())],
        [['Cancel', () => {}], ['Save', async () => {
          const rules = [...rows.children].map(row => ({ field: row.querySelector('select').value, value: row.querySelector('input').value }));
          await api('PUT', 'admin/groups/' + enc(g.uuid) + '/rules', { rules }); reload();
        }, 'primary']], 'mid');
    };
    return [head('Groups', 'Members are kept per environment: importing a package adds members but never removes any. A group added to another is its subgroup: its members count as members of both.', btn('New group', () => {
      const name = input(), about = input();
      dialog('New group', [field('Name', name), field('Description', about), h('p', { class: 'muted' }, 'To package a group with an application, add it to that application in ' + term('designer') + '.')], [['Cancel', () => {}], ['Create', async () => {
        await api('POST', 'studio/objects', { kind: 'group', name: name.value.trim(), description: about.value.trim() }); reload();
      }, 'primary']]); name.focus();
    }, 'primary')), table(['Group', 'Members', ''], l.map(g => [h('div', {}, h('strong', {}, g.name), h('div', { class: 'muted' }, g.description), (() => { const up = l.filter(p => p.members.some(m => m.group && m.id === g.uuid)); return up.length > 0 && h('div', { class: 'muted' }, 'Part of ', up.map(p => p.name).join(', ')); })()), h('div', { class: 'row' }, g.members.map(m => h('span', { class: 'chip' }, icon(m.group ? 'users' : 'user'), m.label, m.byRule && ' (rule)', m.direct && h('button', { type: 'button', 'aria-label': `Remove ${m.label}`, onclick: act(() => set(g.uuid, m.id, m.group, true)) }, icon('times'))))), h('div', { class: 'row' }, btn('Add', () => add(g), 'small'), btn('Rules (' + g.rules.length + ')', () => rules(g), 'small'))]))];
  },
  async signin(_, reload) {
    const [d, groups, sc, logins] = await Promise.all([api('GET', 'admin/idps'), api('GET', 'admin/groups'), api('GET', 'admin/scim'), historyList('logins', 'username or address', [['success', 'Success'], ['failed', 'Failed']], rows =>
      table(['Username', 'Address', 'Result', 'When'], rows.map(x => [x.username, x.ip, x.ok ? 'Success' : 'Failed', new Date(x.at).toLocaleString(undefined, { timeZone: timeZone() })]), 'No sign-ins found.'))]), p = d.policy, gname = id => groups.find(g => g.uuid === id)?.name || id;
    const roles = await api('GET', 'admin/two-step');
    const checks = ['user', 'designer', 'admin'].map(role => input(role, { type: 'checkbox', checked: roles.includes(role) }));
    const newToken = () => { const n = input('', { placeholder: 'Entra ID' }); dialog('New provisioning token', [field('Name', n, 'What will use it'), h('p', { class: 'muted' }, 'The token is shown once. Anyone who has it can create accounts, turn them off and change group membership.')], [['Cancel', () => {}], ['Create', async () => { const r = await api('POST', 'admin/scim', { name: n.value }); dialog('Provisioning token', [h('p', {}, 'Give your identity provider this address and token. Copy the token now: it won’t be shown again.'), field('Tenant URL', h('p', { class: 'out code' }, sc.url)), field('Token', h('p', { class: 'out code', style: { wordBreak: 'break-all' } }, r.token))], [['Done', () => reload()]]); }, 'primary']]); };
    const scim = h('section', { class: 'block' }, h('div', { class: 'row' }, h('h2', { class: 'grow' }, 'Provisioning'), btn('New token', newToken)),
      h('p', { class: 'muted' }, 'Identity providers such as Entra ID and Okta can create accounts, turn off people who leave, and keep group membership in step, using SCIM at ', h('code', {}, sc.url), '. Accounts they make are users; roles come from single sign-on or this console. The last administrator is never turned off.'),
      sc.tokens.length ? table(['Token', 'Made', 'Last used', ''], sc.tokens.map(t => [t.name, `${new Date(t.at).toLocaleString(undefined, { timeZone: timeZone() })} by ${t.by}`, t.usedAt ? new Date(t.usedAt).toLocaleString(undefined, { timeZone: timeZone() }) : 'Never', btn('Revoke', async () => { if (await confirmBox(`Revoke ${t.name}?`, 'Provisioning with it stops at once.', 'Revoke')) { await api('DELETE', 'admin/scim/' + enc(t.id)); reload(); } })])) : h('p', { class: 'muted' }, 'No tokens.'));
    const kinds = { oidc: 'OpenID Connect', saml: 'SAML', ldap: 'LDAP directory' };
    const edit = (x, kind = x.kind) => {
      const c = x?.config || {}, f = {}, t = (k, label, hint, dflt = '', p = {}) => { f[k] = input(c[k] ?? dflt, p); return field(label, f[k], hint); }, on = (k, label, dflt) => { f[k] = h('input', { type: 'checkbox', checked: c[k] ?? dflt }); return h('label', { class: 'check' }, f[k], ' ', label); };
      const name = input(x?.name || ''), secret = input('', { type: 'password', autocomplete: 'new-password', placeholder: x?.hasSecret ? 'Unchanged' : '' }), enabled = h('input', { type: 'checkbox', checked: x ? x.enabled : true });
      const auth = select([['', 'None: anyone it vouches for, who has no other'], ...groups.map(g => [g.uuid, g.name])], c.authGroup || '');
      const roles = k => { f[k] = input((c[k] || []).join(', ')); f[k].dataset.list = 1; return f[k]; };
      const managed = h('div', { class: 'checks' }, groups.map(g => h('label', { class: 'check' }, h('input', { type: 'checkbox', value: g.uuid, checked: (c.managedGroups || []).includes(g.uuid) }), ' ', g.name)));
      const privateKey = h('textarea', { rows: 5, placeholder: x?.hasSecret && c.clientAuth === 'private_key_jwt' ? 'Unchanged' : '-----BEGIN PRIVATE KEY-----' }); let secretBox, keyBox;
      const body = kind === 'oidc' ? [
        h('p', { class: 'muted' }, 'Register Papillon with your provider as a web application, with this redirect address:'), h('p', { class: 'out code' }, d.callback),
        t('issuer', 'Issuer', 'Its discovery document is read from here, plus /.well-known/openid-configuration', '', { placeholder: 'https://login.example.com/realms/staff' }), t('clientId', 'Client ID'),
        field('Client authentication', f.clientAuth = select([['client_secret', 'Client secret'], ['private_key_jwt', 'Private key (private_key_jwt)']], c.clientAuth || 'client_secret', { onchange: e => { secretBox.hidden = e.target.value !== 'client_secret'; keyBox.hidden = !secretBox.hidden; } }), 'A private key means no shared secret: register the public key with the provider'),
        secretBox = field('Client secret', secret, 'Stored encrypted. Leave empty for a public client'),
        keyBox = field('Private key (PEM)', privateKey, h('span', {}, 'RSA or EC P-256. Stored encrypted. ', x?.id && c.clientAuth === 'private_key_jwt' ? ['The provider can fetch the public key from ', h('code', {}, location.origin + '/papillon/suite/auth/oidc/' + enc(x.id) + '/jwks')] : 'After saving, the provider can fetch the public key from this provider’s jwks address.')),
        t('scopes', 'Scopes', 'Must start with openid', 'openid profile email'),
        h('div', { class: 'two' }, t('acrValues', 'Ask for authentication context', 'Sent as acr_values, such as a smart card policy. Optional'), t('requiredAuth', 'Require sign-in methods', 'Comma-separated. The ID token’s acr must be one, or its amr must list one, such as hwk or sc. Optional')), t('usernameClaim', 'Username claim', 'Matched to Papillon usernames. preferred_username, email or upn are common', 'preferred_username'),
        h('div', { class: 'two' }, t('firstNameClaim', 'First name claim', '', 'given_name'), t('lastNameClaim', 'Last name claim', '', 'family_name')), t('emailClaim', 'Email claim', '', 'email'), t('groupsClaim', 'Groups claim', 'A list of group names. Leave empty to manage groups by hand'),
        h('fieldset', {}, h('legend', {}, 'Services with access tokens'), h('p', { class: 'muted small' }, 'Services can call Papillon’s APIs with an access token from this provider, such as one from the client credentials grant, instead of an API key. Only accounts in the group below can.'),
          h('div', { class: 'two' }, t('apiAudience', 'API audience', 'The aud the provider puts in those tokens. Not the client ID'), t('apiUserClaim', 'Account claim', 'Names the Papillon account', 'sub')),
          field('Accounts that may use tokens', f.apiGroup = select([['', 'None: no access tokens'], ...groups.map(g => [g.uuid, g.name])], c.apiGroup || ''))),
        on('useUserInfo', 'Also read the user info endpoint', false), on('endSession', 'Sign out at the provider too, when it offers that. Register ' + d.signOutTo + ' as a sign-out address', true)]
      : kind === 'saml' ? [
        h('a', { href: '/papillon/suite/auth/saml/metadata' + (x ? '?provider=' + enc(x.id) : ''), target: '_blank' }, 'Service provider metadata'),
        t('issuer', 'Identity provider entity ID'), t('url', 'Sign-in URL (HTTP Redirect)'),
        field('Signing certificate (PEM)', f.certificate = h('textarea', { rows: 5, value: c.certificate || '' })),
        field('Optional SP certificate (PEM)', f.spCertificate = h('textarea', { rows: 5, value: c.spCertificate || '' }), 'Signs requests and enables encrypted assertions. Save before importing metadata.'),
        field('SP private key (PEM)', privateKey, 'Stored encrypted. Leave blank to keep the saved key.'),
        on('requireEncryption', 'Refuse assertions that aren’t encrypted (needs the SP certificate)', false),
        t('usernameAttribute', 'Username attribute', 'Leave empty to use NameID'),
        h('div', { class: 'two' }, t('firstNameAttribute', 'First name attribute', '', 'givenName'), t('lastNameAttribute', 'Last name attribute', '', 'sn')),
        t('emailAttribute', 'Email attribute', '', 'mail'), t('groupsAttribute', 'Groups attribute', 'One value per group')]
      : [t('url', 'Address', 'ldaps:// is encrypted. ldap:// needs StartTLS, except on this machine', '', { placeholder: 'ldaps://ldap.example.com' }), on('startTls', 'Use StartTLS', false),
        t('bindDn', 'Papillon’s own account', 'Used to look people up. Leave empty if the directory allows anonymous searches', '', { placeholder: 'cn=papillon,ou=services,dc=example,dc=com' }), field('Its password', secret, 'Stored encrypted'),
        t('baseDn', 'Where people are', '', '', { placeholder: 'ou=people,dc=example,dc=com' }), t('filter', 'Filter', 'Active Directory: (sAMAccountName={username})', '(uid={username})'),
        h('div', { class: 'two' }, t('usernameAttribute', 'Username attribute', '', 'uid'), t('emailAttribute', 'Email attribute', '', 'mail')), h('div', { class: 'two' }, t('firstNameAttribute', 'First name attribute', '', 'givenName'), t('lastNameAttribute', 'Last name attribute', '', 'sn')),
        t('groupsAttribute', 'Groups attribute', 'Usually memberOf. Each group’s first part, such as its cn, is matched to Papillon group names')];
      if (kind === 'oidc') { secretBox.hidden = f.clientAuth.value !== 'client_secret'; keyBox.hidden = !secretBox.hidden; }
      dialog(x ? 'Edit ' + x.name : 'Add ' + kinds[kind], [field('Name', name, 'People see “Sign in with” this name'), ...body,
        field('Authentication group', auth, 'Its members sign in only through this provider. Keep one administrator outside every authentication group'),
        on('createUsers', 'Create an account the first time someone signs in. They need a username, first name, last name and email', false),
        h('fieldset', {}, h('legend', {}, 'Roles from its groups'), h('p', { class: 'muted small' }, 'Provider group names, separated by commas, as the groups ' + (kind === 'oidc' ? 'claim' : 'attribute') + ' gives them. Each sign-in sets the role. Leave both empty to set roles by hand. The last administrator is never demoted.'), h('div', { class: 'two' }, field('Administrators', roles('adminGroups')), field('Designers', roles('designerGroups')))),
        h('fieldset', {}, h('legend', {}, 'Groups it manages'), h('p', { class: 'muted small' }, 'Each sign-in adds or removes these groups to match what the provider says. Other groups are left alone.'), managed),
        h('label', { class: 'check' }, enabled, ' Turned on')],
      [['Cancel', () => {}], ['Save', async () => {
        const config = Object.fromEntries(Object.entries(f).map(([k, e]) => [k, e.type === 'checkbox' ? e.checked : e.dataset.list ? e.value.split(',').map(s => s.trim()).filter(Boolean) : e.value.trim()]));
        config.authGroup = auth.value; config.managedGroups = [...managed.querySelectorAll('input:checked')].map(e => e.value);
        await api(x ? 'PUT' : 'POST', 'admin/idps' + (x ? '/' + enc(x.id) : ''), { kind, name: name.value, enabled: enabled.checked, config, secret: kind === 'saml' || (kind === 'oidc' && config.clientAuth === 'private_key_jwt') ? privateKey.value : secret.value }); reload();
      }, 'primary']], 'mid');
    };
    const test = x => { const u = input(), pw = input('', { type: 'password', autocomplete: 'off' }), out = h('p', { class: 'out', role: 'status' }); dialog('Test ' + x.name, [x.kind === 'ldap' && [field('Username to look up', u), field('Their password', pw, 'Optional. Checks it without signing in')], out], [['Close', () => {}], ['Test', async () => { out.textContent = 'Testing…'; try { out.textContent = (await api('POST', `admin/idps/${enc(x.id)}/test`, { username: u.value, password: pw.value })).message; } catch (e) { out.textContent = e.message; } return false; }, 'primary']]); };
    return [head('Sign-in', 'How people prove who they are. Papillon keeps its own passwords, and can also use OpenID Connect, SAML and LDAP directories.', btn('Add OpenID Connect', () => edit(null, 'oidc'), 'primary'), btn('Add SAML', () => edit(null, 'saml')), btn('Add LDAP directory', () => edit(null, 'ldap'))),
      table(['Identity provider', 'Kind', 'Authentication group', 'Creates accounts', ''], d.providers.map((x, i) => [h('div', {}, h('strong', {}, x.name), !x.enabled && h('span', { class: 'muted' }, ' (off)')), kinds[x.kind], x.config.authGroup ? gname(x.config.authGroup) : h('span', { class: 'muted' }, 'None'), x.config.createUsers ? 'Yes' : 'No',
        x.config.configured ? h('div', { class: 'row' }, h('span', { class: 'muted', title: 'Change it with the sso.oidc settings' }, 'Set in configuration'), btn('Test', () => test(x))) : h('div', { class: 'row' }, btn('Edit', () => edit(x)), btn('Test', () => test(x)), i > 0 && btn('Move up', async () => { await api('POST', `admin/idps/${enc(x.id)}/up`); reload(); }), btn('Delete', async () => { if (await confirmBox(`Delete ${x.name}?`, 'People in its authentication group can’t sign in until another provider or a password is set up for them.', 'Delete')) { await api('DELETE', 'admin/idps/' + enc(x.id)); reload(); } }))]), 'No identity providers. Everyone uses a Papillon password.'),
      h('section', { class: 'block' }, h('h2', {}, 'Sign-ins'), logins),
      scim,
      session.twoStep && h('section', { class: 'block' }, h('h2', {}, 'Require two-step sign-in'), h('p', {}, 'Applies at the next Papillon password sign-in. Single sign-on is unchanged.'),
        h('div', { class: 'row' }, checks.map(x => h('label', {}, x, ' ' + x.value)), btn('Save roles', async () => {
          await api('PUT', 'admin/two-step', checks.filter(x => x.checked).map(x => x.value)); toast('Roles saved');
        }))),
      h('section', { class: 'block' }, h('h2', {}, 'Rules'), kv([['Password form', p.passwords ? 'Shown' : 'Hidden. /suite/?signin=native shows it'], ['Shortest password', `${p.minPassword} characters`], ['Locked after', `${p.maxFailures} failed attempts, for ${p.lockoutMinutes} minutes`], ['Signed out after', `${p.idle} idle minutes (administrators ${p.adminIdle}), and after ${p.hours} hours in any case`]]), h('p', { class: 'muted' }, 'Change these with the login.*, password.* and session.* settings. A directory or provider applies its own password rules to its people.'))];
  },
  async calendar(_, reload, watch) {
    const names = await api('GET', 'admin/calendars');
    const name = new URLSearchParams(location.search).get('name') || 'Default';
    const address = n => '/papillon/suite/admin/calendar?name=' + enc(n);
    const path = 'admin/calendar?name=' + enc(name), cal = await api('GET', path);
    const zone = zonePicker(cal.zone || 'GMT', false);
    const create = () => {
      const title = input('');
      dialog('New calendar', field('Calendar name', title, 'Copies the saved hours, holidays and time zone of ' + name), [
        ['Cancel', () => {}], ['Create', async () => {
          const next = title.value.trim();
          if (!next) throw new Error('Enter a name');
          await stay(api('POST', 'admin/calendar?name=' + enc(next), cal));
          go(address(next));
        }, 'primary']]);
    };
    const remove = async () => {
      if (!await confirmBox('Delete ' + name + '?', 'Expressions using this calendar will fail.')) return;
      await stay(api('DELETE', path));
      setGuard(null); go(address('Default'));
    };
    const days = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
    const checks = days.map((_, i) => h('input', { type: 'checkbox', checked: cal.days.includes(i + 1) }));
    const start = input(cal.start.slice(0, 5)), end = input(cal.end.slice(0, 5));
    const hours = (label, x) => {
      entryControl(x, 'Time');
      return field(label, x);
    };
    const holidays = h('textarea', { rows: 6, placeholder: '2026-12-25', value: cal.holidays.join('\n') });
    watch(() => [zone.value, ...checks.map(c => c.checked), start.value, end.value, holidays.value]);
    const save = async () => {
      const selected = checks.flatMap((c, i) => c.checked ? [i + 1] : []);
      if (!selected.length) return toast('Choose at least one working day', true);
      for (const x of [start, end]) {
        try { if (x.validity.badInput) throw new Error('Enter a time from 00:00 to 23:59.'); x.value = fieldValue('Time', x.value); }
        catch (e) { x.focus(); return toast(e.message, true); }
      }
      if (!start.value || !end.value || start.value >= end.value) {
        (start.value ? end : start).focus();
        return toast('Close after opening on the same day', true);
      }
      const dates = [];
      for (const [i, line] of holidays.value.split('\n').entries()) {
        if (!line.trim()) continue;
        try { dates.push(fieldValue('Date', line)); }
        catch (e) { holidays.focus(); return toast(`Holidays, line ${i + 1}: ${e.message}`, true); }
      }
      await api('PUT', path, { zone: zone.value, days: selected, start: start.value + ':00', end: end.value + ':00', holidays: dates });
      toast('Business calendar saved');
      await reload();
    };
    return [head('Business calendar', 'Use the calendar name as the last argument to functions such as caladdhours.', btn('New calendar', create)),
      h('div', { class: 'row' }, field('Calendar', select(names, name, { onchange: e => { const next = e.target.value; e.target.value = name; go(address(next)); } })), field('Time zone', zone),
        name.toLowerCase() !== 'default' && btn('Delete calendar', remove, 'small danger')),
      h('section', { class: 'block' }, h('h2', {}, 'Working days'),
        h('div', { class: 'row' }, days.map((day, i) => h('label', { class: 'one' }, checks[i], day))),
        h('div', { class: 'row' }, hours('Opening time', start), hours('Closing time', end)),
        field('Holidays', holidays, 'Enter one date per line in YYYY-MM-DD format.'),
        h('div', { class: 'btn-row' }, btn('Cancel', reload), btn('Save calendar', save, 'primary')))];
  },
  async plugins(_, reload) {
    const d = await api('GET', 'admin/plugins'), kinds = { function: 'Function', step: term('smartService') };
    const add = (kind = 'function', name = '') => {
      const k = select([['function', 'Function: runs an expression rule'], ['step', kinds.step + ': runs a process model']], kind), n = input(name), t = h('span');
      const targets = () => fill(t, select(k.value === 'function' ? d.rules.map(r => [r.uuid, r.name]) : d.models.map(m => [m.uuid, m.name]), '', { 'aria-label': 'Stand-in' }));
      k.onchange = targets; targets();
      dialog('Add a stand-in', [h('p', {}, 'Papillon can’t run Java plug-ins directly. A stand-in is something you build here that does the same job, so applications that use the plug-in run unchanged.'),
        field('Plug-in', k), field('Function name or step type', n, 'As the application uses it, for example regexsearch or Acme.SendText'),
        field('Runs', t, k.value === 'function' ? 'The function’s inputs go to the rule’s inputs in order.' : 'The step’s inputs go to process variables with the same names, and its outputs are read from them. The model has to finish without waiting.')],
        [['Add', async () => { const s = t.querySelector('select'); if (!s?.value) { toast('There is nothing to choose. Make the rule or process model first'); return false; } await api('POST', 'admin/plugins', { kind: k.value, name: n.value, target: s.value }); toast('Stand-in added'); reload(); }, 'primary']]);
    };
    const remove = async x => { if (await confirmBox(`Remove the stand-in for ${x.name}?`, 'Applications that use it stop where they call it.', 'Remove')) { await api('DELETE', 'admin/plugins/' + enc(x.name)); reload(); } };
    const catalog = await api('GET', 'studio/plugins');
    const upload = () => {
      const file = h('input', { type: 'file', accept: '.zip' });
      dialog('Upload component', [field('Component ZIP', file), h('p', {}, 'Use a trusted package. The component can read its inputs. Matching rule names will be replaced.')],
        [['Upload', async () => {
          if (!file.files.length) { toast('Choose a ZIP'); return false; }
          const body = new FormData(); body.append('file', file.files[0]);
          await api('POST', 'admin/plugins/components', body); reload();
        }, 'primary']]);
    };
    const uninstall = async name => {
      if (!await confirmBox('Remove ' + name + '?', 'Interfaces using this component will stop working.', 'Remove')) return;
      await api('DELETE', 'admin/plugins/components/' + enc(name)); reload();
    };
    return [head('Plug-ins', `Upload a component or give a Java function or ${kinds.step} a stand-in.`, btn('Upload component', upload, 'primary'), btn('Add stand-in', () => add())),
      h('h2', {}, 'Components'),
      table(['Rule', 'Version', 'Parameters', ''], catalog.components.map(x => [x.name, x.version, Object.keys(x.parameters).join(', '), btn('Remove', () => uninstall(x.name))]), 'No uploaded components.'),
      h('h2', {}, 'Stand-ins'),
      table(['Plug-in', 'Kind', 'Stand-in', 'Added', ''], d.standins.map(x => [h('code', {}, x.name), kinds[x.kind], x.targetName || h('span', { class: 'down' }, 'Missing. Choose another'), `${ago(x.at)} by ${x.by}`, btn('Remove', () => remove(x))]), 'No stand-ins yet.'),
      h('section', { class: 'block' }, h('h2', {}, 'Used by applications here, without a stand-in'),
        d.needed.length ? table(['Plug-in', 'Kind', 'Used by', ''], d.needed.map(x => [h('code', {}, x.name), kinds[x.kind], x.usedBy.slice(0, 3).join(', ') + (x.usedBy.length > 3 ? ` and ${x.usedBy.length - 3} more` : ''), btn('Add stand-in', () => add(x.kind, x.name))]))
          : h('p', { class: 'muted' }, 'Nothing. Every plug-in that applications here use has a stand-in, or none is used.'))];
  },
  async keys(_, reload) {
    const l = await api('GET', 'admin/keys');
    return [head('API keys', 'For deployment pipelines and Web API callers. A key can do whatever its user can. Deployments need an administrator.', btn('New key', () => { const n = input(), u = input(), days = input('', { type: 'number', min: 1, max: 36500 }); dialog('New API key', [field('Name', n, 'What will use it'), field('Acts as user', u), field('Expires after (days)', days, 'Leave empty for no expiry')], [['Create', async () => { if (!days.reportValidity()) return false; const r = await api('POST', 'admin/keys', { name: n.value, username: u.value, days: days.value ? days.valueAsNumber : null }); secret('API key', 'Copy it now. It isn’t shown again.', r.key); reload(); }, 'primary']]); }, 'primary')), table(['Name', 'User', 'Created', 'Last used', 'Expires', ''], l.map(k => [k.name, k.username, ago(k.createdAt), ago(k.lastUsed), k.expires ? new Date(k.expires).toLocaleString(undefined, { timeZone: timeZone() }) : 'Never', btn('Revoke', async () => { if (await confirmBox(`Revoke ${k.name}?`, 'Anything using this key stops working at once.', 'Revoke')) { await api('DELETE', 'admin/keys/' + k.id); reload(); } }, 'small danger')]), 'No keys yet.')];
  },
  async processes(id, reload) {
    if (id) { const d = await api('GET', 'admin/processes/' + id); return [head(d.name, `Process ${id}, ${processStatus(d)}`, pauseButton({ ...d, id }, reload), repairButton({ ...d, id }, reload)), d.status === 'active' && d.state.quick?.length && await quickTasks(id), h('h2', {}, 'Steps so far'), processSteps(d), h('section', { class: 'block' }, h('h2', {}, 'Variables'), processVariables(d))]; }
    return [head('Processes'), await historyList('processes', 'process, ID, model or initiator',
      [['active', 'Active'], ['held', 'Paused'], ['paused', 'Stopped on an error'], ['completed', 'Completed'], ['cancelled', 'Cancelled']], (l, reload) => {
      const go = (p, a) => async () => { if (a === 'cancel' && !await confirmBox(`Cancel ${p.name}?`, 'Its tasks close too. This can’t be undone.', 'Cancel process')) return; await api('POST', `admin/processes/${p.id}/${a}`); reload(); };
      return table(['Process', 'Status', 'Started', ''], l.map(p => [h('div', {}, link('/papillon/suite/admin/processes/' + p.id, p.name), h('div', { class: 'muted' }, p.model ? p.model + ' · v' + p.version : 'Deleted model')), h('div', {}, h('span', { class: { paused: 'down', completed: 'up' }[p.status] || '' }, processStatus(p)), (p.tokens || []).filter(t => t.state === 'error').map(t => problemDetails(t.message))), `${ago(p.startedAt)} by ${p.initiator}`, h('div', { class: 'row' }, pauseButton(p, reload), repairButton(p, reload), upgradeButton(p, reload), !p.held && p.status === 'paused' && btn('Try again', go(p, 'retry'), 'small'), ['active', 'paused'].includes(p.status) && btn('Cancel', go(p, 'cancel'), 'small danger'))]), 'No processes found.');
    })];
  },
  async jobs() {
    return [head('Background jobs', 'Timers and emails waiting for an engine node. A failing job is tried five times, then kept here. Email is tried for three days while the mail server is away.'),
      await historyList('jobs', 'job, ID or error', [['waiting', 'Waiting'], ['failed', 'Gave up']], (l, reload) => [
        l.some(j => !j.runAt) && btn('Run all that gave up', async () => { await api('POST', 'admin/jobs/retry'); reload(); }),
        table(['Job', 'Runs', 'Tries', 'Last error', ''], l.map(j => [j.kind, j.runAt ? new Date(j.runAt).toLocaleString(undefined, { timeZone: timeZone() }) : h('span', { class: 'down' }, 'Gave up'), String(j.attempts), problemDetails(j.error) || '–', j.error && btn('Run now', async () => { await api('POST', `admin/jobs/${j.id}/retry`); reload(); }, 'small')]), 'No jobs found.')])];
  },
  async deployments() {
    return [head('Deployments'), await historyList('deployments', 'name, type, ID or user',
      ['PENDING_REVIEW', 'IN_PROGRESS', 'COMPLETED', 'COMPLETED_WITH_IMPORT_ERRORS', 'REJECTED', 'FAILED'].map(k => [k, k.replace(/_/g, ' ').toLowerCase()]), (l, reload) => {
      return table(['Name', 'Type', 'Result', 'When', ''], l.map(d => [d.name, d.kind, h('span', { class: d.status === 'COMPLETED' ? 'up' : d.status === 'IN_PROGRESS' ? '' : 'down' }, d.status.replace(/_/g, ' ').toLowerCase()), `${ago(d.at)} by ${d.by}`, h('div', { class: 'row' }, d.status === 'PENDING_REVIEW' && d.by !== session.user.username && [
      btn('Approve', () => review(d, 'approve'), 'small primary'), btn('Reject', () => review(d, 'reject'), 'small')],
      btn('Log', async () => { const x = await stay(api('GET', 'studio/deployment/' + d.id)); dialog(d.name, h('pre', { class: 'log' }, x.log || 'Empty'), [], 'big'); }, 'small'))]), 'No deployments found.');
      // Another administrator approves or rejects a package that came in through the deployment API
      async function review(d, verdict) {
        const note = h('textarea', { rows: 3 });
        const deployment = verdict === 'approve' && await stay(api('GET', 'studio/deployment/' + enc(d.id)));
        dialog((verdict === 'approve' ? 'Approve ' : 'Reject ') + d.name, [h('p', {}, verdict === 'approve' ? 'The package is imported now, as ' + d.by + ' sent it. Compare it first if you haven’t.' : 'The package isn’t imported. The sender sees it as rejected.'), deployment?.summary?.settingChangesError && h('p', { class: 'notice' }, 'The admin console settings in this package can’t be shown: ', deployment.summary.settingChangesError), settingReview(deployment?.summary?.settingChanges), field('Note for the audit log', note)], [['Cancel', () => {}], [verdict === 'approve' ? 'Approve and deploy' : 'Reject', async () => { await api('POST', `admin/deployments/${enc(d.id)}/${verdict}`, { note: note.value, settings: deployment?.summary?.settingsSeen }); toast(verdict === 'approve' ? 'Deploying' : 'Rejected'); reload(); }, 'primary']], 'big');
      }
    })];
  },
  async mailboxes(_, reload) {
    const { mailboxes, models, unavailable } = await api('GET', 'admin/mailboxes');
    if (unavailable) return [head('Incoming mail', 'Install Papillon on a server to poll IMAP mailboxes.')];
    const edit = m => {
      const host = input(m?.host, { readonly: !!m }), port = input(m?.port ?? 993, { type: 'number', readonly: !!m });
      const tls = select([['tls', 'TLS'], ['local', 'Plain IMAP on loopback only']], m?.tls === false ? 'local' : 'tls', { disabled: !!m });
      const login = input(m?.username, { readonly: !!m }), password = input('', { type: 'password', autocomplete: 'new-password' });
      const model = select([['', 'Choose a model'], ...models.map(x => [x.id, x.name])], m?.model);
      const verifier = input(m?.authservId), senders = h('textarea', { rows: 3, value: m?.senders ?? '' }), run = input(m?.runAs), enabled = h('input', { type: 'checkbox', checked: m?.enabled ?? true });
      dialog(m ? 'Change mailbox' : 'New mailbox', [
        field('IMAP server', host), field('Port', port), field('Connection', tls), field('Mailbox username', login),
        field('Password', password, m && 'Leave empty to keep the current password.'),
        field('Process model', model, `Set up four parameters in ${term('designer')}. Use Text for sender, subject and body, and a list of Document for attachments.`),
        field('Trusted mail server ID', verifier, 'Leave blank to ignore Authentication-Results. Only trust a gateway that removes forged headers. Add authenticationResults (Any Type) to receive the checks.'),
        field('Allowed senders', senders, 'Addresses or domains, one per line. Leave empty to take mail from anyone. Without a trusted mail server ID anyone can write an allowed From address. With one, DMARC vouches for the domain, not the person.'),
        field('Run as', run, 'Use a dedicated Papillon username with access to the model. Anyone who can email this address can trigger it.'),
        h('label', { class: 'one' }, enabled, 'Poll INBOX, including existing messages')
      ], [['Cancel', () => {}], ['Save', async () => {
        await api(m ? 'PUT' : 'POST', 'admin/mailboxes' + (m ? '/' + enc(m.id) : ''), {
          host: host.value, port: +port.value, tls: tls.value === 'tls', username: login.value, password: password.value,
          model: model.value, authservId: verifier.value, senders: senders.value, runAs: run.value, enabled: enabled.checked
        });
        reload();
      }, 'primary']]);
    };
    return [head('Incoming mail', 'Each message starts a process. Messages stay in INBOX with their read status unchanged.',
      btn('Refresh', reload), btn('New mailbox', () => edit(), 'primary')),
    table(['Mailbox', 'Process model', 'Run as', 'Last check', 'Status', ''], mailboxes.map(m => [
      m.username + ' on ' + m.host, models.find(x => x.id === m.model)?.name || m.model, m.runAs, ago(m.checked),
      !m.enabled ? 'Off' : m.error ? problemDetails(m.error, 'Polling failed') : m.checked ? 'Polling' : 'Waiting',
      h('div', { class: 'row' }, btn('Change', () => edit(m), 'small'), btn('Delete', async () => {
        if (!await confirmBox('Delete mailbox?', 'Processes and mail stay in place. Adding the mailbox again will process everything still in INBOX.', 'Delete')) return;
        await api('DELETE', 'admin/mailboxes/' + enc(m.id)); reload();
      }, 'small'))
    ]), 'No mailboxes.')];
  },
  async outbox() {
    return [head('Email', 'Everything apps sent. Without a mail server (smtp.host), messages are held here. Once there is one, send the held ones from here.'),
      await historyList('outbox', 'recipient, subject, message or error', [['held', 'Held'], ['queued', 'Queued'], ['sent', 'Sent'], ['failed', 'Failed']], (l, reload, { setup }) => {
        // Held mail can be old. Nothing leaves until someone here says so
        const send = async id => { const { queued } = await api('POST', 'admin/outbox/send', id ? { id } : {}); toast(`${queued} on the way`); reload(); };
        return [setup && h('p', { class: 'notice' }, setup), !setup && l.some(m => m.status === 'held') && btn('Send all held', () => dialog('Send all held email?', h('p', {}, 'Every held message goes out now, including old ones not listed here.'), [['Cancel', () => {}], ['Send', () => send()]])),
          table(['To', 'Subject', 'Status', 'When', ''], l.map(m => [m.to, m.subject, [m.status,
            m.jobError && h('div', { class: 'down' }, m.jobError),
            m.jobError && h('div', {}, m.retryAt ? 'Next attempt: ' + new Date(m.retryAt).toLocaleString(undefined, { timeZone: timeZone(), timeZoneName: 'short' }) : 'Retries stopped. See Background jobs.'),
            problemDetails(m.error, 'Delivery details')], ago(m.at), h('div', { class: 'row' }, btn('Read', () => dialog(m.subject || 'Message', h('p', { class: 'pre' }, m.body)), 'small'), !setup && m.status === 'held' && btn('Send', () => send(m.id), 'small'))]), 'No messages found.')];
      })];
  },
  async files(_, reload) {
    const box = h('div', {}), scan = btn('Look for unused files', () => look(), 'primary');
    const look = async () => {
      if (box.contains(document.activeElement)) scan.focus();
      fill(box, h('p', { class: 'muted', role: 'status' }, 'Looking through the database…'));
      let d; try { d = await api('GET', 'admin/unused-files'); } catch (e) { fill(box, h('p', { class: 'down', role: 'alert' }, e.message)); return; }
      const checks = d.files.map(f => h('input', { type: 'checkbox', value: f.id, 'aria-label': 'Choose ' + f.name }));
      const chosen = () => checks.filter(c => c.checked).map(c => c.value);
      const remove = async () => {
        const ids = chosen(); if (!ids.length) { toast('Choose the files to delete', true); return; }
        if (!await confirmBox(`Delete ${ids.length} ${ids.length === 1 ? 'file' : 'files'}?`, 'Another system or an outside database could still refer to them. This can’t be undone.', 'Delete')) return;
        const r = await api('POST', 'admin/unused-files/delete', { ids });
        toast(`${r.deleted} deleted` + (r.kept ? `, ${r.kept} kept because something uses them now or they’re gone already` : '')); await look();
      };
      const all = h('input', { type: 'checkbox', 'aria-label': 'Choose all', onchange: () => checks.forEach(c => { c.checked = all.checked; }) });
      for (const check of checks) check.onchange = () => {
        const count = chosen().length;
        all.checked = count === checks.length;
        all.indeterminate = count > 0 && !all.checked;
      };
      fill(box, d.files.length ? h('div', { class: 'row' }, h('p', { class: 'grow', role: 'status' }, `${d.count.toLocaleString()} ${d.count === 1 ? 'file' : 'files'}, ${bytes(d.size)} in total.` + (d.count > d.files.length ? ` The oldest ${d.files.length} are shown.` : '')), h('label', { class: 'check' }, all, ' Choose all'), btn('Delete chosen', remove, 'danger')) : null,
        table([h('span', { class: 'sr' }, 'Select'), 'File', 'Size', 'Uploaded'], d.files.map((f, i) => [checks[i], h('a', { href: '/papillon/suite/api/documents/' + enc(f.id), download: '' }, f.name), bytes(f.size), `${ago(f.at)} by ${f.by}`]), 'No unused files.'));
    };
    return [head('Unused files', 'Files older than a week that are in no folder and that nothing in this database mentions, such as uploads on forms nobody submitted. Outside databases aren’t searched.', scan), box];
  },
  async audit() {
    return [head('Design changes', 'Changes to objects, accounts and settings. See Sign-in for sign-ins.'),
      await historyList('audit', 'user, action, object or detail', null, l =>
        table(['When', 'User', 'Action', 'Object', 'Detail'], l.map(a => [new Date(a.at).toLocaleString(undefined, { timeZone: timeZone() }), a.user, a.action, a.name ? link('/papillon/suite/design/object/' + enc(a.target), a.name) : a.target, a.detail]), 'No changes found.'))];
  },
  async logs(f = 'server.log', reload) { const l = await api('GET', 'admin/logs/' + f); return [head('Logs', 'The last 500 lines from the node that answered. Each node keeps its own files.', select([['server.log', 'Server'], ['audit.csv', 'Audit'], ['deployments.csv', 'Deployments']], f, { 'aria-label': 'Log', onchange: e => { history.replaceState({}, '', '/papillon/suite/admin/logs/' + e.target.value); reload(); } }), btn('Refresh', reload)), h('pre', { class: 'log', tabindex: 0 }, l.join('\n') || 'No entries in this log.')]; },
  async settings(_, reload) {
    const rows = await api('GET', 'admin/settings');
    setTerminology(rows.find(s => s.name === 'ui.terminology')?.value);
    const warnings = s => (s.overrides || []).map(x => h('div', { class: 'notice' },
      'Fixed on node ', h('code', {}, x.node), x.source === 'env' ? ' by its environment.' : ' by its config file.'));
    const edit = s => {
      const current = s.saved ?? s.default, control = s.name === 'ui.terminology' ? select(['papillon', 'industry'], current) : ['tasks.email', 'deploy.review', 'records.designers-use-existing-tables'].includes(s.name) ? select(['true', 'false'], current) : s.name === 'login.notice' ? h('textarea', { rows: 12, style: { width: '100%' } }, current) : s.name.startsWith('login.') || s.name === 'marking.text' || s.name === 'process.alerts' ? input(current) : s.name.startsWith('marking.') ? input(current, { type: 'color' }) : input(current, { type: 'number', min: 1 });
      const save = async reset => {
        await api(reset ? 'DELETE' : 'PUT', 'admin/settings/' + enc(s.name), reset ? undefined : { value: control.value });
        toast(reset ? 'Database setting removed' : 'Setting saved'); reload();
      };
      dialog('Change ' + s.name, [
        field('Database value', control, s.help), h('p', {}, 'Default value is ', h('code', {}, s.default), '.'),
        ...warnings(s)
      ], [['Cancel', () => {}], ...(s.saved == null ? [] : [['Restore default', () => save(true)]]), ['Save', () => save(false), 'primary']]);
    };
    return [head('Settings', 'Changes apply immediately except on nodes with a fixed value. Restart a node after changing its files or environment.'),
      table(['Setting', 'Value on this node', 'Source', 'Meaning', ''], rows.map(s => [
        h('code', {}, s.name), h('code', {}, s.value || '(empty)'), s.source, h('div', {}, s.help, warnings(s)), s.editable && btn('Change', () => edit(s), 'small')
      ]), 'No settings', true)];
  },
};
