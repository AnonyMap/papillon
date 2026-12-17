"""Shared checks for the assessor tools."""
from pathlib import Path
import uuid

import yaml

COMPLIANCE = Path(__file__).resolve().parents[1] / "docs/compliance"


def uid(key):
    return str(uuid.uuid5(uuid.NAMESPACE_URL, "https://github.com/AnonyMap/papillon#" + key))


class Loader(yaml.SafeLoader):
    def construct_mapping(self, node, deep=False):
        data = super().construct_mapping(node, deep)
        if len(data) != len(node.value):
            raise ValueError(f"duplicate YAML key near {node.start_mark}")
        return data


def read(path):
    try:
        return yaml.load(path.read_text(encoding="utf-8"), Loader)
    except (yaml.YAMLError, ValueError, OSError) as exc:
        raise SystemExit(f"{path}: {exc}") from exc


def check(row, required, choices, optional=()):
    if not isinstance(row, dict):
        raise SystemExit(f"expected a mapping, got {row!r}")
    for name in required:
        if not isinstance(row.get(name), str) or not row[name].strip():
            raise SystemExit(f"{row.get('id', 'entry')}: missing or empty {name}")
    for name, options in choices.items():
        if row[name] not in options:
            raise SystemExit(f"invalid {name}: {row[name]}")
    for name in row.keys() - set(required) - set(optional):
        raise SystemExit(f"unknown field: {name}")


def commit_time():
    """The checked-out commit's time, so the same commit gives the same documents. Now, outside a commit."""
    import datetime, subprocess
    r = subprocess.run(["git", "log", "-1", "--format=%cI", "HEAD"], cwd=Path(__file__).resolve().parents[1], capture_output=True, text=True)
    return r.stdout.strip() or datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")
