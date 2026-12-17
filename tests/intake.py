"""Drive a signed-in clerk against e2e's AI-off and fake OpenAI nodes."""
from pathlib import Path
import sys
from playwright.sync_api import expect, sync_playwright


def intake(browser, url, sample, output, ai):
    page = browser.new_page(viewport={"width": 1200, "height": 740})
    page.set_default_timeout(10000)
    page.goto(url + "/suite/")
    page.get_by_label("Username").fill("ellis")
    page.get_by_label("Password").fill("papillon-demo")
    page.get_by_role("button", name="Sign in").click()
    expect(page.get_by_role("heading", name="Home")).to_be_visible()
    page.goto(url + "/suite/sites/ledger")
    page.locator('input[type=file]').set_input_files(str(sample))
    suggest = page.get_by_role("button", name="Suggest fields")
    suggest.click()
    expect(page.get_by_text("AI suggestions ready" if ai else "AI is off", exact=False)).to_be_visible()
    supplier, number, total = [page.get_by_label(s) for s in ("Supplier", "Invoice number", "Total due")]
    for field, value in zip((supplier, number, total), ("Juniper Paper", "JP-042", "645.00")):
        expect(field).to_have_value(value if ai else "")
    page.screenshot(path=f"{output}/invoice-{'review' if ai else 'manual'}.png")
    if not ai:
        supplier.fill("Lake Street Bindery")
        number.fill("LB-207")
    total.fill("invalid")
    total.press("Tab")
    expect(suggest).to_be_disabled()
    submit = page.get_by_role("button", name="Submit invoice")
    submit.click()
    expect(page.get_by_text("Use dollars and cents", exact=False)).to_be_visible()
    total.fill("64.50" if ai else "112.75")
    total.press("Tab")
    submit.click()
    expect(page.get_by_text("Sent", exact=True)).to_be_visible()
    expect(supplier).to_have_value("")
    page.close()


def draft(browser, url, samples, ai):
    g = browser.new_page()
    g.set_default_timeout(10000)
    g.add_init_script("window.open = () => null")
    g.goto(url + "/suite/design")
    g.get_by_label("Username").fill("drafter")
    g.get_by_label("Password").fill("papillon-demo")
    dialog = g.locator("dialog[open]").last

    def click(name, scope=None):
        (scope or g).get_by_role("button", name=name, exact=True).click()

    click("Sign in")
    click("New Application")
    prefix = "VIS" if ai else "OFF"
    dialog.get_by_label("Name", exact=True).fill(prefix + " Forms")
    dialog.get_by_label("Prefix").fill(prefix)
    click("Create", dialog)
    expect(dialog).to_contain_text("Process Models")
    dialog.get_by_role("button", name="Close").first.click()
    g.get_by_role("link", name="Build").click()
    click("New")
    g.get_by_role("menuitem", name="Interface", exact=True).click()
    dialog.get_by_label("Name", exact=True).fill(prefix + "_Intake")
    click("Create", dialog)
    g.locator(".templates button", has_text="Simple form").first.click()
    click("Expression mode")
    editor = g.locator(".code-pane textarea")
    original = editor.input_value()
    click("Draft")
    if not ai:
        expect(dialog).to_contain_text("AI is turned off")
        g.context.close()
        return
    file = dialog.locator("input[type=file]")
    preview = dialog.get_by_alt_text("Form preview")
    file.set_input_files(samples / "JP-042.png")
    expect(preview).to_be_visible()
    click("Remove", dialog)
    expect(preview).to_have_count(0)
    expect(file).to_have_value("")
    click("Cancel", dialog)
    expect(editor).to_have_value(original)
    click("Draft")
    dialog.get_by_label("What should it do?").fill("Make a form")
    file.set_input_files(samples / "LB-207.pdf")
    expect(dialog.get_by_text("LB-207.pdf", exact=True)).to_be_visible()
    expect(preview).to_have_count(0)
    click("Draft", dialog)
    expect(dialog).to_contain_text("Anthropic and Bedrock read PDFs")
    file.set_input_files(samples / "JP-042.png")
    expect(dialog.get_by_text("JP-042.png", exact=True)).to_be_visible()
    click("Draft", dialog)
    expect(dialog.locator("pre")).to_contain_text('label: "Name"')
    expect(editor).to_have_value(original)
    click("Use this draft", dialog)
    expect(editor).to_have_value('a!textField(\n  label: "Name"\n)')
    g.context.close()


if __name__ == "__main__":
    with sync_playwright() as p:
        b = p.chromium.launch()
        for ai, filename in enumerate(["LB-207.pdf", "JP-042.png"]):
            intake(b, sys.argv[1 + ai], Path("/samples") / filename, "/out", ai)
        for ai in range(2):
            draft(b, sys.argv[1 + ai], Path("/samples"), ai)
        b.close()
