create table if not exists pp_setting (key text primary key, value jsonb not null);
create table if not exists pp_logo (hash text primary key, image bytea not null);
create sequence if not exists pp_rev;
create table if not exists pp_object (
  uuid text primary key, kind text not null, name text not null, description text not null default '', parent text,
  path text not null, xml text not null, data jsonb not null, pkg_version text not null default '',
  version int not null default 1, rev bigint not null default nextval('pp_rev'), deleted boolean not null default false,
  updated_at timestamptz not null default now(), updated_by text not null default 'system');
create index if not exists pp_object_rev on pp_object(rev);
create table if not exists pp_object_version (uuid text not null, version int not null, name text not null, xml text not null, at timestamptz not null default now(), by text not null, primary key (uuid, version));
create table if not exists pp_member (app text not null, uuid text not null, primary key (app, uuid));
-- Saved test values and test cases. Packages carry the cases of exported rules and decisions; a local save (imported=false) wins over later imports
create table if not exists pp_test (uuid text primary key, data jsonb not null);
alter table pp_test add column if not exists imported boolean not null default false;
create table if not exists pp_override (uuid text not null, key text not null, value text, secret bytea, primary key (uuid, key));

create table if not exists pp_user (username text primary key, password text, first_name text not null default '', last_name text not null default '', email text not null default '',
  role text not null default 'user' check (role in ('user','designer','admin')), active boolean not null default true, must_change boolean not null default false, created_at timestamptz not null default now());
create unique index if not exists pp_user_lower on pp_user(lower(username));
create table if not exists pp_grid_filter (
  username text references pp_user on delete cascade, grid text, presets jsonb not null,
  primary key (username, grid));
create table if not exists pp_group_member (grp text not null, member text not null, is_group boolean not null, primary key (grp, member, is_group));
create index if not exists pp_direct_user_groups on pp_group_member(lower(member)) where not is_group;
create index if not exists pp_parent_groups on pp_group_member(member) where is_group;
create table if not exists pp_session (hash text primary key, username text not null references pp_user on delete cascade, csrf text not null, expires timestamptz not null);
alter table pp_session add column if not exists seen timestamptz not null default now();
-- The identity provider a session came from, to sign out there too
alter table pp_session add column if not exists idp text;
alter table pp_session add column if not exists id_token text;
-- Which identity provider made this account, if any
alter table pp_user add column if not exists idp text;
alter table pp_user add column if not exists supervisor text references pp_user(username) on delete set null;
alter table pp_user add column if not exists department text not null default '';
-- A user's effective memberships include both explicit assignments and live profile matches.
create table if not exists pp_group_rules (grp text primary key, rules jsonb not null);
create or replace function pp_rule_groups(text, text, text) returns setof text language sql stable as $$
  select distinct g.grp from pp_group_rules g cross join lateral jsonb_array_elements(g.rules) r
  where lower(r->>'value') = lower(trim(case r->>'field'
    when 'username' then $1 when 'department' then $2 when 'supervisor' then $3 end))
$$;
create or replace view pp_rule_member as
  select m.grp, u.username as member from pp_user u
  cross join lateral pp_rule_groups(u.username, u.department, u.supervisor) m(grp) where u.active;
create or replace view pp_members as
  select grp, member, is_group from pp_group_member
  union select grp, member, false from pp_rule_member;
alter table pp_user add column if not exists locale text not null default '';
-- Identity providers: OpenID Connect, SAML and LDAP. The secret is encrypted with secret.key
create table if not exists pp_idp (id text primary key, kind text not null, name text not null, position int not null default 0, enabled boolean not null default true, config jsonb not null, secret bytea);
do $$ begin
    if not exists (select from pg_constraint where conrelid='pp_idp'::regclass and conname='pp_idp_kind_saml') then
        alter table pp_idp drop constraint if exists pp_idp_kind_check;
        alter table pp_idp add constraint pp_idp_kind_saml check (kind in ('oidc','ldap','saml'));
    end if;
