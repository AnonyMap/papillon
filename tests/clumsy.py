"""A short, repeatable walk through two public apps on the disposable demo."""
import random
import time


def clumsy(browser, url):
    rng = random.Random(8096)
    page = browser.new_page()
    page.set_default_timeout(4000)
    errors, trace = [], []
    page.on("pageerror", lambda e: errors.append(str(e)))
    start = time.monotonic()

    def ready():
        page.locator(".screen button").first.wait_for(state="attached")
        page.locator(".screen.busy, .screen [aria-busy=true]").first.wait_for(state="hidden")
        assert not errors, errors
        assert time.monotonic() - start < 50, "walk took too long"

    try:
        for app in ("orchard", "press"):
            path = url + "/suite/portal/" + app
            page.goto(path)
            ready()
            typed = ""
            field = page.locator(".screen input[type=text]")
            for i in range(20):
                action = rng.randrange(6)
                if action == 0:
                    trace.append("back")
                    page.goto(url + "/suite/portal/" + ("press" if app == "orchard" else "orchard"))
                    ready()
                    page.go_back()
                    ready()
                    assert page.url == path
                    typed = ""
                    continue
                if app == "orchard" and action < 4:
                    letter = rng.choice("abcdef")
                    trace.append(letter)
                    field.press("End")
                    field.press(letter)
                    typed += letter
                else:
                    # Leave the final reservation alone. It ends the form.
                    buttons = page.locator(".screen button:visible:enabled").filter(has_not_text="Reserve")
                    button = buttons.nth(rng.randrange(buttons.count()))
                    trace.append(button.inner_text())
                    button.click()
                ready()
                assert page.evaluate("document.activeElement !== document.body"), "focus lost"
                if typed:
                    assert field.input_value() == typed, "typing lost"
    except Exception as e:
        raise AssertionError((app, trace, errors, str(e))) from e
    finally:
        page.close()
