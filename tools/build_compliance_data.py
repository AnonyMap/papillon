#!/usr/bin/env python3
"""Writes examples/building-compliance.sql, the sample data for Building Compliance.

Usage: tools/build_compliance_data.py [output.sql]. The data is the same each time; its dates count from the day it is loaded."""
import os, random, sys
rnd = random.Random(7)
q = lambda s: "'" + str(s).replace("'", "''") + "'"
d = lambda n: f"current_date {'-' if n < 0 else '+'} {abs(n)}"
out = ["-- Sample data for Building Compliance. demo.sh loads it after importing building-compliance.zip into an empty environment.",
       "-- Dates are relative to the day it's loaded, so overdue equipment and expiring certificates stay realistic.",
       "begin;", "set local search_path to appdata;"]
sites = [  # name, address, city, class, floors, built, manager, status
    ("Harbour View Tower", "1 Quay Street", "Bristol", "Office", 14, 1998, "sam", "Compliant"),
    ("St Agnes Clinic", "22 Abbey Road", "Bristol", "Healthcare", 3, 1975, "sam", "Restricted"),
    ("Riverside Depot", "Unit 4, Mill Lane", "Bath", "Industrial", 2, 1987, "mia", "Compliant"),
    ("Elmwood Primary School", "Elmwood Avenue", "Bath", "Assembly", 2, 1962, "mia", "Attention"),
    ("Kingsway Apartments", "80 Kingsway", "Bristol", "Residential", 8, 2011, "sam", "Compliant"),
    ("Old Mill Studios", "3 Weir Walk", "Bath", "Office", 3, 1890, "mia", "Attention"),
]
reqs = [  # code, title, standard, asset type, days, checklist
    ("FA-ANNUAL", "Fire alarm annual service", "BS 5839-1", "Fire alarm", 365, "Panel shows no faults|Every call point tested|Sounders audible in every room|Batteries within date|Log book up to date"),
    ("FA-WEEKLY", "Fire alarm weekly test", "BS 5839-1", "Fire alarm", 7, "A different call point tested|Sounders heard|Result logged"),
    ("SPR-QTR", "Sprinkler quarterly inspection", "BS EN 12845", "Sprinkler", 90, "Main valve open and strapped|Pressure gauges in range|Alarm bell tested|Pump starts automatically|No heads obstructed or painted"),
    ("LIFT-6M", "Lift thorough examination", "LOLER 1998", "Lift", 180, "Doors stop and reverse on obstruction|Alarm connects to a person|Brakes hold rated load|Car levels within 10 mm|Emergency lowering works"),
    ("BLR-ANNUAL", "Boiler gas safety check", "Gas Safety Regulations 1998", "Boiler", 365, "Flue clear and sealed|Combustion reading in range|Pressure relief valve works|Ventilation adequate"),
    ("EML-MONTH", "Emergency lighting monthly test", "BS 5266-1", "Emergency lighting", 30, "Every fitting lights on test|No damaged diffusers|Exit signs lit|Result logged"),
    ("FD-6M", "Fire door inspection", "Fire Safety Order 2005", "Fire door", 180, "Closes fully from any angle|Gaps under 4 mm|Intumescent strips intact|Signage present|Hinges secure"),
    ("STR-5Y", "Structural survey", "Building Regulations Part A", "Structure", 1825, "No new cracking over 2 mm|Roof drainage clear|No corrosion of exposed steel|Balconies and barriers secure"),
]
out.append("insert into bc_site(id, name, address, city, occupancyclass, floors, yearbuilt, manager, status) values\n" + ",\n".join(
    f"  ({i}, {q(s[0])}, {q(s[1])}, {q(s[2])}, {q(s[3])}, {s[4]}, {s[5]}, {q(s[6])}, {q(s[7])})" for i, s in enumerate(sites, 1)) + ";")
out.append("insert into bc_requirement(id, code, title, standard, assettype, frequencydays, checklist) values\n" + ",\n".join(
    f"  ({i}, {q(r[0])}, {q(r[1])}, {q(r[2])}, {q(r[3])}, {r[4]}, {q(r[5])})" for i, r in enumerate(reqs, 1)) + ";")