end $$;
-- Sign-ins on their way through an OpenID or SAML provider
create table if not exists pp_auth_state (hash text primary key, idp text not null, verifier text not null, nonce text not null, back text not null, expires timestamptz not null);
create table if not exists pp_login (username text not null, ip text not null, ok boolean not null, at timestamptz not null default now());
create index if not exists pp_login_at on pp_login(at);
alter table pp_login add column if not exists blocked boolean not null default false;
alter table pp_login add column if not exists address_cleared boolean not null default false;
-- Each attempt is recorded as a failure before the password is checked, then marked ok
alter table pp_login add column if not exists id bigserial;
create unique index if not exists pp_login_id on pp_login(id);
-- Count a failure matching both the username and the address only once.
create or replace function pp_login_locks(text, text, int, bigint)
returns table(account boolean, address boolean) language sql stable as $$
  select count(*) filter (where lower(username)=lower($1)) >= $4, count(*) >= $4 * 10
  from pp_login where not ok and not blocked and at > now() - make_interval(mins => $3)
    and (lower(username)=lower($1) or (not address_cleared and ip=$2 and $2 <> ''))
$$;
-- Users has no incoming address for this person. Check each address seen in the lockout window.
create or replace function pp_user_locks(text, int, bigint) returns setof text language sql stable as $$
  select case when l.address then a.ip end from (
    select distinct ip from pp_login where lower(username)=lower($1) and at > now() - make_interval(mins => $2)
  ) a cross join lateral pp_login_locks($1,a.ip,$2,$3) l where l.account or l.address
$$;
create table if not exists pp_api_key (id text primary key, name text not null, hash text not null unique, username text not null references pp_user on delete cascade, created_at timestamptz not null default now(), last_used timestamptz);
alter table pp_api_key add column if not exists expires timestamptz;

create table if not exists pp_document (id text primary key, name text not null, ext text not null default '', size bigint not null, folder text, bytes bytea not null, created_by text not null, created_at timestamptz not null default now());

-- An imported record can store a numeric image reference. Only a typed
-- upload creates a binding, and only for that exact record and field.
create table if not exists pp_record_image (
  number bigserial primary key, document text not null references pp_document(id) on delete cascade,
  rt text not null, field text not null, row_id text not null, unique(rt,field,row_id)
);
create index if not exists pp_record_image_document on pp_record_image(document);

create table if not exists pp_process (id bigserial primary key, model text not null, model_version int not null, name text not null, status text not null, pvs jsonb not null, state jsonb not null,
  initiator text not null, parent bigint, parent_token bigint, started_at timestamptz not null default now(), ended_at timestamptz);
create index if not exists pp_waiting_children on pp_process(parent) where status in ('active','paused');
create index if not exists pp_process_status on pp_process(status);
create table if not exists pp_process_archive (
  id bigint primary key, model text not null, model_version int not null, initiator text not null,
  ended_at timestamptz not null, summary jsonb not null, archived_at timestamptz not null default now());
-- Keep individual assignments out of the summary available to process initiators.
create table if not exists pp_archive_assignment (
  process bigint not null references pp_process_archive on delete cascade,
  task bigint not null, kind text not null, id text not null, primary key (process,task,kind,id));
create index if not exists pp_process_model_start on pp_process(model,started_at);
-- Archive JSON contains ISO timestamps with offsets. Scan adjacent dates too, then compare in UTC.
create index if not exists pp_archive_model_start on pp_process_archive(model,left(summary->>'startedAt',10));
create index if not exists pp_archive_age on pp_process_archive(archived_at);
create index if not exists pp_process_model_ended on pp_process(model,ended_at) where status in ('completed','cancelled');
create index if not exists pp_archive_model on pp_process_archive(model,ended_at desc);
create index if not exists pp_process_ended on pp_process(ended_at) where status in ('completed','cancelled');
create index if not exists pp_process_running_model on pp_process(model,model_version) where status in ('active','paused');
create index if not exists pp_object_version_at on pp_object_version(at);
-- One batch per advance, independent of the rolling log older nodes rewrite.
create table if not exists pp_process_steps (
  process bigint not null, seq bigserial, events jsonb not null, primary key(process,seq));
