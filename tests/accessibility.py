"""Run the bundled axe-core script in the page, including under the demo CSP."""
from axe_playwright_python.sync_playwright import Axe


def audit(page, screen):
    failures = []
    for rule in Axe().run(page).response["violations"]:
        for node in rule["nodes"]:
            detail = f"{screen} {rule['id']} {node['target']} {node['failureSummary']}"
            print(detail)
            if node["impact"] in ("critical", "serious"):
                failures.append(detail)
    assert not failures, "\n".join(failures)
