"""Exercise the assessment commands in temporary output directories."""
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from uuid import UUID

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "tests/fixtures/controls.yaml"


def run(*command, cwd=ROOT, env=None, success=True):
    result = subprocess.run(command, cwd=cwd, capture_output=True, text=True, env=env)
    if (result.returncode == 0) != success:
        raise AssertionError(f"{command} exited {result.returncode}: {result.stderr}")
    return result.stdout


class Assessment(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)

    def test_lock_coverage(self):
        raw = run("tools/sbom.py")
        self.assertEqual(raw, run("tools/sbom.py"))
        bom = json.loads(raw)
        self.assertEqual((bom["bomFormat"], bom["specVersion"], bom["version"]), ("CycloneDX", "1.6", 1))
        items = bom["components"]
        self.assertEqual(len({i["bom-ref"] for i in items}), len(items))
        crates = [i for i in items if i["bom-ref"].startswith("pkg:cargo/")]
        locked = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
        self.assertEqual(Counter((p["name"], p["version"]) for p in locked),
                         Counter((p["name"], p["version"]) for p in crates))
        for item in crates:
            if item["name"] == "papillon-server":
                self.assertEqual(item["licenses"][0]["expression"], "MIT")
        pg = next(i for i in items if i["name"] == "@electric-sql/pglite")
        self.assertEqual(len(bytes.fromhex(pg["hashes"][0]["content"])), 64)
        self.assertIn("PGLITE=" + pg["version"], (ROOT / "tools/build_site.sh").read_text())
        self.assertEqual({(i["name"], i["version"]) for i in items if i["type"] == "container"}, {
            ("docker.io/library/rust", "1-trixie"), ("docker.io/library/debian", "trixie-slim"),
            ("registry.access.redhat.com/ubi9/ubi", "latest"),
            ("registry.access.redhat.com/ubi9/ubi-minimal", "latest")})

    def test_empty_registry_cache(self):
        env = dict(os.environ, CARGO_HOME=str(self.folder))
        bom = json.loads(run("tools/sbom.py", env=env))
        packages = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
        crates = [c for c in bom["components"] if c["bom-ref"].startswith("pkg:cargo/")]
        self.assertEqual(len(crates), len(packages))
        server = next(c for c in crates if c["name"] == "papillon-server")
        self.assertEqual(server["licenses"][0]["expression"], "MIT")

    def test_component(self):
        md = self.folder / "controls.md"
        doc = json.loads(run("tools/oscal.py", FIXTURE, "--markdown", md))["component-definition"]
        meta = doc["metadata"]
        self.assertTrue(meta["oscal-version"].startswith("1.1."))
        for field in ("title", "version", "last-modified"):
            self.assertTrue(meta[field])
        component, = doc["components"]
        self.assertEqual((component["title"], component["type"]), ("Papillon", "software"))
        implementation, = component["control-implementations"]
        self.assertIn("800-53", implementation["source"])
        ac, au = implementation["implemented-requirements"]
        self.assertEqual([ac["control-id"], au["control-id"]], ["ac-2.3", "au-3"])
        props = [(p["name"], p["value"]) for p in ac["props"]]
        for prop in (("responsibility", "shared"), ("status", "partial"), ("setting", "account.inactive-days"),
                     ("evidence", "tests/e2e.py"), ("evidence", "docs/ICAM.md")):
            self.assertIn(prop, props)
        statement, = ac["statements"]
        self.assertEqual(statement["statement-id"], "ac-2.3_smt")
        self.assertIn("Set a threshold.", statement["remarks"])
        objects = [component, implementation, ac, au, statement, *au["statements"]]
        self.assertTrue(all(o["description"] for o in objects))
        self.assertEqual(len({UUID(o["uuid"]) for o in [doc, *objects]}), len(objects) + 1)
        self.assertIn("Example &#124; lifecycle<br>Disable inactive users.", md.read_text())
        self.assertEqual(len(md.read_text().splitlines()[-1].split("|")), 10)

    def test_invalid_input_preserves_table(self):
        md = self.folder / "controls.md"
        md.write_text("previous")
        source = self.folder / "bad.yaml"
        data = FIXTURE.read_text()
        for invalid in (data * 2, data.replace("partial", "unknown"), data.replace("partial", "partial\n  status: planned"),
                        data.replace("[account.inactive-days]", "account.inactive-days")):
            source.write_text(invalid)
            run("tools/oscal.py", source, "--markdown", md, success=False)
            self.assertEqual(md.read_text(), "previous")

    def test_checklist(self):
        doc = json.loads(run("tools/stig_checklist.py", "--host", "example"))
        self.assertEqual(doc["target_data"]["host_name"], "example")
        stig, = doc["stigs"]
        self.assertEqual(stig["stig_id"], "Application_Security_Development_STIG")
        rules = {r["group_id"]: r for r in stig["rules"]}
        self.assertEqual(len(rules), stig["size"])
        self.assertGreaterEqual(len(rules), 25)
        self.assertEqual(rules["V-222536"]["status"], "open")
        self.assertEqual(rules["V-222607"]["status"], "not_reviewed")
        self.assertEqual(rules["V-222575"]["rule_id_src"], "SV-222575r1043178_rule")
        for rule in rules.values():
            self.assertEqual(rule["stig_uuid"], stig["uuid"])
            self.assertIn(rule["status"], ("not_reviewed", "not_a_finding", "open", "not_applicable"))
            self.assertTrue(rule["finding_details"] and rule["comments"])
        invalid = self.folder / "invalid.yaml"
        invalid.write_text((ROOT / "docs/compliance/asd-stig.yaml").read_text().replace("not_reviewed", "unknown"))
        run("tools/stig_checklist.py", invalid, success=False)

    def test_collection(self):
        # Run the shell entry point with small stand-ins for expensive or optional commands.
        root = self.folder
        run("git", "init", "-q", cwd=root)
        run("git", "-c", "user.name=Test", "-c", "user.email=test@example.org", "commit",
            "-q", "--allow-empty", "-m", "fixture", cwd=root)
        (root / "tools").mkdir()
        for name in ("assessment.py", "oscal.py", "sbom.py", "build_site.sh", "stig_checklist.py", "evidence.sh"):
            shutil.copy(ROOT / "tools" / name, root / "tools")
        (root / "deploy").mkdir()
        (root / "docs/compliance").mkdir(parents=True)
        shutil.copy(ROOT / "docs/compliance/asd-stig.yaml", root / "docs/compliance")
        shutil.copy(FIXTURE, root / "docs/compliance")
        (root / "Cargo.lock").write_text('[[package]]\nname="fixture"\nversion="1"\n')
        def executable(name, script):
            path = root / name
            path.write_text("#!/bin/sh\n" + script)
            path.chmod(0o700)
            return path
        executable("cargo", """case "$1" in
          metadata) echo '{"packages":[]}' ;;
          test) echo "test result: ok. 1 passed" ;;
          audit) echo '{"database":{"last-updated":"2026-12-01","last-commit":"abc"},"vulnerabilities":{"found":false}}' ;;
          *) exit 2 ;;
        esac""")
        executable("cargo-audit", "exit 1")
        binary = executable("papillon", """case "$*" in
          'security check --help') echo --json ;;
          'security check --json') echo '{"ok":false}'; exit 1 ;;
          *) exit 2 ;;
        esac""")
        env = dict(os.environ, PATH=f"{root}:{os.environ['PATH']}", PAPILLON_BINARY=str(binary))
        env.pop("TEST_LOG", None)
        first = root / run("tools/evidence.sh", cwd=root, env=env, success=False).strip()
        self.assertFalse(json.loads((first / "security.json").read_text())["ok"])
        self.assertIn(hashlib.sha256(binary.read_bytes()).hexdigest(), (first / "binary.sha256").read_text())
        self.assertIn("1 passed", (first / "tests.txt").read_text())
        executable("papillon", 'if [ "$3" = --help ]; then echo --json; else echo "not JSON"; fi')
        invalid = root / run("tools/evidence.sh", cwd=root, env=env, success=False).strip()
        self.assertFalse((invalid / "security.json").exists())
        self.assertTrue((invalid / "security.json.invalid").exists())
        binary.unlink()
        second = root / run("tools/evidence.sh", cwd=root, env=env).strip()
        self.assertNotEqual(first, second)
        self.assertFalse((second / "security.json").exists())
        self.assertIn("Skipped binary", (second / "status.txt").read_text())
        for folder in (first, invalid, second):
            run("sha256sum", "-c", "SHA256SUMS", cwd=folder)
            for name in ("audit.json", "sbom.json", "papillon-component.json", "asd.cklb"):
                self.assertTrue(json.loads((folder / name).read_text()))
            self.assertIn("Advisory database: 2026-12-01", (folder / "status.txt").read_text())
        run("tools/evidence.sh", "missing.yaml", cwd=root, env=env, success=False)
        # No commit to name, or no advisory check: the bundle is kept but doesn't count as complete
        shutil.move(root / ".git", root / "no.git")
        loose = root / run("tools/evidence.sh", cwd=root, env=env | {"GIT_CEILING_DIRECTORIES": str(root.parent)}, success=False).strip()
        self.assertIn("Not a Git checkout", (loose / "commit.txt").read_text())
        shutil.move(root / "no.git", root / ".git")
        (root / "cargo-audit").unlink()
        if not shutil.which("cargo-audit"):
            unaudited = root / run("tools/evidence.sh", cwd=root, env=env, success=False).strip()
            self.assertIn("cargo-audit missing", (unaudited / "status.txt").read_text())
            shutil.rmtree(unaudited)
        self.assertEqual(set((root / "target/evidence").iterdir()), {first, invalid, second, loose})


if __name__ == "__main__":
    unittest.main()