-- One process can have millions of batches. Queue the work atomically with
-- removal instead of cascading an unbounded delete inside the archive transaction.
alter table pp_process_steps drop constraint if exists pp_process_steps_process_fkey;
create table if not exists pp_step_cleanup (process bigint primary key);
create or replace function pp_queue_steps() returns trigger language plpgsql as $$
begin
  if tg_op='UPDATE' and old.id=new.id then return null; end if;
  if tg_op<>'DELETE' then
    if exists(select from pp_step_cleanup where process=new.id) then
      raise foreign_key_violation using message='Process ID still has step history';
    end if;
  end if;
  if tg_op<>'INSERT' and exists(select from pp_process_steps where process=old.id) then
    if tg_op='UPDATE' then raise foreign_key_violation using message='Cannot move process history'; end if;
    insert into pp_step_cleanup values(old.id);
  end if;
  return null;
end $$;
drop trigger if exists pp_queue_steps on pp_process;
create trigger pp_queue_steps after insert or delete or update of id on pp_process for each row execute function pp_queue_steps();
-- Preserve the insert side of the foreign key, including on older writers.
create or replace function pp_step_parent() returns trigger language plpgsql as $$
begin
  perform from pp_process where id=new.process for key share;
  if not found then raise foreign_key_violation using message='No process for step history'; end if;
  return new;
end $$;
drop trigger if exists pp_step_parent on pp_process_steps;
create trigger pp_step_parent before insert or update of process on pp_process_steps
  for each row execute function pp_step_parent();
create table if not exists pp_task (id bigserial primary key, process bigint not null references pp_process on delete cascade, token bigint not null, node bigint not null, name text not null, status text not null default 'assigned',
  owner text, inputs jsonb not null, created_at timestamptz not null default now(), completed_at timestamptz);
create index if not exists pp_task_process on pp_task(process);
create table if not exists pp_task_assignee (task bigint not null references pp_task on delete cascade, kind text not null, id text not null, primary key (task, kind, id));

create table if not exists pp_job (id bigserial primary key, kind text not null, payload jsonb not null, run_at timestamptz not null, attempts int not null default 0, error text);
create unique index if not exists pp_start_due on pp_job ((payload->>'model'),(payload->>'node')) where kind='start';
create index if not exists pp_job_run on pp_job(run_at);
create table if not exists pp_outbox (id bigserial primary key, recipients text not null, subject text not null, body text not null, html boolean not null default false, status text not null default 'queued', error text, at timestamptz not null default now());
create table if not exists pp_ui (id text primary key, username text not null, source jsonb not null, state jsonb not null, expires timestamptz not null);
-- A portal form behind a solved hCaptcha check submits once: once marks it, spent records the submit
alter table pp_ui add column if not exists once boolean not null default false;
alter table pp_ui add column if not exists spent boolean not null default false;
-- The last change a screen made. A browser that lost the answer sends the change again, and it isn't made twice
alter table pp_ui add column if not exists last_key text;
-- Each process commits separately, along with its answer to this request.
create table if not exists pp_bulk (
  id bigserial primary key, username text not null, key text not null, request jsonb not null,
  expires timestamptz not null default now()+interval '1 day', unique(username,key));
create table if not exists pp_bulk_item (
  batch bigint references pp_bulk on delete cascade, process bigint, answer jsonb, primary key(batch,process));
-- Submitted screens are gone, so what they answered is kept for a while
create table if not exists pp_ui_done (screen text primary key, username text not null, key text not null, answer jsonb not null, expires timestamptz not null);

create table if not exists pp_deployment (id text primary key, kind text not null, name text not null, status text not null, summary jsonb not null default '{}', log text not null default '', artifact bytea, icf text, by text not null, at timestamptz not null default now(), ended_at timestamptz);
create table if not exists pp_node (name text primary key, address text not null, roles text not null, version text not null, started_at timestamptz not null, seen_at timestamptz not null);
alter table pp_node add column if not exists overrides jsonb not null default '{}';
create table if not exists pp_audit (id bigserial primary key, at timestamptz not null default now(), username text not null, action text not null, target text not null default '', detail text not null default '');
create index if not exists pp_audit_who on pp_audit(username, action, at);
create schema if not exists appdata;

