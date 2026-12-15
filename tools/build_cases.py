#!/usr/bin/env python3
"""Build Case Management on a fresh Papillon server. Same environment as build_sample.py."""
import json, os, sys, urllib.request

URL = os.environ.get('PAPILLON_URL', 'http://localhost:8080')
KEY = os.environ['PAPILLON_API_KEY']

def call(method, path, **body):
    req = urllib.request.Request(f'{URL}/suite/api/studio/{path}', method=method,
        headers={'appian-api-key': KEY, 'content-type': 'application/json'},
        data=json.dumps(body).encode() if body else None)
    with urllib.request.urlopen(req, timeout=30) as response:
        return response.read() if path.startswith('export/') else json.load(response)

def make(kind, name, **options):
    return call('POST', 'objects', kind=kind, name=name, app=APP, **options)['uuid']

def update(uid, **options):
    version = call('GET', f'objects/{uid}')['version']
    call('PUT', f'objects/{uid}', version=version, **options)

APP = ''
APP = make('application', 'Case Management')
designers = dict(groups=['SYSTEM_GROUP_ROLE_DESIGNERS'])
update(APP, roles=dict(administrators=designers))

for group in ('CM Facilities', 'CM IT Managers', 'CM Maintenance', 'CM IT Support'):
    make('group', group)

def record(name, plural, table, fields, links=(), **constraints):
    columns = [dict(name='id', label='ID', type='Integer', key=True)]
    columns.extend(dict(name=n, label=l, type=t) for n, l, t in fields)
    uid = make('recordType', 'CM ' + name, plural=plural, table='cm_' + table, fields=columns)
    ids = {f['name']: f['uuid'] for f in call('GET', f'objects/{uid}')['data']['fields']}
    relationships = [dict(name=n, target=target, type='MANY_TO_ONE', **{'from': ids[n + 'Id']}, to=key)
                     for n, (target, key) in links]
    constraints['foreignKeys'] = [n for n, _ in links]
    update(uid, lists=dict(relationships=relationships, constraints=constraints))
    if any(t == 'Group' for _, _, t in fields):
        columns = []
        for n, label, t in fields:
            ref = f"'recordType!CM {name}.fields.{n}'"
            value = f'fv!row[{ref}]'
            if t == 'Group': value = f'group({value}, "groupName")'
            columns.append(f'a!gridColumn(label: "{label}", sortField: {ref}, value: {value})')
        grid = 'a!gridField(columns: {' + ', '.join(columns) + '})'
        update(uid, change=dict(fields=dict(listViewTemplateExpr=grid)))
    update(uid, roles=dict(record_type_administrator=designers))
    return uid, ids['id']

category = record('Category', 'Categories', 'category', [
    ('name', 'Name', 'Text'), ('managerGroup', 'Manager group', 'Group')], required=['managerGroup'])
case_type = record('Case Type', 'Case Types', 'case_type', [
    ('name', 'Name', 'Text'), ('categoryId', 'Category ID', 'Integer'),
    ('defaultTeam', 'Default team', 'Group'), ('businessDays', 'Business days', 'Boolean'),
    ('workflowId', 'Published workflow ID', 'Integer')], [('category', category)], required=['categoryId', 'defaultTeam'])
field = record('Field', 'Fields', 'field', [
    ('label', 'Label', 'Text'), ('scope', 'Scope', 'Text'), ('categoryId', 'Category ID', 'Integer'),
    ('caseTypeId', 'Case type ID', 'Integer'), ('dataType', 'Data type', 'Text'),
    ('required', 'Required', 'Boolean'), ('choices', 'Choices', 'Text'), ('position', 'Order', 'Integer')],
    [('category', category), ('caseType', case_type)], required=['scope'],
    discriminator=dict(field='scope', targets={'All': None, 'Category': 'categoryId', 'Type': 'caseTypeId'}))

site = make('site', 'Case Management', url='cases')
update(site, lists=dict(pages=[dict(name=name, url=url, target=target, targetType='recordType', visible='')
    for name, url, (target, _) in [('Categories', 'categories', category), ('Case Types', 'types', case_type), ('Fields', 'fields', field)]]))
update(site, roles=dict(site_administrator=designers))
with open(sys.argv[1], 'xb') as out:
    out.write(call('GET', f'export/{APP}'))
