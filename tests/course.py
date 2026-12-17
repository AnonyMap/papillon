"""Follow docs/COURSE-LABS.md on a fresh local demo after papillon starter install."""
import re
import sys
from pathlib import Path

from playwright.sync_api import expect, sync_playwright


def course(browser, url, guide):
    page = browser.new_context(viewport={"width": 1440, "height": 960}).new_page()
    page.context.set_default_timeout(12000)
    errors = []
    page.context.on("weberror", lambda e: errors.append(str(e.error)))

    def button(scope, name):
        return scope.get_by_role("button", name=name, exact=True)

    def dialog(tab):
        return tab.locator("dialog[open]").last

    def save(tab):
        tab.locator(".ed-head .btn.primary", has_text="Save").click()
        expect(tab.locator(".ed-head .saved")).to_be_visible()
        tab.reload()
        expect(tab.locator(".ed-head h1")).to_be_visible()

    page.goto(url + "/suite/")
    page.get_by_label("Username").fill("admin")
    page.get_by_label("Password").fill("papillon-demo")
    button(page, "Sign in").click()
    page.get_by_role("link", name="Kestrel Workshop", exact=True).click()
    expect(page.get_by_text("Bench approval", exact=True)).to_be_visible()
    page.get_by_label("Repair estimate in credits").fill("150")
    page.keyboard.press("Tab")
    expect(page.get_by_text("Supervisor review", exact=True)).to_be_visible()

    # 1–2. Generate the folders and nest the crews in the runtime group.
    page.goto(url + "/suite/")
    page.get_by_role("link", name=re.compile("^(Forge|Designer)$")).click()
    button(page, "New Application").click()
    d = dialog(page)
    d.get_by_label("Name", exact=True).fill("Wheel Desk")
    expect(d.get_by_label("Prefix")).to_have_value("WD")
    expect(d.get_by_label("Generate groups and folders")).to_be_checked()
    button(d, "Create").click()
    for item in ("WD Administrators", "WD Users", "WD Rules & Constants", "WD Process Models", "WD Knowledge Center"):
        expect(d).to_contain_text(item)
    button(d, "Done").click()
    page.get_by_role("link", name="Build").click()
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

    groups = page.context.new_page()
    groups.goto(url + "/suite/admin/groups")
    pilot = groups.get_by_role("row").filter(has=groups.get_by_text("WD Pilot", exact=True))
    expect(pilot.locator(".chip")).to_have_count(2)
    expect(pilot).to_contain_text("kc_iona")
    expect(pilot).to_contain_text("KC Mechanics")
    users = groups.get_by_role("row").filter(has=groups.get_by_text("WD Users", exact=True))
    for crew in ("KC Dispatchers", "KC Mechanics", "KC Supervisors"):
        button(users, "Add").click()
        dialog(groups).get_by_label("Person or group").fill(crew)
        button(dialog(groups), crew).click()
        expect(users).to_contain_text(crew)
    groups.close()

    def create(kind, name, table=None):
        button(page, "New").click()
        page.get_by_role("menuitem", name=kind, exact=True).click()
        d.get_by_label("Name", exact=True).fill(name)
        if table:
            d.get_by_label("Import from appdata").select_option(table)
            expect(d).to_contain_text("Primary")
        with page.expect_popup() as popup:
            button(d, "Create").click()
            if kind != "Interface":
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
    for target in ("State", "Style", "Hub", "Visit"):
        button(record, "New relationship").click()
        box = dialog(record)
        box.get_by_label("Related record type").select_option(label="WD " + target)
        child = target == "Visit"
        expect(box.get_by_label("Name", exact=True)).to_have_value(target.lower())
        if child:
            box.get_by_label("Kind").select_option(label="One of these to many of those")
        if target == "State":
            box.get_by_label("Add a user filter").check()
        box.get_by_label("Field here").select_option(label="id" if child else target.lower() + "_id")
        box.get_by_label("Matches their field").select_option(label="cycle_id" if child else "id")
        box.get_by_label("Name", exact=True).fill("visits" if child else target.lower())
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
    expression = guide.split("### 6. ", 1)[1].split("```text\n", 1)[1].split("```", 1)[0]
    form.locator(".code-pane textarea").fill(expression)
    expect(form.locator(".canvas")).to_contain_text("Send estimate")
    save(form)
    expect(form.locator(".canvas")).to_contain_text("Wing-200")
    assert not errors, errors
    page.context.close()


if __name__ == "__main__":
    with sync_playwright() as p:
        with p.chromium.launch() as browser:
            course(browser, sys.argv[1], Path(sys.argv[2]).read_text())
    print("  ok    Kestrel course labs 1–6")