-- Design workspace: packages, tags and application settings. They belong to this environment and are never exported
create table if not exists pp_package (id text primary key, app text not null, name text not null, description text not null default '', ticket text not null default '', release text not null default '',
  created_at timestamptz not null default now(), created_by text not null, updated_at timestamptz not null default now(), updated_by text not null);
alter table pp_package add column if not exists console text[] not null default '{}';
create unique index if not exists pp_package_name on pp_package(app, lower(name));
create table if not exists pp_package_object (package text not null references pp_package on delete cascade, uuid text not null, at timestamptz not null default now(), by text not null, primary key (package, uuid));
create table if not exists pp_tag (id text primary key, name text not null, color text not null default '#3D5A99', description text not null default '', system boolean not null default false);
create unique index if not exists pp_tag_name on pp_tag(lower(name));
insert into pp_tag values ('deprecated', 'Deprecated', '#8A5A00', 'Still works, but shouldn’t be used in new work', true) on conflict do nothing;
create table if not exists pp_object_tag (tag text not null references pp_tag on delete cascade, uuid text not null, primary key (tag, uuid));
create table if not exists pp_app_setting (app text primary key, data jsonb not null);
-- Plug-in stand-ins: a plug-in function runs an expression rule, a plug-in step runs a process model
create table if not exists pp_plugin (name text primary key, kind text not null check (kind in ('function', 'step')), target text not null, by text not null, at timestamptz not null default now());
-- Folders made while applications run, beside the folders that packages bring
create table if not exists pp_folder (id text primary key, name text not null, parent text, created_by text not null, created_at timestamptz not null default now());
-- Tokens that identity providers use to provision accounts over SCIM. Only the hash is kept
create table if not exists pp_scim_token (hash text primary key, name text not null, by text not null, at timestamptz not null default now(), used_at timestamptz);
-- Who has a design object open in Designer, so people editing the same thing know
create table if not exists pp_presence (uuid text not null, username text not null, editing boolean not null default false, seen timestamptz not null default now(), primary key (uuid, username));
-- Who made a tag: only they and administrators change it
alter table pp_tag add column if not exists created_by text;
alter table pp_document add column if not exists description text not null default '';
alter table pp_outbox add column if not exists reply_to text not null default '';
create table if not exists pp_mail_attachment (mail bigint references pp_outbox on delete cascade, position int, name text not null, bytes bytea not null, primary key(mail,position));
alter table pp_outbox add column if not exists cc text not null default '', add column if not exists bcc text not null default '';
alter table pp_document add column if not exists version int not null default 1;
alter table pp_document add column if not exists version_by text, add column if not exists version_at timestamptz;
create table if not exists pp_document_version (id text references pp_document on delete cascade, version int, name text not null, ext text not null,
  size bigint not null, bytes bytea not null, by text not null, at timestamptz not null, primary key(id,version));
alter table pp_user add column if not exists task_email boolean not null default true;
alter table pp_task add column if not exists notify boolean not null default true;
alter table pp_task add column if not exists return_groups text[] not null default '{}';
alter table pp_task add column if not exists deadline timestamptz;
create table if not exists pp_event_reply (id bigserial primary key, thread text not null, author text not null, message text not null, at timestamptz not null default now(), key text);
alter table pp_event_reply add column if not exists key text;
alter table pp_event_reply add column if not exists rt text;
alter table pp_event_reply add column if not exists record_id jsonb;
create index if not exists pp_event_thread on pp_event_reply(thread,id);
create table if not exists pp_reply_alert (username text references pp_user on delete cascade, thread text, source jsonb not null,
  reply bigint not null references pp_event_reply on delete cascade, primary key(username,thread));

