"""Follow docs/COURSE-LABS.md on two fresh local demos after papillon starter install."""

import csv
import json
import re
import secrets
import sys
from pathlib import Path

from playwright.sync_api import expect, sync_playwright


def course(browser, requests, url, guide, target, industry):
    expect.set_options(timeout=15000)
    errors = []

    def example(lab):
        section = guide.split(f"### {lab}. ", 1)[1].split("### ", 1)[0]
        return section.split("```text\n", 1)[1].split("```", 1)[0]

    def button(scope, name):
        return scope.get_by_role("button", name=name, exact=True)

    def dialog(tab):
        return tab.locator("dialog[open]").last

    def save(tab):
        tab.locator(".ed-head .btn.primary", has_text="Save").click()
        expect(tab.locator(".ed-head .saved")).to_be_visible()
        tab.reload()
        expect(tab.locator(".ed-head h1")).to_be_visible()

    def link(tab, name):
        return tab.get_by_role("link", name=name, exact=True)

    def row(tab, name):
        return tab.get_by_role("row").filter(has=tab.get_by_text(name, exact=True))

    def secret(tab):
        value = dialog(tab).locator(".out.code").inner_text()
        button(dialog(tab), "Done").click()
        return value

    def login(base, user="admin", admin=None):
        context = browser.new_context(viewport={"width": 1440, "height": 960})
        context.set_default_timeout(15000)
        context.on("weberror", lambda e: errors.append(str(e.error)))
        g = context.new_page()
        password = "papillon-demo"
        if admin is not None:
            admin.goto(base + "/suite/admin/users")
            if user == "wheel_reviewer":
                button(admin, "New user").click()
                dialog(admin).get_by_label("Username").fill(user)
                dialog(admin).get_by_label("Role").select_option("admin")
                button(dialog(admin), "Save").click()
            else:
                button(row(admin, user), "Reset password").click()
                button(dialog(admin), "Reset").click()
            password = secret(admin)
        g.goto(base + "/suite/")
        g.get_by_label("Username").fill(user)
        g.get_by_label("Password").fill(password)
        button(g, "Sign in").click()
        if admin is not None:
            g.get_by_label("Current password").fill(password)
            g.get_by_label("New password").fill(secrets.token_urlsafe(24))
            button(g, "Change password").click()
        expect(g.get_by_role("heading", name="Home", exact=True)).to_be_visible()
        return g

    def setting(tab, base, key, value):
        tab.goto(base + "/suite/admin/settings")
        item = row(tab, key)
        button(item, "Change").click()
        if value:
            dialog(tab).get_by_label("Database value").select_option(value)
            button(dialog(tab), "Save").click()
        else:
            button(dialog(tab), "Restore default").click()
        expect(item.locator("td").nth(1)).to_have_text(value or "false")

    designer, health, planner = (
        ("Designer", "Health Check", "Composer") if industry else ("Forge", "Augury", "Artificer")
    )
    page = login(url)
    for pair in ("Forge (Designer)", "Augury (Health Check)", "Artificer (Composer)"):
        assert pair in guide
    if industry:
        setting(page, url, "ui.terminology", "industry")
        page.goto(url + "/suite/")
    link(page, "Kestrel Workshop").click()
    expect(page.get_by_text("Bench approval", exact=True)).to_be_visible()
    page.get_by_label("Repair estimate in credits").fill("150")
    page.keyboard.press("Tab")
    expect(page.get_by_text("Supervisor review", exact=True)).to_be_visible()

    # 1–2. Generate the folders and nest the crews in the runtime group.
    page.goto(url + "/suite/")
    link(page, designer).click()
    button(page, "New Application").click()
    d = dialog(page)
    button(d, "Describe it").click()
    expect(d).to_have_accessible_name("Describe it · " + planner)
    button(d, "Close").click()
    button(page, "New Application").click()
    d.get_by_label("Name", exact=True).fill("Wheel Desk")
    expect(d.get_by_label("Prefix")).to_have_value("WD")
    expect(d.get_by_label("Generate groups and folders")).to_be_checked()
    button(d, "Create").click()
    for item in ("WD Administrators", "WD Users", "WD Rules & Constants", "WD Process Models", "WD Knowledge Center"):
        expect(d).to_contain_text(item)
    button(d, "Done").click()
    link(page, "Build").click()

    for action in ("Cancel", "Create"):
        button(page, "New").click()
        page.get_by_role("menuitem", name="Group", exact=True).click()
        d.get_by_label("Name", exact=True).fill("WD Pilot")
        expect(button(d, "Remove KC Mechanics")).to_have_count(0)
        d.get_by_label("Person or group").fill("absent-pilot-user")
        expect(d).to_contain_text("No matching people or groups.")
        for name in ("KC Mechanics", "KC Mechanics", "KC Supervisors", "kc_iona"):
            d.get_by_label("Person or group").fill(name)
            d.locator(".pal button").filter(has_text=name).click()
        expect(button(d, "Remove Iona Finch (kc_iona)")).to_be_visible()
        button(d, "Remove KC Supervisors").click()
        expect(button(d, "Remove KC Mechanics")).to_have_count(1)
        button(d, action).click()
        expect(d).to_have_count(0)

    def crews(admin, base, local):
        admin.goto(base + "/suite/admin/groups")
        pilot = row(admin, "WD Pilot")
        expect(pilot).to_be_visible()
        expect(pilot.locator(".chip")).to_have_count(2 if local else 0)
        if local:
            expect(pilot).to_contain_text("kc_iona")
            expect(pilot).to_contain_text("KC Mechanics")
        users = row(admin, "WD Users")
        expect(users.locator(".chip")).to_have_count(0)
        for crew in ("KC Dispatchers", "KC Mechanics", "KC Supervisors"):
            button(users, "Add").click()
            dialog(admin).get_by_label("Person or group").fill(crew)
            button(dialog(admin), crew).click()
            expect(users).to_contain_text(crew)

    admin = page.context.new_page()
    crews(admin, url, True)

    def open_object(name, build=page):
        build.reload()
        with build.expect_popup() as tab:
            build.get_by_text(name, exact=True).first.click()
        expect(tab.value.locator(".ed-head h1")).to_have_text(name)
        return tab.value

    def create(kind, name, table=None):
        button(page, "New").click()
        page.get_by_role("menuitem", name=kind, exact=True).click()
        d.get_by_label("Name", exact=True).fill(name)
        if kind == "Constant":
            d.get_by_label("Type", exact=True).select_option(label="Process Report")
            button(d, "Choose…").click()
            d.get_by_role("button", name=re.compile("^My Tasks")).click()
        if table:
            d.get_by_label("Import from appdata").select_option(table)
            expect(d).to_contain_text("Primary")
        with page.expect_popup() as popup:
            button(d, "Create").click()
            if kind not in ("Interface", "Expression Rule", "Constant"):
                if name == "WD Repair":
                    for role, group in [("Initiator", "WD Users"), ("Admin owner", "WD Administrators")]:
                        button(d.get_by_role("row").filter(has_text=role), "Add").click()
                        d.get_by_label("Person or group").fill(group)
                        button(d, group).click()
                if name != "WD Drill":
                    expect(d).to_contain_text("WD Users")
                button(d, "Save").click()
        tab = popup.value
        expect(tab.locator(".ed-head h1")).to_have_text(name)
        return tab

    # 3. Review the imported keys and counts, including more than the preview can show.
    for name, count in (("State", 4), ("Style", 5), ("Hub", 3), ("Visit", 400), ("Cycle", 200)):
        record = create("Record Type", "WD " + name, "kc_" + name.lower())
        rail = record.locator(".rail.in")
        rail.get_by_role("button", name="Data Preview").click()
        expect(record.get_by_text(f"{count} records in all")).to_be_visible()
        if name != "Cycle":
            record.close()

    # 4. Check both directions explicitly instead of trusting the guessed columns.
    rail.get_by_role("button", name="Data Model").click()
    for related in ("State", "Style", "Hub", "Visit"):
        button(record, "New relationship").click()
        box = dialog(record)
        box.get_by_label("Related record type").select_option(label="WD " + related)
        child = related == "Visit"
        expect(box.get_by_label("Name", exact=True)).to_have_value(related.lower())
        if child:
            box.get_by_label("Kind").select_option(label="One of these to many of those")
        if related == "State":
            box.get_by_label("Add a user filter").check()
        box.get_by_label("Field here").select_option(label="id" if child else related.lower() + "_id")
        box.get_by_label("Matches their field").select_option(label="cycle_id" if child else "id")
        box.get_by_label("Name", exact=True).fill("visits" if child else related.lower())
        button(box, "Add").click()
    save(record)
    rail.get_by_role("button", name="Data Model").click()
    for name in ("state", "style", "hub", "visits"):
        expect(button(record, "Actions for " + name)).to_be_visible()
    rail.get_by_role("button", name="User Filters").click()
    expect(button(record, "state")).to_be_visible()

    # 5. Check cancellation and persisted actions.
    rail.get_by_role("button", name="Record Actions").click()
    button(record, "Generate record actions").click()
    button(dialog(record), "Cancel").click()
    expect(button(record, "Create Cycle")).to_have_count(0)
    button(record, "Generate record actions").click()
    button(dialog(record), "Generate").click()
    expect(button(record, "Create Cycle")).to_be_visible()
    rail.get_by_role("button", name="Views").click()
    button(record, "Generate summary view").click()
    expect(record.locator(".stage")).to_contain_text("WD_Cycle_Summary")
    record.reload()
    rail.get_by_role("button", name="Record Actions").click()
    for verb in ("Create", "Update", "Delete"):
        expect(button(record, verb + " Cycle")).to_be_visible()
    record.close()

    # 6. Paste the actual walkthrough expression and reopen the saved interface.
    form = create("Interface", "WD_Estimate")
    form.locator(".templates button", has_text="Simple form").first.click()
    button(form, "Expression mode").click()
    for name in ("cycleId", "amount"):
        button(form, "Add rule input").click()
        box = dialog(form)
        box.get_by_label("Name", exact=True).fill(name)
        box.get_by_label("Type", exact=True).select_option("Integer")
        button(box, "Add").click()
    expression = example(6)
    form.locator(".code-pane textarea").fill(expression)
    expect(form.locator(".canvas")).to_contain_text("Send estimate")
    save(form)
    expect(form.locator(".canvas")).to_contain_text("Wing-200")
    form.close()

    # 7. Wire the approval branch and converge on one email.
    m = create("Process Model", "WD Repair")
    md = dialog(m)
    button(m, "Process Properties").click()
    button(md, "Start form").click()
    button(md, "Choose an interface…").click()
    md.get_by_label("Find by name").fill("WD_Estimate")
    md.get_by_text("WD_Estimate", exact=True).click()
    button(md, "Variables").first.click()
    expect(md).to_contain_text("cycleId")
    expect(md).to_contain_text("amount")
    button(md, "Done").click()

    def append(after, kind):
        m.locator(".node").filter(has_text=after).first.press("Space")
        m.locator(".pane .pal button", has_text=kind).first.click()

    append("Start", "Send email")
    append("Start", "XOR gateway")
    mail = m.locator(".node", has_text="Send email")
    mail.dblclick()
    for field, value in [
        ("To", '"bench@example.invalid"'),
        ("Subject", '"Work cleared for cycle " & pv!cycleId'),
        ("BodyHTML", '"Estimate in credits: " & pv!amount'),
    ]:
        md.get_by_label(field, exact=True).fill(value)
    button(md, "Done").click()
    append("XOR gateway", "User input task")
    task = m.locator(".node.on")
    task.locator(".port").drag_to(mail, force=True)
    expect(m.locator(".flow")).to_have_count(5)
    task.dblclick()
    button(md, "General").click()
    md.get_by_label("Name", exact=True).fill("Review quote")
    button(md, "Assignment").click()
    button(md, "Remove assignee").click()
    button(md, "Add person or group…").click()
    md.get_by_label("Person or group").fill("KC Supervisors")
    button(md, "KC Supervisors").click()
    button(md, "Form").click()
    md.locator("textarea").first.fill(example(7))
    button(md, "Done").click()
    m.locator(".node", has_text="XOR gateway").dblclick()
    button(md, "Add condition").click()
    md.get_by_label("Condition 1", exact=True).fill("pv!amount >= 150")
    md.get_by_label("Path 1").select_option(label="Review quote")
    md.get_by_label("Otherwise go to").select_option(label="Send email")
    button(md, "Done").click()
    button(m, "Validate").click()
    expect(m.locator(".issues .msg-h")).to_contain_text(re.compile("No problems found|Messages: 0 problems"))
    save(m)
    m.close()

    # 8. Exercise the site in separate profiles. Count notices before and after approval.
    def add_page(site, ty, title, content):
        button(site, "Add Page").click()
        box = dialog(site)
        box.get_by_label("Type").select_option(label=ty)
        box.get_by_label("Title").fill(title)
        box.get_by_label("Content").select_option(label=content)
        button(box, "Add").click()

    site = create("Site", "WD Workshop")
    add_page(site, "Record List", "Fleet", "WD Cycle")
    add_page(site, "Action", "Estimate", "WD Repair")
    save(site)
    site.close()

    def fleet(tab, base):
        tab.goto(base + "/suite/")
        link(tab, "WD Workshop").click()
        expect(tab.locator("body")).to_contain_text("of 200")

    def send(ion, base, amount):
        fleet(ion, base)
        link(ion, "Estimate").click()
        ion.get_by_label("Bicycle").select_option(label="Wing-001")
        ion.get_by_label("Credits").fill(str(amount))
        button(ion, "Send estimate").click()
        expect(button(ion, "Send estimate")).to_have_count(0)

    def routes(base, ops, ion, val, count, both=True):
        def notices(n):
            ops.goto(base + "/suite/admin/outbox")
            expect(ops.get_by_text("Work cleared for cycle 1", exact=True)).to_have_count(n)

        if both:
            send(ion, base, 149)
            count += 1
            notices(count)
        send(ion, base, 150)
        val.goto(base + "/suite/")
        link(val, "Review quote").click()
        expect(val.locator("body")).to_contain_text("Cycle 1 needs 150 credits")
        notices(count)
        button(val, "Clear work").click()
        expect(button(val, "Clear work")).to_have_count(0)
        notices(count + 1)

    teo, ion, val = [login(url, u, admin) for u in ("kc_teo", "kc_iona", "kc_val")]
    for cycle, count in (("Wing-004", 4), ("Wing-005", 0)):
        fleet(teo, url)
        row(teo, cycle).get_by_role("link").first.click()
        expect(teo.locator("body")).to_contain_text("visits")
        expect(teo.locator("tbody tr:not(:has(.empty))")).to_have_count(count)
    fleet(teo, url)
    teo.locator(".uf summary").click()
    teo.get_by_label("Ready", exact=True).check()
    expect(row(teo, "Wing-003")).to_have_count(0)
    button(teo, "Clear filters").click()
    expect(row(teo, "Wing-003")).to_be_visible()
    routes(url, admin, ion, val, 0)

    fleet(admin, url)
    for action in ("Cancel", "Submit"):
        button(admin, "Create Cycle").click()
        for key, name in [("state_id", "Ready"), ("style_id", "Courier"), ("hub_id", "Juniper Quay")]:
            admin.get_by_label(key).select_option(label=name)
        admin.get_by_label("title").fill("Wing-Lab")
        admin.get_by_label("acquired").fill("2025-12-15")
        admin.get_by_label("cost").fill("500")
        button(admin, action).click()
        expect(button(admin, "Submit")).to_have_count(0)
        admin.reload()
        expect(admin.locator("body")).to_contain_text("of 200" if action == "Cancel" else "of 201")
    search = admin.get_by_role("searchbox", name="Search")
    search.fill("Wing-Lab")
    search.press("Enter")
    admin.get_by_role("row").filter(has_text="Wing-Lab").get_by_role("link").first.click()
    button(admin, "Update Cycle").click()
    admin.locator("dialog[open]").get_by_label("notes").fill("Seat adjusted")
    button(admin, "Submit").click()
    expect(button(admin, "Submit")).to_have_count(0)
    admin.reload()
    expect(admin.locator("body")).to_contain_text("Seat adjusted")
    button(admin, "Delete Cycle").click()
    button(admin, "Delete").click()
    expect(button(admin, "Delete")).to_have_count(0)
    admin.goto(url + "/suite/sites/wd-workshop")
    expect(admin.locator("body")).to_contain_text("of 200")

    # 9. Check the accessible chart values, including the monthly grouping.
    chart = create("Interface", "WD_Acquisitions")
    chart.locator(".templates button", has_text="Simple form").first.click()
    button(chart, "Expression mode").click()
    expression = example(9)
    yearly = "Cycles: 2024 102, 2025 98"
    for interval in ("YEAR", "MONTH", "YEAR"):
        chart.locator(".code-pane textarea").fill(expression.replace("YEAR", interval))
        graph = chart.locator(".canvas .chart svg")
        expect(graph).to_have_accessible_name(
            yearly if interval == "YEAR" else re.compile(r"^Cycles: ([^,]+, ){23}[^,]+$")
        )
    save(chart)
    chart.close()
    site = open_object("WD Workshop")
    add_page(site, "Interface", "Acquisitions", "WD_Acquisitions")
    save(site)
    site.close()
    fleet(teo, url)
    link(teo, "Acquisitions").click()
    expect(teo.locator(".chart svg")).to_have_accessible_name(yearly)

    # 10. Inspect the actual download on an independent target and verify local access.

    dest = login(target)
    if industry:
        setting(dest, target, "ui.terminology", "industry")
    ops = dest.context.new_page()

    def export_and_inspect(import_now):
        link(page, "Explore").click()
        with page.expect_download() as download:
            button(page, "Export application").click()
        link(page, "Build").click()
        package = {"name": "wheel.zip", "mimeType": "application/zip", "buffer": download.value.path().read_bytes()}
        dest.goto(target + "/suite/design")
        link(dest, "Deploy").click()
        button(dest, "Import Package").click()
        box = dialog(dest)
        box.get_by_label("Package", exact=True).set_input_files(package)
        button(box, "Inspect").click()
        expect(box.locator("p strong").first).to_have_text(
            re.compile(r"^\d+ objects: [1-9]\d* to import, \d+ unchanged, 0 with errors")
        )
        if import_now:
            button(box, "Import").click()
            expect(box.locator("p strong").first).to_have_text(
                re.compile(r"^[1-9]\d* imported, \d+ unchanged, 0 failed")
            )
        button(box, "Close").click()
        if import_now:
            button(dest, "View Details").first.click()
            expect(dialog(dest).locator(".stats")).to_contain_text("0Failed")
            button(dialog(dest), "Close").click()
        return package

    export_and_inspect(True)
    crews(ops, target, False)
    dispatcher, supervisor = [login(target, u, ops) for u in ("kc_iona", "kc_val")]
    routes(target, ops, dispatcher, supervisor, 0, both=False)
    print("  ok    Kestrel associate labs 1–10")

    # S1. Use the pattern and the saved report constant, then claim a real assignment.
    c = create("Constant", "WD_MY_TASKS")
    c.close()
    m = create("Interface", "WD_Queue")
    m.locator(".templates button", has_text="Simple form").first.click()
    button(m, "Expression mode").click()
    box = m.locator(".code-pane textarea")
    box.fill("{}")
    button(m, "Design mode").click()
    button(m, "Patterns").click()
    m.get_by_role("button", name=re.compile("^Task Report")).click()
    expect(m.locator(".canvas")).to_contain_text("My Tasks")
    button(m, "Expression mode").click()
    assert 'report: "My Tasks"' in box.input_value()
    box.fill(box.input_value().replace('report: "My Tasks"', "report: cons!WD_MY_TASKS"))
    save(m)
    expect(m.locator(".canvas")).to_contain_text("My Tasks")

    m.close()
    site = open_object("WD Workshop")
    add_page(site, "Interface", "Queue", "WD_Queue")
    save(site)
    site.close()
    send(ion, url, 150)
    fleet(val, url)
    link(val, "Queue").click()
    expect(val.get_by_label("Status").locator("option:checked")).to_have_text("All open")
    expect(val.locator("body")).to_contain_text("Review quote")
    taskpage = val.context.new_page()
    taskpage.goto(url + "/suite/")
    link(taskpage, "Review quote").click()
    button(taskpage, "Accept task").click()
    expect(button(taskpage, "Accept task")).to_have_count(0)
    val.reload()
    val.get_by_label("Status").select_option(label="Accepted")
    expect(val.locator("body")).to_contain_text("Review quote")
    button(taskpage, "Clear work").click()
    expect(button(taskpage, "Clear work")).to_have_count(0)
    val.reload()
    expect(val.locator("body")).to_contain_text("My Tasks")
    expect(val.locator("body")).not_to_contain_text("Review quote")

    taskpage.close()

    # S2. A cancelled repair must leave the original stopped instance intact.
    m = create("Process Model", "WD Drill")
    md = dialog(m)
    m.locator(".node").first.press("Space")
    m.locator(".pane .pal button", has_text="XOR gateway").first.click()
    button(m, "Edit variables").click()
    button(md, "Add variable").click()
    md.get_by_label("Name", exact=True).fill("amount")
    md.get_by_label("Type", exact=True).select_option("Integer")
    button(md, "Add").click()
    button(md, "Done").click()
    m.locator(".node", has_text="XOR gateway").dblclick()
    button(md, "Add condition").click()
    md.get_by_label("Condition 1", exact=True).fill("pv!amount > 0")
    md.get_by_label("Path 1").select_option(label="End")
    md.get_by_label("Otherwise go to").select_option(value="")
    button(md, "Done").click()
    save(m)
    button(m.locator(".menubar"), "File").click()
    m.get_by_role("menuitem", name=re.compile("^Start Process for Debugging")).click()
    md.get_by_label("amount", exact=True).fill("0")
    button(md, "Start").click()
    expect(md).to_have_count(0)
    m.goto(url + "/suite/design/monitor")
    button(m, "Process Activity").last.click()
    drill = m.get_by_role("row").filter(has_text="WD Drill")
    button(drill, "Repair").click()
    expect(md.get_by_label("amount (Integer)")).to_have_value("0")
    md.get_by_label("amount (Integer)").fill("7")
    button(md, "Cancel").click()
    button(drill, "Repair").click()
    expect(md.get_by_label("amount (Integer)")).to_have_value("0")
    md.get_by_label("amount (Integer)").fill("7")
    md.get_by_label("Action", exact=True).select_option("resume")
    button(md, "Apply").click()
    expect(drill).to_contain_text("Completed")
    m.close()
    model = open_object("WD Drill")
    model.locator(".node", has_text="XOR gateway").dblclick()
    dialog(model).get_by_label("Otherwise go to").select_option(label="End")
    button(dialog(model), "Done").click()
    save(model)
    model.close()

    # S3. Match the downloaded snapshot to the report and clear one recommendation.
    admin.goto(url + "/suite/admin/health")
    expect(link(admin, health)).to_be_visible()
    expect(admin.get_by_role("heading", name=health, exact=True)).to_be_visible()
    button(admin, "Refresh").click()
    with admin.expect_download() as saved:
        button(admin, "Download JSON").click()
    findings = json.loads(saved.value.path().read_text())["findings"]
    assert all(f["count"] > 0 and f["object"] and f["advice"] for f in findings)
    admin.goto(url + "/suite/design/monitor")
    advice = row(admin, "WD_Estimate").filter(has_text="It has no description")
    expect(advice).to_be_visible()
    form = open_object("WD_Estimate")
    button(form, "Object settings").click()
    form.get_by_role("menuitem", name="Properties…").click()
    dialog(form).get_by_label("Description").fill("Request a bicycle repair estimate")
    button(dialog(form), "Save").click()
    expect(dialog(form)).to_have_count(0)
    form.close()
    admin.reload()
    expect(admin.get_by_role("heading", name="Design Guidance")).to_be_visible()
    expect(advice).to_have_count(0)

    # S4. Compare the same bike in the site and in an independently parsed CSV.
    record = open_object("WD Cycle")
    rail = record.locator(".rail.in")
    rail.get_by_role("button", name="Security").click()
    record.get_by_label("Who sees cost").select_option(label="KC Supervisors")
    save(record)
    for reader, cost in ((teo, ""), (val, "712")):
        fleet(reader, url)
        expect(row(reader, "Wing-004").get_by_role("cell").nth(6)).to_have_text(cost)
        with reader.expect_download() as down:
            link(reader, "Export CSV").click()
        with down.value.path().open(encoding="utf-8-sig", newline="") as f:
            bikes = list(csv.DictReader(f))
        assert len(bikes) == 200 and next(b["cost"] for b in bikes if b["title"] == "Wing-004") == cost
        row(reader, "Wing-004").get_by_role("link").click()
        expect(reader.locator("body")).to_contain_text("visits")
        expect(reader.get_by_text("712", exact=True)).to_have_count(int(bool(cost)))
    rail.get_by_role("button", name="Security").click()
    button(record, "Remove KC Supervisors from cost").click()
    save(record)
    record.close()
    fleet(teo, url)
    expect(row(teo, "Wing-004").get_by_role("cell").nth(6)).to_have_text("712")

    # S5. Check the result before saving each expectation, then break only the boundary.
    def cases(rule):
        box = dialog(rule)
        for title, amount, want in [
            ("Below limit", 149, "false"),
            ("At limit", 150, "true"),
            ("Above limit", 151, "true"),
        ]:
            rule.reload()
            rule.get_by_role("textbox", name="Test value for amount").fill(str(amount))
            button(rule, "Test Rule").click()
            expect(rule.locator(".result").get_by_text("Yes" if want == "true" else "No", exact=True)).to_be_visible()
            button(rule, "Test Cases").click()
            button(rule, "New Test Case").click()
            box.get_by_label("Name", exact=True).fill(title)
            box.get_by_label("Passes when").select_option("output")
            box.get_by_role("textbox", name="Check").fill(want + "()")
            button(box, "Save").click()
            expect(box).to_have_count(0)
        button(rule, "Run All Tests").click()
        expect(rule.get_by_text("Passed", exact=True)).to_have_count(3)

    rule = create("Expression Rule", "WD_NeedsReview")
    button(rule, "Add rule input").click()
    dialog(rule).get_by_label("Name", exact=True).fill("amount")
    dialog(rule).get_by_label("Type", exact=True).select_option("Integer")
    button(dialog(rule), "Add").click()
    editor = rule.locator(".stage textarea")
    editor.fill("ri!amount >= 150")
    save(rule)
    cases(rule)
    editor.fill("ri!amount > 150")
    button(rule, "Run All Tests").click()
    expect(row(rule, "At limit")).to_contain_text("Failed")
    expect(rule.get_by_text("Passed", exact=True)).to_have_count(2)
    editor.fill("ri!amount >= 150")
    save(rule)
    button(rule, "Test Cases").click()
    button(rule, "Run All Tests").click()
    expect(rule.get_by_text("Passed", exact=True)).to_have_count(3)
    rule.close()
    pm = open_object("WD Repair")
    pm.locator(".node", has_text="XOR gateway").dblclick()
    dialog(pm).get_by_label("Condition 1", exact=True).fill("rule!WD_NeedsReview(amount: pv!amount)")
    button(dialog(pm), "Done").click()
    save(pm)
    pm.close()
    routes(url, admin, ion, val, 3)

    # S6. Use API-key authentication alone for submission, then review in a separate session.
    package = export_and_inspect(False)
    reviewer = login(target, "wheel_reviewer", ops)
    ops.goto(target + "/suite/admin/keys")
    button(ops, "New key").click()
    for label, value in [("Name", "wheel-lab"), ("Acts as user", "admin"), ("Expires after (days)", "1")]:
        dialog(ops).get_by_label(label).fill(value)
    button(dialog(ops), "Create").click()
    key = secret(ops)
    client = requests.new_context(extra_http_headers={"appian-api-key": key})

    def review(verdict):
        result = client.post(
            target + "/suite/deployment-management/v2/deployments",
            headers={"Action-Type": "import"},
            multipart={
                "json": {
                    "name": "json",
                    "mimeType": "application/json",
                    "buffer": b'{"name":"Wheel review","packageFileName":"wheel.zip"}',
                },
                "file0": package,
            },
        )
        assert result.ok, result.status
        uid = result.json()["uuid"]
        endpoint = target + "/suite/deployment-management/v2/deployments/" + uid

        def status():
            return client.get(endpoint).json()["status"]

        assert status() == "PENDING_REVIEW"
        ops.goto(target + "/suite/admin/deployments")
        pending = row(ops, "Wheel review").filter(has_text="pending review")
        expect(pending).to_be_visible()
        expect(button(pending, "Approve")).to_have_count(0)
        reviewer.goto(target + "/suite/admin/deployments")
        button(row(reviewer, "Wheel review").filter(has_text="pending review"), verdict).click()
        dialog(reviewer).get_by_label("Note for the audit log").fill("Training review")
        button(dialog(reviewer), "Reject" if verdict == "Reject" else "Approve and deploy").click()
        expect(dialog(reviewer)).to_have_count(0)
        for _ in range(100):
            state = status()
            if state not in ("PENDING_REVIEW", "IN_PROGRESS"):
                break
            reviewer.wait_for_timeout(200)
        assert state == ("REJECTED" if verdict == "Reject" else "COMPLETED"), state
        reviewer.reload()
        button(row(reviewer, "Wheel review").filter(has_text=state.lower()), "Log").click()
        expect(dialog(reviewer).locator("pre")).not_to_have_text("Empty")
        button(dialog(reviewer), "Close").click()
        dest.goto(target + "/suite/design")
        link(dest, "Wheel Desk").click()
        link(dest, "Build").click()
        expect(dest.get_by_text("WD Repair", exact=True)).to_be_visible()
        if verdict == "Reject":
            expect(dest.get_by_text("WD_NeedsReview", exact=True)).to_have_count(0)

    try:
        setting(ops, target, "deploy.review", "true")
        review("Reject")
        review("Approve")
        rule = open_object("WD_NeedsReview", dest)
        button(rule, "Test Cases").click()
        expect(button(rule, "Run All Tests")).to_be_disabled()
        cases(rule)
    finally:
        client.dispose()
        ops.goto(target + "/suite/admin/keys")
        button(row(ops, "wheel-lab"), "Revoke").click()
        button(dialog(ops), "Revoke").click()
        expect(row(ops, "wheel-lab")).to_have_count(0)
        setting(ops, target, "deploy.review", None)
    assert not errors, errors
    for context in browser.contexts:
        context.close()


if __name__ == "__main__":
    with sync_playwright() as p, p.chromium.launch() as browser:
        course(browser, p.request, sys.argv[1], Path(sys.argv[2]).read_text(), sys.argv[3], "--industry" in sys.argv)
    print("  ok    Kestrel course senior labs S1–S6")
