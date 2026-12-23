"""Coordinate browser actions with the page's own request and navigation events."""
from playwright.sync_api import expect


def back(g):
    # The page's popstate listener handles the confirmation and restores the URL on Cancel.
    g.evaluate("""() => new Promise(resolve => {
        addEventListener('popstate', () => resolve(), {once:true});
        history.back();
    })""")


def hold_reply(g, endpoint):
    """Let the server finish, then hold the first answer until the test releases it."""
    g.evaluate("""endpoint => {
        const fetch = window.fetch;
        window.heldReply = null; window.replyCount = 0;
        window.fetch = async (...args) => {
            if (String(args[0]).split('?')[0] !== '/suite/api/' + endpoint || ++window.replyCount > 1) return fetch(...args);
            const response = await fetch(...args);
            const text = await response.text();
            response.text = () => new Promise(resolve => {
                window.heldReply = () => { window.fetch = fetch; resolve(text); };
                document.documentElement.dataset.heldReply = endpoint;
            });
            return response;
        };
    }""", endpoint)


def wait_for_reply(g, endpoint, timeout=None):
    expect(g.locator("html")).to_have_attribute("data-held-reply", endpoint, timeout=timeout)


def release_reply(g):
    # Let api() and its callers consume the answer before checking what stayed on screen.
    g.evaluate("""() => new Promise(resolve => {
        delete document.documentElement.dataset.heldReply;
        window.heldReply();
        window.heldReply = null;
        requestAnimationFrame(() => resolve());
    })""")