-- News: entries that processes post to feeds, and people's comments on them
create table if not exists pp_feed_entry (id bigserial primary key, feed text not null, author text not null, message text not null, viewers jsonb, tags jsonb not null default '[]', process bigint, at timestamptz not null default now());
create index if not exists pp_feed_entry_feed on pp_feed_entry (feed, id desc);
create table if not exists pp_feed_comment (id bigserial primary key, entry bigint not null references pp_feed_entry on delete cascade, author text not null, message text not null, at timestamptz not null default now());
create table if not exists pp_process_alert (
  id bigserial primary key, username text not null, process bigint not null references pp_process on delete cascade,
  token bigint not null, message text not null, created_at timestamptz not null default now(), unique(username, process, token));
-- A failed scheduled start has no process to reference.
alter table pp_process_alert alter column process drop not null;
create table if not exists pp_webapi_window (
  api text primary key, resets timestamptz not null, requests int not null);
create table if not exists pp_webapi_caller (
  api text not null, username text not null, resets timestamptz not null, requests int not null, primary key(api,username));
create table if not exists pp_alert_window (
  model text not null, node bigint not null, sent timestamptz not null, recipient text not null,
  scheduled boolean not null, primary key(model,node,recipient,scheduled));
-- Schema 10 windows have no recipient. Let them expire without muting anyone.
do $$
begin
  if not exists (select from information_schema.columns where table_schema=current_schema()
      and table_name='pp_alert_window' and column_name='recipient') then
    alter table pp_alert_window add column recipient text not null default '',
      add column scheduled boolean not null default false,
      drop constraint pp_alert_window_pkey, add primary key(model,node,recipient,scheduled);
  end if;
end $$;
create table if not exists pp_mention (id bigserial primary key, username text not null, entry bigint not null references pp_feed_entry on delete cascade, unique(username,entry));
-- An unpublished draft of a process model: saved without changing what processes start from
create table if not exists pp_draft (uuid text primary key, model jsonb not null, base int not null, by_user text not null, at timestamptz not null default now());
-- A mailbox is a recurring engine job. Its cursor commits with each process.
create table if not exists pp_mailbox (
  id text primary key, host text not null, port int not null, tls boolean not null, username text not null, secret bytea not null,
  model text not null, run_as text not null, enabled boolean not null, revision bigint not null default 1,
  due timestamptz not null default now(), checked timestamptz, error text, validity bigint, last_uid bigint not null default 0,
  unique(host,port,username));
alter table pp_mailbox add column if not exists authserv_id text not null default '';
alter table pp_mailbox add column if not exists senders text not null default '';
alter table pp_user add column if not exists otp bytea;
alter table pp_user add column if not exists otp_pending bytea;
alter table pp_user add column if not exists otp_until timestamptz;
alter table pp_user add column if not exists otp_codes jsonb not null default '[]';
alter table pp_user add column if not exists otp_last bigint not null default 0;
-- Single sign-on matches accounts by username, as Appian does; a short-lived per-account link was removed
alter table pp_user drop column if exists sso_subject;
-- One pending delivery per listener. A delivery that failed for good is parked at 'infinity' and no longer blocks a new one
drop index if exists pp_message_delivery;
create unique index if not exists pp_message_due on pp_job ((payload->>'process'),(payload->>'token')) where kind='message' and run_at <> 'infinity';

alter table pp_user add column if not exists zone text not null default '';

alter table pp_process add column if not exists portal_screen text;
-- Existing instances start with the definitions available at migration.
alter table pp_process add column if not exists type_versions jsonb;
create index if not exists pp_running_types on pp_process using gin(type_versions jsonb_path_ops) where status in ('active','paused');
alter table pp_document add column if not exists portal_screen text;
create index if not exists pp_document_folder on pp_document(folder) where folder is not null;
create index if not exists pp_document_portal on pp_document(portal_screen) where portal_screen is not null;
-- The portal screen a filed visitor file came from: inside portals only that screen and its processes reach it
alter table pp_document add column if not exists from_portal text;
create index if not exists pp_document_from_portal on pp_document(from_portal) where from_portal is not null;
create index if not exists pp_process_portal on pp_process(portal_screen) where portal_screen is not null;
-- An upload already saved as a new version of this document, so submitting the form again doesn't add another
alter table pp_document add column if not exists version_of text;
alter table pp_document add column if not exists object_key text;
-- Enforce the hold under the writer's row lock, including package imports and recursive deletes.
alter table pp_document add column if not exists locked_by text;
create or replace function pp_check_document_lock() returns trigger language plpgsql as $$
begin
  if old.locked_by is not null then raise exception sqlstate 'PP409' using message = 'Unlock this document before replacing or deleting it'; end if;
  if tg_op = 'DELETE' then return old; end if;
  return new;
