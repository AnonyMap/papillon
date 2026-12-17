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


if __name__ == "__main__":
    with sync_playwright() as p:
        b = p.chromium.launch()
        for ai, filename in enumerate(["LB-207.pdf", "JP-042.png"]):
            intake(b, sys.argv[1 + ai], Path("/samples") / filename, "/out", ai)
        b.close()
