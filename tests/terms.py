"""Product labels shared by the native and browser sample walkthroughs."""
import re
from playwright.sync_api import expect


def product_names(page, url):
    return page.evaluate("async src => (await import(src)).names", url + "/suite/static/terms.js")


def defaults(page, url):
    return {key: pair["papillon"] for key, pair in product_names(page, url).items()}


def check_terms(page, manager, url, names, mode):
    """Read the labels from their actual screens, independently of term() and the boot mode."""
    objects = page.request.get(url + "/suite/api/studio/objects").json()

    def open_object(kind):
        obj = next(o for o in objects if o["kind"] == kind)
        page.goto(url + "/suite/design/object/" + obj["uuid"])

    for key, pair in names.items():
        label = pair[mode]
        heading = page.get_by_role("heading", name=label, exact=True)
        if key == "designer":
            page.goto(url + "/suite/design")
            title = "Papillon " + label
            expect(page.get_by_role("heading", name=title, exact=True)).to_be_visible()
            expect(page.get_by_role("button", name=label + " settings")).to_be_visible()
            expect(page).to_have_title(re.compile(re.escape(title)))
        elif key == "processhq":
            page.goto(url + "/suite/design/monitor")
            page.get_by_role("button", name=label, exact=True).click()
            expect(heading).to_be_visible()
        elif key == "healthcheck":
            page.goto(url + "/suite/admin/health")
            expect(page.get_by_role("link", name=label, exact=True)).to_be_visible()
            expect(heading).to_be_visible()
        elif key == "casesetup":
            manager.goto(url + "/suite/")
            expect(manager.locator('a[href="/suite/sites/case-setup"]')).to_contain_text(label)
        elif key == "appPlanner":
            page.goto(url + "/suite/design")
            page.get_by_role("button", name="New Application").click()
            page.get_by_role("button", name="Describe it", exact=True).click()
            expect(page.get_by_role("dialog", name="Describe it · " + label, exact=True)).to_be_visible()
        elif key == "aiSkill":
            page.goto(url + "/suite/design")
            page.get_by_role("link", name="Equipment Requests", exact=True).click()
            page.get_by_role("link", name="Build", exact=True).click()
            page.get_by_role("button", name="New", exact=True).click()
            expect(page.get_by_role("menuitem", name=label, exact=True)).to_be_visible()
        elif key == "assistant":
            open_object("rule")
            expect(page.get_by_role("button", name=label, exact=True)).to_be_visible()
        elif key == "smartServices":
            page.goto(url + "/suite/design/plugins")
            expect(heading).to_be_visible()
            open_object("processModel")
            expect(page.locator("summary").filter(has_text=re.compile("^" + re.escape(label) + "$"))).to_be_visible()
        elif key == "smartService":
            page.goto(url + "/suite/admin/plugins")
            page.get_by_role("button", name="Add stand-in", exact=True).first.click()
            kind = page.get_by_role("dialog").get_by_label("Plug-in", exact=True)
            kind.select_option("step")
            expect(kind.locator("option:checked")).to_have_text(label + ": runs a process model")
        else:
            raise AssertionError(f"Missing page check for terminology key {key}")
    page.goto(url + "/suite/admin/settings")