end $$;
drop trigger if exists pp_document_lock on pp_document;
-- New contents always raise the version. Moving the same version between the database and S3 doesn't
create trigger pp_document_lock before delete or update of version on pp_document
  for each row execute function pp_check_document_lock();
-- A locked document also keeps its name and folder. Imports rewrite both unchanged, so compare values
create or replace function pp_check_document_place() returns trigger language plpgsql as $$
begin
  raise exception sqlstate 'PP409' using message = 'Unlock this document before renaming or moving it';
end $$;
drop trigger if exists pp_document_place on pp_document;
create trigger pp_document_place before update of name, folder on pp_document
  for each row when (old.locked_by is not null and (old.name is distinct from new.name or old.folder is distinct from new.folder))
  execute function pp_check_document_place();


alter table pp_document_version add column if not exists object_key text;
create index if not exists pp_document_key on pp_document(object_key) where object_key is not null;
create index if not exists pp_document_version_key on pp_document_version(object_key) where object_key is not null;

create table if not exists pp_database_script (
    scope text not null, name text not null, sha256 text not null, deployment text not null, by text not null,
    at timestamptz not null default now(), primary key(scope,name)
);
-- The migration recovers each old scope from its original deployment ZIP.
do $$
begin
  if not exists (select 1 from information_schema.columns where table_schema=current_schema() and table_name='pp_database_script' and column_name='scope') then
    alter table pp_database_script add column scope text not null default '';
    alter table pp_database_script alter column scope drop default;
    alter table pp_database_script drop constraint pp_database_script_pkey;
    alter table pp_database_script add primary key(scope,name);
  end if;
end $$;
-- Run as the calling database user. A script cannot commit outside the importer's transaction.
create or replace function pp_run_script(script text) returns void language plpgsql as $$
begin
    execute script;
end
$$;

create table if not exists pp_oauth (
    system_id text, username text, fingerprint text not null, tokens bytea not null,
    expires timestamptz not null, primary key(system_id,username)
);
create table if not exists pp_oauth_state (
    state text primary key, session_id text not null, system_id text not null,
    verifier text not null, redirect text not null, fingerprint text not null,
    expires timestamptz not null default now()+interval '10 minutes'
);

-- Only the compiled, self-contained frame is served, never arbitrary ZIP members.
create table if not exists pp_component (
  name text primary key, revision text unique not null, version text not null,
  parameters jsonb not null, html text not null
);

-- Keep upload accounting independent of screen and document lifetimes.
create table if not exists pp_portal_upload (
    portal text not null, visitor text not null, files integer not null,
    uploaded timestamptz not null default clock_timestamp()
);
create index if not exists pp_portal_upload_hour on pp_portal_upload(portal, uploaded);

-- Account age starts at creation for people who have never signed in.
alter table pp_user add column if not exists expires_on date;
alter table pp_user add column if not exists last_sign_in timestamptz;
alter table pp_user add column if not exists failed_since bigint not null default 0;
alter table pp_user add column if not exists password_at timestamptz not null default now();
create table if not exists pp_password_history (
  id bigserial primary key, username text not null references pp_user on delete cascade, hash text not null);
create index if not exists pp_password_by_user on pp_password_history(username,id);
alter table pp_session add column if not exists issued timestamptz not null default clock_timestamp();
alter table pp_session add column if not exists sign_in_info jsonb;
create index if not exists pp_sessions_by_user on pp_session(username,issued);

