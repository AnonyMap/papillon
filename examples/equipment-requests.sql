-- Sample data for Equipment Requests. demo.sh and the browser sample load it.
set search_path to appdata;
insert into eq_category(name, active) values ('Laptops', true), ('Monitors', true), ('Phones', true), ('Furniture', true);
insert into eq_request(title, categoryid, quantity, cost, neededby, reason, status, requestedby, createdon) values
 ('Two monitors for support', 2, 2, 420, current_date + 20, 'The team shares one today', 'Approved', 'ana', now() - interval '6 days'),
 ('Laptop for a new starter', 1, 1, 1450, current_date + 10, 'Starts next month', 'Approved', 'ana', now() - interval '4 days'),
 ('Standing desks', 4, 6, 3900, current_date + 60, 'Requested in the survey', 'Rejected', 'ben', now() - interval '3 days'),
 ('On-call phone', 3, 1, 380, current_date + 5, 'The old one broke', 'Approved', 'ben', now() - interval '1 day');
