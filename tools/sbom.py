#!/usr/bin/env python3
"""Offline source inventory, including optional and build dependencies."""
import base64
import json
from pathlib import Path
import re
import subprocess
import sys
from string import Template
import tomllib

ROOT = Path(__file__).resolve().parents[1]


def key(package):
    return package["name"], package["version"], package.get("source") or ""


def licenses():
    command = ["cargo", "metadata", "--locked", "--offline", "--format-version", "1"]
    result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    if result.returncode:
        # Many build machines cache only the crates for their own target.
        print("Offline metadata incomplete. Retrying for the host only.", file=sys.stderr)
        host = subprocess.check_output(["rustc", "-vV"], text=True)
        triple = next(line.split()[1] for line in host.splitlines() if line.startswith("host:"))
        result = subprocess.run(command + ["--filter-platform", triple], cwd=ROOT,
                                capture_output=True, text=True)
        if result.returncode:
            # Even a disconnected checkout with no registry cache can inventory
            # every locked version and read the workspace manifests.
            print("Host metadata unavailable. Reading workspace licenses only.", file=sys.stderr)
            result = subprocess.run(command + ["--no-deps"], cwd=ROOT,
                                    stdout=subprocess.PIPE, text=True, check=True)
    return {key(p): p["license"] for p in json.loads(result.stdout)["packages"]}


def cargo_components():
    packages = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
    declared = licenses()
    for package in sorted(packages, key=key):
        name, version, source = key(package)
        ref = f"pkg:cargo/{name}@{version}"
        item = {"type": "library", "name": name, "version": version, "bom-ref": ref}
        if source == "registry+https://github.com/rust-lang/crates.io-index":
            item["purl"] = ref
        elif source:
            item["bom-ref"] += "#" + source
        if "checksum" in package:
            item["hashes"] = [{"alg": "SHA-256", "content": package["checksum"]}]
        if license_name := declared.get(key(package)):
            item["licenses"] = [{"license": {"name": license_name}}]
        else:
            print(f"No offline license metadata for {name} {version}", file=sys.stderr)
        yield item


def images():
    bases = set()
    for path in sorted((ROOT / "deploy").glob("Containerfile*")):
        args, stages = {}, set()
        for line in path.read_text().splitlines():
            words = line.split()
            if not words:
                continue
            if words[0].upper() == "ARG" and "=" in words[1]:
                name, value = words[1].split("=", 1)
                args[name] = value.strip('"\'')
            if words[0].upper() == "FROM":
                image = Template(next(w for w in words[1:] if not w.startswith("--"))).substitute(args)
                if image.lower() not in stages and image != "scratch":
                    bases.add(image)
                if words[-2].upper() == "AS":
                    stages.add(words[-1].lower())
    for image in sorted(bases):
        name, sep, tag = image.partition("@")
        if not sep:
            if ":" in image.split("/")[-1]:
                name, tag = image.rsplit(":", 1)
            else:
                tag = "latest"
        yield {"type": "container", "name": name, "version": tag, "bom-ref": "image:" + image}


def pglite():
    # The Pages build vendors JS and WASM from one integrity-pinned npm archive.
    script = (ROOT / "tools/build_site.sh").read_text()
    version = re.search(r"\bPGLITE=([\w.-]+)", script)[1]
    digest = re.search(r"^PGLITE_SHA512='([^']+)'", script, re.M)[1]
    ref = "pkg:npm/%40electric-sql/pglite@" + version
    return {"type": "library", "name": "@electric-sql/pglite", "version": version,
            "bom-ref": ref, "purl": ref,
            "hashes": [{"alg": "SHA-512", "content": base64.b64decode(digest, validate=True).hex()}]}


if __name__ == "__main__":
    print(json.dumps({"bomFormat": "CycloneDX", "specVersion": "1.6", "version": 1,
                      "components": [*cargo_components(), pglite(), *images()]}, indent=2))