-- Sequence allocation precedes row locks. Use the locked head's position, not the
-- bigserial id, to order concurrent commits. Keep both ends to detect truncation.
create table if not exists pp_audit_head (
  singleton boolean primary key check(singleton), base text not null, tip text not null,
  pos bigint not null, last_id bigint not null);
alter table pp_audit add column if not exists chain_pos bigint;
alter table pp_audit add column if not exists previous text;
alter table pp_audit add column if not exists digest text;
create unique index if not exists pp_audit_position on pp_audit(chain_pos);
create or replace function pp_digest(a pp_audit) returns text language sql immutable as $$
  select encode(sha256(convert_to(jsonb_build_array(a.previous,a.chain_pos,a.id,
    encode(timestamptz_send(a.at),'hex'),a.username,a.action,a.target,a.detail)::text,'UTF8')),'hex')
$$;
do $$
declare r pp_audit; h text := ''; n bigint := 0; last_row bigint := 0;
begin
  if not exists(select from pp_audit_head) then
    if exists(select from pp_audit where digest is not null) then raise exception 'Missing audit head'; end if;
    for r in select * from pp_audit order by id loop
      n := n+1;
      r.previous := h;
      r.chain_pos := n;
      r.digest := pp_digest(r);
      update pp_audit set previous=h, chain_pos=n, digest=r.digest where id=r.id;
      h := r.digest;
      last_row := r.id;
    end loop;
    insert into pp_audit_head values(true,'',h,n,last_row);
  end if;
end $$;
-- Rows are linked as their transaction commits, so a slow step after an audited one doesn't hold
-- the head's lock and keep everyone else from signing in. A row without a link counts as broken.
alter table pp_audit alter column chain_pos drop not null, alter column previous drop not null, alter column digest drop not null;
create or replace function pp_chain() returns trigger language plpgsql as $$
declare r pp_audit;
begin
  select * into strict r from pp_audit where id=new.id;
  select tip,pos+1 into strict r.previous,r.chain_pos from pp_audit_head for update;
  r.digest := pp_digest(r);
  update pp_audit set previous=r.previous,chain_pos=r.chain_pos,digest=r.digest where id=r.id;
  update pp_audit_head set tip=r.digest,pos=r.chain_pos,last_id=r.id;
  return null;
end $$;
drop trigger if exists pp_chain_insert on pp_audit;
create constraint trigger pp_chain_insert after insert on pp_audit deferrable initially deferred for each row execute function pp_chain();
-- A row rule's value for a related record: the one worked out for this very row, or an error
create or replace function pp_current(live jsonb, row_key text, slot int) returns text language plpgsql stable as $$
begin
  if live ? row_key then return live->row_key->>slot; end if;
  raise exception 'A field in a row rule couldn''t be worked out for a related record, or that record just changed. Try again';
end $$;
create or replace function pp_broken_link() returns bigint language sql stable as $$
  with links as (
    select id,chain_pos,digest,pp_digest(a) as expected,previous,
      lag(digest,1,(select base from pp_audit_head)) over(order by chain_pos) as predecessor
    from pp_audit a
  )
  select coalesce((select id from links where digest is null or expected<>digest or previous is distinct from predecessor order by chain_pos limit 1),
    (select last_id from pp_audit_head where tip<>coalesce((select digest from pp_audit order by chain_pos desc limit 1),base)),
    (select 0::bigint where not exists(select from pp_audit_head)))
$$;

-- Keep local password expiry out of directory and SSO sign-ins (sso::owner).
create or replace function pp_local_password(who text, provider text) returns boolean language sql stable as $$
  select not exists(select from pp_idp i where i.enabled and
    (i.id=provider or exists(select from pp_group_member m where m.grp=i.config->>'authGroup'
      and not m.is_group and lower(m.member)=lower(who))))
$$;

