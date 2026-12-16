-- Sample setup for Case Management. Run once after importing case-management.zip into an empty environment.
-- Managers change all of this in the Case Control Panel site; this only gives them something to start from.
begin;
set local search_path to appdata;
-- Group fields store object UUIDs, not display names.
create temporary table cm_groups on commit drop as select name, uuid from public.pp_object where kind='group' and not deleted and name like 'CM %';
insert into cm_category(name, managergroup, description) values
    ('Buildings', (select uuid from cm_groups where name='CM Facilities'), 'Repairs and rooms'),
    ('Technology', (select uuid from cm_groups where name='CM IT Managers'), 'Accounts and devices');
insert into cm_case_type(name, categoryid, prefix, defaultteam, businessdays, active, description) values
    ('Repair', (select id from cm_category where name='Buildings'), 'REP', (select uuid from cm_groups where name='CM Maintenance'), false, true, 'Something in a building is broken'),
    ('Room booking', (select id from cm_category where name='Buildings'), 'ROOM', (select uuid from cm_groups where name='CM Front Desk'), true, true, 'Book a room for an event'),
    ('Account access', (select id from cm_category where name='Technology'), 'ACC', (select uuid from cm_groups where name='CM IT Support'), true, true, 'Access to a system');
-- People without an account can report a repair on the public request portal
update cm_case_type set public=true where name='Repair';
insert into cm_field(label, scope, categoryid, casetypeid, datatype, required, choices, position) values
    ('Contact number', 'All', null, null, 'Text', false, null, 10),
    ('Building', 'Category', (select id from cm_category where name='Buildings'), null, 'Choice', true, 'North Hall|South Hall|Library', 20),
    ('Fault', 'Type', null, (select id from cm_case_type where name='Repair'), 'Long text', true, null, 30),
    ('Date', 'Type', null, (select id from cm_case_type where name='Room booking'), 'Date', true, null, 30),
    ('People', 'Type', null, (select id from cm_case_type where name='Room booking'), 'Number', true, null, 40),
    ('System', 'Type', null, (select id from cm_case_type where name='Account access'), 'Choice', true, 'Payroll|Email|Building access', 30);
insert into cm_block(name, categoryid, description) values
    ('Triage', (select id from cm_category where name='Buildings'), 'Check the request makes sense'),
    ('Fix it', (select id from cm_category where name='Buildings'), 'Repair, with a photo to show it'),
    ('Book it', (select id from cm_category where name='Buildings'), 'Reserve the room'),
    ('Tell them', (select id from cm_category where name='Buildings'), 'Let the requester know'),
    ('Grant access', (select id from cm_category where name='Technology'), 'Approve and set up access'),
    ('Tell them', (select id from cm_category where name='Technology'), 'Let the requester know');
insert into cm_step(blockid, position, kind, name, instructions, choices, daysallowed, onlywhen) values
    ((select id from cm_block where name='Triage'), 1, 'Confirm', 'Check the details', 'Call the requester if anything is unclear.', null, 1, null),
    ((select id from cm_block where name='Fix it'), 1, 'Decision', 'Choose who fixes it', null, 'Our team|A contractor', 2, null),
    ((select id from cm_block where name='Fix it'), 2, 'Upload', 'Get a contractor quote', 'Attach the quote.', null, 3, 'Choose who fixes it = A contractor'),
    ((select id from cm_block where name='Fix it'), 3, 'Upload', 'Photo of the repair', 'Attach a photo of the finished work.', null, 5, null),
    ((select id from cm_block where name='Book it'), 1, 'Decision', 'Book the room', null, 'Booked|No room free', 2, null),
    ((select b.id from cm_block b join cm_category c on c.id=b.categoryid where b.name='Tell them' and c.name='Buildings'), 1, 'Email', 'Your request is done', 'We have finished your request. Reply to this email if anything is still wrong.', null, null, null),
    ((select id from cm_block where name='Grant access'), 1, 'Decision', 'Approve access', null, 'Approve|Reject', 2, null),
    ((select id from cm_block where name='Grant access'), 2, 'Confirm', 'Set up the account', 'Create the account and send the details separately.', null, 1, null),
    ((select b.id from cm_block b join cm_category c on c.id=b.categoryid where b.name='Tell them' and c.name='Technology'), 1, 'Email', 'Your access is ready', 'Your access request is complete.', null, null, null);
insert into cm_placement(casetypeid, position, blockid) values
    ((select id from cm_case_type where name='Repair'), 1, (select id from cm_block where name='Triage')),
    ((select id from cm_case_type where name='Repair'), 2, (select id from cm_block where name='Fix it')),
    ((select id from cm_case_type where name='Repair'), 3, (select b.id from cm_block b join cm_category c on c.id=b.categoryid where b.name='Tell them' and c.name='Buildings')),
    ((select id from cm_case_type where name='Room booking'), 1, (select id from cm_block where name='Book it')),
    ((select id from cm_case_type where name='Room booking'), 2, (select b.id from cm_block b join cm_category c on c.id=b.categoryid where b.name='Tell them' and c.name='Buildings')),
    ((select id from cm_case_type where name='Account access'), 1, (select id from cm_block where name='Grant access')),
    ((select id from cm_case_type where name='Account access'), 2, (select b.id from cm_block b join cm_category c on c.id=b.categoryid where b.name='Tell them' and c.name='Technology'));
-- Repairs in North Hall go to the North team; the rest to Maintenance
insert into cm_routing_rule(casetypeid, position, fieldid, operator, value, team) values
    ((select id from cm_case_type where name='Repair'), 1, (select id from cm_field where label='Building'), 'is', 'North Hall', (select uuid from cm_groups where name='CM North Team'));
commit;
