#!/usr/bin/env python3
"""Preview or apply a case-sensitive product rename in prose and test expectations."""
import argparse
import difflib
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def files():
    yield ROOT / "README.md"
    for folder, extensions in [("docs", {".md"}), ("tests", {".py", ".js", ".mjs", ".sh", ".json", ".md"})]:
        for path in sorted((ROOT / folder).rglob("*")):
            if path.suffix in extensions and path.is_file() and not path.is_symlink():
                yield path


def slug(label):
    return re.sub(r"[^\w -]", "", label.lower()).replace(" ", "-")


def plural(label):
    return label[:-1] + "ies" if re.search(r"[^aeiou]y$", label) else label + "s"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("old")
    parser.add_argument("new")
    parser.add_argument("--apply", action="store_true", help="write the displayed changes")
    args = parser.parse_args()
    for label in (args.old, args.new):
        if not label.strip() or label != label.strip() or any(c in label for c in "|\r\n"):
            parser.error("use nonempty single-line names without pipes or surrounding spaces")
    if args.old == args.new:
        parser.error("choose two different names")

    # The AI integration has a derived plural. The two automation labels have separate rows.
    guide = (ROOT / "docs/TERMS.md").read_text(encoding="utf-8")
    labels = {args.old: args.new}
    if f"| `aiSkill` | {args.old} |" in guide:
        labels[plural(args.old)] = plural(args.new)
    label = re.compile(r"(?<!\w)(" + "|".join(map(re.escape, labels)) + r")(?!\w)")
    # Links to renamed Markdown headings use lower-case, hyphenated fragments.
    fragment = re.compile(r"(#[\w-]*?)(?<!\w)" + re.escape(slug(args.old)) + r"(?=-|\))")
    for path in files():
        before = path.read_bytes().decode("utf-8")
        after = label.sub(lambda m: labels[m[1]], before)
        if path.suffix == ".md" and slug(args.old):
            after = fragment.sub(lambda m: m[1] + slug(args.new), after)
        if before == after:
            continue
        name = path.relative_to(ROOT)
        sys.stdout.writelines(difflib.unified_diff(before.splitlines(True), after.splitlines(True),
                                                  f"a/{name}", f"b/{name}"))
        if args.apply:
            path.write_bytes(after.encode("utf-8"))


if __name__ == "__main__":
    main()
