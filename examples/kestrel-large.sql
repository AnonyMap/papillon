-- L3. Run once on the disposable source, after the small-fleet exercises.
begin;
do $$
begin
  if (select count(*) from appdata.kc_visit) <> 400 then
    raise exception 'Expected the original 400 visits';
  end if;
end $$;
insert into appdata.kc_visit (cycle_id, serviced, work, credits)
select 1 + (i - 1) % 200, date '2026-01-01' + (i - 1) / 200,
       case when i % 10000 = 0 then 'Recall 73' else 'Routine inspection' end,
       20 + i % 101
from generate_series(1, 200000) as visits(i);
analyze appdata.kc_visit;
commit;
