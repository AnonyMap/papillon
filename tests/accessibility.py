"""Run the bundled axe-core script in the page, including under the demo CSP."""
from axe_playwright_python.sync_playwright import Axe
from playwright.sync_api import expect


def audit(page, screen):
    failures = []
    for rule in Axe().run(page).response["violations"]:
        for node in rule["nodes"]:
            detail = f"{screen} {rule['id']} {node['target']} {node['failureSummary']}"
            print(detail)
            if node["impact"] in ("critical", "serious"):
                failures.append(detail)
    assert not failures, "\n".join(failures)


def unused_files(home, url):
    """No old files in the demo. Keep both listing and deletion local to this tab."""
    page = home.context.new_page()
    files = [dict(id="stub-" + name, name=name, size=5, at="2025-01-01T00:00:00Z", by="admin")
             for name in ["red.txt", "blue.txt"]]
    deleted, errors = [], []
    page.on("pageerror", lambda e: errors.append(str(e)))

    def respond(route):
        if route.request.method == "POST":
            ids = route.request.post_data_json["ids"]
            deleted.extend(ids)
            files[:] = [f for f in files if f["id"] not in ids]
            route.fulfill(json=dict(deleted=len(ids), kept=0))
        else:
            route.fulfill(json=dict(count=len(files), size=5*len(files), files=files))

    try:
        page.route(url + "/suite/api/admin/unused-files", respond)
        page.route(url + "/suite/api/admin/unused-files/delete", respond)
        page.goto(url + "/suite/admin/files")
        look = page.get_by_role("button", name="Look for unused files")
        remove = page.get_by_role("button", name="Delete chosen")
        press = page.keyboard.press
        look.press("Enter")
        all_files = page.get_by_label("Choose all")
        all_files.wait_for()
        press("Tab")
        expect(all_files).to_be_focused()
        press("Space")
        page.get_by_label("Choose red.txt").press("Space")
        expect(all_files).to_be_checked(indeterminate=True)
        press("Shift+Tab")
        expect(remove).to_be_focused()
        press("Enter")
        confirm = page.get_by_role("dialog", name="Delete 1 file?")
        expect(confirm).to_have_accessible_description("Another system or an outside database could still refer to them. This can’t be undone.")
        press("Escape")
        expect(remove).to_be_focused()
        expect(page.get_by_label("Choose blue.txt")).to_be_checked()
        assert not deleted
        # The button ignores presses until its first one has ended
        expect(remove).not_to_have_attribute("aria-disabled", "true")
        press("Enter")
        press("Tab")
        expect(confirm.get_by_role("button", name="Cancel")).to_be_focused()
        press("Tab")
        press("Enter")
        expect(look).to_be_focused()
        expect(page.get_by_label("Choose red.txt")).to_be_visible()
        expect(page.get_by_label("Choose blue.txt")).to_have_count(0)
        assert deleted == ["stub-blue.txt"] and not errors, (deleted, errors)
    finally:
        page.close()
