-- Fictional projects from past rounds. Load once into the empty demo tables.
set search_path to appdata;
insert into gf_proposal(title, team, plan, amount, status, impact, cost, neighborhood, received) values
 ('The night orchard','Eastbank Growers','Hang solar lanterns for evening harvests.',8400,'Awarded',5,4,'Eastbank',date_trunc('month',current_date) - interval '5 months' + interval '3 days'),
 ('A longer table','West Pier Kitchen','Serve a monthly community supper.',3600,'Awarded',4,5,'West Pier',date_trunc('month',current_date) - interval '4 months' + interval '4 days'),
 ('Repair Saturdays','Fix Club','Teach neighbors to repair small appliances.',5000,'Awarded',5,5,'Hilltop',date_trunc('month',current_date) - interval '4 months' + interval '5 days'),
 ('After the rain','Marsh Walkers','Build a raised public path.',9800,'Declined',5,2,'West Pier',date_trunc('month',current_date) - interval '3 months' + interval '6 days'),
 ('Window radio','Canal Arts','Broadcast oral histories from the market.',2400,'Declined',2,4,'Canal',date_trunc('month',current_date) - interval '2 months' + interval '7 days'),
 ('Seed library','Eastbank Growers','Exchange heirloom seeds at the library.',1200,'Awarded',4,4,'Eastbank',date_trunc('month',current_date) - interval '2 months' + interval '8 days'),
 ('Shade at noon','Hilltop Parents','Shade the playground with native trees.',6800,'Awarded',4,3,'Hilltop',date_trunc('month',current_date) - interval '2 months' + interval '9 days'),
 ('Dancing on clay','Studio Nine','Host free dance classes.',4800,'Declined',2,3,'Canal',date_trunc('month',current_date) - interval '1 months' + interval '10 days');
insert into gf_budget(proposalid,category,amount)
 select id,'Materials',amount*3/5 from gf_proposal
 union all select id,'Labor',amount*2/5 from gf_proposal;
