"""Publish the demo portal after import. Only for demo.sh's disposable environment."""
import json
import os
from urllib.request import Request, urlopen


def api(path, data=None):
    request = Request(os.environ["PAPILLON_URL"] + "/suite/api/" + path,
                      headers={"appian-api-key": os.environ["PAPILLON_API_KEY"], "Content-Type": "application/json"})
    if data is not None:
        request.method = "PUT"
        request.data = json.dumps(data).encode()
    with urlopen(request, timeout=30) as response:
        return json.load(response)


styles = api("admin/css-profiles")
for profile in [dict(name="Ground Editorial", font="Georgia", size="18px", headingWeight="700"),
                dict(name="Ground Office", font="system-ui", size="16px", headingWeight="700")]:
    if not any(p["name"].lower() == profile["name"].lower() for p in styles["profiles"]):
        styles["profiles"].append(profile)
api("admin/css-profiles", styles)

portal = next(o for o in api("studio/objects") if o["kind"] == "portal" and o["name"] == "Common Ground Fund")
path = "studio/objects/" + portal["uuid"]
api(path, {"version": api(path)["version"], "portal": {"serviceAccount": "intake", "published": True}})