-- Turning an account back on counts as activity, and lifts a passed expiry date, so clean-up doesn't turn it off again at once
create or replace function pp_user_reactivated() returns trigger language plpgsql as $$
begin
  if new.active and not old.active then
    new.last_sign_in := greatest(coalesce(new.last_sign_in, now()), now());
    if new.expires_on is not null and new.expires_on <= (now() at time zone 'UTC')::date then new.expires_on := null; end if;
  end if;
  return new;
end $$;
drop trigger if exists pp_user_reactivated on pp_user;
create trigger pp_user_reactivated before update of active on pp_user for each row execute function pp_user_reactivated();

-- Deployments held for review keep their customization file and database scripts until approved
alter table pp_deployment add column if not exists scripts jsonb;

-- Who made each table by publishing a data store, so they can use it again after removing the entity
create table if not exists pp_table_maker (name text primary key, id oid not null, username text not null);

-- Who still has to get a message that some of its recipients already have. Empty means everyone
alter table pp_outbox add column if not exists remaining text[] not null default '{}';
-- The node running a deployment, so one cut off by a restart doesn't stay in progress
alter table pp_deployment add column if not exists node text;
-- 0 high, 1 normal, 2 low
alter table pp_task add column if not exists priority int not null default 1;
-- The task this one followed in a chain, when its step lets people step back to it
alter table pp_task add column if not exists previous bigint;
-- Somebody stepped back to this task: its inputs are what they typed there
alter table pp_task add column if not exists restored boolean not null default false;
-- Whom a task was first given to, kept from its first handoff on: user:name and group:id
alter table pp_task add column if not exists pool text[];

-- One entry per explicit pause, including inherited pauses. Keep the engine
-- status and subscriptions intact while work is suspended.
alter table pp_process add column if not exists held_by bigint[] not null default '{}';
alter table pp_process add column if not exists pending_children jsonb not null default '[]';
-- Home asks for processes with quick tasks. An index on the state itself would be rewritten at every step
alter table pp_process add column if not exists quick boolean;
create or replace function pp_process_quick() returns trigger language plpgsql as $$
begin
  new.quick := new.state ? 'quick';
  return new;
end $$;
drop trigger if exists pp_process_quick on pp_process;
create trigger pp_process_quick before insert or update of state on pp_process for each row execute function pp_process_quick();
create index if not exists pp_held on pp_process(id) where held_by <> '{}';

-- Keep the original run time and message uniqueness while waiting. A job
-- deliberately held back is not evidence that an engine is falling behind.
-- One key lookup per job, however many processes are paused. The columns are named, so pp_job can grow.
create or replace view pp_job_queue as
select j.id, j.kind, j.payload, j.run_at, j.attempts, j.error, exists(select from pp_process p where p.held_by<>'{}'
    and p.id = case when j.kind in ('timer','delay','message','escalation') then (j.payload->>'process')::bigint end) as held from pp_job j;

-- Old binaries also claim jobs. They must finish draining before the first
-- pause, and cannot join a cluster with outstanding pauses.
alter table pp_node add column if not exists pause_beat timestamptz;
create or replace function pp_check_pause_support() returns trigger language plpgsql as $$
begin
  if new.pause_beat is distinct from new.seen_at and exists(select from pp_process where held_by <> '{}') then
    raise exception 'Upgrade this node before joining a cluster with paused processes';
  end if;
  return new;
end $$;
drop trigger if exists pp_pause_support on pp_node;
create trigger pp_pause_support before insert on pp_node for each row execute function pp_check_pause_support();

-- An old node that lost touch for a while can come back after a pause. It doesn't know about pauses,
-- so the database refuses to move a paused process. Only new secret keys rewrite one in place.
create or replace function pp_check_held() returns trigger language plpgsql as $$
begin
  if current_setting('papillon.rekey', true) is distinct from 'on' then
    raise exception 'Process % is paused', old.id;
  end if;
  return new;
end $$;
drop trigger if exists pp_held_still on pp_process;
create trigger pp_held_still before update of state, status on pp_process for each row
  when (old.held_by <> '{}' and new.held_by = old.held_by and (new.state is distinct from old.state or new.status <> old.status))
  execute function pp_check_held();