kinds = {  # which equipment each building has, and where
    1: [("Fire alarm", "Main panel, ground floor"), ("Sprinkler", "Pump room, basement"), ("Lift", "Core A"), ("Lift", "Core B"), ("Emergency lighting", "All floors"), ("Fire door", "Stair cores"), ("Structure", "Whole building")],
    2: [("Fire alarm", "Reception"), ("Boiler", "Plant room"), ("Lift", "Main corridor"), ("Fire door", "Ward corridor"), ("Emergency lighting", "Theatres")],
    3: [("Fire alarm", "Warehouse office"), ("Sprinkler", "Racking"), ("Boiler", "Workshop")],
    4: [("Fire alarm", "School office"), ("Boiler", "Basement"), ("Emergency lighting", "Hall and corridors"), ("Fire door", "Classrooms"), ("Structure", "1960s block")],
    5: [("Fire alarm", "Entrance lobby"), ("Lift", "Main stair"), ("Fire door", "Flat entrances"), ("Emergency lighting", "Common areas")],
    6: [("Fire alarm", "Ground floor"), ("Boiler", "Cellar"), ("Structure", "Mill building"), ("Fire door", "Studios")],
}
req_of = {r[3]: [i for i, x in enumerate(reqs, 1) if x[3] == r[3]] for r in reqs}
freq = {i: r[4] for i, r in enumerate(reqs, 1)}
assets, insp, finds = [], [], []
problems = {
    "Fire alarm": ["Call point on level 3 doesn't trigger", "Sounder inaudible in plant room", "Standby batteries out of date"],
    "Sprinkler": ["Two heads painted over", "Pressure below range on gauge 2", "Alarm bell doesn't sound"],
    "Lift": ["Door doesn't reverse on obstruction", "Alarm line goes unanswered", "Car stops 25 mm low"],
    "Boiler": ["Flue seal cracked", "Combustion reading high", "Ventilation grille blocked"],
    "Emergency lighting": ["Three fittings fail on test", "Exit sign unlit by the rear stair"],
    "Fire door": ["Door wedged open", "Gap under door 9 mm", "Intumescent strip missing"],
    "Structure": ["New crack over 3 mm in east wall", "Corroded balcony fixings", "Roof outlet blocked"],
}
inspectors = ["ivan", "nora"]
aid = iid = fid = 0
overdue_sites = {4, 6}
for site, items in kinds.items():
    for kind, where in items:
        aid += 1
        rid = req_of[kind][0] if kind != "Fire alarm" else 1
        f = freq[rid]
        # Two past inspections, the latest one setting when it's next due
        last = -rnd.randint(5, min(f - 1, 200)) if f > 7 else -rnd.randint(1, 5)
        if site in overdue_sites and rnd.random() < .5: last = -(f + rnd.randint(5, 40))
        nxt = last + f
        name = f"{kind} {sum(1 for a in assets if a[1] == site and a[3] == kind) + 1}" if sum(1 for k, _ in items if k == kind) > 1 else kind
        assets.append((aid, site, name, kind, where, -rnd.randint(900, 6000), last, nxt))
        for back in (last - f, last):
            if back < -540: continue
            iid += 1
            failed = rnd.random() < (.45 if site in (2, 4, 6) else .2)
            score = rnd.randint(55, 85) if failed else 100
            insp.append((iid, site, aid, rid, back, rnd.choice(inspectors), "Failed" if failed else "Passed", back, score, "Follow-up raised" if failed else "All items passed"))
            if failed:
                for k in range(rnd.choice([1, 1, 2])):
                    fid += 1
                    old = back < last
                    sev = rnd.choice(["Low", "Medium", "Medium", "High", "High"])
                    sla = {"Critical": 2, "High": 7, "Medium": 30, "Low": 90}[sev]
                    status = "Closed" if old or rnd.random() < .35 else rnd.choice(["Open", "Action planned", "Reopened"])
                    if site in (1, 3, 5) and sev == "High": status = "Closed"
                    finds.append((fid, iid, site, aid, sev, rnd.choice(problems[kind]), status, back + sla, ["sam", "mia"][site in (3, 4, 6)],
                                  "Replaced and retested" if status == "Closed" else ("Contractor booked" if status != "Open" else None),
                                  back + sla - 1 if status != "Open" else None, back + sla - rnd.randint(1, 4) if status == "Closed" else None))
