-- Kestrel Cycleworks. Run once in the starter install transaction.
-- Fixed dates keep charts and lab checkpoints reproducible.
create table appdata.kc_state (id serial primary key, title text not null unique);
create table appdata.kc_style (id serial primary key, title text not null unique);
create table appdata.kc_hub (id serial primary key, title text not null unique);
insert into appdata.kc_state (title) values ('Ready'), ('On loan'), ('In workshop'), ('Retired');
insert into appdata.kc_style (title) values ('Courier'), ('Cargo trike'), ('Folding'), ('Tandem'), ('Trail');
insert into appdata.kc_hub (title) values ('Juniper Quay'), ('Bell Foundry'), ('Copper Hollow');

create table appdata.kc_cycle (
    id serial primary key,
    title text not null unique,
    state_id integer not null references appdata.kc_state,
    style_id integer not null references appdata.kc_style,
    hub_id integer not null references appdata.kc_hub,
    acquired date not null,
    cost integer not null,
    notes text
);
insert into appdata.kc_cycle (title, state_id, style_id, hub_id, acquired, cost, notes)
select 'Wing-' || lpad(i::text, 3, '0'),
       case when i % 19 = 0 then 4 when i % 7 = 0 then 3 when i % 3 = 0 then 2 else 1 end,
       1 + ((i - 1) / 3) % 5, 1 + ((i - 1) / 7) % 3,
       date '2024-01-01' + (i - 1) * 18 / 5, 380 + (i * 83) % 950,
       case when i % 4 = 0 then 'Spare light fitted' end
from generate_series(1, 200) as cycles(i) order by i;

create table appdata.kc_visit (
    id serial primary key,
    cycle_id integer not null references appdata.kc_cycle,
    serviced date not null,
    work text not null,
    credits integer not null
);
create index kc_visit_cycle on appdata.kc_visit (cycle_id);
-- Zero through four jobs per bike, each after acquisition.
insert into appdata.kc_visit (cycle_id, serviced, work, credits)
select id, acquired + (date '2025-12-31' - acquired) * job / (id % 5 + 1),
       (array['Wheel true', 'Brake pads', 'Cable set', 'Rack weld', 'Gear tune', 'New chain'])[1 + (id + job) % 6],
       25 + (id * 37 + job * 19) % 190
from appdata.kc_cycle cross join lateral generate_series(1, id % 5) as visits(job)
order by id, job;
