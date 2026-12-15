-- Run once after importing case-management.zip into an empty environment.
begin;
set local search_path to appdata;
-- Group fields store object UUIDs, not display names.
with groups as (select name, uuid from public.pp_object where kind='group' and not deleted)
insert into cm_category(name, managergroup) values
    ('Buildings', (select uuid from groups where name='CM Facilities')),
    ('Technology', (select uuid from groups where name='CM IT Managers'));
with groups as (select name, uuid from public.pp_object where kind='group' and not deleted)
insert into cm_case_type(name, categoryid, defaultteam, businessdays) values
    ('Repair', (select id from cm_category where name='Buildings'), (select uuid from groups where name='CM Maintenance'), false),
    ('Room booking', (select id from cm_category where name='Buildings'), (select uuid from groups where name='CM Facilities'), true),
    ('Account access', (select id from cm_category where name='Technology'), (select uuid from groups where name='CM IT Support'), true);
insert into cm_field(label, scope, categoryid, casetypeid, datatype, required, position) values
    ('Contact number', 'All', null, null, 'Text', false, 10),
    ('Building', 'Category', (select id from cm_category where name = 'Buildings'), null, 'Text', true, 20),
    ('Fault', 'Type', null, (select id from cm_case_type where name = 'Repair'), 'Text', true, 30);
commit;