# The clinic's critical finding is why it's restricted
fid += 1
finds.append((fid, max(i[0] for i in insp if i[1] == 2), 2, next(a[0] for a in assets if a[1] == 2 and a[3] == "Boiler"), "Critical", "Carbon monoxide detected near the plant room door", "Action planned", -1, "sam", "Boiler isolated, engineer replacing the flue", 1, None))
# Inspections coming up, one of them overdue
for k in range(9):
    a = assets[rnd.randrange(len(assets))]; iid += 1
    rid = req_of[a[3]][0] if a[3] != "Fire alarm" else 1
    when = rnd.randint(-6, -2) if k == 0 else rnd.randint(1, 35)
    insp.append((iid, a[1], a[0], rid, when, rnd.choice(inspectors), "Scheduled", None, None, None))
out.append("insert into bc_asset(id, siteid, name, assettype, location, installedon, lastinspectedon, nextdueon) values\n" + ",\n".join(
    f"  ({a[0]}, {a[1]}, {q(a[2])}, {q(a[3])}, {q(a[4])}, {d(a[5])}, {d(a[6])}, {d(a[7])})" for a in assets) + ";")
out.append("insert into bc_inspection(id, siteid, assetid, requirementid, scheduledfor, inspector, status, completedon, score, notes) values\n" + ",\n".join(
    f"  ({i[0]}, {i[1]}, {i[2]}, {i[3]}, {d(i[4])}, {q(i[5])}, {q(i[6])}, {'null' if i[7] is None else d(i[7])}, {'null' if i[8] is None else i[8]}, {'null' if i[9] is None else q(i[9])})" for i in insp) + ";")
out.append("insert into bc_finding(id, inspectionid, siteid, assetid, severity, description, status, dueon, owner, correctiveaction, plannedfor, closedon) values\n" + ",\n".join(
    f"  ({f[0]}, {f[1]}, {f[2]}, {f[3]}, {q(f[4])}, {q(f[5])}, {q(f[6])}, {d(f[7])}, {q(f[8])}, {'null' if f[9] is None else q(f[9])}, {'null' if f[10] is None else d(f[10])}, {'null' if f[11] is None else d(f[11])})" for f in finds) + ";")
certs = [(1, 1, -120, 245, "Valid"), (2, 3, -200, 165, "Valid"), (3, 5, -310, 55, "Valid"), (4, 6, -340, 25, "Valid"), (5, 2, -400, -35, "Expired")]
out.append("insert into bc_certificate(id, siteid, number, issuedon, expireson, issuedby, status) values\n" + ",\n".join(
    f"  ({c[0]}, {c[1]}, 'BC-{c[1]}-' || to_char({d(c[2])}, 'YYYYMMDD'), {d(c[2])}, {d(c[3])}, 'carla', {q(c[4])})" for c in certs) + ";")
for t in ("site", "requirement", "asset", "inspection", "finding", "certificate"):
    out.append(f"select setval(pg_get_serial_sequence('appdata.bc_{t}', 'id'), (select max(id) from bc_{t}));")
out.append("-- Work out custom fields, such as each building's risk tier, for the rows added here")
out.append("insert into public.pp_job(kind, payload, run_at) select 'recalc', jsonb_build_object('recordType', uuid, 'by', 'admin'), now() from public.pp_object where kind = 'recordType' and name = 'BC Site' and not deleted;")
out.append("commit;")
open(sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "..", "examples", "building-compliance.sql"), "w").write("\n".join(out) + "\n")
print(len(assets), "assets", len(insp), "inspections", len(finds), "findings")
