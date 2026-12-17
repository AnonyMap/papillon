-- Data repairs that only touch rows (or alter a table only when a column is missing).
-- They run on every start, also when schema.sql is already applied.
-- Move existing inline branding images out of the settings read on every Home request.
with legacy as (
    select decode(split_part(value->>'logo', ',', 2), 'base64') as image
    from pp_setting where key='branding' and value->>'logo' like 'data:image/%;base64,_%'
), moved as (
    insert into pp_logo select encode(sha256(image), 'hex'), image from legacy
    on conflict (hash) do update set image=excluded.image returning hash
)
update pp_setting set value=(value - 'logo') || jsonb_build_object('logoHash', moved.hash)
from moved where key='branding';
-- A stored logo that isn't an image is dropped rather than shown broken
update pp_setting set value=value - 'logo' where key='branding' and value ? 'logo';
-- Existing histories keep their operation, time and actor. Only new writes have field changes.
do $$
declare history text;
begin
  for history in select tablename from pg_tables where schemaname=current_schema() and tablename ~ '^pp_events_[0-9a-f]{40}$'
    and not exists (select 1 from information_schema.columns where table_schema=current_schema() and table_name=tablename and column_name='changes')
  loop
    execute format('alter table %I add column if not exists changes jsonb', history);
  end loop;
end $$;
-- Tampering that removed the audit head must still stop startup.
do $$ begin
  if not exists(select from pp_audit_head) and exists(select from pp_audit where digest is not null) then raise exception 'Missing audit head'; end if;
end $$;
