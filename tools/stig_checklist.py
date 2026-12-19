#!/usr/bin/env python3
"""Build a STIG Viewer 3 checklist for the selected ASD V6R5 rules."""
import argparse
from datetime import datetime, timezone
import subprocess
from pathlib import Path
import json
from pathlib import Path
import re

from assessment import COMPLIANCE, check, read, uid, commit_time

FIELDS = ("version", "severity", "title", "cci", "status", "finding_details", "comments")
OPTIONS = {"severity": ("high", "medium", "low"),
           "status": ("open", "not_a_finding", "not_applicable", "not_reviewed")}


def checklist(source, host):
    if not isinstance(source, dict) or not source or not host.strip():
        raise SystemExit("expected a rule mapping and a target name")
    name = "Application Security and Development"
    stig_id = uid(host + "/ASD-V6R5")
    when = commit_time()
    now = datetime.fromisoformat(when).astimezone(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
    rules = []
    groups = set()
    for key, row in source.items():
        check(row, FIELDS, OPTIONS)
        match = re.fullmatch(r"SV-(\d+)r\d+", str(key))
        if not match or not re.fullmatch(r"APSC-DV-\d+", row["version"]) or not re.fullmatch(r"CCI-\d+", row["cci"]):
            raise SystemExit(f"invalid ASD identifier for {key}")
        group = "V-" + match[1]
        if group in groups:
            raise SystemExit(f"duplicate group {group}")
        groups.add(group)
        rules.append({
            "uuid": uid(stig_id + key), "stig_uuid": stig_id, "STIGUuid": stig_id,
            "target_key": None, "stig_ref": None, "group_id": group,
            "rule_id": key, "rule_id_src": key + "_rule", "rule_version": row["version"],
            "group_title": row["title"], "rule_title": row["title"],
            "severity": row["severity"], "weight": "10.0", "classification": "UNCLASSIFIED",
            "status": row["status"], "comments": row["comments"], "finding_details": row["finding_details"],
            "discussion": "", "check_content": "", "fix_text": "", "documentable": "false",
            "check_content_ref": {"href": "", "name": "M"}, "overrides": {},
            "false_positives": None, "false_negatives": None, "mitigations": None,
            "potential_impacts": None, "third_party_tools": None, "mitigation_control": None,
            "responsibility": None, "security_override_guidance": None, "ia_controls": None,
            "ccis": [row["cci"]], "legacy_ids": [], "createdAt": now, "updatedAt": now,
            "group_tree": [{"id": group, "title": row["title"], "description": ""}]
        })
    stig = {"stig_name": name, "display_name": name + " (Papillon subset)", "stig_id": "Application_Security_Development_STIG",
            "version": "6", "release_info": "Release: 5 Benchmark Date: 25 Aug 2026",
            "uuid": stig_id, "reference_identifier": "0000", "size": len(rules), "rules": rules}
    target = {"target_type": "Computing", "host_name": host, "ip_address": "", "mac_address": "",
              "fqdn": "", "comments": "Source review only. Reassess on the deployed system.",
              "role": "None", "is_web_database": False, "technology_area": "",
              "web_db_site": "", "web_db_instance": ""}
    return {"title": host + " ASD starter", "id": uid("checklist/" + host), "active": False,
            "mode": 1, "has_path": False, "cklb_version": "1.0", "target_data": target, "stigs": [stig]}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rules", type=Path, nargs="?", default=COMPLIANCE / "asd-stig.yaml")
    parser.add_argument("--host", default="Papillon")
    args = parser.parse_args()
    print(json.dumps(checklist(read(args.rules), args.host), indent=2))
