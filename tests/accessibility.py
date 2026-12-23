"""Run the bundled axe-core script in the page, including under the demo CSP."""
from axe_playwright_python.sync_playwright import Axe
from playwright.sync_api import expect


def audit(page, screen):
    failures = []
    for rule in Axe().run(page).response["violations"]:
        for node in rule["nodes"]:
            detail = f"{screen} {rule['id']} {node['target']} {node['failureSummary']}"
            print(detail)
            if (node["impact"] in ("critical", "serious") or rule["id"] == "empty-table-header"
                    or (rule["id"] == "page-has-heading-one" and screen.startswith("sites/"))):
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


def traverse(page, screen):
    """Tab for one full cycle, including any SVG controls, inside the top dialog if present."""
    count = page.evaluate("""() => {
      const scope = [...document.querySelectorAll('dialog[open]')].at(-1) || document;
      const buttons = [...scope.querySelectorAll('button, [role=button]')].filter(b =>
        !b.closest('[inert]') && !b.matches(':disabled') && b.checkVisibility() && b.getClientRects().length);
      const seen = new Set(), issues = [];
      let previous;
      window.tabStep = () => {
        const e = document.activeElement;
        if (e === document.body) return false;
        // Native time fields have multiple tab stops on one element.
        if (previous === e && e.matches('input[type=time], input[type=date]')) return false;
        if (seen.has(e)) return true;
        previous = e;
        seen.add(e);
        const visual = e.closest('.editor') && e.matches('textarea') ? e.closest('.editor') : e;
        const r = visual.getBoundingClientRect(), style = getComputedStyle(visual);
        const ring = style.outlineStyle !== 'none' || style.boxShadow !== 'none' ||
          (e.matches('.node:focus-visible') && parseFloat(getComputedStyle(e.querySelector('.shape')).strokeWidth) >= 4) ||
          (e.matches('.split:focus-visible') && style.backgroundColor !== 'rgba(0, 0, 0, 0)');
        if (!scope.contains(e) || !ring ||
            r.bottom <= 0 || r.right <= 0 || r.left >= innerWidth || r.top >= innerHeight)
          issues.push(['focus', e.outerHTML.slice(0,120), Math.round(r.x), Math.round(r.y)]);
        return false;
      };
      window.tabIssues = () => issues.concat(buttons.filter(b => !seen.has(b)).map(b => ['missed',b.outerHTML.slice(0,120)]));
      return scope.querySelectorAll('a,input,button,textarea,select,[tabindex],[contenteditable]').length;
    }""")
    for _ in range(count + 20):
        if page.evaluate("document.activeElement.matches('.editor.tall textarea:not([readonly])')"):
            page.keyboard.press("Escape")
        page.keyboard.press("Tab")
        if page.evaluate("tabStep()"):
            break
    else:
        raise AssertionError((screen, "Tab did not cycle"))
    issues = page.evaluate("tabIssues()")
    assert not issues, (screen, issues)


def keyboard_pages(admin, designer, worker, url):
    from builders import api
    from network_walk import fixtures
    site, _, records, model, name, site_id = fixtures(admin, designer)
    task = next(t["id"] for t in api(worker, "GET", "tasks") if t["name"] == name)
    path = "studio/objects/" + model
    obj = api(admin, "GET", path)
    obj["model"]["startForm"] = dict(inputs=[], expression=(
        'a!formLayout(label:"Review", contents:a!textField(label:"Title"), '
        'buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Start", submit:true)))'))
    roles = obj["data"]["roles"]
    roles["INITIATOR"]["users"] = ["ana"]
    api(admin, "PUT", path, dict(version=obj["version"], model=obj["model"], roles=roles))

    def check(page, label):
        audit(page, label)
        traverse(page, label)

    def visit(page, path, selector):
        page.goto(url + "/suite/" + path)
        page.locator(selector).first.wait_for()
        check(page, path)

    def open_box(page, opener, label):
        opener.press("Enter")
        box = page.locator("dialog[open]").last
        box.wait_for()
        assert box.evaluate("d => d.contains(document.activeElement)"), label
        check(page, label)
        return box

    def escape(page, opener):
        page.keyboard.press("Escape")
        expect(page.locator("dialog[open]")).to_have_count(0)
        expect(opener).to_be_focused()

    for width in (1400, 390):
        for scheme in ("light", "dark"):
            for page in (admin, designer, worker):
                page.set_viewport_size(dict(width=width, height=844))
                page.emulate_media(color_scheme=scheme)
            for name in """overview health branding profiles users groups signin keys plugins calendar
                    processes jobs deployments outbox mailboxes files audit logs settings""".split():
                visit(admin, "admin/" + name, ".side-nav")
                if name in ("users", "calendar", "keys"):
                    label = "New " + name.rstrip("s")
                    opener = admin.get_by_role("button", name=label, exact=True)
                    open_box(admin, opener, label)
                    escape(admin, opener)
            visit(worker, "sites/" + site + "/page/desk", ".screen")
            visit(worker, "start/" + model, ".screen")
            visit(worker, "tasks/" + str(task), ".screen")
            visit(admin, "design/object/" + records, ".ed-head")
            visit(admin, "design/object/" + site_id, ".ed-head")
            visit(designer, "design/monitor", ".mon")
            visit(designer, "design/object/" + model, ".modeler")
            for name in ("Process Properties", "Edit swim lanes", "Start Process for Debugging", "Task"):
                opener = designer.locator(".node").nth(1) if name == "Task" else designer.get_by_role("button", name=name, exact=True)
                dialog = open_box(designer, opener, name)
                for tab in dialog.locator(".cfg-tabs > button").all():
                    tab.press("Enter")
                    expect(tab).to_be_focused()
                    check(designer, name + " / " + tab.inner_text())
                if name == "Process Properties":
                    dialog.get_by_role("button", name="Start form", exact=True).press("Enter")
                    editor = dialog.locator(".editor.tall textarea").first
                    editor.press("Escape")
                    expect(editor).to_be_focused()
                escape(designer, opener)
                if name == "Task":
                    opener.press("Enter")
                    dialog.get_by_role("button", name="Done", exact=True).press("Enter")
                    expect(opener).to_be_focused()
            designer.goto(url + "/suite/design")
            create = designer.get_by_role("button", name="New Application", exact=True)
            box = open_box(designer, create, "New application")
            box.get_by_role("button", name="Describe it").press("Enter")
            blank = box.get_by_role("button", name="Start from a blank plan")
            blank.wait_for()
            check(designer, "Plan prompt")
            resume = box.get_by_role("button", name="Resume draft", exact=False)
            (resume if resume.count() else blank).press("Enter")
            for tab in ("Overview", "Records", "Processes", "Pages", "Revisions"):
                button = box.get_by_role("button", name=tab, exact=True)
                button.press("Enter")
                expect(button).to_be_focused()
                check(designer, "Plan " + tab)
            escape(designer, create)
    worker.get_by_role("button", name="Finish review").press("Enter")
    expect(worker.get_by_role("heading", name="Home", exact=True)).to_be_visible()
