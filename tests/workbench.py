"""Build an equipment review form without opening expression mode."""
import re
from playwright.sync_api import expect


def workbench(g, url, tag, shot):
    g.add_init_script("window.open = () => null")
    g.goto(url + "/suite/design")
    dialog = g.locator("dialog[open]").last
    canvas = g.locator(".canvas")
    button = lambda name: g.get_by_role("button", name=name, exact=True)
    tile = lambda name: g.locator(".tiles2 button", has_text=re.compile("^" + name + "$")).first
    part = lambda name: canvas.locator(f"[data-t={name}]")
    prop = lambda name: g.locator(f".props [data-k={name}]")
    button("New Application").click()
    dialog.get_by_label("Name", exact=True).fill("Review " + tag)
    dialog.get_by_label("Prefix").fill(tag)
    dialog.get_by_role("button", name="Create", exact=True).click()
    expect(dialog).to_contain_text("Process Models")
    dialog.get_by_role("button", name="Close").first.click()
    g.get_by_role("link", name="Build").click()
    button("New").click()
    g.get_by_role("menuitem", name="Interface", exact=True).click()
    dialog.get_by_label("Name", exact=True).fill(tag + "_Review")
    dialog.get_by_role("button", name="Create", exact=True).click()
    g.locator(".templates").get_by_role("button", name=re.compile("^Two-column form")).click()

    def label(component, text):
        part(component).click()
        box = prop("label").locator("input")
        box.fill(text)
        box.press("Tab")
        expect(part(component)).to_contain_text(text)

    canvas.get_by_text("Form", exact=True).click()
    prop("label").locator("input").fill("Equipment review")
    g.keyboard.press("Tab")
    expect(canvas.get_by_text("Equipment review")).to_be_visible()
    canvas.get_by_text("Section", exact=True).click()
    prop("label").locator("input").fill("Assessment")
    g.keyboard.press("Tab")
    expect(canvas.get_by_text("Assessment")).to_be_visible()
    label("textField", "Reviewer")
    label("dateField", "Review date")
    for name, target, component, text in [
        ("Integer", "textField", "integerField", "Units available"),
        ("Decimal", "dateField", "floatingPointField", "Budget"),
        ("Paragraph", "integerField", "paragraphField", "Recommendation"),
    ]:
        anchor = part(target)
        tile(name).drag_to(anchor, target_position={"x": 32, "y": anchor.bounding_box()["height"] - 4})
        label(component, text)
    expect(part("columnLayout").first).to_contain_text("Recommendation")
    expect(part("columnLayout").last).to_contain_text("Budget")

    def grid():
        section = part("columnsLayout")
        tile("Read-only grid").drag_to(section, target_position={"x": 4, "y": section.bounding_box()["height"] - 2})
        dialog.get_by_label("Find by name").fill("EQ Request")
        dialog.get_by_role("button", name=re.compile("^EQ Request")).first.click()
        expect(dialog).to_contain_text("Columns")

    grid()
    dialog.get_by_role("button", name="Cancel").click()
    expect(part("gridField")).to_have_count(0)
    grid()
    button("Clear all").click()
    expect(button("Add grid")).to_be_disabled()
    find = dialog.get_by_label("Find a column")
    for key in ("Title", "Quantity", "Estimated cost", "Status"):
        find.fill(key)
        dialog.get_by_label(key, exact=True).check()
    find.fill("not a column")
    expect(dialog).to_contain_text("No matching columns")
    find.clear()
    expect(dialog).to_contain_text("4 of 11 selected")
    button("Add grid").click()
    expect(part("gridField")).to_be_visible()
    expect(part("columnsLayout").locator("[data-t=gridField]")).to_have_count(0, timeout=1000)
    button("Undo").click()
    expect(part("gridField")).to_have_count(0)
    button("Redo").click()
    expect(prop("label").locator("input")).to_have_value("EQ Requests")
    label("gridField", "Equipment queue")

    def bind(component, kind, name):
        part(component).click()
        g.locator(".props .cfg-tabs").get_by_role("button", name="Data").click()
        prop("value").get_by_role("button", name=re.compile("^Use a variable")).click()
        g.get_by_role("menuitem", name="New " + kind).click()
        dialog.get_by_label("Name", exact=True).fill(name)
        if kind == "local variable":
            dialog.locator("textarea").fill("if(a!isNullOrEmpty(null), null, 1)")
        dialog.get_by_role("button", name="Add", exact=True).click()
        for key in ("value", "saveInto"):
            expect(prop(key).locator("textarea")).to_have_value(("ri!" if kind == "rule input" else "local!") + name)

    bind("textField", "rule input", "reviewer")
    bind("paragraphField", "local variable", "notes")
    preview = g.get_by_label("Preview", exact=True)
    preview.check()
    expect(canvas.locator("thead th")).to_have_text(["Title", "Quantity", "Estimated cost", "Status"])
    expect(canvas.get_by_text("Standing desks")).to_be_visible()
    canvas.get_by_label("Reviewer").fill("Jess")
    canvas.get_by_label("Reviewer").press("Tab")
    expect(g.get_by_role("button", name="Value of reviewer")).to_have_text("Jess")
    canvas.get_by_label("Recommendation").fill("Check stock")
    canvas.get_by_label("Recommendation").press("Tab")
    expect(g.get_by_role("button", name="Value of notes")).to_have_text("Check stock")
    expect(g.get_by_role("button", name="Value of reviewer — Jess", exact=True)).to_be_visible()
    shot(g, "review-preview")
    preview.uncheck()
    g.keyboard.press("Control+s")
    expect(g.locator(".ed-head .saved")).to_have_text("Version 2")
    g.reload()
    expect(part("gridField")).to_contain_text("Equipment queue")
    expect(part("columnLayout").last).to_contain_text("Budget")
    expect(g.get_by_role("button", name="Value of reviewer")).to_have_text("null")
    expect(g.get_by_role("button", name="Value of notes")).to_have_text("null")
    g.close()
